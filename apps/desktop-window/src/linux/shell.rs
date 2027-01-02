use super::bridge::{self, COPY_PREFIX, HANDLER_NAME, LINUX_BRIDGE, LinkPolicy, WINDOW_KEY_PREFIX};
use super::{Launched, POLL_EVERY, Profile, SHUTDOWN_LIMIT};
use crate::{font, host, profile, software, valve};
use gtk4::gdk;
use gtk4::prelude::*;
use soundscape_protocol::FromWindow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use url::Url;
use webkit6::gio;
use webkit6::glib;
use webkit6::prelude::*;
use webkit6::{
    CookiePersistentStorage, HardwareAccelerationPolicy, LoadEvent, NavigationPolicyDecision,
    NetworkSession, PolicyDecisionType, Settings, UserContentInjectedFrames, UserContentManager,
    UserScript, UserScriptInjectionTime, WebView,
};

const FRAME_COUNTER: &str = include_str!("../frame_counter.js");
const SONG_GAP: Duration = Duration::from_secs(5);

fn backdrop_rgba(dark: bool) -> gdk::RGBA {
    let [r, g, b, a] = soundscape_protocol::theme::backdrop_rgba(dark);
    gdk::RGBA::new(r as f32, g as f32, b as f32, a as f32)
}

fn apply_gtk_color_scheme(dark: bool) {
    let Some(gtk_settings) = gtk4::Settings::default() else {
        return;
    };
    // GTK 4.20 deprecated gtk-application-prefer-dark-theme in favor of gtk-interface-color-scheme
    // (2 = Dark, 3 = Light); resolve at runtime so older GTK 4 releases keep compiling and working.
    if let Some(pspec) = gtk_settings.find_property("gtk-interface-color-scheme")
        && let Some(enum_class) = glib::EnumClass::with_type(pspec.value_type())
        && let Some(val) = enum_class.to_value(if dark { 2 } else { 3 })
    {
        gtk_settings.set_property_from_value("gtk-interface-color-scheme", &val);
        return;
    }
    gtk_settings.set_gtk_application_prefer_dark_theme(dark);
}

fn notice() -> Url {
    soundscape_protocol::setup::page("", None)
}

fn unlock_display_refresh_rate(settings: &Settings, debug: bool) {
    let Some(features) = Settings::all_features() else {
        return;
    };
    for i in 0..features.length() {
        let Some(feature) = features.get(i) else {
            continue;
        };
        if let Some(id) = feature.identifier()
            && id
                .as_str()
                .starts_with("PreferPageRenderingUpdatesNear60FPS")
        {
            settings.set_feature_enabled(&feature, false);
            if debug {
                eprintln!("disabled webkit feature {}", id.as_str());
            }
        }
    }
}

pub struct Shell {
    app: gtk4::Application,
    hold: RefCell<Option<gio::ApplicationHoldGuard>>,
    window: gtk4::ApplicationWindow,
    webview: WebView,
    scripts: UserContentManager,
    dark: Cell<bool>,
    desktop_font: RefCell<Option<String>>,
    native_code: RefCell<Option<String>>,
    extra_code: Option<String>,
    show_fps: bool,
    size: Cell<(i32, i32)>,
    maximized: Cell<bool>,
    hidden: Cell<bool>,
    smooth: Cell<bool>,
    keep_window: Cell<i64>,
    crashes: Cell<Option<(u32, Instant)>>,
    hidden_since: Cell<Option<Instant>>,
    hide_gen: Cell<u64>,
    parked: RefCell<Option<Url>>,
    asking: Cell<Option<u64>>,
    lingering: Cell<Option<Instant>>,
    settled_at: Cell<Option<Instant>>,
    park_after: Duration,
    storage: Option<std::path::PathBuf>,
    link: Rc<host::Link>,
    debug: bool,
    quitting: Cell<bool>,
}

impl Shell {
    pub fn start(app: &gtk4::Application, profile: Profile, launched: Launched) -> Rc<Self> {
        let start = launched.start;
        let debug = profile::wants(std::env::var("SOUNDSCAPE_DEBUG").ok().as_deref());

        apply_gtk_color_scheme(profile.dark);

        let settings = Settings::builder()
            .enable_javascript(true)
            .enable_developer_extras(debug)
            .enable_smooth_scrolling(start.smooth)
            .enable_webaudio(true)
            .javascript_can_access_clipboard(true)
            .media_playback_requires_user_gesture(false)
            .hardware_acceleration_policy(if profile.cpu_rendering {
                HardwareAccelerationPolicy::Never
            } else {
                HardwareAccelerationPolicy::Always
            })
            .build();

        unlock_display_refresh_rate(&settings, debug);

        let ucm = UserContentManager::new();
        ucm.register_script_message_handler(HANDLER_NAME, None);

        let desktop_font = std::env::var("SOUNDSCAPE_FONT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("sans-serif"))
            .or_else(|| start.font.clone());
        let extra_code = std::env::var_os("SOUNDSCAPE_EXTRA_SCRIPT")
            .and_then(|path| std::fs::read_to_string(path).ok());

        let mut webview_builder = WebView::builder()
            .user_content_manager(&ucm)
            .settings(&settings);

        if let Some(dir) = &profile.storage {
            let data_dir = dir.join("data");
            let cache_dir = dir.join("cache");
            let _ = std::fs::create_dir_all(&data_dir);
            let _ = std::fs::create_dir_all(&cache_dir);
            let session = NetworkSession::new(data_dir.to_str(), cache_dir.to_str());
            if let Some(cookies) = session.cookie_manager() {
                let cookies_path = data_dir.join("cookies.sqlite");
                if let Some(path_str) = cookies_path.to_str() {
                    cookies.set_persistent_storage(path_str, CookiePersistentStorage::Sqlite);
                }
            }
            webview_builder = webview_builder.network_session(&session);
        }

        let webview = webview_builder.build();
        webview.set_background_color(&backdrop_rgba(profile.dark));
        webview.set_vexpand(true);
        webview.set_hexpand(true);

        let saved_size = start
            .size
            .filter(|(w, h)| *w >= 200 && *h >= 200)
            .map(|(w, h)| (w as i32, h as i32))
            .unwrap_or((1200, 820));

        let window = gtk4::ApplicationWindow::builder()
            .application(app)
            .title("Soundscape")
            .default_width(saved_size.0)
            .default_height(saved_size.1)
            .child(&webview)
            .build();
        window.set_size_request(380, 480);
        if start.maximized {
            window.maximize();
        }

        let hold = app.hold();
        let shell = Rc::new(Self {
            app: app.clone(),
            hold: RefCell::new(Some(hold)),
            window,
            webview,
            scripts: ucm,
            dark: Cell::new(profile.dark),
            desktop_font: RefCell::new(desktop_font),
            native_code: RefCell::new(start.native.clone()),
            extra_code,
            show_fps: profile.show_fps,
            size: Cell::new(saved_size),
            maximized: Cell::new(start.maximized),
            hidden: Cell::new(false),
            smooth: Cell::new(start.smooth),
            keep_window: Cell::new(start.keep_window),
            crashes: Cell::new(None),
            hidden_since: Cell::new(None),
            hide_gen: Cell::new(0),
            parked: RefCell::new(None),
            asking: Cell::new(None),
            lingering: Cell::new(None),
            settled_at: Cell::new(Some(Instant::now() + software::SETTLED_AFTER)),
            park_after: valve::park_after(std::env::var("SOUNDSCAPE_PARK_SECONDS").ok().as_deref()),
            storage: profile.storage,
            link: launched.link,
            debug,
            quitting: Cell::new(false),
        });

        shell.install_scripts();
        shell.wire_signals();

        let first = Url::parse(&start.url).unwrap_or_else(|_| notice());
        shell.link.url(&first);
        shell.webview.load_uri(first.as_str());
        shell.link.hidden(false);
        shell.window.present();
        shell.webview.grab_focus();

        shell
    }

    fn install_scripts(&self) {
        self.scripts.remove_all_scripts();
        let add = |source: &str| {
            let script = UserScript::new(
                source,
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start,
                &[],
                &[],
            );
            self.scripts.add_script(&script);
        };
        add(LINUX_BRIDGE);
        add(&bridge::smooth_scroll_script(self.smooth.get()));
        add(bridge::SMOOTH_SCROLL);
        add(&soundscape_protocol::same_window_script());
        add(&font::page_script(self.desktop_font.borrow().as_deref()));
        if let Some(native) = self.native_code.borrow().as_deref() {
            add(native);
        }
        if let Some(extra) = self.extra_code.as_deref() {
            add(extra);
        }
        if self.show_fps {
            add(FRAME_COUNTER);
        }
    }

    fn wire_signals(self: &Rc<Self>) {
        let s = self.clone();
        self.scripts
            .connect_script_message_received(Some(HANDLER_NAME), move |_ucm, value| {
                let Some(text) = bridge::jsc_text(value) else {
                    return;
                };
                s.on_script_message(&text);
            });

        let s = self.clone();
        self.webview
            .connect_decide_policy(move |webview, decision, kind| match kind {
                PolicyDecisionType::NavigationAction | PolicyDecisionType::NewWindowAction => {
                    let Ok(nav) = decision.clone().downcast::<NavigationPolicyDecision>() else {
                        return false;
                    };
                    let Some(action) = nav.navigation_action() else {
                        return false;
                    };
                    let Some(request) = action.request() else {
                        return false;
                    };
                    let Some(uri) = request.uri() else {
                        return false;
                    };
                    match bridge::classify_url(s.server().as_ref(), uri.as_str()) {
                        LinkPolicy::Allow => {
                            if kind == PolicyDecisionType::NewWindowAction {
                                decision.ignore();
                                webview.load_uri(uri.as_str());
                                true
                            } else {
                                false
                            }
                        }
                        LinkPolicy::Follow(url) => {
                            decision.ignore();
                            s.link.send(FromWindow::Follow { url });
                            true
                        }
                        LinkPolicy::Block => {
                            decision.ignore();
                            true
                        }
                    }
                }
                _ => false,
            });

        let s = self.clone();
        self.webview.connect_create(move |webview, action| {
            if let Some(uri) = action.request().and_then(|req| req.uri()) {
                match bridge::classify_url(s.server().as_ref(), uri.as_str()) {
                    LinkPolicy::Allow => webview.load_uri(uri.as_str()),
                    LinkPolicy::Follow(url) => s.link.send(FromWindow::Follow { url }),
                    LinkPolicy::Block => {}
                }
            }
            None
        });

        let s = self.clone();
        self.webview.connect_title_notify(move |webview| {
            let title = webview
                .title()
                .map(|t| t.to_string())
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| "Soundscape".into());
            s.window.set_title(Some(&title));
        });

        let s = self.clone();
        self.webview.connect_uri_notify(move |webview| {
            if let Some(uri) = webview.uri().and_then(|u| Url::parse(u.as_str()).ok()) {
                s.link.url(&uri);
            }
            s.push_history();
        });

        let s = self.clone();
        self.webview.connect_load_changed(move |_webview, event| {
            if event == LoadEvent::Finished {
                s.push_history();
                s.settled_at.set(software::settle_deadline(
                    s.settled_at.get(),
                    Instant::now(),
                    true,
                ));
            }
        });

        let s = self.clone();
        self.webview
            .connect_web_process_terminated(move |_webview, _reason| s.page_crashed());

        let s = self.clone();
        self.webview
            .connect_is_playing_audio_notify(move |_webview| {
                s.link.send(FromWindow::Poke);
            });

        let s = self.clone();
        self.window.connect_close_request(move |_| {
            s.hide_window();
            s.link.send(FromWindow::Close);
            glib::Propagation::Stop
        });

        let key_ctrl = gtk4::EventControllerKey::new();
        key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let s = self.clone();
        key_ctrl.connect_key_pressed(move |_ctrl, key, _code, state| {
            if s.handle_shortcut(key, state) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.window.add_controller(key_ctrl);

        let s = self.clone();
        glib::timeout_add_local(POLL_EVERY, move || {
            if s.quitting.get() {
                return glib::ControlFlow::Break;
            }
            let now = Instant::now();
            if let Some(deadline) = s.settled_at.get()
                && now >= deadline
            {
                software::settled(s.storage.as_deref());
                s.settled_at.set(None);
            }
            if s.parked.borrow().is_none() {
                s.note_url();
                s.check_hidden();
            }
            if s.finished() {
                s.quit();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    fn server(&self) -> Option<Url> {
        self.link.server.borrow().clone()
    }

    fn is_server_page(&self) -> bool {
        let Some(server) = self.server() else {
            return false;
        };
        let Some(current) = self.webview.uri().and_then(|u| Url::parse(u.as_str()).ok()) else {
            return false;
        };
        current.origin() == server.origin()
    }

    fn note_url(&self) {
        if let Some(uri) = self.webview.uri().and_then(|u| Url::parse(u.as_str()).ok()) {
            self.link.url(&uri);
        }
    }

    fn eval(&self, script: &str) {
        self.webview
            .evaluate_javascript(script, None, None, None::<&gio::Cancellable>, |_| {});
    }

    fn push_history(&self) {
        let script =
            bridge::history_script(self.webview.can_go_back(), self.webview.can_go_forward());
        self.eval(&script);
    }

    fn on_script_message(&self, body: &str) {
        if let Some(key) = body.strip_prefix(WINDOW_KEY_PREFIX) {
            self.handle_named_shortcut(key);
            return;
        }
        if let Some(text) = body.strip_prefix(COPY_PREFIX) {
            if self.is_server_page() {
                self.window.clipboard().set_text(text);
            }
            return;
        }
        if body.starts_with(soundscape_protocol::NATIVE_ASKED) && self.is_server_page() {
            self.link.send(FromWindow::Page {
                message: body.to_string(),
            });
        }
    }

    fn handle_shortcut(&self, key: gdk::Key, state: gdk::ModifierType) -> bool {
        let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        let alt = state.contains(gdk::ModifierType::ALT_MASK);
        let shift = state.contains(gdk::ModifierType::SHIFT_MASK);

        match key {
            gdk::Key::F5 if !ctrl && !alt => self.webview.reload(),
            gdk::Key::F11 if !ctrl && !alt && !shift => self.set_fullscreen(None),
            gdk::Key::r | gdk::Key::R if ctrl && !alt => self.webview.reload(),
            gdk::Key::m | gdk::Key::M if ctrl && !alt && !shift => {
                self.link.send(FromWindow::Shortcut {
                    name: "mini".into(),
                });
            }
            gdk::Key::comma if ctrl && !alt => {
                self.link.send(FromWindow::Shortcut {
                    name: "settings".into(),
                });
            }
            gdk::Key::Home if alt && !ctrl => {
                if let Some(server) = self.server() {
                    self.webview.load_uri(server.as_str());
                }
            }
            gdk::Key::Left if alt && !ctrl => {
                if self.webview.can_go_back() {
                    self.webview.go_back();
                }
            }
            gdk::Key::Right if alt && !ctrl => {
                if self.webview.can_go_forward() {
                    self.webview.go_forward();
                }
            }
            _ => return false,
        }
        true
    }

    fn handle_named_shortcut(&self, name: &str) {
        match name {
            "fullscreen" => self.set_fullscreen(None),
            "mini" | "settings" => self.link.send(FromWindow::Shortcut { name: name.into() }),
            "home" => {
                if let Some(server) = self.server() {
                    self.webview.load_uri(server.as_str());
                }
            }
            "reload" => self.webview.reload(),
            "back" => {
                if self.webview.can_go_back() {
                    self.webview.go_back();
                }
            }
            "forward" if self.webview.can_go_forward() => self.webview.go_forward(),
            _ => {}
        }
    }

    fn note_size(&self) {
        if self.hidden.get() || self.window.is_fullscreen() {
            return;
        }
        let maximized = self.window.is_maximized();
        self.maximized.set(maximized);
        if !maximized {
            let (def_w, def_h) = self.window.default_size();
            let (width, height) = if def_w >= 200 && def_h >= 200 {
                (def_w, def_h)
            } else {
                (self.window.width(), self.window.height())
            };
            if width >= 200 && height >= 200 {
                self.size.set((width, height));
            }
        }
    }

    fn remember_window(&self) {
        self.note_size();
        let (width, height) = self.size.get();
        self.link.send(FromWindow::WindowState {
            width: width.max(0) as u32,
            height: height.max(0) as u32,
            maximized: self.maximized.get(),
        });
    }

    fn show_window(&self) {
        let was_hidden = self.hidden.replace(false);
        self.link.hidden(false);
        self.hidden_since.set(None);
        self.lingering.set(None);
        self.hide_gen.set(self.hide_gen.get().wrapping_add(1));
        self.asking.set(None);

        if let Some(parked) = self.parked.borrow_mut().take() {
            if self.debug {
                eprintln!("bringing the page back: {parked}");
            }
            self.webview.load_uri(parked.as_str());
        }

        if was_hidden {
            if self.maximized.get() {
                self.window.maximize();
            } else {
                let (width, height) = self.size.get();
                self.window.set_default_size(width, height);
            }
            self.window.set_visible(true);
        }
        self.window.present();
        self.webview.grab_focus();
    }

    fn hide_window(&self) {
        self.remember_window();
        self.hidden.set(true);
        self.link.hidden(true);
        self.lingering
            .set(self.lingering.get().max(Some(Instant::now())));
        if self.hidden_since.get().is_none() {
            self.hidden_since.set(Some(Instant::now()));
            self.hide_gen.set(self.hide_gen.get().wrapping_add(1));
        }
        self.window.set_visible(false);
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        unsafe {
            libc::malloc_trim(0);
        }
    }

    fn set_fullscreen(&self, on: Option<bool>) {
        let next = on.unwrap_or_else(|| !self.window.is_fullscreen());
        if next {
            self.window.fullscreen();
        } else {
            self.window.unfullscreen();
        }
        self.eval(&format!(
            "window.dispatchEvent(new CustomEvent(\"soundscape-fullscreen\", {{ detail: {next} }})), undefined"
        ));
    }

    fn check_hidden(self: &Rc<Self>) {
        let hide_gen = self.hide_gen.get();
        let hidden_for = self.hidden_since.get().map(|since| since.elapsed());
        if self.asking.get() == Some(hide_gen)
            || !valve::should_park(hidden_for, self.parked.borrow().is_some(), self.park_after)
        {
            return;
        }
        self.asking.set(Some(hide_gen));
        let shell = self.clone();
        self.webview.evaluate_javascript(
            host::PLAYING,
            None,
            None,
            None::<&gio::Cancellable>,
            move |result| {
                let playing = result
                    .ok()
                    .and_then(|val| bridge::jsc_text(&val))
                    .as_deref()
                    != Some("false");
                shell.park(hide_gen, playing);
            },
        );
    }

    fn park(&self, hide_gen: u64, playing: bool) {
        if self.asking.get() == Some(hide_gen) {
            self.asking.set(None);
        }
        if hide_gen != self.hide_gen.get()
            || self.hidden_since.get().is_none()
            || self.parked.borrow().is_some()
        {
            return;
        }
        if playing {
            self.hidden_since.set(Some(Instant::now()));
            return;
        }
        let Some(url) = self
            .webview
            .uri()
            .and_then(|uri| Url::parse(uri.as_str()).ok())
        else {
            return;
        };
        if self.debug {
            eprintln!("resting the page while hidden: {url}");
        }
        *self.parked.borrow_mut() = Some(url);
        self.webview.load_uri(valve::resting_page().as_str());
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        unsafe {
            libc::malloc_trim(0);
        }
    }

    fn page_crashed(&self) {
        let before = self.crashes.get().map(|(count, at)| (count, at.elapsed()));
        let count = bridge::crashes_in_a_row(before);
        self.crashes.set(Some((count, Instant::now())));
        eprintln!("The page process ended ({count}).");
        let start = || self.server().unwrap_or_else(notice);
        if self.hidden.get() || count > 2 {
            if self.parked.borrow().is_none() {
                let current = self.webview.uri().and_then(|uri| Url::parse(&uri).ok());
                let url = current.filter(|_| count == 1).unwrap_or_else(start);
                *self.parked.borrow_mut() = Some(url);
            }
        } else if count == 1 {
            self.webview.reload();
        } else {
            self.webview.load_uri(start().as_str());
        }
    }

    fn finished(&self) -> bool {
        if self.webview.is_playing_audio() {
            self.lingering.set(Some(Instant::now() + SONG_GAP));
            return false;
        }
        let keep = self.keep_window.get();
        self.hidden.get()
            && keep != soundscape_protocol::KEEP_WINDOW_ALWAYS
            && self.lingering.get().is_none_or(|since| {
                Instant::now() >= since + Duration::from_secs(keep.max(0) as u64)
            })
    }

    pub fn obey(self: &Rc<Self>, call: host::Call) {
        match call {
            host::Call::Eval(script) => self.eval(&script),
            host::Call::Evaluate(script, reply) => {
                let mut reply = Some(reply);
                self.webview.evaluate_javascript(
                    &script,
                    None,
                    None,
                    None::<&gio::Cancellable>,
                    move |result| {
                        if let Some(reply) = reply.take() {
                            reply(result.ok().as_ref().and_then(bridge::jsc_text));
                        }
                    },
                );
            }
            host::Call::Show => self.show_window(),
            host::Call::Hide => self.hide_window(),
            host::Call::Focus => self.window.present(),
            host::Call::Navigate(url) => {
                self.parked.borrow_mut().take();
                self.hide_gen.set(self.hide_gen.get().wrapping_add(1));
                self.asking.set(None);
                self.webview.load_uri(url.as_str());
            }
            host::Call::Setup => {
                self.webview.load_uri(notice().as_str());
                self.show_window();
            }
            host::Call::Server(server) => *self.link.server.borrow_mut() = server,
            host::Call::Native(script) => {
                if *self.native_code.borrow() == script {
                    return;
                }
                *self.native_code.borrow_mut() = script.clone();
                self.install_scripts();
                if let Some(code) = script {
                    self.eval(&code);
                }
            }
            host::Call::Smooth(on) => {
                self.smooth.set(on);
                if let Some(settings) = webkit6::prelude::WebViewExt::settings(&self.webview) {
                    settings.set_enable_smooth_scrolling(on);
                }
                self.install_scripts();
                self.eval(&bridge::smooth_scroll_script(on));
            }
            host::Call::KeepWindow(seconds) => self.keep_window.set(seconds),
            host::Call::Theme(dark) => {
                if soundscape_protocol::theme::chosen_dark(
                    std::env::var("SOUNDSCAPE_THEME").ok().as_deref(),
                )
                .is_none()
                {
                    self.dark.set(dark);
                    apply_gtk_color_scheme(dark);
                    self.webview.set_background_color(&backdrop_rgba(dark));
                }
            }
            host::Call::Font(family) => {
                if std::env::var_os("SOUNDSCAPE_FONT").is_none() {
                    if *self.desktop_font.borrow() == family {
                        return;
                    }
                    *self.desktop_font.borrow_mut() = family.clone();
                    self.install_scripts();
                    self.eval(&font::restyle_script(family.as_deref()));
                }
            }
            host::Call::Icon(_) => {}
            host::Call::Fullscreen(on) => self.set_fullscreen(on),
            host::Call::Exit => self.quit(),
        }
    }

    pub fn quit(&self) {
        if self.quitting.replace(true) {
            return;
        }
        software::settled(self.storage.as_deref());
        self.remember_window();
        self.link.hidden(true);
        self.lingering.set(None);
        self.link.send(FromWindow::Done);
        self.window.set_visible(false);
        self.hold.borrow_mut().take();
        std::thread::spawn(|| {
            std::thread::sleep(SHUTDOWN_LIMIT);
            std::process::exit(0);
        });
        self.app.quit();
    }
}
