use crate::api::{
    self, ApiError, HandedTrack, LibraryItem, LibraryPage, LyricsState, RemoteCommand,
};
use crate::app::{App, Message, Screen, SleepChoice};
use crate::desktop::DesktopAction;
use iced::widget::operation;
use iced::{Task, window};
use soundscape_core::host::async_runtime;
use soundscape_core::media::Preview;
use soundscape_core::native::{
    self, Command, Handover, Player, SavedQueue, SleepRequest, Snapshot, Track,
};
use soundscape_core::submit::{self, Listen};
use soundscape_core::{keyring, native_link, scrobble};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Default)]
pub(super) struct QueueSaves {
    newest: AtomicU64,
    writing: Mutex<()>,
}

impl QueueSaves {
    pub(super) fn next(&self) -> u64 {
        self.newest.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub(super) fn write_if_newest(&self, number: u64, write: impl FnOnce()) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if self.newest.load(Ordering::Relaxed) == number {
            write();
        }
    }
}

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

const SAVE_QUEUE_TICKS: u32 = 60;

pub(super) type QueueState = (u64, usize, u64, String, bool);

fn queue_state(snapshot: Option<&Snapshot>, version: u64, position: usize) -> Option<QueueState> {
    snapshot.map(|now| {
        (
            version,
            position,
            now.time.to_bits(),
            now.repeat.clone(),
            now.shuffle,
        )
    })
}

fn playback_problem(now: &Snapshot) -> Option<&'static str> {
    if now.server_unreachable {
        Some(if now.playing {
            "Can't reach the server. Trying again…"
        } else {
            "Can't reach the server. Press Play to try again."
        })
    } else {
        now.songs_failed
            .then_some("Playback stopped because the songs couldn't be played.")
    }
}

impl App {
    pub(super) fn on_enqueue_track(&mut self, mut track: Track, next: bool) -> Task<Message> {
        self.offline.store.hydrate_track(&mut track);
        if self.player.is_some() {
            self.send_command(Command::Enqueue(Box::new(track), next));
            self.sync_player_state();
            self.persist_queue();
            return self.schedule_device_report();
        }
        self.update(Message::PlayTracks(Arc::from([track]), 0))
    }

    pub(super) fn on_enqueue_tracks(&mut self, tracks: Arc<[Track]>, next: bool) -> Task<Message> {
        if tracks.is_empty() {
            return Task::none();
        }
        if self.player.is_some() {
            let mut list = tracks.to_vec();
            self.offline.store.hydrate_tracks(&mut list);
            self.send_command(Command::EnqueueMany(list, next));
            self.sync_player_state();
            self.persist_queue();
            return self.schedule_device_report();
        }
        self.update(Message::PlayTracks(tracks, 0))
    }

    pub(super) fn next_play_request(&mut self) -> u64 {
        if self.radio.starting {
            self.radio.starting = false;
            self.radio.generation = self.radio.generation.wrapping_add(1);
        }
        self.nav.play_shuffle_when_loaded = false;
        self.playback.play_request = self.playback.play_request.wrapping_add(1);
        self.playback.play_request
    }

    pub(super) fn on_play_folder_node(&mut self, node: String) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        let request = self.next_play_request();
        let target = node.clone();
        Task::perform(
            async move { (node, api::fetch_library(&server_url, &tok, &target).await) },
            move |(node, res)| Message::FolderPlayLoaded(node, res, request),
        )
    }

    pub(super) fn on_folder_play_loaded(
        &mut self,
        node: String,
        result: Result<LibraryPage, ApiError>,
        request: u64,
    ) -> Task<Message> {
        if request != self.playback.play_request {
            return Task::none();
        }
        match result {
            Ok(mut page) => {
                let node_album_id = node.strip_prefix("album:").map(str::to_string);
                if node_album_id.is_some() {
                    api::sort_album_items(&mut page.items);
                }
                let tracks: Arc<[Track]> = page
                    .items
                    .into_iter()
                    .filter_map(|item| match item {
                        LibraryItem::Song { track } => {
                            let mut native_track = track.into_native();
                            if native_track.album_id.is_none() {
                                native_track.album_id = node_album_id.clone();
                            }
                            Some(native_track)
                        }
                        LibraryItem::Folder { .. } => None,
                    })
                    .collect::<Vec<_>>()
                    .into();
                self.update(Message::PlayTracks(tracks, 0))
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

    pub(super) fn on_waveform_loaded(
        &mut self,
        generation: u64,
        track_id: String,
        cache_key: String,
        outcome: Result<Option<Vec<u8>>, ()>,
    ) -> Task<Message> {
        let arc_peaks: Option<Arc<[u8]>> =
            outcome.as_ref().ok().and_then(|p| p.clone().map(Arc::from));
        if outcome.is_ok()
            && ((self.server.is_some() && self.token.is_some()) || cache_key.starts_with("local:"))
        {
            self.extras.cache_waveform(cache_key, arc_peaks.clone());
        }
        if generation == self.extras.waveform_generation
            && self.extras.waveform_track_id.as_deref() == Some(track_id.as_str())
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.track.track_id == track_id)
        {
            self.extras.waveform_peaks = arc_peaks;
            self.extras.waveform_loading = false;
            self.extras.waveform_task = None;
        }
        Task::none()
    }

    pub(super) fn on_toggle_waveform(&mut self, on: bool) -> Task<Message> {
        self.config.waveform = on;
        keyring::save(&self.config, &self.dir, self.in_keyring);
        if on {
            self.start_waveform_for_current_track()
        } else {
            self.extras.waveform_generation = self.extras.waveform_generation.wrapping_add(1);
            self.extras.waveform_task = None;
            self.extras.waveform_loading = false;
            self.extras.waveform_peaks = None;
            Task::none()
        }
    }

    pub(super) fn on_loved_loaded(
        &mut self,
        track_id: String,
        loved: Option<bool>,
    ) -> Task<Message> {
        if self.extras.love_tapped.as_deref() == Some(track_id.as_str()) {
            return Task::none();
        }
        if self.extras.loved_track_id.as_deref() == Some(track_id.as_str())
            && self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.track.track_id == track_id)
        {
            self.extras.loved = loved.unwrap_or(false);
        }
        Task::none()
    }

    pub(super) fn on_sleep_picked(&mut self, choice: SleepChoice) -> Task<Message> {
        let req = match choice {
            SleepChoice::Off => None,
            SleepChoice::AfterSong => Some(SleepRequest::AfterSong),
            SleepChoice::Minutes(m) => Some(SleepRequest::Seconds(f64::from(m) * 60.0)),
        };
        self.send_command(Command::Sleep(req));
        self.sync_player_state();
        self.schedule_device_report()
    }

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
        self.next_play_request();
        if !keep_radio {
            self.stop_radio();
        }
        let mut pos = position.min(tracks.len() - 1);
        let mut tracks = tracks.to_vec();
        let shuffle = !keep_radio && self.shuffle_is_on();
        if shuffle {
            tracks.rotate_left(pos);
            pos = 0;
        }
        let handover = Handover {
            shuffle,
            ..self.handover(tracks, pos)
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
        self.forget_saved_queue();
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
        self.extras.love_tapped = Some(id.clone());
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
        if self.extras.loved_track_id.as_deref() == Some(track_id.as_str())
            && self.extras.loved == wanted
        {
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
                self.flush_window_size();
            }
            if self.save_counter.is_multiple_of(SAVE_QUEUE_TICKS) {
                let state = queue_state(
                    self.snapshot.as_ref(),
                    self.queue_version,
                    self.queue_position,
                );
                if state != self.saved_queue_state {
                    self.persist_queue();
                    self.saved_queue_state = state;
                }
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

    fn shuffle_is_on(&self) -> bool {
        self.player
            .as_ref()
            .and_then(|player| player.saved_state(""))
            .is_some_and(|queue| queue.shuffle)
    }

    fn handover(&self, tracks: Vec<Track>, position: usize) -> Handover {
        let sleep = self
            .player
            .as_ref()
            .and_then(Player::snapshot)
            .or_else(|| self.snapshot.clone())
            .and_then(|s| s.sleep)
            .map(soundscape_core::native::SleepSnapshot::into_request);
        Handover {
            tracks,
            position,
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
            sleep,
        }
    }

    pub(super) fn restore_queue(&mut self) -> Vec<Task<Message>> {
        let Some(saved) = self
            .server
            .as_ref()
            .and_then(|server| {
                native_link::load_saved_queue(&self.dir, server, self.config.user.as_deref())
            })
            .filter(|saved| !saved.tracks.is_empty())
        else {
            return Vec::new();
        };
        let handover = Handover {
            time: saved.time,
            playing: false,
            repeat: saved.repeat,
            shuffle: saved.shuffle,
            restored: true,
            unshuffled: saved.unshuffled,
            sleep: None,
            ..self.handover(saved.tracks, saved.position)
        };
        if let Err(err) = self.start_player(handover) {
            self.status_error = Some(err);
            return Vec::new();
        }
        self.refresh_current_track_meta()
    }

    pub(super) fn playback_problem(&self) -> Option<&'static str> {
        self.snapshot.as_ref().and_then(playback_problem)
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
        (self.snapshot, self.snapshot_at) = player.snapshot_with_time();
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
            (self.snapshot, self.snapshot_at) = player.snapshot_with_time();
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

    fn queue_to_save(&self) -> Option<SavedQueue> {
        let saved = (self.player.as_ref()?).saved_state(self.server.as_ref()?.as_str())?;
        Some(SavedQueue {
            user: self.config.user.clone(),
            ..saved
        })
    }

    pub(super) fn persist_queue(&self) {
        if let Some(saved) = self.queue_to_save() {
            let dir = self.dir.clone();
            let saves = self.queue_saves.clone();
            let number = saves.next();
            tokio::task::spawn_blocking(move || {
                saves.write_if_newest(number, || {
                    let _ = native_link::save_saved_queue(&dir, &saved);
                });
            });
        }
    }

    pub(super) fn persist_queue_sync(&self) {
        if let Some(saved) = self.queue_to_save() {
            let number = self.queue_saves.next();
            self.queue_saves.write_if_newest(number, || {
                let _ = native_link::save_saved_queue(&self.dir, &saved);
            });
        }
    }

    pub(super) fn forget_saved_queue(&self) {
        let Some(server) = &self.server else {
            return;
        };
        let number = self.queue_saves.next();
        self.queue_saves.write_if_newest(number, || {
            native_link::clear_saved_queue(&self.dir, server, self.config.user.as_deref());
        });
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
                return Task::batch([
                    window::minimize(id, false),
                    window::set_mode(id, mode),
                    window::gain_focus(id),
                ]);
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
                self.next_play_request();
                self.stop_radio();
                let pos = position.min(native_tracks.len() - 1);
                let handover = Handover {
                    time: time.max(0.0),
                    playing,
                    ..self.handover(native_tracks, pos)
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

        let server = self.server.clone().zip(self.token.clone());
        if server.is_none() && track.local_path.is_none() {
            self.extras.waveform_loading = false;
            self.extras.waveform_peaks = None;
            return Task::none();
        }

        self.extras.waveform_loading = true;
        self.extras.waveform_peaks = None;
        let track = track.clone();
        let (task, handle) = Task::perform(
            async move {
                let outcome = api::fetch_track_waveform(server, &track).await;
                (wf_gen, track.track_id, cache_key, outcome)
            },
            |(generation, id, key, outcome)| Message::WaveformLoaded(generation, id, key, outcome),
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
        self.extras.love_tapped = None;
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
pub(super) mod tests {
    use super::{playback_problem, queue_state, should_apply_lyrics, track_meta_stale};
    use soundscape_core::native::{Snapshot, Track};

    pub(in crate::app) fn paused_snapshot() -> Snapshot {
        Snapshot {
            track: Track {
                track_id: "1".into(),
                song_id: None,
                title: "Song".into(),
                artist: "Artist".into(),
                album: None,
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
            playing: false,
            loading: false,
            time: 12.5,
            duration: Some(200.0),
            volume: 1.0,
            repeat: "off".into(),
            shuffle: false,
            sleep: None,
            up_next: Vec::new(),
            server_unreachable: false,
            songs_failed: false,
            transcoding: None,
        }
    }

    #[test]
    fn snapshots_decide_when_to_save_and_which_problem_to_show() {
        let paused = paused_snapshot();
        let saved = queue_state(Some(&paused), 3, 1);
        assert_eq!(saved, queue_state(Some(&paused.clone()), 3, 1));

        let further = Snapshot {
            time: 27.5,
            ..paused.clone()
        };
        let shuffled = Snapshot {
            shuffle: true,
            ..paused.clone()
        };
        assert_ne!(saved, queue_state(Some(&further), 3, 1));
        assert_ne!(saved, queue_state(Some(&shuffled), 3, 1));
        assert_ne!(saved, queue_state(Some(&paused), 4, 1));
        assert_ne!(saved, queue_state(Some(&paused), 3, 2));

        assert_eq!(playback_problem(&paused), None);
        let failed = Snapshot {
            songs_failed: true,
            ..paused.clone()
        };
        let given_up = Snapshot {
            server_unreachable: true,
            ..paused
        };
        let waiting = Snapshot {
            playing: true,
            loading: true,
            ..given_up.clone()
        };
        let shown = [failed, given_up, waiting].map(|now| playback_problem(&now).unwrap());
        assert!(shown[0].contains("couldn't be played"));
        assert!(shown[1].contains("Press Play"));
        assert!(shown[2].contains("Trying again"));
    }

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
