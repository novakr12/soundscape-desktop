use crate::api::{self, LyricsState};
use crate::app::{App, Message, Screen};
use crate::desktop::ExternalScrobbleStatus;
use iced::Task;
use soundscape_core::host::async_runtime;
use soundscape_core::queue::change_account;
use soundscape_core::{keyring, server};
use std::sync::Arc;
use url::Url;

impl App {
    pub(super) fn on_connect_submitted(&mut self) -> Task<Message> {
        if self.setup.connecting {
            return Task::none();
        }
        let server = match server::normalize_address(&self.setup.server) {
            Ok(url) => url,
            Err(err) => {
                self.setup.error = Some(err);
                return Task::none();
            }
        };
        let token = self.setup.token.trim().to_string();
        if token.is_empty() {
            self.setup.error = Some("Enter an API token from Connect in Soundscape.".into());
            return Task::none();
        }
        self.setup.connecting = true;
        self.setup.error = None;
        Task::perform(
            async move {
                let user = api::validate_connection(&server, &token).await?;
                Ok((server, token, user))
            },
            Message::ConnectionValidated,
        )
    }

    pub(super) fn on_connection_validated(
        &mut self,
        result: Result<(Url, String, String), String>,
    ) -> Task<Message> {
        match result {
            Ok((server_url, token, user)) => {
                self.setup.connecting = false;
                let previous = self.config.clone();
                let normalized_server = server_url.as_str().trim_end_matches('/');
                let same_account = previous
                    .server
                    .as_deref()
                    .is_some_and(|s| s.trim_end_matches('/') == normalized_server)
                    && previous
                        .user
                        .as_deref()
                        .is_none_or(|u| u.eq_ignore_ascii_case(&user));
                self.config.server = Some(normalized_server.into());
                self.config.user = Some(user);
                self.config.token = Some(token.clone());
                change_account(&self.dir, &previous, &self.config);
                let keyring_task = if self.in_keyring {
                    let tok = token.clone();
                    Task::perform(
                        async move { keyring::write(Some(tok)).await },
                        Message::KeyringSaved,
                    )
                } else {
                    Task::none()
                };
                self.server = Some(server_url);
                self.token = Some(token);
                self.setup.keyring_note = None;
                self.setup.keyring_task = None;
                self.setup.late_token = None;
                let mut tasks = vec![keyring_task, self.schedule_config_save()];
                if same_account && self.player.is_none() {
                    tasks.extend(self.restore_queue());
                }
                tasks.push(self.load_after_sign_in());
                Task::batch(tasks)
            }
            Err(err) => match self.setup.typed_token_failed(err) {
                Some(token) => self.sign_in_from_keyring(token),
                None => Task::none(),
            },
        }
    }

    fn load_after_sign_in(&mut self) -> Task<Message> {
        self.nav.account_gen = self.nav.account_gen.wrapping_add(1);
        self.setup.token.clear();
        self.setup.error = None;
        self.signed_out = false;
        self.nav.page_error = None;
        self.finder.error = None;
        self.status_error = None;
        self.nav.back.clear();
        self.nav.forward.clear();
        self.nav.screen = Screen::Library("albums:added".into());
        Task::batch([
            self.update(Message::LoadNode("albums:added".into())),
            self.fetch_sidebar_libraries(),
            self.fetch_sidebar_playlists(),
            self.update(Message::RefreshDevices),
            self.send_device_report(),
            self.update(Message::SocialPollTick),
        ])
    }

    pub(super) fn wait_for_keyring(
        &mut self,
        login: keyring::LateLogin,
        note: &str,
    ) -> Task<Message> {
        let (task, handle) = Task::perform(login, Message::LateLogin).abortable();
        self.setup.keyring_note = Some(note.into());
        self.setup.keyring_task = Some(handle.abort_on_drop());
        task
    }

    pub(super) fn on_late_login(
        &mut self,
        result: Result<Option<String>, String>,
    ) -> Task<Message> {
        if self.setup.keyring_task.take().is_none() {
            return Task::none();
        }
        let token = match result {
            Ok(token) => token,
            Err(err) => {
                self.setup.keyring_note = Some(err);
                return Task::none();
            }
        };
        self.in_keyring = true;
        match self.setup.keyring_opened(token) {
            Some(token) => self.sign_in_from_keyring(token),
            None => Task::none(),
        }
    }

    fn sign_in_from_keyring(&mut self, token: String) -> Task<Message> {
        self.config.token = Some(token.clone());
        self.token = Some(token);
        let mut tasks = self.restore_queue();
        tasks.push(self.load_after_sign_in());
        Task::batch(tasks)
    }

    pub(super) fn on_sign_in_again(&mut self) -> Task<Message> {
        if self.setup.server.trim().is_empty() {
            if let Some(server_url) = &self.server {
                self.setup.server = server_url.as_str().trim_end_matches('/').to_string();
            } else if let Some(saved) = &self.config.server {
                self.setup.server = saved.clone();
            }
        }
        self.nav.account_gen = self.nav.account_gen.wrapping_add(1);
        self.token = None;
        self.stop_radio();
        self.radio.gave_up_on = None;
        self.player = None;
        self.snapshot = None;
        self.queue_tracks.clear();
        self.queue_position = 0;
        self.queue_version = 0;
        self.queue_scroll.reset();
        self.nav.page = None;
        self.nav.page_songs = Arc::from([]);
        self.nav.library_scroll.reset();
        self.nav.page_loading = false;
        self.nav.page_error = None;
        self.cover_queue.clear();
        self.reset_finder();
        self.status_error = None;
        self.signed_out = false;
        self.setup.error = Some(
            "Your saved API token was rejected. Paste a fresh token from your server's Connect page."
                .into(),
        );
        Task::none()
    }

    pub(super) fn on_open_connect_page(&mut self) -> Task<Message> {
        match server::normalize_address(&self.setup.server)
            .ok()
            .and_then(|url| api::connect_page_url(&url))
        {
            Some(url) => {
                if let Err(err) = soundscape_core::host::open_url(url.as_str()) {
                    self.setup.error = Some(format!("Couldn't open browser: {err}"));
                }
            }
            None => {
                self.setup.error = Some("Enter a valid Soundscape server address first.".into());
            }
        }
        Task::none()
    }

    pub(super) fn on_disconnect(&mut self) -> Task<Message> {
        if self.setup.server.trim().is_empty()
            && let Some(saved) = &self.config.server
        {
            self.setup.server = saved.clone();
        }
        if let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) {
            let id = self.devices.id.clone();
            async_runtime::spawn(async move {
                api::leave_device(&server_url, &tok, &id).await;
            });
        }
        self.nav.account_gen = self.nav.account_gen.wrapping_add(1);
        self.stop_radio();
        self.radio.gave_up_on = None;
        self.player = None;
        self.snapshot = None;
        self.queue_tracks.clear();
        self.queue_position = 0;
        self.queue_version = 0;
        self.queue_scroll.reset();
        self.nav.page = None;
        self.nav.page_songs = Arc::from([]);
        self.nav.library_scroll.reset();
        self.nav.sidebar_libraries.clear();
        self.nav.sidebar_playlists.clear();
        self.playlists = Default::default();
        self.nav.back.clear();
        self.nav.forward.clear();
        self.nav.page_loading = false;
        self.nav.page_error = None;
        self.cover_queue.clear();
        self.reset_finder();
        self.status_error = None;
        self.setup.error = None;
        self.signed_out = false;
        self.extras.reset_waveform(true);
        self.extras.loved_track_id = None;
        self.extras.loved = false;
        self.lyrics.reset_track(None, LyricsState::Idle);
        self.devices.list.clear();
        self.devices.error = None;
        self.devices.last_report_key = None;
        self.devices.report_gen = self.devices.report_gen.wrapping_add(1);
        self.social.today = None;
        self.social.friends.clear();
        self.scrobble_status = ExternalScrobbleStatus::default();
        self.autostart_error = None;
        self.desktop
            .set_scrobbler(self.config.scrobbling, self.config.players.clone());
        self.window.hidden_to_tray = false;
        let exit_fs_task = if self.window.fullscreen {
            self.window.fullscreen = false;
            self.window
                .id
                .map(|id| iced::window::set_mode(id, iced::window::Mode::Windowed))
                .unwrap_or_else(Task::none)
        } else {
            Task::none()
        };
        self.lyrics.theater_shown = true;
        self.nav.artist_detail = None;
        self.nav.album_detail = None;
        self.nav.song_detail = None;
        self.cover_queue.clear();
        self.covers.pin(None);
        self.server = None;
        self.token = None;
        let previous = self.config.clone();
        self.config.token = None;
        self.config.user = None;
        change_account(&self.dir, &previous, &self.config);
        async_runtime::spawn(async move {
            let _ = keyring::write(None).await;
        });
        keyring::save(&self.config, &self.dir, self.in_keyring);
        self.forget_saved_queue();
        exit_fs_task
    }
}
