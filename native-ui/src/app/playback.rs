use crate::api::{self, ApiError, HandedTrack, LyricsState, RemoteCommand};
use crate::app::{App, Message, Screen};
use crate::desktop::DesktopAction;
use iced::widget::operation;
use iced::{Task, window};
use soundscape_core::host::async_runtime;
use soundscape_core::media::Preview;
use soundscape_core::native::{self, Command, Handover, Player, SleepRequest, Track};
use soundscape_core::submit::{self, Listen};
use soundscape_core::{keyring, native_link, scrobble};
use std::sync::Arc;

pub(super) fn track_meta_stale(
    current_track_id: Option<&str>,
    lyrics_track_id: Option<&str>,
    waveform_track_id: Option<&str>,
    loved_track_id: Option<&str>,
) -> bool {
    let Some(current) = current_track_id else {
        return false;
    };
    lyrics_track_id != Some(current)
        || waveform_track_id != Some(current)
        || loved_track_id != Some(current)
}

pub(super) fn should_apply_lyrics(
    current_gen: u64,
    expected_track_id: Option<&str>,
    snapshot_track_id: Option<&str>,
    response_gen: u64,
    response_track_id: &str,
) -> bool {
    response_gen == current_gen
        && expected_track_id == Some(response_track_id)
        && snapshot_track_id == Some(response_track_id)
}

impl App {
    pub(super) fn on_play_tracks(
        &mut self,
        tracks: Arc<[Track]>,
        position: usize,
    ) -> Task<Message> {
        self.play_tracks_internal(tracks, position, false)
    }

    pub(super) fn play_tracks_internal(
        &mut self,
        tracks: Arc<[Track]>,
        position: usize,
        keep_radio: bool,
    ) -> Task<Message> {
        if tracks.is_empty() {
            return Task::none();
        }
        if !keep_radio {
            self.stop_radio();
        }
        let pos = position.min(tracks.len() - 1);
        let handover = Handover {
            tracks: tracks.to_vec(),
            position: pos,
            time: 0.0,
            playing: true,
            volume: self.playback.volume,
            muted: self.playback.muted,
            levelling: self.playback.levelling,
            repeat: self
                .snapshot
                .as_ref()
                .map_or_else(|| "off".into(), |s| s.repeat.clone()),
            crossfade: self.playback.crossfade,
            stream_quality: self.config.stream_quality,
            shuffle: false,
            restored: false,
            unshuffled: None,
            visualizer: self.playback.visualizer,
            equalizer: self.playback.equalizer,
        };
        match self.start_player(handover) {
            Ok(()) => {
                self.status_error = None;
                self.persist_queue();
                let mut tasks = self.refresh_current_track_meta();
                tasks.push(self.schedule_device_report());
                return Task::batch(tasks);
            }
            Err(err) => {
                self.status_error = Some(err);
            }
        }
        Task::none()
    }

    pub(super) fn on_clear_queue(&mut self) -> Task<Message> {
        self.stop_radio();
        self.radio.gave_up_on = None;
        self.player = None;
        self.snapshot = None;
        self.queue_tracks.clear();
        self.queue_position = 0;
        self.queue_version = 0;
        self.queue_scroll.reset();
        self.extras.reset_waveform(false);
        self.extras.loved_track_id = None;
        self.extras.loved = false;
        self.lyrics.reset_track(None, LyricsState::Idle);
        self.covers.pin(None);
        self.sync_dynamic_accent();
        native_link::clear_saved_queue(&self.dir);
        self.schedule_device_report()
    }

    pub(super) fn on_toggle_love(&mut self) -> Task<Message> {
        let (Some(server_url), Some(tok), Some(snapshot)) = (
            self.server.clone(),
            self.token.clone(),
            self.snapshot.clone(),
        ) else {
            return Task::none();
        };
        let next = !self.extras.loved;
        self.extras.loved = next;
        if next {
            self.extras.love_taps += 1;
        }
        let id = snapshot.track.track_id.clone();
        let artist = snapshot.track.artist;
        let title = snapshot.track.title;
        Task::perform(
            async move { api::set_loved(&server_url, &tok, &artist, &title, next).await },
            move |res| Message::LoveSaved(id.clone(), next, res),
        )
    }

    pub(super) fn on_love_saved(
        &mut self,
        track_id: String,
        wanted: bool,
        result: Result<bool, ApiError>,
    ) -> Task<Message> {
        if self.extras.loved_track_id.as_deref() == Some(track_id.as_str()) {
            match result {
                Ok(loved) => self.extras.loved = loved,
                Err(err) => {
                    self.extras.loved = !wanted;
                    if err.is_signed_out() {
                        self.signed_out = true;
                    }
                    self.status_error = Some(err.message().to_string());
                }
            }
        }
        Task::none()
    }

    pub(super) fn on_tick(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();

        for action in self.desktop.drain() {
            if matches!(action, DesktopAction::Quit) {
                return self.quit_app();
            }
            tasks.push(self.handle_desktop_action(action));
        }

        if self.player.is_some() {
            self.sync_queue_from_player();
            tasks.extend(self.ensure_current_track_meta());
            self.save_counter = self.save_counter.wrapping_add(1);
            if self.save_counter.is_multiple_of(30) {
                self.persist_queue();
                self.flush_window_size();
            }
            tasks.push(self.maybe_refill_radio());
        } else {
            self.save_counter = self.save_counter.wrapping_add(1);
            if self.save_counter.is_multiple_of(20) {
                self.flush_window_size();
            }
        }

        tasks.push(self.sync_lyrics_focus(std::time::Instant::now(), false));

        let preview = self.current_preview();
        self.desktop.sync(
            preview,
            self.extras.loved,
            self.server.as_ref(),
            self.token.as_deref(),
        );
        self.scrobble_status = self.desktop.scrobbler_status();

        if self.playlists.notice_ticks > 0 {
            self.playlists.notice_ticks -= 1;
            if self.playlists.notice_ticks == 0 {
                self.playlists.notice = None;
            }
        }

        if self.server.is_some() && self.token.is_some() && !self.signed_out {
            let next_key = native_link::change_key(self.snapshot.as_ref());
            if self
                .devices
                .last_report_key
                .as_ref()
                .is_some_and(|prev| *prev != next_key)
            {
                self.devices.last_report_key = Some(next_key);
                tasks.push(self.schedule_device_report());
            }
            self.devices.sync_ticks = self.devices.sync_ticks.wrapping_add(1);
            let threshold = if self.nav.screen == Screen::Devices {
                20
            } else {
                120
            };
            if self.devices.sync_ticks >= threshold {
                self.devices.sync_ticks = 0;
                tasks.push(self.update(Message::DevicePollTick));
            }

            self.social.sync_ticks = self.social.sync_ticks.wrapping_add(1);
            if self.social.sync_ticks >= 180 {
                self.social.sync_ticks = 0;
                tasks.push(self.update(Message::SocialPollTick));
            }
        }

        Task::batch(tasks)
    }

    pub(super) fn start_player(&mut self, mut handover: Handover) -> Result<(), String> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Err("Connect to Soundscape first.".into());
        };
        self.offline.store.hydrate_tracks(&mut handover.tracks);
        self.player = None;
        let listen_queue = self.desktop.listen_queue();
        let report_server = server_url.clone();
        let report_token = tok.clone();
        let report: native::Report = Box::new(move |kind, track| {
            let server = report_server.clone();
            let token = report_token.clone();
            let length_ms = track
                .duration
                .filter(|d| d.is_finite() && *d > 0.0)
                .map(|d| (d * 1000.0).round() as u64);
            let scrobble_track = scrobble::Track {
                artist: track.artist,
                title: track.title,
                album: track.album,
                length_ms,
            };
            let player_name = "Soundscape Native";
            if kind == "now-playing" {
                async_runtime::spawn(async move {
                    let _ =
                        submit::now_playing(&server, &token, &scrobble_track, player_name).await;
                });
            } else {
                listen_queue.push(Listen {
                    listened_at: soundscape_core::config::now_seconds(),
                    track: scrobble_track,
                    player: player_name.into(),
                });
            }
        });

        let player = native::start(server_url, tok, handover, report)?;
        self.snapshot = player.snapshot();
        self.queue_tracks = player.queue_tracks();
        self.queue_version = player.queue_version();
        self.queue_position = player.queue_position();
        self.player = Some(player);
        Ok(())
    }

    pub(super) fn send_command(&self, command: Command) {
        if let Some(player) = &self.player {
            player.send(command);
        }
    }

    pub(super) fn sync_queue_from_player(&mut self) {
        if let Some(player) = &self.player {
            self.snapshot = player.snapshot();
            self.queue_position = player.queue_position();
            let ver = player.queue_version();
            if ver != self.queue_version {
                self.queue_tracks = player.queue_tracks();
                self.queue_version = ver;
            }
            if self.snapshot.is_none() {
                self.sync_dynamic_accent();
            }
        }
    }

    pub(super) fn sync_player_state(&mut self) {
        self.sync_queue_from_player();
    }

    pub(super) fn persist_queue(&self) {
        let (Some(player), Some(server_url)) = (&self.player, &self.server) else {
            return;
        };
        if let Some(saved) = player.saved_state(server_url.as_str()) {
            let dir = self.dir.clone();
            tokio::task::spawn_blocking(move || {
                let _ = native_link::save_saved_queue(&dir, &saved);
            });
        }
    }

    pub(super) fn persist_queue_sync(&self) {
        let (Some(player), Some(server_url)) = (&self.player, &self.server) else {
            return;
        };
        if let Some(saved) = player.saved_state(server_url.as_str()) {
            let _ = native_link::save_saved_queue(&self.dir, &saved);
        }
    }

    pub(super) fn push_settings(&self) {
        self.send_command(Command::Settings {
            volume: self.playback.volume,
            muted: self.playback.muted,
            levelling: self.playback.levelling,
            crossfade: self.playback.crossfade,
            stream_quality: self.config.stream_quality,
            visualizer: self.playback.visualizer,
            equalizer: self.playback.equalizer,
        });
    }

    pub(super) fn schedule_config_save(&mut self) -> Task<Message> {
        let (task, handle) = Task::perform(
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            },
            |()| Message::FlushConfigSave,
        )
        .abortable();
        self.config_save_task = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn flush_config_save_now(&mut self) {
        if self.config_save_task.take().is_some() {
            keyring::save(&self.config, &self.dir, self.in_keyring);
        }
    }

    pub(super) fn save_eq_and_push(&mut self) -> Task<Message> {
        self.config.equalizer = Some(self.playback.equalizer.to_saved());
        self.push_settings();
        self.schedule_config_save()
    }

    pub(super) fn save_visualizer_and_push(&mut self) {
        self.config.visualizer = self.playback.visualizer.on;
        self.config.visualizer_style = Some(self.playback.visualizer.style);
        self.config.visualizer_bounce = Some(self.playback.visualizer.bounce);
        self.config.visualizer_bars = Some(self.playback.visualizer.bars as u8);
        keyring::save(&self.config, &self.dir, self.in_keyring);
        self.push_settings();
    }

    pub(super) fn flush_window_size(&mut self) {
        if !self.window.size_dirty
            || self.window.fullscreen
            || self.window.hidden_to_tray
            || self.window.mini
        {
            return;
        }
        let w = (self.window.width.round() as u32).clamp(760, 3840);
        let h = (self.window.height.round() as u32).clamp(520, 2160);
        self.config.window_size = Some((w, h));
        keyring::save(&self.config, &self.dir, self.in_keyring);
        self.window.size_dirty = false;
    }

    pub(super) fn quit_app(&mut self) -> Task<Message> {
        self.persist_queue_sync();
        self.flush_window_size();
        self.flush_config_save_now();
        self.desktop.shutdown();
        if let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) {
            let id = self.devices.id.clone();
            return Task::perform(
                async move { api::leave_device(&server_url, &tok, &id).await },
                |_| Message::DevicePollTick,
            )
            .chain(iced::exit());
        }
        iced::exit()
    }

    pub(super) fn current_preview(&self) -> Option<Preview> {
        self.player.as_ref().and_then(Player::preview)
    }

    pub(super) fn handle_desktop_action(&mut self, action: DesktopAction) -> Task<Message> {
        match action {
            DesktopAction::Play => {
                self.send_command(Command::Play);
                self.sync_player_state();
            }
            DesktopAction::Pause => {
                self.send_command(Command::Pause);
                self.sync_player_state();
            }
            DesktopAction::Toggle => {
                return self.update(Message::TogglePlayPause);
            }
            DesktopAction::Stop => {
                self.send_command(Command::Pause);
                self.sync_player_state();
                return self.schedule_device_report();
            }
            DesktopAction::Next => {
                return self.update(Message::NextTrack);
            }
            DesktopAction::Previous => {
                return self.update(Message::PreviousTrack);
            }
            DesktopAction::SeekBy(delta) => {
                self.send_command(Command::SeekBy(delta));
                self.sync_player_state();
            }
            DesktopAction::SeekTo(seconds) => {
                return self.update(Message::SeekTo(seconds));
            }
            DesktopAction::SetVolume(volume) => {
                return self.update(Message::VolumeChanged(volume));
            }
            DesktopAction::SetShuffle(on) => {
                self.send_command(Command::Shuffle(Some(on)));
                self.sync_player_state();
                self.persist_queue();
            }
            DesktopAction::SetRepeat(mode) => {
                self.send_command(Command::SetRepeat(mode));
                self.sync_player_state();
                self.persist_queue();
            }
            DesktopAction::ToggleLove => {
                return self.update(Message::ToggleLove);
            }
            DesktopAction::ShowWindow => {
                let Some(id) = self.window.id else {
                    return self.open_window();
                };
                self.window.hidden_to_tray = false;
                let mode = if self.window.fullscreen {
                    window::Mode::Fullscreen
                } else {
                    window::Mode::Windowed
                };
                return Task::batch([window::set_mode(id, mode), window::gain_focus(id)]);
            }
            DesktopAction::Quit => {}
        }
        Task::none()
    }

    pub(super) fn apply_remote_command(&mut self, command: RemoteCommand) -> Task<Message> {
        let current_idx = self.snapshot.as_ref().map(|_| self.queue_position);
        match command {
            RemoteCommand::Play => {
                self.send_command(Command::Play);
                self.sync_player_state();
            }
            RemoteCommand::Pause => {
                self.send_command(Command::Pause);
                self.sync_player_state();
            }
            RemoteCommand::Toggle => {
                return self.update(Message::TogglePlayPause);
            }
            RemoteCommand::Next => {
                return self.update(Message::NextTrack);
            }
            RemoteCommand::Previous => {
                return self.update(Message::PreviousTrack);
            }
            RemoteCommand::Seek { time } => {
                return self.update(Message::SeekTo(time));
            }
            RemoteCommand::Volume { volume } => {
                return self.update(Message::VolumeChanged(volume));
            }
            RemoteCommand::Shuffle { on } => {
                self.send_command(Command::Shuffle(Some(on)));
                self.sync_player_state();
                self.persist_queue();
            }
            RemoteCommand::Repeat { mode } => {
                self.send_command(Command::SetRepeat(mode));
                self.sync_player_state();
                self.persist_queue();
            }
            RemoteCommand::Enqueue { track, next } => {
                return self.update(Message::EnqueueTrack(track.into_native(), next));
            }
            RemoteCommand::Jump { ahead } => {
                if let Some(cur) = current_idx
                    && ahead >= 1
                    && cur + ahead < self.queue_tracks.len()
                {
                    return self.update(Message::QueueJump(cur + ahead));
                }
            }
            RemoteCommand::Remove { ahead } => {
                if let Some(cur) = current_idx
                    && ahead >= 1
                    && cur + ahead < self.queue_tracks.len()
                {
                    return self.update(Message::QueueRemove(cur + ahead));
                }
            }
            RemoteCommand::Move { from, to } => {
                if let Some(cur) = current_idx
                    && from >= 1
                    && to >= 1
                    && cur + from < self.queue_tracks.len()
                    && cur + to < self.queue_tracks.len()
                {
                    return self.update(Message::QueueMove(cur + from, cur + to));
                }
            }
            RemoteCommand::Take {
                tracks,
                position,
                time,
                playing,
            } => {
                let native_tracks: Vec<Track> =
                    tracks.into_iter().map(HandedTrack::into_native).collect();
                if native_tracks.is_empty() {
                    return Task::none();
                }
                self.stop_radio();
                let pos = position.min(native_tracks.len() - 1);
                let handover = Handover {
                    tracks: native_tracks,
                    position: pos,
                    time: time.max(0.0),
                    playing,
                    volume: self.playback.volume,
                    muted: self.playback.muted,
                    levelling: self.playback.levelling,
                    repeat: self
                        .snapshot
                        .as_ref()
                        .map_or_else(|| "off".into(), |s| s.repeat.clone()),
                    crossfade: self.playback.crossfade,
                    stream_quality: self.config.stream_quality,
                    shuffle: false,
                    restored: false,
                    unshuffled: None,
                    visualizer: self.playback.visualizer,
                    equalizer: self.playback.equalizer,
                };
                match self.start_player(handover) {
                    Ok(()) => {
                        self.status_error = None;
                        self.persist_queue();
                        return Task::batch(self.refresh_current_track_meta());
                    }
                    Err(err) => {
                        self.status_error = Some(err);
                    }
                }
            }
            RemoteCommand::Send { to } => {
                return self.update(Message::TransferToDevice(to));
            }
            RemoteCommand::Sleep { kind, seconds } => {
                let req = match kind.as_str() {
                    "off" => Some(None),
                    "song" => Some(Some(SleepRequest::AfterSong)),
                    "time" => seconds
                        .filter(|s| s.is_finite() && *s >= 1.0 && *s <= 86_400.0)
                        .map(|s| Some(SleepRequest::Seconds(s))),
                    _ => None,
                };
                if let Some(sleep_req) = req {
                    self.send_command(Command::Sleep(sleep_req));
                    self.sync_player_state();
                }
            }
            RemoteCommand::Unknown => {}
        }
        Task::none()
    }

    pub(super) fn ensure_current_track_meta(&mut self) -> Vec<Task<Message>> {
        let stale = track_meta_stale(
            self.snapshot.as_ref().map(|s| s.track.track_id.as_str()),
            self.lyrics.track_id.as_deref(),
            self.extras.waveform_track_id.as_deref(),
            self.extras.loved_track_id.as_deref(),
        );
        if stale {
            self.refresh_current_track_meta()
        } else {
            Vec::new()
        }
    }

    pub(super) fn start_waveform_for_current_track(&mut self) -> Task<Message> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Task::none();
        };
        let track = &snapshot.track;
        self.extras.waveform_generation = self.extras.waveform_generation.wrapping_add(1);
        let wf_gen = self.extras.waveform_generation;
        self.extras.waveform_task = None;
        self.extras.waveform_track_id = Some(track.track_id.clone());

        if !self.config.waveform {
            self.extras.waveform_loading = false;
            self.extras.waveform_peaks = None;
            return Task::none();
        }

        let cache_key =
            super::state::TrackExtras::waveform_key(&track.track_id, track.song_id.as_deref());
        if let Some(cached) = self.extras.waveform_cache.get(&cache_key).cloned() {
            self.extras.waveform_loading = false;
            self.extras.waveform_peaks = cached;
            return Task::none();
        }

        if let Some(local_path) = track.local_path.clone() {
            self.extras.waveform_loading = true;
            self.extras.waveform_peaks = None;
            let wf_id = track.track_id.clone();
            let (task, handle) = Task::perform(
                async move {
                    let peaks = api::decode_local_waveform(&local_path).await;
                    (wf_gen, wf_id, cache_key, peaks)
                },
                |(generation, id, key, peaks)| Message::WaveformLoaded(generation, id, key, peaks),
            )
            .abortable();
            self.extras.waveform_task = Some(handle.abort_on_drop());
            return task;
        }

        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            self.extras.waveform_loading = false;
            self.extras.waveform_peaks = None;
            return Task::none();
        };

        self.extras.waveform_loading = true;
        self.extras.waveform_peaks = None;
        let wf_id = track.track_id.clone();
        let wf_song = track.song_id.clone();
        let (task, handle) = Task::perform(
            async move {
                let peaks =
                    api::fetch_waveform(&server_url, &tok, &wf_id, wf_song.as_deref()).await;
                (wf_gen, wf_id, cache_key, peaks)
            },
            |(generation, id, key, peaks)| Message::WaveformLoaded(generation, id, key, peaks),
        )
        .abortable();
        self.extras.waveform_task = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn refresh_current_track_meta(&mut self) -> Vec<Task<Message>> {
        let mut tasks = Vec::new();
        let Some(snapshot) = self.snapshot.clone() else {
            return tasks;
        };
        let track = snapshot.track;
        let is_local = track.is_local();
        self.extras.loved_track_id = Some(track.track_id.clone());
        self.extras.loved = false;
        self.lyrics
            .reset_track(Some(track.track_id.clone()), LyricsState::Loading);
        let lyrics_gen = self.lyrics.generation;
        tasks.push(operation::snap_to(
            Self::lyrics_scroll_id(),
            operation::RelativeOffset {
                x: Some(0.0),
                y: Some(0.0),
            },
        ));

        tasks.push(self.start_waveform_for_current_track());

        let local_path = track.local_path.clone();
        let lyrics_server = self.server.clone();
        let lyrics_token = self.token.clone();
        if local_path.is_some() || (lyrics_server.is_some() && lyrics_token.is_some()) {
            let lyrics_id = track.track_id.clone();
            let lyrics_track = track.clone();
            tasks.push(Task::perform(
                async move {
                    if let Some(path) = local_path {
                        let local_found = tokio::task::spawn_blocking(move || {
                            native::read_local_lrc(std::path::Path::new(&path))
                                .map(|raw| api::parse_lrc_lyrics(&raw))
                        })
                        .await
                        .ok()
                        .flatten();
                        if let Some(found @ LyricsState::Found(_)) = local_found {
                            return (lyrics_gen, lyrics_id, found);
                        }
                    }
                    let found = match (lyrics_server, lyrics_token) {
                        (Some(server_url), Some(tok)) => {
                            api::fetch_lyrics(&server_url, &tok, &lyrics_track).await
                        }
                        _ => LyricsState::Empty,
                    };
                    (lyrics_gen, lyrics_id, found)
                },
                |(generation, id, found)| Message::LyricsLoaded(generation, id, found),
            ));
        } else {
            self.lyrics.state = LyricsState::Empty;
        }

        if !is_local
            && let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone())
        {
            let love_id = track.track_id.clone();
            let artist = track.artist;
            let title = track.title;
            tasks.push(Task::perform(
                async move { api::fetch_loved(&server_url, &tok, &artist, &title).await },
                move |loved| Message::LovedLoaded(love_id.clone(), loved),
            ));
        }

        if let Some(cover) = track.cover {
            self.covers.pin(Some(&cover));
            if let Some(task) = self.request_cover(&cover) {
                tasks.push(task);
            }
        } else {
            self.covers.pin(None);
        }
        self.sync_dynamic_accent();
        tasks
    }
}

#[cfg(test)]
mod tests {
    use super::{should_apply_lyrics, track_meta_stale};

    #[test]
    fn detects_stale_track_metadata_against_live_snapshot() {
        assert!(!track_meta_stale(None, Some("a"), Some("a"), Some("a")));
        assert!(!track_meta_stale(
            Some("a"),
            Some("a"),
            Some("a"),
            Some("a")
        ));
        assert!(track_meta_stale(Some("b"), Some("a"), Some("b"), Some("b")));
        assert!(track_meta_stale(Some("b"), Some("b"), Some("a"), Some("b")));
        assert!(track_meta_stale(Some("b"), Some("b"), Some("b"), Some("a")));
        assert!(track_meta_stale(Some("a"), None, None, None));
    }

    #[test]
    fn rejects_stale_or_mismatched_lyrics_responses() {
        assert!(should_apply_lyrics(3, Some("b"), Some("b"), 3, "b"));
        // Response from older track arrives after switching to "b".
        assert!(!should_apply_lyrics(3, Some("b"), Some("b"), 2, "a"));
        // Stale response for "a" arrives after rapid A -> B -> A switch.
        assert!(!should_apply_lyrics(4, Some("a"), Some("a"), 2, "a"));
        // Snapshot already advanced to "c" before lyrics metadata caught up.
        assert!(!should_apply_lyrics(3, Some("b"), Some("c"), 3, "b"));
    }
}
