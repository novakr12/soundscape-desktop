use super::*;

pub(super) fn step_scroll_volume(current: f64, notches: i32) -> f64 {
    let base = if current.is_finite() {
        current.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let next = (base + f64::from(notches) * VOLUME_STEP).clamp(0.0, 1.0);
    (next * 100.0).round() / 100.0
}

pub(super) fn consume_pixel_scroll(accum: &mut f64, delta_y: f64, scale: f64) -> i32 {
    if !delta_y.is_finite() || delta_y == 0.0 {
        return 0;
    }
    if *accum != 0.0 && (*accum > 0.0) != (delta_y > 0.0) {
        *accum = 0.0;
    }
    *accum += delta_y;
    let threshold = PIXEL_SCROLL_STEP * scale.max(1.0);
    let steps = (*accum / threshold).trunc() as i32;
    *accum -= f64::from(steps) * threshold;
    steps
}
