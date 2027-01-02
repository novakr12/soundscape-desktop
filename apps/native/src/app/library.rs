use crate::api::{self, ApiError, LibraryItem, LibraryPage};
use crate::app::format::{format_time, format_total_duration, grid_columns};
use crate::app::{App, Message, SHUFFLE_NODE};
use crate::covers;
use crate::icons::{self, Icon};
use crate::one_line::one_line;
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use crate::virtual_list::{OVERSCAN_ROWS, VIRTUALIZE_THRESHOLD, visible_window};
use iced::widget::{Column, Row, button, column, container, image, row, scrollable, space, text};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::native::Track;
use std::sync::Arc;

impl App {
    pub(super) fn on_library_loaded(
        &mut self,
        node: String,
        account_gen: u64,
        result: Result<LibraryPage, ApiError>,
    ) -> Task<Message> {
        if self.server.is_none()
            || self.token.is_none()
            || account_gen != self.nav.account_gen
            || self.nav.current_node != node
        {
            return Task::none();
        }
        self.nav.page_loading = false;
        let play_shuffle =
            std::mem::take(&mut self.nav.play_shuffle_when_loaded) && node == SHUFFLE_NODE;
        match result {
            Ok(mut page) => {
                self.signed_out = false;
                if node == "playlists" {
                    self.nav.sidebar_playlists = playlist_entries(&page);
                } else if node == "libraries" {
                    self.nav.sidebar_libraries = playlist_entries(&page);
                }
                if let Some(album_id) = node.strip_prefix("album:") {
                    for item in &mut page.items {
                        if let LibraryItem::Song { track } = item
                            && track.album_id.is_none()
                        {
                            track.album_id = Some(album_id.to_string());
                        }
                    }
                    api::sort_album_items(&mut page.items);
                }
                let tracks = page_songs(&page);
                self.nav.page_songs = Arc::clone(&tracks);
                self.nav.page = Some(page);
                if play_shuffle && !tracks.is_empty() {
                    return Task::batch([
                        self.update(Message::PlayTracks(tracks, 0)),
                        self.fetch_missing_page_covers(),
                    ]);
                }
                return self.fetch_missing_page_covers();
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.nav.page_error = Some(err.message().to_string());
            }
        }
        Task::none()
    }

    pub(super) fn on_sidebar_playlists_loaded(
        &mut self,
        result: Result<LibraryPage, ApiError>,
    ) -> Task<Message> {
        match result {
            Ok(page) => {
                self.signed_out = false;
                self.nav.sidebar_playlists = playlist_entries(&page);
                if self.finder.open {
                    self.rebuild_finder_items();
                }
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
            }
        }
        Task::none()
    }

    pub(super) fn on_cover_loaded(
        &mut self,
        key: String,
        decoded: Option<(u32, u32, Vec<u8>)>,
    ) -> Task<Message> {
        if let Some((w, h, rgba)) = decoded
            && !rgba.is_empty()
        {
            let tint = covers::extract_ambient_tint(&rgba);
            self.covers
                .insert(key, image::Handle::from_rgba(w, h, rgba), tint);
            self.sync_dynamic_accent();
        } else {
            self.covers.mark_failed(&key);
            self.sync_dynamic_accent();
        }
        self.pump_cover_queue()
    }

    pub(super) fn view_library(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let playlist_id = super::playlists::playlist_id_from_node(&self.nav.current_node);
        let is_playlist = playlist_id.is_some();
        let is_folder = self.nav.current_node.starts_with("library:");
        let is_detail = self.nav.current_node.starts_with("album:") || is_playlist || is_folder;
        let is_album_grid = matches!(
            self.nav.current_node.as_str(),
            "albums:added" | "albums:played" | "albums:album"
        );

        let title = self
            .nav
            .page
            .as_ref()
            .map_or("Library", |page| page.title.as_str());

        let mut header = Row::new().spacing(10).align_y(Alignment::Center);
        if is_detail {
            let back_node = if is_playlist {
                "playlists"
            } else if is_folder {
                "libraries"
            } else {
                "albums:added"
            };
            header = header.push(
                button(text("← Back").size(13))
                    .style(theme::ghost_button)
                    .on_press(Message::LoadNode(back_node.into())),
            );
        } else {
            header = header.push(text(title).size(22).width(Fill));
        }
        if is_album_grid
            && !self.nav.page_loading
            && let Some(page) = &self.nav.page
            && !page.items.is_empty()
        {
            let count = page.items.len();
            header = header.push(
                text(format!(
                    "{count} {}",
                    if count == 1 { "album" } else { "albums" }
                ))
                .size(13)
                .color(muted),
            );
        }

        let mut body = Column::new().spacing(10);
        if self.nav.page_loading {
            body = body.push(text("Loading library...").size(14).color(muted));
        } else if let Some(error) = &self.nav.page_error {
            body = body.push(text(error).size(14).color(theme.palette().danger));
            if self.signed_out {
                body = body.push(
                    button(text("Sign in again").size(13))
                        .padding([8, 16])
                        .on_press(Message::SignInAgain),
                );
            } else {
                body = body.push(
                    button(text("Retry").size(13))
                        .style(theme::ghost_button)
                        .padding([8, 14])
                        .on_press(Message::LoadNode(self.nav.current_node.clone())),
                );
            }
        } else if let Some(page) = &self.nav.page {
            if !page.connected {
                body = body.push(
                    text("Connect Navidrome in Soundscape web settings to browse your library.")
                        .size(14)
                        .color(muted),
                );
            } else {
                let song_pool = &self.nav.page_songs;

                if self.nav.current_node == "playlists" {
                    body = body.push(self.view_playlist_create_bar());
                }

                if is_detail && (!song_pool.is_empty() || is_playlist) {
                    let hero_cover = song_pool.iter().find_map(|t| t.cover.as_deref());
                    let total_seconds: f64 = song_pool
                        .iter()
                        .filter_map(|t| t.duration.filter(|d| d.is_finite() && *d > 0.0))
                        .sum();
                    let shared_artist = song_pool.first().and_then(|first| {
                        song_pool
                            .iter()
                            .all(|t| t.artist.eq_ignore_ascii_case(&first.artist))
                            .then(|| first.artist.clone())
                    });
                    let summary = if total_seconds > 0.0 {
                        format!(
                            "{} {} · {}",
                            song_pool.len(),
                            if song_pool.len() == 1 {
                                "song"
                            } else {
                                "songs"
                            },
                            format_total_duration(total_seconds)
                        )
                    } else {
                        format!(
                            "{} {}",
                            song_pool.len(),
                            if song_pool.len() == 1 {
                                "song"
                            } else {
                                "songs"
                            }
                        )
                    };
                    let offline_subtitle = shared_artist.clone();
                    let mut meta_col = column![text(title).size(24)].spacing(4).width(Fill);
                    if let Some(artist) = shared_artist {
                        meta_col = meta_col.push(
                            button(text(artist.clone()).size(14))
                                .style(theme::link_button)
                                .padding(0)
                                .on_press(Message::OpenArtist {
                                    name: artist,
                                    cover: hero_cover.map(str::to_string),
                                }),
                        );
                    }
                    meta_col = meta_col.push(text(summary).size(13).color(muted));
                    let queue_label = if is_playlist {
                        "Queue playlist"
                    } else if is_folder {
                        "Queue folder"
                    } else {
                        "Queue album"
                    };
                    let mut hero_actions = Row::new().spacing(8).align_y(Alignment::Center);
                    if !song_pool.is_empty() {
                        hero_actions = hero_actions
                            .push(
                                button(text("▶ Play").size(13))
                                    .style(theme::play_pill)
                                    .padding([8, 18])
                                    .on_press(Message::PlayTracks(Arc::clone(song_pool), 0)),
                            )
                            .push(
                                button(text("Shuffle").size(13))
                                    .style(theme::subtle_button)
                                    .padding([8, 14])
                                    .on_press(Message::PlayShuffled(Arc::clone(song_pool))),
                            )
                            .push(
                                button(
                                    row![
                                        icons::icon(Icon::QueueAdd, 15.0, theme.palette().text),
                                        text(queue_label).size(13),
                                    ]
                                    .spacing(6)
                                    .align_y(Alignment::Center),
                                )
                                .style(theme::subtle_button)
                                .padding([8, 14])
                                .on_press(Message::EnqueueTracks(Arc::clone(song_pool), false)),
                            );
                    }
                    if is_playlist {
                        hero_actions = hero_actions.push(
                            button(
                                text(if self.playlists.add_open {
                                    "Done adding"
                                } else {
                                    "+ Add songs"
                                })
                                .size(13),
                            )
                            .style(theme::subtle_button)
                            .padding([8, 14])
                            .on_press(Message::TogglePlaylistAddSongs),
                        );
                    }
                    if !song_pool.is_empty()
                        && (is_playlist || self.nav.current_node.starts_with("album:"))
                    {
                        let group_key = if is_playlist {
                            self.nav.current_node.clone()
                        } else {
                            let artist = offline_subtitle
                                .as_deref()
                                .or_else(|| song_pool.first().map(|t| t.artist.as_str()))
                                .unwrap_or("");
                            soundscape_core::native::offline_album_key(song_pool, artist, title)
                        };
                        hero_actions = hero_actions.push(self.offline_action_button(
                            crate::app::offline::OfflineGroupSpec {
                                group_key,
                                kind: if is_playlist {
                                    soundscape_core::native::OfflineGroupKind::Playlist
                                } else {
                                    soundscape_core::native::OfflineGroupKind::Album
                                },
                                title: title.to_string(),
                                subtitle: offline_subtitle,
                                cover: hero_cover.map(str::to_string),
                                tracks: Arc::clone(song_pool),
                            },
                        ));
                    }
                    meta_col = meta_col.push(container(hero_actions).padding([6, 0]));

                    body = body.push(
                        container(
                            row![self.cover_thumb(hero_cover, 128.0), meta_col]
                                .spacing(18)
                                .align_y(Alignment::Center),
                        )
                        .padding(16)
                        .style(theme::card),
                    );
                    if let Some(pid) = playlist_id
                        && self.playlists.add_open
                    {
                        body = body.push(self.view_playlist_add_panel(pid, title));
                    }
                } else if !song_pool.is_empty() {
                    header = header.push(
                        row![
                            button(text("▶ Play").size(13))
                                .style(theme::play_pill)
                                .padding([7, 16])
                                .on_press(Message::PlayTracks(Arc::clone(song_pool), 0)),
                            button(text("Shuffle").size(13))
                                .style(theme::subtle_button)
                                .padding([7, 12])
                                .on_press(Message::PlayShuffled(Arc::clone(song_pool))),
                        ]
                        .spacing(8),
                    );
                }

                if page.items.is_empty() {
                    let empty_msg = if is_playlist {
                        "This playlist has no songs yet. Use + Add songs above."
                    } else if self.nav.current_node == "playlists" {
                        "No playlists in Navidrome yet. Create one above."
                    } else {
                        "Nothing in this view."
                    };
                    body = body.push(text(empty_msg).size(14).color(muted));
                } else if is_album_grid
                    && page
                        .items
                        .iter()
                        .all(|item| matches!(item, LibraryItem::Folder { .. }))
                {
                    let cols = grid_columns(self.window.width);
                    let rows: Vec<&[LibraryItem]> = page.items.chunks(cols).collect();
                    let render_row = |chunk: &[LibraryItem]| {
                        let mut grid_row = Row::new().spacing(12);
                        for item in chunk {
                            if let LibraryItem::Folder {
                                node,
                                title,
                                subtitle,
                                cover,
                                playable,
                            } = item
                            {
                                let cover_btn = button(self.cover_thumb(cover.as_deref(), 148.0))
                                    .style(theme::ghost_button)
                                    .padding(0)
                                    .on_press(Message::LoadNode(node.clone()));
                                let mut card_col =
                                    column![cover_btn, one_line(title.clone()).size(14)]
                                        .spacing(6)
                                        .align_x(Alignment::Start);
                                if let Some(sub) = subtitle {
                                    card_col =
                                        card_col.push(one_line(sub.clone()).size(12).color(muted));
                                }
                                let mut btns = row![
                                    button(text("Open").size(12))
                                        .style(theme::subtle_button)
                                        .padding([4, 9])
                                        .on_press(Message::LoadNode(node.clone())),
                                ]
                                .spacing(6);
                                if *playable {
                                    btns = btns.push(
                                        button(text("Play").size(12))
                                            .style(theme::play_pill)
                                            .padding([4, 11])
                                            .on_press(Message::PlayFolderNode(node.clone())),
                                    );
                                }
                                card_col = card_col.push(btns);
                                grid_row = grid_row.push(
                                    container(card_col)
                                        .width(Fill)
                                        .height(248.0)
                                        .padding(10)
                                        .style(theme::album_tile),
                                );
                            }
                        }
                        for _ in chunk.len()..cols {
                            grid_row = grid_row.push(space::horizontal().width(Fill));
                        }
                        grid_row
                    };
                    if rows.len() > 20 {
                        let win = visible_window(
                            rows.len(),
                            258.0,
                            0.0,
                            self.nav.library_scroll,
                            self.window.height,
                            4,
                        );
                        let mut visible = Column::new().spacing(10).width(Fill);
                        for chunk in &rows[win.start..win.end] {
                            visible = visible.push(render_row(chunk));
                        }
                        let mut wrapped = Column::new().spacing(0).width(Fill);
                        if win.top_spacer > 0.0 {
                            wrapped = wrapped.push(space().height(win.top_spacer));
                        }
                        wrapped = wrapped.push(visible);
                        if win.bottom_spacer > 0.0 {
                            wrapped = wrapped.push(space().height(win.bottom_spacer));
                        }
                        body = body.push(wrapped);
                    } else {
                        for chunk in rows {
                            body = body.push(render_row(chunk));
                        }
                    }
                } else if page.items.len() > VIRTUALIZE_THRESHOLD
                    && page.items.len() == song_pool.len()
                {
                    let header_h = if is_detail { 170.0 } else { 0.0 };
                    let win = visible_window(
                        song_pool.len(),
                        70.0,
                        header_h,
                        self.nav.library_scroll,
                        self.window.height,
                        OVERSCAN_ROWS,
                    );
                    let mut visible = Column::new().spacing(10);
                    for (offset, native) in song_pool[win.start..win.end].iter().enumerate() {
                        let song_idx = win.start + offset;
                        let number = is_detail.then_some(song_idx + 1);
                        visible = visible.push(self.view_track_row_internal(
                            native,
                            number,
                            Some(song_idx),
                            song_pool,
                            playlist_id.map(|pid| (pid, song_idx)),
                        ));
                    }
                    let mut wrapped = Column::new().spacing(0);
                    if win.top_spacer > 0.0 {
                        wrapped = wrapped.push(space().height(win.top_spacer));
                    }
                    wrapped = wrapped.push(visible);
                    if win.bottom_spacer > 0.0 {
                        wrapped = wrapped.push(space().height(win.bottom_spacer));
                    }
                    body = body.push(wrapped);
                } else {
                    let mut song_idx = 0usize;
                    for item in &page.items {
                        match item {
                            LibraryItem::Folder {
                                node,
                                title,
                                subtitle,
                                cover,
                                playable,
                            } => {
                                let mut info = column![text(title).size(14)].spacing(2).width(Fill);
                                if let Some(sub) = subtitle {
                                    info = info.push(text(sub).size(12).color(muted));
                                }
                                let mut actions = row![
                                    self.cover_thumb(cover.as_deref(), 44.0),
                                    info,
                                    button(text("Open").size(12))
                                        .style(theme::subtle_button)
                                        .padding([5, 10])
                                        .on_press(Message::LoadNode(node.clone())),
                                ]
                                .spacing(12)
                                .align_y(Alignment::Center);
                                if *playable {
                                    actions = actions.push(
                                        button(text("Play").size(12))
                                            .style(theme::play_pill)
                                            .padding([5, 12])
                                            .on_press(Message::PlayFolderNode(node.clone())),
                                    );
                                }
                                body = body
                                    .push(container(actions).padding([8, 12]).style(theme::card));
                            }
                            LibraryItem::Song { track } => {
                                let native = song_pool
                                    .get(song_idx)
                                    .cloned()
                                    .unwrap_or_else(|| track.clone().into_native());
                                let number = is_detail.then_some(song_idx + 1);
                                body = body.push(self.view_track_row_internal(
                                    &native,
                                    number,
                                    Some(song_idx),
                                    song_pool,
                                    playlist_id.map(|pid| (pid, song_idx)),
                                ));
                                song_idx += 1;
                            }
                        }
                    }
                }
            }
        }

        let library_content = column![
            header,
            smooth_scroll(
                scrollable(body)
                    .id(Self::library_scroll_id())
                    .on_scroll(|vp| Message::LibraryScrolled(
                        vp.absolute_offset().y,
                        vp.bounds().height
                    ))
                    .height(Fill)
            )
        ]
        .spacing(12)
        .width(Fill)
        .height(Fill);

        let sources = [
            ("Recent", "albums:added"),
            ("Most played", "albums:played"),
            ("All albums", "albums:album"),
            ("Folders", "libraries"),
            ("Playlists", "playlists"),
            ("Shuffle", SHUFFLE_NODE),
        ];

        if self.window.width >= 820.0 {
            let mut sub_nav = Column::new().spacing(3);
            sub_nav =
                sub_nav.push(container(text("LIBRARY").size(11).color(muted)).padding([2, 8]));
            for (label, node) in sources {
                let active = self.nav.current_node == node;
                sub_nav = sub_nav.push(
                    button(text(label).size(13))
                        .width(Fill)
                        .padding([6, 10])
                        .style(theme::nav_button(active))
                        .on_press(Message::LoadNode(node.into())),
                );
            }
            if !self.nav.sidebar_libraries.is_empty() {
                sub_nav = sub_nav.push(space().height(10));
                sub_nav =
                    sub_nav.push(container(text("FOLDERS").size(11).color(muted)).padding([2, 8]));
                for (node, name) in self.nav.sidebar_libraries.iter().take(24) {
                    let active = self.nav.current_node == *node;
                    sub_nav = sub_nav.push(
                        button(one_line(name.clone()).size(13))
                            .width(Fill)
                            .padding([6, 10])
                            .style(theme::nav_button(active))
                            .on_press(Message::LoadNode(node.clone())),
                    );
                }
            }
            if !self.nav.sidebar_playlists.is_empty() {
                sub_nav = sub_nav.push(space().height(10));
                sub_nav = sub_nav
                    .push(container(text("PLAYLISTS").size(11).color(muted)).padding([2, 8]));
                for (node, name) in self.nav.sidebar_playlists.iter().take(24) {
                    let active = self.nav.current_node == *node;
                    sub_nav = sub_nav.push(
                        button(one_line(name.clone()).size(13))
                            .width(Fill)
                            .padding([6, 10])
                            .style(theme::nav_button(active))
                            .on_press(Message::LoadNode(node.clone())),
                    );
                }
            }

            let sub_sidebar = smooth_scroll(scrollable(sub_nav).width(172).height(Fill));
            let divider = container(space().width(1))
                .height(Fill)
                .style(theme::hairline);
            row![sub_sidebar, divider, library_content]
                .spacing(16)
                .height(Fill)
                .into()
        } else {
            let mut source_pills = Row::new().spacing(6).align_y(Alignment::Center);
            for (label, node) in sources {
                let active = self.nav.current_node == node;
                source_pills = source_pills.push(
                    button(text(label).size(12))
                        .padding([5, 10])
                        .style(theme::nav_button(active))
                        .on_press(Message::LoadNode(node.into())),
                );
            }
            let sources_bar = scrollable(source_pills).direction(
                scrollable::Direction::Horizontal(scrollable::Scrollbar::default()),
            );
            column![sources_bar, library_content]
                .spacing(10)
                .height(Fill)
                .into()
        }
    }

    pub(super) fn view_track_row(
        &self,
        track: &Track,
        index: Option<usize>,
        pool: &Arc<[Track]>,
    ) -> Element<'_, Message> {
        self.view_numbered_track_row(track, None, index, pool)
    }

    pub(super) fn view_numbered_track_row(
        &self,
        track: &Track,
        number: Option<usize>,
        index: Option<usize>,
        pool: &Arc<[Track]>,
    ) -> Element<'_, Message> {
        self.view_track_row_internal(track, number, index, pool, None)
    }

    fn view_track_row_internal(
        &self,
        track: &Track,
        number: Option<usize>,
        index: Option<usize>,
        pool: &Arc<[Track]>,
        remove_playlist: Option<(&str, usize)>,
    ) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let playing_this = self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.track.track_id == track.track_id);
        let duration = track.duration.map(format_time).unwrap_or_default();
        let play_idx = index.unwrap_or(0);
        let play_pool: Arc<[Track]> = if index.is_some() {
            Arc::clone(pool)
        } else {
            Arc::from([track.clone()])
        };
        let mut subline = row![
            button(one_line(track.artist.clone()).size(12))
                .style(theme::link_button)
                .padding(0)
                .on_press(Message::OpenArtist {
                    name: track.artist.clone(),
                    cover: track.cover.clone(),
                }),
        ]
        .align_y(Alignment::Center);
        if let Some(album) = &track.album
            && !album.is_empty()
            && number.is_none()
        {
            subline = subline.push(text(" · ").size(12).color(muted)).push(
                button(one_line(album.clone()).size(12))
                    .style(theme::link_button)
                    .padding(0)
                    .on_press(Message::OpenAlbum {
                        artist: track.artist.clone(),
                        title: album.clone(),
                        cover: track.cover.clone(),
                    }),
            );
        }

        let mut track_row = Row::new().spacing(10).align_y(Alignment::Center);
        if let Some(num) = number {
            track_row = track_row.push(
                text(format!("{num}"))
                    .size(13)
                    .color(if playing_this {
                        theme.palette().primary
                    } else {
                        muted
                    })
                    .width(24),
            );
        }
        let title_label = one_line(track.title.clone())
            .size(14)
            .color(if playing_this {
                theme.palette().primary
            } else {
                theme.palette().text
            });
        let title_btn = button(if playing_this {
            title_label.font(theme::BOLD_FONT)
        } else {
            title_label
        })
        .style(theme::link_button)
        .padding(0)
        .on_press(Message::OpenSong(track.clone()));

        track_row = track_row
            .push(self.cover_thumb(track.cover.as_deref(), 42.0))
            .push(column![title_btn, subline].spacing(2).width(Fill))
            .push(text(duration).size(12).color(muted))
            .push(
                button(icons::icon(
                    Icon::Play,
                    13.0,
                    if playing_this {
                        theme::accent_fg(theme.palette().primary)
                    } else {
                        theme.palette().text
                    },
                ))
                .style(if playing_this {
                    theme::play_pill
                } else {
                    theme::subtle_button
                })
                .padding([6, 10])
                .on_press(Message::PlayTracks(play_pool, play_idx)),
            )
            .push(
                button(icons::icon(Icon::PlayNext, 16.0, muted))
                    .style(theme::icon_button)
                    .padding([6, 7])
                    .on_press(Message::EnqueueTrack(track.clone(), true)),
            )
            .push(
                button(icons::icon(Icon::QueueAdd, 16.0, muted))
                    .style(theme::icon_button)
                    .padding([6, 7])
                    .on_press(Message::EnqueueTrack(track.clone(), false)),
            )
            .push(
                button(icons::icon(Icon::PlaylistAdd, 16.0, muted))
                    .style(theme::icon_button)
                    .padding([6, 7])
                    .on_press(Message::OpenPlaylistPicker(track.clone())),
            );
        if let Some((pid, song_index)) = remove_playlist {
            track_row = track_row.push(
                button(icons::icon(Icon::Close, 14.0, muted))
                    .style(theme::icon_button)
                    .padding([6, 7])
                    .on_press_maybe((!self.playlists.removing).then(|| {
                        Message::RemoveTrackFromPlaylist {
                            playlist_id: pid.to_string(),
                            song_index,
                            song_id: track.song_id.clone(),
                        }
                    })),
            );
        }

        container(track_row)
            .height(60.0)
            .padding([9, 10])
            .style(theme::song_row(playing_this))
            .into()
    }
}

pub(super) fn page_songs(page: &LibraryPage) -> Arc<[Track]> {
    page.items
        .iter()
        .filter_map(|item| match item {
            LibraryItem::Song { track } => Some(track.clone().into_native()),
            LibraryItem::Folder { .. } => None,
        })
        .collect()
}

pub(super) fn playlist_entries(page: &LibraryPage) -> Vec<(String, String)> {
    page.items
        .iter()
        .filter_map(|item| match item {
            LibraryItem::Folder { node, title, .. } => Some((node.clone(), title.clone())),
            LibraryItem::Song { .. } => None,
        })
        .collect()
}
