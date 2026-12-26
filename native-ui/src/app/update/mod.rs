use crate::api::{self};
use crate::app::format::now_seed;
use crate::app::{App, Message, NATIVE_VERSION, SHUFFLE_NODE, Screen, UpdateCheckState};
use crate::theme::DEFAULT_ACCENT;
use iced::Task;
use iced::widget::operation;
use soundscape_core::keyring;
use soundscape_core::native::{self, Command, EQ_BAND_COUNT, Equalizer};
use std::sync::Arc;

mod handlers;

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
            Message::ScaleFactorChanged(scale) => self.on_scale_factor_changed(scale),
            Message::WindowResized(width, height) => self.on_window_resized(width, height),
            Message::CloseRequested(id) => self.on_close_requested(id),
            Message::SwitchScreen(screen) => self.navigate_to(screen, true),
            Message::ToggleScreen(screen) => self.toggle_screen(screen),
            Message::NavBack => self.on_nav_step(false),
            Message::NavForward => self.on_nav_step(true),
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
            Message::KeyringSaved(result) => {
                if let Err(err) = result {
                    eprintln!("Keeping the login in the settings file: {err}");
                    self.in_keyring = false;
                    return self.schedule_config_save();
                }
                Task::none()
            }
            Message::LateLogin(result) => self.on_late_login(result),
            Message::RetryKeyring => self.wait_for_keyring(
                keyring::ask_again(),
                "Waiting for the keyring. You can also paste a token.",
            ),
            Message::FlushConfigSave => self.on_flush_config_save(),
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
            Message::FinderAlbumActionLoaded {
                action,
                tracks,
                request,
            } => self.on_finder_album_action_loaded(action, tracks, request),
            Message::OpenArtist { name, cover } => self.on_open_artist(name, cover),
            Message::ArtistDetailLoaded(name, boxed) => self.on_artist_detail_loaded(name, *boxed),
            Message::OpenAlbum {
                artist,
                title,
                cover,
            } => self.on_open_album(artist, title, cover),
            Message::AlbumDetailLoaded(artist, title, boxed) => {
                self.on_album_detail_loaded(artist, title, *boxed)
            }
            Message::OpenSong(track) => self.on_open_any_song(track),
            Message::SongDetailLoaded(track_id, boxed) => {
                self.on_song_detail_loaded(track_id, *boxed)
            }
            Message::LoadNode(node) => {
                self.reset_finder();
                if node == SHUFFLE_NODE {
                    self.next_play_request();
                }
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
                song_id,
            } => self.on_remove_track_from_playlist(playlist_id, song_index, song_id),
            Message::PlaylistTrackRemoved(result) => self.on_playlist_track_removed(result),
            Message::DismissPlaylistNotice => {
                self.playlists.notice = None;
                self.playlists.notice_ticks = 0;
                Task::none()
            }
            Message::CoverLoaded(key, decoded) => self.on_cover_loaded(key, decoded),
            Message::PlayTracks(tracks, position) => self.on_play_tracks(tracks, position),
            Message::EnqueueTrack(track, next) => self.on_enqueue_track(track, next),
            Message::EnqueueTracks(tracks, next) => self.on_enqueue_tracks(tracks, next),
            Message::ClearQueue => self.on_clear_queue(),
            Message::PlayFolderNode(node) => self.on_play_folder_node(node),
            Message::PlayShuffled(tracks) => {
                if tracks.is_empty() {
                    return Task::none();
                }
                let mut shuffled = tracks.to_vec();
                native::shuffle_tracks(&mut shuffled, now_seed());
                self.update(Message::PlayTracks(Arc::from(shuffled), 0))
            }
            Message::FolderPlayLoaded(node, result, request) => {
                self.on_folder_play_loaded(node, result, request)
            }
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
                if let Some(now) = &mut self.snapshot {
                    now.time = seconds.max(0.0).min(now.duration.unwrap_or(f64::MAX));
                    self.snapshot_at = std::time::Instant::now();
                }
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
                Task::batch([self.schedule_config_save(), self.schedule_device_report()])
            }
            Message::ToggleMute => {
                self.playback.muted = !self.playback.muted;
                self.config.muted = self.playback.muted;
                self.push_settings();
                Task::batch([self.schedule_config_save(), self.schedule_device_report()])
            }
            Message::WaveformLoaded(generation, track_id, cache_key, peaks) => {
                self.on_waveform_loaded(generation, track_id, cache_key, peaks)
            }
            Message::ToggleWaveform(on) => self.on_toggle_waveform(on),
            Message::LyricsLoaded(generation, track_id, lyrics_state) => {
                self.on_lyrics_loaded(generation, track_id, lyrics_state)
            }
            Message::LovedLoaded(track_id, loved) => self.on_loved_loaded(track_id, loved),
            Message::ToggleLove => self.on_toggle_love(),
            Message::LoveSaved(track_id, wanted, result) => {
                self.on_love_saved(track_id, wanted, result)
            }
            Message::ToggleFullscreen => self.on_toggle_fullscreen(),
            Message::ToggleMiniMode => self.on_toggle_mini_mode(),
            Message::ToggleTheaterLyrics => {
                self.lyrics.theater_shown = !self.lyrics.theater_shown;
                self.lyrics.reset_view();
                self.sync_lyrics_focus(std::time::Instant::now(), true)
            }
            Message::ToggleLyricsPanel => {
                self.lyrics.panel_open = !self.lyrics.panel_open;
                self.lyrics.reset_view();
                self.sync_lyrics_focus(std::time::Instant::now(), true)
            }
            Message::RefreshDevices => self.on_refresh_devices(),
            Message::DevicesLoaded(result) => self.on_devices_loaded(result),
            Message::DevicePollTick => self.on_device_poll_tick(),
            Message::DeviceStreamEvent(event) => self.on_device_stream_event(event),
            Message::ReportDeviceDue(generation) => self.on_report_device_due(generation),
            Message::DeviceReportDone(result) => self.on_device_report_done(result),
            Message::RemoteCommandsReceived {
                commands,
                report_if_empty,
            } => self.on_remote_commands_received(commands, report_if_empty),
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
            Message::TransferDone {
                was_playing,
                result,
            } => self.on_transfer_done(was_playing, result),
            Message::QueueJump(index) => {
                self.send_command(Command::JumpAt(index));
                self.sync_player_state();
                self.persist_queue();
                let mut tasks = self.ensure_current_track_meta();
                tasks.push(self.schedule_device_report());
                Task::batch(tasks)
            }
            Message::QueueMove(from, to) => self.on_queue_move(from, to),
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
            Message::StreamQualityPicked(choice) => {
                self.config.stream_quality = choice.0;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.push_settings();
                Task::none()
            }
            Message::DownloadQualityPicked(choice) => {
                self.config.download_quality = choice.0;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                Task::none()
            }
            Message::ToggleEqualizer(on) => {
                self.playback.equalizer = Equalizer::new(on, &self.playback.equalizer.bands);
                self.save_eq_and_push()
            }
            Message::EqBandChanged(index, db) => self.on_eq_band_changed(index, db),
            Message::ToggleSaveQueuePlaylist => self.on_toggle_save_queue_playlist(),
            Message::QueueSaveNameChanged(value) => {
                self.playlists.queue_save_name = value;
                self.playlists.queue_save_error = None;
                Task::none()
            }
            Message::SaveQueuePlaylistSubmitted => self.on_save_queue_playlist_submitted(),
            Message::QueuePlaylistSavedResult(result) => self.on_queue_playlist_saved(result),
            Message::EqPresetPicked(name) => self.on_eq_preset_picked(name),
            Message::EqPresetNameChanged(value) => {
                self.playback.eq_preset_input = value;
                Task::none()
            }
            Message::SaveEqPreset => self.on_save_eq_preset(),
            Message::DeleteEqPreset(name) => {
                self.config
                    .eq_presets
                    .retain(|p| !p.name.eq_ignore_ascii_case(&name));
                keyring::save(&self.config, &self.dir, self.in_keyring);
                Task::none()
            }
            Message::ResetEq => {
                self.playback.equalizer =
                    Equalizer::new(self.playback.equalizer.on, &[0.0; EQ_BAND_COUNT]);
                self.save_eq_and_push()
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
            Message::VisualizerBarsPicked(bars) => self.on_visualizer_bars_picked(bars),
            Message::ToggleTheme(dark) => {
                self.window.dark = dark;
                self.config.theme = Some(if dark { "dark" } else { "light" }.into());
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.sync_dynamic_accent();
                Task::none()
            }
            Message::SleepPicked(choice) => self.on_sleep_picked(choice),
            Message::AccentPicked(hex) => {
                self.config.icon_accent = (hex != DEFAULT_ACCENT).then_some(hex);
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.sync_dynamic_accent();
                self.recolor_app_icon()
            }
            Message::ToggleAccentFromCover(on) => {
                self.config.accent_from_cover = on;
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.sync_dynamic_accent();
                self.recolor_app_icon()
            }
            Message::ToggleAccentTheme(on) => {
                self.config.accent_theme = on;
                keyring::save(&self.config, &self.dir, self.in_keyring);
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
            Message::UpdateChecked(result) => self.on_update_checked(result),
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
                self.show_local_list_from_top()
            }
            Message::LocalFilterChanged(filter) => self.on_local_filter_changed(filter),
            Message::OpenLocalAlbum(artist, album) => {
                self.local.selected_album = Some((artist, album));
                self.local.selected_folder = None;
                self.show_local_list_from_top()
            }
            Message::OpenLocalFolder(folder) => {
                self.local.selected_folder = Some(folder);
                self.local.selected_album = None;
                self.show_local_list_from_top()
            }
            Message::LocalBackToList => {
                self.local.selected_album = None;
                self.local.selected_folder = None;
                self.show_local_list_from_top()
            }
            Message::LibraryScrolled(offset_y, viewport_h) => {
                self.on_library_scrolled(offset_y, viewport_h)
            }
            Message::QueueScrolled(offset_y, viewport_h) => {
                self.on_queue_scrolled(offset_y, viewport_h)
            }
            Message::LocalScrolled(offset_y, viewport_h) => {
                self.on_local_scrolled(offset_y, viewport_h)
            }
            Message::StartOfflineDownload {
                group_key,
                kind,
                title,
                subtitle,
                cover,
                tracks,
            } => self.on_start_offline_download(crate::app::offline::OfflineGroupSpec {
                group_key,
                kind,
                title,
                subtitle,
                cover,
                tracks,
            }),
            Message::OfflineTrackDownloaded {
                group_key,
                track,
                result,
            } => self.on_offline_track_downloaded(group_key, track, result),
            Message::CancelOfflineDownload => self.on_cancel_offline_download(),
            Message::RemoveOfflineGroup(key) => self.on_remove_offline_group(key),
            Message::RemoveAllOffline => self.on_remove_all_offline(),
            Message::Disconnect => self.on_disconnect(),
        }
    }
}
