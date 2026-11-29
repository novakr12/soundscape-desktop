use crate::scrobble::{Snapshot, Track};
#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use zbus::proxy::{Builder, CacheProperties};
#[cfg(target_os = "linux")]
use zbus::zvariant::OwnedValue;
#[cfg(target_os = "linux")]
use zbus::{Connection, Proxy};

pub const PREFIX: &str = "org.mpris.MediaPlayer2.";
#[cfg(target_os = "linux")]
const PATH: &str = "/org/mpris/MediaPlayer2";
#[cfg(target_os = "linux")]
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
#[cfg(target_os = "linux")]
const ROOT: &str = "org.mpris.MediaPlayer2";
const BROWSERS: &[&str] = &[
    "firefox",
    "librewolf",
    "zen",
    "waterfox",
    "floorp",
    "chromium",
    "chrome",
    "google-chrome",
    "brave",
    "vivaldi",
    "opera",
    "msedge",
    "microsoft-edge",
    "arc",
    "epiphany",
    "plasma-browser-integration",
    "kdeconnect",
];
const IGNORED: &[&str] = &["playerctld", "soundscapedesktop"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub id: String,
    pub name: String,
    pub bus: String,
    pub art: Option<String>,
    pub snapshot: Snapshot,
}

#[cfg(target_os = "linux")]
async fn session() -> zbus::Result<Connection> {
    crate::bus::session().await
}

#[cfg(target_os = "linux")]
pub async fn control(bus: &str, method: &str) -> zbus::Result<()> {
    let connection = session().await?;
    let player = proxy(&connection, bus, PLAYER).await?;
    player.call_method(method, &()).await?;
    Ok(())
}

#[cfg(any(target_os = "windows", test))]
const WINDOWS_EPOCH_OFFSET_100NS: i64 = 116_444_736_000_000_000;

pub fn smtc_is_self(aumid: &str) -> bool {
    let lower = aumid.trim().to_ascii_lowercase();
    lower.contains("io.github.novakr12.soundscapedesktop")
        || lower.contains("soundscape-desktop")
        || lower.contains("soundscape-window")
}

pub fn smtc_identity(aumid: &str) -> Option<(String, String)> {
    let raw = aumid.trim();
    if raw.is_empty() || smtc_is_self(raw) {
        return None;
    }
    let tail = raw.rsplit(['\\', '/']).next().unwrap_or(raw);
    let pkg_part = tail.split('!').next().unwrap_or(tail);
    let without_hash = if tail.contains('!') {
        pkg_part.split('_').next().unwrap_or(pkg_part)
    } else {
        pkg_part
    };
    let base = if without_hash.len() > 4
        && without_hash[without_hash.len() - 4..].eq_ignore_ascii_case(".exe")
    {
        &without_hash[..without_hash.len() - 4]
    } else {
        without_hash
    };
    let lower = base.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let known = match lower.as_str() {
        "308046b0af4a39cb" | "e7cf176e110c211b" => Some(("firefox", "Firefox")),
        _ if lower.starts_with("firefox") => Some(("firefox", "Firefox")),
        "chrome" | "google.chrome" | "googlechrome" => Some(("chrome", "Chrome")),
        _ if lower.starts_with("chrome.") => Some(("chrome", "Chrome")),
        "msedge" => Some(("msedge", "Microsoft Edge")),
        _ if lower.starts_with("msedge.") || lower.starts_with("microsoft.microsoftedge") => {
            Some(("msedge", "Microsoft Edge"))
        }
        "brave" | "bravesoftware.brave" => Some(("brave", "Brave")),
        _ if lower.starts_with("brave.") => Some(("brave", "Brave")),
        "opera" | "operagx" => Some(("opera", "Opera")),
        _ if lower.starts_with("opera.") => Some(("opera", "Opera")),
        "vivaldi" => Some(("vivaldi", "Vivaldi")),
        _ if lower.starts_with("vivaldi.") => Some(("vivaldi", "Vivaldi")),
        "zen" | "zenbrowser" => Some(("zen", "Zen")),
        _ if lower.starts_with("zen.") => Some(("zen", "Zen")),
        "librewolf" => Some(("librewolf", "LibreWolf")),
        _ if lower.starts_with("librewolf.") => Some(("librewolf", "LibreWolf")),
        "waterfox" => Some(("waterfox", "Waterfox")),
        _ if lower.starts_with("waterfox.") => Some(("waterfox", "Waterfox")),
        "floorp" => Some(("floorp", "Floorp")),
        _ if lower.starts_with("floorp.") => Some(("floorp", "Floorp")),
        "arc" | "thebrowsercompany.arc" => Some(("arc", "Arc")),
        "spotify" | "spotifyab.spotifymusic" => Some(("spotify", "Spotify")),
        _ if lower.starts_with("appleinc.applemusic") || lower == "applemusic" => {
            Some(("applemusic", "Apple Music"))
        }
        "microsoft.zunemusic" => Some(("mediaplayer", "Media Player")),
        "foobar2000" => Some(("foobar2000", "foobar2000")),
        _ if lower.starts_with("foobar2000.") => Some(("foobar2000", "foobar2000")),
        "musicbee" => Some(("musicbee", "MusicBee")),
        "vlc" => Some(("vlc", "VLC")),
        "tidal" => Some(("tidal", "TIDAL")),
        _ if lower.starts_with("tidal.") => Some(("tidal", "TIDAL")),
        "itunes" => Some(("itunes", "iTunes")),
        _ if lower.starts_with("appleinc.itunes") => Some(("itunes", "iTunes")),
        "aimp" => Some(("aimp", "AIMP")),
        _ if lower.starts_with("dopamine") => Some(("dopamine", "Dopamine")),
        "mpv" | "mpv.net" => Some(("mpv", "mpv")),
        _ => None,
    };
    if let Some((id, name)) = known {
        return Some((id.to_string(), name.to_string()));
    }
    let label = base
        .rsplit('.')
        .next()
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .unwrap_or_else(|| base.trim());
    let id: String = label
        .to_ascii_lowercase()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .collect();
    if id.is_empty() || IGNORED.contains(&id.as_str()) {
        return None;
    }
    Some((id, label.to_string()))
}

pub fn smtc_length_ms(start_100ns: i64, end_100ns: i64) -> Option<u64> {
    (end_100ns > start_100ns).then(|| ((end_100ns - start_100ns) / 10_000) as u64)
}

pub fn smtc_position_ms(
    start_100ns: i64,
    end_100ns: i64,
    position_100ns: i64,
    last_updated_100ns: i64,
    now_100ns: i64,
    playing: bool,
) -> Option<u64> {
    let mut rel = position_100ns.saturating_sub(start_100ns).max(0);
    if playing && last_updated_100ns > 0 && now_100ns > last_updated_100ns {
        let elapsed = (now_100ns - last_updated_100ns).min(6 * 3600 * 10_000_000);
        rel = rel.saturating_add(elapsed);
    }
    if end_100ns > start_100ns {
        rel = rel.min(end_100ns - start_100ns);
    }
    Some((rel / 10_000) as u64)
}

#[cfg(any(target_os = "windows", test))]
pub fn windows_filetime_now_100ns() -> i64 {
    let since_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let unix_100ns = i64::try_from(since_unix.as_nanos() / 100).unwrap_or(0);
    WINDOWS_EPOCH_OFFSET_100NS.saturating_add(unix_100ns)
}

#[cfg(target_os = "windows")]
mod windows_smtc {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows::core::Interface;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession,
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows::Media::MediaPlaybackAutoRepeatMode;
    use windows::Storage::Streams::{DataReader, IInputStream, IRandomAccessStreamReference};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    type ArtEntry = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<PathBuf>,
        u8,
    );
    static ART_CACHE: OnceLock<Mutex<HashMap<String, ArtEntry>>> = OnceLock::new();
    static ART_SEQ: AtomicU64 = AtomicU64::new(1);
    static ART_CLEANED: OnceLock<()> = OnceLock::new();

    struct ComGuard(bool);

    impl ComGuard {
        fn mta() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Self(hr.is_ok())
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn art_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(crate::IDENTIFIER)
            .join("smtc-art")
    }

    fn cleanup_art_dir() {
        ART_CLEANED.get_or_init(|| {
            let Ok(entries) = std::fs::read_dir(art_dir()) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    let _ = std::fs::remove_file(path);
                }
            }
        });
    }

    fn read_thumbnail(thumb: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
        let stream = thumb.OpenReadAsync().ok()?.join().ok()?;
        let size = stream.Size().ok()?;
        if size == 0 || size > 3 * 1024 * 1024 {
            return None;
        }
        let input: IInputStream = stream.cast().ok()?;
        let reader = DataReader::CreateDataReader(&input).ok()?;
        let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()? as usize;
        let mut bytes = vec![0u8; loaded];
        reader.ReadBytes(&mut bytes).ok()?;
        Some(bytes)
    }

    fn cached_art(
        id: &str,
        title: &str,
        artist: &str,
        album: Option<&str>,
        props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
    ) -> Option<String> {
        if title.is_empty() {
            return None;
        }
        let cache = ART_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let mut previous_misses = 0u8;
        if let Ok(guard) = cache.lock() {
            if let Some((c_title, c_artist, c_album, c_url, _, misses)) = guard.get(id) {
                if c_title == title
                    && c_artist == artist
                    && c_album.as_deref() == album
                    && (c_url.is_some() || *misses >= 2)
                {
                    return c_url.clone();
                }
                if c_title == title && c_artist == artist && c_album.as_deref() == album {
                    previous_misses = *misses;
                }
            }
        }

        let art = props
            .Thumbnail()
            .ok()
            .and_then(|thumb| read_thumbnail(&thumb))
            .and_then(|bytes| {
                cleanup_art_dir();
                let dir = art_dir();
                std::fs::create_dir_all(&dir).ok()?;
                let seq = ART_SEQ.fetch_add(1, Ordering::Relaxed);
                let path = dir.join(format!("{id}-{seq}.img"));
                std::fs::write(&path, bytes).ok()?;
                match url::Url::from_file_path(&path) {
                    Ok(url) => Some((url.to_string(), path)),
                    Err(()) => {
                        let _ = std::fs::remove_file(path);
                        None
                    }
                }
            });
        let (url, path) = match art {
            Some((url, path)) => (Some(url), Some(path)),
            None => (None, None),
        };

        if let Ok(mut guard) = cache.lock() {
            if guard.len() > 64 {
                for (_, _, _, _, old_path, _) in guard.values() {
                    if let Some(old_path) = old_path {
                        let _ = std::fs::remove_file(old_path);
                    }
                }
                guard.clear();
            }
            let misses = if url.is_some() {
                0
            } else {
                previous_misses.saturating_add(1)
            };
            if let Some((_, _, _, _, Some(old_path), _)) = guard.insert(
                id.to_string(),
                (
                    title.to_string(),
                    artist.to_string(),
                    album.map(str::to_string),
                    url.clone(),
                    path,
                    misses,
                ),
            ) {
                let _ = std::fs::remove_file(old_path);
            }
        }
        url
    }

    fn sessions() -> Option<Vec<GlobalSystemMediaTransportControlsSession>> {
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .ok()?
            .join()
            .ok()?;
        let list = manager.GetSessions().ok()?;
        Some(list.into_iter().collect())
    }

    fn find_session(aumid: &str) -> Option<GlobalSystemMediaTransportControlsSession> {
        for session in sessions()? {
            if let Ok(id) = session.SourceAppUserModelId() {
                if id.to_string() == aumid {
                    return Some(session);
                }
            }
        }
        None
    }

    pub fn players_sync() -> Vec<Player> {
        let _com = ComGuard::mta();
        let Some(list) = sessions() else {
            return Vec::new();
        };
        let now_100ns = windows_filetime_now_100ns();
        let mut found: Vec<Player> = Vec::new();
        for session in list {
            let Ok(aumid) = session.SourceAppUserModelId() else {
                continue;
            };
            let aumid_str = aumid.to_string();
            let Some((id, name)) = smtc_identity(&aumid_str) else {
                continue;
            };
            let playing = session
                .GetPlaybackInfo()
                .ok()
                .and_then(|info| info.PlaybackStatus().ok())
                == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
            let props = match session.TryGetMediaPropertiesAsync() {
                Ok(op) => match op.join() {
                    Ok(props) => props,
                    Err(_) => continue,
                },
                Err(_) => continue,
            };
            let raw_title = props
                .Title()
                .map(|s| s.to_string().trim().to_string())
                .unwrap_or_default();
            let mut raw_artist = props
                .Artist()
                .map(|s| s.to_string().trim().to_string())
                .unwrap_or_default();
            if raw_artist.is_empty() {
                raw_artist = props
                    .AlbumArtist()
                    .map(|s| s.to_string().trim().to_string())
                    .unwrap_or_default();
            }
            let raw_album = props
                .AlbumTitle()
                .ok()
                .map(|s| s.to_string().trim().to_string())
                .filter(|s| !s.is_empty());

            let (length_ms, position_ms) = match session.GetTimelineProperties() {
                Ok(timeline) => {
                    let start = timeline.StartTime().map(|t| t.Duration).unwrap_or(0);
                    let end = timeline.EndTime().map(|t| t.Duration).unwrap_or(0);
                    let pos = timeline.Position().map(|t| t.Duration).unwrap_or(0);
                    let updated = timeline
                        .LastUpdatedTime()
                        .map(|t| t.UniversalTime)
                        .unwrap_or(0);
                    (
                        smtc_length_ms(start, end),
                        smtc_position_ms(start, end, pos, updated, now_100ns, playing),
                    )
                }
                Err(_) => (None, None),
            };

            let art = cached_art(&id, &raw_title, &raw_artist, raw_album.as_deref(), &props);
            let track = if raw_title.is_empty() {
                None
            } else {
                let candidate = Track {
                    artist: raw_artist,
                    title: raw_title,
                    album: raw_album,
                    length_ms,
                };
                if is_browser(&id) {
                    crate::tidy::from_browser(candidate)
                } else {
                    crate::tidy::from_file(candidate)
                }
            };

            merge_player(
                &mut found,
                Player {
                    id: id.clone(),
                    name,
                    bus: aumid_str,
                    art,
                    snapshot: Snapshot {
                        player: id,
                        playing,
                        track,
                        position_ms,
                    },
                },
            );
        }
        found.sort_by(|a, b| a.id.cmp(&b.id));
        found
    }

    pub fn control_sync(bus: &str, method: &str) -> Result<(), String> {
        let _com = ComGuard::mta();
        let session = find_session(bus).ok_or_else(|| "Player session not found.".to_string())?;
        let op = match method {
            "PlayPause" => session.TryTogglePlayPauseAsync(),
            "Play" => session.TryPlayAsync(),
            "Pause" => session.TryPauseAsync(),
            "Next" => session.TrySkipNextAsync(),
            "Previous" => session.TrySkipPreviousAsync(),
            _ => return Err(format!("Unsupported media control {method}")),
        }
        .map_err(|error| error.to_string())?;
        let ok = op.join().map_err(|error| error.to_string())?;
        if ok {
            Ok(())
        } else {
            Err("The player rejected the command.".into())
        }
    }

    pub fn modes_sync(bus: &str) -> Modes {
        let _com = ComGuard::mta();
        let Some(session) = find_session(bus) else {
            return Modes::default();
        };
        let Ok(info) = session.GetPlaybackInfo() else {
            return Modes::default();
        };
        let shuffle = info.IsShuffleActive().ok().and_then(|r| r.Value().ok());
        let repeat = info
            .AutoRepeatMode()
            .ok()
            .and_then(|r| r.Value().ok())
            .and_then(|mode| match mode {
                MediaPlaybackAutoRepeatMode::None => Some("off"),
                MediaPlaybackAutoRepeatMode::List => Some("all"),
                MediaPlaybackAutoRepeatMode::Track => Some("one"),
                _ => None,
            });
        let can_seek = info
            .Controls()
            .ok()
            .and_then(|controls| controls.IsPlaybackPositionEnabled().ok())
            .unwrap_or(false);
        Modes {
            shuffle,
            repeat,
            can_seek,
            volume: None,
        }
    }

    pub fn toggle_shuffle_sync(bus: &str) -> Result<(), String> {
        let _com = ComGuard::mta();
        let session = find_session(bus).ok_or_else(|| "Player session not found.".to_string())?;
        let current = session
            .GetPlaybackInfo()
            .ok()
            .and_then(|info| info.IsShuffleActive().ok())
            .and_then(|r| r.Value().ok())
            .unwrap_or(false);
        let ok = session
            .TryChangeShuffleActiveAsync(!current)
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|error| error.to_string())?;
        if ok {
            Ok(())
        } else {
            Err("The player didn't change shuffle mode.".into())
        }
    }

    pub fn cycle_repeat_sync(bus: &str) -> Result<(), String> {
        let _com = ComGuard::mta();
        let session = find_session(bus).ok_or_else(|| "Player session not found.".to_string())?;
        let current = session
            .GetPlaybackInfo()
            .ok()
            .and_then(|info| info.AutoRepeatMode().ok())
            .and_then(|r| r.Value().ok())
            .unwrap_or(MediaPlaybackAutoRepeatMode::None);
        let next = match current {
            MediaPlaybackAutoRepeatMode::None => MediaPlaybackAutoRepeatMode::List,
            MediaPlaybackAutoRepeatMode::List => MediaPlaybackAutoRepeatMode::Track,
            _ => MediaPlaybackAutoRepeatMode::None,
        };
        let ok = session
            .TryChangeAutoRepeatModeAsync(next)
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|error| error.to_string())?;
        if ok {
            Ok(())
        } else {
            Err("The player didn't change repeat mode.".into())
        }
    }

    pub fn seek_to_sync(bus: &str, position_ms: u64) -> Result<(), String> {
        let _com = ComGuard::mta();
        let session = find_session(bus).ok_or_else(|| "Player session not found.".to_string())?;
        let start_100ns = session
            .GetTimelineProperties()
            .ok()
            .and_then(|timeline| timeline.StartTime().ok())
            .map(|t| t.Duration)
            .unwrap_or(0);
        let offset = i64::try_from(position_ms)
            .unwrap_or(i64::MAX / 10_000)
            .saturating_mul(10_000);
        let target = start_100ns.saturating_add(offset);
        let ok = session
            .TryChangePlaybackPositionAsync(target)
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|error| error.to_string())?;
        if ok {
            Ok(())
        } else {
            Err("The player didn't seek to that position.".into())
        }
    }
}

#[cfg(target_os = "windows")]
pub async fn windows_players() -> Vec<Player> {
    tokio::task::spawn_blocking(windows_smtc::players_sync)
        .await
        .unwrap_or_default()
}

#[cfg(target_os = "windows")]
pub async fn control(bus: &str, method: &str) -> Result<(), String> {
    let bus = bus.to_string();
    let method = method.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::control_sync(&bus, &method))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn control(_bus: &str, _method: &str) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Modes {
    pub shuffle: Option<bool>,
    pub repeat: Option<&'static str>,
    pub can_seek: bool,
    pub volume: Option<f64>,
}

pub fn repeat_name(loop_status: &str) -> Option<&'static str> {
    match loop_status {
        "None" => Some("off"),
        "Playlist" => Some("all"),
        "Track" => Some("one"),
        _ => None,
    }
}

pub fn next_loop(loop_status: &str) -> &'static str {
    match loop_status {
        "None" => "Playlist",
        "Playlist" => "Track",
        _ => "None",
    }
}

#[cfg(target_os = "linux")]
pub async fn modes(bus: &str) -> Modes {
    let Ok(connection) = session().await else {
        return Modes::default();
    };
    let Ok(player) = proxy(&connection, bus, PLAYER).await else {
        return Modes::default();
    };
    let loop_status: Option<String> = player.get_property("LoopStatus").await.ok();
    let volume = player
        .get_property::<f64>("Volume")
        .await
        .ok()
        .filter(|volume| volume.is_finite())
        .map(|volume| volume.clamp(0.0, 1.0));
    Modes {
        shuffle: player.get_property("Shuffle").await.ok(),
        repeat: loop_status.as_deref().and_then(repeat_name),
        can_seek: player.get_property("CanSeek").await.unwrap_or(false),
        volume,
    }
}

#[cfg(target_os = "windows")]
pub async fn modes(bus: &str) -> Modes {
    let bus = bus.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::modes_sync(&bus))
        .await
        .unwrap_or_default()
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn modes(_bus: &str) -> Modes {
    Modes::default()
}

#[cfg(target_os = "linux")]
pub async fn set_volume(bus: &str, volume: f64) -> zbus::Result<()> {
    let connection = session().await?;
    let player = proxy(&connection, bus, PLAYER).await?;
    let clamped = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    player.set_property("Volume", clamped).await?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub async fn set_volume(_bus: &str, _volume: f64) -> Result<(), String> {
    Err("Windows media controls don't support changing another player's volume.".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn set_volume(_bus: &str, _volume: f64) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}

#[cfg(target_os = "linux")]
pub async fn toggle_shuffle(bus: &str) -> zbus::Result<()> {
    let connection = session().await?;
    let player = proxy(&connection, bus, PLAYER).await?;
    let shuffle: bool = player.get_property("Shuffle").await?;
    player.set_property("Shuffle", !shuffle).await?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub async fn toggle_shuffle(bus: &str) -> Result<(), String> {
    let bus = bus.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::toggle_shuffle_sync(&bus))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn toggle_shuffle(_bus: &str) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}

#[cfg(target_os = "linux")]
pub async fn cycle_repeat(bus: &str) -> zbus::Result<()> {
    let connection = session().await?;
    let player = proxy(&connection, bus, PLAYER).await?;
    let loop_status: String = player.get_property("LoopStatus").await?;
    player
        .set_property("LoopStatus", next_loop(&loop_status))
        .await?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub async fn cycle_repeat(bus: &str) -> Result<(), String> {
    let bus = bus.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::cycle_repeat_sync(&bus))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn cycle_repeat(_bus: &str) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}

#[cfg(target_os = "linux")]
pub async fn seek_to(bus: &str, position_ms: u64) -> zbus::Result<()> {
    let connection = session().await?;
    let player = proxy(&connection, bus, PLAYER).await?;
    let target = i64::try_from(position_ms.saturating_mul(1000)).unwrap_or(i64::MAX);
    let metadata: HashMap<String, OwnedValue> =
        player.get_property("Metadata").await.unwrap_or_default();
    let track = metadata
        .get("mpris:trackid")
        .and_then(|value| zbus::zvariant::OwnedObjectPath::try_from(value.clone()).ok());
    if let Some(track) = track {
        if player
            .call_method("SetPosition", &(track, target))
            .await
            .is_ok()
        {
            return Ok(());
        }
    }
    let now: i64 = player.get_property("Position").await?;
    player.call_method("Seek", &(target - now)).await?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub async fn seek_to(bus: &str, position_ms: u64) -> Result<(), String> {
    let bus = bus.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::seek_to_sync(&bus, position_ms))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn seek_to(_bus: &str, _position_ms: u64) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}

pub fn player_id(bus_name: &str) -> Option<String> {
    let rest = bus_name.strip_prefix(PREFIX)?;
    let id = match rest.find(".instance") {
        Some(index) => &rest[..index],
        None => rest,
    };
    let id = id.to_lowercase();
    if id.is_empty() || IGNORED.contains(&id.as_str()) {
        None
    } else {
        Some(id)
    }
}

pub fn on_by_default(id: &str) -> bool {
    !BROWSERS
        .iter()
        .any(|browser| id == *browser || id.starts_with(&format!("{browser}.")))
}

pub fn is_browser(id: &str) -> bool {
    !on_by_default(id) && id != "kdeconnect" && !id.starts_with("kdeconnect.")
}

#[cfg(target_os = "linux")]
fn text(value: &OwnedValue) -> Option<String> {
    String::try_from(value.clone())
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

#[cfg(target_os = "linux")]
fn texts(value: &OwnedValue) -> Vec<String> {
    if let Ok(list) = Vec::<String>::try_from(value.clone()) {
        return list
            .into_iter()
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .collect();
    }
    text(value).into_iter().collect()
}

#[cfg(target_os = "linux")]
fn micros(value: &OwnedValue) -> Option<u64> {
    if let Ok(number) = i64::try_from(value.clone()) {
        return u64::try_from(number).ok();
    }
    if let Ok(number) = u64::try_from(value.clone()) {
        return Some(number);
    }
    f64::try_from(value.clone())
        .ok()
        .filter(|number| *number >= 0.0)
        .map(|number| number as u64)
}

#[cfg(target_os = "linux")]
fn file_name(value: &OwnedValue) -> Option<String> {
    let url = url::Url::parse(&text(value)?).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    let path = url.to_file_path().ok()?;
    Some(path.file_name()?.to_string_lossy().into_owned())
}

#[cfg(target_os = "linux")]
pub fn track_from(metadata: &HashMap<String, OwnedValue>) -> Option<Track> {
    let title = metadata
        .get("xesam:title")
        .and_then(text)
        .or_else(|| metadata.get("xesam:url").and_then(file_name))?;
    let mut artists = metadata.get("xesam:artist").map(texts).unwrap_or_default();
    if artists.is_empty() {
        artists = metadata
            .get("xesam:albumArtist")
            .map(texts)
            .unwrap_or_default();
    }
    Some(Track {
        artist: artists.join(", "),
        title,
        album: metadata.get("xesam:album").and_then(text),
        length_ms: metadata
            .get("mpris:length")
            .and_then(micros)
            .filter(|length| *length > 0)
            .map(|length| length / 1000),
    })
}

#[cfg(target_os = "linux")]
async fn proxy<'a>(
    connection: &Connection,
    name: &'a str,
    interface: &'a str,
) -> zbus::Result<Proxy<'a>> {
    Builder::<Proxy>::new(connection)
        .destination(name)?
        .path(PATH)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

#[cfg(target_os = "linux")]
async fn read(connection: &Connection, name: &str, id: String) -> zbus::Result<Player> {
    let player = proxy(connection, name, PLAYER).await?;
    let status: String = player.get_property("PlaybackStatus").await?;
    let metadata: HashMap<String, OwnedValue> =
        player.get_property("Metadata").await.unwrap_or_default();
    let position = player
        .get_property::<i64>("Position")
        .await
        .ok()
        .and_then(|p| u64::try_from(p).ok())
        .map(|p| p / 1000);
    let root = proxy(connection, name, ROOT).await?;
    let identity: String = root
        .get_property("Identity")
        .await
        .unwrap_or_else(|_| id.clone());
    Ok(Player {
        bus: name.to_string(),
        art: metadata.get("mpris:artUrl").and_then(text),
        name: if identity.trim().is_empty() {
            id.clone()
        } else {
            identity.trim().to_string()
        },
        snapshot: Snapshot {
            player: id.clone(),
            playing: status == "Playing",
            track: track_from(&metadata).and_then(|track| {
                if is_browser(&id) {
                    crate::tidy::from_browser(track)
                } else {
                    crate::tidy::from_file(track)
                }
            }),
            position_ms: position,
        },
        id,
    })
}

pub fn parent_pid(stat: &str) -> Option<u32> {
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[cfg(target_os = "linux")]
fn is_this_app(pid: u32) -> bool {
    let me = std::process::id();
    if pid == me {
        return true;
    }
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| parent_pid(&stat))
        == Some(me)
}

#[cfg(target_os = "linux")]
async fn from_this_app(bus: &zbus::fdo::DBusProxy<'_>, name: &str) -> bool {
    let Ok(name) = zbus::names::BusName::try_from(name) else {
        return false;
    };
    bus.get_connection_unix_process_id(name)
        .await
        .is_ok_and(is_this_app)
}

#[cfg(target_os = "linux")]
pub async fn players(connection: &Connection) -> zbus::Result<Vec<Player>> {
    list(connection, true).await
}

#[cfg(any(target_os = "linux", target_os = "windows", test))]
fn merge_player(found: &mut Vec<Player>, candidate: Player) {
    if let Some(existing) = found.iter_mut().find(|player| player.id == candidate.id) {
        let better = (!existing.snapshot.playing && candidate.snapshot.playing)
            || (existing.snapshot.playing == candidate.snapshot.playing
                && existing.snapshot.track.is_none()
                && candidate.snapshot.track.is_some());
        if better {
            *existing = candidate;
        }
    } else {
        found.push(candidate);
    }
}

#[cfg(target_os = "linux")]
async fn list(connection: &Connection, skip_this_app: bool) -> zbus::Result<Vec<Player>> {
    let bus = zbus::fdo::DBusProxy::new(connection).await?;
    let names = bus.list_names().await?;
    let mut found: Vec<Player> = Vec::new();
    for name in names {
        let Some(id) = player_id(name.as_str()) else {
            continue;
        };
        if skip_this_app && from_this_app(&bus, name.as_str()).await {
            continue;
        }
        if let Ok(player) = read(connection, name.as_str(), id).await {
            merge_player(&mut found, player);
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_playing_instance_when_a_player_has_multiple_bus_names() {
        let paused = Player {
            id: "firefox".into(),
            name: "Firefox".into(),
            bus: "org.mpris.MediaPlayer2.firefox.instance1".into(),
            art: None,
            snapshot: Snapshot {
                player: "firefox".into(),
                playing: false,
                track: None,
                position_ms: None,
            },
        };
        let playing = Player {
            bus: "org.mpris.MediaPlayer2.firefox.instance2".into(),
            snapshot: Snapshot {
                player: "firefox".into(),
                playing: true,
                track: Some(Track {
                    artist: "A".into(),
                    title: "B".into(),
                    album: None,
                    length_ms: None,
                }),
                position_ms: None,
            },
            ..paused.clone()
        };
        let mut found = Vec::new();
        merge_player(&mut found, paused.clone());
        merge_player(&mut found, playing.clone());
        assert_eq!(found.len(), 1);
        assert!(found[0].snapshot.playing);
        assert_eq!(found[0].bus, playing.bus);
        merge_player(&mut found, paused);
        assert!(found[0].snapshot.playing);
    }

    #[test]
    fn turns_loop_status_into_repeat_and_cycles_it_like_soundscape() {
        assert_eq!(repeat_name("None"), Some("off"));
        assert_eq!(repeat_name("Playlist"), Some("all"));
        assert_eq!(repeat_name("Track"), Some("one"));
        assert_eq!(repeat_name("Weird"), None);
        assert_eq!(next_loop("None"), "Playlist");
        assert_eq!(next_loop("Playlist"), "Track");
        assert_eq!(next_loop("Track"), "None");
    }
    #[cfg(target_os = "linux")]
    use zbus::interface;
    #[cfg(target_os = "linux")]
    use zbus::zvariant::{Str, Value};

    #[cfg(target_os = "linux")]
    struct FakeRoot;

    #[cfg(target_os = "linux")]
    #[interface(name = "org.mpris.MediaPlayer2")]
    impl FakeRoot {
        #[zbus(property)]
        fn identity(&self) -> String {
            "Fake Player".into()
        }
    }

    #[cfg(target_os = "linux")]
    struct FakePlayer;

    #[cfg(target_os = "linux")]
    #[interface(name = "org.mpris.MediaPlayer2.Player")]
    impl FakePlayer {
        #[zbus(property)]
        fn playback_status(&self) -> String {
            "Playing".into()
        }

        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedValue> {
            let mut map = HashMap::new();
            map.insert(
                "xesam:title".into(),
                OwnedValue::try_from(Value::from("Weird Fishes")).unwrap(),
            );
            map.insert(
                "xesam:artist".into(),
                OwnedValue::try_from(Value::from(vec!["Radiohead"])).unwrap(),
            );
            map.insert("mpris:length".into(), OwnedValue::from(318_000_000i64));
            map
        }

        #[zbus(property)]
        fn position(&self) -> i64 {
            42_000_000
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_a_running_player_from_the_session_bus() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            eprintln!("No session bus, skipping");
            return;
        }
        crate::host::async_runtime::block_on(async {
            let name = format!(
                "org.mpris.MediaPlayer2.soundscapetest.instance{}",
                std::process::id()
            );
            let _served = zbus::connection::Builder::session()
                .unwrap()
                .name(name)
                .unwrap()
                .serve_at(PATH, FakeRoot)
                .unwrap()
                .serve_at(PATH, FakePlayer)
                .unwrap()
                .build()
                .await
                .unwrap();
            let reader = Connection::session().await.unwrap();
            assert!(players(&reader)
                .await
                .unwrap()
                .iter()
                .all(|p| p.id != "soundscapetest"));
            let found = list(&reader, false).await.unwrap();
            let player = found
                .iter()
                .find(|player| player.id == "soundscapetest")
                .expect("the test player");
            assert_eq!(player.name, "Fake Player");
            assert!(player.snapshot.playing);
            assert_eq!(player.snapshot.position_ms, Some(42_000));
            assert_eq!(
                player.snapshot.track,
                Some(Track {
                    artist: "Radiohead".into(),
                    title: "Weird Fishes".into(),
                    album: None,
                    length_ms: Some(318_000)
                })
            );
        });
    }

    #[cfg(target_os = "linux")]
    fn owned(value: Value<'_>) -> OwnedValue {
        value.try_to_owned().unwrap()
    }

    #[test]
    fn finds_the_parent_process() {
        assert_eq!(
            parent_pid("7278 (WebKitWebProces) S 7211 7210 7210 0 -1"),
            Some(7211)
        );
        assert_eq!(parent_pid("12 (odd ) name) R 34 12 12"), Some(34));
        assert_eq!(parent_pid("garbage"), None);
        #[cfg(target_os = "linux")]
        assert!(is_this_app(std::process::id()));
    }

    #[test]
    fn names_players_by_their_bus_name() {
        assert_eq!(
            player_id("org.mpris.MediaPlayer2.spotify"),
            Some("spotify".into())
        );
        assert_eq!(
            player_id("org.mpris.MediaPlayer2.firefox.instance_1_42"),
            Some("firefox".into())
        );
        assert_eq!(
            player_id("org.mpris.MediaPlayer2.chromium.instance12345"),
            Some("chromium".into())
        );
        assert_eq!(player_id("org.mpris.MediaPlayer2.playerctld"), None);
        assert_eq!(player_id("org.freedesktop.Notifications"), None);
    }

    #[test]
    fn leaves_browsers_off_until_you_turn_them_on() {
        assert!(on_by_default("spotify"));
        assert!(on_by_default("strawberry"));
        assert!(!on_by_default("firefox"));
        assert!(!on_by_default("chromium"));
        assert!(!on_by_default("plasma-browser-integration"));
        assert!(is_browser("firefox"));
        assert!(!is_browser("kdeconnect"));
        assert!(!is_browser("strawberry"));
        assert_eq!(player_id(crate::media::BUS_NAME), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_song_details_the_way_players_send_them() {
        let mut metadata = HashMap::new();
        metadata.insert(
            "xesam:title".to_string(),
            owned(Value::from("Karma Police")),
        );
        metadata.insert(
            "xesam:artist".to_string(),
            owned(Value::from(vec!["Radiohead"])),
        );
        metadata.insert("xesam:album".to_string(), owned(Value::from("OK Computer")));
        metadata.insert(
            "mpris:length".to_string(),
            owned(Value::from(264_000_000i64)),
        );
        assert_eq!(
            track_from(&metadata),
            Some(Track {
                artist: "Radiohead".into(),
                title: "Karma Police".into(),
                album: Some("OK Computer".into()),
                length_ms: Some(264_000)
            })
        );

        metadata.insert(
            "xesam:artist".to_string(),
            owned(Value::from(vec!["Daft Punk", "Pharrell Williams"])),
        );
        metadata.insert(
            "mpris:length".to_string(),
            owned(Value::from(248_000_000u64)),
        );
        let track = track_from(&metadata).unwrap();
        assert_eq!(track.artist, "Daft Punk, Pharrell Williams");
        assert_eq!(track.length_ms, Some(248_000));

        metadata.insert(
            "xesam:artist".to_string(),
            owned(Value::Str(Str::from("Single String Artist"))),
        );
        assert_eq!(
            track_from(&metadata).unwrap().artist,
            "Single String Artist"
        );

        let mut untagged = HashMap::new();
        untagged.insert(
            "xesam:url".to_string(),
            owned(Value::from(
                "file:///home/me/Music/03%20-%20Air%20-%20Talisman.flac",
            )),
        );
        let track = track_from(&untagged).unwrap();
        assert_eq!(
            (track.artist.as_str(), track.title.as_str()),
            ("", "03 - Air - Talisman.flac")
        );
        untagged.insert(
            "xesam:url".to_string(),
            owned(Value::from("https://radio.example/stream")),
        );
        assert_eq!(track_from(&untagged), None);

        metadata.remove("xesam:artist");
        assert_eq!(track_from(&metadata).unwrap().artist, "");
        metadata.insert(
            "xesam:albumArtist".to_string(),
            owned(Value::from(vec!["Various"])),
        );
        assert_eq!(track_from(&metadata).unwrap().artist, "Various");
        metadata.remove("xesam:title");
        assert_eq!(track_from(&metadata), None);
    }

    #[test]
    fn recognises_windows_smtc_players_and_ignores_self() {
        assert!(smtc_is_self("io.github.novakr12.SoundscapeDesktop"));
        assert!(smtc_is_self(
            r"C:\Program Files\Soundscape\soundscape-window.exe"
        ));
        assert_eq!(smtc_identity("io.github.novakr12.SoundscapeDesktop"), None);
        assert_eq!(smtc_identity("soundscape-desktop.exe"), None);
        assert_eq!(smtc_identity("   "), None);

        assert_eq!(
            smtc_identity("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            Some(("spotify".into(), "Spotify".into()))
        );
        assert_eq!(
            smtc_identity("Spotify.exe"),
            Some(("spotify".into(), "Spotify".into()))
        );
        assert_eq!(
            smtc_identity("308046B0AF4A39CB"),
            Some(("firefox".into(), "Firefox".into()))
        );
        assert_eq!(
            smtc_identity("MSEdge"),
            Some(("msedge".into(), "Microsoft Edge".into()))
        );
        assert_eq!(
            smtc_identity("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App"),
            Some(("applemusic".into(), "Apple Music".into()))
        );
        assert_eq!(
            smtc_identity("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            Some(("mediaplayer".into(), "Media Player".into()))
        );
        assert_eq!(
            smtc_identity(r"C:\Tools\foobar2000\foobar2000.exe"),
            Some(("foobar2000".into(), "foobar2000".into()))
        );
        assert_eq!(
            smtc_identity("SomeVendor.CoolPlayer_12345!App"),
            Some(("coolplayer".into(), "CoolPlayer".into()))
        );
        assert!(is_browser("firefox"));
        assert!(is_browser("msedge"));
        assert!(is_browser("arc"));
        assert!(on_by_default("applemusic"));
        assert!(on_by_default("mediaplayer"));
    }

    #[test]
    fn computes_windows_smtc_duration_and_position() {
        let s = 10_000_000i64; // 1s in 100ns ticks
        assert_eq!(smtc_length_ms(0, 240 * s), Some(240_000));
        assert_eq!(smtc_length_ms(5 * s, 25 * s), Some(20_000));
        assert_eq!(smtc_length_ms(0, 0), None);
        assert_eq!(smtc_length_ms(10 * s, 5 * s), None);

        let t0 = WINDOWS_EPOCH_OFFSET_100NS + 1_700_000_000 * s;
        // Paused: stays frozen at reported position
        assert_eq!(
            smtc_position_ms(0, 240 * s, 30 * s, t0, t0 + 10 * s, false),
            Some(30_000)
        );
        // Playing: interpolates forward since LastUpdatedTime
        assert_eq!(
            smtc_position_ms(0, 240 * s, 30 * s, t0, t0 + 12 * s, true),
            Some(42_000)
        );
        // Playing with non-zero StartTime & capped at EndTime
        assert_eq!(
            smtc_position_ms(10 * s, 60 * s, 45 * s, t0, t0 + 30 * s, true),
            Some(50_000)
        );
        // Unknown duration: still interpolates without clamping
        assert_eq!(
            smtc_position_ms(0, 0, 15 * s, t0, t0 + 5 * s, true),
            Some(20_000)
        );
    }
}
