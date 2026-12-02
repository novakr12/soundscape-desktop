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

fn scene(view: &MiniView) -> Scene<'_> {
    let length = view.length_ms.unwrap_or(0);
    Scene {
        view,
        dark: true,
        active: !matches!(view.kind, "none" | ""),
        hover: None,
        cover: None,
        problem: None,
        marquee_elapsed: 0.0,
        length,
        position: length / 3,
        seekable: view.can_seek && length > 0,
        volume_hud: None,
    }
}

fn buttons(spots: &[(Spot, Rect, bool)]) -> Vec<(&'static str, bool)> {
    spots
        .iter()
        .map(|(spot, _, enabled)| match spot {
            Spot::Button(name) => (*name, *enabled),
            Spot::Seek => ("seek", *enabled),
        })
        .collect()
}

#[test]
fn lays_out_every_control_for_a_playing_song() {
    let view = MiniView {
        kind: "native",
        title: "Song".into(),
        playing: true,
        length_ms: Some(200_000),
        can_skip: true,
        can_next: false,
        can_love: true,
        shuffle: Some(false),
        repeat: Some("all".into()),
        can_seek: true,
        ..MiniView::default()
    };
    let mut canvas = Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
    let mut fonts = crate::mini_draw::Fonts::load();
    let (spots, _) = draw(
        &mut canvas,
        &mut Icons::default(),
        Some(&mut fonts),
        &scene(&view),
        1.0,
    );
    assert_eq!(
        buttons(&spots),
        [
            ("love", true),
            ("shuffle", true),
            ("previous", true),
            ("toggle", true),
            ("next", false),
            ("repeat", true),
            ("seek", true),
        ]
    );
}

#[test]
fn keeps_only_the_cover_and_love_without_fonts_and_scales_hit_areas() {
    let view = MiniView {
        kind: "native",
        can_love: true,
        ..MiniView::default()
    };
    let mut icons = Icons::default();
    let mut small = Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
    let (spots, wait) = draw(&mut small, &mut icons, None, &scene(&view), 1.0);
    assert_eq!(buttons(&spots), [("love", true)]);
    assert!(wait.is_none());
    let mut large = Pixmap::new((WIDTH * 2.0) as u32, (HEIGHT * 2.0) as u32).unwrap();
    let (doubled, _) = draw(&mut large, &mut icons, None, &scene(&view), 2.0);
    assert_eq!(doubled[0].1.width(), spots[0].1.width() * 2.0);
}
