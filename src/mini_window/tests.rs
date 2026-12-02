use super::*;

#[test]
fn steps_mini_volume_cleanly_in_five_percent_notches() {
    assert_eq!(step_scroll_volume(0.8, 1), 0.85);
    assert_eq!(step_scroll_volume(0.8, -1), 0.75);
    assert_eq!(step_scroll_volume(0.98, 1), 1.0);
    assert_eq!(step_scroll_volume(0.02, -1), 0.0);
    assert_eq!(step_scroll_volume(f64::NAN, 1), 0.05);
}

#[test]
fn accumulates_pixel_scroll_deltas_without_jitter() {
    let mut accum = 0.0;
    assert_eq!(consume_pixel_scroll(&mut accum, 20.0, 1.0), 0);
    assert_eq!(consume_pixel_scroll(&mut accum, 15.0, 1.0), 1);
    assert!((accum - 5.0).abs() < 1e-9);
    assert_eq!(consume_pixel_scroll(&mut accum, -35.0, 1.0), -1);
    assert_eq!(consume_pixel_scroll(&mut accum, 0.0, 1.0), 0);
}
