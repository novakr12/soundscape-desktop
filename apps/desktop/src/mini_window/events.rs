use super::*;

impl ApplicationHandler<Event> for Player {
    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        match event {
            Event::Open => self.open(event_loop),
            Event::Close => self.close(),
            Event::View(view) => self.take_view(*view),
            Event::Problem(text) => {
                self.problem = Some((text, Instant::now()));
                self.marquee_since = Instant::now();
                self.marquee_next = None;
                self.redraw();
            }
            Event::Cover(art, picture) => {
                if self.cover.as_ref().map(|(known, _)| known) == Some(&art) {
                    self.cover = Some((art, picture));
                    self.redraw();
                }
            }
            Event::Dark(dark) => {
                self.dark = dark;
                if let Some(shown) = &self.shown {
                    shown.window.set_theme(Some(winit_theme(dark)));
                }
                self.redraw();
            }
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.close(),
            WindowEvent::CursorLeft { .. } => {
                if self.hover.take().is_some() {
                    self.redraw();
                }
            }
            WindowEvent::RedrawRequested => self.paint(),
            WindowEvent::ScaleFactorChanged { .. } => {
                self.cover = None;
                let view = self.view.clone();
                self.take_view(view);
            }
            WindowEvent::Resized(_) => self.redraw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.pointer = position;
                if self.dragging.is_some()
                    && let Some((_, rect, _)) =
                        self.spots.iter().find(|(spot, _, _)| *spot == Spot::Seek)
                {
                    self.dragging = Some(self.seek_point(*rect));
                    self.redraw();
                }
                let over = self.spot_at(position).map(|(spot, _)| spot);
                if over != self.hover {
                    self.hover = over;
                    self.redraw();
                }
                let pointing = self.dragging.is_some() || over.is_some();
                if let Some(shown) = &self.shown {
                    shown.window.set_cursor(if pointing {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    });
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => match self.spot_at(self.pointer) {
                    Some((Spot::Seek, rect)) => {
                        self.dragging = Some(self.seek_point(rect));
                        self.redraw();
                    }
                    Some((Spot::Button(action), _)) => {
                        self.problem = None;
                        if action == "toggle" {
                            let at = self.position();
                            self.view.position_ms = Some(at);
                            self.received = Instant::now();
                            self.view.playing = !self.view.playing;
                            self.toggle_hold = Some((self.view.playing, self.received));
                            self.redraw();
                        }
                        self.ask(action, None);
                    }
                    None => {}
                },
                ElementState::Released => {
                    if let Some(at) = self.dragging.take() {
                        self.view.position_ms = Some(at);
                        self.received = Instant::now();
                        self.seek_hold = Some((at, self.received));
                        self.ask("seek", Some(at as f64 / 1000.0));
                        self.redraw();
                    }
                }
            },
            WindowEvent::MouseWheel { delta, .. } => {
                if !self.active() {
                    return;
                }
                let Some(current) = self.view.volume else {
                    return;
                };
                let now = Instant::now();
                if self.last_scroll.is_some_and(|at| {
                    now.saturating_duration_since(at) > Duration::from_millis(400)
                }) {
                    self.scroll_accum = 0.0;
                }
                self.last_scroll = Some(now);
                let notches = match delta {
                    MouseScrollDelta::LineDelta(_, y) => {
                        if y > 0.0 {
                            y.ceil() as i32
                        } else if y < 0.0 {
                            y.floor() as i32
                        } else {
                            0
                        }
                    }
                    MouseScrollDelta::PixelDelta(moved) => {
                        let scale = f64::from(self.scale());
                        consume_pixel_scroll(&mut self.scroll_accum, moved.y, scale)
                    }
                };
                if notches != 0 {
                    let next = step_scroll_volume(current, notches);
                    self.view.volume = Some(next);
                    self.volume_hold = Some((next, now));
                    self.volume_hud = Some((next, now));
                    self.ask("volume", Some(next));
                    self.redraw();
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        if let Some((_, since)) = self.volume_hud
            && since.elapsed() >= VOLUME_HUD_SHOW
        {
            self.volume_hud = None;
            self.redraw();
        }
        if let Some((_, since)) = &self.problem
            && since.elapsed() >= PROBLEM_SHOW
        {
            self.problem = None;
            self.marquee_since = now;
            self.marquee_next = None;
            self.redraw();
        }
        let mut earliest: Option<Instant> = None;
        if self.shown.is_some()
            && self.view.playing
            && !self.view.loading
            && self.dragging.is_none()
        {
            let due = match self.next_tick {
                Some(due) if now < due => due,
                _ => {
                    self.redraw();
                    let next = now + TICK;
                    self.next_tick = Some(next);
                    next
                }
            };
            earliest = Some(due);
        } else {
            self.next_tick = None;
        }
        if let Some((_, since)) = self.volume_hud {
            let hud_due = since + VOLUME_HUD_SHOW;
            earliest = Some(earliest.map_or(hud_due, |other| other.min(hud_due)));
        }
        if let Some((_, since)) = &self.problem {
            let problem_due = *since + PROBLEM_SHOW;
            earliest = Some(earliest.map_or(problem_due, |other| other.min(problem_due)));
        }
        if self.shown.is_some()
            && let Some(due) = self.marquee_next
        {
            let next_marquee = if now >= due {
                self.redraw();
                let next = now + MARQUEE_FRAME;
                self.marquee_next = Some(next);
                next
            } else {
                due
            };
            earliest = Some(earliest.map_or(next_marquee, |other| other.min(next_marquee)));
        }
        match earliest {
            Some(due) => event_loop.set_control_flow(ControlFlow::WaitUntil(due)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}
