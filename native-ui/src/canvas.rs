use crate::app::Message;
use iced::mouse;
use iced::widget::canvas::{self, Action, Frame, Geometry, Path, Program};
use iced::widget::image::Handle;
use iced::window;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};
use soundscape_core::native::{
    SpectrumFeed, Style as VisualizerStyle, WAVEFORM_BARS, WAVEFORM_MAX_PEAK,
    WAVEFORM_MIN_BAR_FRAC, resample_peaks,
};
use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant};

const VISUALIZER_FRAME_INTERVAL: Duration = Duration::from_millis(16);
const DEFAULT_LEVELS: [f32; 8] = [0.15; 8];

#[derive(Debug, Default)]
pub struct VisualizerState {
    levels: Vec<f32>,
    last_frame: Option<Instant>,
}

#[derive(Clone)]
pub struct VisualizerCanvas {
    pub feed: Option<SpectrumFeed>,
    pub playing: bool,
    pub style: VisualizerStyle,
    pub accent: Color,
    pub compact: bool,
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
        if let canvas::Event::Window(window::Event::RedrawRequested(now)) = event {
            if self.playing {
                let dt = state.last_frame.map_or(1.0 / 125.0, |prev| {
                    now.saturating_duration_since(prev).as_secs_f32()
                });
                state.last_frame = Some(*now);
                let target = self
                    .feed
                    .as_ref()
                    .and_then(SpectrumFeed::levels)
                    .unwrap_or_default();
                smooth_spectrum(&mut state.levels, &target, dt);
                return Some(Action::request_redraw_at(*now + VISUALIZER_FRAME_INTERVAL));
            }
            state.last_frame = None;
            state.levels = self
                .feed
                .as_ref()
                .and_then(SpectrumFeed::levels)
                .unwrap_or_default();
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
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color::TRANSPARENT);
        let levels: &[f32] = if state.levels.is_empty() {
            &DEFAULT_LEVELS
        } else {
            &state.levels
        };
        let count = levels.len().max(1);
        let color = if self.playing {
            self.accent
        } else {
            Color {
                a: 0.4,
                ..theme.palette().text
            }
        };

        let w = bounds.width;
        let h = bounds.height;
        if w <= 4.0 || h <= 4.0 {
            return vec![frame.into_geometry()];
        }

        let pad = 2.0;
        let inner_w = (w - pad * 2.0).max(2.0);
        let inner_h = (h - pad * 2.0).max(2.0);

        match self.style {
            VisualizerStyle::Bars | VisualizerStyle::Wave => {
                let mirrored = matches!(self.style, VisualizerStyle::Wave);
                for (i, level) in levels.iter().enumerate() {
                    let (x, y, bar_w, bar_h) =
                        visualizer_bar_rect(i, count, w, h, *level, self.compact, mirrored);
                    let path = if bar_h <= bar_w + 0.25 {
                        Path::circle(Point::new(x + bar_w * 0.5, y + bar_h * 0.5), bar_h * 0.5)
                    } else {
                        let radius = (bar_w * 0.5).min(bar_h * 0.5);
                        Path::rounded_rectangle(
                            Point::new(x, y),
                            Size::new(bar_w, bar_h),
                            radius.into(),
                        )
                    };
                    frame.fill(&path, color);
                }
            }
            VisualizerStyle::Dots => {
                let target_dot_d = if self.compact { 3.5 } else { 5.2 };
                let target_gap = if self.compact { 2.5 } else { 4.0 };
                let (dot_d, gap, start_x) =
                    centered_layout(count, inner_w, pad, target_dot_d, target_gap);
                let radius = (dot_d * 0.5).min(inner_h * 0.5);
                for (i, level) in levels.iter().enumerate() {
                    let amp = level.clamp(0.08, 1.0);
                    let x = start_x + i as f32 * (dot_d + gap) + radius;
                    let y = h - pad - radius - amp * (inner_h - radius * 2.0).max(0.0);
                    let dot = Path::circle(Point::new(x, y), radius);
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
    drawn: Cell<Option<(Color, Color)>>,
}

impl Program<Message> for TheaterBackdropCanvas {
    type State = BackdropState;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let background = theme.palette().background;
        if state.drawn.replace(Some((self.tint, background))) != Some((self.tint, background)) {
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
            let pixels = glow_pixels(self.tint, background, width, height);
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
    let pad = 2.0;
    let inner_w = (width - pad * 2.0).max(2.0);
    let inner_h = (height - pad * 2.0).max(2.0);
    let target_w = if compact { 2.5 } else { 4.0 };
    let target_gap = if compact { 2.5 } else { 4.0 };
    let (bar_w, gap, start_x) = centered_layout(count, inner_w, pad, target_w, target_gap);
    let amp = level.clamp(0.08, 1.0);
    let bar_h = (amp * inner_h).clamp(2.0, inner_h);
    let x = start_x + index as f32 * (bar_w + gap);
    let y = if mirrored {
        pad + (inner_h - bar_h) * 0.5
    } else {
        height - pad - bar_h
    };
    (x, y, bar_w, bar_h)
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
    accent: [u8; 4],
    text: [u8; 4],
    hover_px: Option<i32>,
    enabled: bool,
    loading: bool,
}

impl WaveformKey {
    fn new(
        peaks: Option<&Arc<[u8]>>,
        progress: f32,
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
            accent: color_bytes(accent),
            text: color_bytes(text),
            hover_px,
            enabled,
            loading,
        }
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

#[derive(Default)]
pub struct WaveformState {
    dragging: bool,
    cache: canvas::Cache,
    drawn: Cell<Option<WaveformKey>>,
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
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(secs) = self.target_seconds(cursor, bounds) {
                    state.dragging = true;
                    return Some(Action::publish(Message::SeekTo(secs)).and_capture());
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.dragging
                    && let Some(secs) = self.target_seconds(cursor, bounds)
                {
                    return Some(Action::publish(Message::SeekTo(secs)).and_capture());
                }
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                if state.dragging =>
            {
                state.dragging = false;
                return Some(Action::capture());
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
        let key = WaveformKey::new(
            self.peaks.as_ref(),
            self.progress,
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

            let muted = Color {
                a: 0.28,
                ..text_color
            };
            let progress = self.progress.clamp(0.0, 1.0);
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
                let step = w / bars as f32;
                let bar_w = (step - 2.0).max(1.5);
                let max_peak = f32::from(WAVEFORM_MAX_PEAK);
                for (i, &peak) in resampled.iter().enumerate() {
                    let norm = WAVEFORM_MIN_BAR_FRAC
                        + (f32::from(peak) / max_peak) * (1.0 - WAVEFORM_MIN_BAR_FRAC);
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
                    a: 0.20,
                    ..text_color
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

pub fn smooth_spectrum(current: &mut Vec<f32>, target: &[f32], dt_secs: f32) {
    if target.is_empty() {
        current.clear();
        return;
    }
    if current.len() != target.len() {
        let prev_len = current.len();
        current.resize(target.len(), 0.0);
        for (i, &val) in target.iter().enumerate().skip(prev_len) {
            current[i] = val;
        }
    }
    let dt = dt_secs.clamp(0.001, 0.05);
    let rise_alpha = 1.0 - (-dt * 42.0).exp();
    let fall_alpha = 1.0 - (-dt * 18.0).exp();
    for (cur, &tgt) in current.iter_mut().zip(target.iter()) {
        let alpha = if tgt >= *cur { rise_alpha } else { fall_alpha };
        *cur += (tgt - *cur) * alpha;
    }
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
    fn smooths_spectrum_levels_and_resizes_cleanly() {
        let mut current = Vec::new();
        smooth_spectrum(&mut current, &[0.2, 0.8], 0.008);
        assert_eq!(current, vec![0.2, 0.8]);

        smooth_spectrum(&mut current, &[0.9, 0.2], 0.008);
        assert!(current[0] > 0.2 && current[0] < 0.9);
        assert!(current[1] < 0.8 && current[1] > 0.2);

        smooth_spectrum(&mut current, &[0.5, 0.5, 0.75], 0.008);
        assert_eq!(current.len(), 3);
        assert_eq!(current[2], 0.75);
        smooth_spectrum(&mut current, &[], 0.008);
        assert!(current.is_empty());
    }

    #[test]
    fn bar_rect_stays_inset_from_widget_edges_and_mirrors_wave_center() {
        for (compact, width, height, max_w) in [(true, 58.0, 22.0, 2.5), (false, 120.0, 34.0, 4.0)]
        {
            for count in [4, 8, 12] {
                for level in [0.0_f32, 0.5, 1.0] {
                    for index in 0..count {
                        let (x, y, bar_w, bar_h) =
                            bar_rect(index, count, width, height, level, compact);
                        assert!(
                            bar_w <= max_w + 0.01,
                            "bar too wide ({bar_w} > {max_w}) for compact={compact}"
                        );
                        assert!(
                            x >= 2.0 && x + bar_w <= width - 1.99,
                            "horizontal overflow for count={count} index={index}: x={x} w={bar_w}"
                        );
                        assert!(
                            y >= 2.0 && y + bar_h <= height - 1.99,
                            "vertical overflow for count={count} level={level}: y={y} h={bar_h}"
                        );

                        let (_, my, _, mh) =
                            visualizer_bar_rect(index, count, width, height, level, compact, true);
                        assert!(
                            my >= 2.0 && my + mh <= height - 1.99,
                            "mirrored vertical overflow: y={my} h={mh}"
                        );
                        assert!(
                            ((my + mh * 0.5) - height * 0.5).abs() < 0.01,
                            "mirrored bar should center vertically"
                        );
                    }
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

        let base = WaveformKey::new(Some(&peaks), 0.25, accent, text, None, true, false);
        assert_eq!(
            base,
            WaveformKey::new(Some(&peaks), 0.25, accent, text, None, true, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&peaks), 0.26, accent, text, None, true, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&other), 0.25, accent, text, None, true, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&peaks), 0.25, accent, text, Some(42), true, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&peaks), 0.25, accent, text, None, false, false)
        );
        assert_ne!(
            base,
            WaveformKey::new(Some(&peaks), 0.25, accent, text, None, true, true)
        );
        assert_ne!(
            base,
            WaveformKey::new(None, 0.25, accent, text, None, true, false)
        );
    }
}
