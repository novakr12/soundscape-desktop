use crate::api::{self, ApiError, LibraryItem, LibraryPage, PlaylistSummary};
use crate::app::{App, Message, Screen};
use crate::icons::{self, Icon};
use crate::motion;
use crate::one_line::one_line;
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::widget::{
    Column, button, column, container, opaque, row, scrollable, space, stack, text, text_input,
};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::native::Track;
use std::sync::Arc;

const MAX_PLAYLIST_NAME_LEN: usize = 100;
const NOTICE_TICKS: u8 = 16;

pub(super) fn playlist_id_from_node(node: &str) -> Option<&str> {
    node.strip_prefix("playlist:")
        .filter(|id| !id.is_empty() && !id.contains(':'))
}

impl App {
    pub(super) fn fetch_sidebar_libraries(&self) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        Task::perform(
            async move { api::fetch_library(&server_url, &tok, "libraries").await },
            Message::SidebarLibrariesLoaded,
        )
    }

    pub(super) fn set_playlist_notice(&mut self, message: impl Into<String>) {
        self.playlists.notice = Some(message.into());
        self.playlists.notice_ticks = NOTICE_TICKS;
    }

    pub(super) fn on_sidebar_libraries_loaded(
        &mut self,
        result: Result<LibraryPage, ApiError>,
    ) -> Task<Message> {
        match result {
            Ok(page) => {
                self.signed_out = false;
                self.nav.sidebar_libraries = super::library::playlist_entries(&page);
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
            }
        }
        Task::none()
    }

    pub(super) fn on_create_playlist(&mut self) -> Task<Message> {
        let name: String = self
            .playlists
            .new_name
            .trim()
            .chars()
            .take(MAX_PLAYLIST_NAME_LEN)
            .collect();
        if name.is_empty() || self.playlists.creating {
            return Task::none();
        }
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.playlists.creating = true;
        let sent_name = name.clone();
        Task::perform(
            async move { api::create_playlist(&server_url, &tok, &sent_name).await },
            move |result| Message::PlaylistCreated {
                name: name.clone(),
                result,
            },
        )
    }

    pub(super) fn on_playlist_created(
        &mut self,
        name: String,
        result: Result<Option<String>, ApiError>,
    ) -> Task<Message> {
        self.playlists.creating = false;
        match result {
            Ok(created_id) => {
                self.playlists.new_name.clear();
                self.set_playlist_notice(format!("Created playlist \"{name}\""));
                let mut tasks = vec![self.fetch_sidebar_playlists()];
                if let Some(id) = created_id {
                    tasks.push(self.update(Message::LoadNode(format!("playlist:{id}"))));
                } else if self.nav.current_node == "playlists" {
                    tasks.push(self.fetch_node("playlists".into()));
                }
                Task::batch(tasks)
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.set_playlist_notice(err.message());
                Task::none()
            }
        }
    }

    pub(super) fn on_open_playlist_picker(&mut self, track: Track) -> Task<Message> {
        self.playlists.picker_track = Some(track);
        self.playlists.picker_playlists.clear();
        self.playlists.picker_new_name.clear();
        self.playlists.picker_error = None;
        self.playlists.picker_busy = false;
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            self.playlists.picker_loading = false;
            self.playlists.picker_error = Some("Connect to Soundscape first.".into());
            return Task::none();
        };
        self.playlists.picker_loading = true;
        Task::perform(
            async move { api::fetch_playlist_summaries(&server_url, &tok).await },
            Message::PlaylistPickerLoaded,
        )
    }

    pub(super) fn close_playlist_picker(&mut self) {
        self.playlists.picker_track = None;
        self.playlists.picker_playlists.clear();
        self.playlists.picker_new_name.clear();
        self.playlists.picker_loading = false;
        self.playlists.picker_busy = false;
        self.playlists.picker_error = None;
    }

    pub(super) fn on_playlist_picker_loaded(
        &mut self,
        result: Result<Vec<PlaylistSummary>, ApiError>,
    ) -> Task<Message> {
        self.playlists.picker_loading = false;
        match result {
            Ok(list) => {
                self.signed_out = false;
                self.playlists.picker_playlists = list;
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.playlists.picker_error = Some(err.message().to_string());
            }
        }
        Task::none()
    }

    pub(super) fn on_add_track_to_playlist(
        &mut self,
        playlist_id: String,
        playlist_name: String,
    ) -> Task<Message> {
        let Some(track) = self.playlists.picker_track.clone() else {
            return Task::none();
        };
        if self.playlists.picker_busy {
            return Task::none();
        }
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.playlists.picker_busy = true;
        self.playlists.picker_error = None;
        let target_id = playlist_id.clone();
        Task::perform(
            async move {
                api::add_song_to_playlist(&server_url, &tok, &target_id, &track)
                    .await
                    .map(|()| Some(playlist_id))
            },
            move |result| Message::PlaylistTrackAdded {
                playlist_name: playlist_name.clone(),
                result,
            },
        )
    }

    pub(super) fn on_create_playlist_with_track(&mut self) -> Task<Message> {
        let Some(track) = self.playlists.picker_track.clone() else {
            return Task::none();
        };
        let name: String = self
            .playlists
            .picker_new_name
            .trim()
            .chars()
            .take(MAX_PLAYLIST_NAME_LEN)
            .collect();
        if name.is_empty() || self.playlists.picker_busy {
            return Task::none();
        }
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.playlists.picker_busy = true;
        self.playlists.picker_error = None;
        let sent_name = name.clone();
        Task::perform(
            async move { api::create_playlist_with_song(&server_url, &tok, &sent_name, &track).await },
            move |result| Message::PlaylistTrackAdded {
                playlist_name: name.clone(),
                result,
            },
        )
    }

    pub(super) fn on_playlist_track_added(
        &mut self,
        playlist_name: String,
        result: Result<Option<String>, ApiError>,
    ) -> Task<Message> {
        let picker_waiting = std::mem::take(&mut self.playlists.picker_busy);
        match result {
            Ok(playlist_id) => {
                if picker_waiting {
                    self.close_playlist_picker();
                }
                self.set_playlist_notice(format!("Added to {playlist_name}"));
                self.refresh_after_playlist_mutation(playlist_id.as_deref())
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                if picker_waiting {
                    self.playlists.picker_error = Some(err.message().to_string());
                } else {
                    self.set_playlist_notice(err.message());
                }
                Task::none()
            }
        }
    }

    pub(super) fn on_add_song_direct_to_playlist(
        &mut self,
        playlist_id: String,
        playlist_name: String,
        track: Track,
    ) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        let target_id = playlist_id.clone();
        Task::perform(
            async move {
                api::add_song_to_playlist(&server_url, &tok, &target_id, &track)
                    .await
                    .map(|()| Some(playlist_id))
            },
            move |result| Message::PlaylistTrackAdded {
                playlist_name: playlist_name.clone(),
                result,
            },
        )
    }

    pub(super) fn on_remove_track_from_playlist(
        &mut self,
        playlist_id: String,
        song_index: usize,
        song_id: Option<String>,
    ) -> Task<Message> {
        if self.playlists.removing || self.nav.page_loading {
            return Task::none();
        }
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.playlists.removing = true;
        Task::perform(
            async move {
                api::remove_song_from_playlist(
                    &server_url,
                    &tok,
                    &playlist_id,
                    song_index,
                    song_id.as_deref(),
                )
                .await
            },
            Message::PlaylistTrackRemoved,
        )
    }

    pub(super) fn on_playlist_track_removed(
        &mut self,
        result: Result<(), ApiError>,
    ) -> Task<Message> {
        self.playlists.removing = false;
        let changed = matches!(result, Ok(()) | Err(ApiError::Conflict(_)));
        match result {
            Ok(()) => self.set_playlist_notice("Removed from playlist"),
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.set_playlist_notice(err.message());
            }
        }
        if !changed {
            return Task::none();
        }
        let active_id = playlist_id_from_node(&self.nav.current_node).map(str::to_string);
        self.refresh_after_playlist_mutation(active_id.as_deref())
    }

    pub(super) fn on_playlist_add_query_changed(&mut self, query: String) -> Task<Message> {
        self.playlists.add_query = query;
        self.playlists.add_gen = self.playlists.add_gen.wrapping_add(1);
        let trimmed = self.playlists.add_query.trim().to_string();
        if trimmed.is_empty() {
            self.playlists.add_loading = false;
            self.playlists.add_results.clear();
            return Task::none();
        }
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.playlists.add_loading = true;
        let generation = self.playlists.add_gen;
        Task::perform(
            async move { api::search_library(&server_url, &tok, &trimmed).await },
            move |result| Message::PlaylistAddSearchLoaded { generation, result },
        )
    }

    pub(super) fn on_playlist_add_search_loaded(
        &mut self,
        generation: u64,
        result: Result<LibraryPage, ApiError>,
    ) -> Task<Message> {
        if generation != self.playlists.add_gen {
            return Task::none();
        }
        self.playlists.add_loading = false;
        match result {
            Ok(page) => {
                self.signed_out = false;
                self.playlists.add_results = page
                    .items
                    .into_iter()
                    .filter_map(|item| match item {
                        LibraryItem::Song { track } => Some(track.into_native()),
                        LibraryItem::Folder { .. } => None,
                    })
                    .collect();
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.playlists.add_results.clear();
            }
        }
        Task::none()
    }

    fn refresh_after_playlist_mutation(&mut self, affected_id: Option<&str>) -> Task<Message> {
        let mut tasks = vec![self.fetch_sidebar_playlists()];
        let viewing_playlists = self.nav.current_node == "playlists";
        let viewing_target =
            affected_id.is_some_and(|id| playlist_id_from_node(&self.nav.current_node) == Some(id));
        if viewing_playlists || viewing_target {
            if matches!(&self.nav.screen, Screen::Library(node) if node == &self.nav.current_node) {
                tasks.push(self.fetch_node(self.nav.current_node.clone()));
            } else {
                self.nav.page = None;
                self.nav.page_songs = Arc::from([]);
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn view_playlist_create_bar(&self) -> Element<'_, Message> {
        let can_submit = !self.playlists.creating && !self.playlists.new_name.trim().is_empty();
        let mut submit_btn = button(
            text(if self.playlists.creating {
                "Creating..."
            } else {
                "Create playlist"
            })
            .size(13),
        )
        .style(theme::subtle_button)
        .padding([7, 14]);
        if can_submit {
            submit_btn = submit_btn.on_press(Message::CreatePlaylist);
        }

        let input = text_input("New playlist name", &self.playlists.new_name)
            .on_input(Message::PlaylistNewNameChanged)
            .on_submit(Message::CreatePlaylist)
            .style(theme::search_input)
            .size(13)
            .padding([7, 10])
            .width(Fill);

        container(
            row![input, submit_btn]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .padding([10, 12])
        .style(theme::card)
        .into()
    }

    pub(super) fn view_playlist_add_panel<'a>(
        &'a self,
        playlist_id: &'a str,
        playlist_name: &'a str,
    ) -> Element<'a, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let search_input = text_input(
            "Search songs in Navidrome to add...",
            &self.playlists.add_query,
        )
        .on_input(Message::PlaylistAddQueryChanged)
        .style(theme::search_input)
        .size(13)
        .padding([8, 10])
        .width(Fill);

        let mut col = Column::new().spacing(8).push(search_input);
        if self.playlists.add_loading {
            col = col.push(text("Searching Navidrome...").size(12).color(muted));
        } else if !self.playlists.add_query.trim().is_empty()
            && self.playlists.add_results.is_empty()
        {
            col = col.push(
                text("No matching songs in Navidrome.")
                    .size(12)
                    .color(muted),
            );
        } else {
            for track in self.playlists.add_results.iter().take(12) {
                let meta = column![
                    one_line(track.title.clone()).size(13),
                    one_line(track.artist.clone()).size(11).color(muted),
                ]
                .spacing(1)
                .width(Fill);
                let result_row = row![
                    self.cover_thumb(track.cover.as_deref(), 34.0),
                    meta,
                    button(text("+ Add").size(12))
                        .style(theme::subtle_button)
                        .padding([5, 10])
                        .on_press(Message::AddSongDirectToPlaylist {
                            playlist_id: playlist_id.to_string(),
                            playlist_name: playlist_name.to_string(),
                            track: track.clone(),
                        }),
                ]
                .spacing(10)
                .align_y(Alignment::Center);
                col = col.push(result_row);
            }
        }
        container(col).padding(12).style(theme::card).into()
    }

    pub(super) fn view_playlist_picker_modal(&self) -> Element<'_, Message> {
        let Some(track) = &self.playlists.picker_track else {
            return space().into();
        };
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let fg = theme.palette().text;
        let dialog_width = (self.window.width - 32.0).clamp(320.0, 440.0);
        let top_pad = (self.window.height * 0.14).clamp(32.0, 110.0);

        let head = row![
            column![
                text("Add to playlist")
                    .size(16)
                    .font(theme::BOLD_FONT)
                    .color(fg),
                one_line(format!("{} · {}", track.title, track.artist))
                    .size(12)
                    .color(muted),
            ]
            .spacing(2)
            .width(Fill),
            button(icons::icon(Icon::Close, 15.0, muted))
                .style(theme::icon_button)
                .padding([5, 6])
                .on_press(Message::ClosePlaylistPicker),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let head_box = container(head).padding([12, 14]).width(Fill);
        let head_rule = container(space().height(1))
            .width(Fill)
            .style(theme::hairline);

        let mut list = Column::new().spacing(4).width(Fill);
        if let Some(error) = &self.playlists.picker_error {
            list = list.push(text(error).size(12).color(theme.palette().danger));
        }
        if self.playlists.picker_loading {
            list = list.push(text("Loading playlists...").size(13).color(muted));
        } else if self.playlists.picker_playlists.is_empty()
            && self.playlists.picker_error.is_none()
        {
            list = list.push(
                text("No playlists yet. Create one below.")
                    .size(13)
                    .color(muted),
            );
        } else {
            for pl in &self.playlists.picker_playlists {
                let count_label = if pl.song_count == 1 {
                    "1 song".to_string()
                } else {
                    format!("{} songs", pl.song_count)
                };
                let mut btn = button(
                    row![
                        one_line(pl.name.clone()).size(13).width(Fill),
                        text(count_label).size(11).color(muted),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .width(Fill)
                .padding([8, 10])
                .style(theme::ghost_button);
                if !self.playlists.picker_busy {
                    btn = btn.on_press(Message::AddTrackToPlaylist {
                        playlist_id: pl.id.clone(),
                        playlist_name: pl.name.clone(),
                    });
                }
                list = list.push(btn);
            }
        }

        let list_box = container(smooth_scroll(
            scrollable(list)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::default().spacing(6),
                ))
                .height(iced::Length::Shrink),
        ))
        .width(Fill)
        .max_height(240.0)
        .padding([8, 10]);

        let footer_rule = container(space().height(1))
            .width(Fill)
            .style(theme::hairline);
        let can_create =
            !self.playlists.picker_busy && !self.playlists.picker_new_name.trim().is_empty();
        let mut create_btn = button(
            text(if self.playlists.picker_busy {
                "Saving..."
            } else {
                "Create & add"
            })
            .size(12),
        )
        .style(theme::play_pill)
        .padding([7, 12]);
        if can_create {
            create_btn = create_btn.on_press(Message::CreatePlaylistWithTrack);
        }
        let new_input = text_input("New playlist name", &self.playlists.picker_new_name)
            .on_input(Message::PlaylistPickerNewNameChanged)
            .on_submit(Message::CreatePlaylistWithTrack)
            .style(theme::search_input)
            .size(13)
            .padding([7, 10])
            .width(Fill);
        let footer = container(
            row![new_input, create_btn]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .padding([10, 12])
        .width(Fill);

        let dialog = opaque(
            container(column![head_box, head_rule, list_box, footer_rule, footer].width(Fill))
                .width(dialog_width)
                .style(theme::finder_dialog),
        );

        let backdrop = button(space().width(Fill).height(Fill))
            .width(Fill)
            .height(Fill)
            .padding(0)
            .style(|_, _| button::Style::default())
            .on_press(Message::ClosePlaylistPicker);

        let centered = container(dialog)
            .width(Fill)
            .height(Fill)
            .padding(iced::Padding {
                top: top_pad,
                right: 16.0,
                bottom: 16.0,
                left: 16.0,
            })
            .center_x(Fill);

        motion::modal(stack![backdrop, centered].width(Fill).height(Fill)).into()
    }
}

#[cfg(test)]
mod tests {
    use super::playlist_id_from_node;

    #[test]
    fn extracts_playlist_id_only_for_valid_playlist_nodes() {
        assert_eq!(playlist_id_from_node("playlist:pl-1"), Some("pl-1"));
        assert_eq!(playlist_id_from_node("playlist:"), None);
        assert_eq!(playlist_id_from_node("playlist:a:b"), None);
        assert_eq!(playlist_id_from_node("library:2"), None);
        assert_eq!(playlist_id_from_node("playlists"), None);
    }
}
