use crate::api::RadioSeed;
use crate::app::{App, Message};
use crate::drag_list::drag_list;
use crate::icons::{self, Icon};
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill};

impl App {
    pub(super) fn view_queue(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();
        let current_idx = self.snapshot.as_ref().map(|_| self.queue_position);

        let mut header = row![text("Queue").size(22).font(theme::BOLD_FONT).width(Fill)]
            .spacing(10)
            .align_y(Alignment::Center);

        if let Some(seed) = &self.radio.active {
            header = header
                .push(
                    container(text(format!("Radio · {}", seed.label())).size(12))
                        .padding([4, 10])
                        .style(theme::pill),
                )
                .push(
                    button(text("Stop radio").size(12))
                        .style(theme::subtle_button)
                        .padding([6, 12])
                        .on_press(Message::StopRadio),
                );
        } else if let Some(snapshot) = &self.snapshot {
            let track = &snapshot.track;
            let seed = RadioSeed::Track {
                track_id: track.track_id.clone(),
                artist: track.artist.clone(),
                title: Some(track.title.clone()),
            };
            let label = if self.radio.starting {
                "Starting radio..."
            } else {
                "Start radio"
            };
            let mut radio_btn = button(
                row![
                    icons::icon(Icon::Radio, 14.0, theme.palette().text),
                    text(label).size(12),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .style(theme::subtle_button)
            .padding([6, 12]);
            if !self.radio.starting {
                radio_btn = radio_btn.on_press(Message::StartRadio(seed));
            }
            header = header.push(radio_btn);
        }

        if !self.queue_tracks.is_empty() {
            header = header.push(
                button(text("Clear queue").size(12))
                    .style(theme::subtle_button)
                    .padding([6, 12])
                    .on_press(Message::ClearQueue),
            );
        }

        let body: Element<'_, Message> = if self.queue_tracks.is_empty() {
            container(
                text("Nothing is queued yet. Play a song, album, or shuffle your library.")
                    .size(14)
                    .color(muted),
            )
            .into()
        } else {
            let mut rows = Vec::with_capacity(self.queue_tracks.len());
            for (i, track) in self.queue_tracks.iter().enumerate() {
                let is_current = current_idx == Some(i);
                let mut controls = row![].spacing(4).align_y(Alignment::Center);
                if i > 0 {
                    controls = controls.push(
                        button(text("↑").size(12))
                            .style(theme::ghost_button)
                            .on_press(Message::QueueMove(i, i - 1)),
                    );
                }
                if i + 1 < self.queue_tracks.len() {
                    controls = controls.push(
                        button(text("↓").size(12))
                            .style(theme::ghost_button)
                            .on_press(Message::QueueMove(i, i + 1)),
                    );
                }
                if !is_current {
                    controls = controls.push(
                        button(icons::icon(Icon::Close, 14.0, muted))
                            .style(theme::icon_button)
                            .padding([5, 6])
                            .on_press(Message::QueueRemove(i)),
                    );
                }

                let q_title_label = text(&track.title).size(14).color(if is_current {
                    theme.palette().primary
                } else {
                    theme.palette().text
                });
                let q_title_btn = button(if is_current {
                    q_title_label.font(theme::BOLD_FONT)
                } else {
                    q_title_label
                })
                .style(theme::link_button)
                .padding(0)
                .on_press(Message::OpenSong(track.clone()));

                let mut row_items = row![].spacing(10).align_y(Alignment::Center);
                if self.queue_tracks.len() >= 2 {
                    row_items = row_items
                        .push(container(icons::icon(Icon::Grip, 14.0, muted)).padding([0, 4]));
                }
                row_items = row_items
                    .push(self.cover_thumb(track.cover.as_deref(), 40.0))
                    .push(
                        column![
                            q_title_btn,
                            button(text(&track.artist).size(12))
                                .style(theme::link_button)
                                .padding(0)
                                .on_press(Message::OpenArtist {
                                    name: track.artist.clone(),
                                    cover: track.cover.clone(),
                                }),
                        ]
                        .spacing(2)
                        .width(Fill),
                    )
                    .push(
                        button(if is_current {
                            text("Playing").size(12).color(accent).into()
                        } else {
                            icons::icon(Icon::Play, 13.0, theme.palette().text)
                        })
                        .style(theme::icon_button)
                        .padding([6, 8])
                        .on_press(Message::QueueJump(i)),
                    )
                    .push(controls);

                rows.push(
                    container(row_items)
                        .width(Fill)
                        .padding([8, 10])
                        .style(theme::song_row(is_current))
                        .into(),
                );
            }

            smooth_scroll(
                scrollable(drag_list(rows, 8.0, accent, Message::QueueMove))
                    .direction(scrollable::Direction::Vertical(
                        scrollable::Scrollbar::default().spacing(10),
                    ))
                    .height(Fill),
            )
        };

        column![header, body].spacing(14).height(Fill).into()
    }
}
