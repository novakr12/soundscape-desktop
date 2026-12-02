use super::*;

impl Shell {
    pub(super) fn answer(&self, id: u64, answer: Answer) {
        let Some(waiting) = self.waiting.borrow_mut().remove(&id) else {
            return;
        };
        match waiting {
            Waiting::Dialog(SimpleDialog::Prompt(mut prompt)) => {
                if answer.ok {
                    prompt.set_current_value(&answer.text);
                    prompt.confirm();
                } else {
                    prompt.dismiss();
                }
            }
            Waiting::Dialog(dialog) => {
                if answer.ok {
                    dialog.confirm();
                } else {
                    dialog.dismiss();
                }
            }
            Waiting::Files(mut picker) => {
                let chosen = pickers::paths(&answer.text);
                if answer.ok && !chosen.is_empty() {
                    picker.select(&chosen);
                    picker.submit();
                } else {
                    picker.dismiss();
                }
            }
        }
    }

    pub(super) fn go(&self, url: &Url) {
        if self.allowed(url)
            && let Some(webview) = self.webview()
        {
            webview.load(url.clone());
        }
    }

    pub(super) fn shortcut(&self, key: &WinitKey) -> bool {
        let Some(webview) = self.webview() else {
            return false;
        };
        let held = self.held.get();
        match key {
            WinitKey::Named(WinitNamed::F5) => webview.reload(),
            WinitKey::Named(WinitNamed::F11) => self.set_fullscreen(None),
            WinitKey::Character(letter)
                if held.control_key() && held.shift_key() && letter.eq_ignore_ascii_case("m") =>
            {
                if let Ok(callback) = servo_base::generic_channel::GenericCallback::new(|result| {
                    if let Ok(result) = result {
                        eprintln!("{}", memory::summary(&result));
                    }
                }) {
                    self.servo.create_memory_report(callback);
                }
            }
            WinitKey::Character(letter)
                if held.control_key() && letter.eq_ignore_ascii_case("r") =>
            {
                webview.reload()
            }
            WinitKey::Character(letter)
                if held.control_key() && letter.eq_ignore_ascii_case("m") =>
            {
                self.link.send(FromWindow::Shortcut {
                    name: "mini".into(),
                });
            }
            WinitKey::Character(letter) if held.control_key() && letter.as_str() == "," => {
                self.link.send(FromWindow::Shortcut {
                    name: "settings".into(),
                })
            }
            WinitKey::Named(WinitNamed::Home) if held.alt_key() => {
                if let Some(server) = self.server() {
                    webview.load(server);
                }
            }
            WinitKey::Named(WinitNamed::ArrowLeft) if held.alt_key() => {
                if webview.can_go_back() {
                    webview.go_back(1);
                }
            }
            WinitKey::Named(WinitNamed::ArrowRight) if held.alt_key() => {
                if webview.can_go_forward() {
                    webview.go_forward(1);
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn compose(&self, state: CompositionState, data: String) {
        self.send(InputEvent::Ime(ImeEvent::Composition(CompositionEvent {
            state,
            data,
        })));
    }

    pub(super) fn is_server_page(&self, webview: &WebView) -> bool {
        match (self.server(), webview.url()) {
            (Some(server), Some(current)) => current.origin() == server.origin(),
            _ => false,
        }
    }

    pub(super) fn set_fullscreen(&self, on: Option<bool>) {
        let Some(window) = self.window() else {
            return;
        };
        let next = on.unwrap_or_else(|| window.fullscreen().is_none());
        window.set_fullscreen(next.then_some(Fullscreen::Borderless(None)));
        if let Some(webview) = self.webview() {
            webview.evaluate_javascript(
                format!(
                    "window.dispatchEvent(new CustomEvent(\"soundscape-fullscreen\", {{ detail: {next} }})), undefined"
                ),
                |_| {},
            );
        }
    }
}
