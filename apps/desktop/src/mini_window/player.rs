use super::*;

pub(super) struct Shown {
    pub(super) window: Rc<Window>,
    pub(super) surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    pub(super) _context: softbuffer::Context<Rc<Window>>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Spot {
    Button(&'static str),
    Seek,
}

pub(super) struct Player {
    pub(super) app: AppHandle,
    pub(super) proxy: EventLoopProxy<Event>,
    pub(super) shown: Option<Shown>,
    pub(super) fonts: Option<Fonts>,
    pub(super) icons: Icons,
    pub(super) canvas: Option<Pixmap>,
    pub(super) next_tick: Option<Instant>,
    pub(super) marquee_since: Instant,
    pub(super) marquee_next: Option<Instant>,
    pub(super) view: MiniView,
    pub(super) received: Instant,
    pub(super) problem: Option<(String, Instant)>,
    pub(super) cover: Option<(String, Option<Pixmap>)>,
    pub(super) dark: bool,
    pub(super) pointer: PhysicalPosition<f64>,
    pub(super) dragging: Option<u64>,
    pub(super) seek_hold: Option<(u64, Instant)>,
    pub(super) toggle_hold: Option<(bool, Instant)>,
    pub(super) volume_hold: Option<(f64, Instant)>,
    pub(super) volume_hud: Option<(f64, Instant)>,
    pub(super) scroll_accum: f64,
    pub(super) last_scroll: Option<Instant>,
    pub(super) hover: Option<Spot>,
    pub(super) spots: Vec<(Spot, Rect, bool)>,
}

impl Player {
    pub(super) fn open(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(shown) = &self.shown {
            shown.window.focus_window();
            return;
        }
        if self.fonts.is_none() {
            self.fonts = Some(Fonts::load());
        }
        let attributes = Window::default_attributes()
            .with_title("Soundscape mini player")
            .with_inner_size(LogicalSize::new(WIDTH, HEIGHT))
            .with_resizable(false)
            .with_theme(Some(winit_theme(self.dark)))
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_window_icon(crate::window_icon(self.view.icon));
        let Ok(window) = event_loop.create_window(crate::named(attributes, "mini")) else {
            return;
        };
        let window = Rc::new(window);
        let Ok(context) = softbuffer::Context::new(window.clone()) else {
            return;
        };
        let Ok(surface) = softbuffer::Surface::new(&context, window.clone()) else {
            return;
        };
        self.shown = Some(Shown {
            window,
            surface,
            _context: context,
        });
        self.problem = None;
        self.next_tick = None;
        self.marquee_since = Instant::now();
        self.marquee_next = None;
        OPEN.store(true, Ordering::Relaxed);
        soundscape_core::mini::wake();
        let app = self.app.clone();
        async_runtime::spawn(async move { mini::refresh(&app).await });
    }

    pub(super) fn close(&mut self) {
        OPEN.store(false, Ordering::Relaxed);
        self.dragging = None;
        self.next_tick = None;
        self.marquee_next = None;
        self.volume_hold = None;
        self.volume_hud = None;
        self.scroll_accum = 0.0;
        self.last_scroll = None;
        self.canvas = None;
        if let Some(shown) = &self.shown {
            shown.window.set_visible(false);
        }
        self.shown = None;
        self.fonts = None;
        self.icons = Icons::default();
        self.cover = None;
        self.spots.clear();
        self.spots.shrink_to_fit();
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        unsafe {
            libc::malloc_trim(0);
        }
    }

    pub(super) fn redraw(&self) {
        if let Some(shown) = &self.shown {
            shown.window.request_redraw();
        }
    }

    pub(super) fn take_view(&mut self, view: MiniView) {
        let mut view = view;
        if view.icon != self.view.icon
            && let Some(shown) = &self.shown
        {
            shown.window.set_window_icon(crate::window_icon(view.icon));
        }
        let art = view.art.clone();
        if view.title != self.view.title || view.kind != self.view.kind {
            self.seek_hold = None;
            self.dragging = None;
        }
        let same_song = view.title == self.view.title && view.kind == self.view.kind;
        let clearing_problem = self
            .problem
            .as_ref()
            .is_some_and(|(_, since)| !same_song || since.elapsed() >= PROBLEM_SHOW);
        if view.title != self.view.title
            || view.artist != self.view.artist
            || view.source != self.view.source
            || view.kind != self.view.kind
            || clearing_problem
        {
            self.marquee_since = Instant::now();
            self.marquee_next = None;
        }
        let mut since = Instant::now();
        if let Some((wanted, asked)) = self.toggle_hold {
            if view.playing == wanted || asked.elapsed() >= TOGGLE_GIVE_UP {
                self.toggle_hold = None;
            } else {
                view.playing = wanted;
            }
        }
        if let Some((target, asked)) = self.seek_hold {
            let waited = asked.elapsed();
            let expected = target
                + if view.playing {
                    waited.as_millis() as u64
                } else {
                    0
                };
            let arrived = view
                .position_ms
                .is_some_and(|at| at.abs_diff(expected) < SEEK_ARRIVED_MS);
            if arrived || waited >= SEEK_GIVE_UP {
                self.seek_hold = None;
            } else {
                view.position_ms = Some(target);
                since = asked;
            }
        }
        if let Some((target, asked)) = self.volume_hold {
            let arrived = view.volume.is_some_and(|v| (v - target).abs() < 0.015);
            if arrived || asked.elapsed() >= VOLUME_GIVE_UP {
                self.volume_hold = None;
            } else {
                view.volume = Some(target);
            }
        }
        if self.seek_hold.is_none()
            && same_song
            && view.playing
            && self.view.playing
            && !view.loading
            && !self.view.loading
        {
            let shown = self.position();
            if let Some(at) = view.position_ms
                && at < shown
                && shown - at < SEEK_ARRIVED_MS
            {
                view.position_ms = Some(shown);
                since = Instant::now();
            }
        }
        self.view = view;
        self.received = since;
        if clearing_problem {
            self.problem = None;
        }
        match art {
            Some(art) if self.cover.as_ref().map(|(known, _)| known) != Some(&art) => {
                self.cover = Some((art.clone(), None));
                let size = self.scale() * COVER;
                let app = self.app.clone();
                let proxy = self.proxy.clone();
                async_runtime::spawn(async move {
                    let picture = mini::picture(&app, &art)
                        .await
                        .and_then(|bytes| cover_pixmap(&bytes, size.round() as u32));
                    let _ = proxy.send_event(Event::Cover(art, picture));
                });
            }
            Some(_) => {}
            None => self.cover = None,
        }
        self.redraw();
    }

    pub(super) fn scale(&self) -> f32 {
        self.shown
            .as_ref()
            .map_or(1.0, |shown| shown.window.scale_factor() as f32)
    }

    pub(super) fn active(&self) -> bool {
        !matches!(self.view.kind, "none" | "")
    }

    pub(super) fn length(&self) -> u64 {
        self.view.length_ms.unwrap_or(0)
    }

    pub(super) fn seekable(&self) -> bool {
        self.view.can_seek && self.length() > 0
    }

    pub(super) fn position(&self) -> u64 {
        if let Some(at) = self.dragging {
            return at;
        }
        let mut at = self.view.position_ms.unwrap_or(0);
        if self.view.playing && !self.view.loading {
            at += self.received.elapsed().as_millis() as u64;
        }
        match self.length() {
            0 => at,
            length => at.min(length),
        }
    }

    pub(super) fn spot_at(&self, at: PhysicalPosition<f64>) -> Option<(Spot, Rect)> {
        let (x, y) = (at.x as f32, at.y as f32);
        self.spots
            .iter()
            .find(|(_, rect, enabled)| {
                *enabled
                    && x >= rect.left()
                    && x <= rect.right()
                    && y >= rect.top()
                    && y <= rect.bottom()
            })
            .map(|(spot, rect, _)| (*spot, *rect))
    }

    pub(super) fn seek_point(&self, rect: Rect) -> u64 {
        let inset = 7.0 * self.scale();
        let share = ((self.pointer.x as f32 - rect.left() - inset) / (rect.width() - 2.0 * inset))
            .clamp(0.0, 1.0);
        (share as f64 * self.length() as f64) as u64
    }

    pub(super) fn ask(&self, action: &str, seconds: Option<f64>) {
        mini::act(
            &self.app,
            Asked {
                action: action.into(),
                seconds,
            },
        );
    }

    pub(super) fn scene(&self) -> Scene<'_> {
        Scene {
            view: &self.view,
            dark: self.dark,
            active: self.active(),
            hover: self.hover,
            cover: self
                .cover
                .as_ref()
                .and_then(|(_, picture)| picture.as_ref()),
            problem: self
                .problem
                .as_ref()
                .filter(|(_, since)| since.elapsed() < PROBLEM_SHOW)
                .map(|(text, _)| text.as_str()),
            marquee_elapsed: self.marquee_since.elapsed().as_secs_f32(),
            length: self.length(),
            position: self.position(),
            seekable: self.seekable(),
            volume_hud: self
                .volume_hud
                .filter(|(_, since)| since.elapsed() < VOLUME_HUD_SHOW)
                .map(|(volume, _)| volume),
        }
    }

    pub(super) fn paint(&mut self) {
        let Some((size, scale)) = self.shown.as_mut().and_then(|shown| {
            let size = shown.window.inner_size();
            let (width, height) = (NonZeroU32::new(size.width)?, NonZeroU32::new(size.height)?);
            shown.surface.resize(width, height).ok()?;
            Some((size, shown.window.scale_factor() as f32))
        }) else {
            return;
        };
        let Some(mut canvas) = self
            .canvas
            .take()
            .filter(|pixmap| pixmap.width() == size.width && pixmap.height() == size.height)
            .or_else(|| Pixmap::new(size.width, size.height))
        else {
            return;
        };
        let mut icons = std::mem::take(&mut self.icons);
        let mut fonts = self.fonts.take();
        let (spots, marquee_wait) = draw(
            &mut canvas,
            &mut icons,
            fonts.as_mut(),
            &self.scene(),
            scale,
        );
        self.icons = icons;
        self.fonts = fonts;
        if let Some(shown) = self.shown.as_mut()
            && let Ok(mut buffer) = shown.surface.buffer_mut()
        {
            for (out, pixel) in buffer.iter_mut().zip(canvas.pixels()) {
                *out = (u32::from(pixel.red()) << 16)
                    | (u32::from(pixel.green()) << 8)
                    | u32::from(pixel.blue());
            }
            let _ = buffer.present();
            self.spots = spots;
        }
        self.canvas = Some(canvas);
        self.marquee_next = marquee_wait.map(|delay| Instant::now() + delay);
        if self.view.playing && self.dragging.is_none() {
            self.next_tick = Some(Instant::now() + TICK);
        } else {
            self.next_tick = None;
        }
    }
}
