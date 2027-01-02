use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const ICON_SVG: &str = include_str!("../../../../icons/icon.svg");
pub(super) const OVERRIDE_MARKER: &str = "X-Soundscape-Icon-Override=true";

static LAUNCHER_LOCK: Mutex<()> = Mutex::new(());
static LAUNCHER_GEN: AtomicU64 = AtomicU64::new(0);

fn shade(hex: u32, darker: bool) -> String {
    let channels = [(hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff].map(|c| {
        if darker {
            (c * 8 + 5) / 10
        } else {
            (c * 7 + 255 * 3 + 5) / 10
        }
    });
    format!("#{:02x}{:02x}{:02x}", channels[0], channels[1], channels[2])
}

fn replace_ascii_ignore_case(haystack: &str, needle: &str, replacement: &str) -> String {
    let lower_haystack = haystack.to_ascii_lowercase();
    let lower_needle = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut start = 0;
    while let Some(offset) = lower_haystack[start..].find(&lower_needle) {
        let idx = start + offset;
        out.push_str(&haystack[start..idx]);
        out.push_str(replacement);
        start = idx + needle.len();
    }
    out.push_str(&haystack[start..]);
    out
}

pub(super) fn tinted_svg(accent: u32) -> String {
    let step1 = replace_ascii_ignore_case(ICON_SVG, "#05B851", &shade(accent, true));
    replace_ascii_ignore_case(&step1, "#00FF66", &shade(accent, false))
}

pub(super) fn rewrite_desktop_entry(template: &str, icon_path: &Path) -> String {
    let icon_line = format!("Icon={}", icon_path.display());
    let mut lines = Vec::new();
    let mut replaced_icon = false;
    let mut has_marker = false;

    for raw in template.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.starts_with("Icon=") {
            lines.push(icon_line.clone());
            replaced_icon = true;
        } else {
            if line == OVERRIDE_MARKER {
                has_marker = true;
            }
            lines.push(line.to_string());
        }
    }
    if !replaced_icon {
        lines.push(icon_line);
    }
    if !has_marker {
        lines.push(OVERRIDE_MARKER.to_string());
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn is_flatpak_export_dir(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.contains("flatpak/exports")
}

fn find_system_desktop(data_home: &Path, system_dirs: &[PathBuf], app_id: &str) -> Option<String> {
    let rel = format!("applications/{app_id}.desktop");
    for root in system_dirs {
        if root == data_home || is_flatpak_export_dir(root) {
            continue;
        }
        let candidate = root.join(&rel);
        if let Ok(content) = fs::read_to_string(&candidate) {
            return Some(content);
        }
    }
    None
}

fn has_other_svg_files(icon_dir: &Path, keep: &Path) -> bool {
    let Ok(entries) = fs::read_dir(icon_dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        path.extension().and_then(|e| e.to_str()) == Some("svg") && path != keep
    })
}

pub(super) fn sync_launcher_icon_in(
    data_home: &Path,
    system_dirs: &[PathBuf],
    app_id: &str,
    dir_name: &str,
    accent: Option<u32>,
) -> bool {
    let Some(system_desktop) = find_system_desktop(data_home, system_dirs, app_id) else {
        return false;
    };

    let apps_dir = data_home.join("applications");
    let launcher_path = apps_dir.join(format!("{app_id}.desktop"));
    let icon_dir = data_home.join("icons").join(dir_name);

    let Some(hex) = accent else {
        let mut changed = false;
        if let Ok(existing) = fs::read_to_string(&launcher_path) {
            let icon_dir_str = icon_dir.to_string_lossy();
            if (existing.contains(OVERRIDE_MARKER) || existing.contains(icon_dir_str.as_ref()))
                && fs::remove_file(&launcher_path).is_ok()
            {
                changed = true;
            }
        }
        if icon_dir.exists() && fs::remove_dir_all(&icon_dir).is_ok() {
            changed = true;
        }
        return changed;
    };

    if launcher_path.exists() {
        let owned = fs::read_to_string(&launcher_path).is_ok_and(|existing| {
            let icon_dir_str = icon_dir.to_string_lossy();
            existing.contains(OVERRIDE_MARKER) || existing.contains(icon_dir_str.as_ref())
        });
        if !owned {
            return false;
        }
    }

    let svg_path = icon_dir.join(format!("{dir_name}-{hex:06x}.svg"));
    let svg_content = tinted_svg(hex);
    let desktop_content = rewrite_desktop_entry(&system_desktop, &svg_path);

    let svg_matches = fs::read_to_string(&svg_path).is_ok_and(|c| c == svg_content);
    let desktop_matches = fs::read_to_string(&launcher_path).is_ok_and(|c| c == desktop_content);
    if svg_matches && desktop_matches && !has_other_svg_files(&icon_dir, &svg_path) {
        return false;
    }

    if fs::create_dir_all(&icon_dir).is_err() || fs::create_dir_all(&apps_dir).is_err() {
        return false;
    }

    let prefix = format!("{dir_name}-");
    if let Ok(entries) = fs::read_dir(&icon_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path != svg_path && name.starts_with(&prefix) && name.ends_with(".svg") {
                let _ = fs::remove_file(path);
            }
        }
    }

    let wrote_svg = fs::write(&svg_path, svg_content).is_ok();
    let wrote_desktop = fs::write(&launcher_path, desktop_content).is_ok();
    wrote_svg || wrote_desktop
}

fn resolve_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
}

fn resolve_system_data_dirs(data_home: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(raw) = std::env::var_os("XDG_DATA_DIRS") {
        for part in std::env::split_paths(&raw) {
            if part.is_absolute()
                && part != data_home
                && !is_flatpak_export_dir(&part)
                && !dirs.contains(&part)
            {
                dirs.push(part);
            }
        }
    }
    for fallback in ["/usr/local/share", "/usr/share"] {
        let path = PathBuf::from(fallback);
        if !dirs.contains(&path) {
            dirs.push(path);
        }
    }
    dirs
}

fn sync_launcher_icon_locked(app_id: &str, dir_name: &str, accent: Option<u32>) {
    if crate::autostart::in_flatpak() {
        return;
    }
    let Some(data_home) = resolve_data_home() else {
        return;
    };
    let system_dirs = resolve_system_data_dirs(&data_home);
    if sync_launcher_icon_in(&data_home, &system_dirs, app_id, dir_name, accent) {
        let apps_dir = data_home.join("applications");
        let _ = Command::new("update-desktop-database")
            .arg(&apps_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

pub fn sync_launcher_icon(app_id: &str, dir_name: &str, accent: Option<u32>) {
    let _guard = LAUNCHER_LOCK.lock().unwrap_or_else(|err| err.into_inner());
    sync_launcher_icon_locked(app_id, dir_name, accent);
}

pub fn schedule_launcher_icon(
    app_id: &'static str,
    dir_name: &'static str,
    accent: Option<u32>,
    delay: Duration,
) {
    let generation = LAUNCHER_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    crate::host::async_runtime::spawn(async move {
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        if LAUNCHER_GEN.load(Ordering::Acquire) != generation {
            return;
        }
        let _ = tokio::task::spawn_blocking(move || {
            let _guard = LAUNCHER_LOCK.lock().unwrap_or_else(|err| err.into_inner());
            if LAUNCHER_GEN.load(Ordering::Acquire) == generation {
                sync_launcher_icon_locked(app_id, dir_name, accent);
            }
        })
        .await;
    });
}
