use super::*;
use crate::mini_draw::{Colors, Face};
use resvg::tiny_skia::Color;

pub(super) struct Scene<'a> {
    pub(super) view: &'a MiniView,
    pub(super) dark: bool,
    pub(super) active: bool,
    pub(super) hover: Option<Spot>,
    pub(super) cover: Option<&'a Pixmap>,
    pub(super) problem: Option<&'a str>,
    pub(super) marquee_elapsed: f32,
    pub(super) length: u64,
    pub(super) position: u64,
    pub(super) seekable: bool,
    pub(super) volume_hud: Option<f64>,
}

pub(super) fn draw(
    canvas: &mut Pixmap,
    icons: &mut Icons,
    fonts: Option<&mut Fonts>,
    scene: &Scene,
    scale: f32,
) -> (Vec<(Spot, Rect, bool)>, Option<Duration>) {
    let palette = colors(
        scene.dark,
        scene
            .view
            .accent
            .unwrap_or(soundscape_core::native_link::DEFAULT_ACCENT),
    );
    canvas.fill(palette.background);
    let mut frame = Frame {
        canvas,
        icons,
        scene,
        palette,
        scale,
        spots: Vec::new(),
    };
    frame.cover();
    let shown_love = scene.active && (scene.view.can_love || scene.view.loved);
    if shown_love {
        frame.love();
    }
    let Some(fonts) = fonts else {
        return (frame.spots, None);
    };
    let marquee_wait = frame.titles(fonts, shown_love);
    let row = PAD + COVER + 14.0 + PLAY_SIZE / 2.0;
    frame.transport(row);
    frame.seek_bar(fonts, row);
    if let Some(volume) = scene.volume_hud {
        frame.volume_hud(fonts, volume, row);
    }
    (frame.spots, marquee_wait)
}

struct Frame<'a> {
    canvas: &'a mut Pixmap,
    icons: &'a mut Icons,
    scene: &'a Scene<'a>,
    palette: Colors,
    scale: f32,
    spots: Vec<(Spot, Rect, bool)>,
}

#[derive(Clone, Copy)]
struct Line {
    left: f32,
    room: f32,
    top: f32,
    size: f32,
}

impl Frame<'_> {
    fn k(&self, value: f32) -> f32 {
        value * self.scale
    }

    fn point(&self, at: (f32, f32)) -> (f32, f32) {
        (self.k(at.0), self.k(at.1))
    }

    fn rect(&self, left: f32, top: f32, width: f32, height: f32) -> Option<Rect> {
        Rect::from_xywh(self.k(left), self.k(top), self.k(width), self.k(height))
    }

    fn panel(&mut self, rect: (f32, f32, f32, f32), radius: f32, color: Color) {
        if let Some(found) = self.rect(rect.0, rect.1, rect.2, rect.3) {
            let radius = self.k(radius);
            fill(self.canvas, found, radius, color);
        }
    }

    fn dot(&mut self, center: (f32, f32), radius: f32, color: Color) {
        let (center, radius) = (self.point(center), self.k(radius));
        circle(self.canvas, center, radius, color);
    }

    fn icon(&mut self, icon: Icon, solid: bool, tint: Color, center: (f32, f32), size: f32) {
        let (center, size) = (self.point(center), self.k(size));
        self.icons
            .draw(self.canvas, icon, solid, tint, center, size);
    }

    fn label(&mut self, faces: &[Face], words: &str, size: f32, center: (f32, f32), color: Color) {
        let (center, size) = (self.point(center), self.k(size));
        centered(self.canvas, faces, words, size, center, color);
    }

    fn button(&mut self, spot: Spot, center: (f32, f32), size: f32, enabled: bool) {
        let Some(rect) = self.rect(center.0 - size / 2.0, center.1 - size / 2.0, size, size) else {
            return;
        };
        if enabled && self.scene.hover == Some(spot) {
            let radius = self.k(size / 2.0);
            fill(self.canvas, rect, radius, faded(self.palette.muted, 0.15));
        }
        self.spots.push((spot, rect, enabled));
    }

    fn cover(&mut self) {
        let Some(rect) = self.rect(PAD, PAD, COVER, COVER) else {
            return;
        };
        let radius = self.k(4.0);
        let Some(picture) = self.scene.cover else {
            fill(self.canvas, rect, radius, faded(self.palette.muted, 0.15));
            return;
        };
        let Some(path) = rounded(rect, radius) else {
            return;
        };
        let paint = Paint {
            anti_alias: true,
            shader: Pattern::new(
                picture.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.0,
                Transform::from_scale(
                    rect.width() / picture.width() as f32,
                    rect.height() / picture.height() as f32,
                )
                .post_translate(rect.left(), rect.top()),
            ),
            ..Paint::default()
        };
        self.canvas.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    fn love(&mut self) {
        let view = self.scene.view;
        let center = (WIDTH - PAD - BUTTON / 2.0, PAD + COVER / 2.0);
        self.button(Spot::Button("love"), center, BUTTON, view.can_love);
        let tint = if view.loved {
            self.palette.accent
        } else {
            self.palette.muted
        };
        self.icon(Icon::Heart, view.loved, tint, center, 18.0);
    }

    fn titles(&mut self, fonts: &mut Fonts, shown_love: bool) -> Option<Duration> {
        let view = self.scene.view;
        let base_left = PAD + COVER + 12.0;
        let top = PAD + (COVER - 44.0) / 2.0;
        let mut left = base_left;
        if let Some(look) = view.visualizer.filter(|_| self.scene.active) {
            let at = (self.k(base_left), self.k(top + 18.0));
            let height = self.k(15.0);
            let color = if view.playing {
                self.palette.accent
            } else {
                faded(self.palette.muted, 0.45)
            };
            visualizer(
                self.canvas,
                at,
                height,
                self.scale,
                look.style,
                &visualizer_levels(view.playing, view.spectrum.as_deref(), look.bars),
                color,
            );
            left += visualizer_width(look.bars) + VISUALIZER_PAD;
        }
        let love_room = if shown_love { BUTTON + 8.0 } else { 0.0 };
        let title = if self.scene.active {
            view.title.as_str()
        } else {
            "Nothing playing"
        };
        let (second, tint) = match self.scene.problem {
            Some(problem) => (problem.to_string(), self.palette.error),
            None if self.scene.active => (
                format!("{} · {}", view.artist, view.source),
                self.palette.muted,
            ),
            None => ("Start a song in any player.".into(), self.palette.muted),
        };
        fonts.ensure_fallbacks_for(title);
        fonts.ensure_fallbacks_for(&second);
        let title_line = Line {
            left,
            room: (WIDTH - left - PAD - love_room).max(0.0),
            top,
            size: 16.0,
        };
        let second_line = Line {
            left: base_left,
            room: (WIDTH - base_left - PAD - love_room).max(0.0),
            top: top + 22.0,
            size: 15.0,
        };
        let text = self.palette.text;
        let title_overflow = self.marquee_line(&fonts.bold, title, title_line, text);
        let second_overflow = self.marquee_line(&fonts.regular, &second, second_line, tint);
        let elapsed = self.scene.marquee_elapsed;
        match (
            marquee_delay(elapsed, title_overflow, MARQUEE_FRAME),
            marquee_delay(elapsed, second_overflow, MARQUEE_FRAME),
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    fn marquee_line(&mut self, faces: &[Face], words: &str, line: Line, color: Color) -> f32 {
        let overflow = ((text_width(faces, words, self.k(line.size)) - self.k(line.room))
            / self.scale)
            .max(0.0);
        let step = marquee_step(self.scene.marquee_elapsed, overflow);
        let fade = self.k(8.0);
        let clip = TextClip {
            left: self.k(line.left),
            right: self.k(line.left + line.room),
            fade_left: if step.offset > 0.5 { fade } else { 0.0 },
            fade_right: if overflow > MARQUEE_MIN_OVERFLOW && step.offset < overflow - 0.5 {
                fade
            } else {
                0.0
            },
        };
        let at = (
            self.k(line.left - step.offset),
            self.k(baseline(faces, line.size, line.top, 22.0)),
        );
        let size = self.k(line.size);
        text_clipped(self.canvas, faces, words, size, at, clip, color);
        overflow
    }

    fn transport(&mut self, row: f32) {
        let view = self.scene.view;
        let active = self.scene.active;
        let middle = WIDTH / 2.0;
        if let Some(on) = view.shuffle {
            let center = (middle - MODE_STEP, row);
            self.mode_toggle(Spot::Button("shuffle"), Icon::Shuffle, on, center);
        }
        let previous = (middle - SKIP_STEP, row);
        self.skip(
            Spot::Button("previous"),
            Icon::Previous,
            view.can_skip,
            previous,
        );
        let toggle = (middle, row);
        self.button(Spot::Button("toggle"), toggle, PLAY_SIZE, active);
        let grow = if active && self.scene.hover == Some(Spot::Button("toggle")) {
            1.06
        } else {
            1.0
        };
        let face = faded(self.palette.text, if active { 1.0 } else { 0.4 });
        self.dot(toggle, PLAY_SIZE / 2.0 * grow, face);
        let symbol = if view.playing {
            Icon::Pause
        } else {
            Icon::Play
        };
        self.icon(symbol, true, self.palette.background, toggle, 20.0);
        let next = (middle + SKIP_STEP, row);
        self.skip(Spot::Button("next"), Icon::Next, view.can_next, next);
        if let Some(mode) = view.repeat.as_deref() {
            let icon = if mode == "one" {
                Icon::RepeatOne
            } else {
                Icon::Repeat
            };
            let center = (middle + MODE_STEP, row);
            self.mode_toggle(Spot::Button("repeat"), icon, mode != "off", center);
        }
    }

    fn skip(&mut self, spot: Spot, icon: Icon, enabled: bool, center: (f32, f32)) {
        self.button(spot, center, BUTTON, enabled);
        let tint = faded(self.palette.text, if enabled { 1.0 } else { 0.4 });
        self.icon(icon, true, tint, center, 20.0);
    }

    fn mode_toggle(&mut self, spot: Spot, icon: Icon, on: bool, center: (f32, f32)) {
        self.button(spot, center, BUTTON, true);
        let tint = if on {
            self.palette.accent
        } else {
            self.palette.muted
        };
        self.icon(icon, false, tint, center, 18.0);
        if on {
            self.dot((center.0, center.1 + 13.0), 2.0, self.palette.accent);
        }
    }

    fn seek_bar(&mut self, fonts: &Fonts, row: f32) {
        let seek_row = row + PLAY_SIZE / 2.0 + 12.0 + 10.0;
        let (length, at, seekable) = (self.scene.length, self.scene.position, self.scene.seekable);
        let muted = self.palette.muted;
        let left_time = (PAD + TIME_WIDTH / 2.0, seek_row);
        let right_time = (WIDTH - PAD - TIME_WIDTH / 2.0, seek_row);
        self.label(&fonts.regular, &clock(at), 12.0, left_time, muted);
        self.label(&fonts.regular, &clock(length), 12.0, right_time, muted);
        let bar_left = PAD + TIME_WIDTH + 4.0;
        let bar_width = WIDTH - 2.0 * (PAD + TIME_WIDTH + 4.0);
        let share = if length > 0 {
            (at as f32 / length as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let track = (bar_left, seek_row - 2.0, bar_width, 4.0);
        self.panel(track, 2.0, faded(muted, 0.35));
        if share > 0.0 {
            let played = (bar_left, seek_row - 2.0, bar_width * share, 4.0);
            self.panel(played, 2.0, self.palette.accent);
        }
        if seekable {
            let knob = (bar_left + bar_width * share, seek_row);
            self.dot(knob, 7.0, self.palette.background);
            self.dot(knob, 5.0, self.palette.accent);
        }
        if let Some(rect) = self.rect(bar_left - 7.0, seek_row - 10.0, bar_width + 14.0, 20.0) {
            self.spots.push((Spot::Seek, rect, seekable));
        }
    }

    fn volume_hud(&mut self, fonts: &Fonts, volume: f64, row: f32) {
        let (hud_w, hud_h) = (152.0, 30.0);
        let hud_x = (WIDTH - hud_w) / 2.0;
        let hud_y = row - hud_h / 2.0;
        let border = (hud_x - 1.0, hud_y - 1.0, hud_w + 2.0, hud_h + 2.0);
        self.panel(border, (hud_h + 2.0) / 2.0, faded(self.palette.text, 0.16));
        let inside = (hud_x, hud_y, hud_w, hud_h);
        self.panel(inside, hud_h / 2.0, self.palette.background);
        let percent = (volume.clamp(0.0, 1.0) * 100.0).round() as u8;
        let speaker = match percent {
            0 => Icon::SpeakerMuted,
            1..=50 => Icon::SpeakerLow,
            _ => Icon::Speaker,
        };
        let tint = if percent > 0 {
            self.palette.accent
        } else {
            self.palette.muted
        };
        self.icon(speaker, false, tint, (hud_x + 20.0, row), 16.0);
        let track_x = hud_x + 36.0;
        let track_w = 56.0;
        let track = (track_x, row - 2.0, track_w, 4.0);
        self.panel(track, 2.0, faded(self.palette.muted, 0.3));
        let filled = (volume.clamp(0.0, 1.0) as f32) * track_w;
        if filled > 0.0 {
            self.panel((track_x, row - 2.0, filled, 4.0), 2.0, self.palette.accent);
        }
        let center = (hud_x + hud_w - 28.0, row);
        let text = self.palette.text;
        self.label(&fonts.bold, &format!("{percent}%"), 12.0, center, text);
    }
}
