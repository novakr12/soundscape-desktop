use super::*;

impl Shell {
    pub(super) fn obey(&self, call: host::Call, event_loop: &ActiveEventLoop) {
        match call {
            host::Call::Eval(script) => {
                if let Some(webview) = self.webview() {
                    webview.evaluate_javascript(script, |_| {});
                }
            }
            host::Call::Evaluate(script, reply) => match self.webview() {
                Some(webview) => webview.evaluate_javascript(script, move |result| {
                    reply(result.ok().as_ref().and_then(host::text));
                }),
                None => reply(None),
            },
            host::Call::Show => self.show_window(event_loop),
            host::Call::Hide => self.hide_window(),
            host::Call::Focus => {
                if let Some(window) = self.window() {
                    window.focus_window();
                }
            }
            host::Call::Navigate(url) => {
                self.parked.borrow_mut().take();
                self.hide_gen.set(self.hide_gen.get().wrapping_add(1));
                self.asking.set(None);
                if let Some(webview) = self.webview() {
                    webview.load(url);
                }
            }
            host::Call::Setup => {
                if let Some(webview) = self.webview() {
                    webview.load(notice());
                }
                self.show_window(event_loop);
            }
            host::Call::Server(server) => *self.link.server.borrow_mut() = server,
            host::Call::Native(script) => self.set_native(script),
            host::Call::Smooth(on) => self.smooth.set(on),
            host::Call::Memory(mb) => {
                self.memory_limit.set(mb);
                self.check_memory();
            }
            host::Call::KeepWindow(seconds) => self.keep_window.set(seconds),
            host::Call::Theme(dark) => {
                if theme::chosen(std::env::var("SOUNDSCAPE_THEME").ok().as_deref()).is_none() {
                    let next = theme::from_dark(dark);
                    self.theme.set(next);
                    self.servo.set_preference(
                        "shell_background_color_rgba",
                        theme::backdrop(next).into(),
                    );
                    if let Some(webview) = self.webview() {
                        webview.notify_theme_change(next);
                    }
                }
            }
            host::Call::Font(family) => {
                if std::env::var_os("SOUNDSCAPE_FONT").is_none() {
                    self.change_font(family);
                }
            }
            host::Call::Icon(accent) => {
                self.icon.set(accent);
                if let Some(window) = self.window() {
                    window.set_window_icon(window_icon(accent));
                }
            }
            host::Call::Fullscreen(on) => self.set_fullscreen(on),
            host::Call::Exit => self.quit(event_loop),
        }
    }

    pub(super) fn set_native(&self, script: Option<String>) {
        if *self.native_code.borrow() == script {
            return;
        }
        if let Some(old) = self.native_script.borrow_mut().take() {
            self.scripts.remove_script(old);
        }
        if let Some(code) = script.clone() {
            let fresh = Rc::new(UserScript::new(code.clone(), None));
            self.scripts.add_script(fresh.clone());
            *self.native_script.borrow_mut() = Some(fresh);
            if let Some(webview) = self.webview() {
                webview.evaluate_javascript(code, |_| {});
            }
        }
        *self.native_code.borrow_mut() = script;
    }

    pub(super) fn check_hidden(&self) {
        let hide_gen = self.hide_gen.get();
        let hidden_for = self.hidden_since.get().map(|since| since.elapsed());
        if self.asking.get() == Some(hide_gen)
            || !valve::should_park(hidden_for, self.parked.borrow().is_some(), self.park_after)
        {
            return;
        }
        let Some(webview) = self.webview() else {
            return;
        };
        self.asking.set(Some(hide_gen));
        let proxy = self.proxy.clone();
        webview.evaluate_javascript(valve::PLAYING, move |result| {
            let playing = !matches!(result, Ok(servo::JSValue::Boolean(false)));
            let _ = proxy.send_event(Wake::Park(hide_gen, playing));
        });
    }

    pub(super) fn park(&self, hide_gen: u64, playing: bool) {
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
        let Some(webview) = self.webview() else {
            return;
        };
        let Some(url) = webview.url() else {
            return;
        };
        if self.debug {
            eprintln!("resting the page while hidden: {url}");
        }
        *self.parked.borrow_mut() = Some(url);
        webview.load(valve::resting_page());
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        unsafe {
            libc::malloc_trim(0);
        }
    }

    pub(super) fn change_font(&self, family: Option<String>) {
        if *self.desktop_font.borrow() == family {
            return;
        }
        let fresh = add_font(&self.scripts, family.as_deref());
        let old = self.font_script.replace(fresh);
        self.scripts.remove_script(old);
        let restyle = font::restyle_script(family.as_deref());
        if let Some(webview) = self.webview() {
            webview.evaluate_javascript(restyle, |_| {});
        }
        *self.desktop_font.borrow_mut() = family;
    }
}
