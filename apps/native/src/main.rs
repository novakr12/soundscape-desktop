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
    soundscape_core::native::setup_gstreamer();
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
