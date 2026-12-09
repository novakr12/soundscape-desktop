use std::time::Instant;

const SHORTEST_MS: f64 = 100.0;
const LONGEST_MS: f64 = 200.0;
const RAMP_START_PX: f64 = 120.0;
const RAMP_END_PX: f64 = 480.0;
const LONGEST_FRAME_MS: f64 = 64.0;

pub fn duration_ms(distance: f64) -> f64 {
    let share = ((distance.abs() - RAMP_START_PX) / (RAMP_END_PX - RAMP_START_PX)).clamp(0.0, 1.0);
    LONGEST_MS - share * (LONGEST_MS - SHORTEST_MS)
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct AxisGlide {
    start: Option<Instant>,
    duration_ms: f64,
    total: f64,
    lead: f64,
    done: f64,
}

impl AxisGlide {
    fn progress(&self, now: Instant) -> f64 {
        let Some(start) = self.start else {
            return 1.0;
        };
        (ms_between(start, now) / self.duration_ms).clamp(0.0, 1.0)
    }

    fn travelled(&self, u: f64) -> f64 {
        let ease = u * u * (3.0 - 2.0 * u);
        let launch = u * (1.0 - u) * (1.0 - u);
        self.total * ease + self.lead * launch
    }

    fn speed(&self, u: f64) -> f64 {
        let ease = 6.0 * u * (1.0 - u);
        let launch = (1.0 - u) * (1.0 - 3.0 * u);
        (self.total * ease + self.lead * launch) / self.duration_ms
    }

    fn add(&mut self, delta: f64, scale: f64, now: Instant) {
        let (left, speed) = match self.start {
            Some(_) => {
                let u = self.progress(now);
                let remaining = self.total - self.travelled(u);
                if remaining * delta < 0.0 {
                    (0.0, 0.0)
                } else {
                    (remaining, self.speed(u))
                }
            }
            None => (0.0, 0.0),
        };
        let total = left + delta;
        let duration_ms = duration_ms(total / scale.max(1.0));
        let lead = if speed * total > 0.0 {
            let most = 3.0 * total.abs();
            (speed * duration_ms).clamp(-most, most)
        } else {
            0.0
        };
        *self = Self {
            start: Some(now),
            duration_ms,
            total,
            lead,
            done: 0.0,
        };
    }

    fn tick(&mut self, now: Instant) -> f64 {
        if self.start.is_none() {
            return 0.0;
        }
        let u = self.progress(now);
        let at = if u >= 1.0 {
            self.total
        } else {
            self.travelled(u)
        };
        let moved = at - self.done;
        self.done = at;
        if u >= 1.0 {
            *self = Self::default();
        }
        moved
    }

    fn active(&self) -> bool {
        self.start.is_some()
    }
}

#[derive(Default)]
pub struct Glide {
    x: AxisGlide,
    y: AxisGlide,
    point: (f64, f64),
}

impl Glide {
    pub fn add(&mut self, x: f64, y: f64, scale: f64, point: (f64, f64), now: Instant) {
        if x != 0.0 {
            self.x.add(x, scale, now);
        }
        if y != 0.0 {
            self.y.add(y, scale, now);
        }
        self.point = point;
    }

    pub fn stop(&mut self) {
        self.x = AxisGlide::default();
        self.y = AxisGlide::default();
    }

    pub fn active(&self) -> bool {
        self.x.active() || self.y.active()
    }

    pub fn point(&self) -> (f64, f64) {
        self.point
    }

    pub fn tick(&mut self, now: Instant) -> Option<(f64, f64)> {
        if !self.active() {
            return None;
        }
        let moved = (self.x.tick(now), self.y.tick(now));
        (moved.0 != 0.0 || moved.1 != 0.0).then_some(moved)
    }
}

pub const FRICTION_MS: f64 = 325.0;
const SAMPLE_MS: f64 = 100.0;
const SHORTEST_SAMPLE_MS: f64 = 16.0;
const SLOWEST: f64 = 0.03;
const FASTEST: f64 = 8.0;

#[derive(Default)]
pub struct Fling {
    samples: Vec<(Instant, (f64, f64))>,
    velocity: (f64, f64),
    last: Option<Instant>,
    point: (f64, f64),
}

impl Fling {
    pub fn touch(&mut self, x: f64, y: f64, point: (f64, f64), now: Instant) {
        self.velocity = (0.0, 0.0);
        self.last = None;
        self.point = point;
        self.samples
            .retain(|(at, _)| ms_between(*at, now) <= SAMPLE_MS);
        self.samples.push((now, (x, y)));
    }

    pub fn release(&mut self, now: Instant) {
        let recent: Vec<_> = self
            .samples
            .drain(..)
            .filter(|(at, _)| ms_between(*at, now) <= SAMPLE_MS)
            .collect();
        let Some((first, _)) = recent.first() else {
            return;
        };
        let span = ms_between(*first, now).max(SHORTEST_SAMPLE_MS);
        let total = recent.iter().fold((0.0, 0.0), |sum, (_, moved)| {
            (sum.0 + moved.0, sum.1 + moved.1)
        });
        let velocity = (
            (total.0 / span).clamp(-FASTEST, FASTEST),
            (total.1 / span).clamp(-FASTEST, FASTEST),
        );
        if speed(velocity) >= SLOWEST {
            self.velocity = velocity;
            self.last = Some(now);
        }
    }

    pub fn stop(&mut self) {
        self.samples.clear();
        self.velocity = (0.0, 0.0);
        self.last = None;
    }

    pub fn active(&self) -> bool {
        self.last.is_some()
    }

    pub fn point(&self) -> (f64, f64) {
        self.point
    }

    pub fn tick(&mut self, now: Instant) -> Option<(f64, f64)> {
        let last = self.last?;
        let elapsed = ms_between(last, now).min(LONGEST_FRAME_MS);
        self.last = Some(now);
        let kept = (-elapsed / FRICTION_MS).exp();
        let moved = (
            self.velocity.0 * FRICTION_MS * (1.0 - kept),
            self.velocity.1 * FRICTION_MS * (1.0 - kept),
        );
        self.velocity = (self.velocity.0 * kept, self.velocity.1 * kept);
        if speed(self.velocity) < SLOWEST {
            self.stop();
        }
        (moved.0 != 0.0 || moved.1 != 0.0).then_some(moved)
    }
}

fn ms_between(earlier: Instant, later: Instant) -> f64 {
    later.saturating_duration_since(earlier).as_secs_f64() * 1000.0
}

fn speed(velocity: (f64, f64)) -> f64 {
    velocity.0.hypot(velocity.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn coasts_after_a_quick_swipe_and_slows_down() {
        let start = Instant::now();
        let mut fling = Fling::default();
        for step in 0..5 {
            fling.touch(
                0.0,
                40.0,
                (1.0, 2.0),
                start + Duration::from_millis(step * 16),
            );
        }
        fling.release(start + Duration::from_millis(80));
        assert!(fling.active());
        let mut now = start + Duration::from_millis(80);
        let mut steps = Vec::new();
        while fling.active() {
            now += Duration::from_millis(16);
            if let Some((_, y)) = fling.tick(now) {
                steps.push(y);
            }
            assert!(steps.len() < 400);
        }
        assert!(steps[0] > steps[steps.len() - 1]);
        assert!(steps.iter().all(|step| *step > 0.0));
        let travelled: f64 = steps.iter().sum();
        assert!(travelled > 300.0 && travelled < 1000.0, "{travelled}");
        assert_eq!(fling.point(), (1.0, 2.0));
    }

    #[test]
    fn stays_put_after_a_slow_drag_or_a_pause() {
        let start = Instant::now();
        let mut slow = Fling::default();
        slow.touch(0.0, 1.0, (0.0, 0.0), start);
        slow.release(start + Duration::from_millis(90));
        assert!(!slow.active());
        let mut paused = Fling::default();
        paused.touch(0.0, 50.0, (0.0, 0.0), start);
        paused.release(start + Duration::from_millis(300));
        assert!(!paused.active());
        let mut stopped = Fling::default();
        stopped.touch(0.0, 50.0, (0.0, 0.0), start);
        stopped.release(start + Duration::from_millis(20));
        assert!(stopped.active());
        stopped.stop();
        assert!(!stopped.active());
        assert_eq!(stopped.tick(start + Duration::from_millis(40)), None);
    }

    #[test]
    fn eases_in_and_out_and_lands_exactly() {
        let mut glide = Glide::default();
        let start = Instant::now();
        glide.add(0.0, -96.0, 1.0, (5.0, 6.0), start);
        let mut now = start;
        let mut steps = Vec::new();
        while glide.active() {
            now += Duration::from_millis(8);
            if let Some((_, dy)) = glide.tick(now) {
                steps.push(dy);
            }
            assert!(steps.len() < 100);
        }
        assert!(!glide.active());
        assert!((steps.iter().sum::<f64>() + 96.0).abs() < 1e-6);
        let middle = steps[steps.len() / 2].abs();
        assert!(steps[0].abs() < middle && steps.last().unwrap().abs() < middle);
        assert!(steps.iter().all(|step| *step <= 0.0));
        assert_eq!(glide.point(), (5.0, 6.0));
    }

    #[test]
    fn takes_longer_for_small_jumps_like_chromium() {
        assert_eq!(duration_ms(96.0), 200.0);
        assert_eq!(duration_ms(-600.0), 100.0);
        assert!(duration_ms(300.0) > 100.0 && duration_ms(300.0) < 200.0);

        // HiDPI 2x single wheel notch (192 physical px = 96 logical px) keeps 200 ms duration.
        let mut glide = Glide::default();
        let start = Instant::now();
        glide.add(0.0, 192.0, 2.0, (0.0, 0.0), start);
        assert_eq!(glide.y.duration_ms, 200.0);
    }

    #[test]
    fn adds_notches_without_stalling_and_reverses_cleanly() {
        let start = Instant::now();
        let frame = Duration::from_millis(8);
        let mut glide = Glide::default();
        glide.add(0.0, 96.0, 1.0, (0.0, 0.0), start);
        let mut now = start;
        let mut steps = Vec::new();
        for _ in 0..6 {
            now += frame;
            if let Some((_, dy)) = glide.tick(now) {
                steps.push(dy);
            }
        }
        glide.add(0.0, 96.0, 1.0, (0.0, 0.0), now);
        while glide.active() {
            now += frame;
            if let Some((_, dy)) = glide.tick(now) {
                steps.push(dy);
            }
            assert!(steps.len() < 150);
        }
        assert!((steps.iter().sum::<f64>() - 192.0).abs() < 1e-6);
        assert!(steps.iter().all(|step| *step >= 0.0));
        assert!(steps[6] >= steps[5] * 0.8);

        // Reversing direction discards opposite remainder and stop() halts immediately.
        let mut turning = Glide::default();
        turning.add(0.0, -120.0, 1.0, (0.0, 0.0), start);
        turning.tick(start + Duration::from_millis(40));
        turning.add(
            0.0,
            300.0,
            1.0,
            (0.0, 0.0),
            start + Duration::from_millis(40),
        );
        assert_eq!(turning.y.total, 300.0);
        assert_eq!(turning.y.lead, 0.0);
        turning.stop();
        assert!(!turning.active());
        assert_eq!(turning.tick(start + Duration::from_millis(60)), None);
    }

    #[test]
    fn travels_same_distance_at_any_frame_rate() {
        for frame_ms in [4, 8, 16, 33, 70] {
            let mut glide = Glide::default();
            let start = Instant::now();
            glide.add(0.0, 250.0, 1.0, (0.0, 0.0), start);
            let mut now = start;
            let mut travelled = 0.0;
            let mut frames = 0;
            while glide.active() {
                now += Duration::from_millis(frame_ms);
                if let Some((_, dy)) = glide.tick(now) {
                    travelled += dy;
                }
                frames += 1;
                assert!(frames < 200);
            }
            assert!((travelled - 250.0).abs() < 1e-6, "{frame_ms} ms frames");
        }
    }
}
