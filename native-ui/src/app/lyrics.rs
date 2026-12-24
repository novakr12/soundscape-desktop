use crate::api::{self, LyricsState};
use crate::app::state::LyricScrollGlide;
use crate::app::{App, Message, Screen};
use crate::icons::{self, Icon};
use crate::motion;
use crate::smooth_scroll::smooth_scroll_with_wheel;
use crate::theme;
use iced::widget::{
    Column, button, column, container, opaque, operation, row, scrollable, space, stack, text,
};
use iced::{Alignment, Color, Element, Fill, Task};
use soundscape_core::native::Snapshot;
use std::time::{Duration, Instant};

const LYRICS_PANEL_WIDTH: f32 = 340.0;
const LYRICS_DOCK_MIN_WIDTH: f32 = 1120.0;
const LYRICS_FLOAT_MAX_HEIGHT: f32 = 512.0;
const LYRIC_FOCUS_MS: f32 = 320.0;
const LYRIC_SCROLL_MIN_MS: f32 = 380.0;
const LYRIC_SCROLL_MAX_MS: f32 = 520.0;
pub(super) const LYRIC_SCROLL_EPSILON: f32 = 0.0002;
const MANUAL_SCROLL_PAUSE: Duration = Duration::from_secs(4);
const LONGEST_SNAPSHOT_AGE: Duration = Duration::from_millis(500);
const HALF_TICK_SECONDS: f64 = 0.125;

fn lyric_time(now: &Snapshot, age: Duration) -> f64 {
    let time = now.time.max(0.0);
    if !now.playing || now.loading {
        return time;
    }
    let ahead = time + age.min(LONGEST_SNAPSHOT_AGE).as_secs_f64() + HALF_TICK_SECONDS;
    ahead.min(now.duration.unwrap_or(f64::MAX)).max(time)
}

pub(super) fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

pub(super) fn mix_color(from: Color, to: Color, t: f32) -> Color {
    let w = t.clamp(0.0, 1.0);
    let inv = 1.0 - w;
    Color {
        r: from.r * inv + to.r * w,
        g: from.g * inv + to.g * w,
        b: from.b * inv + to.b * w,
        a: from.a * inv + to.a * w,
    }
}

pub(super) fn lyric_role_color(
    index: usize,
    active: Option<usize>,
    accent: Color,
    muted: Color,
) -> Color {
    match active {
        Some(at) if index == at => accent,
        Some(at) if index < at => Color { a: 0.42, ..muted },
        _ => muted,
    }
}

pub(super) fn lyric_focus_visual(
    index: usize,
    prev: Option<usize>,
    active: Option<usize>,
    focus_t: f32,
    accent: Color,
    muted: Color,
) -> (Color, f32, bool) {
    let eased = ease_out_cubic(focus_t);
    let before_color = lyric_role_color(index, prev, accent, muted);
    let after_color = lyric_role_color(index, active, accent, muted);
    let color = mix_color(before_color, after_color, eased);
    let before_focus = if prev == Some(index) { 1.0 } else { 0.0 };
    let after_focus = if active == Some(index) { 1.0 } else { 0.0 };
    let focus_strength = (before_focus + (after_focus - before_focus) * eased).clamp(0.0, 1.0);
    let is_bold = focus_strength >= 0.5;
    (color, focus_strength, is_bold)
}

impl LyricScrollGlide {
    pub(super) fn active(&self) -> bool {
        self.start.is_some()
    }

    pub(super) fn stop(&mut self) {
        *self = Self::default();
    }

    fn eval(&self, u: f32) -> f32 {
        let ease = u * u * (3.0 - 2.0 * u);
        let launch = u * (1.0 - u) * (1.0 - u);
        self.from + self.total * ease + self.lead * launch
    }

    fn speed(&self, u: f32) -> f32 {
        let ease = 6.0 * u * (1.0 - u);
        let launch = (1.0 - u) * (1.0 - 3.0 * u);
        (self.total * ease + self.lead * launch) / self.duration_ms
    }

    pub(super) fn retarget(&mut self, current: f32, target: f32, now: Instant) {
        let target = target.clamp(0.0, 1.0);
        let (pos, vel) = match self.start {
            Some(start) => {
                let u = (now.saturating_duration_since(start).as_secs_f32() * 1000.0
                    / self.duration_ms)
                    .clamp(0.0, 1.0);
                (self.eval(u).clamp(0.0, 1.0), self.speed(u))
            }
            None => (current.clamp(0.0, 1.0), 0.0),
        };
        let total = target - pos;
        if total.abs() <= LYRIC_SCROLL_EPSILON {
            self.stop();
            return;
        }
        let share = (total.abs() / 0.35).clamp(0.0, 1.0);
        let duration_ms = LYRIC_SCROLL_MIN_MS + share * (LYRIC_SCROLL_MAX_MS - LYRIC_SCROLL_MIN_MS);
        let lead = if vel * total > 0.0 {
            let max_lead = 2.5 * total.abs();
            (vel * duration_ms).clamp(-max_lead, max_lead)
        } else {
            0.0
        };
        *self = Self {
            start: Some(now),
            duration_ms,
            from: pos,
            total,
            lead,
        };
    }

    pub(super) fn sample(&mut self, now: Instant) -> Option<f32> {
        let start = self.start?;
        let u = (now.saturating_duration_since(start).as_secs_f32() * 1000.0 / self.duration_ms)
            .clamp(0.0, 1.0);
        if u >= 1.0 {
            let end = (self.from + self.total).clamp(0.0, 1.0);
            *self = Self::default();
            Some(end)
        } else {
            Some(self.eval(u).clamp(0.0, 1.0))
        }
    }
}

impl App {
    pub(super) fn on_lyrics_loaded(
        &mut self,
        generation: u64,
        track_id: String,
        lyrics_state: LyricsState,
    ) -> Task<Message> {
        if super::playback::should_apply_lyrics(
            self.lyrics.generation,
            self.lyrics.track_id.as_deref(),
            self.snapshot.as_ref().map(|s| s.track.track_id.as_str()),
            generation,
            &track_id,
        ) {
            self.lyrics.state = lyrics_state;
            self.lyrics.active_idx = None;
            self.lyrics.prev_idx = None;
            self.lyrics.focus_started = None;
            self.lyrics.focus_t = 1.0;
            return self.sync_lyrics_focus(std::time::Instant::now(), true);
        }
        Task::none()
    }

    pub(super) fn lyrics_animating(&self) -> bool {
        self.lyrics_on_screen()
            && (self.lyrics.pending_snap
                || self.lyrics.scroll_glide.active()
                || self.lyrics.focus_started.is_some())
    }

    fn lyrics_view_geometry(&self) -> (f32, f32, f32) {
        match self.nav.screen {
            Screen::Theater => {
                let line_size = 20.0;
                if self.window.width >= 880.0 {
                    let w = (self.window.width.min(1152.0) - 48.0 - 340.0 - 32.0 - 32.0 - 36.0)
                        .max(240.0);
                    let h = (self.window.height - 190.0).max(200.0);
                    (line_size, w, h)
                } else {
                    let w = (self.window.width.min(1152.0) - 48.0 - 32.0 - 36.0).max(220.0);
                    let h = (self.window.height - 334.0).max(180.0);
                    (line_size, w, h)
                }
            }
            _ if self.window.width >= LYRICS_DOCK_MIN_WIDTH => {
                let w = (LYRICS_PANEL_WIDTH - 28.0 - 36.0).max(180.0);
                let h = (self.window.height - 180.0).max(200.0);
                (16.0, w, h)
            }
            _ => {
                let w = (LYRICS_PANEL_WIDTH - 28.0 - 36.0).max(180.0);
                let h = ((self.window.height * 0.6).min(LYRICS_FLOAT_MAX_HEIGHT) - 64.0).max(160.0);
                (16.0, w, h)
            }
        }
    }

    fn lyrics_scroll_target(&self, active: usize, lyrics: &api::Lyrics) -> f32 {
        let (line_size, est_width, est_height) = self.lyrics_view_geometry();
        let viewport_height = self
            .lyrics
            .viewport_height
            .filter(|h| h.is_finite() && *h > 1.0)
            .unwrap_or(est_height);
        centered_lyrics_scroll_offset(
            &lyrics.lines,
            active,
            line_size,
            est_width,
            viewport_height,
            self.lyrics.content_height,
            lyrics_source_label(&lyrics.source).is_some(),
        )
    }

    pub(super) fn sync_lyrics_focus(&mut self, now: Instant, snap: bool) -> Task<Message> {
        if !self.lyrics_on_screen() {
            return Task::none();
        }
        let (Some(snapshot), LyricsState::Found(lyrics)) = (&self.snapshot, &self.lyrics.state)
        else {
            return Task::none();
        };
        if !lyrics.synced {
            return Task::none();
        }
        let next_active = api::active_lyric_index(
            &lyrics.lines,
            lyric_time(snapshot, now.saturating_duration_since(self.snapshot_at)),
        );
        let changed = self.lyrics.active_idx != next_active;
        if !changed && !(snap && next_active.is_some()) {
            return Task::none();
        }
        if snap {
            self.lyrics.prev_idx = next_active;
            self.lyrics.active_idx = next_active;
            self.lyrics.focus_started = None;
            self.lyrics.focus_t = 1.0;
        } else if changed {
            self.lyrics.prev_idx = self.lyrics.active_idx;
            self.lyrics.active_idx = next_active;
            self.lyrics.focus_started = Some(now);
            self.lyrics.focus_t = 0.0;
        }
        if let Some(active) = next_active {
            let target = self.lyrics_scroll_target(active, lyrics);
            if snap {
                self.lyrics.scroll_glide.stop();
                self.lyrics.scroll_current = target;
                self.lyrics.pending_snap = true;
                self.lyrics.needs_measured_snap = true;
                return operation::snap_to(
                    Self::lyrics_scroll_id(),
                    operation::RelativeOffset {
                        x: Some(0.0),
                        y: Some(target),
                    },
                );
            } else if !self
                .lyrics
                .user_scroll_until
                .is_some_and(|until| now < until)
            {
                self.lyrics
                    .scroll_glide
                    .retarget(self.lyrics.scroll_current, target, now);
            }
        }
        Task::none()
    }

    pub(super) fn on_lyric_frame(&mut self, now: Instant) -> Task<Message> {
        if !self.lyrics_on_screen() {
            self.lyrics.focus_started = None;
            self.lyrics.focus_t = 1.0;
            self.lyrics.prev_idx = self.lyrics.active_idx;
            self.lyrics.scroll_glide.stop();
            self.lyrics.pending_snap = false;
            self.lyrics.needs_measured_snap = false;
            return Task::none();
        }
        if self.lyrics.pending_snap {
            self.lyrics.pending_snap = false;
            if let LyricsState::Found(lyrics) = &self.lyrics.state
                && lyrics.synced
                && let Some(active) = self.lyrics.active_idx.or_else(|| {
                    self.snapshot.as_ref().and_then(|s| {
                        let age = now.saturating_duration_since(self.snapshot_at);
                        api::active_lyric_index(&lyrics.lines, lyric_time(s, age))
                    })
                })
            {
                let target = self.lyrics_scroll_target(active, lyrics);
                self.lyrics.scroll_glide.stop();
                self.lyrics.scroll_current = target;
                return operation::snap_to(
                    Self::lyrics_scroll_id(),
                    operation::RelativeOffset {
                        x: Some(0.0),
                        y: Some(target),
                    },
                );
            }
        }
        if let Some(started) = self.lyrics.focus_started {
            let t = (now.saturating_duration_since(started).as_secs_f32() * 1000.0
                / LYRIC_FOCUS_MS)
                .clamp(0.0, 1.0);
            if t >= 1.0 {
                self.lyrics.focus_t = 1.0;
                self.lyrics.focus_started = None;
                self.lyrics.prev_idx = self.lyrics.active_idx;
            } else {
                self.lyrics.focus_t = t;
            }
        }
        if let Some(next_y) = self.lyrics.scroll_glide.sample(now) {
            self.lyrics.scroll_current = next_y;
            return operation::snap_to(
                Self::lyrics_scroll_id(),
                operation::RelativeOffset {
                    x: Some(0.0),
                    y: Some(next_y),
                },
            );
        }
        Task::none()
    }

    pub(super) fn on_lyrics_user_scrolled(&mut self) {
        self.lyrics.scroll_glide.stop();
        self.lyrics.pending_snap = false;
        self.lyrics.needs_measured_snap = false;
        self.lyrics.user_scroll_until = Some(Instant::now() + MANUAL_SCROLL_PAUSE);
    }

    pub(super) fn on_lyrics_viewport_scrolled(
        &mut self,
        relative_y: f32,
        viewport_height: f32,
        content_height: f32,
    ) -> Task<Message> {
        if viewport_height.is_finite()
            && viewport_height > 0.0
            && content_height.is_finite()
            && content_height > 0.0
        {
            self.lyrics.viewport_height = Some(viewport_height);
            self.lyrics.content_height = Some(content_height);
        }
        if !self.lyrics.scroll_glide.active() && relative_y.is_finite() {
            self.lyrics.scroll_current = relative_y.clamp(0.0, 1.0);
        }
        if self.lyrics.needs_measured_snap
            && !self.lyrics.pending_snap
            && self.lyrics.viewport_height.is_some()
            && self.lyrics.content_height.is_some()
        {
            self.lyrics.needs_measured_snap = false;
            let now = Instant::now();
            if self.lyrics_on_screen()
                && !self.lyrics.scroll_glide.active()
                && !self
                    .lyrics
                    .user_scroll_until
                    .is_some_and(|until| now < until)
                && let LyricsState::Found(lyrics) = &self.lyrics.state
                && lyrics.synced
                && let Some(active) = self.lyrics.active_idx
            {
                let target = self.lyrics_scroll_target(active, lyrics);
                if (target - self.lyrics.scroll_current).abs() > 0.002 {
                    self.lyrics.scroll_current = target;
                    return operation::snap_to(
                        Self::lyrics_scroll_id(),
                        operation::RelativeOffset {
                            x: Some(0.0),
                            y: Some(target),
                        },
                    );
                }
            }
        }
        Task::none()
    }

    pub(super) fn view_main_with_lyrics(&self) -> Element<'_, Message> {
        let mut main = row![self.view_main()].height(Fill);
        let mut floating = None;
        if self.lyrics.panel_open {
            if self.window.width >= LYRICS_DOCK_MIN_WIDTH {
                let rule = container(space().width(1))
                    .height(Fill)
                    .style(theme::hairline);
                main = main
                    .push(rule)
                    .push(motion::slide_left(self.view_lyrics_panel().height(Fill)));
            } else {
                let height = (self.window.height * 0.6).min(LYRICS_FLOAT_MAX_HEIGHT);
                let panel = self
                    .view_lyrics_panel()
                    .height(height)
                    .style(theme::finder_dialog);
                floating = Some(
                    container(motion::slide_left(opaque(panel)))
                        .width(Fill)
                        .height(Fill)
                        .align_right(Fill)
                        .align_bottom(Fill)
                        .padding(16),
                );
            }
        }
        stack![main].push(floating).width(Fill).height(Fill).into()
    }

    pub(super) fn view_lyrics_panel(&self) -> iced::widget::Container<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let time = self.snapshot.as_ref().map_or(0.0, |s| s.time.max(0.0));
        let head = row![
            text("Lyrics").size(16).font(theme::BOLD_FONT).width(Fill),
            button(icons::icon(Icon::Close, 14.0, muted))
                .style(theme::icon_button)
                .padding([5, 6])
                .on_press(Message::ToggleLyricsPanel),
        ]
        .align_y(Alignment::Center);
        container(column![head, self.view_lyrics(16.0, time)].spacing(8))
            .padding([12, 14])
            .width(LYRICS_PANEL_WIDTH)
    }

    pub(super) fn view_lyrics(&self, line_size: f32, time: f64) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();
        let note = |message: &'static str| text(message).size(line_size - 4.0).color(muted);
        let mut body = Column::new().spacing(line_size * 0.5);
        let mut source = None;
        match &self.lyrics.state {
            LyricsState::Idle | LyricsState::Loading => {
                body = body.push(note("Looking for lyrics…"))
            }
            LyricsState::Empty => body = body.push(note("No lyrics found for this song.")),
            LyricsState::Unavailable => {
                body = body.push(note(
                    "Rebuild the Soundscape web server so /api/lyrics accepts API tokens.",
                ));
            }
            LyricsState::Found(lyrics) if lyrics.instrumental => {
                source = lyrics_source_label(&lyrics.source);
                body = body.push(note("Instrumental"));
            }
            LyricsState::Found(lyrics) => {
                source = lyrics_source_label(&lyrics.source);
                let active = if !lyrics.synced {
                    None
                } else if self.lyrics.focus_started.is_some() {
                    self.lyrics.active_idx
                } else {
                    self.lyrics
                        .active_idx
                        .or_else(|| api::active_lyric_index(&lyrics.lines, time))
                };
                let prev = if self.lyrics.focus_started.is_some() {
                    self.lyrics.prev_idx
                } else {
                    active
                };
                for (i, line) in lyrics.lines.iter().enumerate() {
                    if line.text.trim().is_empty() {
                        body = body.push(space().height(line_size * 0.5));
                        continue;
                    }
                    let (color, focus_strength, is_bold) = if lyrics.synced {
                        lyric_focus_visual(i, prev, active, self.lyrics.focus_t, accent, muted)
                    } else {
                        (theme.palette().text, 0.0, false)
                    };
                    let size = if lyrics.synced {
                        line_size
                    } else {
                        line_size - 2.0
                    };
                    let mut label = text(&line.text).size(size).color(color);
                    if is_bold {
                        label = label.font(theme::BOLD_FONT);
                    }
                    body = body.push(match line.at {
                        Some(at) => Element::from(
                            button(label)
                                .width(Fill)
                                .padding([6, 10])
                                .style(theme::lyric_row_button(focus_strength))
                                .on_press(Message::SeekTo(at)),
                        ),
                        None => container(label).padding([2, 10]).into(),
                    });
                }
            }
        }
        if let Some(label) = source {
            body = body
                .push(space().height(line_size * 0.5))
                .push(text(label).size(12).color(muted));
        }
        smooth_scroll_with_wheel(
            scrollable(body)
                .id(Self::lyrics_scroll_id())
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::default().spacing(10),
                ))
                .on_scroll(|vp| Message::LyricsScrolled {
                    relative_y: vp.relative_offset().y,
                    viewport_height: vp.bounds().height,
                    content_height: vp.content_bounds().height,
                })
                .height(Fill),
            || Message::LyricsUserScrolled,
        )
    }
}

pub(super) fn centered_lyrics_scroll_offset(
    lines: &[api::LyricLine],
    active_idx: usize,
    line_size: f32,
    viewport_width: f32,
    viewport_height: f32,
    content_height: Option<f32>,
    has_source_footer: bool,
) -> f32 {
    if lines.len() <= 1 {
        return 0.0;
    }
    let idx = active_idx.min(lines.len() - 1);
    let spacing = line_size * 0.5;
    let avail_w = viewport_width.max(120.0);
    let char_w = (line_size * 0.52).max(1.0);
    let line_h = line_size * 1.3;

    let mut y = 0.0f32;
    let mut active_top = 0.0f32;
    let mut active_h = line_h;

    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            y += spacing;
        }
        let h = if line.text.trim().is_empty() {
            line_size * 0.5
        } else {
            let chars = line.text.chars().count().max(1) as f32;
            let wrapped = ((chars * char_w) / avail_w).ceil().max(1.0);
            let pad = if line.at.is_some() { 12.0 } else { 4.0 };
            wrapped * line_h + pad
        };
        if i == idx {
            active_top = y;
            active_h = h;
        }
        y += h;
    }

    if has_source_footer {
        y += spacing + line_size * 0.5 + spacing + 16.0;
    }

    let est_total_h = y.max(1.0);
    let total_h = content_height
        .filter(|h| h.is_finite() && *h > 0.0)
        .unwrap_or(est_total_h);
    let max_scroll = total_h - viewport_height;
    if max_scroll <= 1.0 {
        return 0.0;
    }

    let center_frac = ((active_top + active_h * 0.5) / est_total_h).clamp(0.0, 1.0);
    let active_center_y = center_frac * total_h;
    let scroll_top = (active_center_y - viewport_height * 0.5).clamp(0.0, max_scroll);
    (scroll_top / max_scroll).clamp(0.0, 1.0)
}

#[cfg(test)]
pub fn lyrics_scroll_offset(active_idx: usize, total_lines: usize) -> f32 {
    if total_lines <= 1 {
        return 0.0;
    }
    let line_size = 16.0f32;
    let spacing = line_size * 0.5;
    let row_h = line_size * 1.3 + 12.0;
    let step = row_h + spacing;
    let total_h = total_lines as f32 * row_h + (total_lines - 1) as f32 * spacing;
    let viewport_h = 420.0f32;
    let max_scroll = total_h - viewport_h;
    if max_scroll <= 1.0 {
        return 0.0;
    }
    let idx = active_idx.min(total_lines - 1);
    let center_y = idx as f32 * step + row_h * 0.5;
    ((center_y - viewport_h * 0.5) / max_scroll).clamp(0.0, 1.0)
}

pub(super) fn lyrics_source_label(source: &str) -> Option<&'static str> {
    match source {
        "navidrome" => Some("From your Navidrome"),
        "lrclib" => Some("From LRCLIB"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lyric_glide_eases_and_lands_at_exact_target() {
        let mut glide = LyricScrollGlide::default();
        let start = Instant::now();
        glide.retarget(0.1, 0.4, start);
        assert!(glide.active());

        let mut samples = Vec::new();
        let mut last_y = 0.1;
        for step in 1..=80 {
            if let Some(y) = glide.sample(start + Duration::from_millis(step * 8)) {
                assert!(y >= last_y - 1e-6);
                last_y = y;
                samples.push(y);
            } else {
                break;
            }
        }
        assert!(!glide.active());
        assert!((*samples.last().unwrap() - 0.4).abs() < 1e-5);
        // Hermite curve starts gentler than its mid-glide speed and decelerates at the end.
        let first_delta = samples[0] - 0.1;
        let mid = samples.len() / 2;
        let mid_delta = samples[mid] - samples[mid - 1];
        let end_delta = samples[samples.len() - 1] - samples[samples.len() - 2];
        assert!(first_delta < mid_delta && end_delta < mid_delta);
    }

    #[test]
    fn lyric_glide_retargets_smoothly_without_stalling_or_overshooting() {
        let mut glide = LyricScrollGlide::default();
        let start = Instant::now();
        glide.retarget(0.0, 0.2, start);
        let at_160 = glide.sample(start + Duration::from_millis(160)).unwrap();
        let at_168 = glide.sample(start + Duration::from_millis(168)).unwrap();
        let prev_step = at_168 - at_160;

        let retarget_at = start + Duration::from_millis(168);
        glide.retarget(at_168, 0.5, retarget_at);
        let first_after = glide
            .sample(retarget_at + Duration::from_millis(8))
            .unwrap();
        assert!(first_after - at_168 >= prev_step * 0.75);

        let mut final_y = first_after;
        for step in 2..=120 {
            if let Some(y) = glide.sample(retarget_at + Duration::from_millis(step * 8)) {
                assert!(y >= final_y - 1e-6 && y <= 0.5 + 1e-5);
                final_y = y;
            } else {
                break;
            }
        }
        assert!(!glide.active());
        assert!((final_y - 0.5).abs() < 1e-5);
    }

    #[test]
    fn lyric_glide_stop_halts_immediately() {
        let mut glide = LyricScrollGlide::default();
        let start = Instant::now();
        glide.retarget(0.2, 0.8, start);
        assert!(glide.active());
        glide.stop();
        assert!(!glide.active());
        assert_eq!(glide.sample(start + Duration::from_millis(50)), None);
    }

    #[test]
    fn lyric_focus_crossfades_forward_and_backward() {
        let accent = Color::from_rgb8(0x1d, 0xb9, 0x54);
        let muted = Color::from_rgb8(0x99, 0x99, 0x99);
        let past = Color { a: 0.42, ..muted };

        // Forward from line 2 -> line 3
        let (c0_old, f0_old, b0_old) = lyric_focus_visual(2, Some(2), Some(3), 0.0, accent, muted);
        let (c0_new, f0_new, b0_new) = lyric_focus_visual(3, Some(2), Some(3), 0.0, accent, muted);
        assert_eq!(c0_old, accent);
        assert_eq!(f0_old, 1.0);
        assert!(b0_old);
        assert_eq!(c0_new, muted);
        assert_eq!(f0_new, 0.0);
        assert!(!b0_new);

        let (cm_old, fm_old, bm_old) = lyric_focus_visual(2, Some(2), Some(3), 0.5, accent, muted);
        let (cm_new, fm_new, bm_new) = lyric_focus_visual(3, Some(2), Some(3), 0.5, accent, muted);
        assert!(cm_old.a > past.a && cm_old.a < accent.a);
        assert!(cm_new.g > muted.g && cm_new.g < accent.g);
        assert!(fm_old < 0.5 && fm_new > 0.5);
        assert!(!bm_old && bm_new);

        let (c1_old, f1_old, b1_old) = lyric_focus_visual(2, Some(2), Some(3), 1.0, accent, muted);
        let (c1_new, f1_new, b1_new) = lyric_focus_visual(3, Some(2), Some(3), 1.0, accent, muted);
        assert_eq!(c1_old, past);
        assert_eq!(f1_old, 0.0);
        assert!(!b1_old);
        assert_eq!(c1_new, accent);
        assert_eq!(f1_new, 1.0);
        assert!(b1_new);

        // Seek backward from line 5 -> line 1: line 1 transitions from `past` -> `accent`, line 5 transitions from `accent` -> `muted`.
        let (b_start, _, _) = lyric_focus_visual(1, Some(5), Some(1), 0.0, accent, muted);
        let (b_end, _, _) = lyric_focus_visual(1, Some(5), Some(1), 1.0, accent, muted);
        assert_eq!(b_start, past);
        assert_eq!(b_end, accent);

        let (o_start, _, _) = lyric_focus_visual(5, Some(5), Some(1), 0.0, accent, muted);
        let (o_end, _, _) = lyric_focus_visual(5, Some(5), Some(1), 1.0, accent, muted);
        assert_eq!(o_start, accent);
        assert_eq!(o_end, muted);

        // Unrelated line remains muted/past with zero focus.
        let (u_color, u_focus, u_bold) =
            lyric_focus_visual(4, Some(2), Some(3), 0.4, accent, muted);
        assert_eq!(u_color, muted);
        assert_eq!(u_focus, 0.0);
        assert!(!u_bold);
    }

    #[test]
    fn centers_active_lyric_without_drifting_below_viewport() {
        let mut lines = Vec::new();
        for i in 0..45 {
            if i == 10 || i == 22 || i == 34 {
                lines.push(api::LyricLine {
                    at: Some(i as f64 * 3.0),
                    text: String::new(),
                });
            } else {
                lines.push(api::LyricLine {
                    at: Some(i as f64 * 3.0),
                    text: format!("Lyrics line number {i}"),
                });
            }
        }
        let viewport_w = 276.0;
        let viewport_h = 368.0;
        let line_size = 16.0;

        // First line sits at the top.
        assert_eq!(
            centered_lyrics_scroll_offset(
                &lines, 0, line_size, viewport_w, viewport_h, None, false
            ),
            0.0
        );

        // Compute content height using actual spacing rules, then check line 36 stays centered.
        let content_h = 1800.0;
        let rel_36 = centered_lyrics_scroll_offset(
            &lines,
            36,
            line_size,
            viewport_w,
            viewport_h,
            Some(content_h),
            false,
        );
        let scroll_top = rel_36 * (content_h - viewport_h);
        // Line 36 is ~80% through the song (~1440px), so its center must fall inside the viewport.
        let approx_line_36_y = 0.79 * content_h;
        assert!(
            approx_line_36_y >= scroll_top + viewport_h * 0.35
                && approx_line_36_y <= scroll_top + viewport_h * 0.65,
            "expected line 36 ({approx_line_36_y}) centered in [{scroll_top}, {}]",
            scroll_top + viewport_h
        );

        // Short lyrics that fit inside the viewport never scroll.
        let short = &lines[..5];
        assert_eq!(
            centered_lyrics_scroll_offset(short, 4, line_size, viewport_w, viewport_h, None, false),
            0.0
        );
    }

    #[test]
    fn lyrics_run_ahead_of_an_old_snapshot_only_while_playing() {
        let paused = crate::app::playback::tests::paused_snapshot();
        let playing = Snapshot {
            playing: true,
            ..paused.clone()
        };
        let loading = Snapshot {
            loading: true,
            ..playing.clone()
        };
        let ending = Snapshot {
            time: 199.9,
            ..playing.clone()
        };
        let age = Duration::from_millis(250);
        assert_eq!(lyric_time(&paused, age), 12.5);
        assert_eq!(lyric_time(&loading, age), 12.5);
        assert_eq!(lyric_time(&playing, age), 12.875);
        assert_eq!(lyric_time(&playing, Duration::from_secs(9)), 13.125);
        assert_eq!(lyric_time(&ending, age), 200.0);
    }
}
