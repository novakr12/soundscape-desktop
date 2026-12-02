use super::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::core::Interface;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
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
            if id == aumid {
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
