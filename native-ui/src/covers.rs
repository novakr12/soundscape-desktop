use iced::Color;
use iced::widget::image::Handle;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

pub const MAX_COVERS: usize = 192;
const FAILED_RETRY_SECS: u64 = 15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CoverTintStatus {
    Tint(Color),
    Missing,
    Pending,
}

#[derive(Default)]
pub struct CoverCache {
    entries: HashMap<String, Handle>,
    tints: HashMap<String, Color>,
    order: VecDeque<String>,
    in_flight: HashSet<String>,
    failed: HashMap<String, Instant>,
    pinned: Option<String>,
}

impl CoverCache {
    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    pub fn peek(&self, key: &str) -> Option<&Handle> {
        self.entries.get(key)
    }

    pub fn tint(&self, key: &str) -> Option<Color> {
        self.tints.get(key).copied()
    }

    pub fn tint_status(&self, key: &str) -> CoverTintStatus {
        if key.is_empty() {
            return CoverTintStatus::Missing;
        }
        if let Some(color) = self.tints.get(key).copied() {
            return CoverTintStatus::Tint(color);
        }
        if self.entries.contains_key(key) {
            return CoverTintStatus::Missing;
        }
        if self
            .failed
            .get(key)
            .is_some_and(|at| at.elapsed() < Duration::from_secs(FAILED_RETRY_SECS))
        {
            return CoverTintStatus::Missing;
        }
        CoverTintStatus::Pending
    }

    pub fn pin(&mut self, key: Option<&str>) {
        self.pinned = key.filter(|k| !k.is_empty()).map(str::to_string);
        if let Some(pinned) = self.pinned.clone()
            && self.entries.contains_key(&pinned)
        {
            self.touch(&pinned);
        }
    }

    fn touch(&mut self, key: &str) {
        if self.order.back().map(String::as_str) != Some(key)
            && let Some(pos) = self.order.iter().position(|entry| entry == key)
        {
            self.order.remove(pos);
            self.order.push_back(key.to_string());
        }
    }

    pub fn get(&mut self, key: &str) -> Option<Handle> {
        let handle = self.entries.get(key)?.clone();
        self.touch(key);
        Some(handle)
    }

    pub fn request(&mut self, key: &str) -> bool {
        if key.is_empty() || self.entries.contains_key(key) || self.in_flight.contains(key) {
            return false;
        }
        if let Some(at) = self.failed.get(key) {
            if at.elapsed() < Duration::from_secs(FAILED_RETRY_SECS) {
                return false;
            }
            self.failed.remove(key);
        }
        self.in_flight.insert(key.to_string());
        true
    }

    pub fn insert(&mut self, key: String, handle: Handle, tint: Option<Color>) {
        self.in_flight.remove(&key);
        self.failed.remove(&key);
        if self.entries.contains_key(&key) {
            if let Some(pos) = self.order.iter().position(|entry| entry == &key) {
                self.order.remove(pos);
            }
        } else {
            while self.entries.len() >= MAX_COVERS {
                let Some(oldest) = self.order.pop_front() else {
                    break;
                };
                if self.pinned.as_ref() == Some(&oldest) && !self.order.is_empty() {
                    self.order.push_back(oldest);
                    continue;
                }
                self.entries.remove(&oldest);
                self.tints.remove(&oldest);
            }
        }
        self.order.push_back(key.clone());
        self.entries.insert(key.clone(), handle);
        if let Some(color) = tint {
            self.tints.insert(key, color);
        } else {
            self.tints.remove(&key);
        }
    }

    pub fn mark_failed(&mut self, key: &str) {
        self.in_flight.remove(key);
        self.failed
            .retain(|_, at| at.elapsed() < Duration::from_secs(FAILED_RETRY_SECS));
        if self.failed.len() >= MAX_COVERS * 2
            && !self.failed.contains_key(key)
            && let Some(oldest_key) = self
                .failed
                .iter()
                .min_by_key(|(_, at)| *at)
                .map(|(k, _)| k.clone())
        {
            self.failed.remove(&oldest_key);
        }
        self.failed.insert(key.to_string(), Instant::now());
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

pub const MONOCHROME_TINT_DARK: Color = Color::from_rgb(
    0xc8 as f32 / 255.0,
    0xc8 as f32 / 255.0,
    0xd0 as f32 / 255.0,
);
pub const MONOCHROME_TINT_LIGHT: Color = Color::from_rgb(
    0x52 as f32 / 255.0,
    0x52 as f32 / 255.0,
    0x5b as f32 / 255.0,
);

pub fn resolve_tint_for_theme(tint: Color, dark: bool) -> Color {
    if !dark && tint == MONOCHROME_TINT_DARK {
        MONOCHROME_TINT_LIGHT
    } else {
        tint
    }
}

fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let lightness = (max + min) * 0.5;
    if delta <= 0.0 {
        return (0.0, 0.0, lightness);
    }
    let denom = (1.0 - (2.0 * lightness - 1.0).abs()).max(1e-6);
    let sat = (delta / denom).clamp(0.0, 1.0);
    let hue = if (max - r).abs() < 1e-6 {
        ((g - b) / delta + if g < b { 6.0 } else { 0.0 }) * 60.0
    } else if (max - g).abs() < 1e-6 {
        ((b - r) / delta + 2.0) * 60.0
    } else {
        ((r - g) / delta + 4.0) * 60.0
    };
    (hue.rem_euclid(360.0), sat, lightness)
}

fn hsl_to_rgb(hue: f32, sat: f32, lightness: f32) -> Color {
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * sat;
    let sector = hue.rem_euclid(360.0) / 60.0;
    let second = chroma * (1.0 - ((sector % 2.0) - 1.0).abs());
    let (red, green, blue) = if sector < 1.0 {
        (chroma, second, 0.0)
    } else if sector < 2.0 {
        (second, chroma, 0.0)
    } else if sector < 3.0 {
        (0.0, chroma, second)
    } else if sector < 4.0 {
        (0.0, second, chroma)
    } else if sector < 5.0 {
        (second, 0.0, chroma)
    } else {
        (chroma, 0.0, second)
    };
    let match_l = lightness - chroma * 0.5;
    Color::from_rgb(
        (red + match_l).clamp(0.0, 1.0),
        (green + match_l).clamp(0.0, 1.0),
        (blue + match_l).clamp(0.0, 1.0),
    )
}

pub fn extract_ambient_tint(rgba: &[u8]) -> Option<Color> {
    let mut buckets = [(0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32); 12];
    let mut opaque_count = 0_usize;

    for px in rgba.as_chunks::<4>().0.iter().step_by(3) {
        if px[3] < 128 {
            continue;
        }
        opaque_count += 1;
        let r = f32::from(px[0]) / 255.0;
        let g = f32::from(px[1]) / 255.0;
        let b = f32::from(px[2]) / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        if max < 0.11 || min > 0.92 || delta < 0.08 {
            continue;
        }
        let (hue, sat, lightness) = rgb_to_hsl(r, g, b);
        if sat < 0.14 {
            continue;
        }
        let w = sat * (0.4 + 0.6 * (1.0 - (2.0 * lightness - 1.0).abs()));
        let idx = ((hue / 30.0).floor() as usize) % 12;
        buckets[idx].0 += w;
        buckets[idx].1 += r * w;
        buckets[idx].2 += g * w;
        buckets[idx].3 += b * w;
    }

    if opaque_count == 0 {
        return None;
    }

    let mut best = buckets[0];
    for bucket in buckets.iter().skip(1) {
        if bucket.0 > best.0 {
            best = *bucket;
        }
    }
    if best.0 <= 0.0 || best.0 < (opaque_count as f32) * 0.002 {
        return Some(MONOCHROME_TINT_DARK);
    }

    let (hue, sat, lightness) = rgb_to_hsl(best.1 / best.0, best.2 / best.0, best.3 / best.0);
    let balanced_sat = sat.clamp(0.38, 0.72);
    let balanced_light = lightness.clamp(0.42, 0.56);
    Some(hsl_to_rgb(hue, balanced_sat, balanced_light))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_handle(byte: u8) -> Handle {
        Handle::from_rgba(1, 1, vec![byte, byte, byte, 255])
    }

    #[test]
    fn deduplicates_requests_until_finished_or_failed_cooldown() {
        let mut cache = CoverCache::default();
        assert!(cache.request("cover-1"));
        assert!(!cache.request("cover-1"));
        cache.insert("cover-1".into(), dummy_handle(1), Some(Color::WHITE));
        assert!(!cache.request("cover-1"));
        assert!(cache.get("cover-1").is_some());
        assert_eq!(cache.tint("cover-1"), Some(Color::WHITE));

        assert!(cache.request("cover-bad"));
        cache.mark_failed("cover-bad");
        assert!(!cache.request("cover-bad"));

        cache.failed.insert(
            "cover-bad".into(),
            Instant::now() - Duration::from_secs(FAILED_RETRY_SECS + 1),
        );
        assert!(cache.request("cover-bad"));

        let mut bounded = CoverCache::default();
        for i in 0..(MAX_COVERS * 2 + 25) {
            bounded.mark_failed(&format!("bad-{i}"));
        }
        assert!(bounded.failed.len() <= MAX_COVERS * 2);
    }

    #[test]
    fn evicts_least_recently_used_when_full_while_preserving_pinned() {
        let mut cache = CoverCache::default();
        cache.pin(Some("k-0"));
        for i in 0..MAX_COVERS {
            let key = format!("k-{i}");
            assert!(cache.request(&key));
            cache.insert(key, dummy_handle((i & 0xff) as u8), None);
        }
        assert_eq!(cache.len(), MAX_COVERS);

        assert!(cache.request("k-overflow"));
        cache.insert("k-overflow".into(), dummy_handle(255), None);
        assert_eq!(cache.len(), MAX_COVERS);
        assert!(cache.peek("k-0").is_some());
        assert!(cache.peek("k-1").is_none());
        assert!(cache.peek("k-overflow").is_some());
    }

    #[test]
    fn extracts_saturated_midtone_ambient_tint() {
        let transparent = [0_u8, 0, 0, 0].repeat(12);
        assert_eq!(extract_ambient_tint(&transparent), None);

        let grey = [120_u8, 120, 120, 255].repeat(12);
        assert_eq!(extract_ambient_tint(&grey), Some(MONOCHROME_TINT_DARK));
        assert_eq!(
            resolve_tint_for_theme(MONOCHROME_TINT_DARK, true),
            MONOCHROME_TINT_DARK
        );
        assert_eq!(
            resolve_tint_for_theme(MONOCHROME_TINT_DARK, false),
            MONOCHROME_TINT_LIGHT
        );

        let blue = [24_u8, 120, 235, 255].repeat(12);
        let tint = extract_ambient_tint(&blue).expect("vibrant blue tint");
        assert!(tint.b > tint.r && tint.b > 0.7);

        let mut dark_with_ochre = [18_u8, 22, 24, 255].repeat(80);
        dark_with_ochre.extend([115_u8, 102, 72, 255].repeat(15));
        let warm = extract_ambient_tint(&dark_with_ochre).expect("warm ochre tint");
        assert_ne!(warm, MONOCHROME_TINT_DARK);
        assert!(warm.r > warm.b && warm.g > warm.b);
    }

    #[test]
    fn reports_cover_tint_status_for_pending_missing_and_loaded_keys() {
        let mut cache = CoverCache::default();
        assert_eq!(cache.tint_status(""), CoverTintStatus::Missing);
        assert_eq!(cache.tint_status("unseen"), CoverTintStatus::Pending);

        assert!(cache.request("unseen"));
        assert_eq!(cache.tint_status("unseen"), CoverTintStatus::Pending);

        let blue = Color::from_rgb(0.2, 0.5, 0.95);
        cache.insert("tinted".into(), dummy_handle(1), Some(blue));
        assert_eq!(cache.tint_status("tinted"), CoverTintStatus::Tint(blue));

        cache.insert("no-tint".into(), dummy_handle(2), None);
        assert_eq!(cache.tint_status("no-tint"), CoverTintStatus::Missing);

        cache.mark_failed("failed");
        assert_eq!(cache.tint_status("failed"), CoverTintStatus::Missing);
    }
}
