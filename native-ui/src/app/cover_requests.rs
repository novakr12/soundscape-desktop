use crate::api::{self, LibraryItem};
use crate::app::{App, Message};
use crate::covers;
use iced::Task;
use std::collections::HashSet;

const MAX_IN_FLIGHT_COVERS: usize = 12;

impl App {
    pub(super) fn fetch_missing_page_covers(&mut self) -> Task<Message> {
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
        let mut keys = Vec::new();
        for a in &self.finder.results.artists {
            if let Some(c) = &a.cover {
                keys.push(c.clone());
            }
        }
        for s in &self.finder.results.songs {
            if let Some(c) = &s.cover {
                keys.push(c.clone());
            }
        }
        for s in &self.finder.results.library {
            if let Some(c) = &s.cover {
                keys.push(c.clone());
            }
        }
        for a in &self.finder.results.albums {
            if let Some(c) = &a.cover {
                keys.push(c.clone());
            }
        }
        for t in &self.finder.library {
            if let Some(c) = &t.cover {
                keys.push(c.clone());
            }
        }
        self.request_cover_batch(keys)
    }

    pub(super) fn fetch_missing_queue_covers(&mut self) -> Task<Message> {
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
            for s in &d.songs {
                if let Some(c) = &s.cover {
                    keys.push(c.clone());
                }
            }
        }
        if let Some(d) = &self.nav.album_detail {
            if let Some(c) = &d.cover {
                keys.push(c.clone());
            }
            for t in &d.tracks {
                if let Some(c) = &t.cover {
                    keys.push(c.clone());
                }
            }
        }
        if let Some(d) = &self.nav.song_detail {
            if let Some(c) = &d.track.cover {
                keys.push(c.clone());
            }
            for r in &d.related {
                if let Some(c) = &r.cover {
                    keys.push(c.clone());
                }
            }
        }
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
