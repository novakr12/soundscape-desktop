use iced::widget::canvas::{self, Frame, Geometry, Path, Program, Stroke};
use iced::widget::{canvas as iced_canvas, column, space};
use iced::{Alignment, Color, Element, Point, Rectangle, Renderer, Size, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Previous,
    Next,
    Shuffle,
    Repeat,
    RepeatOne,
    Queue,
    Radio,
    Grip,
    Lyrics,
    Devices,
    SpeakerMute,
    SpeakerLow,
    SpeakerHigh,
    Heart,
    HeartFilled,
    PlayNext,
    QueueAdd,
    PlaylistAdd,
    Expand,
    MiniPlayer,
    Fullscreen,
    ExitFullscreen,
    Close,
    Search,
    ArrowLeft,
    ArrowRight,
    Home,
}

pub fn speaker_icon(muted: bool, volume: f64) -> Icon {
    if muted || volume <= 0.001 {
        Icon::SpeakerMute
    } else if volume <= 0.5 {
        Icon::SpeakerLow
    } else {
        Icon::SpeakerHigh
    }
}

pub fn icon<'a, Message: 'a>(kind: Icon, size: f32, color: Color) -> Element<'a, Message> {
    iced_canvas(IconCanvas { kind, color })
        .width(size)
        .height(size)
        .into()
}

const DOT_SIZE: f32 = 4.0;
const DOT_GAP: f32 = 2.0;

pub fn toggle_icon<'a, Message: 'a>(
    kind: Icon,
    size: f32,
    active: bool,
    active_color: Color,
    inactive_color: Color,
) -> Element<'a, Message> {
    let fg = if active { active_color } else { inactive_color };
    let dot_color = if active {
        active_color
    } else {
        Color::TRANSPARENT
    };
    column![
        space().height(DOT_SIZE),
        icon(kind, size, fg),
        iced_canvas(DotIndicator { color: dot_color })
            .width(DOT_SIZE)
            .height(DOT_SIZE),
    ]
    .spacing(DOT_GAP)
    .align_x(Alignment::Center)
    .into()
}

#[derive(Debug, Clone, Copy)]
struct IconCanvas {
    kind: Icon,
    color: Color,
}

#[derive(Debug, Clone, Copy)]
struct DotIndicator {
    color: Color,
}

impl<Message> Program<Message> for DotIndicator {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color::TRANSPARENT);
        if self.color.a > 0.0 {
            let r = (bounds.width.min(bounds.height) * 0.5).max(1.0);
            frame.fill(
                &Path::circle(Point::new(bounds.width * 0.5, bounds.height * 0.5), r),
                self.color,
            );
        }
        vec![frame.into_geometry()]
    }
}

fn pt(scale: f32, x: f32, y: f32) -> Point {
    Point::new(x * scale, y * scale)
}

fn stroke_style(scale: f32, width: f32, color: Color) -> Stroke<'static> {
    Stroke::default()
        .with_color(color)
        .with_width((width * scale).max(1.1))
        .with_line_cap(canvas::LineCap::Round)
        .with_line_join(canvas::LineJoin::Round)
}

fn draw_heart_path(scale: f32) -> Path {
    Path::new(|b| {
        b.move_to(pt(scale, 12.0, 20.4));
        b.bezier_curve_to(
            pt(scale, 10.6, 19.1),
            pt(scale, 2.0, 12.6),
            pt(scale, 2.0, 7.5),
        );
        b.bezier_curve_to(
            pt(scale, 2.0, 4.4),
            pt(scale, 4.4, 2.0),
            pt(scale, 7.5, 2.0),
        );
        b.bezier_curve_to(
            pt(scale, 9.4, 2.0),
            pt(scale, 11.1, 2.9),
            pt(scale, 12.0, 4.3),
        );
        b.bezier_curve_to(
            pt(scale, 12.9, 2.9),
            pt(scale, 14.6, 2.0),
            pt(scale, 16.5, 2.0),
        );
        b.bezier_curve_to(
            pt(scale, 19.6, 2.0),
            pt(scale, 22.0, 4.4),
            pt(scale, 22.0, 7.5),
        );
        b.bezier_curve_to(
            pt(scale, 22.0, 12.6),
            pt(scale, 13.4, 19.1),
            pt(scale, 12.0, 20.4),
        );
        b.close();
    })
}

impl<Message> Program<Message> for IconCanvas {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), Color::TRANSPARENT);
        let s = bounds.width.min(bounds.height) / 24.0;
        let c = self.color;
        let line = stroke_style(s, 2.0, c);

        match self.kind {
            Icon::Play => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 7.5, 4.8));
                    b.line_to(pt(s, 19.2, 12.0));
                    b.line_to(pt(s, 7.5, 19.2));
                    b.close();
                });
                frame.fill(&p, c);
            }
            Icon::Pause => {
                frame.fill(
                    &Path::rounded_rectangle(
                        pt(s, 6.0, 5.0),
                        Size::new(4.0 * s, 14.0 * s),
                        (1.0 * s).into(),
                    ),
                    c,
                );
                frame.fill(
                    &Path::rounded_rectangle(
                        pt(s, 14.0, 5.0),
                        Size::new(4.0 * s, 14.0 * s),
                        (1.0 * s).into(),
                    ),
                    c,
                );
            }
            Icon::Previous => {
                frame.fill(
                    &Path::rounded_rectangle(
                        pt(s, 5.0, 5.0),
                        Size::new(2.5 * s, 14.0 * s),
                        (1.0 * s).into(),
                    ),
                    c,
                );
                let tri = Path::new(|b| {
                    b.move_to(pt(s, 19.0, 5.8));
                    b.line_to(pt(s, 9.2, 12.0));
                    b.line_to(pt(s, 19.0, 18.2));
                    b.close();
                });
                frame.fill(&tri, c);
            }
            Icon::Next => {
                frame.fill(
                    &Path::rounded_rectangle(
                        pt(s, 16.5, 5.0),
                        Size::new(2.5 * s, 14.0 * s),
                        (1.0 * s).into(),
                    ),
                    c,
                );
                let tri = Path::new(|b| {
                    b.move_to(pt(s, 5.0, 5.8));
                    b.line_to(pt(s, 14.8, 12.0));
                    b.line_to(pt(s, 5.0, 18.2));
                    b.close();
                });
                frame.fill(&tri, c);
            }
            Icon::Shuffle => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 3.0, 7.0));
                    b.line_to(pt(s, 6.5, 7.0));
                    b.bezier_curve_to(pt(s, 10.5, 7.0), pt(s, 13.5, 17.0), pt(s, 17.5, 17.0));
                    b.line_to(pt(s, 20.5, 17.0));

                    b.move_to(pt(s, 3.0, 17.0));
                    b.line_to(pt(s, 6.5, 17.0));
                    b.quadratic_curve_to(pt(s, 8.6, 17.0), pt(s, 10.0, 14.7));

                    b.move_to(pt(s, 14.0, 9.3));
                    b.quadratic_curve_to(pt(s, 15.4, 7.0), pt(s, 17.5, 7.0));
                    b.line_to(pt(s, 20.5, 7.0));

                    b.move_to(pt(s, 18.0, 4.5));
                    b.line_to(pt(s, 20.5, 7.0));
                    b.line_to(pt(s, 18.0, 9.5));

                    b.move_to(pt(s, 18.0, 14.5));
                    b.line_to(pt(s, 20.5, 17.0));
                    b.line_to(pt(s, 18.0, 19.5));
                });
                frame.stroke(&p, line);
            }
            Icon::Repeat | Icon::RepeatOne => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 4.0, 11.0));
                    b.line_to(pt(s, 4.0, 9.5));
                    b.quadratic_curve_to(pt(s, 4.0, 7.0), pt(s, 6.5, 7.0));
                    b.line_to(pt(s, 19.5, 7.0));
                    b.move_to(pt(s, 17.0, 4.5));
                    b.line_to(pt(s, 19.5, 7.0));
                    b.line_to(pt(s, 17.0, 9.5));

                    b.move_to(pt(s, 20.0, 13.0));
                    b.line_to(pt(s, 20.0, 14.5));
                    b.quadratic_curve_to(pt(s, 20.0, 17.0), pt(s, 17.5, 17.0));
                    b.line_to(pt(s, 4.5, 17.0));
                    b.move_to(pt(s, 7.0, 19.5));
                    b.line_to(pt(s, 4.5, 17.0));
                    b.line_to(pt(s, 7.0, 14.5));
                });
                frame.stroke(&p, line);
                if matches!(self.kind, Icon::RepeatOne) {
                    let one = Path::new(|b| {
                        b.move_to(pt(s, 11.1, 10.6));
                        b.line_to(pt(s, 12.4, 9.7));
                        b.line_to(pt(s, 12.4, 14.4));
                    });
                    frame.stroke(&one, stroke_style(s, 1.8, c));
                }
            }
            Icon::Queue => {
                let lines = Path::new(|b| {
                    b.move_to(pt(s, 4.0, 6.0));
                    b.line_to(pt(s, 16.0, 6.0));
                    b.move_to(pt(s, 4.0, 11.0));
                    b.line_to(pt(s, 16.0, 11.0));
                    b.move_to(pt(s, 4.0, 16.0));
                    b.line_to(pt(s, 11.0, 16.0));
                });
                frame.stroke(&lines, line);
                let tri = Path::new(|b| {
                    b.move_to(pt(s, 15.0, 14.2));
                    b.line_to(pt(s, 19.6, 16.8));
                    b.line_to(pt(s, 15.0, 19.4));
                    b.close();
                });
                frame.fill(&tri, c);
            }
            Icon::Radio => {
                frame.fill(&Path::circle(pt(s, 12.0, 12.0), 2.1 * s), c);
                let waves = Path::new(|b| {
                    b.move_to(pt(s, 8.2, 8.2));
                    b.quadratic_curve_to(pt(s, 6.0, 12.0), pt(s, 8.2, 15.8));
                    b.move_to(pt(s, 5.2, 5.6));
                    b.quadratic_curve_to(pt(s, 2.2, 12.0), pt(s, 5.2, 18.4));
                    b.move_to(pt(s, 15.8, 8.2));
                    b.quadratic_curve_to(pt(s, 18.0, 12.0), pt(s, 15.8, 15.8));
                    b.move_to(pt(s, 18.8, 5.6));
                    b.quadratic_curve_to(pt(s, 21.8, 12.0), pt(s, 18.8, 18.4));
                });
                frame.stroke(&waves, stroke_style(s, 1.8, c));
            }
            Icon::Grip => {
                for x in [9.0, 15.0] {
                    for y in [6.5, 12.0, 17.5] {
                        frame.fill(&Path::circle(pt(s, x, y), 1.45 * s), c);
                    }
                }
            }
            Icon::Lyrics => {
                for (x, y, w) in [(3.0, 5.0, 11.0), (3.0, 10.0, 11.0), (3.0, 15.0, 7.0)] {
                    frame.fill(
                        &Path::rounded_rectangle(
                            pt(s, x, y),
                            Size::new(w * s, 2.1 * s),
                            (1.0 * s).into(),
                        ),
                        c,
                    );
                }
                let stem = Path::new(|b| {
                    b.move_to(pt(s, 18.8, 16.0));
                    b.line_to(pt(s, 18.8, 5.5));
                    b.line_to(pt(s, 22.0, 5.5));
                });
                frame.stroke(&stem, stroke_style(s, 2.0, c));
                frame.fill(&Path::circle(pt(s, 17.0, 16.5), 2.5 * s), c);
            }
            Icon::Devices => {
                let frame_path = Path::new(|b| {
                    b.move_to(pt(s, 16.0, 7.0));
                    b.line_to(pt(s, 16.0, 5.2));
                    b.quadratic_curve_to(pt(s, 16.0, 4.2), pt(s, 15.0, 4.2));
                    b.line_to(pt(s, 4.2, 4.2));
                    b.quadratic_curve_to(pt(s, 3.2, 4.2), pt(s, 3.2, 5.2));
                    b.line_to(pt(s, 3.2, 14.5));
                    b.quadratic_curve_to(pt(s, 3.2, 15.5), pt(s, 4.2, 15.5));
                    b.line_to(pt(s, 11.8, 15.5));

                    b.move_to(pt(s, 7.2, 18.8));
                    b.line_to(pt(s, 11.8, 18.8));
                });
                frame.stroke(&frame_path, line);
                let phone = Path::rounded_rectangle(
                    pt(s, 14.6, 9.4),
                    Size::new(6.2 * s, 10.6 * s),
                    (1.2 * s).into(),
                );
                frame.stroke(&phone, stroke_style(s, 1.8, c));
                frame.fill(&Path::circle(pt(s, 17.7, 17.7), 0.9 * s), c);
            }
            Icon::SpeakerMute | Icon::SpeakerLow | Icon::SpeakerHigh => {
                let body = Path::new(|b| {
                    b.move_to(pt(s, 4.0, 9.2));
                    b.line_to(pt(s, 8.2, 9.2));
                    b.line_to(pt(s, 13.0, 5.2));
                    b.line_to(pt(s, 13.0, 18.8));
                    b.line_to(pt(s, 8.2, 14.8));
                    b.line_to(pt(s, 4.0, 14.8));
                    b.close();
                });
                frame.fill(&body, c);
                match self.kind {
                    Icon::SpeakerMute => {
                        let x = Path::new(|b| {
                            b.move_to(pt(s, 16.5, 9.2));
                            b.line_to(pt(s, 21.2, 14.8));
                            b.move_to(pt(s, 21.2, 9.2));
                            b.line_to(pt(s, 16.5, 14.8));
                        });
                        frame.stroke(&x, line);
                    }
                    Icon::SpeakerLow => {
                        let arc = Path::new(|b| {
                            b.move_to(pt(s, 16.2, 9.4));
                            b.quadratic_curve_to(pt(s, 18.4, 12.0), pt(s, 16.2, 14.6));
                        });
                        frame.stroke(&arc, line);
                    }
                    Icon::SpeakerHigh => {
                        let arcs = Path::new(|b| {
                            b.move_to(pt(s, 16.0, 9.4));
                            b.quadratic_curve_to(pt(s, 18.2, 12.0), pt(s, 16.0, 14.6));
                            b.move_to(pt(s, 18.8, 7.0));
                            b.quadratic_curve_to(pt(s, 22.0, 12.0), pt(s, 18.8, 17.0));
                        });
                        frame.stroke(&arcs, line);
                    }
                    _ => {}
                }
            }
            Icon::Heart => {
                frame.stroke(&draw_heart_path(s), line);
            }
            Icon::HeartFilled => {
                let heart = draw_heart_path(s);
                frame.fill(&heart, c);
                frame.stroke(&heart, stroke_style(s, 1.2, c));
            }
            Icon::PlayNext => {
                let lines = Path::new(|b| {
                    b.move_to(pt(s, 4.0, 6.2));
                    b.line_to(pt(s, 13.5, 6.2));
                    b.move_to(pt(s, 4.0, 12.0));
                    b.line_to(pt(s, 20.0, 12.0));
                    b.move_to(pt(s, 4.0, 17.8));
                    b.line_to(pt(s, 20.0, 17.8));
                });
                frame.stroke(&lines, line);
                let tri = Path::new(|b| {
                    b.move_to(pt(s, 16.5, 4.2));
                    b.line_to(pt(s, 20.8, 6.8));
                    b.line_to(pt(s, 16.5, 9.4));
                    b.close();
                });
                frame.fill(&tri, c);
            }
            Icon::QueueAdd => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 4.0, 6.2));
                    b.line_to(pt(s, 16.0, 6.2));
                    b.move_to(pt(s, 4.0, 11.2));
                    b.line_to(pt(s, 16.0, 11.2));
                    b.move_to(pt(s, 4.0, 16.2));
                    b.line_to(pt(s, 11.0, 16.2));
                    b.move_to(pt(s, 17.0, 13.2));
                    b.line_to(pt(s, 17.0, 19.2));
                    b.move_to(pt(s, 14.0, 16.2));
                    b.line_to(pt(s, 20.0, 16.2));
                });
                frame.stroke(&p, line);
            }
            Icon::PlaylistAdd => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 4.0, 6.5));
                    b.line_to(pt(s, 16.5, 6.5));
                    b.move_to(pt(s, 4.0, 11.5));
                    b.line_to(pt(s, 13.0, 11.5));
                    b.move_to(pt(s, 4.0, 16.5));
                    b.line_to(pt(s, 11.5, 16.5));
                    b.move_to(pt(s, 17.5, 12.5));
                    b.line_to(pt(s, 17.5, 19.5));
                    b.move_to(pt(s, 14.0, 16.0));
                    b.line_to(pt(s, 21.0, 16.0));
                });
                frame.stroke(&p, line);
            }
            Icon::Expand => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 15.0, 4.5));
                    b.line_to(pt(s, 19.5, 4.5));
                    b.line_to(pt(s, 19.5, 9.0));
                    b.move_to(pt(s, 19.5, 4.5));
                    b.line_to(pt(s, 14.0, 10.0));

                    b.move_to(pt(s, 9.0, 19.5));
                    b.line_to(pt(s, 4.5, 19.5));
                    b.line_to(pt(s, 4.5, 15.0));
                    b.move_to(pt(s, 4.5, 19.5));
                    b.line_to(pt(s, 10.0, 14.0));
                });
                frame.stroke(&p, line);
            }
            Icon::MiniPlayer => {
                use iced::Size;
                let outer = Path::rounded_rectangle(
                    pt(s, 3.5, 4.5),
                    Size::new(17.0 * s, 15.0 * s),
                    (2.2 * s).into(),
                );
                frame.stroke(&outer, line);
                let inner = Path::rounded_rectangle(
                    pt(s, 12.0, 12.0),
                    Size::new(6.0 * s, 5.0 * s),
                    (1.2 * s).into(),
                );
                frame.fill(&inner, c);
            }
            Icon::Fullscreen => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 4.5, 9.0));
                    b.line_to(pt(s, 4.5, 4.5));
                    b.line_to(pt(s, 9.0, 4.5));
                    b.move_to(pt(s, 19.5, 9.0));
                    b.line_to(pt(s, 19.5, 4.5));
                    b.line_to(pt(s, 15.0, 4.5));
                    b.move_to(pt(s, 4.5, 15.0));
                    b.line_to(pt(s, 4.5, 19.5));
                    b.line_to(pt(s, 9.0, 19.5));
                    b.move_to(pt(s, 19.5, 15.0));
                    b.line_to(pt(s, 19.5, 19.5));
                    b.line_to(pt(s, 15.0, 19.5));
                });
                frame.stroke(&p, line);
            }
            Icon::ExitFullscreen => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 9.0, 4.5));
                    b.line_to(pt(s, 9.0, 9.0));
                    b.line_to(pt(s, 4.5, 9.0));
                    b.move_to(pt(s, 15.0, 4.5));
                    b.line_to(pt(s, 15.0, 9.0));
                    b.line_to(pt(s, 19.5, 9.0));
                    b.move_to(pt(s, 9.0, 19.5));
                    b.line_to(pt(s, 9.0, 15.0));
                    b.line_to(pt(s, 4.5, 15.0));
                    b.move_to(pt(s, 15.0, 19.5));
                    b.line_to(pt(s, 15.0, 15.0));
                    b.line_to(pt(s, 19.5, 15.0));
                });
                frame.stroke(&p, line);
            }
            Icon::Close => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 6.0, 6.0));
                    b.line_to(pt(s, 18.0, 18.0));
                    b.move_to(pt(s, 18.0, 6.0));
                    b.line_to(pt(s, 6.0, 18.0));
                });
                frame.stroke(&p, line);
            }
            Icon::Search => {
                let p = Path::new(|b| {
                    b.circle(pt(s, 10.5, 10.5), 6.2 * s);
                    b.move_to(pt(s, 15.2, 15.2));
                    b.line_to(pt(s, 19.8, 19.8));
                });
                frame.stroke(&p, line);
            }
            Icon::ArrowLeft => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 18.5, 12.0));
                    b.line_to(pt(s, 5.5, 12.0));
                    b.move_to(pt(s, 11.0, 6.5));
                    b.line_to(pt(s, 5.5, 12.0));
                    b.line_to(pt(s, 11.0, 17.5));
                });
                frame.stroke(&p, line);
            }
            Icon::ArrowRight => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 5.5, 12.0));
                    b.line_to(pt(s, 18.5, 12.0));
                    b.move_to(pt(s, 13.0, 6.5));
                    b.line_to(pt(s, 18.5, 12.0));
                    b.line_to(pt(s, 13.0, 17.5));
                });
                frame.stroke(&p, line);
            }
            Icon::Home => {
                let p = Path::new(|b| {
                    b.move_to(pt(s, 3.8, 10.8));
                    b.line_to(pt(s, 12.0, 4.2));
                    b.line_to(pt(s, 20.2, 10.8));
                    b.move_to(pt(s, 6.0, 9.4));
                    b.line_to(pt(s, 6.0, 19.4));
                    b.line_to(pt(s, 18.0, 19.4));
                    b.line_to(pt(s, 18.0, 9.4));
                });
                frame.stroke(&p, line);
            }
        }

        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_speaker_icon_by_mute_and_volume() {
        assert_eq!(speaker_icon(true, 0.8), Icon::SpeakerMute);
        assert_eq!(speaker_icon(false, 0.0), Icon::SpeakerMute);
        assert_eq!(speaker_icon(false, 0.35), Icon::SpeakerLow);
        assert_eq!(speaker_icon(false, 0.8), Icon::SpeakerHigh);
    }
}
