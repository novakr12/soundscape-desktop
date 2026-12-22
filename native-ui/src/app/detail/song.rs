use crate::api::{self, ApiError, LibraryItem, LyricsState, RadioSeed};
use crate::app::format::{format_time, push_history};
use crate::app::{App, Message, Screen, SongDetail};
use crate::icons::{self, Icon};
use crate::motion;
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::widget::{Column, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::native::Track;
use std::sync::Arc;

impl App {
    pub(in crate::app) fn on_open_song(&mut self, track: Track) -> Task<Message> {
        let target = Screen::Song {
            track_id: track.track_id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
        };
        push_history(
            &mut self.nav.back,
            &mut self.nav.forward,
            &mut self.nav.screen,
            target,
        );
        self.reset_finder();
        self.load_song_detail(track)
    }

    pub(in crate::app) fn on_song_detail_loaded(
        &mut self,
        track_id: String,
        result: Result<SongDetail, ApiError>,
    ) -> Task<Message> {
        if let Some(current) = &mut self.nav.song_detail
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

    pub(in crate::app) fn view_song_detail(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();
        let Some(detail) = &self.nav.song_detail else {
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

        let mut hero_meta = column![text(&track.title).size(24).font(theme::BOLD_FONT), sub_row]
            .spacing(6)
            .width(Fill);
        if !meta_parts.is_empty() {
            hero_meta = hero_meta.push(text(meta_parts.join(" · ")).size(13).color(muted));
        }

        let radio_seed = RadioSeed::Track {
            track_id: track.track_id.clone(),
            artist: track.artist.clone(),
            title: Some(track.title.clone()),
        };
        let radio_label = if self.radio.starting {
            "Starting radio..."
        } else {
            "Start radio"
        };
        let mut radio_btn = button(
            row![
                icons::icon(Icon::Radio, 15.0, theme.palette().text),
                text(radio_label).size(13),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .style(theme::subtle_button)
        .padding([8, 12]);
        if !self.radio.starting {
            radio_btn = radio_btn.on_press(Message::StartRadio(radio_seed));
        }

        let mut actions = row![
            button(text("▶ Play").size(13))
                .style(theme::play_pill)
                .padding([8, 18])
                .on_press(Message::PlayTracks(Arc::clone(&play_pool), 0)),
            radio_btn,
            button(icons::icon(Icon::PlayNext, 16.0, theme.palette().text))
                .style(theme::subtle_button)
                .padding([8, 10])
                .on_press(Message::EnqueueTrack(track.clone(), true)),
            button(icons::icon(Icon::QueueAdd, 16.0, theme.palette().text))
                .style(theme::subtle_button)
                .padding([8, 10])
                .on_press(Message::EnqueueTrack(track.clone(), false)),
            button(icons::icon(Icon::PlaylistAdd, 16.0, theme.palette().text))
                .style(theme::subtle_button)
                .padding([8, 10])
                .on_press(Message::OpenPlaylistPicker(track.clone())),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if is_current {
            actions = actions.push(motion::pop(
                button(icons::icon(
                    if self.extras.loved {
                        Icon::HeartFilled
                    } else {
                        Icon::Heart
                    },
                    17.0,
                    if self.extras.loved { accent } else { muted },
                ))
                .style(theme::icon_button)
                .padding([7, 8])
                .on_press(Message::ToggleLove),
                self.extras.love_taps,
            ));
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
            body = body.push(container(lcol).width(Fill).padding(14).style(theme::card));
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

    pub(in crate::app) fn load_song_detail(&mut self, track: Track) -> Task<Message> {
        let key_id = track.track_id.clone();
        self.nav.song_detail = Some(SongDetail {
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
                let (finder_res, artist_page_res, lyrics_state) = tokio::join!(
                    api::fetch_finder(&server_url, &tok, &query),
                    api::fetch_artist_by_name(&server_url, &tok, &track.artist),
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

                let mut lyrics_state = lyrics_state;
                let gained_metadata = resolved_track.song_id != track.song_id
                    || resolved_track.album != track.album
                    || resolved_track.duration != track.duration;
                let needs_refetch = matches!(lyrics_state, LyricsState::Empty)
                    || matches!(&lyrics_state, LyricsState::Found(l) if l.instrumental);
                if gained_metadata && needs_refetch {
                    let retried = api::fetch_lyrics(&server_url, &tok, &resolved_track).await;
                    let is_vocal = matches!(&retried, LyricsState::Found(l) if !l.instrumental);
                    let replaces_empty = matches!(lyrics_state, LyricsState::Empty)
                        && matches!(&retried, LyricsState::Found(_));
                    if is_vocal || replaces_empty {
                        lyrics_state = retried;
                    }
                }

                let mut related: Vec<Track> = artist_page_res
                    .map(|page| {
                        let songs = page.items.into_iter().filter_map(|item| match item {
                            LibraryItem::Song { track } => Some(track.into_native()),
                            LibraryItem::Folder { .. } => None,
                        });
                        super::filter_related_tracks(
                            songs,
                            &resolved_track.track_id,
                            &resolved_track.artist,
                            16,
                        )
                    })
                    .unwrap_or_default();

                if related.is_empty() {
                    let album_name = resolved_track.album.as_deref().filter(|a| !a.is_empty());
                    let (search_res, album_res) = match album_name {
                        Some(album) => {
                            let (s, a) = tokio::join!(
                                api::search_library(&server_url, &tok, &resolved_track.artist),
                                api::fetch_album_by_name(
                                    &server_url,
                                    &tok,
                                    &resolved_track.artist,
                                    album,
                                ),
                            );
                            (s.ok(), a.ok())
                        }
                        None => (
                            api::search_library(&server_url, &tok, &resolved_track.artist)
                                .await
                                .ok(),
                            None,
                        ),
                    };
                    let mut fallback_songs = Vec::new();
                    for page in [search_res, album_res].into_iter().flatten() {
                        for item in page.items {
                            if let LibraryItem::Song { track } = item {
                                fallback_songs.push(track.into_native());
                            }
                        }
                    }
                    related = super::filter_related_tracks(
                        fallback_songs,
                        &resolved_track.track_id,
                        &resolved_track.artist,
                        16,
                    );
                }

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
