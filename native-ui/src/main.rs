#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod api;
mod app;
mod canvas;
mod covers;
mod desktop;
mod drag_list;
#[cfg(not(target_os = "windows"))]
mod gpu_env;
mod icons;
mod motion;
mod one_line;
mod smooth_scroll;
mod theme;
mod virtual_list;

use app::App;
use iced::window;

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

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn return_large_buffers_when_freed() {
    const LARGE_BUFFER_BYTES: libc::c_int = 256 * 1024;
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, LARGE_BUFFER_BYTES);
    }
}

fn main() -> iced::Result {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    return_large_buffers_when_freed();
    #[cfg(target_os = "windows")]
    setup_gstreamer();
    #[cfg(not(target_os = "windows"))]
    gpu_env::trim_unused_drivers();

    let Some(_primary) = desktop::try_claim_primary() else {
        return Ok(());
    };

    iced::daemon(App::boot, App::update, App::view)
        .title(App::title)
        .theme(App::window_theme)
        .subscription(App::subscription)
        .antialiasing(true)
        .run()
}
