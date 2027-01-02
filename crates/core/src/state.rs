use crate::config::Config;
use crate::{friends, media, mini, music, native, scrobble, scrobbler, today};
use soundscape_protocol::Locked;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

pub struct AppState {
    pub(crate) dir: PathBuf,
    pub(crate) config: Arc<Mutex<Config>>,
    // The page is tied to the player it started with, so a changed setting waits for a restart.
    pub(crate) native_player: bool,
    pub(crate) signed_out: AtomicBool,
    pub(crate) in_keyring: Arc<AtomicBool>,
    pub(crate) keyring_lock: Arc<tokio::sync::Mutex<()>>,
    pub(crate) status: Mutex<scrobbler::Status>,
    pub(crate) friends: Mutex<Vec<friends::Friend>>,
    pub(crate) playlists: Mutex<Vec<music::Playlist>>,
    pub(crate) loved: Mutex<Option<(scrobble::Track, bool)>>,
    pub(crate) skip_request: Mutex<Option<scrobble::Track>>,
    pub(crate) skipped: Mutex<Option<scrobble::Track>>,
    pub(crate) today: Mutex<Option<today::Today>>,
    pub(crate) mini: Mutex<Option<mini::Source>>,
    pub(crate) preview: Mutex<Option<media::Preview>>,
    pub(crate) update: Mutex<Option<String>>,
    pub(crate) update_status: Mutex<Option<crate::updates::CheckStatus>>,
    pub(crate) native: Mutex<Option<native::Player>>,
}

impl AppState {
    pub fn new(dir: PathBuf, config: Config) -> AppState {
        AppState {
            dir,
            native_player: config.native_player,
            config: Arc::new(Mutex::new(config)),
            signed_out: AtomicBool::new(false),
            in_keyring: Arc::new(AtomicBool::new(false)),
            keyring_lock: Arc::new(tokio::sync::Mutex::new(())),
            status: Mutex::new(scrobbler::Status::default()),
            friends: Mutex::new(Vec::new()),
            playlists: Mutex::new(Vec::new()),
            loved: Mutex::new(None),
            skip_request: Mutex::new(None),
            skipped: Mutex::new(None),
            today: Mutex::new(None),
            mini: Mutex::new(None),
            preview: Mutex::new(None),
            update: Mutex::new(None),
            update_status: Mutex::new(None),
            native: Mutex::new(None),
        }
    }

    pub fn config(&self) -> Config {
        self.config.locked().clone()
    }

    pub fn use_keyring(&self, on: bool) {
        self.in_keyring.store(on, Ordering::Relaxed);
    }

    pub fn uses_keyring(&self) -> bool {
        self.in_keyring.load(Ordering::Relaxed)
    }

    pub fn clear_keyring(&self) {
        let shared_config = self.config.clone();
        let keyring_lock = self.keyring_lock.clone();
        crate::host::async_runtime::spawn(async move {
            let _guard = keyring_lock.lock().await;
            if shared_config.locked().token.is_none() {
                let _ = crate::keyring::write(None).await;
            }
        });
    }

    pub fn update(&self, change: impl FnOnce(&mut Config)) -> Config {
        let mut config = self.config.locked();
        let before = config.token.clone();
        change(&mut config);
        let in_keyring = self.in_keyring.load(Ordering::Relaxed);
        crate::keyring::save(&config, &self.dir, in_keyring);
        if in_keyring && before != config.token {
            let shared_config = self.config.clone();
            let dir = self.dir.clone();
            let flag = self.in_keyring.clone();
            let keyring_lock = self.keyring_lock.clone();
            crate::host::async_runtime::spawn(async move {
                let _guard = keyring_lock.lock().await;
                let latest = shared_config.locked().token.clone();
                if let Err(error) = crate::keyring::write(latest).await {
                    eprintln!("Keeping the login in the settings file: {error}");
                    flag.store(false, Ordering::Relaxed);
                    let current = shared_config.locked();
                    crate::keyring::save(&current, &dir, false);
                }
            });
        }
        config.clone()
    }

    pub fn server(&self) -> Option<Url> {
        self.config()
            .server
            .and_then(|server| Url::parse(&server).ok())
    }

    pub fn signed_out(&self) -> bool {
        self.signed_out.load(Ordering::Relaxed)
    }

    pub fn set_signed_out(&self, value: bool) {
        self.signed_out.store(value, Ordering::Relaxed);
    }

    pub fn status(&self) -> scrobbler::Status {
        self.status.locked().clone()
    }

    pub fn friends(&self) -> Vec<friends::Friend> {
        self.friends.locked().clone()
    }

    pub fn set_friends(&self, friends: Vec<friends::Friend>) -> bool {
        let mut current = self.friends.locked();
        if *current == friends {
            return false;
        }
        *current = friends;
        true
    }

    pub fn playlists(&self) -> Vec<music::Playlist> {
        self.playlists.locked().clone()
    }

    pub fn set_playlists(&self, playlists: Vec<music::Playlist>) -> bool {
        let mut current = self.playlists.locked();
        if *current == playlists {
            return false;
        }
        *current = playlists;
        true
    }

    pub fn loved_for(&self, track: &scrobble::Track) -> Option<bool> {
        match &*self.loved.locked() {
            Some((known, loved)) if known.same_song(track) => Some(*loved),
            _ => None,
        }
    }

    pub fn set_loved(&self, track: &scrobble::Track, loved: bool) {
        *self.loved.locked() = Some((track.clone(), loved));
    }

    pub fn request_skip(&self, track: scrobble::Track) {
        *self.skip_request.locked() = Some(track);
    }

    pub fn take_skip_request(&self) -> Option<scrobble::Track> {
        self.skip_request.locked().take()
    }

    pub fn set_skipped(&self, track: Option<scrobble::Track>) {
        *self.skipped.locked() = track;
    }

    pub fn was_skipped(&self, track: &scrobble::Track) -> bool {
        self.skipped
            .locked()
            .as_ref()
            .is_some_and(|skipped| skipped.same_song(track))
    }

    pub fn mini(&self) -> Option<mini::Source> {
        self.mini.locked().clone()
    }

    pub fn set_mini(&self, source: Option<mini::Source>) {
        *self.mini.locked() = source;
    }

    pub fn preview(&self) -> Option<media::Preview> {
        self.preview.locked().clone()
    }

    pub fn set_preview(&self, preview: Option<media::Preview>) {
        *self.preview.locked() = preview;
    }

    pub fn update_available(&self) -> Option<String> {
        self.update.locked().clone()
    }

    pub fn set_update(&self, version: Option<String>) -> bool {
        let mut current = self.update.locked();
        if *current == version {
            return false;
        }
        *current = version;
        true
    }

    pub fn update_status(&self) -> Option<crate::updates::CheckStatus> {
        *self.update_status.locked()
    }

    pub fn set_update_status(&self, status: Option<crate::updates::CheckStatus>) {
        *self.update_status.locked() = status;
    }

    pub fn today(&self) -> Option<today::Today> {
        *self.today.locked()
    }

    pub fn set_today(&self, today: Option<today::Today>) -> bool {
        let mut current = self.today.locked();
        if *current == today {
            return false;
        }
        *current = today;
        true
    }

    pub fn set_status(&self, status: scrobbler::Status) -> bool {
        let mut current = self.status.locked();
        if *current == status {
            return false;
        }
        *current = status;
        true
    }
}
