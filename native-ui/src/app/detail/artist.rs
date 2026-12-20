use crate::api::{self, ApiError, LibraryItem, RadioSeed};
use crate::app::finder::{merge_finder_tracks, normalize_finder_text, strip_finder_punct};
use crate::app::{App, ArtistAlbumCard, ArtistDetail, Message};
use crate::icons::{self, Icon};
use crate::one_line::one_line;
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::widget::{Column, Row, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::native::Track;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

impl App {
    pub(in crate::app) fn on_artist_detail_loaded(
        &mut self,
        name: String,
        result: Result<ArtistDetail, ApiError>,
    ) -> Task<Message> {
        if let Some(current) = &mut self.nav.artist_detail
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

    pub(in crate::app) fn view_artist_detail(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let Some(detail) = &self.nav.artist_detail else {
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
        let radio_seed = detail
            .artist_id
            .as_ref()
            .filter(|id| !id.is_empty())
            .map(|id| RadioSeed::Artist {
                artist_id: id.clone(),
                name: detail.name.clone(),
            })
            .or_else(|| {
                detail.songs.first().map(|first| RadioSeed::Track {
                    track_id: first.track_id.clone(),
                    artist: detail.name.clone(),
                    title: None,
                })
            });
        if !song_pool.is_empty() || radio_seed.is_some() {
            let mut action_row = row![].spacing(8).padding([4, 0]);
            if !song_pool.is_empty() {
                action_row = action_row
                    .push(
                        button(text("▶ Play").size(13))
                            .style(theme::play_pill)
                            .padding([8, 18])
                            .on_press(Message::PlayTracks(Arc::clone(&song_pool), 0)),
                    )
                    .push(
                        button(text("Shuffle").size(13))
                            .style(theme::subtle_button)
                            .padding([8, 14])
                            .on_press(Message::PlayShuffled(Arc::clone(&song_pool))),
                    );
            }
            if let Some(seed) = radio_seed {
                let label = if self.radio.starting {
                    "Starting radio..."
                } else {
                    "Start radio"
                };
                let mut radio_btn = button(
                    row![
                        icons::icon(Icon::Radio, 15.0, theme.palette().text),
                        text(label).size(13),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .style(theme::subtle_button)
                .padding([8, 14]);
                if !self.radio.starting {
                    radio_btn = radio_btn.on_press(Message::StartRadio(seed));
                }
                action_row = action_row.push(radio_btn);
            }
            hero_meta = hero_meta.push(action_row);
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
                let sidebar_and_padding = 260.0
                    + if self.lyrics.panel_open && self.window.width >= 1120.0 {
                        340.0
                    } else {
                        0.0
                    };
                let available = (self.window.width - sidebar_and_padding).max(168.0);
                let cols = (((available + 12.0) / 180.0).floor() as usize).max(1);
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
                                self.cover_thumb(album.cover.as_deref(), 148.0),
                                one_line(album.title.clone())
                                    .size(13)
                                    .font(theme::BOLD_FONT),
                                one_line(album.subtitle.clone()).size(11).color(muted),
                            ]
                            .spacing(5)
                            .align_x(Alignment::Start),
                        )
                        .width(168.0)
                        .padding(10)
                        .style(theme::ghost_button)
                        .on_press(msg);
                        grid_row = grid_row.push(container(tile).style(theme::album_tile));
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

    pub(in crate::app) fn load_artist_detail(
        &mut self,
        name: String,
        cover: Option<String>,
    ) -> Task<Message> {
        self.nav.artist_detail = Some(ArtistDetail {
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
                let (finder_res, artist_page_res, albums_res) = tokio::join!(
                    api::fetch_finder(&server_url, &tok, &name),
                    api::fetch_artist_by_name(&server_url, &tok, &name),
                    api::fetch_library(&server_url, &tok, "albums:album"),
                );
                let finder = finder_res.unwrap_or_default();
                let lib_page = match artist_page_res {
                    Ok(page) if !page.items.is_empty() => page,
                    _ => api::search_library(&server_url, &tok, &name).await?,
                };
                let matched_artist = find_matching_artist(&finder.artists, &name);

                let mut lib_album_nodes: HashMap<String, String> = HashMap::new();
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
                    .filter(|t| super::matches_artist_name(&t.artist, &name))
                    .collect();
                let finder_songs: Vec<Track> = finder
                    .songs
                    .iter()
                    .filter(|s| super::matches_artist_name(&s.artist, &name))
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
                            && subtitle
                                .as_deref()
                                .is_some_and(|sub| super::matches_artist_name(sub, &name))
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
                    if super::matches_artist_name(&a.artist, &name)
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
                    artist_id: matched_artist.map(|a| a.artist_id.clone()),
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
}

fn find_matching_artist<'a>(
    artists: &'a [api::FinderArtist],
    name: &str,
) -> Option<&'a api::FinderArtist> {
    if let Some(exact) = artists.iter().find(|a| a.name.eq_ignore_ascii_case(name)) {
        return Some(exact);
    }
    let wanted_norm = normalize_finder_text(name);
    if !wanted_norm.is_empty()
        && let Some(norm) = artists
            .iter()
            .find(|a| normalize_finder_text(&a.name) == wanted_norm)
    {
        return Some(norm);
    }
    let wanted_strip = strip_finder_punct(name);
    if !wanted_strip.is_empty() {
        return artists
            .iter()
            .find(|a| strip_finder_punct(&a.name) == wanted_strip);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::find_matching_artist;
    use crate::api;

    fn artist(id: &str, name: &str) -> api::FinderArtist {
        api::FinderArtist {
            artist_id: id.into(),
            name: name.into(),
            cover: None,
            plays: 10,
            listeners: 1,
        }
    }

    #[test]
    fn ignores_unrelated_artist_results_on_partial_word_match() {
        let artists = vec![artist("machine-girl", "Machine Girl")];
        assert!(find_matching_artist(&artists, "Conway the Machine").is_none());
    }

    #[test]
    fn matches_exact_and_punctuation_equivalent_artist_names() {
        let artists = vec![
            artist("machine-girl", "Machine Girl"),
            artist("guns-n-roses", "Guns N’ Roses"),
        ];
        let matched = find_matching_artist(&artists, "guns n' roses").expect("should match");
        assert_eq!(matched.artist_id, "guns-n-roses");
    }
}
