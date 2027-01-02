use crate::{font, host};
use soundscape_protocol::Locked;
use soundscape_protocol::{self as ipc, FromWindow, Start, ToWindow};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOWMAXIMIZED, ShowWindow};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Fullscreen, Icon, Theme as WinitTheme, Window, WindowAttributes, WindowId};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PageLoadEvent, Theme as WryTheme, WebContext, WebView,
    WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows,
};

const ICON_PNG: &[u8] = include_bytes!("../../../icons/128x128.png");
const POLL_EVERY: Duration = Duration::from_millis(400);
const REVEAL_LIMIT: Duration = Duration::from_secs(1);
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(3);
const WINDOW_KEY_PREFIX: &str = "soundscape-window-key ";
const WINDOWS_BROWSER_ARGS: &str = "--disable-features=HardwareMediaKeyHandling,msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

const WINDOWS_BRIDGE: &str = r#"(() => {
  if (window.top !== window) return;
  const postKey = (name) => {
    if (window.ipc && typeof window.ipc.postMessage === "function") {
      window.ipc.postMessage("soundscape-window-key " + name);
    }
  };
  window.addEventListener(
    "keydown",
    (event) => {
      if (event.defaultPrevented) return;
      if (event.key === "F11" && !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey) {
        event.preventDefault();
        postKey("fullscreen");
      } else if (
        event.ctrlKey &&
        !event.altKey &&
        !event.shiftKey &&
        !event.metaKey &&
        (event.key === "m" || event.key === "M")
      ) {
        event.preventDefault();
        postKey("mini");
      } else if (
        event.ctrlKey &&
        !event.altKey &&
        !event.shiftKey &&
        !event.metaKey &&
        event.key === ","
      ) {
        event.preventDefault();
        postKey("settings");
      } else if (
        event.altKey &&
        !event.ctrlKey &&
        !event.shiftKey &&
        !event.metaKey &&
        event.key === "Home"
      ) {
        event.preventDefault();
        postKey("home");
      } else if (
        event.altKey &&
        !event.ctrlKey &&
        !event.shiftKey &&
        !event.metaKey &&
        event.key === "ArrowLeft"
      ) {
        event.preventDefault();
        history.back();
      } else if (
        event.altKey &&
        !event.ctrlKey &&
        !event.shiftKey &&
        !event.metaKey &&
        event.key === "ArrowRight"
      ) {
        event.preventDefault();
        history.forward();
      }
    },
    true,
  );
  const pushHistory = () => {
    const nav = window.navigation;
    const state = {
      back: Boolean(nav && nav.canGoBack),
      forward: Boolean(nav && nav.canGoForward),
    };
    window.soundscapeDesktopHistory = state;
    window.dispatchEvent(new CustomEvent("soundscape-desktop-history", { detail: state }));
  };
  pushHistory();
  if (window.navigation && typeof window.navigation.addEventListener === "function") {
    window.navigation.addEventListener("currententrychange", pushHistory);
  }
})();"#;

enum Wake {
    Call(host::Call),
    Key(String),
    Title(String),
    PageUrl(String),
    PageLoaded(String),
    Playing(bool),
    Quit,
}

struct ReplyGuard(Option<host::Reply>);

impl Drop for ReplyGuard {
    fn drop(&mut self) {
        if let Some(reply) = self.0.take() {
            reply(None);
        }
    }
}

fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .map(|dir| dir.join(soundscape_protocol::IDENTIFIER).join("webview2"))
        .or_else(|| soundscape_protocol::config_dir().map(|dir| dir.join("webview2")))
}

fn backdrop_u8(dark: bool) -> (u8, u8, u8, u8) {
    let [r, g, b, a] = soundscape_protocol::theme::backdrop_rgba(dark);
    (
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
        (a * 255.0).round() as u8,
    )
}

fn wry_theme(dark: bool) -> WryTheme {
    if dark {
        WryTheme::Dark
    } else {
        WryTheme::Light
    }
}

fn winit_theme(dark: bool) -> WinitTheme {
    if dark {
        WinitTheme::Dark
    } else {
        WinitTheme::Light
    }
}

fn clean_font(raw: Option<String>) -> Option<String> {
    raw.map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("sans-serif"))
}

fn window_icon(accent: Option<u32>) -> Option<Icon> {
    let decoder = png::Decoder::new(std::io::Cursor::new(ICON_PNG));
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    if frame.color_type != png::ColorType::Rgba || frame.bit_depth != png::BitDepth::Eight {
        return None;
    }
    pixels.truncate(frame.buffer_size());
    if let Some(accent) = accent {
        soundscape_protocol::tint(&mut pixels, accent);
    }
    Icon::from_rgba(pixels, frame.width, frame.height).ok()
}

fn attributes(size: Option<PhysicalSize<u32>>, icon: Option<u32>, dark: bool) -> WindowAttributes {
    let mut attrs = Window::default_attributes()
        .with_title("Soundscape")
        .with_visible(false)
        .with_maximized(false)
        .with_min_inner_size(LogicalSize::new(380.0, 480.0))
        .with_theme(Some(winit_theme(dark)))
        .with_window_icon(window_icon(icon));
    attrs = match size {
        Some(size) => attrs.with_inner_size(size),
        None => attrs.with_inner_size(LogicalSize::new(1200.0, 820.0)),
    };
    attrs
}

fn show_maximized(window: &Window) -> bool {
    if let Ok(handle) = window.window_handle()
        && let RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        unsafe {
            ShowWindow(win32.hwnd.get() as HWND, SW_SHOWMAXIMIZED);
        }
        true
    } else {
        false
    }
}

fn should_reveal_on_load(url: &str) -> bool {
    !url.is_empty() && url != "about:blank"
}

fn setup_url() -> String {
    soundscape_protocol::setup::page("", None).to_string()
}

fn classify_navigation(server: &Mutex<Option<Url>>, out: &host::Out, raw_url: &str) -> bool {
    use soundscape_protocol::server::{Navigation, classify};

    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    if soundscape_protocol::setup::asked(&parsed).is_some() {
        host::tell(
            out,
            &FromWindow::Follow {
                url: raw_url.to_string(),
            },
        );
        return false;
    }
    let current = server.locked().clone();
    match classify(current.as_ref(), &parsed) {
        Navigation::Allow => true,
        Navigation::Block => false,
        Navigation::AppSettings | Navigation::Connected { .. } | Navigation::External => {
            host::tell(
                out,
                &FromWindow::Follow {
                    url: raw_url.to_string(),
                },
            );
            false
        }
    }
}

struct Shell {
    window: Window,
    context: WebContext,
    webview: Option<WebView>,
    server: Arc<Mutex<Option<Url>>>,
    out: host::Out,
    link: host::Link,
    proxy: EventLoopProxy<Wake>,
    dark: bool,
    desktop_font: Option<String>,
    native_code: Option<String>,
    size: PhysicalSize<u32>,
    maximized: bool,
    hidden: bool,
    keep_window: i64,
    lingering: Option<Instant>,
    asked_playing: Option<Instant>,
    silent: bool,
    reveal_by: Option<Instant>,
    failed: bool,
}

impl Shell {
    fn build_webview(&mut self, initial_url: &str, focused: bool) -> bool {
        let mut builder = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_url(initial_url)
            .with_focused(focused)
            .with_background_color(backdrop_u8(self.dark))
            .with_autoplay(true)
            .with_clipboard(true)
            .with_theme(wry_theme(self.dark))
            .with_additional_browser_args(WINDOWS_BROWSER_ARGS)
            .with_initialization_script(soundscape_protocol::same_window_script())
            .with_initialization_script(WINDOWS_BRIDGE)
            .with_initialization_script(font::page_script(self.desktop_font.as_deref()));
        if let Some(native) = self.native_code.as_deref() {
            builder = builder.with_initialization_script(native);
        }

        let ipc_proxy = self.proxy.clone();
        let ipc_out = self.out.clone();
        let ipc_server = self.server.clone();
        builder = builder.with_ipc_handler(move |request| {
            let body = request.body();
            if let Some(key) = body.strip_prefix(WINDOW_KEY_PREFIX) {
                let _ = ipc_proxy.send_event(Wake::Key(key.to_string()));
                return;
            }
            if body.starts_with(soundscape_protocol::NATIVE_ASKED)
                && let Ok(source) = Url::parse(&request.uri().to_string())
                && ipc_server
                    .locked()
                    .as_ref()
                    .is_some_and(|server| server.origin() == source.origin())
            {
                host::tell(
                    &ipc_out,
                    &FromWindow::Page {
                        message: body.to_string(),
                    },
                );
            }
        });

        let nav_out = self.out.clone();
        let nav_server = self.server.clone();
        builder = builder
            .with_navigation_handler(move |url| classify_navigation(&nav_server, &nav_out, &url));

        let new_out = self.out.clone();
        let new_server = self.server.clone();
        let new_proxy = self.proxy.clone();
        builder = builder.with_new_window_req_handler(move |raw_url, _features| {
            if let Ok(parsed) = Url::parse(&raw_url)
                && parsed.scheme() != "about"
            {
                if soundscape_protocol::setup::asked(&parsed).is_some() {
                    host::tell(&new_out, &FromWindow::Follow { url: raw_url });
                } else {
                    let current = new_server.locked().clone();
                    match soundscape_protocol::server::classify(current.as_ref(), &parsed) {
                        soundscape_protocol::server::Navigation::Allow => {
                            let _ = new_proxy.send_event(Wake::Call(host::Call::Navigate(parsed)));
                        }
                        soundscape_protocol::server::Navigation::Block => {}
                        _ => {
                            host::tell(&new_out, &FromWindow::Follow { url: raw_url });
                        }
                    }
                }
            }
            NewWindowResponse::Deny
        });

        let title_proxy = self.proxy.clone();
        builder = builder.with_document_title_changed_handler(move |title| {
            let _ = title_proxy.send_event(Wake::Title(title));
        });

        let load_proxy = self.proxy.clone();
        builder = builder.with_on_page_load_handler(move |event, url| match event {
            PageLoadEvent::Started => {
                let _ = load_proxy.send_event(Wake::PageUrl(url));
            }
            PageLoadEvent::Finished => {
                let _ = load_proxy.send_event(Wake::PageLoaded(url));
            }
        });

        match builder.build(&self.window) {
            Ok(webview) => {
                self.webview = Some(webview);
                true
            }
            Err(error) => {
                eprintln!("WebView2 runtime is missing or failed to initialize: {error}");
                false
            }
        }
    }

    fn note_size(&mut self) {
        if self.hidden
            || self.reveal_by.is_some()
            || self.window.fullscreen().is_some()
            || self.window.is_minimized() == Some(true)
        {
            return;
        }
        let inner = self.window.inner_size();
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let maximized = self.window.is_maximized();
        self.maximized = maximized;
        if !maximized {
            self.size = inner;
        }
    }

    fn remember_window(&mut self) {
        self.note_size();
        self.link.send(FromWindow::WindowState {
            width: self.size.width,
            height: self.size.height,
            maximized: self.maximized,
        });
    }

    fn note_url(&self) {
        if let Some(raw) = self.webview.as_ref().and_then(|webview| webview.url().ok())
            && let Ok(parsed) = Url::parse(&raw)
        {
            self.link.url(&parsed);
        }
    }

    fn finished(&mut self) -> bool {
        let due = self.hidden
            && self.keep_window != soundscape_protocol::KEEP_WINDOW_ALWAYS
            && self.lingering.is_some_and(|since| {
                Instant::now() >= since + Duration::from_secs(self.keep_window.max(0) as u64)
            });
        if !due || self.silent {
            return due;
        }
        if let Some(asked) = self.asked_playing {
            return asked.elapsed() >= ANSWER_LIMIT;
        }
        self.asked_playing = Some(Instant::now());
        let proxy = self.proxy.clone();
        let sent = self.webview.as_ref().is_some_and(|webview| {
            webview
                .evaluate_script_with_callback(host::PLAYING, move |raw| {
                    let _ = proxy.send_event(Wake::Playing(raw.trim() == "true"));
                })
                .is_ok()
        });
        !sent
    }

    fn heard_playing(&mut self, playing: bool) {
        if self.asked_playing.take().is_none() {
            return;
        }
        if playing {
            self.lingering = Some(Instant::now() + ANSWER_LIMIT);
        } else {
            self.silent = true;
        }
    }

    fn show_window(&mut self) {
        self.lingering = None;
        self.asked_playing = None;
        self.silent = false;
        self.reveal_by = None;
        self.hidden = false;
        self.link.hidden(false);
        if let Some(webview) = &self.webview {
            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Normal);
            let _ = webview.set_visible(true);
        }
        let want_maximized = self.maximized && self.window.fullscreen().is_none();
        let shown_maximized = want_maximized && show_maximized(&self.window);
        self.window.set_visible(true);
        if want_maximized && !shown_maximized {
            self.window.set_maximized(true);
        }
        self.window.set_minimized(false);
        self.window.focus_window();
        if let Some(webview) = &self.webview {
            let _ = webview.focus();
        }
    }

    fn hide_window(&mut self) {
        self.remember_window();
        self.reveal_by = None;
        self.hidden = true;
        self.link.hidden(true);
        self.lingering = Some(Instant::now());
        self.asked_playing = None;
        self.silent = false;
        self.window.set_visible(false);
        if let Some(webview) = &self.webview {
            let _ = webview.set_visible(false);
            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
        }
    }

    fn set_native(&mut self, script: Option<String>) {
        if self.native_code == script {
            return;
        }
        self.native_code = script;
        let current = self
            .webview
            .as_ref()
            .and_then(|webview| webview.url().ok())
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| "about:blank".to_string());
        self.webview.take();
        let focused = !self.hidden && self.reveal_by.is_none();
        if !self.build_webview(&current, focused) {
            self.failed = true;
        }
    }

    fn set_fullscreen(&self, on: Option<bool>) {
        let next = on.unwrap_or_else(|| self.window.fullscreen().is_none());
        self.window
            .set_fullscreen(next.then_some(Fullscreen::Borderless(None)));
        if let Some(webview) = &self.webview {
            let _ = webview.evaluate_script(&format!(
                "window.dispatchEvent(new CustomEvent(\"soundscape-fullscreen\", {{ detail: {next} }})), undefined"
            ));
        }
    }

    fn handle_key(&self, key: &str) {
        match key {
            "fullscreen" => self.set_fullscreen(None),
            "mini" => self.link.send(FromWindow::Shortcut {
                name: "mini".into(),
            }),
            "settings" => self.link.send(FromWindow::Shortcut {
                name: "settings".into(),
            }),
            "home" => {
                let server = self.server.locked().clone();
                if let (Some(server), Some(webview)) = (server, &self.webview) {
                    let _ = webview.load_url(server.as_str());
                }
            }
            _ => {}
        }
    }

    fn obey(&mut self, call: host::Call, event_loop: &ActiveEventLoop) {
        match call {
            host::Call::Eval(script) => {
                if let Some(webview) = &self.webview {
                    let _ = webview.evaluate_script(&script);
                }
            }
            host::Call::Evaluate(script, reply) => match &self.webview {
                Some(webview) => {
                    let callback_guard = Arc::new(Mutex::new(ReplyGuard(Some(reply))));
                    let _ = webview.evaluate_script_with_callback(&script, move |raw| {
                        let taken = callback_guard.lock().ok().and_then(|mut g| g.0.take());
                        if let Some(reply) = taken {
                            reply(host::json_text(&raw));
                        }
                    });
                }
                None => reply(None),
            },
            host::Call::Show => {
                if self.reveal_by.is_none() {
                    self.show_window();
                }
            }
            host::Call::Hide => self.hide_window(),
            host::Call::Focus => {
                if self.reveal_by.is_some() {
                    return;
                }
                if self.hidden {
                    self.show_window();
                } else {
                    self.window.set_minimized(false);
                    self.window.focus_window();
                    if let Some(webview) = &self.webview {
                        let _ = webview.focus();
                    }
                }
            }
            host::Call::Navigate(url) => {
                if let Some(webview) = &self.webview {
                    let _ = webview.load_url(url.as_str());
                }
            }
            host::Call::Server(server) => {
                *self.server.locked() = server.clone();
                *self.link.server.borrow_mut() = server;
            }
            host::Call::Native(script) => self.set_native(script),
            host::Call::Setup => {
                if let Some(webview) = &self.webview {
                    let _ = webview.load_url(&setup_url());
                }
                if self.reveal_by.is_none() {
                    self.show_window();
                }
            }
            host::Call::Smooth(_) => {}
            host::Call::KeepWindow(seconds) => self.keep_window = seconds,
            host::Call::Theme(dark) => {
                if soundscape_protocol::theme::chosen_dark(
                    std::env::var("SOUNDSCAPE_THEME").ok().as_deref(),
                )
                .is_none()
                {
                    self.dark = dark;
                    self.window.set_theme(Some(winit_theme(dark)));
                    if let Some(webview) = &self.webview {
                        let _ = webview.set_theme(wry_theme(dark));
                        let _ = webview.set_background_color(backdrop_u8(dark));
                    }
                }
            }
            host::Call::Font(family) => {
                if std::env::var_os("SOUNDSCAPE_FONT").is_none() && self.desktop_font != family {
                    self.desktop_font = family;
                    if let Some(webview) = &self.webview {
                        let _ = webview
                            .evaluate_script(&font::restyle_script(self.desktop_font.as_deref()));
                    }
                }
            }
            host::Call::Icon(accent) => self.window.set_window_icon(window_icon(accent)),
            host::Call::Fullscreen(on) => self.set_fullscreen(on),
            host::Call::Exit => self.quit(event_loop),
        }
    }

    fn quit(&mut self, event_loop: &ActiveEventLoop) {
        self.remember_window();
        self.reveal_by = None;
        self.hidden = true;
        self.window.set_visible(false);
        self.webview.take();
        self.lingering = None;
        self.link.send(FromWindow::Done);
        std::thread::spawn(|| {
            std::thread::sleep(SHUTDOWN_LIMIT);
            std::process::exit(0);
        });
        event_loop.exit();
    }
}

struct Launched {
    start: Start,
    out: host::Out,
    link: host::Link,
    server: Arc<Mutex<Option<Url>>>,
}

enum App {
    Starting(EventLoopProxy<Wake>, Box<Launched>),
    Running(Box<Shell>),
    Stopped,
}

impl App {
    fn start(
        event_loop: &ActiveEventLoop,
        proxy: EventLoopProxy<Wake>,
        launched: Launched,
    ) -> Box<Shell> {
        let start = launched.start;
        let dark = soundscape_protocol::theme::chosen_dark(
            std::env::var("SOUNDSCAPE_THEME").ok().as_deref(),
        )
        .unwrap_or(start.dark);
        let saved_size = start
            .size
            .filter(|(width, height)| *width >= 200 && *height >= 200)
            .map(|(width, height)| PhysicalSize::new(width, height));
        let window = event_loop
            .create_window(attributes(saved_size, start.icon, dark))
            .expect("window");
        let desktop_font =
            clean_font(std::env::var("SOUNDSCAPE_FONT").ok()).or_else(|| start.font.clone());
        let size = saved_size.unwrap_or_else(|| window.inner_size());
        let data = data_dir();
        if let Some(dir) = &data {
            let _ = std::fs::create_dir_all(dir);
        }
        let context = WebContext::new(data);
        let initial_url = Url::parse(&start.url)
            .map(|url| url.to_string())
            .unwrap_or_else(|_| setup_url());
        let mut shell = Box::new(Shell {
            window,
            context,
            webview: None,
            server: launched.server,
            out: launched.out,
            link: launched.link,
            proxy,
            dark,
            desktop_font,
            native_code: start.native,
            size,
            maximized: start.maximized,
            hidden: false,
            keep_window: start.keep_window,
            lingering: None,
            asked_playing: None,
            silent: false,
            reveal_by: None,
            failed: false,
        });
        if let Ok(parsed) = Url::parse(&initial_url) {
            shell.link.url(&parsed);
        }
        if shell.build_webview(&initial_url, false) {
            shell.link.hidden(false);
            shell.reveal_by = Some(Instant::now() + REVEAL_LIMIT);
        } else {
            shell.failed = true;
        }
        shell
    }

    fn begin(&mut self, event_loop: &ActiveEventLoop) {
        let App::Starting(proxy, launched) = std::mem::replace(self, App::Stopped) else {
            return;
        };
        *self = App::Running(App::start(event_loop, proxy, *launched));
    }

    fn end_if_finished(&mut self, event_loop: &ActiveEventLoop) {
        if let App::Running(shell) = self
            && (shell.failed || shell.finished())
        {
            shell.quit(event_loop);
        }
    }
}

struct Runner {
    app: App,
    next_poll: Instant,
}

impl ApplicationHandler<Wake> for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.app.begin(event_loop);
        self.app.end_if_finished(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        if let App::Starting(_, launched) = &self.app {
            if matches!(wake, Wake::Quit | Wake::Call(host::Call::Exit)) {
                launched.link.send(FromWindow::Done);
                event_loop.exit();
                return;
            }
            self.app.begin(event_loop);
        }
        if let App::Running(shell) = &mut self.app {
            match wake {
                Wake::Call(call) => shell.obey(call, event_loop),
                Wake::Key(key) => shell.handle_key(&key),
                Wake::Title(title) => {
                    let clean = if title.trim().is_empty() {
                        "Soundscape"
                    } else {
                        title.trim()
                    };
                    shell.window.set_title(clean);
                }
                Wake::PageUrl(raw) => {
                    if let Ok(parsed) = Url::parse(&raw) {
                        shell.link.url(&parsed);
                    }
                }
                Wake::PageLoaded(raw) => {
                    if let Ok(parsed) = Url::parse(&raw) {
                        shell.link.url(&parsed);
                    }
                    if shell.reveal_by.is_some() && should_reveal_on_load(&raw) {
                        shell.show_window();
                    }
                }
                Wake::Playing(playing) => shell.heard_playing(playing),
                Wake::Quit => shell.quit(event_loop),
            }
        }
        self.app.end_if_finished(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let App::Running(shell) = &mut self.app
            && shell.window.id() == id
        {
            match event {
                WindowEvent::CloseRequested => {
                    shell.hide_window();
                    shell.link.send(FromWindow::Close);
                }
                WindowEvent::Resized(_) => shell.note_size(),
                WindowEvent::Focused(true) => {
                    if let Some(webview) = &shell.webview {
                        let _ = webview.focus();
                    }
                }
                _ => {}
            }
        }
        self.app.end_if_finished(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let mut earliest: Option<Instant> = None;
        if let App::Running(shell) = &mut self.app {
            if shell.failed || shell.finished() {
                shell.quit(event_loop);
                return;
            }
            if let Some(at) = shell.reveal_by {
                if now >= at {
                    shell.show_window();
                } else {
                    earliest = Some(at);
                }
            }
            if !shell.hidden {
                if now >= self.next_poll {
                    shell.note_url();
                    self.next_poll = now + POLL_EVERY;
                }
                earliest =
                    Some(earliest.map_or(self.next_poll, |current| current.min(self.next_poll)));
            } else if shell.keep_window != soundscape_protocol::KEEP_WINDOW_ALWAYS
                && let Some(since) = shell.lingering
            {
                earliest = Some(match shell.asked_playing {
                    Some(asked) => asked + ANSWER_LIMIT,
                    None => since + Duration::from_secs(shell.keep_window.max(0) as u64),
                });
            }
        }
        event_loop.set_control_flow(match earliest {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}

fn protocol_out() -> host::Out {
    std::sync::Arc::new(std::sync::Mutex::new(Box::new(std::io::stdout())))
}

pub fn run() {
    let out = protocol_out();
    let mut input = std::io::BufReader::new(std::io::stdin());
    let start = loop {
        match ipc::read::<ToWindow>(&mut input) {
            None => return,
            Some(Some(ToWindow::Start(start))) => break start,
            Some(_) => {}
        }
    };
    let server = start
        .server
        .as_deref()
        .and_then(|text| Url::parse(text).ok());
    let link = host::Link::new(out.clone(), server.clone());
    let server = Arc::new(Mutex::new(server));

    let event_loop = EventLoop::<Wake>::with_user_event()
        .build()
        .expect("event loop");
    let proxy = event_loop.create_proxy();

    let listener = proxy.clone();
    let answers = out.clone();
    std::thread::spawn(move || {
        while let Some(message) = ipc::read::<ToWindow>(&mut input) {
            let Some(call) = message.and_then(|message| host::call_for(message, &answers)) else {
                continue;
            };
            if listener.send_event(Wake::Call(call)).is_err() {
                return;
            }
        }
        let _ = listener.send_event(Wake::Quit);
    });

    let mut runner = Runner {
        app: App::Starting(
            proxy,
            Box::new(Launched {
                start,
                out,
                link,
                server,
            }),
        ),
        next_poll: Instant::now() + POLL_EVERY,
    };
    if let Err(error) = event_loop.run_app(&mut runner) {
        eprintln!("The Soundscape window stopped: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::should_reveal_on_load;

    #[test]
    fn skips_blank_pages_when_waiting_to_reveal() {
        assert!(!should_reveal_on_load(""));
        assert!(!should_reveal_on_load("about:blank"));
        assert!(should_reveal_on_load("https://music.example/"));
        assert!(should_reveal_on_load("data:text/html;charset=utf-8,hi"));
    }
}
