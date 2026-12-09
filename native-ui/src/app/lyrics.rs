use crate::api::{self, LyricsState};
use crate::app::{App, Message};
use crate::icons::{self, Icon};
use crate::smooth_scroll::smooth_scroll_with_wheel;
use crate::theme;
use iced::widget::{
    Column, button, column, container, opaque, operation, row, scrollable, space, stack, text,
};
use iced::{Alignment, Color, Element, Fill, Task};

const LYRICS_PANEL_WIDTH: f32 = 340.0;
const LYRICS_DOCK_MIN_WIDTH: f32 = 1120.0;
const LYRICS_FLOAT_MAX_HEIGHT: f32 = 512.0;
pub(super) const LYRIC_SCROLL_EPSILON: f32 = 0.002;
const MANUAL_SCROLL_PAUSE: std::time::Duration = std::time::Duration::from_secs(4);

impl App {
    pub(super) fn on_lyric_frame(&mut self, now: std::time::Instant) -> Task<Message> {
        let dt = self.lyrics.last_frame.map_or(1.0 / 60.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32()
        });
        self.lyrics.last_frame = Some(now);
        if self.lyrics_on_screen()
            && (self.lyrics.scroll_current - self.lyrics.scroll_target).abs() > LYRIC_SCROLL_EPSILON
        {
            let alpha = 1.0 - (-dt.clamp(0.001, 0.05) * 12.0).exp();
            let next = self.lyrics.scroll_current
                + (self.lyrics.scroll_target - self.lyrics.scroll_current) * alpha;
            self.lyrics.scroll_current =
                if (self.lyrics.scroll_target - next).abs() <= LYRIC_SCROLL_EPSILON {
                    self.lyrics.last_frame = None;
                    self.lyrics.scroll_target
                } else {
                    next
                };
            return operation::snap_to(
                Self::lyrics_scroll_id(),
                operation::RelativeOffset {
                    x: Some(0.0),
                    y: Some(self.lyrics.scroll_current),
                },
            );
        }
        self.lyrics.last_frame = None;
        Task::none()
    }

    pub(super) fn on_lyrics_user_scrolled(&mut self) {
        self.lyrics.scroll_current = self.lyrics.scroll_target;
        self.lyrics.last_frame = None;
        self.lyrics.user_scroll_until = Some(std::time::Instant::now() + MANUAL_SCROLL_PAUSE);
    }

    pub(super) fn view_main_with_lyrics(&self) -> Element<'_, Message> {
        if !self.lyrics.panel_open {
            return self.view_main();
        }
        if self.window.width >= LYRICS_DOCK_MIN_WIDTH {
            let rule = container(space().width(1))
                .height(Fill)
                .style(theme::hairline);
            return row![
                self.view_main(),
                rule,
                self.view_lyrics_panel().height(Fill)
            ]
            .height(Fill)
            .into();
        }
        let height = (self.window.height * 0.6).min(LYRICS_FLOAT_MAX_HEIGHT);
        let floating = container(opaque(
            self.view_lyrics_panel()
                .height(height)
                .style(theme::finder_dialog),
        ))
        .width(Fill)
        .height(Fill)
        .align_right(Fill)
        .align_bottom(Fill)
        .padding(16);
        stack![self.view_main(), floating]
            .width(Fill)
            .height(Fill)
            .into()
    }

    pub(super) fn view_lyrics_panel(&self) -> iced::widget::Container<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let time = self.snapshot.as_ref().map_or(0.0, |s| s.time.max(0.0));
        let head = row![
            text("Lyrics").size(16).font(theme::BOLD_FONT).width(Fill),
            button(icons::icon(Icon::Close, 14.0, muted))
                .style(theme::icon_button)
                .padding([5, 6])
                .on_press(Message::ToggleLyricsPanel),
        ]
        .align_y(Alignment::Center);
        container(column![head, self.view_lyrics(16.0, time)].spacing(8))
            .padding([12, 14])
            .width(LYRICS_PANEL_WIDTH)
    }

    pub(super) fn view_lyrics(&self, line_size: f32, time: f64) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let note = |message: &'static str| text(message).size(line_size - 4.0).color(muted);
        let mut body = Column::new().spacing(line_size * 0.5);
        let mut source = None;
        match &self.lyrics.state {
            LyricsState::Idle | LyricsState::Loading => {
                body = body.push(note("Looking for lyrics…"))
            }
            LyricsState::Empty => body = body.push(note("No lyrics found for this song.")),
            LyricsState::Unavailable => {
                body = body.push(note(
                    "Rebuild the Soundscape web server so /api/lyrics accepts API tokens.",
                ));
            }
            LyricsState::Found(lyrics) if lyrics.instrumental => {
                source = lyrics_source_label(&lyrics.source);
                body = body.push(note("Instrumental"));
            }
            LyricsState::Found(lyrics) => {
                source = lyrics_source_label(&lyrics.source);
                let active = lyrics
                    .synced
                    .then(|| api::active_lyric_index(&lyrics.lines, time))
                    .flatten();
                for (i, line) in lyrics.lines.iter().enumerate() {
                    if line.text.trim().is_empty() {
                        body = body.push(space().height(line_size * 0.5));
                        continue;
                    }
                    let is_active = active == Some(i);
                    let color = if is_active {
                        self.accent_color()
                    } else if !lyrics.synced {
                        theme.palette().text
                    } else if active.is_some_and(|at| i < at) {
                        Color { a: 0.42, ..muted }
                    } else {
                        muted
                    };
                    let size = if lyrics.synced {
                        line_size
                    } else {
                        line_size - 2.0
                    };
                    let mut label = text(&line.text).size(size).color(color);
                    if is_active {
                        label = label.font(theme::BOLD_FONT);
                    }
                    body = body.push(match line.at {
                        Some(at) => Element::from(
                            button(label)
                                .width(Fill)
                                .padding([6, 10])
                                .style(theme::lyric_row_button)
                                .on_press(Message::SeekTo(at)),
                        ),
                        None => container(label).padding([2, 10]).into(),
                    });
                }
            }
        }
        if let Some(label) = source {
            body = body
                .push(space().height(line_size * 0.5))
                .push(text(label).size(12).color(muted));
        }
        smooth_scroll_with_wheel(
            scrollable(body)
                .id(Self::lyrics_scroll_id())
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::default().spacing(10),
                ))
                .height(Fill),
            || Message::LyricsUserScrolled,
        )
    }
}

pub fn lyrics_scroll_offset(active_idx: usize, total_lines: usize) -> f32 {
    if total_lines <= 1 {
        return 0.0;
    }
    ((active_idx.saturating_sub(2)) as f32 / (total_lines - 1) as f32).clamp(0.0, 1.0)
}

pub(super) fn lyrics_source_label(source: &str) -> Option<&'static str> {
    match source {
        "navidrome" => Some("From your Navidrome"),
        "lrclib" => Some("From LRCLIB"),
        _ => None,
    }
}
