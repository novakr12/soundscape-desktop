#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod mini_draw;
mod mini_window;
mod parent;

use soundscape_core::host::{Manager, async_runtime};
use soundscape_core::instance::{self, Claim};
#[cfg(target_os = "linux")]
use winit::platform::wayland::WindowAttributesExtWayland;
#[cfg(target_os = "linux")]
use winit::platform::x11::WindowAttributesExtX11;
use winit::window::{Icon, WindowAttributes};

#[cfg(target_os = "linux")]
const APP_ID: &str = soundscape_core::IDENTIFIER;

#[cfg(target_os = "linux")]
pub fn named(attributes: WindowAttributes, instance: &str) -> WindowAttributes {
    let attributes = WindowAttributesExtWayland::with_name(attributes, APP_ID, instance);
    WindowAttributesExtX11::with_name(attributes, APP_ID, instance)
}

#[cfg(not(target_os = "linux"))]
pub fn named(attributes: WindowAttributes, _instance: &str) -> WindowAttributes {
    attributes
}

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

pub fn window_icon(accent: Option<u32>) -> Option<Icon> {
    soundscape_core::tray::window_picture(accent)
        .and_then(|shown| Icon::from_rgba(shown.rgba, shown.width, shown.height).ok())
}

fn main() {
    #[cfg(target_os = "windows")]
    setup_gstreamer();
    soundscape_core::notify::set_process_aumid();
    let args: Vec<String> = std::env::args().collect();
    let background = args
        .iter()
        .any(|arg| arg == soundscape_core::autostart::BACKGROUND_FLAG);
    let waiting: std::sync::Arc<std::sync::OnceLock<soundscape_core::host::AppHandle>> =
        Default::default();
    let caller = waiting.clone();
    let instance = match async_runtime::block_on(instance::claim(Box::new(move || {
        if let Some(app) = caller.get() {
            soundscape_core::show(app);
        }
    }))) {
        Claim::Running(remote) => {
            if !background {
                async_runtime::block_on(instance::wake(&remote));
            }
            return;
        }
        Claim::First(guard) => guard,
    };
    let dir = soundscape_core::config_dir()
        .unwrap_or_else(|| std::env::temp_dir().join(soundscape_core::IDENTIFIER));
    let saved = soundscape_core::config::Config::load(&dir);
    let running = soundscape_core::host::Running {
        cpu_rendering: saved.cpu_rendering,
        faster_scripts: saved.faster_scripts,
    };
    let (stop, stopped) = std::sync::mpsc::channel();
    #[cfg(target_os = "linux")]
    {
        let quitter = stop.clone();
        if let Ok(mut signals) = signal_hook::iterator::Signals::new([
            signal_hook::consts::SIGTERM,
            signal_hook::consts::SIGINT,
            signal_hook::consts::SIGHUP,
        ]) {
            std::thread::spawn(move || {
                if signals.forever().next().is_some() {
                    let _ = quitter.send(());
                }
            });
        }
    }
    let host = parent::WindowHost::new(waiting.clone(), stop, running);
    let app = soundscape_core::launch(Box::new(host.clone()), dir);
    let _ = waiting.set(app.clone());
    if !soundscape_core::starts_hidden(&args, &app.state::<soundscape_core::AppState>().config()) {
        soundscape_core::show(&app);
    }
    let _ = stopped.recv();
    soundscape_core::shutdown(&app);
    host.stop_window();
    if let Some(guard) = instance {
        async_runtime::block_on(instance::release(guard));
    }
}
