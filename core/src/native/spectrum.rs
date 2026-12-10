use super::*;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Wave,
    Dots,
    #[default]
    #[serde(other)]
    Bars,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Bounce {
    Gentle,
    Normal,
    Extreme,
    #[default]
    #[serde(other)]
    Lively,
}

impl Bounce {
    pub fn smoothing(self) -> f32 {
        match self {
            Self::Gentle => 0.65,
            Self::Normal => 0.45,
            Self::Lively => 0.28,
            Self::Extreme => 0.12,
        }
    }

    pub fn glide_ms(self) -> (f32, f32) {
        match self {
            Self::Gentle => (28.0, 52.0),
            Self::Normal => (20.0, 44.0),
            Self::Lively => (14.0, 36.0),
            Self::Extreme => (10.0, 28.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Visualizer {
    pub on: bool,
    pub style: Style,
    pub bounce: Bounce,
    pub bars: usize,
}

impl Visualizer {
    pub const DEFAULT: Visualizer = Visualizer {
        on: true,
        style: Style::Bars,
        bounce: Bounce::Lively,
        bars: SPECTRUM_BARS,
    };

    pub fn new(on: bool, style: Style, bounce: Bounce, bars: usize) -> Visualizer {
        Visualizer {
            on,
            style,
            bounce,
            bars: if SPECTRUM_BAR_CHOICES.contains(&bars) {
                bars
            } else {
                SPECTRUM_BARS
            },
        }
    }
}

impl Default for Visualizer {
    fn default() -> Self {
        Self::DEFAULT
    }
}

pub(super) fn band_edges(bars: usize, count: usize) -> Vec<usize> {
    let band_count = if SPECTRUM_BAR_CHOICES.contains(&bars) {
        bars
    } else {
        SPECTRUM_BARS
    };
    if count < 16 {
        let mut edges = Vec::with_capacity(band_count + 1);
        edges.push(0);
        for i in 1..band_count {
            let target = i * count / band_count;
            edges.push(target.max(edges[i - 1]).min(count.saturating_sub(1)));
        }
        edges.push(count);
        return edges;
    }
    let min_bin = if count >= 256 { 1 } else { 0 };
    let max_bin = ((count * 74) / 100).max(min_bin + band_count).min(count);
    let span = max_bin - min_bin;
    let mut edges = Vec::with_capacity(band_count + 1);
    edges.push(min_bin);
    for i in 1..band_count {
        let ratio = i as f64 / band_count as f64;
        let target = if min_bin >= 1 {
            ((min_bin as f64) * ((max_bin as f64 / min_bin as f64).powf(ratio))).round() as usize
        } else {
            ((((span + 1) as f64).powf(ratio)) - 1.0).round() as usize
        };
        let next = target.max(edges[i - 1] + 1).min(max_bin - (band_count - i));
        edges.push(next);
    }
    edges.push(max_bin);
    edges
}

pub(super) struct BounceProfile {
    pub(super) exponent: f32,
    pub(super) ceil_offset: f32,
    pub(super) decay: f32,
    pub(super) boost: f32,
    pub(super) carve: f32,
    pub(super) punch: f32,
}

pub(super) fn bounce_profile(bounce: Bounce) -> BounceProfile {
    match bounce {
        Bounce::Gentle => BounceProfile {
            exponent: 1.85,
            ceil_offset: 3.0,
            decay: 0.70,
            boost: 0.22,
            carve: 0.55,
            punch: 0.15,
        },
        Bounce::Normal => BounceProfile {
            exponent: 1.65,
            ceil_offset: 1.0,
            decay: 0.56,
            boost: 0.32,
            carve: 0.75,
            punch: 0.28,
        },
        Bounce::Lively => BounceProfile {
            exponent: 1.48,
            ceil_offset: -1.0,
            decay: 0.40,
            boost: 0.44,
            carve: 0.95,
            punch: 0.42,
        },
        Bounce::Extreme => BounceProfile {
            exponent: 1.32,
            ceil_offset: -3.0,
            decay: 0.24,
            boost: 0.56,
            carve: 1.15,
            punch: 0.58,
        },
    }
}

pub(super) fn smooth_spectrum_bins(
    smoothed: &mut Vec<f32>,
    raw_db: &[f32],
    bounce: Bounce,
) -> Vec<f32> {
    if raw_db.is_empty() {
        smoothed.clear();
        return Vec::new();
    }
    let threshold = SPECTRUM_THRESHOLD_DB as f32;
    let first_frame = smoothed.len() != raw_db.len();
    if first_frame {
        smoothed.clear();
        smoothed.extend(
            raw_db
                .iter()
                .map(|&db| 10.0_f32.powf(db.max(threshold) / 20.0)),
        );
    } else {
        let s = bounce.smoothing();
        let inv = 1.0 - s;
        for (prev, &db) in smoothed.iter_mut().zip(raw_db.iter()) {
            let curr = 10.0_f32.powf(db.max(threshold) / 20.0);
            *prev = s * *prev + inv * curr;
        }
    }
    smoothed
        .iter()
        .map(|&mag| (20.0 * mag.max(1e-6).log10()).max(threshold))
        .collect()
}

pub fn normalize_spectrum_db(
    magnitudes: &[f32],
    previous: Option<&[f32]>,
    bars: usize,
    bounce: Bounce,
) -> Vec<f32> {
    let band_count = if SPECTRUM_BAR_CHOICES.contains(&bars) {
        bars
    } else {
        SPECTRUM_BARS
    };
    let mut out = vec![SPECTRUM_REST; band_count];
    if magnitudes.is_empty() {
        return out;
    }
    let profile = bounce_profile(bounce);
    let count = magnitudes.len();
    let edges = band_edges(band_count, count);
    let mut raw = vec![0.0f32; band_count];
    for (i, slot) in raw.iter_mut().enumerate() {
        let start = edges[i].min(count - 1);
        let end = edges[i + 1].max(start + 1).min(count);
        let mut peak_db = SPECTRUM_THRESHOLD_DB as f32;
        let mut sum_linear = 0.0f32;
        for &db in &magnitudes[start..end] {
            if db > peak_db {
                peak_db = db;
            }
            sum_linear += 10.0f32.powf(db / 20.0);
        }
        let avg_db = 20.0 * (sum_linear / (end - start) as f32).max(1e-6).log10();
        let effective_db = peak_db * 0.80 + avg_db * 0.20;
        let share = if band_count > 1 {
            i as f32 / (band_count - 1) as f32
        } else {
            0.0
        };
        let floor = -48.0 - share * 16.0;
        let ceil = -8.0 - share * 19.0 + profile.ceil_offset;
        *slot = ((effective_db - floor) / (ceil - floor)).clamp(0.0, 1.0);
    }

    let mean = raw.iter().sum::<f32>() / band_count as f32;
    for (i, slot) in out.iter_mut().enumerate() {
        let neighbors = if band_count == 1 {
            raw[0]
        } else if i == 0 {
            raw[1]
        } else if i + 1 == band_count {
            raw[band_count - 2]
        } else {
            (raw[i - 1] + raw[i + 1]) * 0.5
        };
        let reference = neighbors * 0.65 + mean * 0.35;
        let contrast = raw[i] - reference;
        let floor_presence = (reference * 2.5).min(1.0);
        let separated = (raw[i]
            + if contrast >= 0.0 {
                contrast * profile.boost * floor_presence
            } else {
                contrast * profile.carve
            })
        .clamp(0.0, 1.0);
        let curved = separated.powf(profile.exponent);
        let target = (SPECTRUM_REST + (1.0 - SPECTRUM_REST) * curved).clamp(SPECTRUM_REST, 1.0);
        let prev = previous
            .and_then(|p| p.get(i).copied())
            .unwrap_or(SPECTRUM_REST);
        let next = if target >= prev {
            if previous.is_some() {
                (target + (target - prev) * profile.punch).min(1.0)
            } else {
                target
            }
        } else {
            (prev * profile.decay + target * (1.0 - profile.decay)).max(SPECTRUM_REST)
        };
        *slot = if next < 0.165 { SPECTRUM_REST } else { next };
    }
    out
}

pub(super) fn read_spectrum(structure: &gst::StructureRef) -> Option<(gst::ClockTime, Vec<f32>)> {
    if structure.name() != "spectrum" {
        return None;
    }
    let at = structure.get::<gst::ClockTime>("running-time").ok()?;
    Some((at, read_spectrum_magnitudes(structure)?))
}

pub(super) fn due_spectrum(
    ahead: &mut VecDeque<(gst::ClockTime, Vec<f32>)>,
    now: gst::ClockTime,
) -> Option<Vec<f32>> {
    ahead.retain(|(at, _)| *at <= now + SPECTRUM_LEAD_LIMIT);
    let mut due = None;
    while ahead.front().is_some_and(|(at, _)| *at <= now) {
        due = ahead.pop_front().map(|(_, mags)| mags);
    }
    due
}

pub fn read_spectrum_magnitudes(structure: &gst::StructureRef) -> Option<Vec<f32>> {
    let value = structure.value("magnitude").ok()?;
    if let Ok(list) = value.get::<gst::List>() {
        let mags: Vec<f32> = list
            .iter()
            .filter_map(|item| {
                item.get::<f32>()
                    .ok()
                    .or_else(|| item.get::<f64>().ok().map(|v| v as f32))
            })
            .collect();
        if !mags.is_empty() {
            return Some(mags);
        }
    }
    if let Ok(array) = value.get::<gst::Array>() {
        let mags: Vec<f32> = array
            .iter()
            .filter_map(|item| {
                item.get::<f32>()
                    .ok()
                    .or_else(|| item.get::<f64>().ok().map(|v| v as f32))
            })
            .collect();
        if !mags.is_empty() {
            return Some(mags);
        }
    }
    None
}
