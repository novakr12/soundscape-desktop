use super::*;
use iced::widget::column;

impl App {
    pub(super) fn on_artist_detail_loaded(
        &mut self,
        name: String,
        result: Result<ArtistDetail, ApiError>,
    ) -> Task<Message> {
        if let Some(current) = &mut self.artist_detail
            && current.name.eq_ignore_ascii_case(&name)
        {
            match result {
                Ok(detail) => {
                    self.signed_out = false;
                    *current = detail;
                    return self.fetch_missing_detail_covers();
                }
                Err(err) => {
                    if err.is_signed_out() {
                        self.signed_out = true;
                    }
                    current.loading = false;
                    current.error = Some(err.message().to_string());
                }
            }
        }
        Task::none()
    }

    pub(super) fn on_album_detail_loaded(
        &mut self,
        artist: String,
        title: String,
        result: Result<AlbumDetail, ApiError>,
    ) -> Task<Message> {
        if let Some(current) = &mut self.album_detail
            && current.artist.eq_ignore_ascii_case(&artist)
            && current.title.eq_ignore_ascii_case(&title)
        {
            match result {
                Ok(detail) => {
                    self.signed_out = false;
                    *current = detail;
                    return self.fetch_missing_detail_covers();
                }
                Err(err) => {
                    if err.is_signed_out() {
                        self.signed_out = true;
                    }
                    current.loading = false;
                    current.error = Some(err.message().to_string());
                }
            }
        }
        Task::none()
    }

    pub(super) fn on_open_song(&mut self, track: Track) -> Task<Message> {
        let target = Screen::Song {
            track_id: track.track_id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
        };
        push_history(
            &mut self.nav_back,
            &mut self.nav_forward,
            &mut self.screen,
            target,
        );
        self.reset_finder();
        self.load_song_detail(track)
    }

    pub(super) fn on_song_detail_loaded(
        &mut self,
        track_id: String,
        result: Result<SongDetail, ApiError>,
    ) -> Task<Message> {
        if let Some(current) = &mut self.song_detail
            && current.track.track_id == track_id
        {
            match result {
                Ok(detail) => {
                    self.signed_out = false;
                    *current = detail;
                    return self.fetch_missing_detail_covers();
                }
                Err(err) => {
                    if err.is_signed_out() {
                        self.signed_out = true;
                    }
                    current.loading = false;
                    current.error = Some(err.message().to_string());
                }
            }
        }
        Task::none()
    }

    pub(super) fn view_artist_detail(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let Some(detail) = &self.artist_detail else {
            return text("Loading artist...").size(14).color(muted).into();
        };

        let mut body = Column::new().spacing(14);
        let stats = {
            let mut parts = Vec::new();
            if let Some(p) = detail.plays
                && p > 0
            {
                parts.push(format!("{p} plays"));
            }
            if let Some(l) = detail.listeners
                && l > 0
            {
                parts.push(format!("{l} listeners"));
            }
            if !detail.songs.is_empty() {
                parts.push(format!(
                    "{} {} in library",
                    detail.songs.len(),
                    if detail.songs.len() == 1 {
                        "song"
                    } else {
                        "songs"
                    }
                ));
            }
            if parts.is_empty() {
                "Artist".into()
            } else {
                parts.join(" · ")
            }
        };

        let mut hero_meta = column![
            text(&detail.name).size(26).font(theme::BOLD_FONT),
            text(stats).size(13).color(muted),
        ]
        .spacing(6)
        .width(Fill);

        let song_pool: Arc<[Track]> = detail.songs.clone().into();
        if !song_pool.is_empty() {
            hero_meta = hero_meta.push(
                row![
                    button(text("▶ Play").size(13))
                        .style(theme::play_pill)
                        .padding([8, 18])
                        .on_press(Message::PlayTracks(Arc::clone(&song_pool), 0)),
                    button(text("Shuffle").size(13))
                        .style(theme::subtle_button)
                        .padding([8, 14])
                        .on_press(Message::PlayShuffled(Arc::clone(&song_pool))),
                ]
                .spacing(8)
                .padding([4, 0]),
            );
        }

        body = body.push(
            container(
                row![self.cover_thumb(detail.cover.as_deref(), 116.0), hero_meta]
                    .spacing(18)
                    .align_y(Alignment::Center),
            )
            .padding(16)
            .style(theme::card),
        );

        if detail.loading {
            body = body.push(text("Loading artist details...").size(13).color(muted));
        } else if let Some(err) = &detail.error {
            body = body.push(text(err).size(13).color(theme.palette().danger));
        } else {
            if !detail.albums.is_empty() {
                body = body.push(text("Albums").size(16).font(theme::BOLD_FONT));
                let cols = grid_columns(self.window_width);
                for chunk in detail.albums.chunks(cols) {
                    let mut grid_row = Row::new().spacing(12);
                    for album in chunk {
                        let msg = if let Some(node) = &album.node {
                            Message::LoadNode(node.clone())
                        } else {
                            Message::OpenAlbum {
                                artist: detail.name.clone(),
                                title: album.title.clone(),
                                cover: album.cover.clone(),
                            }
                        };
                        let tile = button(
                            column![
                                self.cover_thumb(album.cover.as_deref(), 132.0),
                                one_line(album.title.clone())
                                    .size(13)
                                    .font(theme::BOLD_FONT),
                                one_line(album.subtitle.clone()).size(11).color(muted),
                            ]
                            .spacing(5)
                            .align_x(Alignment::Start),
                        )
                        .width(Fill)
                        .padding(10)
                        .style(theme::ghost_button)
                        .on_press(msg);
                        grid_row =
                            grid_row.push(container(tile).width(Fill).style(theme::album_tile));
                    }
                    for _ in chunk.len()..cols {
                        grid_row = grid_row.push(space::horizontal().width(Fill));
                    }
                    body = body.push(grid_row);
                }
            }

            if !detail.songs.is_empty() {
                body = body.push(text("Songs").size(16).font(theme::BOLD_FONT));
                for (i, track) in detail.songs.iter().enumerate() {
                    body = body.push(self.view_track_row(track, Some(i), &song_pool));
                }
            } else if detail.albums.is_empty() {
                body = body.push(
                    text("No songs by this artist were found in your library.")
                        .size(14)
                        .color(muted),
                );
            }
        }

        smooth_scroll(scrollable(body).height(Fill))
    }

    pub(super) fn view_album_detail(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let Some(detail) = &self.album_detail else {
            return text("Loading album...").size(14).color(muted).into();
        };

        let mut body = Column::new().spacing(14);
        let total_secs: f64 = detail
            .tracks
            .iter()
            .filter_map(|t| t.duration.filter(|d| d.is_finite() && *d > 0.0))
            .sum();
        let mut stats_parts = Vec::new();
        if !detail.tracks.is_empty() {
            stats_parts.push(format!(
                "{} {}",
                detail.tracks.len(),
                if detail.tracks.len() == 1 {
                    "song"
                } else {
                    "songs"
                }
            ));
        }
        if total_secs > 0.0 {
            stats_parts.push(format_total_duration(total_secs));
        }
        if let Some(p) = detail.plays
            && p > 0
        {
            stats_parts.push(format!("{p} plays"));
        }

        let mut hero_meta = column![
            text(&detail.title).size(24).font(theme::BOLD_FONT),
            button(text(&detail.artist).size(14))
                .style(theme::link_button)
                .padding(0)
                .on_press(Message::OpenArtist {
                    name: detail.artist.clone(),
                    cover: detail.cover.clone(),
                }),
        ]
        .spacing(5)
        .width(Fill);

        if !stats_parts.is_empty() {
            hero_meta = hero_meta.push(text(stats_parts.join(" · ")).size(13).color(muted));
        }
        let track_pool: Arc<[Track]> = detail.tracks.clone().into();
        if !track_pool.is_empty() {
            hero_meta = hero_meta.push(
                row![
                    button(text("▶ Play").size(13))
                        .style(theme::play_pill)
                        .padding([8, 18])
                        .on_press(Message::PlayTracks(Arc::clone(&track_pool), 0)),
                    button(text("Shuffle").size(13))
                        .style(theme::subtle_button)
                        .padding([8, 14])
                        .on_press(Message::PlayShuffled(Arc::clone(&track_pool))),
                ]
                .spacing(8)
                .padding([4, 0]),
            );
        }

        body = body.push(
            container(
                row![self.cover_thumb(detail.cover.as_deref(), 132.0), hero_meta]
                    .spacing(18)
                    .align_y(Alignment::Center),
            )
            .padding(16)
            .style(theme::card),
        );

        if detail.loading {
            body = body.push(text("Loading tracks...").size(13).color(muted));
        } else if let Some(err) = &detail.error {
            body = body.push(text(err).size(13).color(theme.palette().danger));
        } else if detail.tracks.is_empty() {
            body = body.push(
                text("No playable tracks found for this album in your library.")
                    .size(14)
                    .color(muted),
            );
        } else {
            for (i, track) in detail.tracks.iter().enumerate() {
                body = body.push(self.view_numbered_track_row(
                    track,
                    Some(i + 1),
                    Some(i),
                    &track_pool,
                ));
            }
        }

        smooth_scroll(scrollable(body).height(Fill))
    }

    pub(super) fn view_song_detail(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();
        let Some(detail) = &self.song_detail else {
            return text("Loading song...").size(14).color(muted).into();
        };

        let track = &detail.track;
        let mut body = Column::new().spacing(14);
        let mut sub_row = row![
            button(text(&track.artist).size(14))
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
        {
            sub_row = sub_row.push(text(" · ").size(14).color(muted)).push(
                button(text(album).size(14))
                    .style(theme::link_button)
                    .padding(0)
                    .on_press(Message::OpenAlbum {
                        artist: track.artist.clone(),
                        title: album.clone(),
                        cover: track.cover.clone(),
                    }),
            );
        }

        let mut meta_parts = Vec::new();
        if let Some(d) = track.duration.filter(|d| d.is_finite() && *d > 0.0) {
            meta_parts.push(format_time(d));
        }
        if let Some(p) = detail.plays
            && p > 0
        {
            meta_parts.push(format!("{p} plays"));
        }
        if let Some(l) = detail.listeners
            && l > 0
        {
            meta_parts.push(format!("{l} listeners"));
        }

        let mut play_pool_vec = vec![track.clone()];
        for extra in &detail.related {
            if extra.track_id != track.track_id {
                play_pool_vec.push(extra.clone());
            }
        }
        let play_pool: Arc<[Track]> = play_pool_vec.into();

        let is_current = self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.track.track_id == track.track_id);

        let mut hero_meta = column![text(&track.title).size(24).font(theme::BOLD_FONT), sub_row,]
            .spacing(6)
            .width(Fill);
        if !meta_parts.is_empty() {
            hero_meta = hero_meta.push(text(meta_parts.join(" · ")).size(13).color(muted));
        }

        let mut actions = row![
            button(text("▶ Play").size(13))
                .style(theme::play_pill)
                .padding([8, 18])
                .on_press(Message::PlayTracks(Arc::clone(&play_pool), 0)),
            button(icons::icon(Icon::PlayNext, 16.0, theme.palette().text))
                .style(theme::subtle_button)
                .padding([8, 10])
                .on_press(Message::EnqueueTrack(track.clone(), true)),
            button(icons::icon(Icon::QueueAdd, 16.0, theme.palette().text))
                .style(theme::subtle_button)
                .padding([8, 10])
                .on_press(Message::EnqueueTrack(track.clone(), false)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if is_current {
            actions = actions.push(
                button(icons::icon(
                    if self.loved {
                        Icon::HeartFilled
                    } else {
                        Icon::Heart
                    },
                    17.0,
                    if self.loved { accent } else { muted },
                ))
                .style(theme::icon_button)
                .padding([7, 8])
                .on_press(Message::ToggleLove),
            );
        }
        hero_meta = hero_meta.push(actions);

        body = body.push(
            container(
                row![self.cover_thumb(track.cover.as_deref(), 132.0), hero_meta]
                    .spacing(18)
                    .align_y(Alignment::Center),
            )
            .padding(16)
            .style(theme::card),
        );

        if detail.loading {
            body = body.push(text("Loading song info...").size(13).color(muted));
        } else if let Some(err) = &detail.error {
            body = body.push(text(err).size(13).color(theme.palette().danger));
        }

        if let LyricsState::Found(lyrics) = &detail.lyrics
            && !lyrics.lines.is_empty()
        {
            body = body.push(text("Lyrics").size(16).font(theme::BOLD_FONT));
            let mut lcol = Column::new().spacing(4);
            for line in lyrics.lines.iter().take(16) {
                if !line.text.trim().is_empty() {
                    lcol = lcol.push(text(&line.text).size(14));
                }
            }
            if lyrics.lines.len() > 16 {
                lcol = lcol.push(
                    text("Open Now Playing for full synced lyrics.")
                        .size(12)
                        .color(muted),
                );
            }
            body = body.push(container(lcol).padding(14).style(theme::card));
        }

        if !detail.related.is_empty() {
            let related_pool: Arc<[Track]> = detail.related.clone().into();
            body = body.push(
                text(format!("More by {}", track.artist))
                    .size(16)
                    .font(theme::BOLD_FONT),
            );
            for (i, other) in detail.related.iter().enumerate() {
                body = body.push(self.view_track_row(other, Some(i), &related_pool));
            }
        }

        smooth_scroll(scrollable(body).height(Fill))
    }

    pub(super) fn load_artist_detail(
        &mut self,
        name: String,
        cover: Option<String>,
    ) -> Task<Message> {
        self.artist_detail = Some(ArtistDetail {
            name: name.clone(),
            cover: cover.clone(),
            loading: true,
            ..ArtistDetail::default()
        });
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        let key_name = name.clone();
        Task::perform(
            async move {
                let (finder_res, lib_res, albums_res) = tokio::join!(
                    api::fetch_finder(&server_url, &tok, &name),
                    api::search_library(&server_url, &tok, &name),
                    api::fetch_library(&server_url, &tok, "albums:album"),
                );
                let finder = finder_res.unwrap_or_default();
                let lib_page = lib_res?;
                let matched_artist = finder
                    .artists
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case(&name))
                    .or_else(|| finder.artists.first());

                let mut lib_album_nodes: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();
                let mut songs: Vec<Track> = lib_page
                    .items
                    .into_iter()
                    .filter_map(|item| match item {
                        LibraryItem::Song { track } => {
                            if let (Some(alb), Some(id)) = (&track.album, &track.album_id) {
                                lib_album_nodes
                                    .entry(alb.to_lowercase())
                                    .or_insert_with(|| format!("album:{id}"));
                            }
                            Some(track.into_native())
                        }
                        LibraryItem::Folder { .. } => None,
                    })
                    .filter(|t| {
                        t.artist.eq_ignore_ascii_case(&name)
                            || t.artist.to_lowercase().contains(&name.to_lowercase())
                    })
                    .collect();
                let finder_songs: Vec<Track> = finder
                    .songs
                    .iter()
                    .filter(|s| s.artist.eq_ignore_ascii_case(&name))
                    .map(api::FinderSong::to_native)
                    .collect();
                songs = merge_finder_tracks(&songs, &finder_songs);

                let mut albums: Vec<ArtistAlbumCard> = Vec::new();
                let mut seen_albums: HashSet<String> = HashSet::new();
                if let Ok(albums_page) = albums_res {
                    for item in albums_page.items {
                        if let LibraryItem::Folder {
                            node,
                            title,
                            subtitle,
                            cover: folder_cover,
                            ..
                        } = item
                            && subtitle.as_deref().is_some_and(|sub| {
                                sub.eq_ignore_ascii_case(&name)
                                    || sub.to_lowercase().contains(&name.to_lowercase())
                            })
                        {
                            let norm = title.to_lowercase();
                            if seen_albums.insert(norm) {
                                albums.push(ArtistAlbumCard {
                                    node: Some(node),
                                    title,
                                    subtitle: subtitle.unwrap_or_else(|| name.clone()),
                                    cover: folder_cover,
                                });
                            }
                        }
                    }
                }
                for a in &finder.albums {
                    if a.artist.eq_ignore_ascii_case(&name)
                        && seen_albums.insert(a.title.to_lowercase())
                    {
                        let norm = a.title.to_lowercase();
                        albums.push(ArtistAlbumCard {
                            node: lib_album_nodes.get(&norm).cloned(),
                            title: a.title.clone(),
                            subtitle: if a.plays > 0 {
                                format!("{} plays", a.plays)
                            } else {
                                a.artist.clone()
                            },
                            cover: a.cover.clone(),
                        });
                    }
                }
                for track in &songs {
                    if let Some(alb) = &track.album
                        && !alb.is_empty()
                        && seen_albums.insert(alb.to_lowercase())
                    {
                        let norm = alb.to_lowercase();
                        albums.push(ArtistAlbumCard {
                            node: lib_album_nodes.get(&norm).cloned(),
                            title: alb.clone(),
                            subtitle: track.artist.clone(),
                            cover: track.cover.clone(),
                        });
                    }
                }

                let resolved_cover = matched_artist
                    .and_then(|a| a.cover.clone())
                    .or(cover)
                    .or_else(|| songs.iter().find_map(|s| s.cover.clone()))
                    .or_else(|| albums.iter().find_map(|a| a.cover.clone()));

                Ok(ArtistDetail {
                    name: matched_artist
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| name.clone()),
                    cover: resolved_cover,
                    plays: matched_artist.map(|a| a.plays),
                    listeners: matched_artist.map(|a| a.listeners),
                    songs,
                    albums,
                    loading: false,
                    error: None,
                })
            },
            move |res| Message::ArtistDetailLoaded(key_name.clone(), Box::new(res)),
        )
    }

    pub(super) fn load_album_detail(
        &mut self,
        artist: String,
        title: String,
        cover: Option<String>,
    ) -> Task<Message> {
        self.album_detail = Some(AlbumDetail {
            artist: artist.clone(),
            title: title.clone(),
            cover: cover.clone(),
            loading: true,
            ..AlbumDetail::default()
        });
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        let key_artist = artist.clone();
        let key_title = title.clone();
        Task::perform(
            async move {
                let query = format!("{artist} {title}");
                let (direct_res, finder_res) = tokio::join!(
                    api::fetch_album_by_name(&server_url, &tok, &artist, &title),
                    api::fetch_finder(&server_url, &tok, &query),
                );
                let finder = finder_res.unwrap_or_default();
                let finder_album = finder.albums.iter().find(|a| {
                    a.title.eq_ignore_ascii_case(&title) && a.artist.eq_ignore_ascii_case(&artist)
                });

                let mut node_cover = None;
                let mut tracks = Vec::new();
                if let Ok(mut direct_page) = direct_res {
                    api::sort_album_items(&mut direct_page.items);
                    tracks = direct_page
                        .items
                        .into_iter()
                        .filter_map(|item| match item {
                            LibraryItem::Song { track } => Some(track.into_native()),
                            LibraryItem::Folder { .. } => None,
                        })
                        .collect();
                }

                if tracks.is_empty() {
                    let finder_album_id = finder
                        .library
                        .iter()
                        .filter(|s| {
                            s.album
                                .as_deref()
                                .is_some_and(|a| a.eq_ignore_ascii_case(&title))
                        })
                        .max_by_key(|s| u8::from(s.artist.eq_ignore_ascii_case(&artist)))
                        .and_then(|s| s.album_href.as_deref())
                        .and_then(api::navidrome_album_id_from_href);
                    if let Some(id) = finder_album_id
                        && let Ok(mut album_page) =
                            api::fetch_library(&server_url, &tok, &format!("album:{id}")).await
                    {
                        api::sort_album_items(&mut album_page.items);
                        tracks = album_page
                            .items
                            .into_iter()
                            .filter_map(|item| match item {
                                LibraryItem::Song { track } => Some(track.into_native()),
                                LibraryItem::Folder { .. } => None,
                            })
                            .collect();
                    }
                }

                if tracks.is_empty() {
                    let (albums_res, recent_res, played_res) = tokio::join!(
                        api::fetch_library(&server_url, &tok, "albums:album"),
                        api::fetch_library(&server_url, &tok, "albums:added"),
                        api::fetch_library(&server_url, &tok, "albums:played"),
                    );
                    let mut matched_node: Option<(String, Option<String>)> = None;
                    for page in [albums_res, recent_res, played_res].into_iter().flatten() {
                        for item in page.items {
                            if let LibraryItem::Folder {
                                node,
                                title: folder_title,
                                subtitle,
                                cover: folder_cover,
                                ..
                            } = item
                                && folder_title.eq_ignore_ascii_case(&title)
                                && subtitle.as_deref().is_some_and(|sub| {
                                    sub.eq_ignore_ascii_case(&artist)
                                        || sub.to_lowercase().contains(&artist.to_lowercase())
                                })
                            {
                                matched_node = Some((node, folder_cover));
                                break;
                            }
                        }
                        if matched_node.is_some() {
                            break;
                        }
                    }
                    if let Some((ref node_id, ref fcover)) = matched_node {
                        node_cover = fcover.clone();
                        if let Ok(mut album_page) =
                            api::fetch_library(&server_url, &tok, node_id).await
                        {
                            api::sort_album_items(&mut album_page.items);
                            tracks = album_page
                                .items
                                .into_iter()
                                .filter_map(|item| match item {
                                    LibraryItem::Song { track } => Some(track.into_native()),
                                    LibraryItem::Folder { .. } => None,
                                })
                                .collect();
                        }
                    }
                }

                if tracks.is_empty()
                    && let Ok(lib_page) = api::search_library(&server_url, &tok, &query).await
                {
                    let all_api: Vec<api::ApiTrack> = lib_page
                        .items
                        .into_iter()
                        .filter_map(|item| match item {
                            LibraryItem::Song { track } => Some(track),
                            LibraryItem::Folder { .. } => None,
                        })
                        .collect();
                    let exact: Vec<api::ApiTrack> = all_api
                        .iter()
                        .filter(|t| {
                            t.album
                                .as_deref()
                                .is_some_and(|a| a.eq_ignore_ascii_case(&title))
                                && t.artist.eq_ignore_ascii_case(&artist)
                        })
                        .cloned()
                        .collect();
                    let mut matched = if !exact.is_empty() {
                        exact
                    } else {
                        all_api
                            .into_iter()
                            .filter(|t| {
                                t.album
                                    .as_deref()
                                    .is_some_and(|a| a.eq_ignore_ascii_case(&title))
                            })
                            .collect()
                    };
                    if let Some(album_id) = matched.iter().find_map(|t| t.album_id.as_deref())
                        && let Ok(mut album_page) =
                            api::fetch_library(&server_url, &tok, &format!("album:{album_id}"))
                                .await
                    {
                        api::sort_album_items(&mut album_page.items);
                        tracks = album_page
                            .items
                            .into_iter()
                            .filter_map(|item| match item {
                                LibraryItem::Song { track } => Some(track.into_native()),
                                LibraryItem::Folder { .. } => None,
                            })
                            .collect();
                    }
                    if tracks.is_empty() {
                        api::sort_album_api_tracks(&mut matched);
                        tracks = matched
                            .into_iter()
                            .map(api::ApiTrack::into_native)
                            .collect();
                    }
                }

                let resolved_cover = node_cover
                    .or(cover)
                    .or_else(|| finder_album.and_then(|a| a.cover.clone()))
                    .or_else(|| tracks.iter().find_map(|t| t.cover.clone()));

                Ok(AlbumDetail {
                    artist: finder_album
                        .map(|a| a.artist.clone())
                        .unwrap_or_else(|| artist.clone()),
                    title: finder_album
                        .map(|a| a.title.clone())
                        .unwrap_or_else(|| title.clone()),
                    cover: resolved_cover,
                    plays: finder_album.map(|a| a.plays),
                    tracks,
                    loading: false,
                    error: None,
                })
            },
            move |res| {
                Message::AlbumDetailLoaded(key_artist.clone(), key_title.clone(), Box::new(res))
            },
        )
    }

    pub(super) fn load_song_detail(&mut self, track: Track) -> Task<Message> {
        let key_id = track.track_id.clone();
        self.song_detail = Some(SongDetail {
            track: track.clone(),
            plays: None,
            listeners: None,
            related: Vec::new(),
            lyrics: LyricsState::Loading,
            loading: true,
            error: None,
        });
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        Task::perform(
            async move {
                let query = format!("{} {}", track.artist, track.title);
                let (finder_res, artist_lib_res, lyrics_state) = tokio::join!(
                    api::fetch_finder(&server_url, &tok, &query),
                    api::search_library(&server_url, &tok, &track.artist),
                    api::fetch_lyrics(&server_url, &tok, &track),
                );
                let finder = finder_res.unwrap_or_default();
                let mut resolved_track = track.clone();
                if let Some(lib_match) = finder.library.iter().find(|s| {
                    s.track_id == track.track_id
                        || (s.title.eq_ignore_ascii_case(&track.title)
                            && s.artist.eq_ignore_ascii_case(&track.artist))
                }) {
                    if resolved_track.cover.is_none() {
                        resolved_track.cover = lib_match.cover.clone();
                    }
                    if resolved_track.album.is_none() {
                        resolved_track.album = lib_match.album.clone();
                    }
                    if resolved_track.duration.is_none() {
                        resolved_track.duration = lib_match.duration;
                    }
                    if resolved_track.song_id.is_none() {
                        resolved_track.song_id = lib_match.song_id.clone();
                    }
                }
                let finder_match = finder.songs.iter().find(|s| {
                    s.track_id == track.track_id
                        || (s.title.eq_ignore_ascii_case(&track.title)
                            && s.artist.eq_ignore_ascii_case(&track.artist))
                });
                if resolved_track.cover.is_none() {
                    resolved_track.cover = finder_match.and_then(|s| s.cover.clone());
                }

                let related: Vec<Track> = artist_lib_res
                    .map(|page| {
                        page.items
                            .into_iter()
                            .filter_map(|item| match item {
                                LibraryItem::Song { track } => Some(track.into_native()),
                                LibraryItem::Folder { .. } => None,
                            })
                            .filter(|t| t.track_id != resolved_track.track_id)
                            .take(16)
                            .collect()
                    })
                    .unwrap_or_default();

                Ok(SongDetail {
                    track: resolved_track,
                    plays: finder_match.map(|s| s.plays),
                    listeners: None,
                    related,
                    lyrics: lyrics_state,
                    loading: false,
                    error: None,
                })
            },
            move |res| Message::SongDetailLoaded(key_id.clone(), Box::new(res)),
        )
    }
}
