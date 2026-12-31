use std::path::{Path, PathBuf};

pub const DMABUF: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";
pub const GSK_RENDERER: &str = "GSK_RENDERER";
pub const VBLANK_TIMER: &str = "WEBKIT_FORCE_VBLANK_TIMER";

const NVIDIA_KERNEL_DRIVER: &str = "nvidia";

const STARTING: &str = "starting";
pub const SETTLED_AFTER: std::time::Duration = std::time::Duration::from_secs(20);
pub const SETTLED_AFTER_PAINT: std::time::Duration = std::time::Duration::from_secs(3);

pub fn settle_deadline(
    current: Option<std::time::Instant>,
    now: std::time::Instant,
    painted: bool,
) -> Option<std::time::Instant> {
    let deadline = current?;
    if painted {
        Some(deadline.min(now + SETTLED_AFTER_PAINT))
    } else {
        Some(deadline)
    }
}

pub fn after_crash(crashed: bool, cpu_rendering: bool) -> Option<bool> {
    crashed.then_some(!cpu_rendering)
}

pub fn starting_marker(storage: &Path) -> PathBuf {
    storage.join(STARTING)
}

// Drop a "starting" marker before WebKit boots and remove it once the window settles.
// If the marker is still there next launch, the last start crashed, so flip CPU rendering.
pub fn guard(storage: Option<&Path>, cpu_rendering: bool, save: impl FnOnce(bool)) -> bool {
    let Some(dir) = storage else {
        return cpu_rendering;
    };
    let marker = starting_marker(dir);
    let flipped = after_crash(marker.exists(), cpu_rendering);
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&marker, b"");
    match flipped {
        Some(now) => {
            save(now);
            eprintln!(
                "Soundscape didn't start properly last time, so CPU rendering is now {}.",
                if now { "on" } else { "off" }
            );
            now
        }
        None => cpu_rendering,
    }
}

pub fn settled(storage: Option<&Path>) {
    if let Some(dir) = storage {
        let _ = std::fs::remove_file(starting_marker(dir));
    }
}

fn nvidia_gpu_bound() -> bool {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_dir("/sys/class/drm")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|card| std::fs::read_link(card.path().join("device/driver")).ok())
            .filter_map(|link| link.file_name().map(|n| n == NVIDIA_KERNEL_DRIVER))
            .any(|matched| matched)
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

// In GPU mode, turn off WebKit's 60fps vblank timer and force GTK's GL renderer on NVIDIA
// to avoid Vulkan/Wayland hangs. Never override variables the user already set.
pub fn to_set_for(
    cpu_rendering: bool,
    nvidia: bool,
    present: impl Fn(&str) -> bool,
) -> Vec<(&'static str, String)> {
    let mut vars: Vec<(&'static str, &'static str)> = Vec::new();
    if cpu_rendering {
        vars.push((DMABUF, "1"));
        vars.push((GSK_RENDERER, "cairo"));
    } else {
        vars.push((VBLANK_TIMER, "0"));
        if nvidia {
            vars.push((GSK_RENDERER, "gl"));
        }
    }
    vars.into_iter()
        .filter(|(name, _)| !present(name))
        .map(|(name, val)| (name, val.to_string()))
        .collect()
}

pub fn prepare(enabled: bool) -> Vec<&'static str> {
    let wanted = to_set_for(enabled, nvidia_gpu_bound(), |name| {
        std::env::var_os(name).is_some()
    });
    let mut set = Vec::new();
    for (name, value) in wanted {
        unsafe { std::env::set_var(name, value) };
        set.push(name);
    }
    set
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_gtk_and_webkit_to_use_cpu_rendering() {
        assert_eq!(
            to_set_for(true, false, |_| false),
            vec![
                (DMABUF, "1".to_string()),
                (GSK_RENDERER, "cairo".to_string()),
            ]
        );
        assert_eq!(
            to_set_for(false, false, |_| false),
            vec![(VBLANK_TIMER, "0".to_string())]
        );
        assert_eq!(
            to_set_for(true, false, |name| name == GSK_RENDERER),
            vec![(DMABUF, "1".to_string())]
        );
    }

    #[test]
    fn sets_vblank_timer_and_nvidia_renderer_when_accelerated() {
        assert_eq!(
            to_set_for(false, true, |_| false),
            vec![
                (VBLANK_TIMER, "0".to_string()),
                (GSK_RENDERER, "gl".to_string()),
            ]
        );
        assert_eq!(
            to_set_for(false, true, |name| name == GSK_RENDERER),
            vec![(VBLANK_TIMER, "0".to_string())]
        );
        assert_eq!(
            to_set_for(false, true, |name| name == VBLANK_TIMER),
            vec![(GSK_RENDERER, "gl".to_string())]
        );
        assert_eq!(
            to_set_for(true, true, |_| false),
            vec![
                (DMABUF, "1".to_string()),
                (GSK_RENDERER, "cairo".to_string()),
            ]
        );
    }

    #[test]
    fn flips_cpu_rendering_after_a_crashed_start() {
        assert_eq!(after_crash(true, true), Some(false));
        assert_eq!(after_crash(true, false), Some(true));
        assert_eq!(after_crash(false, true), None);
        let dir =
            std::env::temp_dir().join(format!("soundscape-desktop-guard-{}", std::process::id()));
        let saved = std::cell::Cell::new(None);
        assert!(guard(Some(&dir), true, |now| saved.set(Some(now))));
        assert!(starting_marker(&dir).exists());
        assert_eq!(saved.get(), None);
        assert!(!guard(Some(&dir), true, |now| saved.set(Some(now))));
        assert_eq!(saved.get(), Some(false));
        settled(Some(&dir));
        assert!(!starting_marker(&dir).exists());
        assert!(guard(Some(&dir), true, |_| {}));
        settled(Some(&dir));
        let _ = std::fs::remove_dir(&dir);
        assert!(!guard(None, false, |_| {}));
    }

    #[test]
    fn settles_sooner_after_the_first_paint() {
        let start = std::time::Instant::now();
        let initial = Some(start + SETTLED_AFTER);
        assert_eq!(settle_deadline(initial, start, false), initial);
        let after_paint = start + std::time::Duration::from_millis(500);
        let shorter = settle_deadline(initial, after_paint, true).unwrap();
        assert_eq!(shorter, after_paint + SETTLED_AFTER_PAINT);
        let later = after_paint + std::time::Duration::from_secs(1);
        assert_eq!(settle_deadline(Some(shorter), later, true), Some(shorter));
        assert_eq!(settle_deadline(None, later, true), None);
    }
}
