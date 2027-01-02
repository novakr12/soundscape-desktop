use soundscape_protocol::Locked;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::ops::Deref;
#[cfg(not(target_os = "windows"))]
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use url::Url;

#[derive(Debug, Clone)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub type Reply = Box<dyn FnOnce(Option<String>) + Send>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Running {
    pub cpu_rendering: bool,
}

pub trait Host: Send + Sync {
    fn exists(&self, label: &str) -> bool;
    fn eval(&self, label: &str, script: String);
    fn evaluate(&self, label: &str, script: String, reply: Reply);
    fn show(&self, label: &str);
    fn hide(&self, label: &str);
    fn focus(&self, label: &str);
    fn close(&self, label: &str);
    fn is_visible(&self, label: &str) -> bool;
    fn url(&self, label: &str) -> Option<Url>;
    fn navigate(&self, label: &str, url: Url);
    fn open_window(&self, label: &str, page: &str, options: &WindowOptions) -> Result<()>;
    fn run_on_main(&self, work: Box<dyn FnOnce() + Send>);
    fn smooth_scrolling(&self, on: bool);
    fn keep_window(&self, _seconds: i64) {}
    fn running(&self) -> Running;
    fn restart(&self);
    fn exit(&self, code: i32);
    fn mini_view(&self, view: &crate::mini::MiniView);
    fn mini_problem(&self, problem: &str);
    fn icon(&self, _accent: Option<u32>) {}
    fn fullscreen(&self, _on: Option<bool>) {}
}

#[cfg(test)]
pub(crate) struct NoHost;

#[cfg(test)]
impl Host for NoHost {
    fn exists(&self, _: &str) -> bool {
        false
    }
    fn eval(&self, _: &str, _: String) {}
    fn evaluate(&self, _: &str, _: String, reply: Reply) {
        reply(None);
    }
    fn show(&self, _: &str) {}
    fn hide(&self, _: &str) {}
    fn focus(&self, _: &str) {}
    fn close(&self, _: &str) {}
    fn is_visible(&self, _: &str) -> bool {
        false
    }
    fn url(&self, _: &str) -> Option<Url> {
        None
    }
    fn navigate(&self, _: &str, _: Url) {}
    fn open_window(&self, _: &str, _: &str, _: &WindowOptions) -> Result<()> {
        Ok(())
    }
    fn run_on_main(&self, _: Box<dyn FnOnce() + Send>) {}
    fn smooth_scrolling(&self, _: bool) {}
    fn running(&self) -> Running {
        Running::default()
    }
    fn restart(&self) {}
    fn exit(&self, _: i32) {}
    fn mini_view(&self, _: &crate::mini::MiniView) {}
    fn mini_problem(&self, _: &str) {}
}

pub mod async_runtime {
    use super::*;

    pub use tokio::task::JoinHandle;

    pub fn runtime() -> &'static tokio::runtime::Runtime {
        static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
        RUNTIME.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .max_blocking_threads(4)
                .thread_keep_alive(std::time::Duration::from_secs(15))
                .thread_name("soundscape-tasks")
                .enable_all()
                .build()
                .expect("task runtime")
        })
    }

    pub fn spawn<F>(work: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        runtime().spawn(work)
    }

    pub fn block_on<F: Future>(work: F) -> F::Output {
        match tokio::runtime::Handle::try_current() {
            Ok(_) => tokio::task::block_in_place(|| runtime().block_on(work)),
            Err(_) => runtime().block_on(work),
        }
    }
}

struct Inner {
    host: Box<dyn Host>,
    states: Mutex<HashMap<TypeId, &'static (dyn Any + Send + Sync)>>,
}

#[derive(Clone)]
pub struct AppHandle {
    inner: Arc<Inner>,
}

impl AppHandle {
    pub fn new(host: Box<dyn Host>) -> AppHandle {
        AppHandle {
            inner: Arc::new(Inner {
                host,
                states: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn host(&self) -> &dyn Host {
        self.inner.host.as_ref()
    }

    pub fn restart(&self) {
        self.inner.host.restart();
    }

    pub fn exit(&self, code: i32) {
        self.inner.host.exit(code);
    }

    pub fn run_on_main_thread<F: FnOnce() + Send + 'static>(&self, work: F) -> Result<()> {
        self.inner.host.run_on_main(Box::new(work));
        Ok(())
    }
}

pub struct State<'a, T: 'static>(&'a T);

impl<T: 'static> Deref for State<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0
    }
}

pub trait Manager {
    fn app_handle(&self) -> &AppHandle;

    fn state<T: Send + Sync + 'static>(&self) -> State<'static, T> {
        self.try_state::<T>().expect("state was not managed")
    }

    fn try_state<T: Send + Sync + 'static>(&self) -> Option<State<'static, T>> {
        let states = self.app_handle().inner.states.locked();
        let found: &'static (dyn Any + Send + Sync) = *states.get(&TypeId::of::<T>())?;
        found.downcast_ref::<T>().map(State)
    }

    fn manage<T: Send + Sync + 'static>(&self, value: T) -> bool {
        let mut states = self.app_handle().inner.states.locked();
        if states.contains_key(&TypeId::of::<T>()) {
            return false;
        }
        let kept: &'static T = Box::leak(Box::new(value));
        states.insert(TypeId::of::<T>(), kept);
        true
    }

    fn get_webview_window(&self, label: &str) -> Option<WebviewWindow> {
        let app = self.app_handle();
        app.inner.host.exists(label).then(|| WebviewWindow {
            app: app.clone(),
            label: label.to_string(),
        })
    }
}

impl Manager for AppHandle {
    fn app_handle(&self) -> &AppHandle {
        self
    }
}

#[derive(Clone)]
pub struct WebviewWindow {
    app: AppHandle,
    label: String,
}

impl WebviewWindow {
    pub fn label(&self) -> &str {
        &self.label
    }

    fn host(&self) -> &dyn Host {
        self.app.host()
    }

    pub fn eval(&self, script: impl Into<String>) -> Result<()> {
        self.host().eval(&self.label, script.into());
        Ok(())
    }

    pub fn show(&self) -> Result<()> {
        self.host().show(&self.label);
        Ok(())
    }

    pub fn hide(&self) -> Result<()> {
        self.host().hide(&self.label);
        Ok(())
    }

    pub fn set_focus(&self) -> Result<()> {
        self.host().focus(&self.label);
        Ok(())
    }

    pub fn is_visible(&self) -> Result<bool> {
        Ok(self.host().is_visible(&self.label))
    }

    pub fn close(&self) -> Result<()> {
        self.host().close(&self.label);
        Ok(())
    }

    pub fn url(&self) -> Result<Url> {
        self.host()
            .url(&self.label)
            .ok_or_else(|| Error("no page".into()))
    }

    pub fn navigate(&self, url: Url) -> Result<()> {
        self.host().navigate(&self.label, url);
        Ok(())
    }

    pub fn evaluate(&self, script: impl Into<String>, reply: Reply) {
        self.host().evaluate(&self.label, script.into(), reply);
    }
}

impl Manager for WebviewWindow {
    fn app_handle(&self) -> &AppHandle {
        &self.app
    }
}

pub enum WebviewUrl {
    App(std::path::PathBuf),
}

#[derive(Clone, Debug, Default)]
pub struct WindowOptions {
    pub title: String,
    pub width: f64,
    pub height: f64,
    pub resizable: bool,
    pub always_on_top: bool,
}

pub struct WebviewWindowBuilder {
    app: AppHandle,
    label: String,
    page: String,
    options: WindowOptions,
}

impl WebviewWindowBuilder {
    pub fn new<M: Manager>(
        manager: &M,
        label: impl Into<String>,
        url: WebviewUrl,
    ) -> WebviewWindowBuilder {
        let WebviewUrl::App(path) = url;
        let page = path.to_string_lossy().into_owned();
        WebviewWindowBuilder {
            app: manager.app_handle().clone(),
            label: label.into(),
            page,
            options: WindowOptions {
                resizable: true,
                width: 800.0,
                height: 600.0,
                ..WindowOptions::default()
            },
        }
    }

    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.options.title = title.into();
        self
    }

    pub fn inner_size(mut self, width: f64, height: f64) -> Self {
        self.options.width = width;
        self.options.height = height;
        self
    }

    pub fn min_inner_size(self, _: f64, _: f64) -> Self {
        self
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.options.resizable = resizable;
        self
    }

    pub fn always_on_top(mut self, on_top: bool) -> Self {
        self.options.always_on_top = on_top;
        self
    }

    pub fn build(self) -> Result<WebviewWindow> {
        self.app
            .host()
            .open_window(&self.label, &self.page, &self.options)?;
        Ok(WebviewWindow {
            app: self.app,
            label: self.label,
        })
    }
}

pub const APP_ID: &str = "io.github.novakr12.SoundscapeDesktop";

#[cfg(not(target_os = "windows"))]
pub fn open_url(url: &str) -> std::result::Result<(), String> {
    Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "windows")]
pub fn open_url(url: &str) -> std::result::Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecuteW failed ({})", result as isize))
    }
}
