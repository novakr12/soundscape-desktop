use iced::border;
use iced::theme::Palette;
use iced::widget::{button, container, text_input};
use iced::{Background, Border, Color, Font, Theme, font};

pub const DEFAULT_ACCENT: u32 = 0x1db954;
pub const BOLD_FONT: Font = Font {
    weight: font::Weight::Bold,
    ..Font::DEFAULT
};

pub fn rgb(hex: u32) -> Color {
    Color::from_rgb8(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    )
}

pub fn color_to_hex(color: Color) -> u32 {
    let r = (color.r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let g = (color.g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let b = (color.b.clamp(0.0, 1.0) * 255.0).round() as u32;
    (r << 16) | (g << 8) | b
}

pub fn soundscape_theme_color(dark: bool, accent: Color) -> Theme {
    if dark {
        Theme::custom(
            "Soundscape Dark",
            Palette {
                background: Color::from_rgb8(0x11, 0x11, 0x11),
                text: Color::from_rgb8(0xee, 0xee, 0xee),
                primary: accent,
                success: accent,
                warning: Color::from_rgb8(0xe0, 0xa8, 0x2e),
                danger: Color::from_rgb8(0xff, 0x7b, 0x6b),
            },
        )
    } else {
        Theme::custom(
            "Soundscape Light",
            Palette {
                background: Color::from_rgb8(0xff, 0xff, 0xff),
                text: Color::from_rgb8(0x11, 0x11, 0x11),
                primary: accent,
                success: accent,
                warning: Color::from_rgb8(0xb5, 0x74, 0x12),
                danger: Color::from_rgb8(0xc0, 0x39, 0x2b),
            },
        )
    }
}

pub fn accent_fg(accent: Color) -> Color {
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance =
        0.2126 * linear(accent.r) + 0.7152 * linear(accent.g) + 0.0722 * linear(accent.b);
    if (luminance + 0.05) / 0.05 >= 1.05 / (luminance + 0.05) {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

pub fn surface_color(theme: &Theme) -> Color {
    let p = theme.palette();
    if p.background.r < 0.5 {
        Color::from_rgb8(0x17, 0x17, 0x17)
    } else {
        Color::from_rgb8(0xfa, 0xfa, 0xfa)
    }
}

pub fn muted_color(theme: &Theme) -> Color {
    let p = theme.palette();
    if p.background.r < 0.5 {
        Color::from_rgb8(0x99, 0x99, 0x99)
    } else {
        Color::from_rgb8(0x66, 0x66, 0x66)
    }
}

pub fn border_color(theme: &Theme) -> Color {
    let m = muted_color(theme);
    Color { a: 0.28, ..m }
}

pub fn row_border_color(theme: &Theme) -> Color {
    let m = muted_color(theme);
    Color { a: 0.18, ..m }
}

pub fn sidebar(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(theme.palette().background)),
        ..container::Style::default()
    }
}

pub fn app_nav(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(theme.palette().background)),
        ..container::Style::default()
    }
}

pub fn player_bar(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(theme.palette().background)),
        ..container::Style::default()
    }
}

pub fn hairline(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(border_color(theme))),
        ..container::Style::default()
    }
}

pub fn card(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(surface_color(theme))),
        border: Border {
            color: border_color(theme),
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn active_card(theme: &Theme) -> container::Style {
    let p = theme.palette();
    container::Style {
        background: Some(Background::Color(surface_color(theme))),
        border: Border {
            color: Color {
                a: 0.65,
                ..p.primary
            },
            width: 1.5,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn album_tile(_theme: &Theme) -> container::Style {
    container::Style {
        ..container::Style::default()
    }
}

pub fn song_row(active: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        let p = theme.palette();
        container::Style {
            background: active.then_some(Background::Color(Color {
                a: 0.10,
                ..p.primary
            })),
            border: Border {
                color: if active {
                    Color {
                        a: 0.35,
                        ..p.primary
                    }
                } else {
                    row_border_color(theme)
                },
                width: 1.0,
                radius: 6.0.into(),
            },
            ..container::Style::default()
        }
    }
}

pub fn pill(theme: &Theme) -> container::Style {
    let p = theme.palette();
    container::Style {
        background: Some(Background::Color(Color {
            a: 0.16,
            ..p.primary
        })),
        text_color: Some(p.primary),
        border: border::rounded(999),
        ..container::Style::default()
    }
}

pub fn placeholder_art(theme: &Theme) -> container::Style {
    let m = muted_color(theme);
    container::Style {
        background: Some(Background::Color(Color { a: 0.18, ..m })),
        text_color: Some(m),
        border: border::rounded(4),
        ..container::Style::default()
    }
}

pub fn nav_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let p = theme.palette();
        let m = muted_color(theme);
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if active {
            Some(Background::Color(Color {
                a: 0.16,
                ..p.primary
            }))
        } else if hover {
            Some(Background::Color(Color { a: 0.14, ..m }))
        } else {
            None
        };
        button::Style {
            background: bg,
            text_color: if active { p.primary } else { p.text },
            border: border::rounded(6),
            ..button::Style::default()
        }
    }
}

pub fn ghost_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let m = muted_color(theme);
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: hover.then_some(Background::Color(Color { a: 0.14, ..m })),
        text_color: match status {
            button::Status::Disabled => Color { a: 0.4, ..p.text },
            _ => p.text,
        },
        border: border::rounded(6),
        ..button::Style::default()
    }
}

pub fn subtle_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let m = muted_color(theme);
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let bg_alpha = if hover { 0.26 } else { 0.14 };
    button::Style {
        background: Some(Background::Color(Color { a: bg_alpha, ..m })),
        text_color: match status {
            button::Status::Disabled => Color { a: 0.45, ..p.text },
            _ => p.text,
        },
        border: Border {
            color: Color { a: 0.35, ..m },
            width: 1.0,
            radius: 6.0.into(),
        },
        ..button::Style::default()
    }
}

pub fn play_pill(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let fg = accent_fg(p.primary);
    let bg = match status {
        button::Status::Hovered => Color {
            r: (p.primary.r * 0.92).clamp(0.0, 1.0),
            g: (p.primary.g * 0.92).clamp(0.0, 1.0),
            b: (p.primary.b * 0.92).clamp(0.0, 1.0),
            a: 1.0,
        },
        button::Status::Disabled => Color {
            a: 0.45,
            ..p.primary
        },
        _ => p.primary,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: fg,
        border: border::rounded(999),
        ..button::Style::default()
    }
}

pub fn circle_play(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let alpha = match status {
        button::Status::Hovered | button::Status::Pressed => 0.88,
        button::Status::Disabled => 0.35,
        _ => 1.0,
    };
    button::Style {
        background: Some(Background::Color(Color { a: alpha, ..p.text })),
        text_color: p.background,
        border: border::rounded(999),
        ..button::Style::default()
    }
}

pub fn link_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let m = muted_color(theme);
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: None,
        text_color: if hover { p.text } else { m },
        ..button::Style::default()
    }
}

pub fn icon_button(theme: &Theme, status: button::Status) -> button::Style {
    let p = theme.palette();
    let m = muted_color(theme);
    let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: hover.then_some(Background::Color(Color { a: 0.14, ..m })),
        text_color: match status {
            button::Status::Disabled => Color { a: 0.35, ..m },
            _ if hover => p.text,
            _ => m,
        },
        border: border::rounded(999),
        ..button::Style::default()
    }
}

pub fn lyric_row_button(focus: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    let focus = focus.clamp(0.0, 1.0);
    move |theme, status| {
        let p = theme.palette();
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if focus > 0.005 {
            let alpha = 0.08 * focus + if hover { 0.05 } else { 0.0 };
            Some(Background::Color(Color {
                a: alpha,
                ..p.primary
            }))
        } else if hover {
            Some(Background::Color(Color {
                a: 0.10,
                ..muted_color(theme)
            }))
        } else {
            None
        };
        button::Style {
            background: bg,
            text_color: p.text,
            border: border::rounded(6),
            ..button::Style::default()
        }
    }
}

pub fn search_input(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let p = theme.palette();
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(surface_color(theme)),
        border: Border {
            color: if focused {
                p.primary
            } else {
                border_color(theme)
            },
            width: 1.0,
            radius: 6.0.into(),
        },
        icon: muted_color(theme),
        placeholder: muted_color(theme),
        value: p.text,
        selection: Color {
            a: 0.32,
            ..p.primary
        },
    }
}

pub fn finder_backdrop(_theme: &Theme, _status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.48,
        })),
        border: Border::default(),
        ..button::Style::default()
    }
}

pub fn finder_dialog(theme: &Theme) -> container::Style {
    let p = theme.palette();
    container::Style {
        background: Some(Background::Color(p.background)),
        border: Border {
            color: border_color(theme),
            width: 1.0,
            radius: 12.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn finder_input(theme: &Theme, _status: text_input::Status) -> text_input::Style {
    let p = theme.palette();
    text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 0.0.into(),
        },
        icon: muted_color(theme),
        placeholder: muted_color(theme),
        value: p.text,
        selection: Color {
            a: 0.32,
            ..p.primary
        },
    }
}

pub fn finder_row_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let p = theme.palette();
        let m = muted_color(theme);
        let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let bg = if active {
            Some(Background::Color(Color {
                a: 0.16,
                ..p.primary
            }))
        } else if hover {
            Some(Background::Color(Color { a: 0.09, ..m }))
        } else {
            None
        };
        button::Style {
            background: bg,
            text_color: p.text,
            border: border::rounded(8),
            ..button::Style::default()
        }
    }
}

pub fn finder_page_badge(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(surface_color(theme))),
        border: Border {
            color: border_color(theme),
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_readable_foreground_for_accent() {
        assert_eq!(accent_fg(rgb(DEFAULT_ACCENT)), Color::BLACK);
        assert_eq!(accent_fg(rgb(0xeab308)), Color::BLACK);
        assert_eq!(accent_fg(rgb(0x5b21b6)), Color::WHITE);
    }

    #[test]
    fn converts_colors_back_to_hex() {
        assert_eq!(color_to_hex(rgb(DEFAULT_ACCENT)), DEFAULT_ACCENT);
        assert_eq!(color_to_hex(rgb(0xec4899)), 0xec4899);
    }
}
