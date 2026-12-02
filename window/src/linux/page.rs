use super::*;

pub(super) fn add_font(scripts: &UserContentManager, family: Option<&str>) -> Rc<UserScript> {
    let script = Rc::new(UserScript::new(font::page_script(family), None));
    scripts.add_script(script.clone());
    script
}

pub(super) fn notice() -> Url {
    soundscape_protocol::setup::page("", None)
}

pub fn history_script(back: bool, forward: bool) -> String {
    format!(
        "window.soundscapeDesktopHistory={{back:{back},forward:{forward}}};window.dispatchEvent(new CustomEvent(\"soundscape-desktop-history\",{{detail:window.soundscapeDesktopHistory}}));"
    )
}

pub(super) fn nonce() -> String {
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_nanos())
        .unwrap_or(0);
    format!("soundscape{:x}{:x}", std::process::id(), time)
}

impl Shell {
    pub(super) fn push_valve(&self) {
        if let Some(webview) = self.webview() {
            webview.evaluate_javascript(valve::flag_script(self.armed.get()), |_| {});
            self.push_history(webview.can_go_back(), webview.can_go_forward());
        }
    }

    pub(super) fn push_history(&self, back: bool, forward: bool) {
        if let Some(webview) = self.webview() {
            webview.evaluate_javascript(history_script(back, forward), |_| {});
        }
    }

    pub(super) fn server(&self) -> Option<Url> {
        self.link.server.borrow().clone()
    }

    pub(super) fn allowed(&self, url: &Url) -> bool {
        use soundscape_protocol::server::{Navigation, classify};
        if soundscape_protocol::setup::asked(url).is_some() {
            self.hand_over(url);
            return false;
        }
        match classify(self.server().as_ref(), url) {
            Navigation::Allow => true,
            Navigation::Block => false,
            _ => {
                self.hand_over(url);
                false
            }
        }
    }

    pub(super) fn hand_over(&self, url: &Url) {
        self.link.send(FromWindow::Follow {
            url: url.to_string(),
        });
    }

    pub(super) fn note_url(&self) {
        if let Some(url) = self.webview().and_then(|webview| webview.url()) {
            self.link.url(&url);
        }
    }

    pub(super) fn set_hidden(&self, hidden: bool) {
        self.link.hidden(hidden);
    }

    pub(super) fn finished(&self) -> bool {
        let keep = self.keep_window.get();
        self.window().is_none()
            && keep != soundscape_protocol::KEEP_WINDOW_ALWAYS
            && self
                .lingering
                .get()
                .is_none_or(|since| since.elapsed() >= Duration::from_secs(keep.max(0) as u64))
    }

    pub(super) fn linger(&self) {
        self.lingering.set(Some(std::time::Instant::now()));
    }

    pub(super) fn quit(&self, event_loop: &ActiveEventLoop) {
        software::settled(self.storage.as_deref());
        self.remember_window();
        self.drop_window();
        self.lingering.set(None);
        self.link.send(FromWindow::Done);
        std::thread::spawn(|| {
            std::thread::sleep(SHUTDOWN_LIMIT);
            std::process::exit(0);
        });
        self.close();
        event_loop.exit();
    }
}
