use serde::{Deserialize, Serialize};
use soundscape_protocol::Locked;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !value
}

fn is_zero_u8(value: &u8) -> bool {
    *value == 0
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SavedEqualizer {
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub bands: [i16; 10],
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SavedEqPreset {
    pub name: String,
    #[serde(default)]
    pub bands: [i16; 10],
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub scrobbling: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub keep_running: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub told_about_background: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub notifications: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub autostart: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub native_autostart: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_notification: Option<i64>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub weekly_recap: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_recap: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub players: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixes: Vec<crate::fixes::Fix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_until: Option<i64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub streak_reminder: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_streak_reminder: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub viewpoint_notification: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_viewpoint: Option<i32>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub update_notice: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told_update: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub discord: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discord_app_id: Option<String>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub native_player: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub maximized: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub cpu_rendering: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub smooth_scrolling: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_window: Option<i64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub autoplay: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub waveform: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub visualizer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visualizer_style: Option<crate::native::Style>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visualizer_bounce: Option<crate::native::Bounce>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visualizer_bars: Option<u8>,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub levelling: bool,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub crossfade: u8,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub stream_quality: u8,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub download_quality: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_accent: Option<u32>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub accent_from_cover: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub accent_theme: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equalizer: Option<SavedEqualizer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eq_presets: Vec<SavedEqPreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_dirs: Vec<String>,
}

type Fields = BTreeMap<String, serde_json::Value>;

static KNOWN: LazyLock<Mutex<HashMap<PathBuf, Fields>>> = LazyLock::new(Mutex::default);

fn lock_file(path: &Path) -> Option<fs::File> {
    let mut name = path.file_name()?.to_os_string();
    name.push(".lock");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    options.mode(0o600);
    options.open(path.with_file_name(name)).ok()
}

pub(crate) fn lock_beside(path: &Path) -> Option<fs::File> {
    let file = lock_file(path)?;
    file.lock().ok()?;
    Some(file)
}

pub(crate) fn try_lock_beside(path: &Path) -> Result<Option<fs::File>, ()> {
    let Some(file) = lock_file(path) else {
        return Ok(None);
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Err(()),
        Err(fs::TryLockError::Error(_)) => Ok(None),
    }
}

pub const PAUSE_SECONDS: i64 = 60 * 60;

pub fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Config {
    pub fn paused_minutes(&self, now: i64) -> Option<u64> {
        self.paused_until
            .map(|until| until - now)
            .filter(|left| *left > 0)
            .map(|left| (left as u64).div_ceil(60))
    }

    pub fn sending(&self, now: i64) -> bool {
        self.connected() && !self.held_back(now)
    }

    pub fn held_back(&self, now: i64) -> bool {
        !self.scrobbling || self.paused_minutes(now).is_some()
    }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            server: None,
            user: None,
            token: None,
            scrobbling: true,
            keep_running: true,
            told_about_background: false,
            notifications: true,
            autostart: false,
            native_autostart: false,
            last_notification: None,
            weekly_recap: true,
            last_recap: None,
            players: BTreeMap::new(),
            fixes: Vec::new(),
            paused_until: None,
            streak_reminder: false,
            last_streak_reminder: None,
            viewpoint_notification: true,
            last_viewpoint: None,
            update_notice: true,
            told_update: None,
            discord: false,
            discord_app_id: None,
            native_player: true,
            device_id: None,
            native_device_id: None,
            window_size: None,
            maximized: false,
            cpu_rendering: false,
            smooth_scrolling: true,
            keep_window: None,
            autoplay: false,
            waveform: true,
            visualizer: true,
            visualizer_style: None,
            visualizer_bounce: None,
            visualizer_bars: None,
            levelling: true,
            crossfade: 0,
            stream_quality: 0,
            download_quality: 0,
            icon_accent: None,
            accent_from_cover: false,
            accent_theme: false,
            volume: None,
            muted: false,
            equalizer: None,
            eq_presets: Vec::new(),
            theme: None,
            local_dirs: Vec::new(),
        }
    }
}

impl Config {
    pub fn connected(&self) -> bool {
        self.server.is_some() && self.token.is_some()
    }

    pub fn account(&self) -> Option<String> {
        let (user, server) = (self.user.as_deref()?, self.server.as_deref()?);
        Some(format!("{user}@{}", server.trim_end_matches('/')))
    }

    pub fn file(dir: &Path) -> PathBuf {
        dir.join("config.json")
    }

    /// What the file says now, without making it the base that `save` compares with.
    pub fn read(dir: &Path) -> Option<Config> {
        serde_json::from_str(&fs::read_to_string(Self::file(dir)).ok()?).ok()
    }

    pub fn load(dir: &Path) -> Config {
        let config = Self::read(dir).unwrap_or_default();
        if let Ok(fields) = config.fields() {
            KNOWN.locked().insert(Self::file(dir), fields);
        }
        config
    }

    fn fields(&self) -> serde_json::Result<Fields> {
        serde_json::from_value(serde_json::to_value(self)?)
    }

    fn with_changes_since(mine: &Fields, known: &Fields, path: &Path) -> Option<Fields> {
        let text = fs::read_to_string(path).ok()?;
        serde_json::from_str::<Config>(&text).ok()?;
        let mut fields: Fields = serde_json::from_str(&text).ok()?;
        // Another app may have signed out since, so a login is only whole if all of it is written.
        let login = ["server", "user", "token"];
        let new_login = login.iter().any(|name| mine.get(*name) != known.get(*name));
        for name in mine.keys().chain(known.keys()) {
            match mine.get(name) {
                now if now == known.get(name) && !(new_login && login.contains(&name.as_str())) => {
                }
                Some(value) => {
                    fields.insert(name.clone(), value.clone());
                }
                None => {
                    fields.remove(name);
                }
            }
        }
        Some(fields)
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        let path = Self::file(dir);
        let mine = self.fields()?;
        let mut known = KNOWN.locked();
        let _guard = lock_beside(&path);
        let fields = known
            .get(&path)
            .and_then(|known| Self::with_changes_since(&mine, known, &path))
            .unwrap_or_else(|| mine.clone());
        let temporary = dir.join(format!("config.json.new.{}", std::process::id()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temporary)?;
        #[cfg(unix)]
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(serde_json::to_string_pretty(&fields)?.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(temporary, &path)?;
        known.insert(path, mine);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "soundscape-desktop-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_pause_ends_by_itself() {
        let config = Config {
            server: Some("https://a.example/".into()),
            token: Some("t".into()),
            paused_until: Some(10_000),
            ..Config::default()
        };
        assert_eq!(config.paused_minutes(10_000 - 3600), Some(60));
        assert_eq!(config.paused_minutes(10_000 - 61), Some(2));
        assert_eq!(config.paused_minutes(10_000 - 1), Some(1));
        assert!(!config.sending(10_000 - 1));
        assert_eq!(config.paused_minutes(10_000), None);
        assert!(config.sending(10_000));
        assert!(
            !Config {
                scrobbling: false,
                ..config
            }
            .sending(20_000)
        );
    }

    #[test]
    fn missing_or_broken_files_mean_not_set_up() {
        let dir = scratch("missing");
        assert_eq!(Config::load(&dir), Config::default());
        fs::create_dir_all(&dir).unwrap();
        fs::write(Config::file(&dir), "not json").unwrap();
        assert_eq!(Config::load(&dir), Config::default());
        assert!(!Config::default().connected());
    }

    #[test]
    fn older_files_keep_scrobbling_on() {
        let dir = scratch("older");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            Config::file(&dir),
            r#"{"server":"https://a.example","user":"u","token":"t","faster_scripts":true,"memory_limit":700}"#,
        )
        .unwrap();
        let config = Config::load(&dir);
        assert!(config.connected());
        assert!(config.scrobbling && config.keep_running && !config.told_about_background);
        assert!(config.notifications && !config.autostart && config.last_notification.is_none());
        assert!(config.players.is_empty());
        assert!(config.levelling && config.crossfade == 0);
        assert!(config.visualizer);
        assert!(config.visualizer_style.is_none());
        assert!(config.visualizer_bounce.is_none());
        assert!(config.visualizer_bars.is_none());
        assert!(config.volume.is_none() && !config.muted);
        assert!(!config.accent_from_cover);
        assert!(!config.accent_theme);
        assert!(config.equalizer.is_none());
        assert!(config.eq_presets.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_changes_only_what_this_app_changed() {
        let dir = scratch("both-apps");
        fs::create_dir_all(&dir).unwrap();
        let path = Config::file(&dir);
        fs::write(&path, r#"{"server":"https://a.example","muted":true}"#).unwrap();
        let mut config = Config::load(&dir);
        fs::write(
            &path,
            r#"{"server":"https://a.example","muted":true,"local_dirs":["/music"],"volume":20,"from_later":1}"#,
        )
        .unwrap();
        config.muted = false;
        config.crossfade = 6;
        config.save(&dir).unwrap();
        let saved = Config::load(&dir);
        assert_eq!(saved.local_dirs, ["/music"]);
        assert_eq!(saved.volume, Some(20));
        assert_eq!((saved.muted, saved.crossfade), (false, 6));
        assert!(fs::read_to_string(&path).unwrap().contains("from_later"));
        fs::write(&path, r#"{"muted":"broken"}"#).unwrap();
        saved.save(&dir).unwrap();
        assert_eq!(Config::load(&dir), saved);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn signing_in_again_writes_the_whole_login() {
        let dir = scratch("whole-login");
        let mut config = Config {
            server: Some("https://music.example.com".into()),
            user: Some("ana".into()),
            token: Some("old".into()),
            ..Config::default()
        };
        config.save(&dir).unwrap();
        // The other app signs out.
        fs::write(
            Config::file(&dir),
            r#"{"server":"https://music.example.com"}"#,
        )
        .unwrap();
        config.token = Some("new".into());
        config.save(&dir).unwrap();
        let saved = Config::read(&dir).unwrap();
        assert_eq!(saved.user.as_deref(), Some("ana"));
        assert_eq!(saved.token.as_deref(), Some("new"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saves_privately_and_reads_back() {
        let dir = scratch("roundtrip");
        let mut config = Config {
            server: Some("https://music.example.com".into()),
            user: Some("listener".into()),
            token: Some("secret".into()),
            visualizer: false,
            visualizer_style: Some(crate::native::Style::Wave),
            visualizer_bounce: Some(crate::native::Bounce::Extreme),
            visualizer_bars: Some(12),
            levelling: false,
            crossfade: 6,
            volume: Some(15),
            muted: true,
            accent_from_cover: true,
            accent_theme: true,
            equalizer: Some(SavedEqualizer {
                on: true,
                bands: [50, 45, 35, 20, 5, 0, -5, -10, 15, 25],
            }),
            eq_presets: vec![SavedEqPreset {
                name: "Headphones".into(),
                bands: [30, 20, 0, 0, -10, 0, 10, 20, 25, 15],
            }],
            ..Config::default()
        };
        config.players.insert("firefox".into(), true);
        config.scrobbling = false;
        config.save(&dir).unwrap();
        assert_eq!(Config::load(&dir), config);
        assert!(config.connected());
        #[cfg(unix)]
        {
            let mode = fs::metadata(Config::file(&dir))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
