use super::*;

impl App {
    pub(super) fn begin(&mut self, event_loop: &ActiveEventLoop) {
        let App::Starting(proxy, profile, launched) = std::mem::replace(self, App::Stopped) else {
            return;
        };
        *self = App::Running(App::start(event_loop, proxy, profile, launched));
    }

    pub(super) fn end_if_finished(&self, event_loop: &ActiveEventLoop) {
        if let App::Running(shell) = self
            && shell.finished()
        {
            shell.quit(event_loop);
        }
    }

    pub(super) fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.begin(event_loop);
        self.end_if_finished(event_loop);
    }

    pub(super) fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        if let App::Starting(_, profile, launched) = self {
            if matches!(wake, Wake::Quit | Wake::Call(host::Call::Exit)) {
                software::settled(profile.storage.as_deref());
                launched.link.send(FromWindow::Done);
                event_loop.exit();
                return;
            }
            self.begin(event_loop);
        }
        self.wake(event_loop, wake);
        self.end_if_finished(event_loop);
    }

    pub(super) fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        id: WindowId,
        event: WindowEvent,
    ) {
        self.window_changed(event_loop, id, event);
        self.end_if_finished(event_loop);
    }
}

pub(super) struct Runner {
    pub(super) app: App,
    pub(super) storage: Option<std::path::PathBuf>,
    pub(super) settled_at: Option<Instant>,
    pub(super) next_poll: Instant,
}

impl ApplicationHandler<Wake> for Runner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.app.resumed(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        self.app.user_event(event_loop, wake);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.app.window_event(event_loop, id, event);
        if let App::Running(shell) = &self.app {
            self.settled_at =
                software::settle_deadline(self.settled_at, Instant::now(), shell.painted.get());
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if let Some(deadline) = self.settled_at
            && now >= deadline
        {
            software::settled(self.storage.as_deref());
            self.settled_at = None;
        }
        let mut earliest = self.settled_at;
        if let App::Running(shell) = &self.app {
            let unparked = shell.parked.borrow().is_none();
            if unparked && now >= self.next_poll {
                shell.note_url();
                shell.check_memory();
                shell.check_hidden();
                self.next_poll = now + POLL_EVERY;
            }
            self.app.end_if_finished(event_loop);
            if event_loop.exiting() {
                return;
            }
            let mut wait_until = if shell.parked.borrow().is_none() {
                Some(self.next_poll)
            } else {
                None
            };
            if shell.window().is_none()
                && shell.keep_window.get() != soundscape_protocol::KEEP_WINDOW_ALWAYS
                && let Some(since) = shell.lingering.get()
            {
                let linger_until =
                    since + Duration::from_secs(shell.keep_window.get().max(0) as u64);
                wait_until = Some(wait_until.map_or(linger_until, |at| at.min(linger_until)));
            }
            if let Some(target) = wait_until {
                earliest = Some(earliest.map_or(target, |at| at.min(target)));
            }
        }
        event_loop.set_control_flow(match earliest {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }
}
