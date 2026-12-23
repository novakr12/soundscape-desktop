use crate::api::{self, LibraryItem};
use crate::app::{App, Message};
use crate::covers;
use crate::virtual_list::{OVERSCAN_ROWS, VIRTUALIZE_THRESHOLD, visible_window};
use iced::Task;
use soundscape_core::native::{Track, is_local_cover_key};
use std::collections::HashSet;

const MAX_IN_FLIGHT_COVERS: usize = 12;

impl App {
    pub(super) fn fetch_visible_track_covers(
        &mut self,
        tracks: &[Track],
        start: usize,
        end: usize,
    ) -> Task<Message> {
        let s = start.min(tracks.len());
        let e = end.min(tracks.len());
        if s >= e {
            return Task::none();
        }
        let keys: Vec<String> = tracks[s..e]
            .iter()
            .filter_map(|t| t.cover.clone())
            .collect();
        self.request_cover_batch(keys)
    }

    pub(super) fn library_grid_window(
        &self,
        scroll: crate::app::ListScroll,
    ) -> Option<(usize, usize)> {
        let page = self.nav.page.as_ref()?;
        let is_album_grid = matches!(
            self.nav.current_node.as_str(),
            "albums:added" | "albums:played" | "albums:album"
        );
        if !is_album_grid
            || !self.nav.page_songs.is_empty()
            || page.items.is_empty()
            || !page
                .items
                .iter()
                .all(|item| matches!(item, LibraryItem::Folder { .. }))
        {
            return None;
        }
        let cols = crate::app::format::grid_columns(self.window.width);
        let row_count = page.items.len().div_ceil(cols);
        let win = visible_window(row_count, 258.0, 0.0, scroll, self.window.height, 4);
        Some((win.start * cols, (win.end * cols).min(page.items.len())))
    }

    pub(super) fn fetch_missing_page_covers(&mut self) -> Task<Message> {
        if let Some((start, end)) = self.library_grid_window(self.nav.library_scroll) {
            let keys: Vec<String> = self
                .nav
                .page
                .as_ref()
                .into_iter()
                .flat_map(|page| page.items[start..end].iter())
                .filter_map(|item| match item {
                    LibraryItem::Folder { cover, .. } => cover.clone(),
                    LibraryItem::Song { track } => track.cover.clone(),
                })
                .collect();
            return self.request_cover_batch(keys);
        }
        if let Some(page) = &self.nav.page
            && page.items.len() > VIRTUALIZE_THRESHOLD
            && page.items.len() == self.nav.page_songs.len()
        {
            let header_h = if self.nav.current_node.starts_with("album:")
                || super::playlists::playlist_id_from_node(&self.nav.current_node).is_some()
                || self.nav.current_node.starts_with("library:")
            {
                170.0
            } else {
                0.0
            };
            let win = visible_window(
                self.nav.page_songs.len(),
                70.0,
                header_h,
                self.nav.library_scroll,
                self.window.height,
                OVERSCAN_ROWS,
            );
            let keys: Vec<String> = self.nav.page_songs[win.start..win.end]
                .iter()
                .filter_map(|t| t.cover.clone())
                .collect();
            return self.request_cover_batch(keys);
        }
        let mut keys = Vec::new();
        if let Some(page) = &self.nav.page {
            for item in &page.items {
                let cover = match item {
                    LibraryItem::Folder { cover, .. } => cover.as_deref(),
                    LibraryItem::Song { track } => track.cover.as_deref(),
                };
                if let Some(k) = cover {
                    keys.push(k.to_string());
                }
            }
        }
        self.request_cover_batch(keys)
    }

    pub(super) fn fetch_missing_finder_covers(&mut self) -> Task<Message> {
        let keys: Vec<String> = self
            .finder
            .items
            .iter()
            .filter_map(|item| item.cover.clone())
            .take(16)
            .collect();
        self.request_cover_batch(keys)
    }

    pub(super) fn fetch_missing_queue_covers(&mut self) -> Task<Message> {
        if self.queue_tracks.len() > VIRTUALIZE_THRESHOLD {
            let win = visible_window(
                self.queue_tracks.len(),
                66.0,
                0.0,
                self.queue_scroll,
                self.window.height,
                OVERSCAN_ROWS,
            );
            let keys: Vec<String> = self.queue_tracks[win.start..win.end]
                .iter()
                .filter_map(|t| t.cover.clone())
                .collect();
            return self.request_cover_batch(keys);
        }
        let keys: Vec<String> = self
            .queue_tracks
            .iter()
            .filter_map(|t| t.cover.clone())
            .collect();
        self.request_cover_batch(keys)
    }

    pub(super) fn fetch_missing_detail_covers(&mut self) -> Task<Message> {
        let mut keys = Vec::new();
        if let Some(d) = &self.nav.artist_detail {
            if let Some(c) = &d.cover {
                keys.push(c.clone());
            }
            for a in &d.albums {
                if let Some(c) = &a.cover {
                    keys.push(c.clone());
                }
            }
            for s in d.songs.iter() {
                if let Some(c) = &s.cover {
                    keys.push(c.clone());
                }
            }
        }
        if let Some(d) = &self.nav.album_detail {
            if let Some(c) = &d.cover {
                keys.push(c.clone());
            }
            for t in d.tracks.iter() {
                if let Some(c) = &t.cover {
                    keys.push(c.clone());
                }
            }
        }
        if let Some(d) = &self.nav.song_detail {
            if let Some(c) = &d.track.cover {
                keys.push(c.clone());
            }
            for r in d.related.iter() {
                if let Some(c) = &r.cover {
                    keys.push(c.clone());
                }
            }
        }
        self.request_cover_batch(keys)
    }

    pub(super) fn local_cover_window(&self, scroll: crate::app::ListScroll) -> (usize, usize) {
        if let Some((artist, album_title)) = &self.local.selected_album {
            let len = self
                .local
                .cached_albums
                .iter()
                .find(|g| {
                    g.artist.eq_ignore_ascii_case(artist)
                        && g.title.eq_ignore_ascii_case(album_title)
                })
                .map_or(0, |g| g.pool.len());
            return (0, len);
        }
        if let Some(folder) = &self.local.selected_folder {
            let len = self
                .local
                .cached_folders
                .iter()
                .find(|f| f.dir == *folder)
                .map_or(0, |f| f.pool.len());
            if len > VIRTUALIZE_THRESHOLD {
                let win = visible_window(len, 68.0, 0.0, scroll, self.window.height, OVERSCAN_ROWS);
                return (win.start, win.end);
            }
            return (0, len);
        }
        let filtering = !self.local.filter.trim().is_empty();
        match self.local.tab {
            crate::app::state::LocalTab::Songs => {
                let len = if filtering {
                    self.local.filtered_pool.len()
                } else {
                    self.local.songs_pool.len()
                };
                if len > VIRTUALIZE_THRESHOLD {
                    let win =
                        visible_window(len, 68.0, 0.0, scroll, self.window.height, OVERSCAN_ROWS);
                    (win.start, win.end)
                } else {
                    (0, len)
                }
            }
            crate::app::state::LocalTab::Albums => {
                let albums = if filtering {
                    &self.local.filtered_albums
                } else {
                    &self.local.cached_albums
                };
                let cols = crate::app::format::grid_columns(self.window.width);
                let row_count = albums.len().div_ceil(cols);
                if row_count > 30 {
                    let win = visible_window(row_count, 256.0, 0.0, scroll, self.window.height, 4);
                    (win.start * cols, (win.end * cols).min(albums.len()))
                } else {
                    (0, albums.len())
                }
            }
            crate::app::state::LocalTab::Folders => (0, 0),
        }
    }

    pub(super) fn fetch_missing_local_covers(&mut self) -> Task<Message> {
        let (start, end) = self.local_cover_window(self.local.local_scroll);
        if start >= end {
            return Task::none();
        }
        let filtering = !self.local.filter.trim().is_empty();
        let keys: Vec<String> = if let Some((artist, album_title)) = &self.local.selected_album {
            self.local
                .cached_albums
                .iter()
                .find(|g| {
                    g.artist.eq_ignore_ascii_case(artist)
                        && g.title.eq_ignore_ascii_case(album_title)
                })
                .map(|g| {
                    g.pool[start.min(g.pool.len())..end.min(g.pool.len())]
                        .iter()
                        .filter_map(|t| t.cover.clone())
                        .collect()
                })
                .unwrap_or_default()
        } else if let Some(folder) = &self.local.selected_folder {
            self.local
                .cached_folders
                .iter()
                .find(|f| f.dir == *folder)
                .map(|f| {
                    f.pool[start.min(f.pool.len())..end.min(f.pool.len())]
                        .iter()
                        .filter_map(|t| t.cover.clone())
                        .collect()
                })
                .unwrap_or_default()
        } else if self.local.tab == crate::app::state::LocalTab::Albums {
            let albums = if filtering {
                &self.local.filtered_albums
            } else {
                &self.local.cached_albums
            };
            albums[start.min(albums.len())..end.min(albums.len())]
                .iter()
                .filter_map(|a| a.cover.clone())
                .collect()
        } else {
            let pool = if filtering {
                &self.local.filtered_pool
            } else {
                &self.local.songs_pool
            };
            pool[start.min(pool.len())..end.min(pool.len())]
                .iter()
                .filter_map(|t| t.cover.clone())
                .collect()
        };
        self.request_cover_batch(keys)
    }

    pub(super) fn request_cover_batch(&mut self, keys: Vec<String>) -> Task<Message> {
        let mut queued: HashSet<String> = self.cover_queue.iter().cloned().collect();
        let mut added = 0usize;
        for key in keys {
            if key.is_empty() || self.covers.peek(&key).is_some() || !queued.insert(key.clone()) {
                continue;
            }
            self.cover_queue.push_back(key);
            added += 1;
            if added >= covers::MAX_COVERS {
                break;
            }
        }
        self.pump_cover_queue()
    }

    pub(super) fn pump_cover_queue(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        while self.covers.in_flight_count() < MAX_IN_FLIGHT_COVERS {
            let Some(key) = self.cover_queue.pop_front() else {
                break;
            };
            if let Some(task) = self.request_cover(&key) {
                tasks.push(task);
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn request_cover(&mut self, key: &str) -> Option<Task<Message>> {
        if self.covers.get(key).is_some() {
            return None;
        }
        if is_local_cover_key(key) {
            if !self.covers.request(key) {
                return None;
            }
            let owned = key.to_string();
            return Some(Task::perform(
                async move {
                    let decoded = api::load_local_cover_rgba(&owned).await;
                    (owned, decoded)
                },
                |(k, decoded)| Message::CoverLoaded(k, decoded),
            ));
        }
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return None;
        };
        if !self.covers.request(key) {
            return None;
        }
        let owned = key.to_string();
        Some(Task::perform(
            async move {
                let decoded = api::fetch_cover_rgba(&server_url, &tok, &owned).await;
                (owned, decoded)
            },
            |(k, decoded)| Message::CoverLoaded(k, decoded),
        ))
    }
}
