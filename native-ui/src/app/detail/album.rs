use crate::api::{self, ApiError, ApiTrack, LibraryItem};
use crate::app::format::format_total_duration;
use crate::app::offline::{OfflineGroupSpec, offline_album_key};
use crate::app::{AlbumDetail, App, Message};
use crate::icons::{self, Icon};
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::widget::{Column, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::native::{OfflineGroupKind, Track};
use std::sync::Arc;

impl App {
    pub(in crate::app) fn on_album_detail_loaded(
        &mut self,
        artist: String,
        title: String,
        result: Result<AlbumDetail, ApiError>,
    ) -> Task<Message> {
        if let Some(current) = &mut self.nav.album_detail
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

    pub(in crate::app) fn view_album_detail(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let Some(detail) = &self.nav.album_detail else {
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
                    button(
                        row![
                            icons::icon(Icon::QueueAdd, 15.0, theme.palette().text),
                            text("Queue album").size(13),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .style(theme::subtle_button)
                    .padding([8, 14])
                    .on_press(Message::EnqueueTracks(Arc::clone(&track_pool), false)),
                    self.offline_action_button(OfflineGroupSpec {
                        group_key: offline_album_key(&detail.artist, &detail.title),
                        kind: OfflineGroupKind::Album,
                        title: detail.title.clone(),
                        subtitle: Some(detail.artist.clone()),
                        cover: detail.cover.clone(),
                        tracks: Arc::clone(&track_pool),
                    }),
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

    pub(in crate::app) fn load_album_detail(
        &mut self,
        artist: String,
        title: String,
        cover: Option<String>,
    ) -> Task<Message> {
        self.nav.album_detail = Some(AlbumDetail {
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
                    let all_api: Vec<ApiTrack> = lib_page
                        .items
                        .into_iter()
                        .filter_map(|item| match item {
                            LibraryItem::Song { track } => Some(track),
                            LibraryItem::Folder { .. } => None,
                        })
                        .collect();
                    let exact: Vec<ApiTrack> = all_api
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
                        tracks = matched.into_iter().map(ApiTrack::into_native).collect();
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
}
