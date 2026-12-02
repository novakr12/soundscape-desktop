use super::*;

impl Shell {
    pub(super) fn shown(&self) {
        self.hidden_since.set(None);
        self.hide_gen.set(self.hide_gen.get().wrapping_add(1));
        self.asking.set(None);
        let parked = self.parked.borrow_mut().take();
        if let (Some(url), Some(webview)) = (parked, self.webview()) {
            if self.debug {
                eprintln!("bringing the page back: {url}");
            }
            webview.load(url);
        }
    }

    pub(super) fn check_memory(&self) {
        let armed = valve::should_arm(
            self.memory_limit.get(),
            valve::own_resident_mb(),
            self.loaded_at.get().elapsed(),
        );
        if armed == self.armed.replace(armed) {
            return;
        }
        if let Some(webview) = self.webview() {
            webview.evaluate_javascript(valve::flag_script(armed), |_| {});
        }
    }

    pub(super) fn remember_window(&self) {
        if let Some(window) = self.window() {
            self.note_size(&window);
        }
        let size = self.size.get();
        self.link.send(FromWindow::WindowState {
            width: size.width,
            height: size.height,
            maximized: self.maximized.get(),
        });
    }

    pub(super) fn note_size(&self, window: &Window) {
        if window.fullscreen().is_some() {
            return;
        }
        let maximized = window.is_maximized();
        self.maximized.set(maximized);
        if !maximized {
            self.size.set(window.inner_size());
        }
    }

    pub(super) fn close(&self) {
        self.select.borrow_mut().take();
        self.waiting.borrow_mut().clear();
        self.openers.borrow_mut().clear();
        self.webview.borrow_mut().take();
        if let Some(clipboard) = self.clipboard.as_ref() {
            clipboard.shutdown();
        }
    }

    pub(super) fn webview(&self) -> Option<WebView> {
        self.webview.borrow().clone()
    }

    pub(super) fn window(&self) -> Option<Rc<Window>> {
        self.window.borrow().clone()
    }

    pub(super) fn redraw(&self) {
        if let Some(window) = self.window() {
            window.request_redraw();
        }
    }

    pub(super) fn hide_window(&self) {
        self.set_hidden(true);
        self.linger();
        if self.hidden_since.get().is_none() {
            self.hidden_since.set(Some(Instant::now()));
            self.hide_gen.set(self.hide_gen.get().wrapping_add(1));
        }
        if self.window().is_some() {
            self.remember_window();
        }
        self.openers.borrow_mut().clear();
        self.drop_window();
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        unsafe {
            libc::malloc_trim(0);
        }
    }

    pub(super) fn drop_window(&self) {
        self.set_hidden(true);
        let Some(window) = self.window.borrow_mut().take() else {
            return;
        };
        if let Some(webview) = self.webview() {
            webview.hide();
        }
        let _ = self.context.take_window();
        drop(window);
    }

    pub(super) fn show_window(&self, event_loop: &ActiveEventLoop) {
        self.set_hidden(false);
        if self.window().is_none() {
            let Ok(window) = event_loop.create_window(attributes(
                Some(self.size.get()),
                self.maximized.get(),
                self.icon.get(),
            )) else {
                return;
            };
            let Ok(handle) = window.window_handle() else {
                return;
            };
            let size = window.inner_size();
            if self.context.set_window(handle, size).is_err() {
                return;
            }
            if let Some(webview) = self.webview() {
                webview.resize(size);
                webview.set_hidpi_scale_factor(Scale::new(window.scale_factor() as f32));
                webview.show();
                if let Some(title) = webview
                    .page_title()
                    .filter(|title| !title.trim().is_empty())
                {
                    window.set_title(&title);
                }
            }
            *self.window.borrow_mut() = Some(Rc::new(window));
        }
        if let Some(window) = self.window() {
            window.focus_window();
            window.request_redraw();
        }
        self.shown();
    }

    pub(super) fn point(&self) -> WebViewPoint {
        let at = self.pointer.get();
        WebViewPoint::Device(DevicePoint::new(at.x as f32, at.y as f32))
    }

    pub(super) fn send(&self, event: InputEvent) {
        if let Some(webview) = self.webview() {
            webview.notify_input_event(event);
        }
    }

    pub(super) fn wait(&self, waiting: Waiting, ask: Ask, message: String) {
        let id = self.asked.get() + 1;
        self.asked.set(id);
        self.waiting.borrow_mut().insert(id, waiting);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let answer = pickers::ask(&ask, &message);
            let _ = proxy.send_event(Wake::Answer(id, answer));
        });
    }
}
