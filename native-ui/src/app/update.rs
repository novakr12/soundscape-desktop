use crate::api::{self, LibraryItem};
use crate::app::chrome::brand_logo;
use crate::app::format::{now_seed, pop_back, pop_forward, push_history};
use crate::app::{
    App, FULL_MIN_SIZE, MINI_DEFAULT_SIZE, MINI_MIN_SIZE, Message, NATIVE_VERSION, SHUFFLE_NODE,
    Screen, SleepChoice, UpdateCheckState,
};
use crate::theme::DEFAULT_ACCENT;
use iced::widget::operation;
use iced::{Task, window};
use soundscape_core::keyring;
use soundscape_core::native::{
    self, Command, EQ_BAND_COUNT, Equalizer, SleepRequest, Track, Visualizer,
};
use std::sync::Arc;

impl App {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::LyricScrollFrame(now) => {
                self.accent.step(now);
                self.on_lyric_frame(now)
            }
            Message::LyricsUserScrolled => {
                self.on_lyrics_user_scrolled();
                Task::none()
            }
            Message::LyricsScrolled {
                relative_y,
                viewport_height,
                content_height,
            } => self.on_lyrics_viewport_scrolled(relative_y, viewport_height, content_height),
            Message::Tick => self.on_tick(),
            Message::KeyEvent(event, captured) => self.on_key(event, captured),
            Message::ScaleFactorChanged(scale) => {
                if (scale - self.window.scale_factor).abs() > f32::EPSILON {
                    self.window.scale_factor = scale;
                    self.brand_logo = brand_logo(
                        (self.accent.logo_hex != DEFAULT_ACCENT).then_some(self.accent.logo_hex),
                        scale,
                    );
                }
                Task::none()
            }
            Message::WindowResized(width, height) => {
                self.window.width = width;
                self.window.height = height;
                self.lyrics.viewport_height = None;
                self.lyrics.content_height = None;
                if !self.window.fullscreen && !self.window.hidden_to_tray && !self.window.mini {
                    self.window.size_dirty = true;
                }
                Task::none()
            }
            Message::CloseRequested(id) => {
                self.persist_queue();
                self.flush_window_size();
                if self.config.keep_running {
                    self.window.hidden_to_tray = true;
                    self.window.id = None;
                    window::close(id)
                } else {
                    self.quit_app()
                }
            }
            Message::SwitchScreen(screen) => self.navigate_to(screen, true),
            Message::ToggleScreen(screen) => self.toggle_screen(screen),
            Message::NavBack => {
                let was_theater = matches!(self.nav.screen, Screen::Theater);
                if let Some(target) = pop_back(
                    &mut self.nav.back,
                    &mut self.nav.forward,
                    &mut self.nav.screen,
                ) {
                    let open_task = self.open_screen(target);
                    if was_theater
                        && !matches!(self.nav.screen, Screen::Theater)
                        && self.lyrics.panel_open
                    {
                        self.lyrics.viewport_height = None;
                        self.lyrics.content_height = None;
                        self.lyrics.user_scroll_until = None;
                        return Task::batch([
                            open_task,
                            self.sync_lyrics_focus(std::time::Instant::now(), true),
                        ]);
                    }
                    return open_task;
                }
                Task::none()
            }
            Message::NavForward => {
                let was_theater = matches!(self.nav.screen, Screen::Theater);
                if let Some(target) = pop_forward(
                    &mut self.nav.back,
                    &mut self.nav.forward,
                    &mut self.nav.screen,
                ) {
                    let open_task = self.open_screen(target);
                    if was_theater
                        && !matches!(self.nav.screen, Screen::Theater)
                        && self.lyrics.panel_open
                    {
                        self.lyrics.viewport_height = None;
                        self.lyrics.content_height = None;
                        self.lyrics.user_scroll_until = None;
                        return Task::batch([
                            open_task,
                            self.sync_lyrics_focus(std::time::Instant::now(), true),
                        ]);
                    }
                    return open_task;
                }
                Task::none()
            }
            Message::NavHome => self.navigate_to(Screen::Library("albums:added".into()), true),
            Message::SetupServerChanged(value) => {
                self.setup.server = value;
                self.setup.error = None;
                Task::none()
            }
            Message::SetupTokenChanged(value) => {
                self.setup.token = value;
                self.setup.error = None;
                Task::none()
            }
            Message::ConnectSubmitted => self.on_connect_submitted(),
            Message::ConnectionValidated(result) => self.on_connection_validated(result),
            Message::SignInAgain => self.on_sign_in_again(),
            Message::OpenConnectPage => self.on_open_connect_page(),
            Message::OpenFinder => {
                self.finder.open = true;
                self.finder.active = 0;
                self.rebuild_finder_items();
                operation::focus(Self::finder_input_id())
            }
            Message::CloseFinder => {
                self.reset_finder();
                Task::none()
            }
            Message::ToggleFinder => {
                if self.finder.open {
                    self.reset_finder();
                    Task::none()
                } else {
                    self.update(Message::OpenFinder)
                }
            }
            Message::FinderRowAction { index, action } => self.activate_finder_entry(index, action),
            Message::FinderInputChanged(value) => self.on_finder_input_changed(value),
            Message::FinderSearchRun(query) => self.on_finder_search_run(query),
            Message::FinderLoaded(query, result) => self.on_finder_loaded(query, result),
            Message::FinderLibraryLoaded(query, result) => {
                self.on_finder_library_loaded(query, result)
            }
            Message::OpenArtist { name, cover } => {
                let target = Screen::Artist { name: name.clone() };
                push_history(
                    &mut self.nav.back,
                    &mut self.nav.forward,
                    &mut self.nav.screen,
                    target,
                );
                self.reset_finder();
                self.load_artist_detail(name, cover)
            }
            Message::ArtistDetailLoaded(name, boxed) => self.on_artist_detail_loaded(name, *boxed),
            Message::OpenAlbum {
                artist,
                title,
                cover,
            } => {
                let target = Screen::Album {
                    artist: artist.clone(),
                    title: title.clone(),
                };
                push_history(
                    &mut self.nav.back,
                    &mut self.nav.forward,
                    &mut self.nav.screen,
                    target,
                );
                self.reset_finder();
                self.load_album_detail(artist, title, cover)
            }
            Message::AlbumDetailLoaded(artist, title, boxed) => {
                self.on_album_detail_loaded(artist, title, *boxed)
            }
            Message::OpenSong(track) => {
                if track.is_local() {
                    if let Some(album) = track.album.clone().filter(|a| !a.is_empty()) {
                        self.local.selected_album = Some((track.artist.clone(), album));
                        self.local.selected_folder = None;
                    } else {
                        self.local.selected_album = None;
                        self.local.selected_folder = None;
                        self.local.filter = track.title.clone();
                    }
                    self.navigate_to(Screen::LocalFiles, true)
                } else {
                    self.on_open_song(track)
                }
            }
            Message::SongDetailLoaded(track_id, boxed) => {
                self.on_song_detail_loaded(track_id, *boxed)
            }
            Message::LoadNode(node) => {
                self.reset_finder();
                self.nav.play_shuffle_when_loaded = node == SHUFFLE_NODE;
                self.navigate_to(Screen::Library(node), true)
            }
            Message::LibraryLoaded(node, result) => self.on_library_loaded(node, result),
            Message::SidebarLibrariesLoaded(result) => self.on_sidebar_libraries_loaded(result),
            Message::SidebarPlaylistsLoaded(result) => self.on_sidebar_playlists_loaded(result),
            Message::PlaylistNewNameChanged(value) => {
                self.playlists.new_name = value;
                Task::none()
            }
            Message::CreatePlaylist => self.on_create_playlist(),
            Message::PlaylistCreated { name, result } => self.on_playlist_created(name, result),
            Message::OpenPlaylistPicker(track) => self.on_open_playlist_picker(track),
            Message::ClosePlaylistPicker => {
                self.close_playlist_picker();
                Task::none()
            }
            Message::PlaylistPickerLoaded(result) => self.on_playlist_picker_loaded(result),
            Message::PlaylistPickerNewNameChanged(value) => {
                self.playlists.picker_new_name = value;
                Task::none()
            }
            Message::AddTrackToPlaylist {
                playlist_id,
                playlist_name,
            } => self.on_add_track_to_playlist(playlist_id, playlist_name),
            Message::CreatePlaylistWithTrack => self.on_create_playlist_with_track(),
            Message::PlaylistTrackAdded {
                playlist_name,
                result,
            } => self.on_playlist_track_added(playlist_name, result),
            Message::TogglePlaylistAddSongs => {
                self.playlists.add_open = !self.playlists.add_open;
                if !self.playlists.add_open {
                    self.playlists.add_query.clear();
                    self.playlists.add_results.clear();
                    self.playlists.add_loading = false;
                }
                Task::none()
            }
            Message::PlaylistAddQueryChanged(query) => self.on_playlist_add_query_changed(query),
            Message::PlaylistAddSearchLoaded { generation, result } => {
                self.on_playlist_add_search_loaded(generation, result)
            }
            Message::AddSongDirectToPlaylist {
                playlist_id,
                playlist_name,
                track,
            } => self.on_add_song_direct_to_playlist(playlist_id, playlist_name, track),
            Message::RemoveTrackFromPlaylist {
                playlist_id,
                song_index,
            } => self.on_remove_track_from_playlist(playlist_id, song_index),
            Message::PlaylistTrackRemoved(result) => self.on_playlist_track_removed(result),
            Message::DismissPlaylistNotice => {
                self.playlists.notice = None;
                self.playlists.notice_ticks = 0;
                Task::none()
            }
            Message::CoverLoaded(key, decoded) => self.on_cover_loaded(key, decoded),
            Message::PlayTracks(tracks, position) => self.on_play_tracks(tracks, position),
            Message::EnqueueTrack(track, next) => {
                if self.player.is_some() {
                    self.send_command(Command::Enqueue(Box::new(track), next));
                    self.sync_player_state();
                    self.persist_queue();
                    return self.schedule_device_report();
                }
                self.update(Message::PlayTracks(Arc::from([track]), 0))
            }
            Message::EnqueueTracks(tracks, next) => {
                if tracks.is_empty() {
                    return Task::none();
                }
                if self.player.is_some() {
                    self.send_command(Command::EnqueueMany(tracks.to_vec(), next));
                    self.sync_player_state();
                    self.persist_queue();
                    return self.schedule_device_report();
                }
                self.update(Message::PlayTracks(tracks, 0))
            }
            Message::ClearQueue => self.on_clear_queue(),
            Message::PlayFolderNode(node) => {
                let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone())
                else {
                    return Task::none();
                };
                let target = node.clone();
                Task::perform(
                    async move { (node, api::fetch_library(&server_url, &tok, &target).await) },
                    |(node, res)| Message::FolderPlayLoaded(node, res),
                )
            }
            Message::PlayShuffled(tracks) => {
                if tracks.is_empty() {
                    return Task::none();
                }
                let mut shuffled = tracks.to_vec();
                native::shuffle_tracks(&mut shuffled, now_seed());
                self.update(Message::PlayTracks(Arc::from(shuffled), 0))
            }
            Message::FolderPlayLoaded(node, result) => match result {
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
            },
            Message::TogglePlayPause => {
                self.send_command(Command::Toggle);
                self.sync_player_state();
                self.schedule_device_report()
            }
            Message::NextTrack => {
                self.send_command(Command::Next);
                self.sync_player_state();
                let mut tasks = self.ensure_current_track_meta();
                tasks.push(self.schedule_device_report());
                Task::batch(tasks)
            }
            Message::PreviousTrack => {
                self.send_command(Command::Previous);
                self.sync_player_state();
                let mut tasks = self.ensure_current_track_meta();
                tasks.push(self.schedule_device_report());
                Task::batch(tasks)
            }
            Message::SeekTo(seconds) => {
                self.lyrics.user_scroll_until = None;
                self.send_command(Command::SeekTo(seconds.max(0.0)));
                self.sync_player_state();
                let lyric_task = self.sync_lyrics_focus(std::time::Instant::now(), false);
                let report_task = self.schedule_device_report();
                Task::batch([lyric_task, report_task])
            }
            Message::ToggleShuffle => {
                self.send_command(Command::Shuffle(None));
                self.sync_player_state();
                self.persist_queue();
                self.schedule_device_report()
            }
            Message::CycleRepeat => {
                self.send_command(Command::Repeat);
                self.sync_player_state();
                self.persist_queue();
                self.schedule_device_report()
            }
            Message::VolumeChanged(volume) => {
                self.playback.volume = volume.clamp(0.0, 1.0);
                self.playback.muted = false;
                self.send_command(Command::Volume(self.playback.volume));
                self.config.volume = Some((self.playback.volume * 100.0).round() as u8);
                self.config.muted = false;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.schedule_device_report()
            }
            Message::ToggleMute => {
                self.playback.muted = !self.playback.muted;
                self.config.muted = self.playback.muted;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.push_settings();
                self.schedule_device_report()
            }
            Message::WaveformLoaded(generation, track_id, cache_key, peaks) => {
                let arc_peaks: Option<Arc<[u8]>> = peaks.map(Arc::from);
                if (self.server.is_some() && self.token.is_some())
                    || cache_key.starts_with("local:")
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
            Message::ToggleWaveform(on) => {
                self.config.waveform = on;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                if on {
                    self.start_waveform_for_current_track()
                } else {
                    self.extras.waveform_generation =
                        self.extras.waveform_generation.wrapping_add(1);
                    self.extras.waveform_task = None;
                    self.extras.waveform_loading = false;
                    self.extras.waveform_peaks = None;
                    Task::none()
                }
            }
            Message::LyricsLoaded(generation, track_id, lyrics_state) => {
                if super::playback::should_apply_lyrics(
                    self.lyrics.generation,
                    self.lyrics.track_id.as_deref(),
                    self.snapshot.as_ref().map(|s| s.track.track_id.as_str()),
                    generation,
                    &track_id,
                ) {
                    self.lyrics.state = lyrics_state;
                    self.lyrics.active_idx = None;
                    self.lyrics.prev_idx = None;
                    self.lyrics.focus_started = None;
                    self.lyrics.focus_t = 1.0;
                    return self.sync_lyrics_focus(std::time::Instant::now(), true);
                }
                Task::none()
            }
            Message::LovedLoaded(track_id, loved) => {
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
            Message::ToggleLove => self.on_toggle_love(),
            Message::LoveSaved(track_id, result) => self.on_love_saved(track_id, result),
            Message::ToggleFullscreen => {
                self.window.fullscreen = !self.window.fullscreen;
                let mode = if self.window.fullscreen {
                    window::Mode::Fullscreen
                } else {
                    window::Mode::Windowed
                };
                window::latest().then(move |id| {
                    id.map_or_else(Task::none, move |wid| window::set_mode(wid, mode))
                })
            }
            Message::ToggleMiniMode => {
                if !self.window.mini {
                    self.window.restore_size = Some((
                        self.window.width.max(FULL_MIN_SIZE.width),
                        self.window.height.max(FULL_MIN_SIZE.height),
                    ));
                    self.window.mini = true;
                    let was_fullscreen = self.window.fullscreen;
                    self.window.fullscreen = false;
                    self.reset_finder();
                    self.close_playlist_picker();
                    self.window.width = MINI_DEFAULT_SIZE.width;
                    self.window.height = MINI_DEFAULT_SIZE.height;
                    window::latest().then(move |id| {
                        let Some(wid) = id else {
                            return Task::none();
                        };
                        let mut tasks = Vec::new();
                        if was_fullscreen {
                            tasks.push(window::set_mode(wid, window::Mode::Windowed));
                        }
                        tasks.push(window::set_min_size(wid, Some(MINI_MIN_SIZE)));
                        tasks.push(window::resize(wid, MINI_DEFAULT_SIZE));
                        tasks.push(window::set_level(wid, window::Level::AlwaysOnTop));
                        Task::batch(tasks)
                    })
                } else {
                    self.window.mini = false;
                    let (rw, rh) = self.window.restore_size.take().unwrap_or_else(|| {
                        let (w, h) = self.config.window_size.unwrap_or((1100, 720));
                        (w as f32, h as f32)
                    });
                    let target = iced::Size::new(rw.clamp(760.0, 3840.0), rh.clamp(520.0, 2160.0));
                    self.window.width = target.width;
                    self.window.height = target.height;
                    let win_task = window::latest().then(move |id| {
                        let Some(wid) = id else {
                            return Task::none();
                        };
                        Task::batch([
                            window::set_level(wid, window::Level::Normal),
                            window::set_min_size(wid, Some(FULL_MIN_SIZE)),
                            window::resize(wid, target),
                        ])
                    });
                    if self.lyrics_on_screen() {
                        self.lyrics.viewport_height = None;
                        self.lyrics.content_height = None;
                        self.lyrics.user_scroll_until = None;
                        Task::batch([
                            win_task,
                            self.sync_lyrics_focus(std::time::Instant::now(), true),
                        ])
                    } else {
                        win_task
                    }
                }
            }
            Message::ToggleTheaterLyrics => {
                self.lyrics.theater_shown = !self.lyrics.theater_shown;
                self.lyrics.active_idx = None;
                self.lyrics.prev_idx = None;
                self.lyrics.focus_started = None;
                self.lyrics.focus_t = 1.0;
                self.lyrics.scroll_glide.stop();
                self.lyrics.user_scroll_until = None;
                self.lyrics.pending_snap = false;
                self.lyrics.needs_measured_snap = false;
                self.lyrics.viewport_height = None;
                self.lyrics.content_height = None;
                self.sync_lyrics_focus(std::time::Instant::now(), true)
            }
            Message::ToggleLyricsPanel => {
                self.lyrics.panel_open = !self.lyrics.panel_open;
                self.lyrics.active_idx = None;
                self.lyrics.prev_idx = None;
                self.lyrics.focus_started = None;
                self.lyrics.focus_t = 1.0;
                self.lyrics.scroll_glide.stop();
                self.lyrics.user_scroll_until = None;
                self.lyrics.pending_snap = false;
                self.lyrics.needs_measured_snap = false;
                self.lyrics.viewport_height = None;
                self.lyrics.content_height = None;
                self.sync_lyrics_focus(std::time::Instant::now(), true)
            }
            Message::RefreshDevices => self.on_refresh_devices(),
            Message::DevicesLoaded(result) => self.on_devices_loaded(result),
            Message::DevicePollTick => self.on_device_poll_tick(),
            Message::DeviceStreamEvent(event) => match event {
                crate::app::devices::DeviceStreamEvent::CommandsReady => {
                    self.take_pending_commands(false)
                }
                crate::app::devices::DeviceStreamEvent::DeviceUpdated(device) => {
                    let cover = device.state.track.as_ref().and_then(|t| t.cover.clone());
                    crate::app::devices::merge_remote_device(&mut self.devices.list, *device);
                    cover
                        .and_then(|key| self.request_cover(&key))
                        .unwrap_or_else(Task::none)
                }
                crate::app::devices::DeviceStreamEvent::DeviceGone(id) => {
                    self.devices.list.retain(|d| d.id != id);
                    Task::none()
                }
            },
            Message::ReportDeviceDue(generation) => {
                if generation != self.devices.report_gen {
                    return Task::none();
                }
                self.sync_player_state();
                let mut tasks = self.ensure_current_track_meta();
                tasks.push(self.send_device_report());
                Task::batch(tasks)
            }
            Message::DeviceReportDone(result) => {
                if let Err(err) = result
                    && err.is_signed_out()
                {
                    self.signed_out = true;
                    self.status_error = Some(err.message().to_string());
                }
                Task::none()
            }
            Message::RemoteCommandsReceived {
                commands,
                report_if_empty,
            } => {
                if commands.is_empty() {
                    return if report_if_empty {
                        self.send_device_report()
                    } else {
                        Task::none()
                    };
                }
                let mut tasks = Vec::new();
                for command in commands {
                    tasks.push(self.apply_remote_command(command));
                }
                tasks.push(self.schedule_device_report());
                Task::batch(tasks)
            }
            Message::SendRemoteCommand(to, command) => {
                let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone())
                else {
                    return Task::none();
                };
                Task::perform(
                    async move { api::send_device_command(&server_url, &tok, &to, command).await },
                    Message::RemoteCommandDone,
                )
            }
            Message::TransferToDevice(to) => self.on_transfer_to_device(to),
            Message::PullFromDevice(from) => {
                let command = serde_json::json!({
                    "do": "send",
                    "to": self.devices.id.clone(),
                });
                self.update(Message::SendRemoteCommand(from, command))
            }
            Message::RemoteCommandDone(result) => self.on_remote_command_done(result),
            Message::QueueJump(index) => {
                self.send_command(Command::JumpAt(index));
                self.sync_player_state();
                self.persist_queue();
                let mut tasks = self.ensure_current_track_meta();
                tasks.push(self.schedule_device_report());
                Task::batch(tasks)
            }
            Message::QueueMove(from, to) => {
                self.send_command(Command::MoveAt(from, to));
                self.sync_player_state();
                self.persist_queue();
                self.schedule_device_report()
            }
            Message::QueueRemove(index) => {
                self.send_command(Command::RemoveAt(index));
                self.sync_player_state();
                self.persist_queue();
                self.schedule_device_report()
            }
            Message::StartRadio(seed) => self.on_start_radio(seed),
            Message::StopRadio => {
                self.stop_radio();
                Task::none()
            }
            Message::RadioStarted {
                generation,
                seed,
                result,
            } => self.on_radio_started(generation, seed, result),
            Message::RadioRefilled { generation, result } => {
                self.on_radio_refilled(generation, result)
            }
            Message::ToggleLevelling(on) => {
                self.playback.levelling = on;
                self.config.levelling = on;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.push_settings();
                Task::none()
            }
            Message::ToggleAutoplay(on) => {
                self.config.autoplay = on;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                Task::none()
            }
            Message::CrossfadePicked(choice) => {
                self.playback.crossfade = choice.0;
                self.config.crossfade = choice.0.round().clamp(0.0, 12.0) as u8;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.push_settings();
                Task::none()
            }
            Message::ToggleEqualizer(on) => {
                self.playback.equalizer = Equalizer::new(on, &self.playback.equalizer.bands);
                self.save_eq_and_push();
                Task::none()
            }
            Message::EqBandChanged(index, db) => {
                if index < EQ_BAND_COUNT {
                    let mut bands = self.playback.equalizer.bands;
                    bands[index] = db;
                    self.playback.equalizer = Equalizer::new(self.playback.equalizer.on, &bands);
                    self.save_eq_and_push();
                }
                Task::none()
            }
            Message::ResetEq => {
                self.playback.equalizer =
                    Equalizer::new(self.playback.equalizer.on, &[0.0; EQ_BAND_COUNT]);
                self.save_eq_and_push();
                Task::none()
            }
            Message::ToggleVisualizer(on) => {
                self.playback.visualizer.on = on;
                self.save_visualizer_and_push();
                Task::none()
            }
            Message::VisualizerStylePicked(choice) => {
                self.playback.visualizer.style = choice.0;
                self.save_visualizer_and_push();
                Task::none()
            }
            Message::VisualizerBouncePicked(choice) => {
                self.playback.visualizer.bounce = choice.0;
                self.save_visualizer_and_push();
                Task::none()
            }
            Message::VisualizerBarsPicked(bars) => {
                self.playback.visualizer = Visualizer::new(
                    self.playback.visualizer.on,
                    self.playback.visualizer.style,
                    self.playback.visualizer.bounce,
                    bars,
                );
                self.save_visualizer_and_push();
                Task::none()
            }
            Message::ToggleTheme(dark) => {
                self.window.dark = dark;
                self.config.theme = Some(if dark { "dark" } else { "light" }.into());
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.sync_dynamic_accent();
                Task::none()
            }
            Message::SleepPicked(choice) => {
                let req = match choice {
                    SleepChoice::Off => None,
                    SleepChoice::AfterSong => Some(SleepRequest::AfterSong),
                    SleepChoice::Minutes(m) => Some(SleepRequest::Seconds(f64::from(m) * 60.0)),
                };
                self.send_command(Command::Sleep(req));
                self.sync_player_state();
                self.schedule_device_report()
            }
            Message::AccentPicked(hex) => {
                self.config.icon_accent = (hex != DEFAULT_ACCENT).then_some(hex);
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.desktop.recolor(self.config.icon_accent);
                self.sync_dynamic_accent();
                let icon = crate::app_icon(self.config.icon_accent);
                window::latest().then(move |id| match (id, icon.clone()) {
                    (Some(wid), Some(ic)) => window::set_icon(wid, ic),
                    _ => Task::none(),
                })
            }
            Message::ToggleAccentFromCover(on) => {
                self.config.accent_from_cover = on;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.sync_dynamic_accent();
                Task::none()
            }
            Message::ToggleKeepRunning(on) => {
                self.config.keep_running = on;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                Task::none()
            }
            Message::ToggleAutostart(on) => self.on_toggle_autostart(on),
            Message::AutostartApplied(result) => self.on_autostart_applied(result),
            Message::ToggleScrobbling(on) => {
                self.config.scrobbling = on;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.desktop
                    .set_scrobbler(self.config.scrobbling, self.config.players.clone());
                self.scrobble_status = self.desktop.scrobbler_status();
                Task::none()
            }
            Message::ToggleExternalPlayer(id, on) => {
                self.config.players.insert(id, on);
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.desktop
                    .set_scrobbler(self.config.scrobbling, self.config.players.clone());
                self.scrobble_status = self.desktop.scrobbler_status();
                Task::none()
            }
            Message::RetryScrobbleQueue => {
                self.desktop.nudge_flush();
                self.scrobble_status = self.desktop.scrobbler_status();
                Task::none()
            }
            Message::ToggleDiscord(on) => {
                self.config.discord = on;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.desktop
                    .set_discord(self.config.discord, self.config.discord_app_id.clone());
                Task::none()
            }
            Message::DiscordAppIdChanged(value) => self.on_discord_app_id_changed(value),
            Message::SocialPollTick => self.on_social_poll_tick(),
            Message::TodayLoaded(today_stats) => {
                if today_stats.is_some() {
                    self.social.today = today_stats;
                }
                Task::none()
            }
            Message::FriendsLoaded(list) => {
                self.social.friends = list;
                Task::none()
            }
            Message::PlayFriend(friend) => self.on_play_friend(friend),
            Message::CheckForUpdates => {
                if matches!(self.update_check, UpdateCheckState::Checking) {
                    return Task::none();
                }
                self.update_check = UpdateCheckState::Checking;
                Task::perform(
                    soundscape_core::updates::check_native(NATIVE_VERSION),
                    Message::UpdateChecked,
                )
            }
            Message::UpdateChecked(result) => {
                self.update_check = match result {
                    soundscape_core::updates::NativeUpdateCheck::UpToDate => {
                        UpdateCheckState::UpToDate
                    }
                    soundscape_core::updates::NativeUpdateCheck::Available { version, url } => {
                        UpdateCheckState::Available { version, url }
                    }
                    soundscape_core::updates::NativeUpdateCheck::Error(err) => {
                        UpdateCheckState::Error(err)
                    }
                };
                Task::none()
            }
            Message::OpenUpdateDownload(url) => {
                if let Err(err) = soundscape_core::host::open_url(&url) {
                    self.update_check =
                        UpdateCheckState::Error(format!("Couldn't open browser: {err}"));
                }
                Task::none()
            }
            Message::LocalDirInputChanged(value) => {
                self.local.dir_input = value;
                self.local.picker_error = None;
                Task::none()
            }
            Message::AddLocalDirSubmitted => {
                let raw = self.local.dir_input.clone();
                self.add_local_dir_path(&raw)
            }
            Message::PickLocalDir => self.on_pick_local_dir(),
            Message::LocalDirPicked(result) => self.on_local_dir_picked(result),
            Message::RemoveLocalDir(dir) => self.on_remove_local_dir(dir),
            Message::RescanLocalFiles => self.rescan_local_files(),
            Message::LocalFilesScanned(result) => self.on_local_files_scanned(result),
            Message::LocalTabChanged(tab) => {
                self.local.tab = tab;
                self.local.selected_album = None;
                self.local.selected_folder = None;
                self.local.local_scroll.reset();
                Task::none()
            }
            Message::LocalFilterChanged(filter) => {
                self.local.filter = filter;
                self.local.selected_album = None;
                self.local.selected_folder = None;
                self.local.local_scroll.reset();
                if self.nav.screen == Screen::LocalFiles {
                    Task::none()
                } else {
                    self.navigate_to(Screen::LocalFiles, true)
                }
            }
            Message::OpenLocalAlbum(artist, album) => {
                self.local.selected_album = Some((artist, album));
                self.local.selected_folder = None;
                self.navigate_to(Screen::LocalFiles, true)
            }
            Message::OpenLocalFolder(folder) => {
                self.local.selected_folder = Some(folder);
                self.local.selected_album = None;
                self.local.local_scroll.reset();
                self.navigate_to(Screen::LocalFiles, true)
            }
            Message::LocalBackToList => {
                self.local.selected_album = None;
                self.local.selected_folder = None;
                self.local.local_scroll.reset();
                Task::none()
            }
            Message::LibraryScrolled(offset_y, viewport_h) => {
                let header_h = if self.nav.current_node.starts_with("album:")
                    || super::playlists::playlist_id_from_node(&self.nav.current_node).is_some()
                    || self.nav.current_node.starts_with("library:")
                {
                    170.0
                } else {
                    0.0
                };
                let total = self.nav.page_songs.len();
                let prev = crate::virtual_list::visible_window(
                    total,
                    70.0,
                    header_h,
                    self.nav.library_scroll,
                    self.window.height,
                    crate::virtual_list::OVERSCAN_ROWS,
                );
                self.nav.library_scroll.update(offset_y, viewport_h);
                if total > crate::virtual_list::VIRTUALIZE_THRESHOLD {
                    let next = crate::virtual_list::visible_window(
                        total,
                        70.0,
                        header_h,
                        self.nav.library_scroll,
                        self.window.height,
                        crate::virtual_list::OVERSCAN_ROWS,
                    );
                    if prev.start != next.start || prev.end != next.end {
                        let songs = Arc::clone(&self.nav.page_songs);
                        return self.fetch_visible_track_covers(&songs, next.start, next.end);
                    }
                }
                Task::none()
            }
            Message::QueueScrolled(offset_y, viewport_h) => {
                let total = self.queue_tracks.len();
                let prev = crate::virtual_list::visible_window(
                    total,
                    66.0,
                    0.0,
                    self.queue_scroll,
                    self.window.height,
                    crate::virtual_list::OVERSCAN_ROWS,
                );
                self.queue_scroll.update(offset_y, viewport_h);
                if total > crate::virtual_list::VIRTUALIZE_THRESHOLD {
                    let next = crate::virtual_list::visible_window(
                        total,
                        66.0,
                        0.0,
                        self.queue_scroll,
                        self.window.height,
                        crate::virtual_list::OVERSCAN_ROWS,
                    );
                    if prev.start != next.start || prev.end != next.end {
                        return self.fetch_missing_queue_covers();
                    }
                }
                Task::none()
            }
            Message::LocalScrolled(offset_y, viewport_h) => {
                let total = self.local.songs_pool.len();
                let prev = crate::virtual_list::visible_window(
                    total,
                    68.0,
                    0.0,
                    self.local.local_scroll,
                    self.window.height,
                    crate::virtual_list::OVERSCAN_ROWS,
                );
                self.local.local_scroll.update(offset_y, viewport_h);
                if self.local.tab == crate::app::state::LocalTab::Songs
                    && self.local.selected_album.is_none()
                    && self.local.selected_folder.is_none()
                    && self.local.filter.trim().is_empty()
                    && total > crate::virtual_list::VIRTUALIZE_THRESHOLD
                {
                    let next = crate::virtual_list::visible_window(
                        total,
                        68.0,
                        0.0,
                        self.local.local_scroll,
                        self.window.height,
                        crate::virtual_list::OVERSCAN_ROWS,
                    );
                    if prev.start != next.start || prev.end != next.end {
                        let songs = Arc::clone(&self.local.songs_pool);
                        return self.fetch_visible_track_covers(&songs, next.start, next.end);
                    }
                }
                Task::none()
            }
            Message::Disconnect => self.on_disconnect(),
        }
    }
}
