use super::*;

impl App {
    pub(super) fn on_connect_submitted(&mut self) -> Task<Message> {
        if self.connecting {
            return Task::none();
        }
        let server = match server::normalize_address(&self.setup_server) {
            Ok(url) => url,
            Err(err) => {
                self.setup_error = Some(err);
                return Task::none();
            }
        };
        let token = self.setup_token.trim().to_string();
        if token.is_empty() {
            self.setup_error = Some("Enter an API token from Connect in Soundscape.".into());
            return Task::none();
        }
        self.connecting = true;
        self.setup_error = None;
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
        self.connecting = false;
        match result {
            Ok((server_url, token, user)) => {
                self.config.server = Some(server_url.as_str().trim_end_matches('/').into());
                self.config.user = Some(user);
                self.config.token = Some(token.clone());
                if self.in_keyring
                    && let Err(err) = async_runtime::block_on(keyring::write(Some(token.clone())))
                {
                    eprintln!("Keeping the login in the settings file: {err}");
                    self.in_keyring = false;
                }
                keyring::save(&self.config, &self.dir, self.in_keyring);
                self.server = Some(server_url);
                self.token = Some(token);
                self.setup_token.clear();
                self.setup_error = None;
                self.signed_out = false;
                self.page_error = None;
                self.finder_error = None;
                self.status_error = None;
                self.nav_back.clear();
                self.nav_forward.clear();
                self.screen = Screen::Library("albums:added".into());
                return Task::batch([
                    self.update(Message::LoadNode("albums:added".into())),
                    self.fetch_sidebar_playlists(),
                    self.update(Message::RefreshDevices),
                    self.update(Message::SocialPollTick),
                ]);
            }
            Err(err) => {
                self.setup_error = Some(err);
            }
        }
        Task::none()
    }

    pub(super) fn on_sign_in_again(&mut self) -> Task<Message> {
        if self.setup_server.trim().is_empty() {
            if let Some(server_url) = &self.server {
                self.setup_server = server_url.as_str().trim_end_matches('/').to_string();
            } else if let Some(saved) = &self.config.server {
                self.setup_server = saved.clone();
            }
        }
        self.token = None;
        self.player = None;
        self.snapshot = None;
        self.page = None;
        self.page_loading = false;
        self.page_error = None;
        self.cover_queue.clear();
        self.reset_finder();
        self.status_error = None;
        self.signed_out = false;
        self.setup_error = Some(
            "Your saved API token was rejected. Paste a fresh token from your server's Connect page."
                .into(),
        );
        Task::none()
    }

    pub(super) fn on_open_connect_page(&mut self) -> Task<Message> {
        match server::normalize_address(&self.setup_server)
            .ok()
            .and_then(|url| api::connect_page_url(&url))
        {
            Some(url) => {
                if let Err(err) = soundscape_core::host::open_url(url.as_str()) {
                    self.setup_error = Some(format!("Couldn't open browser: {err}"));
                }
            }
            None => {
                self.setup_error = Some("Enter a valid Soundscape server address first.".into());
            }
        }
        Task::none()
    }

    pub(super) fn on_disconnect(&mut self) -> Task<Message> {
        if self.setup_server.trim().is_empty()
            && let Some(saved) = &self.config.server
        {
            self.setup_server = saved.clone();
        }
        if let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) {
            let id = self.device_id.clone();
            async_runtime::spawn(async move {
                api::leave_device(&server_url, &tok, &id).await;
            });
        }
        self.player = None;
        self.snapshot = None;
        self.queue_tracks.clear();
        self.last_lyric_frame = None;
        self.page = None;
        self.sidebar_playlists.clear();
        self.nav_back.clear();
        self.nav_forward.clear();
        self.page_loading = false;
        self.page_error = None;
        self.cover_queue.clear();
        self.reset_finder();
        self.status_error = None;
        self.setup_error = None;
        self.signed_out = false;
        self.lyrics_track_id = None;
        self.lyrics = LyricsState::Idle;
        self.last_lyric_idx = None;
        self.lyrics_scroll_current = 0.0;
        self.lyrics_scroll_target = 0.0;
        self.devices.clear();
        self.devices_error = None;
        self.today = None;
        self.friends.clear();
        self.scrobble_status = ExternalScrobbleStatus::default();
        self.autostart_error = None;
        self.desktop
            .set_scrobbler(self.config.scrobbling, self.config.players.clone());
        self.hidden_to_tray = false;
        self.fullscreen = false;
        self.theater_show_lyrics = true;
        self.artist_detail = None;
        self.album_detail = None;
        self.song_detail = None;
        self.cover_queue.clear();
        self.covers.pin(None);
        self.server = None;
        self.token = None;
        self.config.token = None;
        self.config.user = None;
        if self.in_keyring {
            async_runtime::spawn(async move {
                let _ = keyring::write(None).await;
            });
        }
        keyring::save(&self.config, &self.dir, self.in_keyring);
        native_link::clear_saved_queue(&self.dir);
        Task::none()
    }
}
