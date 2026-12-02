use iced::Color;
use iced::widget::image::Handle;
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

pub const MAX_COVERS: usize = 512;
const FAILED_RETRY_SECS: u64 = 15;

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
        self.failed.insert(key.to_string(), Instant::now());
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

pub fn extract_ambient_tint(rgba: &[u8]) -> Option<Color> {
    let mut sum_r = 0.0_f32;
    let mut sum_g = 0.0_f32;
    let mut sum_b = 0.0_f32;
    let mut weight_total = 0.0_f32;

    for px in rgba.as_chunks::<4>().0.iter().step_by(3) {
        if px[3] < 128 {
            continue;
        }
        let r = f32::from(px[0]) / 255.0;
        let g = f32::from(px[1]) / 255.0;
        let b = f32::from(px[2]) / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let sat = max - min;
        let lum = (max + min) * 0.5;
        if max < 0.14 || min > 0.88 || sat < 0.16 {
            continue;
        }
        let mid_weight = (1.0 - (lum - 0.5).abs() * 1.4).max(0.15);
        let w = sat * mid_weight;
        sum_r += r * w;
        sum_g += g * w;
        sum_b += b * w;
        weight_total += w;
    }

    if weight_total <= 0.0 {
        return None;
    }

    Some(Color::from_rgb(
        (sum_r / weight_total).clamp(0.0, 1.0),
        (sum_g / weight_total).clamp(0.0, 1.0),
        (sum_b / weight_total).clamp(0.0, 1.0),
    ))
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
        let grey = [120_u8, 120, 120, 255].repeat(12);
        assert_eq!(extract_ambient_tint(&grey), None);

        let blue = [24_u8, 120, 235, 255].repeat(12);
        let tint = extract_ambient_tint(&blue).expect("vibrant blue tint");
        assert!(tint.b > tint.r && tint.b > 0.7);
    }
}
