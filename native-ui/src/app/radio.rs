use crate::api::{self, ApiError, RadioSeed};
use crate::app::{App, Message, Screen};
use iced::Task;
use soundscape_core::native::{Command, Track};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

const RADIO_REFILL_AT: usize = 3;
const RADIO_REMEMBERS: usize = 500;
const RADIO_RETRY_SECS: u64 = 20;

pub(super) fn radio_exclusions(
    history: &[(String, Option<String>)],
    queue: &[Track],
) -> (Vec<String>, Vec<String>) {
    let total = history.len() + queue.len();
    let skip_first = total.saturating_sub(RADIO_REMEMBERS);
    let mut exclude = Vec::new();
    let mut skip_tracks = Vec::new();
    let mut seen_exclude = HashSet::new();
    let mut seen_tracks = HashSet::new();

    for (track_id, song_id) in history
        .iter()
        .map(|(tid, sid)| (tid.as_str(), sid.as_deref()))
        .chain(
            queue
                .iter()
                .map(|t| (t.track_id.as_str(), t.song_id.as_deref())),
        )
        .skip(skip_first)
    {
        if let Some(sid) = song_id
            && seen_exclude.insert(sid)
        {
            exclude.push(sid.to_string());
        }
        if seen_tracks.insert(track_id) {
            skip_tracks.push(track_id.to_string());
        }
    }

    (exclude, skip_tracks)
}

impl App {
    pub(super) fn stop_radio(&mut self) {
        self.radio.generation = self.radio.generation.wrapping_add(1);
        self.radio.active = None;
        self.radio.starting = false;
        self.radio.refilling = false;
        self.radio.history.clear();
        self.radio.retry_after = None;
    }

    fn record_radio_history(&mut self, tracks: &[Track]) {
        self.radio.history.extend(
            tracks
                .iter()
                .map(|track| (track.track_id.clone(), track.song_id.clone())),
        );
        if self.radio.history.len() > RADIO_REMEMBERS {
            let extra = self.radio.history.len() - RADIO_REMEMBERS;
            self.radio.history.drain(0..extra);
        }
    }

    pub(super) fn on_start_radio(&mut self, seed: RadioSeed) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            self.status_error = Some("Connect to Soundscape first.".into());
            return Task::none();
        };
        self.next_play_request();
        self.radio.generation = self.radio.generation.wrapping_add(1);
        let generation = self.radio.generation;
        self.radio.starting = true;
        self.radio.refilling = false;
        self.radio.retry_after = None;
        self.radio.gave_up_on = None;
        self.status_error = None;
        let req_seed = seed.clone();
        Task::perform(
            async move { api::fetch_radio(&server_url, &tok, &req_seed, &[], &[], false).await },
            move |result| Message::RadioStarted {
                generation,
                seed: seed.clone(),
                result,
            },
        )
    }

    pub(super) fn on_radio_started(
        &mut self,
        generation: u64,
        seed: RadioSeed,
        result: Result<Vec<Track>, ApiError>,
    ) -> Task<Message> {
        if generation != self.radio.generation {
            return Task::none();
        }
        self.radio.starting = false;
        match result {
            Ok(songs) => {
                if songs.is_empty() {
                    self.status_error =
                        Some("None of these songs are in your Navidrome yet.".into());
                    return Task::none();
                }
                self.signed_out = false;
                self.radio.history.clear();
                self.record_radio_history(&songs);
                self.radio.active = Some(seed);
                let tracks: Arc<[Track]> = songs.into();
                self.play_tracks_internal(tracks, 0, true)
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.status_error = Some(err.message().to_string());
                Task::none()
            }
        }
    }

    pub(super) fn maybe_refill_radio(&mut self) -> Task<Message> {
        if self.player.is_none()
            || self.signed_out
            || self.radio.starting
            || self.radio.refilling
            || self.queue_tracks.is_empty()
        {
            return Task::none();
        }
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        if self.queue_tracks.len().saturating_sub(self.queue_position) > RADIO_REFILL_AT {
            return Task::none();
        }
        if self
            .radio
            .retry_after
            .is_some_and(|retry_at| Instant::now() < retry_at)
        {
            return Task::none();
        }

        let seed = if let Some(active) = self.radio.active.clone() {
            active
        } else if self.config.autoplay
            && self.snapshot.as_ref().is_some_and(|s| s.repeat == "off")
            && let Some(cur) = self.snapshot.as_ref().map(|s| &s.track)
            && self.radio.gave_up_on.as_deref() != Some(cur.track_id.as_str())
        {
            let seed = RadioSeed::Track {
                track_id: cur.track_id.clone(),
                artist: cur.artist.clone(),
                title: Some(cur.title.clone()),
            };
            self.radio.active = Some(seed.clone());
            seed
        } else {
            return Task::none();
        };

        self.radio.refilling = true;
        self.radio.retry_after = None;
        let generation = self.radio.generation;
        let (exclude, skip_tracks) = radio_exclusions(&self.radio.history, &self.queue_tracks);
        let fallback_track = self.snapshot.as_ref().map(|s| s.track.clone());

        Task::perform(
            async move {
                let first =
                    api::fetch_radio(&server_url, &tok, &seed, &exclude, &skip_tracks, true)
                        .await?;
                if !first.is_empty() {
                    return Ok(first);
                }
                let Some(now) = fallback_track else {
                    return Ok(first);
                };
                let fallback_seed = RadioSeed::Track {
                    track_id: now.track_id,
                    artist: now.artist,
                    title: Some(now.title),
                };
                api::fetch_radio(
                    &server_url,
                    &tok,
                    &fallback_seed,
                    &exclude,
                    &skip_tracks,
                    true,
                )
                .await
            },
            move |result| Message::RadioRefilled { generation, result },
        )
    }

    pub(super) fn on_radio_refilled(
        &mut self,
        generation: u64,
        result: Result<Vec<Track>, ApiError>,
    ) -> Task<Message> {
        if generation != self.radio.generation {
            return Task::none();
        }
        self.radio.refilling = false;
        match result {
            Ok(songs) => {
                if songs.is_empty() {
                    self.radio.gave_up_on =
                        self.snapshot.as_ref().map(|s| s.track.track_id.clone());
                    self.stop_radio();
                    return Task::none();
                }
                self.radio.gave_up_on = None;
                let existing = self.queue_tracks.clone();
                self.record_radio_history(&existing);
                self.record_radio_history(&songs);
                self.queue_tracks.extend(songs.iter().cloned());
                self.send_command(Command::AppendRadio(songs));
                self.radio.retry_after = Some(Instant::now() + Duration::from_secs(2));
                if self.nav.screen == Screen::Queue {
                    return self.fetch_missing_queue_covers();
                }
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                    self.stop_radio();
                } else {
                    self.radio.retry_after =
                        Some(Instant::now() + Duration::from_secs(RADIO_RETRY_SECS));
                }
            }
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::radio_exclusions;
    use soundscape_core::native::Track;

    fn sample(id: &str, song_id: Option<&str>) -> Track {
        Track {
            track_id: id.into(),
            song_id: song_id.map(str::to_string),
            title: id.into(),
            artist: "Band".into(),
            album: None,
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        }
    }

    #[test]
    fn collects_deduplicated_radio_exclusions() {
        let history = vec![
            ("band-one".into(), Some("nd-1".into())),
            ("band-two".into(), None),
        ];
        let queue = vec![
            sample("band-one", Some("nd-1")),
            sample("band-three", Some("nd-3")),
        ];
        let (exclude, skip) = radio_exclusions(&history, &queue);
        assert_eq!(exclude, vec!["nd-1", "nd-3"]);
        assert_eq!(skip, vec!["band-one", "band-two", "band-three"]);
    }
}
