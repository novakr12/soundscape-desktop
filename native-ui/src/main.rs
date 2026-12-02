#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod api;
mod app;
mod canvas;
mod covers;
mod desktop;
mod icons;
mod one_line;
mod smooth_scroll;
mod theme;

use app::App;
use iced::{Size, window};

#[cfg(target_os = "windows")]
fn setup_gstreamer() {
    if std::env::var_os("GST_PLUGIN_PATH_1_0").is_some() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let plugins = dir.join("gstreamer-plugins");
    if !plugins.is_dir() {
        return;
    }
    unsafe {
        std::env::set_var("GST_PLUGIN_PATH_1_0", &plugins);
        std::env::set_var("GST_PLUGIN_SYSTEM_PATH_1_0", plugins);
        std::env::set_var("GST_REGISTRY_FORK", "no");
    }
    if std::env::var_os("GST_REGISTRY_1_0").is_none()
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        let registry_dir = std::path::PathBuf::from(local).join(soundscape_core::IDENTIFIER);
        let _ = std::fs::create_dir_all(&registry_dir);
        unsafe {
            std::env::set_var("GST_REGISTRY_1_0", registry_dir.join("gst-registry.bin"));
        }
    }
}

pub fn app_icon(accent: Option<u32>) -> Option<window::Icon> {
    let icon = soundscape_core::tray::window_picture(accent)?;
    window::icon::from_rgba(icon.rgba, icon.width, icon.height).ok()
}

fn saved_window_size(config: &soundscape_core::config::Config) -> Size {
    let (w, h) = config.window_size.unwrap_or((1100, 720));
    Size::new((w.clamp(760, 3840)) as f32, (h.clamp(520, 2160)) as f32)
}

#[cfg(not(target_os = "windows"))]
fn skip_unneeded_vulkan() {
    if std::env::var_os("VK_LOADER_DRIVERS_DISABLE").is_none() {
        let skip = vulkan_drivers_to_skip(&gpu_vendors());
        unsafe {
            std::env::set_var("VK_LOADER_DRIVERS_DISABLE", skip);
        }
    }
}

#[cfg(not(target_os = "windows"))]
const AMD_PCI_VENDOR: &str = "0x1002";

#[cfg(not(target_os = "windows"))]
fn gpu_vendors() -> Vec<String> {
    std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|card| std::fs::read_to_string(card.path().join("device/vendor")).ok())
        .map(|vendor| vendor.trim().to_string())
        .collect()
}

#[cfg(not(target_os = "windows"))]
fn vulkan_drivers_to_skip(gpu_vendors: &[String]) -> String {
    let mut skip = vec!["*lvp*", "*dzn*", "*swiftshader*"];
    if !gpu_vendors.iter().any(|vendor| vendor == AMD_PCI_VENDOR) {
        skip.push("*radeon*");
    }
    skip.join(",")
}

fn main() -> iced::Result {
    #[cfg(target_os = "windows")]
    setup_gstreamer();
    #[cfg(not(target_os = "windows"))]
    skip_unneeded_vulkan();

    let Some(_primary) = desktop::try_claim_primary() else {
        return Ok(());
    };

    let dir = soundscape_core::config_dir()
        .unwrap_or_else(|| std::env::temp_dir().join(soundscape_core::IDENTIFIER));
    let config = soundscape_core::config::Config::load(&dir);
    let size = saved_window_size(&config);
    let started_hidden =
        std::env::args().any(|arg| arg == soundscape_core::autostart::BACKGROUND_FLAG);

    iced::application(App::boot, App::update, App::view)
        .title(App::title)
        .theme(App::theme)
        .subscription(App::subscription)
        .window(window::Settings {
            size,
            min_size: Some(Size::new(760.0, 520.0)),
            icon: app_icon(config.icon_accent),
            visible: !started_hidden,
            exit_on_close_request: false,
            ..window::Settings::default()
        })
        .run()
}

#[cfg(all(test, not(target_os = "windows")))]
mod tests {
    use super::*;

    #[test]
    fn skips_the_amd_driver_only_without_an_amd_gpu() {
        let nvidia = vulkan_drivers_to_skip(&["0x10de".into()]);
        assert!(nvidia.contains("*radeon*") && nvidia.contains("*lvp*"));
        let amd = vulkan_drivers_to_skip(&["0x10de".into(), AMD_PCI_VENDOR.into()]);
        assert!(!amd.contains("*radeon*") && amd.contains("*lvp*"));
    }
}
