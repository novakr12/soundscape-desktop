use super::*;

pub(super) fn draw(
    canvas: &mut Pixmap,
    icons: &mut Icons,
    fonts: Option<&mut Fonts>,
    player: &Player,
    scale: f32,
) -> (Vec<(Spot, Rect, bool)>, Option<Duration>) {
    let palette = colors(
        player.dark,
        player
            .view
            .accent
            .unwrap_or(soundscape_core::native_link::DEFAULT_ACCENT),
    );
    canvas.fill(palette.background);
    let mut spots = Vec::new();
    let k = |value: f32| value * scale;
    let view = &player.view;
    let active = player.active();
    let hovered = |spot: Spot| player.hover == Some(spot);
    let mut button =
        |canvas: &mut Pixmap, spot: Spot, center: (f32, f32), size: f32, enabled: bool| {
            let rect = Rect::from_xywh(
                k(center.0 - size / 2.0),
                k(center.1 - size / 2.0),
                k(size),
                k(size),
            );
            if let Some(rect) = rect {
                if enabled && hovered(spot) {
                    fill(canvas, rect, k(size / 2.0), faded(palette.muted, 0.15));
                }
                spots.push((spot, rect, enabled));
            }
        };

    if let Some(rect) = Rect::from_xywh(k(PAD), k(PAD), k(COVER), k(COVER)) {
        match player
            .cover
            .as_ref()
            .and_then(|(_, picture)| picture.as_ref())
        {
            Some(picture) => {
                if let Some(path) = rounded(rect, k(4.0)) {
                    let paint = Paint {
                        anti_alias: true,
                        shader: Pattern::new(
                            picture.as_ref(),
                            SpreadMode::Pad,
                            FilterQuality::Bilinear,
                            1.0,
                            Transform::from_scale(
                                rect.width() / picture.width() as f32,
                                rect.height() / picture.height() as f32,
                            )
                            .post_translate(rect.left(), rect.top()),
                        ),
                        ..Paint::default()
                    };
                    canvas.fill_path(
                        &path,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
            None => fill(canvas, rect, k(4.0), faded(palette.muted, 0.15)),
        }
    }

    let love_center = (WIDTH - PAD - BUTTON / 2.0, PAD + COVER / 2.0);
    let shown_love = active && (view.can_love || view.loved);
    if shown_love {
        button(
            canvas,
            Spot::Button("love"),
            love_center,
            BUTTON,
            view.can_love,
        );
        let tint = if view.loved {
            palette.accent
        } else {
            palette.muted
        };
        icons.draw(
            canvas,
            Icon::Heart,
            view.loved,
            tint,
            (k(love_center.0), k(love_center.1)),
            k(18.0),
        );
    }

    let Some(fonts) = fonts else {
        return (spots, None);
    };
    let base_left = PAD + COVER + 12.0;
    let top = PAD + (COVER - 44.0) / 2.0;
    let mut left = base_left;
    if let Some(look) = view.visualizer.filter(|_| active) {
        visualizer(
            canvas,
            (k(base_left), k(top + 18.0)),
            k(15.0),
            scale,
            look.style,
            &visualizer_levels(view.playing, view.spectrum.as_deref(), look.bars),
            if view.playing {
                palette.accent
            } else {
                faded(palette.muted, 0.45)
            },
        );
        left += visualizer_width(look.bars) + VISUALIZER_PAD;
    }
    let room = (WIDTH - left - PAD - if shown_love { BUTTON + 8.0 } else { 0.0 }).max(0.0);
    let title = if active {
        view.title.as_str()
    } else {
        "Nothing playing"
    };
    let (second, tint) = match &player.problem {
        Some(problem) => (problem.clone(), palette.error),
        None if active => (format!("{} · {}", view.artist, view.source), palette.muted),
        None => ("Start a song in any player.".into(), palette.muted),
    };
    fonts.ensure_fallbacks_for(title);
    fonts.ensure_fallbacks_for(&second);
    let elapsed = player.marquee_since.elapsed().as_secs_f32();
    let title_overflow = ((text_width(&fonts.bold, title, k(16.0)) - k(room)) / scale).max(0.0);
    let title_step = marquee_step(elapsed, title_overflow);
    text_clipped(
        canvas,
        &fonts.bold,
        title,
        k(16.0),
        (
            k(left - title_step.offset),
            k(baseline(&fonts.bold, 16.0, top, 22.0)),
        ),
        TextClip {
            left: k(left),
            right: k(left + room),
            fade_left: if title_step.offset > 0.5 { k(8.0) } else { 0.0 },
            fade_right: if title_overflow > MARQUEE_MIN_OVERFLOW
                && title_step.offset < title_overflow - 0.5
            {
                k(8.0)
            } else {
                0.0
            },
        },
        palette.text,
    );
    let second_room =
        (WIDTH - base_left - PAD - if shown_love { BUTTON + 8.0 } else { 0.0 }).max(0.0);
    let second_overflow =
        ((text_width(&fonts.regular, &second, k(15.0)) - k(second_room)) / scale).max(0.0);
    let second_step = marquee_step(elapsed, second_overflow);
    text_clipped(
        canvas,
        &fonts.regular,
        &second,
        k(15.0),
        (
            k(base_left - second_step.offset),
            k(baseline(&fonts.regular, 15.0, top + 22.0, 22.0)),
        ),
        TextClip {
            left: k(base_left),
            right: k(base_left + second_room),
            fade_left: if second_step.offset > 0.5 {
                k(8.0)
            } else {
                0.0
            },
            fade_right: if second_overflow > MARQUEE_MIN_OVERFLOW
                && second_step.offset < second_overflow - 0.5
            {
                k(8.0)
            } else {
                0.0
            },
        },
        tint,
    );
    let marquee_wait = match (
        marquee_delay(elapsed, title_overflow, MARQUEE_FRAME),
        marquee_delay(elapsed, second_overflow, MARQUEE_FRAME),
    ) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    };

    let middle = WIDTH / 2.0;
    let row = PAD + COVER + 14.0 + PLAY_SIZE / 2.0;
    if let Some(on) = view.shuffle {
        let center = (middle - MODE_STEP, row);
        button(canvas, Spot::Button("shuffle"), center, BUTTON, true);
        let tint = if on { palette.accent } else { palette.muted };
        icons.draw(
            canvas,
            Icon::Shuffle,
            false,
            tint,
            (k(center.0), k(center.1)),
            k(18.0),
        );
        if on {
            circle(
                canvas,
                (k(center.0), k(center.1 + 13.0)),
                k(2.0),
                palette.accent,
            );
        }
    }
    let previous = (middle - SKIP_STEP, row);
    button(
        canvas,
        Spot::Button("previous"),
        previous,
        BUTTON,
        view.can_skip,
    );
    icons.draw(
        canvas,
        Icon::Previous,
        true,
        faded(palette.text, if view.can_skip { 1.0 } else { 0.4 }),
        (k(previous.0), k(previous.1)),
        k(20.0),
    );
    let toggle = (middle, row);
    button(canvas, Spot::Button("toggle"), toggle, PLAY_SIZE, active);
    let grow = if active && hovered(Spot::Button("toggle")) {
        1.06
    } else {
        1.0
    };
    circle(
        canvas,
        (k(toggle.0), k(toggle.1)),
        k(PLAY_SIZE / 2.0 * grow),
        faded(palette.text, if active { 1.0 } else { 0.4 }),
    );
    icons.draw(
        canvas,
        if view.playing {
            Icon::Pause
        } else {
            Icon::Play
        },
        true,
        palette.background,
        (k(toggle.0), k(toggle.1)),
        k(20.0),
    );
    let next = (middle + SKIP_STEP, row);
    button(canvas, Spot::Button("next"), next, BUTTON, view.can_next);
    icons.draw(
        canvas,
        Icon::Next,
        true,
        faded(palette.text, if view.can_next { 1.0 } else { 0.4 }),
        (k(next.0), k(next.1)),
        k(20.0),
    );
    if let Some(mode) = view.repeat.as_deref() {
        let center = (middle + MODE_STEP, row);
        button(canvas, Spot::Button("repeat"), center, BUTTON, true);
        let on = mode != "off";
        let tint = if on { palette.accent } else { palette.muted };
        let icon = if mode == "one" {
            Icon::RepeatOne
        } else {
            Icon::Repeat
        };
        icons.draw(
            canvas,
            icon,
            false,
            tint,
            (k(center.0), k(center.1)),
            k(18.0),
        );
        if on {
            circle(
                canvas,
                (k(center.0), k(center.1 + 13.0)),
                k(2.0),
                palette.accent,
            );
        }
    }

    let seek_row = row + PLAY_SIZE / 2.0 + 12.0 + 10.0;
    let length = player.length();
    let at = player.position();
    centered(
        canvas,
        &fonts.regular,
        &clock(at),
        k(12.0),
        (k(PAD + TIME_WIDTH / 2.0), k(seek_row)),
        palette.muted,
    );
    centered(
        canvas,
        &fonts.regular,
        &clock(length),
        k(12.0),
        (k(WIDTH - PAD - TIME_WIDTH / 2.0), k(seek_row)),
        palette.muted,
    );
    let bar_left = PAD + TIME_WIDTH + 4.0;
    let bar_width = WIDTH - 2.0 * (PAD + TIME_WIDTH + 4.0);
    let seekable = player.seekable();
    let share = if length > 0 {
        (at as f32 / length as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if let Some(rect) = Rect::from_xywh(k(bar_left), k(seek_row - 2.0), k(bar_width), k(4.0)) {
        fill(canvas, rect, k(2.0), faded(palette.muted, 0.35));
    }
    if share > 0.0
        && let Some(rect) =
            Rect::from_xywh(k(bar_left), k(seek_row - 2.0), k(bar_width * share), k(4.0))
    {
        fill(canvas, rect, k(2.0), palette.accent);
    }
    if seekable {
        let knob = (k(bar_left + bar_width * share), k(seek_row));
        circle(canvas, knob, k(7.0), palette.background);
        circle(canvas, knob, k(5.0), palette.accent);
    }
    if let Some(rect) = Rect::from_xywh(
        k(bar_left - 7.0),
        k(seek_row - 10.0),
        k(bar_width + 14.0),
        k(20.0),
    ) {
        spots.push((Spot::Seek, rect, seekable));
    }
    if let Some((vol, since)) = player.volume_hud
        && since.elapsed() < VOLUME_HUD_SHOW
    {
        let hud_w = 152.0;
        let hud_h = 30.0;
        let hud_x = (WIDTH - hud_w) / 2.0;
        let hud_y = row - hud_h / 2.0;
        if let Some(outer) = Rect::from_xywh(
            k(hud_x - 1.0),
            k(hud_y - 1.0),
            k(hud_w + 2.0),
            k(hud_h + 2.0),
        ) {
            fill(
                canvas,
                outer,
                k((hud_h + 2.0) / 2.0),
                faded(palette.text, 0.16),
            );
        }
        if let Some(inner) = Rect::from_xywh(k(hud_x), k(hud_y), k(hud_w), k(hud_h)) {
            fill(canvas, inner, k(hud_h / 2.0), palette.background);
        }
        let percent = (vol.clamp(0.0, 1.0) * 100.0).round() as u8;
        let speaker = if percent == 0 {
            Icon::SpeakerMuted
        } else if percent <= 50 {
            Icon::SpeakerLow
        } else {
            Icon::Speaker
        };
        icons.draw(
            canvas,
            speaker,
            false,
            if percent > 0 {
                palette.accent
            } else {
                palette.muted
            },
            (k(hud_x + 20.0), k(row)),
            k(16.0),
        );
        let track_x = hud_x + 36.0;
        let track_w = 56.0;
        if let Some(rect) = Rect::from_xywh(k(track_x), k(row - 2.0), k(track_w), k(4.0)) {
            fill(canvas, rect, k(2.0), faded(palette.muted, 0.3));
        }
        let vol_fill = (vol.clamp(0.0, 1.0) as f32) * track_w;
        if vol_fill > 0.0
            && let Some(rect) = Rect::from_xywh(k(track_x), k(row - 2.0), k(vol_fill), k(4.0))
        {
            fill(canvas, rect, k(2.0), palette.accent);
        }
        let pct_text = format!("{percent}%");
        centered(
            canvas,
            &fonts.bold,
            &pct_text,
            k(12.0),
            (k(hud_x + hud_w - 28.0), k(row)),
            palette.text,
        );
    }
    (spots, marquee_wait)
}
