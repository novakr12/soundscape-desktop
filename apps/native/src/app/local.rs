use crate::app::finder::primary_artist_key;
use crate::app::format::format_time;
use crate::app::state::LocalTab;
use crate::app::{App, Message, Screen, scroll_to_top};
use crate::icons::{self, Icon};
use crate::one_line::one_line;
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use crate::virtual_list::{OVERSCAN_ROWS, VIRTUALIZE_THRESHOLD, visible_window};
use iced::widget::{
    Column, Row, button, column, container, row, scrollable, space, text, text_input,
};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::keyring;
use soundscape_core::native::{self, LocalTrack, Track};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn is_bare_windows_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

pub(super) fn normalize_local_dir(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(|home| {
                PathBuf::from(home)
                    .join(rest)
                    .to_string_lossy()
                    .into_owned()
            })
            .unwrap_or_else(|| trimmed.to_string())
    } else if trimmed == "~" {
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).to_string_lossy().into_owned())
            .unwrap_or_else(|| trimmed.to_string())
    } else {
        trimmed.to_string()
    };
    let clean = expanded.trim_end_matches(['/', '\\']);
    if clean.is_empty() {
        Some(expanded)
    } else if is_bare_windows_drive(clean) {
        // Keep the root separator so Windows drive roots stay absolute when joined.
        let sep = if expanded.ends_with('/') { '/' } else { '\\' };
        Some(format!("{clean}{sep}"))
    } else {
        Some(clean.to_string())
    }
}

/// Older versions saved a Windows drive root as "E:", whose songs never play.
pub(super) fn normalized_local_dirs(saved: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    saved
        .iter()
        .filter_map(|dir| normalize_local_dir(dir))
        .filter(|dir| seen.insert(dir.clone()))
        .collect()
}

pub(super) fn filter_local_tracks<'a>(
    tracks: &'a [LocalTrack],
    filter: &str,
) -> Vec<&'a LocalTrack> {
    let q = filter.trim().to_lowercase();
    if q.is_empty() {
        return tracks.iter().collect();
    }
    tracks
        .iter()
        .filter(|entry| {
            entry.track.title.to_lowercase().contains(&q)
                || entry.track.artist.to_lowercase().contains(&q)
                || entry
                    .track
                    .album
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&q)
                || entry
                    .album_artist
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .contains(&q)
                || entry.file_name.to_lowercase().contains(&q)
        })
        .collect()
}

pub(super) struct LocalAlbumGroup<'a> {
    pub artist: String,
    pub title: String,
    pub cover: Option<String>,
    pub tracks: Vec<&'a LocalTrack>,
}

fn shared_album_artists(songs: &[&LocalTrack]) -> Vec<String> {
    let tagged = || {
        songs.iter().filter_map(|song| {
            let tag = song.album_artist.as_ref()?;
            Some((song.track.artist.as_str(), tag))
        })
    };
    let tags: HashSet<String> = tagged().map(|(_, tag)| primary_artist_key(tag)).collect();
    let tag_by_artist: BTreeMap<String, &String> = tagged()
        .chain(tagged().map(|(_, tag)| (tag.as_str(), tag)))
        .map(|(artist, tag)| (primary_artist_key(artist), tag))
        .collect();
    let mut names: BTreeMap<String, (&str, usize)> = BTreeMap::new();
    for song in songs {
        let artist = song.track.artist.as_str();
        let (name, count) = names
            .entry(primary_artist_key(artist))
            .or_insert((artist, 0));
        if artist.len() < name.len() {
            *name = artist;
        }
        *count += 1;
    }
    let mut numbers = HashSet::new();
    let one_release = tags.len() <= 1
        && songs.iter().all(|song| {
            song.track_number
                .is_some_and(|number| numbers.insert((song.disc_number.unwrap_or(1), number)))
        });
    let release_artist = names
        .values()
        .find(|(_, count)| count * 2 > songs.len())
        .map_or("Various Artists", |(name, _)| name);
    songs
        .iter()
        .map(|song| {
            let key = primary_artist_key(&song.track.artist);
            let tag = if !song.album_tagged {
                None
            } else if one_release {
                tagged().next().map(|(_, tag)| tag)
            } else {
                tag_by_artist.get(&key).copied()
            };
            match tag {
                Some(tag) => tag.clone(),
                None if one_release => release_artist.to_string(),
                None => names[&key].0.to_string(),
            }
        })
        .collect()
}

pub(super) fn fill_album_artists(tracks: &mut [LocalTrack]) {
    let mut albums: BTreeMap<(PathBuf, String), Vec<usize>> = BTreeMap::new();
    for (at, entry) in tracks.iter().enumerate() {
        let title = entry.track.album.as_deref().unwrap_or_default().trim();
        let path = entry.track.local_path.as_deref().map(Path::new);
        if let Some(folder) = path.and_then(Path::parent)
            && !title.is_empty()
        {
            albums
                .entry((folder.to_path_buf(), title.to_lowercase()))
                .or_default()
                .push(at);
        }
    }
    for songs in albums.into_values() {
        let found = shared_album_artists(&songs.iter().map(|&at| &tracks[at]).collect::<Vec<_>>());
        for (at, artist) in songs.into_iter().zip(found) {
            tracks[at].album_artist.get_or_insert(artist);
        }
    }
}

pub(super) fn group_local_albums<'a>(tracks: &[&'a LocalTrack]) -> Vec<LocalAlbumGroup<'a>> {
    let mut map: BTreeMap<(String, String), LocalAlbumGroup<'a>> = BTreeMap::new();
    for entry in tracks {
        let Some(album_title) = entry
            .track
            .album
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let artist = entry.album_artist.as_ref().unwrap_or(&entry.track.artist);
        let key = (artist.to_lowercase(), album_title.to_lowercase());
        let group = map.entry(key).or_insert_with(|| LocalAlbumGroup {
            artist: artist.clone(),
            title: album_title.to_string(),
            cover: entry.track.cover.clone(),
            tracks: Vec::new(),
        });
        if group.cover.is_none() {
            group.cover = entry.track.cover.clone();
        }
        group.tracks.push(*entry);
    }
    let mut albums: Vec<LocalAlbumGroup<'a>> = map.into_values().collect();
    for album in &mut albums {
        album.tracks.sort_by(|a, b| {
            a.disc_number
                .unwrap_or(u32::MAX)
                .cmp(&b.disc_number.unwrap_or(u32::MAX))
                .then_with(|| {
                    a.track_number
                        .unwrap_or(u32::MAX)
                        .cmp(&b.track_number.unwrap_or(u32::MAX))
                })
                .then_with(|| {
                    a.track
                        .title
                        .to_lowercase()
                        .cmp(&b.track.title.to_lowercase())
                })
        });
    }
    albums
}

impl App {
    pub(super) fn on_local_filter_changed(&mut self, filter: String) -> Task<Message> {
        self.local.filter = filter;
        self.local.rebuild_filter_cache();
        self.local.selected_album = None;
        self.local.selected_folder = None;
        self.show_local_list_from_top()
    }

    pub(super) fn show_local_list_from_top(&mut self) -> Task<Message> {
        self.local.local_scroll.reset();
        let show = if self.nav.screen == Screen::LocalFiles {
            self.fetch_missing_local_covers()
        } else {
            self.navigate_to(Screen::LocalFiles, true)
        };
        Task::batch([scroll_to_top(Self::local_scroll_id()), show])
    }

    pub(super) fn add_local_dir_path(&mut self, raw: &str) -> Task<Message> {
        let Some(clean) = normalize_local_dir(raw) else {
            return Task::none();
        };
        self.local.picker_error = None;
        if !self
            .config
            .local_dirs
            .iter()
            .any(|existing| existing == &clean)
        {
            self.config.local_dirs.push(clean);
            self.local.rebuild_folder_cache(&self.config.local_dirs);
            keyring::save(&self.config, &self.dir, self.in_keyring);
        }
        self.local.dir_input.clear();
        self.rescan_local_files()
    }

    pub(super) fn on_pick_local_dir(&mut self) -> Task<Message> {
        if self.local.picker_busy {
            return Task::none();
        }
        self.local.picker_busy = true;
        self.local.picker_error = None;
        Task::perform(native::pick_local_directory(), Message::LocalDirPicked)
    }

    pub(super) fn on_local_dir_picked(
        &mut self,
        result: Result<Option<String>, String>,
    ) -> Task<Message> {
        self.local.picker_busy = false;
        match result {
            Ok(Some(path)) => self.add_local_dir_path(&path),
            Ok(None) => Task::none(),
            Err(err) => {
                self.local.picker_error = Some(err);
                Task::none()
            }
        }
    }

    pub(super) fn on_remove_local_dir(&mut self, dir: String) -> Task<Message> {
        self.config.local_dirs.retain(|d| d != &dir);
        if self.local.selected_folder.as_deref() == Some(dir.as_str()) {
            self.local.selected_folder = None;
        }
        self.local.rebuild_folder_cache(&self.config.local_dirs);
        keyring::save(&self.config, &self.dir, self.in_keyring);
        if self.config.local_dirs.is_empty() {
            let scanning = self.local.scanning;
            self.local.clear_tracks();
            self.local.scanning = scanning;
            self.local.rescan_again = scanning;
            if self.finder.open {
                self.rebuild_finder_items();
            }
            return Task::none();
        }
        self.rescan_local_files()
    }

    pub(super) fn rescan_local_files(&mut self) -> Task<Message> {
        if self.local.scanning {
            self.local.rescan_again = true;
            return Task::none();
        }
        let dirs = self.config.local_dirs.clone();
        if dirs.is_empty() {
            self.local.clear_tracks();
            return Task::none();
        }
        self.local.scanning = true;
        self.local.warnings.clear();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || native::scan_local_dirs(&dirs))
                    .await
                    .unwrap_or_default()
            },
            Message::LocalFilesScanned,
        )
    }

    pub(super) fn on_local_files_scanned(
        &mut self,
        result: native::LocalScanResult,
    ) -> Task<Message> {
        self.local.apply_scan(result, &self.config.local_dirs);
        if std::mem::take(&mut self.local.rescan_again) {
            return self.rescan_local_files();
        }
        if self.finder.open {
            self.rebuild_finder_items();
        }
        if self.nav.screen == Screen::LocalFiles {
            self.fetch_missing_local_covers()
        } else {
            Task::none()
        }
    }

    pub(super) fn view_local_files(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();

        if self.config.local_dirs.is_empty() {
            let empty_card = container(
                column![
                    text("Local Files").size(20),
                    text("Play audio files directly from folders on this computer. Local files are kept separate from your Navidrome library.")
                        .size(13)
                        .color(muted),
                    row![
                        button(text("Add folder…").size(13))
                            .style(theme::play_pill)
                            .padding([8, 16])
                            .on_press_maybe((!self.local.picker_busy).then_some(Message::PickLocalDir)),
                        button(text("Open Settings").size(13))
                            .style(theme::subtle_button)
                            .padding([8, 16])
                            .on_press(Message::SwitchScreen(Screen::Settings)),
                    ]
                    .spacing(10),
                ]
                .spacing(12),
            )
            .padding(22)
            .width(Fill)
            .style(theme::card);

            return column![empty_card]
                .spacing(12)
                .width(Fill)
                .height(Fill)
                .into();
        }

        if let Some((artist, album)) = &self.local.selected_album {
            return self.view_local_album_detail(artist, album);
        }
        if let Some(folder) = &self.local.selected_folder {
            return self.view_local_folder_detail(folder);
        }

        let filter_trimmed = self.local.filter.trim();
        let filtering = !filter_trimmed.is_empty();
        let (pool, albums, album_count): (
            &Arc<[Track]>,
            &[crate::app::state::CachedLocalAlbum],
            usize,
        ) = if filtering {
            (
                &self.local.filtered_pool,
                &self.local.filtered_albums,
                self.local.filtered_albums.len(),
            )
        } else {
            (
                &self.local.songs_pool,
                &self.local.cached_albums,
                self.local.album_count,
            )
        };

        let summary = if self.local.scanning {
            "Scanning local folders…".to_string()
        } else {
            format!(
                "{} songs · {} albums · {} folders",
                pool.len(),
                album_count,
                self.config.local_dirs.len()
            )
        };

        let header = push_play_buttons(
            row![
                column![
                    text("Local Files").size(22),
                    text(summary).size(12).color(muted),
                ]
                .spacing(2)
                .width(Fill)
            ],
            "Play all",
            pool,
        )
        .push(
            button(
                text(if self.local.scanning {
                    "Scanning…"
                } else {
                    "Rescan"
                })
                .size(13),
            )
            .style(theme::subtle_button)
            .padding([7, 14])
            .on_press_maybe((!self.local.scanning).then_some(Message::RescanLocalFiles)),
        )
        .push(
            button(text("Folders").size(13))
                .style(theme::subtle_button)
                .padding([7, 14])
                .on_press(Message::SwitchScreen(Screen::Settings)),
        )
        .spacing(8)
        .align_y(Alignment::Center);

        let tabs = row![
            local_tab_btn("Songs", LocalTab::Songs, self.local.tab == LocalTab::Songs),
            local_tab_btn(
                "Albums",
                LocalTab::Albums,
                self.local.tab == LocalTab::Albums
            ),
            local_tab_btn(
                "Folders",
                LocalTab::Folders,
                self.local.tab == LocalTab::Folders
            ),
            space::horizontal().width(10),
            text_input("Filter local files…", &self.local.filter)
                .on_input(Message::LocalFilterChanged)
                .style(theme::search_input)
                .size(13)
                .padding([6, 10])
                .width(240),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let mut body = Column::new().spacing(8).width(Fill);
        for warning in &self.local.warnings {
            body = body.push(text(warning).size(12).color(theme.palette().danger));
        }
        if let Some(err) = &self.local.picker_error {
            body = body.push(text(err).size(12).color(theme.palette().danger));
        }

        match self.local.tab {
            LocalTab::Songs => {
                if pool.is_empty() && !self.local.scanning {
                    body = body.push(
                        text(if self.local.tracks.is_empty() {
                            "No audio files found in your configured local folders."
                        } else {
                            "No local songs match your filter."
                        })
                        .size(14)
                        .color(muted),
                    );
                } else {
                    body = body.push(self.view_local_track_list(pool));
                }
            }
            LocalTab::Albums => {
                if albums.is_empty() && !self.local.scanning {
                    body = body.push(text("No local albums found.").size(14).color(muted));
                } else {
                    let cols = crate::app::format::grid_columns(self.window.width);
                    let rows: Vec<&[crate::app::state::CachedLocalAlbum]> =
                        albums.chunks(cols).collect();
                    let render_row = |chunk: &[crate::app::state::CachedLocalAlbum]| {
                        let mut grid_row = Row::new().spacing(12);
                        for album in chunk {
                            let cover_btn = button(self.cover_thumb(album.cover.as_deref(), 148.0))
                                .style(theme::ghost_button)
                                .padding(0)
                                .on_press(Message::OpenLocalAlbum(
                                    album.artist.clone(),
                                    album.title.clone(),
                                ));
                            let sub = format!("{} · {} tracks", album.artist, album.pool.len());
                            let card_col = column![
                                cover_btn,
                                one_line(album.title.clone()).size(14),
                                one_line(sub).size(12).color(muted),
                                row![
                                    button(text("Open").size(12))
                                        .style(theme::subtle_button)
                                        .padding([4, 9])
                                        .on_press(Message::OpenLocalAlbum(
                                            album.artist.clone(),
                                            album.title.clone(),
                                        )),
                                    button(text("Play").size(12))
                                        .style(theme::play_pill)
                                        .padding([4, 11])
                                        .on_press_maybe((!album.pool.is_empty()).then(|| {
                                            Message::PlayTracks(Arc::clone(&album.pool), 0)
                                        })),
                                ]
                                .spacing(6),
                            ]
                            .spacing(6)
                            .align_x(Alignment::Start);
                            grid_row = grid_row.push(
                                container(card_col)
                                    .width(Fill)
                                    .height(248.0)
                                    .padding(10)
                                    .style(theme::album_tile),
                            );
                        }
                        for _ in chunk.len()..cols {
                            grid_row = grid_row.push(space::horizontal().width(Fill));
                        }
                        grid_row
                    };
                    if rows.len() > 30 {
                        let win = visible_window(
                            rows.len(),
                            256.0,
                            0.0,
                            self.local.local_scroll,
                            self.window.height,
                            4,
                        );
                        let mut visible = Column::new().spacing(8).width(Fill);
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
                }
            }
            LocalTab::Folders => {
                for folder in &self.local.cached_folders {
                    let row_card = container(
                        row![
                            column![
                                one_line(folder.dir.clone()).size(14),
                                text(format!("{} songs", folder.count))
                                    .size(12)
                                    .color(muted),
                            ]
                            .spacing(2)
                            .width(Fill),
                            button(text("Open").size(12))
                                .style(theme::subtle_button)
                                .padding([5, 10])
                                .on_press(Message::OpenLocalFolder(folder.dir.clone())),
                            button(text("Play").size(12))
                                .style(theme::play_pill)
                                .padding([5, 12])
                                .on_press_maybe(
                                    (!folder.pool.is_empty())
                                        .then(|| Message::PlayTracks(Arc::clone(&folder.pool), 0))
                                ),
                            button(text("Shuffle").size(12))
                                .style(theme::subtle_button)
                                .padding([5, 10])
                                .on_press_maybe(
                                    (!folder.pool.is_empty())
                                        .then(|| Message::PlayShuffled(Arc::clone(&folder.pool))),
                                ),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .padding([10, 14])
                    .style(theme::card);
                    body = body.push(row_card);
                }
            }
        }

        let _ = accent;
        column![header, tabs, local_scroller(body)]
            .spacing(12)
            .width(Fill)
            .height(Fill)
            .into()
    }

    fn view_local_album_detail(&self, artist: &str, album_title: &str) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let Some(group) = self.local.find_album(artist, album_title) else {
            return column![
                button(text("← Back").size(13))
                    .style(theme::subtle_button)
                    .padding([6, 12])
                    .on_press(Message::LocalBackToList),
                text("Album no longer present in local folders.")
                    .size(14)
                    .color(muted),
            ]
            .spacing(12)
            .into();
        };

        let pool = &group.pool;
        let header = push_play_buttons(
            row![
                button(text("← Back").size(13))
                    .style(theme::subtle_button)
                    .padding([6, 12])
                    .on_press(Message::LocalBackToList),
                self.cover_thumb(group.cover.as_deref(), 56.0),
                column![
                    text(group.title.clone()).size(20),
                    text(format!("{} · {} tracks", group.artist, pool.len()))
                        .size(12)
                        .color(muted),
                ]
                .spacing(2)
                .width(Fill),
            ],
            "Play",
            pool,
        )
        .spacing(10)
        .align_y(Alignment::Center);

        let mut list = Column::new().spacing(8).width(Fill);
        for (idx, track) in pool.iter().enumerate() {
            list = list.push(self.view_local_track_row(track, Some(idx + 1), idx, pool));
        }

        column![header, local_scroller(list)]
            .spacing(12)
            .width(Fill)
            .height(Fill)
            .into()
    }

    fn view_local_folder_detail(&self, folder: &str) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let empty: Arc<[Track]> = Arc::from([]);
        let pool = self
            .local
            .cached_folders
            .iter()
            .find(|f| f.dir == folder)
            .map_or(&empty, |f| &f.pool);

        let header = push_play_buttons(
            row![
                button(text("← Back").size(13))
                    .style(theme::subtle_button)
                    .padding([6, 12])
                    .on_press(Message::LocalBackToList),
                column![
                    one_line(folder.to_string()).size(18),
                    text(format!("{} songs", pool.len())).size(12).color(muted),
                ]
                .spacing(2)
                .width(Fill),
            ],
            "Play",
            pool,
        )
        .spacing(10)
        .align_y(Alignment::Center);

        let list = if pool.is_empty() {
            Column::new()
                .spacing(8)
                .width(Fill)
                .push(text("No audio files in this folder.").size(14).color(muted))
        } else {
            self.view_local_track_list(pool)
        };

        column![header, local_scroller(list)]
            .spacing(12)
            .width(Fill)
            .height(Fill)
            .into()
    }

    fn view_local_track_list<'a>(&'a self, pool: &Arc<[Track]>) -> Column<'a, Message> {
        let mut list = Column::new().spacing(8).width(Fill);
        if pool.len() > VIRTUALIZE_THRESHOLD {
            let win = visible_window(
                pool.len(),
                68.0,
                0.0,
                self.local.local_scroll,
                self.window.height,
                OVERSCAN_ROWS,
            );
            let mut visible = Column::new().spacing(8).width(Fill);
            for (offset, track) in pool[win.start..win.end].iter().enumerate() {
                let idx = win.start + offset;
                visible = visible.push(self.view_local_track_row(track, None, idx, pool));
            }
            let mut wrapped = Column::new().spacing(0).width(Fill);
            if win.top_spacer > 0.0 {
                wrapped = wrapped.push(space().height(win.top_spacer));
            }
            wrapped = wrapped.push(visible);
            if win.bottom_spacer > 0.0 {
                wrapped = wrapped.push(space().height(win.bottom_spacer));
            }
            list = list.push(wrapped);
        } else {
            for (idx, track) in pool.iter().enumerate() {
                list = list.push(self.view_local_track_row(track, None, idx, pool));
            }
        }
        list
    }

    fn view_local_track_row(
        &self,
        track: &Track,
        number: Option<usize>,
        index: usize,
        pool: &Arc<[Track]>,
    ) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let playing_this = self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.track.track_id == track.track_id);
        let duration = track.duration.map(format_time).unwrap_or_default();

        let mut subline = row![
            button(one_line(track.artist.clone()).size(12))
                .style(theme::link_button)
                .padding(0)
                .on_press(Message::LocalFilterChanged(track.artist.clone())),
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
                    .on_press(Message::OpenLocalAlbum(track.artist.clone(), album.clone())),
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
        let title_widget = if playing_this {
            title_label.font(theme::BOLD_FONT)
        } else {
            title_label
        };

        track_row = track_row
            .push(self.cover_thumb(track.cover.as_deref(), 42.0))
            .push(column![title_widget, subline].spacing(2).width(Fill))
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
                .on_press(Message::PlayTracks(Arc::clone(pool), index)),
            )
            .push(
                button(text("Next").size(12))
                    .style(theme::subtle_button)
                    .padding([5, 9])
                    .on_press(Message::EnqueueTrack(track.clone(), true)),
            )
            .push(
                button(text("+Q").size(12))
                    .style(theme::subtle_button)
                    .padding([5, 9])
                    .on_press(Message::EnqueueTrack(track.clone(), false)),
            );

        container(track_row)
            .height(60.0)
            .padding([6, 10])
            .style(theme::card)
            .into()
    }
}

fn local_tab_btn<'a>(label: &'a str, tab: LocalTab, active: bool) -> Element<'a, Message> {
    button(text(label).size(13))
        .style(theme::nav_button(active))
        .padding([6, 12])
        .on_press(Message::LocalTabChanged(tab))
        .into()
}

fn push_play_buttons<'a>(
    header: Row<'a, Message>,
    play_label: &'a str,
    pool: &Arc<[Track]>,
) -> Row<'a, Message> {
    header
        .push(
            button(text(play_label).size(13))
                .style(theme::play_pill)
                .padding([7, 14])
                .on_press_maybe(
                    (!pool.is_empty()).then(|| Message::PlayTracks(Arc::clone(pool), 0)),
                ),
        )
        .push(
            button(text("Shuffle").size(13))
                .style(theme::subtle_button)
                .padding([7, 14])
                .on_press_maybe(
                    (!pool.is_empty()).then(|| Message::PlayShuffled(Arc::clone(pool))),
                ),
        )
}

fn local_scroller<'a>(list: Column<'a, Message>) -> Element<'a, Message> {
    smooth_scroll(
        scrollable(list)
            .id(App::local_scroll_id())
            .on_scroll(|vp| Message::LocalScrolled(vp.absolute_offset().y, vp.bounds().height))
            .height(Fill),
    )
}

#[cfg(test)]
mod tests {
    use super::{filter_local_tracks, group_local_albums, normalize_local_dir};
    use crate::app::state::LocalLibraryState;
    use soundscape_core::native::{LocalScanResult, LocalTrack, Track};

    fn local_entry(
        folder: &str,
        artist: &str,
        album: Option<&str>,
        title: &str,
        track_number: Option<u32>,
    ) -> LocalTrack {
        let path = format!("{folder}/{title}.flac");
        LocalTrack {
            track: Track {
                track_id: format!("local:{path}"),
                song_id: None,
                title: title.into(),
                artist: artist.into(),
                album: album.map(str::to_string),
                album_id: None,
                cover: None,
                gain: None,
                duration: Some(120.0),
                local_path: Some(path),
            },
            album_tagged: album.is_some(),
            album_artist: None,
            folder: folder.into(),
            file_name: format!("{title}.flac"),
            disc_number: Some(1),
            track_number,
        }
    }

    #[test]
    fn normalizes_and_groups_local_library() {
        assert_eq!(
            normalize_local_dir("  /music/  ").as_deref(),
            Some("/music")
        );
        assert_eq!(normalize_local_dir("   "), None);

        let tracks = vec![
            local_entry("/music", "Artist B", Some("Beta"), "Two", Some(2)),
            local_entry("/music", "Artist B", Some("Beta"), "One", Some(1)),
            local_entry("/music", "Artist A", None, "Single", None),
        ];

        let filtered = filter_local_tracks(&tracks, "beta");
        assert_eq!(filtered.len(), 2);

        let all: Vec<&LocalTrack> = tracks.iter().collect();
        let albums = group_local_albums(&all);
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].title, "Beta");
        assert_eq!(albums[0].tracks[0].track.title, "One");
        assert_eq!(albums[0].tracks[1].track.title, "Two");

        let mut state = LocalLibraryState::default();
        let dirs = vec!["/music".to_string()];
        state.apply_scan(
            LocalScanResult {
                tracks,
                dir_counts: vec![("/music".into(), 3)],
                warnings: Vec::new(),
            },
            &dirs,
        );
        assert_eq!(state.cached_albums.len(), 1);
        assert_eq!(state.cached_folders.len(), 1);
        assert_eq!(state.cached_folders[0].pool.len(), 3);
        state.filter = "beta".into();
        state.rebuild_filter_cache();
        assert_eq!(state.filtered_pool.len(), 2);
        assert_eq!(state.filtered_albums.len(), 1);
    }

    fn scanned(tracks: Vec<LocalTrack>) -> LocalLibraryState {
        let mut state = LocalLibraryState::default();
        state.apply_scan(
            LocalScanResult {
                tracks,
                dir_counts: Vec::new(),
                warnings: Vec::new(),
            },
            &[],
        );
        state
    }

    fn album_tiles(state: &LocalLibraryState) -> Vec<(&str, usize)> {
        state
            .cached_albums
            .iter()
            .map(|album| (album.artist.as_str(), album.pool.len()))
            .collect()
    }

    #[test]
    fn albums_with_guests_stay_whole_and_open_from_any_song() {
        let mut state = scanned(vec![
            local_entry("/m/x", "Xenia feat. Yan", Some("Hits"), "One", Some(1)),
            local_entry("/m/x", "Xenia", Some("Hits"), "Two", Some(2)),
            local_entry("/m/z", "Zed", Some("Hits"), "Three", Some(1)),
            local_entry("/m/v", "Ann", Some("Mix"), "Four", Some(1)),
            local_entry("/m/v", "Bob", Some("Mix"), "Five", Some(2)),
        ]);
        assert_eq!(
            album_tiles(&state),
            [("Various Artists", 2), ("Xenia", 2), ("Zed", 1)]
        );
        let found = |artist, title| state.find_album(artist, title).map(|a| a.artist.as_str());
        assert_eq!(found("Xenia feat. Yan", "Hits"), Some("Xenia"));
        assert_eq!(found("Bob", "Mix"), Some("Various Artists"));
        assert_eq!(found("Bob", "Hits"), None);

        state.filter = "Four".into();
        state.rebuild_filter_cache();
        assert_eq!(state.filtered_albums[0].artist, "Various Artists");
    }

    #[test]
    fn album_artist_tags_win_and_same_titles_in_one_folder_stay_apart() {
        let mut first = local_entry("/m/a/CD1", "Guest", Some("Live"), "One", Some(1));
        first.album_artist = Some("Band".into());
        let mut second = local_entry("/m/a/CD2", "Other", Some("Live"), "Two", Some(1));
        second.album_artist = Some("Band".into());
        let state = scanned(vec![
            first,
            second,
            local_entry("/m/flat", "Ann", Some("Hits"), "Three", Some(1)),
            local_entry("/m/flat", "Bob", Some("Hits"), "Four", Some(1)),
        ]);
        assert_eq!(album_tiles(&state), [("Ann", 1), ("Band", 2), ("Bob", 1)]);
    }

    fn tagged(mut entry: LocalTrack, album_artist: &str) -> LocalTrack {
        entry.album_artist = Some(album_artist.into());
        entry
    }

    #[test]
    fn an_album_artist_tag_names_only_its_own_release() {
        let hits = |artist, title, number| {
            local_entry("/m", artist, Some("Greatest Hits"), title, Some(number))
        };
        let state = scanned(vec![
            tagged(hits("Queen", "Bohemian Rhapsody", 1), "Queen"),
            hits("ABBA", "SOS", 1),
            hits("Queen feat. Bowie", "Under Pressure", 2),
            hits("ABBA", "Waterloo", 2),
        ]);
        assert_eq!(album_tiles(&state), [("ABBA", 2), ("Queen", 2)]);

        let mix = |artist, title, number| {
            local_entry("/m", artist, Some("Fabric 1"), title, Some(number))
        };
        let mut state = scanned(vec![
            tagged(mix("Bob", "One", 1), "DJ Koze"),
            mix("Ann", "Two", 2),
        ]);
        assert_eq!(album_tiles(&state), [("DJ Koze", 2)]);
        state.filter = "dj koze".into();
        state.rebuild_filter_cache();
        assert_eq!(state.filtered_pool.len(), 2);
        assert_eq!(state.filtered_albums.len(), 1);
    }

    #[test]
    fn loose_songs_are_not_named_by_a_tagged_neighbour() {
        let loose = |artist, title, number| {
            let mut entry = local_entry("/m/new", artist, Some("new"), title, Some(number));
            entry.album_tagged = false;
            entry
        };
        let state = scanned(vec![
            tagged(loose("Bob", "One", 1), "DJ Koze"),
            loose("Ann", "Two", 2),
            loose("Bob", "Three", 2),
        ]);
        assert_eq!(
            album_tiles(&state),
            [("Ann", 1), ("Bob", 1), ("DJ Koze", 1)]
        );
    }

    #[test]
    fn the_majority_artist_names_an_untagged_album() {
        let song =
            |artist, title, number| local_entry("/m/gnx", artist, Some("GNX"), title, Some(number));
        let state = scanned(vec![
            song("Kendrick Lamar", "One", 1),
            song("SZA", "Two", 2),
            song("Kendrick Lamar", "Three", 3),
        ]);
        assert_eq!(album_tiles(&state), [("Kendrick Lamar", 3)]);
        let found = state.find_album("SZA", "GNX").map(|a| a.artist.as_str());
        assert_eq!(found, Some("Kendrick Lamar"));
    }

    #[test]
    fn normalizes_windows_drive_roots_without_stripping_separator() {
        assert_eq!(super::normalize_local_dir(r"E:\").as_deref(), Some(r"E:\"));
        assert_eq!(super::normalize_local_dir("E:/").as_deref(), Some("E:/"));
        assert_eq!(super::normalize_local_dir("E:").as_deref(), Some(r"E:\"));
        assert_eq!(
            super::normalize_local_dir(r"E:\Music\").as_deref(),
            Some(r"E:\Music")
        );
        assert_eq!(super::normalize_local_dir("/").as_deref(), Some("/"));
        assert_eq!(
            super::normalize_local_dir("/music/").as_deref(),
            Some("/music")
        );
    }
}
