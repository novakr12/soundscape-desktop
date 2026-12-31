use crate::api::{self, ApiError, QueuePlaylistSaved, RadioSeed};
use crate::app::{App, Message};
use crate::drag_list::{drag_list, drag_list_from};
use crate::icons::{self, Icon};
use crate::one_line::one_line;
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use crate::virtual_list::{OVERSCAN_ROWS, VIRTUALIZE_THRESHOLD, VisibleWindow, visible_window};
use iced::widget::{Column, button, column, container, row, scrollable, space, text, text_input};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::native::{self, Command};

impl App {
    pub(super) fn on_queue_move(&mut self, from: usize, to: usize) -> Task<Message> {
        self.sync_player_state();
        native::move_at(
            &mut self.queue_tracks,
            &mut self.queue_position,
            from,
            to,
            None,
            "off",
        );
        self.send_command(Command::MoveAt(from, to));
        self.persist_queue();
        self.schedule_device_report()
    }

    pub(super) fn on_toggle_save_queue_playlist(&mut self) -> Task<Message> {
        self.playlists.queue_save_open = !self.playlists.queue_save_open;
        self.playlists.queue_save_error = None;
        self.playlists.queue_save_notice = None;
        if self.playlists.queue_save_open
            && self.playlists.queue_save_name.trim().is_empty()
            && let Some(seed) = &self.radio.active
        {
            self.playlists.queue_save_name = format!("{} Radio", seed.label());
        }
        Task::none()
    }

    pub(super) fn on_save_queue_playlist_submitted(&mut self) -> Task<Message> {
        let name = self.playlists.queue_save_name.trim().to_string();
        if name.is_empty() || self.queue_tracks.is_empty() || self.playlists.queue_saving {
            return Task::none();
        }
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.playlists.queue_saving = true;
        self.playlists.queue_save_error = None;
        self.playlists.queue_save_notice = None;
        let tracks = self.queue_tracks.clone();
        Task::perform(
            async move { api::save_queue_playlist(&server_url, &tok, &name, &tracks).await },
            Message::QueuePlaylistSavedResult,
        )
    }

    pub(super) fn on_queue_playlist_saved(
        &mut self,
        result: Result<QueuePlaylistSaved, ApiError>,
    ) -> Task<Message> {
        self.playlists.queue_saving = false;
        match result {
            Ok(saved) => {
                self.signed_out = false;
                self.playlists.queue_save_open = false;
                self.playlists.queue_save_name.clear();
                let summary = if saved.missing > 0 {
                    format!(
                        "Saved {} of {} songs to \"{}\" ({} not in Navidrome).",
                        saved.saved, saved.total, saved.name, saved.missing
                    )
                } else {
                    format!(
                        "Saved {} {} to \"{}\".",
                        saved.saved,
                        if saved.saved == 1 { "song" } else { "songs" },
                        saved.name
                    )
                };
                self.playlists.queue_save_notice = Some(summary);
                self.fetch_sidebar_playlists()
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.playlists.queue_save_error = Some(err.message().to_string());
                Task::none()
            }
        }
    }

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
            if self.server.is_some() && self.token.is_some() {
                header = header.push(
                    button(text("Save as playlist").size(12))
                        .style(theme::subtle_button)
                        .padding([6, 12])
                        .on_press(Message::ToggleSaveQueuePlaylist),
                );
            }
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
            let total = self.queue_tracks.len();
            let virtualized = total > VIRTUALIZE_THRESHOLD;
            let win = if virtualized {
                visible_window(
                    total,
                    66.0,
                    0.0,
                    self.queue_scroll,
                    self.window.height,
                    OVERSCAN_ROWS,
                )
            } else {
                VisibleWindow {
                    start: 0,
                    end: total,
                    top_spacer: 0.0,
                    bottom_spacer: 0.0,
                }
            };
            let mut rows = Vec::with_capacity(win.end.saturating_sub(win.start));
            for (offset, track) in self.queue_tracks[win.start..win.end].iter().enumerate() {
                let i = win.start + offset;
                let is_current = current_idx == Some(i);
                let mut controls = row![].spacing(4).align_y(Alignment::Center);
                if i > 0 {
                    controls = controls.push(
                        button(text("↑").size(12))
                            .style(theme::ghost_button)
                            .on_press(Message::QueueMove(i, i - 1)),
                    );
                }
                if i + 1 < total {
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

                let q_title_label = one_line(track.title.clone()).size(14).color(if is_current {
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
                if total >= 2 {
                    row_items = row_items
                        .push(container(icons::icon(Icon::Grip, 14.0, muted)).padding([0, 4]));
                }
                row_items = row_items
                    .push(self.cover_thumb(track.cover.as_deref(), 40.0))
                    .push(
                        column![
                            q_title_btn,
                            button(one_line(track.artist.clone()).size(12))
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
                        .height(58.0)
                        .padding([8, 10])
                        .style(theme::song_row(is_current))
                        .into(),
                );
            }

            let list_content: Element<'_, Message> = if virtualized {
                let mut wrapped = Column::new().spacing(0);
                if win.top_spacer > 0.0 {
                    wrapped = wrapped.push(space().height(win.top_spacer));
                }
                wrapped = wrapped.push(drag_list_from(
                    rows,
                    8.0,
                    accent,
                    win.start,
                    Message::QueueMove,
                ));
                if win.bottom_spacer > 0.0 {
                    wrapped = wrapped.push(space().height(win.bottom_spacer));
                }
                wrapped.into()
            } else {
                drag_list(rows, 8.0, accent, Message::QueueMove)
            };

            smooth_scroll(
                scrollable(list_content)
                    .direction(scrollable::Direction::Vertical(
                        scrollable::Scrollbar::default().spacing(10),
                    ))
                    .on_scroll(|vp| {
                        Message::QueueScrolled(vp.absolute_offset().y, vp.bounds().height)
                    })
                    .height(Fill),
            )
        };

        let mut content = Column::new().spacing(14).height(Fill).push(header);
        if self.playlists.queue_save_open && !self.queue_tracks.is_empty() {
            let can_save =
                !self.playlists.queue_saving && !self.playlists.queue_save_name.trim().is_empty();
            let save_label = if self.playlists.queue_saving {
                "Saving…"
            } else {
                "Save"
            };
            content = content.push(
                container(
                    row![
                        text_input("Playlist name", &self.playlists.queue_save_name)
                            .on_input(Message::QueueSaveNameChanged)
                            .on_submit(Message::SaveQueuePlaylistSubmitted)
                            .style(theme::search_input)
                            .padding([6, 10])
                            .width(Fill),
                        button(text(save_label).size(12))
                            .style(theme::play_pill)
                            .padding([6, 14])
                            .on_press_maybe(
                                can_save.then_some(Message::SaveQueuePlaylistSubmitted)
                            ),
                        button(text("Cancel").size(12))
                            .style(theme::subtle_button)
                            .padding([6, 12])
                            .on_press(Message::ToggleSaveQueuePlaylist),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding(10)
                .style(theme::card),
            );
        }
        if let Some(notice) = &self.playlists.queue_save_notice {
            content = content.push(text(notice).size(12).color(accent));
        }
        if let Some(err) = &self.playlists.queue_save_error {
            content = content.push(text(err).size(12).color(theme.palette().danger));
        }
        content.push(body).into()
    }
}
