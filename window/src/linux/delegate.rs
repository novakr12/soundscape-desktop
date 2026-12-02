use super::*;

impl WebViewDelegate for Shell {
    fn notify_new_frame_ready(&self, _: WebView) {
        self.redraw();
    }

    fn notify_load_status_changed(&self, _: WebView, status: servo::LoadStatus) {
        if matches!(status, servo::LoadStatus::Complete) {
            self.loaded_at.set(std::time::Instant::now());
            self.armed.set(false);
            let _ = self.proxy.send_event(Wake::Push);
        }
    }

    fn notify_page_title_changed(&self, _: WebView, title: Option<String>) {
        let title = title
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| "Soundscape".into());
        if let Some(window) = self.window() {
            window.set_title(&title);
        }
    }

    fn notify_cursor_changed(&self, _: WebView, cursor: Cursor) {
        if let Some(window) = self.window() {
            window.set_cursor_visible(!matches!(cursor, Cursor::None));
            window.set_cursor(icon(cursor));
        }
    }

    fn request_navigation(&self, _: WebView, request: NavigationRequest) {
        if self.allowed(&request.url) {
            request.allow();
        } else {
            request.deny();
        }
    }

    fn notify_url_changed(&self, _: WebView, url: Url) {
        self.link.url(&url);
    }

    fn notify_history_changed(&self, _: WebView, entries: Vec<Url>, current: usize) {
        let back = current > 0;
        let forward = current
            .checked_add(1)
            .is_some_and(|next| next < entries.len());
        self.push_history(back, forward);
    }

    fn request_create_new(&self, _: WebView, request: CreateNewWebViewRequest) {
        let Some(shell) = self.me() else {
            return;
        };
        let opener = Rc::new(Opener {
            shell: Rc::downgrade(&shell),
            done: Cell::new(false),
        });
        let webview = request
            .builder(self.context.clone())
            .delegate(opener)
            .build();
        self.openers.borrow_mut().push(webview);
    }

    fn show_embedder_control(&self, webview: WebView, control: EmbedderControl) {
        match control {
            EmbedderControl::SelectElement(select) => {
                let rows = pickers::rows(select.options(), &select.selected_options());
                let script = pickers::picker_script(&self.nonce, &rows, select.position());
                *self.select.borrow_mut() = Some(select);
                webview.evaluate_javascript(script, |_| {});
            }
            EmbedderControl::SimpleDialog(dialog) => {
                let ask = match &dialog {
                    SimpleDialog::Alert(_) => Ask::Alert,
                    SimpleDialog::Confirm(_) => Ask::Confirm,
                    SimpleDialog::Prompt(prompt) => Ask::Prompt(prompt.current_value().to_string()),
                };
                let message = dialog.message().to_string();
                self.wait(Waiting::Dialog(dialog), ask, message);
            }
            EmbedderControl::FilePicker(picker) => {
                let ask = Ask::Files {
                    many: picker.allow_select_multiple(),
                };
                self.wait(Waiting::Files(picker), ask, String::new());
            }
            EmbedderControl::InputMethod(control) => {
                *self.typing.borrow_mut() = Some(control.id());
                let place = control.position();
                if let Some(window) = self.window() {
                    window.set_ime_allowed(true);
                    window.set_ime_cursor_area(
                        PhysicalPosition::new(place.min.x, place.min.y),
                        PhysicalSize::new(
                            place.width().max(1) as u32,
                            place.height().max(1) as u32,
                        ),
                    );
                }
            }
            _ => {}
        }
    }

    fn hide_embedder_control(&self, webview: WebView, id: EmbedderControlId) {
        let closing_select = self
            .select
            .borrow()
            .as_ref()
            .is_some_and(|select| select.id() == id);
        if closing_select {
            self.select.borrow_mut().take();
            webview.evaluate_javascript(pickers::CLOSE_PICKER, |_| {});
        }
        let closing_typing = self.typing.borrow().is_some_and(|typing| typing == id);
        if closing_typing {
            self.typing.borrow_mut().take();
            self.composing.set(false);
            if let Some(window) = self.window() {
                window.set_ime_allowed(false);
            }
        }
    }

    fn show_console_message(
        &self,
        webview: WebView,
        level: servo::ConsoleLogLevel,
        message: String,
    ) {
        if message.starts_with(soundscape_protocol::NATIVE_ASKED) {
            if self.is_server_page(&webview) {
                self.link.send(FromWindow::Page { message });
            }
            return;
        }
        if let Some(text) = clipboard::copied(&self.nonce, &message) {
            if self.is_server_page(&webview) {
                let delegate = webview.clipboard_delegate();
                delegate.set_text(webview, text);
            }
            return;
        }
        if let Some(over) = scroll::over_slider(&self.nonce, &message) {
            self.over_slider.set(over);
            return;
        }
        let Some(picked) = pickers::picked(&self.nonce, &message) else {
            if self.debug {
                eprintln!("page {level:?}: {message}");
            }
            return;
        };
        let Some(mut select) = self.select.borrow_mut().take() else {
            return;
        };
        if let Picked::Option(id) = picked {
            select.select(vec![id]);
        }
        select.submit();
    }

    fn notify_media_session_event(&self, _: WebView, _: servo::MediaSessionEvent) {
        self.link.send(FromWindow::Poke);
    }

    fn notify_crashed(&self, _: WebView, reason: String, _: Option<String>) {
        eprintln!("The page crashed: {reason}");
    }
}

impl Shell {
    pub(super) fn me(&self) -> Option<Rc<Shell>> {
        ME.with(|me| me.borrow().upgrade())
    }
}

pub(super) struct Opener {
    pub(super) shell: Weak<Shell>,
    pub(super) done: Cell<bool>,
}

impl Opener {
    pub(super) fn follow(&self, webview: &WebView, url: &Url) {
        if url.scheme() == "about" {
            return;
        }
        let Some(shell) = self.shell.upgrade() else {
            return;
        };
        if !self.done.replace(true) {
            shell.go(url);
        }
        shell
            .openers
            .borrow_mut()
            .retain(|opener| opener.id() != webview.id());
    }
}

impl WebViewDelegate for Opener {
    fn request_navigation(&self, webview: WebView, request: NavigationRequest) {
        if request.url.scheme() == "about" {
            request.allow();
            return;
        }
        let url = request.url.clone();
        request.deny();
        self.follow(&webview, &url);
    }

    fn notify_url_changed(&self, webview: WebView, url: Url) {
        self.follow(&webview, &url);
    }
}
