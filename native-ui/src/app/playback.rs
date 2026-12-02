use super::*;

impl App {
    pub(super) fn on_play_tracks(
        &mut self,
        tracks: Arc<[Track]>,
        position: usize,
    ) -> Task<Message> {
        if tracks.is_empty() {
            return Task::none();
        }
        let pos = position.min(tracks.len() - 1);
        let handover = Handover {
            tracks: tracks.to_vec(),
            position: pos,
            time: 0.0,
            playing: true,
            volume: self.volume,
            muted: self.muted,
            levelling: self.levelling,
            repeat: self
                .snapshot
                .as_ref()
                .map_or_else(|| "off".into(), |s| s.repeat.clone()),
            crossfade: self.crossfade,
            shuffle: false,
            restored: false,
            unshuffled: None,
            visualizer: self.visualizer,
            equalizer: self.equalizer,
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
        Task::none()
    }

    pub(super) fn on_toggle_love(&mut self) -> Task<Message> {
        let (Some(server_url), Some(tok), Some(snapshot)) = (
            self.server.clone(),
            self.token.clone(),
            self.snapshot.clone(),
        ) else {
            return Task::none();
        };
        let next = !self.loved;
        self.loved = next;
        let id = snapshot.track.track_id.clone();
        let artist = snapshot.track.artist;
        let title = snapshot.track.title;
        Task::perform(
            async move { api::set_loved(&server_url, &tok, &artist, &title, next).await },
            move |res| Message::LoveSaved(id.clone(), res),
        )
    }

    pub(super) fn on_love_saved(
        &mut self,
        track_id: String,
        result: Result<bool, ApiError>,
    ) -> Task<Message> {
        if self.loved_track_id.as_deref() == Some(track_id.as_str()) {
            match result {
                Ok(loved) => self.loved = loved,
                Err(err) => {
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

        if let Some(player) = &self.player {
            let prev_track = self.snapshot.as_ref().map(|s| s.track.track_id.clone());
            self.snapshot = player.snapshot();
            self.queue_tracks = player.queue_tracks();
            let next_track = self.snapshot.as_ref().map(|s| s.track.track_id.clone());
            if next_track.is_some() && next_track != prev_track {
                tasks.extend(self.refresh_current_track_meta());
            }
            self.save_counter = self.save_counter.wrapping_add(1);
            if self.save_counter.is_multiple_of(30) {
                self.persist_queue();
                self.flush_window_size();
            }
        } else {
            self.save_counter = self.save_counter.wrapping_add(1);
            if self.save_counter.is_multiple_of(20) {
                self.flush_window_size();
            }
        }

        if self.lyrics_on_screen()
            && let Some(snapshot) = &self.snapshot
            && let LyricsState::Found(lyrics) = &self.lyrics
            && lyrics.synced
            && let Some(active) = api::active_lyric_index(&lyrics.lines, snapshot.time.max(0.0))
            && self.last_lyric_idx != Some(active)
        {
            self.last_lyric_idx = Some(active);
            self.lyrics_scroll_target = lyrics_scroll_offset(active, lyrics.lines.len());
        }

        let preview = self.current_preview();
        self.desktop.sync(
            preview,
            self.loved,
            self.server.as_ref(),
            self.token.as_deref(),
        );
        self.scrobble_status = self.desktop.scrobbler_status();

        if self.server.is_some() && self.token.is_some() && !self.signed_out {
            self.device_sync_ticks = self.device_sync_ticks.wrapping_add(1);
            let threshold = if self.snapshot.as_ref().is_some_and(|s| s.playing)
                || self.screen == Screen::Devices
            {
                20
            } else {
                100
            };
            if self.device_sync_ticks >= threshold {
                self.device_sync_ticks = 0;
                tasks.push(self.update(Message::DevicePollTick));
            }

            self.social_sync_ticks = self.social_sync_ticks.wrapping_add(1);
            if self.social_sync_ticks >= 180 {
                self.social_sync_ticks = 0;
                tasks.push(self.update(Message::SocialPollTick));
            }
        }

        Task::batch(tasks)
    }

    pub(super) fn start_player(&mut self, handover: Handover) -> Result<(), String> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Err("Connect to Soundscape first.".into());
        };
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
        self.player = Some(player);
        Ok(())
    }

    pub(super) fn send_command(&self, command: Command) {
        if let Some(player) = &self.player {
            player.send(command);
        }
    }

    pub(super) fn sync_player_state(&mut self) {
        if let Some(player) = &self.player {
            self.snapshot = player.snapshot();
            self.queue_tracks = player.queue_tracks();
        }
    }

    pub(super) fn persist_queue(&self) {
        let (Some(player), Some(server_url)) = (&self.player, &self.server) else {
            return;
        };
        if let Some(saved) = player.saved_state(server_url.as_str()) {
            let _ = native_link::save_saved_queue(&self.dir, &saved);
        }
    }

    pub(super) fn push_settings(&self) {
        self.send_command(Command::Settings {
            volume: self.volume,
            muted: self.muted,
            levelling: self.levelling,
            crossfade: self.crossfade,
            visualizer: self.visualizer,
            equalizer: self.equalizer,
        });
    }

    pub(super) fn save_eq_and_push(&mut self) {
        self.config.equalizer = Some(self.equalizer.to_saved());
        keyring::save(&self.config, &self.dir, self.in_keyring);
        self.push_settings();
    }

    pub(super) fn flush_window_size(&mut self) {
        if !self.window_size_dirty || self.fullscreen || self.hidden_to_tray {
            return;
        }
        let w = (self.window_width.round() as u32).clamp(760, 3840);
        let h = (self.window_height.round() as u32).clamp(520, 2160);
        self.config.window_size = Some((w, h));
        keyring::save(&self.config, &self.dir, self.in_keyring);
        self.window_size_dirty = false;
    }

    pub(super) fn quit_app(&mut self) -> Task<Message> {
        self.persist_queue();
        self.flush_window_size();
        self.desktop.shutdown();
        if let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) {
            let id = self.device_id.clone();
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
                self.send_command(Command::Stop);
                self.sync_player_state();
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
                self.hidden_to_tray = false;
                let mode = if self.fullscreen {
                    window::Mode::Fullscreen
                } else {
                    window::Mode::Windowed
                };
                return window::latest().then(move |id| {
                    id.map_or_else(Task::none, move |wid| {
                        Task::batch([window::set_mode(wid, mode), window::gain_focus(wid)])
                    })
                });
            }
            DesktopAction::Quit => {}
        }
        Task::none()
    }

    pub(super) fn apply_remote_command(&mut self, command: RemoteCommand) -> Task<Message> {
        let current_idx = self.snapshot.as_ref().and_then(|s| {
            self.queue_tracks
                .iter()
                .position(|t| t.track_id == s.track.track_id)
        });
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
                let pos = position.min(native_tracks.len() - 1);
                let handover = Handover {
                    tracks: native_tracks,
                    position: pos,
                    time: time.max(0.0),
                    playing,
                    volume: self.volume,
                    muted: self.muted,
                    levelling: self.levelling,
                    repeat: self
                        .snapshot
                        .as_ref()
                        .map_or_else(|| "off".into(), |s| s.repeat.clone()),
                    crossfade: self.crossfade,
                    shuffle: false,
                    restored: false,
                    unshuffled: None,
                    visualizer: self.visualizer,
                    equalizer: self.equalizer,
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
            RemoteCommand::Unknown => {}
        }
        Task::none()
    }

    pub(super) fn refresh_current_track_meta(&mut self) -> Vec<Task<Message>> {
        let mut tasks = Vec::new();
        let (Some(server_url), Some(tok), Some(snapshot)) = (
            self.server.clone(),
            self.token.clone(),
            self.snapshot.clone(),
        ) else {
            return tasks;
        };
        let track = snapshot.track;
        self.waveform_track_id = Some(track.track_id.clone());
        self.waveform_peaks = None;
        self.loved_track_id = Some(track.track_id.clone());
        self.loved = false;
        self.lyrics_track_id = Some(track.track_id.clone());
        self.lyrics = LyricsState::Loading;
        self.last_lyric_idx = None;
        self.lyrics_scroll_current = 0.0;
        self.lyrics_scroll_target = 0.0;

        let wf_id = track.track_id.clone();
        let wf_song = track.song_id.clone();
        let wf_server = server_url.clone();
        let wf_token = tok.clone();
        tasks.push(Task::perform(
            async move {
                let peaks =
                    api::fetch_waveform(&wf_server, &wf_token, &wf_id, wf_song.as_deref()).await;
                (wf_id, peaks)
            },
            |(id, peaks)| Message::WaveformLoaded(id, peaks),
        ));

        let lyrics_id = track.track_id.clone();
        let lyrics_server = server_url.clone();
        let lyrics_token = tok.clone();
        let lyrics_track = track.clone();
        tasks.push(Task::perform(
            async move {
                let found = api::fetch_lyrics(&lyrics_server, &lyrics_token, &lyrics_track).await;
                (lyrics_id, found)
            },
            |(id, found)| Message::LyricsLoaded(id, found),
        ));

        let love_id = track.track_id.clone();
        let love_server = server_url.clone();
        let love_token = tok.clone();
        let artist = track.artist;
        let title = track.title;
        tasks.push(Task::perform(
            async move { api::fetch_loved(&love_server, &love_token, &artist, &title).await },
            move |loved| Message::LovedLoaded(love_id.clone(), loved),
        ));

        if let Some(cover) = track.cover {
            self.covers.pin(Some(&cover));
            if let Some(task) = self.request_cover(&cover) {
                tasks.push(task);
            }
        } else {
            self.covers.pin(None);
        }
        tasks
    }
}
