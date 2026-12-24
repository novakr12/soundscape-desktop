use crate::app::Message;
use iced::mouse;
use iced::widget::canvas::{self, Action, Frame, Geometry, Path, Program};
use iced::widget::image::Handle;
use iced::window;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};
use soundscape_core::native::{
    Bounce, SPECTRUM_REST, SpectrumFeed, Style as VisualizerStyle, WAVEFORM_BARS,
    WAVEFORM_MAX_PEAK, WAVEFORM_MIN_BAR_FRAC, resample_peaks,
};
use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

const UNFOCUSED_FRAME: Duration = Duration::from_millis(30);

#[derive(Debug, Default)]
pub struct VisualizerState {
    levels: Vec<f32>,
    color_mix: Option<f32>,
    last_frame: Option<Instant>,
    unfocused: bool,
}

impl VisualizerState {
    fn next_frame(&self, now: Instant) -> Action<Message> {
        if self.unfocused {
            Action::request_redraw_at(now + UNFOCUSED_FRAME)
        } else {
            Action::request_redraw()
        }
    }
}

#[derive(Clone)]
pub struct VisualizerCanvas {
    pub feed: Option<SpectrumFeed>,
    pub playing: bool,
    pub style: VisualizerStyle,
    pub bounce: Bounce,
    pub bars: usize,
    pub accent: Color,
    pub muted: Color,
    pub compact: bool,
}

pub fn visualizer_size(bars: usize, style: VisualizerStyle, compact: bool) -> (f32, f32) {
    let count = bars.clamp(1, 12) as f32;
    match (style, compact) {
        (VisualizerStyle::Dots, true) => (count * 3.5 + (count - 1.0) * 2.0 + 3.0, 28.0),
        (VisualizerStyle::Dots, false) => (count * 5.0 + (count - 1.0) * 4.0 + 4.0, 44.0),
        (VisualizerStyle::Wave, true) => (count * 3.0 + (count - 1.0) * 2.0 + 2.0, 36.0),
        (VisualizerStyle::Wave, false) => (count * 4.0 + (count - 1.0) * 4.0 + 2.0, 56.0),
        (_, true) => (count * 3.0 + (count - 1.0) * 2.0 + 2.0, 28.0),
        (_, false) => (count * 4.0 + (count - 1.0) * 4.0 + 2.0, 44.0),
    }
}

impl Program<Message> for VisualizerCanvas {
    type State = VisualizerState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        match event {
            canvas::Event::Window(window::Event::Focused) => state.unfocused = false,
            canvas::Event::Window(window::Event::Unfocused) => state.unfocused = true,
            _ => {}
        }
        if let canvas::Event::Window(window::Event::RedrawRequested(now)) = event {
            let dt = state.last_frame.map_or(0.016, |prev| {
                now.saturating_duration_since(prev).as_secs_f32()
            });
            let goal_mix = if self.playing { 1.0 } else { 0.0 };
            let cur_mix = *state.color_mix.get_or_insert(goal_mix);
            let (next_mix, color_moving) = step_towards(cur_mix, goal_mix, dt, 0.08);
            state.color_mix = Some(next_mix);
            if self.playing {
                state.last_frame = Some(*now);
                let target = self
                    .feed
                    .as_ref()
                    .and_then(SpectrumFeed::levels)
                    .unwrap_or_default();
                smooth_spectrum(&mut state.levels, &target, self.bars, dt, self.bounce);
                return Some(state.next_frame(*now));
            }
            let moving = smooth_spectrum(&mut state.levels, &[], self.bars, dt, self.bounce);
            if moving || color_moving {
                state.last_frame = Some(*now);
                return Some(state.next_frame(*now));
            }
            state.last_frame = None;
        }
        None
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color::TRANSPARENT);
        let count = self.bars.max(1);
        let mix = state
            .color_mix
            .unwrap_or(if self.playing { 1.0 } else { 0.0 });
        let paused = Color {
            a: 0.45,
            ..self.muted
        };
        let color = mix_color(self.accent, paused, mix);

        let w = bounds.width;
        let h = bounds.height;
        if w <= 2.0 || h <= 2.0 {
            return vec![frame.into_geometry()];
        }

        match self.style {
            VisualizerStyle::Bars | VisualizerStyle::Wave => {
                let mirrored = matches!(self.style, VisualizerStyle::Wave);
                for i in 0..count {
                    let level = state.levels.get(i).copied().unwrap_or(SPECTRUM_REST);
                    let (x, y, bar_w, bar_h) =
                        visualizer_bar_rect(i, count, w, h, level, self.compact, mirrored);
                    fill_pill(&mut frame, x, y, bar_w, bar_h, color);
                }
            }
            VisualizerStyle::Dots => {
                for i in 0..count {
                    let level = state.levels.get(i).copied().unwrap_or(SPECTRUM_REST);
                    let (cx, cy, radius) =
                        visualizer_dot_circle(i, count, w, h, level, self.compact);
                    let dot = Path::circle(Point::new(cx, cy), radius);
                    frame.fill(&dot, color);
                }
            }
        }

        vec![frame.into_geometry()]
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TheaterBackdropCanvas {
    pub tint: Color,
}

#[derive(Default)]
pub struct BackdropState {
    cache: canvas::Cache,
    drawn: Cell<Option<([u8; 4], [u8; 4])>>,
    current_tint: Option<Color>,
    last_frame: Option<Instant>,
}

impl Program<Message> for TheaterBackdropCanvas {
    type State = BackdropState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        if let canvas::Event::Window(window::Event::RedrawRequested(now)) = event {
            let cur = *state.current_tint.get_or_insert(self.tint);
            let dt = state.last_frame.map_or(1.0 / 60.0, |prev| {
                now.saturating_duration_since(prev).as_secs_f32()
            });
            let (next, moving) = step_color_towards(cur, self.tint, dt, 0.16);
            state.current_tint = Some(next);
            if moving {
                state.last_frame = Some(*now);
                return Some(Action::request_redraw());
            }
            state.last_frame = None;
        }
        None
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let background = theme.palette().background;
        let tint = state.current_tint.unwrap_or(self.tint);
        let key = (color_bytes(tint), color_bytes(background));
        if state.drawn.replace(Some(key)) != Some(key) {
            state.cache.clear();
        }
        vec![state.cache.draw(renderer, bounds.size(), |frame| {
            let area = Rectangle::with_size(bounds.size());
            frame.fill_rectangle(Point::ORIGIN, bounds.size(), background);
            let width = (bounds.width / GLOW_SCALE).ceil() as u32;
            let height = (bounds.height / GLOW_SCALE).ceil() as u32;
            if width < 2 || height < 2 {
                return;
            }
            let pixels = glow_pixels(tint, background, width, height);
            frame.draw_image(
                area,
                canvas::Image::new(Handle::from_rgba(width, height, pixels)),
            );
        })]
    }
}

const GLOW_PEAK: f32 = 0.18;
const GLOW_SCALE: f32 = 8.0;

fn glow_pixels(tint: Color, background: Color, width: u32, height: u32) -> Vec<u8> {
    let (w, h) = (width as f32, height as f32);
    let (cx, cy, reach) = (w * 0.35, h * 0.30, w.max(h) * 0.68);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let distance = ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) / reach).min(1.0);
            let glow = GLOW_PEAK * (1.0 - distance).powi(2);
            let dither = (noise(x, y) - 0.5) / 255.0;
            let mix = |from: f32, to: f32| {
                ((from + (to - from) * glow + dither).clamp(0.0, 1.0) * 255.0).round() as u8
            };
            pixels.extend([
                mix(background.r, tint.r),
                mix(background.g, tint.g),
                mix(background.b, tint.b),
                255,
            ]);
        }
    }
    pixels
}

fn noise(x: u32, y: u32) -> f32 {
    let mut seed = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
    seed ^= seed >> 15;
    seed = seed.wrapping_mul(0x2C1B_3C6D);
    seed ^= seed >> 12;
    (seed & 0xFFFF) as f32 / 65_535.0
}

fn centered_layout(
    count: usize,
    inner_w: f32,
    pad: f32,
    target_w: f32,
    target_gap: f32,
) -> (f32, f32, f32) {
    let count = count.max(1);
    let needed = count as f32 * target_w + (count.saturating_sub(1)) as f32 * target_gap;
    let (item_w, gap) = if needed <= inner_w {
        (target_w, target_gap)
    } else if count == 1 {
        (inner_w.min(target_w), 0.0)
    } else {
        let gap = ((inner_w * 0.45) / (count - 1) as f32).clamp(1.0, target_gap);
        let item_w = ((inner_w - gap * (count - 1) as f32) / count as f32).clamp(1.5, target_w);
        (item_w, gap)
    };
    let total_w = count as f32 * item_w + (count.saturating_sub(1)) as f32 * gap;
    let start_x = pad + ((inner_w - total_w) * 0.5).max(0.0);
    (item_w, gap, start_x)
}

pub fn visualizer_bar_rect(
    index: usize,
    count: usize,
    width: f32,
    height: f32,
    level: f32,
    compact: bool,
    mirrored: bool,
) -> (f32, f32, f32, f32) {
    let count = count.max(1);
    let h_pad = 1.0;
    let inner_w = (width - h_pad * 2.0).max(2.0);
    let target_w = if compact { 3.0 } else { 4.0 };
    let target_gap = if compact { 2.0 } else { 4.0 };
    let (bar_w, gap, start_x) = centered_layout(count, inner_w, h_pad, target_w, target_gap);
    let amp = level.clamp(SPECTRUM_REST, 1.0);
    let bar_h = (amp * height).clamp(2.0, height);
    let x = (start_x + index as f32 * (bar_w + gap))
        .round()
        .clamp(0.0, (width - bar_w).max(0.0));
    let y = if mirrored {
        (height - bar_h) * 0.5
    } else {
        height - bar_h
    };
    (x, y, bar_w, bar_h)
}

pub fn visualizer_dot_circle(
    index: usize,
    count: usize,
    width: f32,
    height: f32,
    level: f32,
    compact: bool,
) -> (f32, f32, f32) {
    let count = count.max(1);
    let base_d = if compact { 3.5 } else { 5.0 };
    let target_gap = if compact { 2.0 } else { 4.0 };
    let h_pad = if compact { 1.5 } else { 2.0 };
    let dot_lift = if compact { 24.0 } else { 38.0 };
    let inner_w = (width - h_pad * 2.0).max(2.0);
    let (slot_w, gap, start_x) = centered_layout(count, inner_w, h_pad, base_d, target_gap);
    let value = level.clamp(SPECTRUM_REST, 1.0);
    let lift = value - SPECTRUM_REST;
    let scale = 0.85 + lift * 0.5;
    let radius = (slot_w * scale * 0.5).min(height * 0.5);
    let cx = start_x + index as f32 * (slot_w + gap) + slot_w * 0.5;
    let cy = (height - slot_w * 0.5 - lift * dot_lift).clamp(radius, (height - radius).max(radius));
    (cx, cy, radius)
}

#[cfg(test)]
pub fn bar_rect(
    index: usize,
    count: usize,
    width: f32,
    height: f32,
    level: f32,
    compact: bool,
) -> (f32, f32, f32, f32) {
    visualizer_bar_rect(index, count, width, height, level, compact, false)
}

#[derive(Debug, Clone)]
pub struct WaveformCanvas {
    pub song: Option<String>,
    pub peaks: Option<Arc<[u8]>>,
    pub progress: f32,
    pub duration: Option<f64>,
    pub accent: Color,
    pub enabled: bool,
    pub loading: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WaveformKey {
    peaks_ptr: usize,
    peaks_len: usize,
    progress_milli: u16,
    morph_milli: u16,
    accent: [u8; 4],
    text: [u8; 4],
    hover_px: Option<i32>,
    enabled: bool,
    loading: bool,
}

impl WaveformKey {
    #[allow(clippy::too_many_arguments)]
    fn new(
        peaks: Option<&Arc<[u8]>>,
        progress: f32,
        morph_eased: f32,
        accent: Color,
        text: Color,
        hover_px: Option<i32>,
        enabled: bool,
        loading: bool,
    ) -> Self {
        Self {
            peaks_ptr: peaks.map_or(0, |s| s.as_ptr() as usize),
            peaks_len: peaks.map_or(0, |s| s.len()),
            progress_milli: (progress.clamp(0.0, 1.0) * 1000.0).round() as u16,
            morph_milli: (morph_eased.clamp(0.0, 1.0) * 1000.0).round() as u16,
            accent: color_bytes(accent),
            text: color_bytes(text),
            hover_px,
            enabled,
            loading,
        }
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

fn color_distance(a: Color, b: Color) -> f32 {
    (a.r - b.r)
        .abs()
        .max((a.g - b.g).abs())
        .max((a.b - b.b).abs())
        .max((a.a - b.a).abs())
}

fn step_towards(cur: f32, goal: f32, dt: f32, tau_secs: f32) -> (f32, bool) {
    if (goal - cur).abs() <= 0.002 {
        return (goal, false);
    }
    let pull = 1.0 - (-dt.clamp(0.001, 0.05) / tau_secs).exp();
    let next = cur + (goal - cur) * pull;
    if (goal - next).abs() <= 0.002 {
        (goal, false)
    } else {
        (next, true)
    }
}

fn step_color_towards(cur: Color, goal: Color, dt: f32, tau_secs: f32) -> (Color, bool) {
    if color_distance(cur, goal) <= 0.002 {
        return (goal, false);
    }
    let pull = 1.0 - (-dt.clamp(0.001, 0.05) / tau_secs).exp();
    let next = mix_color(goal, cur, pull);
    if color_distance(next, goal) <= 0.002 {
        (goal, false)
    } else {
        (next, true)
    }
}

fn mix_color(a: Color, b: Color, weight_a: f32) -> Color {
    let w = weight_a.clamp(0.0, 1.0);
    let inv = 1.0 - w;
    Color {
        r: a.r * w + b.r * inv,
        g: a.g * w + b.g * inv,
        b: a.b * w + b.b * inv,
        a: a.a * w + b.a * inv,
    }
}

fn fill_pill(frame: &mut Frame, x: f32, y: f32, w: f32, h: f32, color: Color) {
    let path = if h <= w + 0.25 {
        Path::circle(Point::new(x + w * 0.5, y + h * 0.5), (w.min(h)) * 0.5)
    } else {
        let radius = (w * 0.5).min(h * 0.5);
        Path::rounded_rectangle(Point::new(x, y), Size::new(w, h), radius.into())
    };
    frame.fill(&path, color);
}

fn color_bytes(c: Color) -> [u8; 4] {
    [
        (c.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

pub struct WaveformState {
    drag: Option<(f64, Option<String>)>,
    cache: canvas::Cache,
    drawn: Cell<Option<WaveformKey>>,
    prev_peaks: Option<Arc<[u8]>>,
    active_peaks: Option<Arc<[u8]>>,
    morph_t: f32,
    last_frame: Option<Instant>,
}

impl Default for WaveformState {
    fn default() -> Self {
        Self {
            drag: None,
            cache: canvas::Cache::default(),
            drawn: Cell::default(),
            prev_peaks: None,
            active_peaks: None,
            morph_t: 1.0,
            last_frame: None,
        }
    }
}

impl WaveformCanvas {
    fn target_seconds(&self, cursor: mouse::Cursor, bounds: Rectangle) -> Option<f64> {
        let duration = self.duration.filter(|d| d.is_finite() && *d > 0.0)?;
        let pos = cursor.position_in(bounds)?;
        let frac = (pos.x / bounds.width.max(1.0)).clamp(0.0, 1.0) as f64;
        Some(frac * duration)
    }
}

impl Program<Message> for WaveformCanvas {
    type State = WaveformState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        state.drag.take_if(|(_, song)| *song != self.song);
        match event {
            canvas::Event::Window(window::Event::RedrawRequested(now)) => {
                if self.enabled
                    && let Some(peaks) = &self.peaks
                {
                    let same = state
                        .active_peaks
                        .as_ref()
                        .is_some_and(|cur| Arc::ptr_eq(cur, peaks));
                    if !same {
                        state.prev_peaks = state.active_peaks.take();
                        state.active_peaks = Some(Arc::clone(peaks));
                        state.morph_t = 0.0;
                        state.last_frame = Some(*now);
                        return Some(Action::request_redraw());
                    }
                } else if self.peaks.is_none() {
                    state.prev_peaks = None;
                    state.active_peaks = None;
                    state.morph_t = 1.0;
                    state.last_frame = None;
                }
                if state.morph_t < 1.0 {
                    let dt = state
                        .last_frame
                        .map_or(1.0 / 60.0, |prev| {
                            now.saturating_duration_since(prev).as_secs_f32()
                        })
                        .clamp(0.001, 0.05);
                    state.morph_t = (state.morph_t + dt / 0.22).min(1.0);
                    if state.morph_t >= 1.0 {
                        state.prev_peaks = None;
                        state.last_frame = None;
                    } else {
                        state.last_frame = Some(*now);
                        return Some(Action::request_redraw());
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(secs) = self.target_seconds(cursor, bounds) {
                    state.drag = Some((secs, self.song.clone()));
                    return Some(Action::request_redraw().and_capture());
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some((at, _)) = &mut state.drag
                    && let Some(secs) = self.target_seconds(cursor, bounds)
                {
                    *at = secs;
                    return Some(Action::request_redraw().and_capture());
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if let Some((secs, _)) = state.drag.take() {
                    return Some(Action::publish(Message::SeekTo(secs)).and_capture());
                }
            }
            _ => {}
        }
        None
    }

    fn mouse_interaction(
        &self,
        _state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.duration.is_some_and(|d| d > 0.0) && cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let text_color = theme.palette().text;
        let hover_pos = cursor.position_in(bounds);
        let morph_eased = ease_out_cubic(state.morph_t);
        let progress = match (&state.drag, self.duration) {
            (Some((at, song)), Some(total)) if total > 0.0 && *song == self.song => {
                (at / total) as f32
            }
            _ => self.progress,
        }
        .clamp(0.0, 1.0);
        let key = WaveformKey::new(
            self.peaks.as_ref(),
            progress,
            morph_eased,
            self.accent,
            text_color,
            hover_pos.map(|p| p.x.round() as i32),
            self.enabled,
            self.loading,
        );
        if state.drawn.replace(Some(key)) != Some(key) {
            state.cache.clear();
        }
        vec![state.cache.draw(renderer, bounds.size(), |frame| {
            frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color::TRANSPARENT);
            let w = bounds.width;
            let h = bounds.height;
            if w <= 2.0 || h <= 4.0 {
                return;
            }

            let dark_bg = theme.palette().background.r < 0.5;
            let muted = if dark_bg {
                Color::from_rgba(0.45, 0.45, 0.48, 0.30)
            } else {
                Color::from_rgba(0.22, 0.22, 0.26, 0.22)
            };
            let inner_h = (h - 4.0).max(1.0);
            let hover_frac = hover_pos
                .filter(|_| self.duration.is_some_and(|d| d > 0.0))
                .map(|p| (p.x / w).clamp(0.0, 1.0));

            if self.enabled
                && let Some(peaks) = &self.peaks
                && !peaks.is_empty()
            {
                let bars = ((w / 5.0).floor() as usize).clamp(32, WAVEFORM_BARS);
                let resampled = resample_peaks(peaks, bars);
                let prev_resampled = (morph_eased < 1.0).then(|| {
                    state
                        .prev_peaks
                        .as_ref()
                        .filter(|p| !p.is_empty())
                        .map(|p| resample_peaks(p, bars))
                });
                let step = w / bars as f32;
                let bar_w = (step - 2.0).max(1.5);
                let max_peak = f32::from(WAVEFORM_MAX_PEAK);
                for (i, &peak) in resampled.iter().enumerate() {
                    let target_norm = WAVEFORM_MIN_BAR_FRAC
                        + (f32::from(peak) / max_peak) * (1.0 - WAVEFORM_MIN_BAR_FRAC);
                    let norm = match &prev_resampled {
                        Some(Some(prev_bars)) => {
                            let prev_norm = WAVEFORM_MIN_BAR_FRAC
                                + (f32::from(prev_bars[i]) / max_peak)
                                    * (1.0 - WAVEFORM_MIN_BAR_FRAC);
                            prev_norm + (target_norm - prev_norm) * morph_eased
                        }
                        Some(None) => 0.22 + (target_norm - 0.22) * morph_eased,
                        None => target_norm,
                    };
                    let bar_h = (norm * inner_h).clamp(2.0, inner_h);
                    let x = i as f32 * step + (step - bar_w) * 0.5;
                    let y = (h - bar_h) * 0.5;
                    let frac = (i as f32 + 0.5) / bars as f32;
                    let color = match hover_frac {
                        Some(hf) if hf > progress && frac > progress && frac <= hf => {
                            mix_color(self.accent, muted, 0.55)
                        }
                        Some(hf) if hf < progress && frac >= hf && frac <= progress => {
                            mix_color(self.accent, text_color, 0.72)
                        }
                        _ if frac <= progress => self.accent,
                        _ => muted,
                    };
                    fill_pill(frame, x, y, bar_w, bar_h, color);
                }
            } else if self.enabled && self.loading {
                let bars = ((w / 5.0).floor() as usize).clamp(32, WAVEFORM_BARS);
                let step = w / bars as f32;
                let bar_w = (step - 2.0).max(1.5);
                let bar_h = (0.22 * inner_h).clamp(2.0, inner_h);
                let y = (h - bar_h) * 0.5;
                let played = Color {
                    a: 0.45,
                    ..self.accent
                };
                let rest = Color {
                    a: muted.a * 0.7,
                    ..muted
                };
                for i in 0..bars {
                    let x = i as f32 * step + (step - bar_w) * 0.5;
                    let frac = (i as f32 + 0.5) / bars as f32;
                    let color = if frac <= progress { played } else { rest };
                    fill_pill(frame, x, y, bar_w, bar_h, color);
                }
            } else {
                let track_h = 4.0f32.min(inner_h);
                let y = (h - track_h) * 0.5;
                let track = Path::rounded_rectangle(
                    Point::new(0.0, y),
                    Size::new(w, track_h),
                    (track_h * 0.5).into(),
                );
                frame.fill(&track, muted);
                let fill_w = w * progress;
                if fill_w > 0.5 {
                    let fill = Path::rounded_rectangle(
                        Point::new(0.0, y),
                        Size::new(fill_w, track_h),
                        (track_h * 0.5).min(fill_w * 0.5).into(),
                    );
                    frame.fill(&fill, self.accent);
                }
            }

            if let Some(pos) = hover_pos
                && self.duration.is_some_and(|d| d > 0.0)
            {
                let hover = Color {
                    a: 0.65,
                    ..text_color
                };
                let cx = pos.x.clamp(0.0, (w - 1.5).max(0.0));
                frame.fill_rectangle(Point::new(cx, 2.0), Size::new(1.5, inner_h), hover);
            }
        })]
    }
}

pub fn smooth_spectrum(
    current: &mut Vec<f32>,
    target: &[f32],
    bars: usize,
    dt_secs: f32,
    bounce: Bounce,
) -> bool {
    let count = bars.max(1);
    current.resize(count, SPECTRUM_REST);
    let dt_ms = (dt_secs * 1000.0).clamp(0.25, 100.0);
    let (rise_ms, fall_ms) = bounce.glide_ms();
    let mut moving = false;
    for (i, cur) in current.iter_mut().enumerate() {
        let goal = target
            .get(i)
            .copied()
            .unwrap_or(SPECTRUM_REST)
            .clamp(SPECTRUM_REST, 1.0);
        let tau = if goal > *cur { rise_ms } else { fall_ms };
        let pull = 1.0 - (-dt_ms / tau).exp();
        let next = *cur + (goal - *cur) * pull;
        if (goal - next).abs() < 0.001 {
            *cur = goal;
        } else {
            *cur = next;
            moving = true;
        }
    }
    moving
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glow_fades_from_the_tint_to_the_background() {
        let tint = Color::from_rgb8(200, 100, 0);
        let background = Color::from_rgb8(17, 17, 17);
        let (width, height) = (100, 60);
        let pixels = glow_pixels(tint, background, width, height);
        let red = |x: u32, y: u32| pixels[((y * width + x) * 4) as usize];
        assert!(red(35, 18) > red(60, 18) && red(60, 18) > red(90, 50));
        assert!(red(99, 59).abs_diff(17) <= 1);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }

    #[test]
    fn visualizer_runs_at_full_rate_only_while_focused() {
        let canvas = VisualizerCanvas {
            feed: None,
            playing: true,
            style: VisualizerStyle::Bars,
            bounce: Bounce::Normal,
            bars: 4,
            accent: Color::WHITE,
            muted: Color::BLACK,
            compact: true,
        };
        let mut state = VisualizerState::default();
        let mut send = |event| {
            let bounds = Rectangle::with_size(Size::new(20.0, 28.0));
            canvas
                .update(
                    &mut state,
                    &canvas::Event::Window(event),
                    bounds,
                    mouse::Cursor::Unavailable,
                )
                .map(|action| action.into_inner().1)
        };
        let now = Instant::now();
        let redraw = window::Event::RedrawRequested(now);
        assert_eq!(send(redraw.clone()), Some(window::RedrawRequest::NextFrame));
        send(window::Event::Unfocused);
        assert_eq!(
            send(redraw.clone()),
            Some(window::RedrawRequest::At(now + UNFOCUSED_FRAME))
        );
        send(window::Event::Focused);
        assert_eq!(send(redraw), Some(window::RedrawRequest::NextFrame));
    }

    #[test]
    fn smooths_spectrum_levels_and_resizes_cleanly() {
        let mut current = Vec::new();
        assert!(smooth_spectrum(
            &mut current,
            &[0.25, 0.85],
            2,
            0.016,
            Bounce::Lively
        ));
        assert!(current[0] > SPECTRUM_REST && current[0] < 0.25);
        assert!(current[1] > SPECTRUM_REST && current[1] < 0.85);

        let mut gentle = vec![SPECTRUM_REST; 2];
        let mut extreme = vec![SPECTRUM_REST; 2];
        smooth_spectrum(&mut gentle, &[0.9, 0.9], 2, 0.016, Bounce::Gentle);
        smooth_spectrum(&mut extreme, &[0.9, 0.9], 2, 0.016, Bounce::Extreme);
        assert!(extreme[0] > gentle[0]);

        let prev_high = extreme[0];
        smooth_spectrum(&mut extreme, &[SPECTRUM_REST; 2], 2, 0.016, Bounce::Extreme);
        assert!(extreme[0] < prev_high && extreme[0] >= SPECTRUM_REST);

        smooth_spectrum(&mut current, &[0.5, 0.5, 0.75], 4, 0.016, Bounce::Normal);
        assert_eq!(current.len(), 4);
        assert!(current[2] > SPECTRUM_REST && current[3] == SPECTRUM_REST);

        for _ in 0..30 {
            smooth_spectrum(&mut current, &[], 4, 0.05, Bounce::Extreme);
        }
        assert!(!smooth_spectrum(
            &mut current,
            &[],
            4,
            0.016,
            Bounce::Extreme
        ));
        assert_eq!(current, vec![SPECTRUM_REST; 4]);
    }

    #[test]
    fn bar_rect_stays_inset_from_widget_edges_and_mirrors_wave_center() {
        for compact in [true, false] {
            let max_w = if compact { 3.0 } else { 4.0 };
            for count in [4, 6, 8, 12] {
                let (width, height) = visualizer_size(count, VisualizerStyle::Bars, compact);
                let (wave_w, wave_h) = visualizer_size(count, VisualizerStyle::Wave, compact);
                assert_eq!(wave_w, width);
                assert!(wave_h > height, "mirrored wave should be taller than bars");
                for level in [SPECTRUM_REST, 0.5, 1.0] {
                    for index in 0..count {
                        let (x, y, bar_w, bar_h) =
                            bar_rect(index, count, width, height, level, compact);
                        assert!(
                            bar_w <= max_w + 0.01,
                            "bar too wide ({bar_w} > {max_w}) for compact={compact}"
                        );
                        assert!(
                            x >= 0.0 && x + bar_w <= width + 0.01,
                            "horizontal overflow for count={count} index={index}: x={x} w={bar_w} width={width}"
                        );
                        assert!(
                            y >= 0.0 && y + bar_h <= height + 0.01,
                            "vertical overflow for count={count} level={level}: y={y} h={bar_h} height={height}"
                        );

                        let (_, my, _, mh) =
                            visualizer_bar_rect(index, count, wave_w, wave_h, level, compact, true);
                        assert!(
                            my >= 0.0 && my + mh <= wave_h + 0.01,
                            "mirrored vertical overflow: y={my} h={mh}"
                        );
                        assert!(
                            ((my + mh * 0.5) - wave_h * 0.5).abs() < 0.01,
                            "mirrored bar should center vertically"
                        );
                    }
                }

                let (dw, dh) = visualizer_size(count, VisualizerStyle::Dots, compact);
                for index in 0..count {
                    let (rest_x, rest_y, rest_r) =
                        visualizer_dot_circle(index, count, dw, dh, SPECTRUM_REST, compact);
                    let (peak_x, peak_y, peak_r) =
                        visualizer_dot_circle(index, count, dw, dh, 1.0, compact);
                    assert_eq!(rest_x, peak_x);
                    assert!(peak_y < rest_y, "dots should lift when active");
                    assert!(peak_r > rest_r, "dots should scale up when active");
                    assert!(rest_x - rest_r >= -0.01 && peak_x + peak_r <= dw + 0.01);
                    assert!(peak_y - peak_r >= -0.01 && rest_y + rest_r <= dh + 0.01);
                }
            }
        }
    }

    #[test]
    fn waveform_cache_key_tracks_inputs_and_hover() {
        let peaks: Arc<[u8]> = Arc::from([10_u8, 40, 80].as_slice());
        let other: Arc<[u8]> = Arc::from([10_u8, 40, 80].as_slice());
        let accent = Color::from_rgb8(0x1d, 0xb9, 0x54);
        let text = Color::from_rgb8(0xee, 0xee, 0xee);

        let base = WaveformKey::new(Some(&peaks), 0.25, 1.0, accent, text, None, true, false);
        assert_eq!(
            base,
            WaveformKey::new(Some(&peaks), 0.25, 1.0, accent, text, None, true, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&peaks), 0.25, 0.5, accent, text, None, true, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&peaks), 0.26, 1.0, accent, text, None, true, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&other), 0.25, 1.0, accent, text, None, true, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&peaks), 0.25, 1.0, accent, text, Some(42), true, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&peaks), 0.25, 1.0, accent, text, None, false, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&peaks), 0.25, 1.0, accent, text, None, true, true)
        );
        assert_ne!(
            base,
            WaveformKey::new(None, 0.25, 1.0, accent, text, None, true, false)
        );
    }

    #[test]
    fn color_and_scalar_transitions_converge_monotonically_and_settle() {
        let mut mix = 0.0;
        for _ in 0..80 {
            let (next, moving) = step_towards(mix, 1.0, 0.016, 0.08);
            assert!(next >= mix && next <= 1.0);
            mix = next;
            if !moving {
                break;
            }
        }
        assert_eq!(mix, 1.0);
        assert_eq!(step_towards(1.0, 1.0, 0.016, 0.08), (1.0, false));

        let from = Color::from_rgb8(0x1d, 0xb9, 0x54);
        let to = Color::from_rgb8(0xe0, 0x40, 0x80);
        let mut cur = from;
        let mut prev_dist = color_distance(cur, to);
        let mut settled = false;
        for _ in 0..160 {
            let (next, moving) = step_color_towards(cur, to, 0.016, 0.16);
            let dist = color_distance(next, to);
            assert!(dist <= prev_dist + 1e-6);
            cur = next;
            prev_dist = dist;
            if !moving {
                settled = true;
                break;
            }
        }
        assert!(settled);
        assert_eq!(cur, to);

        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);
    }

    #[test]
    fn dragging_the_waveform_seeks_once_on_release() {
        let mut canvas = WaveformCanvas {
            song: Some("a".into()),
            peaks: None,
            progress: 0.0,
            duration: Some(100.0),
            accent: Color::WHITE,
            enabled: true,
            loading: false,
        };
        let mut state = WaveformState::default();
        let bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: 200.0,
            height: 24.0,
        };
        let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        let release = canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let moved = |x: f32| {
            canvas::Event::Mouse(mouse::Event::CursorMoved {
                position: Point::new(x, 10.0),
            })
        };
        let mut send = |canvas: &WaveformCanvas, event: canvas::Event, x: f32| {
            canvas
                .update(
                    &mut state,
                    &event,
                    bounds,
                    mouse::Cursor::Available(Point::new(x, 10.0)),
                )
                .and_then(|action| action.into_inner().0)
        };
        let messages: Vec<Message> = [
            (press.clone(), 20.0),
            (moved(100.0), 100.0),
            (moved(150.0), 150.0),
            (moved(300.0), 300.0),
            (release.clone(), 300.0),
        ]
        .into_iter()
        .filter_map(|(event, x)| send(&canvas, event, x))
        .collect();
        assert_eq!(messages.len(), 1);
        match &messages[0] {
            Message::SeekTo(at) => assert!((at - 75.0).abs() < 0.01),
            other => panic!("unexpected message: {other:?}"),
        }
        assert!(send(&canvas, release.clone(), 300.0).is_none());

        send(&canvas, press, 20.0);
        canvas.song = Some("b".into());
        assert!(send(&canvas, release, 20.0).is_none());
    }
}
