use crate::app::{App, Message};
use crate::icons::{self, Icon};
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::widget::{Column, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill};

impl App {
    pub(super) fn view_queue(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let current_id = self.snapshot.as_ref().map(|s| s.track.track_id.as_str());
        let accent = self.accent_color();

        let mut list = Column::new().spacing(8);
        if self.queue_tracks.is_empty() {
            list = list.push(
                text("Nothing is queued yet. Play a song, album, or shuffle your library.")
                    .size(14)
                    .color(muted),
            );
        } else {
            for (i, track) in self.queue_tracks.iter().enumerate() {
                let is_current = current_id == Some(track.track_id.as_str());
                let mut controls = row![].spacing(4);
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
                controls = controls.push(
                    button(icons::icon(Icon::Close, 14.0, muted))
                        .style(theme::icon_button)
                        .padding([5, 6])
                        .on_press(Message::QueueRemove(i)),
                );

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

                list = list.push(
                    container(
                        row![
                            self.cover_thumb(track.cover.as_deref(), 40.0),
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
                            button(if is_current {
                                text("Playing").size(12).color(accent).into()
                            } else {
                                icons::icon(Icon::Play, 13.0, theme.palette().text)
                            })
                            .style(theme::icon_button)
                            .padding([6, 8])
                            .on_press(Message::QueueJump(i)),
                            controls,
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 10])
                    .style(theme::song_row(is_current)),
                );
            }
        }

        column![
            text("Queue").size(22).font(theme::BOLD_FONT),
            smooth_scroll(scrollable(list).height(Fill)),
        ]
        .spacing(14)
        .height(Fill)
        .into()
    }
}
