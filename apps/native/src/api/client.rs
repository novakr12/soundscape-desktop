use super::types::{
    ApiError, ApiTrack, DeviceSleep, DeviceState, DeviceTrack, DeviceUpNext, DevicesResponse,
    FinderResponse, LibraryPage, LoveResponse, LyricLine, Lyrics, LyricsResponse, LyricsState,
    PlaylistActionResponse, PlaylistSummary, PlaylistsListResponse, RadioRequest, RadioResponse,
    RadioSeed, RemoteCommand, RemoteDevice, TakeCommandsResponse, ValidateTokenResponse,
    WaveformResponse, failure_message, resolve_cover_url,
};
use image::imageops::FilterType;
use soundscape_core::native::{
    MAX_WAVEFORM_AUDIO_BYTES, MAX_WAVEFORM_PREVIEW_BYTES, SleepSnapshot, Snapshot, Track,
    decode_audio_peaks, read_local_cover_bytes, valid_peaks,
};
use soundscape_core::server;
use soundscape_core::submit::Failure;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use url::Url;

const COVER_MAX_PX: u32 = 192;
const IMAGE_TIMEOUT_SECS: u64 = 15;
const LIBRARY_TIMEOUT_SECS: u64 = 60;
const WAVEFORM_DECODE_DELAY_MS: u64 = 180;
const WAVEFORM_AUDIO_TIMEOUT_SECS: u64 = 60;

struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub async fn validate_connection(server: &Url, token: &str) -> Result<String, String> {
    let target = server
        .join("/1/validate-token")
        .map_err(|_| "Invalid server URL.".to_string())?;
    let response = server::answer(server::client().get(target), token.trim())
        .await
        .map_err(|err| failure_message(&err).to_string())?;
    let body = response
        .json::<ValidateTokenResponse>()
        .await
        .map_err(|_| "That server did not answer like Soundscape.".to_string())?;
    if body.valid == Some(true) {
        Ok(body
            .user
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| "Connected".into()))
    } else {
        Err("That API token was rejected by the server.".into())
    }
}

pub async fn fetch_library(server: &Url, token: &str, node: &str) -> Result<LibraryPage, ApiError> {
    server::get_json_with_timeout(
        server,
        token,
        "/api/app/library",
        &[("node", node)],
        Duration::from_secs(LIBRARY_TIMEOUT_SECS),
    )
    .await
    .map_err(ApiError::from)
}

pub async fn fetch_album_by_name(
    server: &Url,
    token: &str,
    artist: &str,
    title: &str,
) -> Result<LibraryPage, ApiError> {
    server::get_json(
        server,
        token,
        "/api/app/library",
        &[("artist", artist), ("album", title)],
    )
    .await
    .map_err(ApiError::from)
}

pub async fn fetch_artist_by_name(
    server: &Url,
    token: &str,
    artist: &str,
) -> Result<LibraryPage, ApiError> {
    server::get_json(server, token, "/api/app/library", &[("artist", artist)])
        .await
        .map_err(ApiError::from)
}

pub async fn search_library(
    server: &Url,
    token: &str,
    query: &str,
) -> Result<LibraryPage, ApiError> {
    server::get_json(server, token, "/api/app/library", &[("search", query)])
        .await
        .map_err(ApiError::from)
}

pub async fn fetch_finder(
    server: &Url,
    token: &str,
    query: &str,
) -> Result<FinderResponse, ApiError> {
    server::get_json(server, token, "/api/finder", &[("q", query)])
        .await
        .map_err(ApiError::from)
}

#[cfg(test)]
pub async fn track_waveform(server: Option<(Url, String)>, track: &Track) -> Option<Vec<u8>> {
    fetch_track_waveform(server, track).await.ok().flatten()
}

/// Fetches or decodes waveform peaks. Returns `Err(())` for transient network/server
/// failures so callers know not to negatively cache them.
pub async fn fetch_track_waveform(
    server: Option<(Url, String)>,
    track: &Track,
) -> Result<Option<Vec<u8>>, ()> {
    let mut transient_failure = false;
    if !track.is_local()
        && let Some((server, token)) = server
    {
        match fetch_waveform(&server, &token, &track.track_id, track.song_id.as_deref()).await {
            Ok(Some(peaks)) => return Ok(Some(peaks)),
            Ok(None) => {}
            Err(()) => transient_failure = true,
        }
    }
    if let Some(local_path) = track.local_path.as_deref()
        && let Some(peaks) = decode_local_waveform(local_path).await
    {
        return Ok(Some(peaks));
    }
    if transient_failure { Err(()) } else { Ok(None) }
}

async fn fetch_waveform(
    server: &Url,
    token: &str,
    track_id: &str,
    song_id: Option<&str>,
) -> Result<Option<Vec<u8>>, ()> {
    let mut query = vec![("trackId", track_id)];
    if let Some(id) = song_id {
        query.push(("songId", id));
    }
    let body: WaveformResponse =
        match server::get_json(server, token, "/api/waveform", &query).await {
            Ok(body) => body,
            Err(Failure::Offline | Failure::SignedOut) => return Err(()),
            Err(Failure::Refused(_)) => return Ok(None),
        };
    if let Some(peaks) = body.peaks.filter(|peaks| valid_peaks(peaks)) {
        return Ok(Some(peaks));
    }

    let max_bytes = match body.kind.as_deref() {
        Some("full") => MAX_WAVEFORM_AUDIO_BYTES,
        Some("preview") => MAX_WAVEFORM_PREVIEW_BYTES,
        _ => return Ok(None),
    };

    tokio::time::sleep(Duration::from_millis(WAVEFORM_DECODE_DELAY_MS)).await;

    let Ok(mut audio_url) = server::address(server, "/api/waveform/audio") else {
        return Ok(None);
    };
    audio_url.query_pairs_mut().extend_pairs(&query);
    let mut response = server::client()
        .get(audio_url)
        .timeout(Duration::from_secs(WAVEFORM_AUDIO_TIMEOUT_SECS))
        .header("authorization", format!("Token {token}"))
        .send()
        .await
        .map_err(|_| ())?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        return if matches!(status, 401 | 403 | 408 | 429 | 500..=599) {
            Err(())
        } else {
            Ok(None)
        };
    }
    if response
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Ok(None);
    }

    let initial_cap = response
        .content_length()
        .and_then(|len| usize::try_from(len).ok())
        .map_or(0, |len| len.min(max_bytes));
    let mut audio_bytes = Vec::with_capacity(initial_cap);
    while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
        if audio_bytes.len() + chunk.len() > max_bytes {
            return Ok(None);
        }
        audio_bytes.extend_from_slice(&chunk);
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let _guard = CancelOnDrop(Arc::clone(&cancel));
    let decode_cancel = Arc::clone(&cancel);
    let Some(peaks) =
        tokio::task::spawn_blocking(move || decode_audio_peaks(audio_bytes, decode_cancel))
            .await
            .ok()
            .flatten()
    else {
        return Ok(None);
    };

    if let Ok(post_url) = server::address(server, "/api/waveform") {
        let mut payload = serde_json::Map::new();
        payload.insert(
            "trackId".into(),
            serde_json::Value::String(track_id.to_string()),
        );
        if let Some(id) = song_id {
            payload.insert("songId".into(), serde_json::Value::String(id.to_string()));
        }
        payload.insert(
            "peaks".into(),
            serde_json::Value::Array(peaks.iter().map(|&p| serde_json::Value::from(p)).collect()),
        );
        let post_token = token.to_string();
        tokio::spawn(async move {
            let _ = server::answer(
                server::client()
                    .post(post_url)
                    .json(&serde_json::Value::Object(payload)),
                &post_token,
            )
            .await;
        });
    }

    Ok(Some(peaks))
}

async fn decode_local_waveform(path: &str) -> Option<Vec<u8>> {
    tokio::time::sleep(Duration::from_millis(WAVEFORM_DECODE_DELAY_MS)).await;
    let path = path.to_string();
    let cancel = Arc::new(AtomicBool::new(false));
    let _guard = CancelOnDrop(Arc::clone(&cancel));
    let decode_cancel = Arc::clone(&cancel);
    tokio::task::spawn_blocking(move || {
        let meta = std::fs::metadata(&path).ok()?;
        if meta.len() == 0 || meta.len() > MAX_WAVEFORM_AUDIO_BYTES as u64 {
            return None;
        }
        let bytes = std::fs::read(&path).ok()?;
        decode_audio_peaks(bytes, decode_cancel)
    })
    .await
    .ok()
    .flatten()
}

pub async fn load_local_cover_rgba(cover_key: &str) -> Option<(u32, u32, Vec<u8>)> {
    let key = cover_key.to_string();
    tokio::task::spawn_blocking(move || {
        let bytes = read_local_cover_bytes(&key)?;
        let decoded = image::load_from_memory(&bytes).ok()?;
        Some(prepare_cover_rgba(decoded))
    })
    .await
    .ok()
    .flatten()
}

pub fn parse_lrc_lyrics(raw: &str) -> LyricsState {
    let mut timed: Vec<LyricLine> = Vec::new();
    let mut plain: Vec<LyricLine> = Vec::new();

    for raw_line in raw.lines() {
        let mut rest = raw_line.trim();
        if rest.is_empty() {
            continue;
        }
        let mut stamps: Vec<f64> = Vec::new();
        while rest.starts_with('[') {
            let Some(close) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..close];
            if let Some(secs) = parse_lrc_timestamp(tag) {
                stamps.push(secs);
                rest = rest[close + 1..].trim_start();
            } else {
                // Metadata tag like [ar:...] or [offset:...]
                if stamps.is_empty() && rest[close + 1..].trim().is_empty() {
                    rest = "";
                }
                break;
            }
        }
        let text = rest.trim();
        if !stamps.is_empty() {
            if !text.is_empty() {
                for at in stamps {
                    timed.push(LyricLine {
                        at: Some(at),
                        text: text.to_string(),
                    });
                }
            }
        } else if !text.is_empty() {
            plain.push(LyricLine {
                at: None,
                text: text.to_string(),
            });
        }
    }

    if !timed.is_empty() {
        timed.sort_by(|a, b| a.at.unwrap_or(0.0).total_cmp(&b.at.unwrap_or(0.0)));
        LyricsState::Found(Lyrics {
            synced: true,
            instrumental: false,
            lines: timed,
            source: "Local .lrc".into(),
        })
    } else if !plain.is_empty() {
        LyricsState::Found(Lyrics {
            synced: false,
            instrumental: false,
            lines: plain,
            source: "Local .lrc".into(),
        })
    } else {
        LyricsState::Empty
    }
}

fn parse_lrc_timestamp(tag: &str) -> Option<f64> {
    let (mins_str, secs_str) = tag.trim().split_once(':')?;
    let mins: f64 = mins_str.parse().ok()?;
    let secs: f64 = secs_str.parse().ok()?;
    (mins >= 0.0 && secs >= 0.0 && mins.is_finite() && secs.is_finite())
        .then_some(mins * 60.0 + secs)
}

pub async fn fetch_loved(server: &Url, token: &str, artist: &str, title: &str) -> Option<bool> {
    let body: LoveResponse = server::get_json(
        server,
        token,
        "/api/love",
        &[("artist", artist), ("title", title)],
    )
    .await
    .ok()?;
    Some(body.loved)
}

pub async fn set_loved(
    server: &Url,
    token: &str,
    artist: &str,
    title: &str,
    loved: bool,
) -> Result<bool, ApiError> {
    let target = server::address(server, "/api/love").map_err(ApiError::from)?;
    let body = serde_json::json!({
        "artist": artist,
        "title": title,
        "loved": loved,
    });
    let response = server::answer(server::client().post(target).json(&body), token)
        .await
        .map_err(ApiError::from)?;
    let parsed: LoveResponse = response
        .json()
        .await
        .map_err(|_| ApiError::Message("Unexpected response from /api/love.".to_string()))?;
    Ok(parsed.loved)
}

pub async fn fetch_cover_rgba(
    server: &Url,
    token: &str,
    cover: &str,
) -> Option<(u32, u32, Vec<u8>)> {
    let url = resolve_cover_url(server, cover)?;
    let same_origin = url.origin() == server.origin();
    let mut request = server::client()
        .get(url)
        .timeout(std::time::Duration::from_secs(IMAGE_TIMEOUT_SECS));
    if same_origin {
        request = request.header("authorization", format!("Token {token}"));
    }
    let response = request.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = response.bytes().await.ok()?;
    tokio::task::spawn_blocking(move || {
        let decoded = image::load_from_memory(&bytes).ok()?;
        Some(prepare_cover_rgba(decoded))
    })
    .await
    .ok()?
}

pub(super) fn prepare_cover_rgba(decoded: image::DynamicImage) -> (u32, u32, Vec<u8>) {
    let (w, h) = (decoded.width(), decoded.height());
    let side = w.min(h).clamp(1, COVER_MAX_PX);
    let squared = if w == side && h == side {
        decoded
    } else {
        decoded.resize_to_fill(side, side, FilterType::Triangle)
    };
    let rgba = squared.to_rgba8();
    (rgba.width(), rgba.height(), rgba.into_raw())
}

pub(crate) fn lyrics_query_params(track: &Track) -> Vec<(&'static str, String)> {
    let mut query: Vec<(&'static str, String)> = vec![
        ("trackId", track.track_id.clone()),
        ("artist", track.artist.clone()),
        ("title", track.title.clone()),
    ];
    if let Some(song_id) = track.song_id.as_deref() {
        query.push(("songId", song_id.to_string()));
    }
    if let Some(album) = track.album.as_deref() {
        query.push(("album", album.to_string()));
    }
    if let Some(duration) = track
        .duration
        .filter(|d| d.is_finite() && (1.0..=86_400.0).contains(d))
    {
        query.push(("duration", format!("{duration:.1}")));
    }
    query
}

pub async fn fetch_lyrics(server: &Url, token: &str, track: &Track) -> LyricsState {
    let owned = lyrics_query_params(track);
    let query: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (*k, v.as_str())).collect();
    match server::get_json::<LyricsResponse>(server, token, "/api/lyrics", &query).await {
        Ok(LyricsResponse {
            lyrics: Some(lyrics),
        }) => LyricsState::Found(lyrics),
        Ok(LyricsResponse { lyrics: None }) => LyricsState::Empty,
        Err(Failure::SignedOut) => LyricsState::Unavailable,
        Err(_) => LyricsState::Empty,
    }
}

pub async fn fetch_devices(server: &Url, token: &str) -> Result<Vec<RemoteDevice>, ApiError> {
    let body: DevicesResponse = server::get_json(server, token, "/api/devices", &[])
        .await
        .map_err(ApiError::from)?;
    Ok(body.devices)
}

pub async fn report_device(
    server: &Url,
    token: &str,
    id: &str,
    name: &str,
    snapshot: Option<&Snapshot>,
    volume: f64,
    muted: bool,
) -> Result<(), ApiError> {
    let target = server::address(server, "/api/devices").map_err(ApiError::from)?;
    let clamped_name: String = name.trim().chars().take(60).collect();
    let effective_volume = if muted { 0.0 } else { volume.clamp(0.0, 1.0) };
    let state = if let Some(s) = snapshot {
        DeviceState {
            track: Some(DeviceTrack {
                track_id: s.track.track_id.clone(),
                title: s.track.title.clone(),
                artist: s.track.artist.clone(),
                album: s.track.album.clone(),
                cover: s.track.cover.clone(),
                song_id: s.track.song_id.clone(),
            }),
            playing: s.playing,
            loading: s.loading,
            time: s.time.max(0.0),
            duration: s.duration.or(s.track.duration).filter(|d| *d > 0.0),
            volume: effective_volume,
            shuffle: Some(s.shuffle),
            repeat: Some(s.repeat.clone()),
            sleep: match &s.sleep {
                Some(SleepSnapshot::AfterSong) => Some(DeviceSleep::Song),
                Some(SleepSnapshot::Remaining(left)) if left.is_finite() && *left > 0.0 => {
                    Some(DeviceSleep::Time { left: *left })
                }
                _ => None,
            },
            up_next: s
                .up_next
                .iter()
                .take(10)
                .map(|t| DeviceUpNext {
                    track_id: t.track_id.clone(),
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                })
                .collect(),
            transcoding: s.transcoding.clone(),
        }
    } else {
        DeviceState {
            track: None,
            playing: false,
            loading: false,
            time: 0.0,
            duration: None,
            volume: effective_volume,
            shuffle: None,
            repeat: None,
            sleep: None,
            up_next: Vec::new(),
            transcoding: None,
        }
    };
    let payload = serde_json::json!({
        "id": id,
        "name": clamped_name,
        "kind": "desktop",
        "state": state,
    });
    server::answer(server::client().post(target).json(&payload), token)
        .await
        .map_err(ApiError::from)?;
    Ok(())
}

pub async fn take_device_commands(
    server: &Url,
    token: &str,
    id: &str,
) -> Result<Vec<RemoteCommand>, ApiError> {
    let target = server::address(server, "/api/devices/take").map_err(ApiError::from)?;
    let payload = serde_json::json!({ "id": id });
    let response = server::answer(server::client().post(target).json(&payload), token)
        .await
        .map_err(ApiError::from)?;
    let parsed: TakeCommandsResponse = response
        .json()
        .await
        .map_err(|_| ApiError::Message("Unexpected response from /api/devices/take.".into()))?;
    Ok(parsed.commands)
}

pub async fn send_device_command(
    server: &Url,
    token: &str,
    to: &str,
    command: serde_json::Value,
) -> Result<(), ApiError> {
    let target = server::address(server, "/api/devices/command").map_err(ApiError::from)?;
    let payload = serde_json::json!({
        "to": to,
        "command": command,
    });
    server::answer(server::client().post(target).json(&payload), token)
        .await
        .map_err(ApiError::from)?;
    Ok(())
}

pub async fn leave_device(server: &Url, token: &str, id: &str) {
    if let Ok(target) = server::address(server, "/api/devices/leave") {
        let payload = serde_json::json!({ "id": id });
        let _ = server::answer_with_timeout(
            server::client().post(target).json(&payload),
            token,
            std::time::Duration::from_secs(2),
        )
        .await;
    }
}

pub async fn fetch_radio(
    server: &Url,
    token: &str,
    seed: &RadioSeed,
    exclude: &[String],
    skip_tracks: &[String],
    continuing: bool,
) -> Result<Vec<Track>, ApiError> {
    let target = server::address(server, "/api/radio").map_err(ApiError::from)?;
    let payload = RadioRequest::from_seed(seed, exclude, skip_tracks, continuing);
    let response = server::client()
        .post(target)
        .timeout(std::time::Duration::from_secs(30))
        .header("authorization", format!("Token {token}"))
        .json(&payload)
        .send()
        .await
        .map_err(|_| ApiError::Message("Could not reach the Soundscape server.".into()))?;
    let status = response.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(ApiError::SignedOut);
    }
    let parsed: RadioResponse = response.json().await.map_err(|_| {
        ApiError::Message(if status.is_success() {
            "Unexpected response from /api/radio.".into()
        } else {
            "The radio couldn't start.".into()
        })
    })?;
    if !status.is_success() {
        return Err(ApiError::Message(
            parsed
                .error
                .unwrap_or_else(|| "The radio couldn't start.".into()),
        ));
    }
    Ok(parsed
        .songs
        .into_iter()
        .map(ApiTrack::into_native)
        .collect())
}

async fn send_playlist_action(
    request: reqwest::RequestBuilder,
    token: &str,
    fallback: &str,
) -> Result<Option<String>, ApiError> {
    let response = request
        .timeout(std::time::Duration::from_secs(15))
        .header("authorization", format!("Token {token}"))
        .send()
        .await
        .map_err(|_| ApiError::Message("Could not reach the Soundscape server.".into()))?;
    let status = response.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(ApiError::SignedOut);
    }
    let parsed: PlaylistActionResponse = response.json().await.map_err(|_| {
        ApiError::Message(if status.is_success() {
            "Unexpected response from /api/music/playlist-songs.".into()
        } else {
            fallback.into()
        })
    })?;
    if !status.is_success() {
        let message = parsed.error.unwrap_or_else(|| fallback.into());
        return Err(if status.as_u16() == 409 {
            ApiError::Conflict(message)
        } else {
            ApiError::Message(message)
        });
    }
    Ok(parsed.playlist.and_then(|pl| pl.id))
}

pub async fn fetch_playlist_summaries(
    server: &Url,
    token: &str,
) -> Result<Vec<PlaylistSummary>, ApiError> {
    let target = server::address(server, "/api/music/playlist-songs").map_err(ApiError::from)?;
    let response = server::client()
        .get(target)
        .timeout(std::time::Duration::from_secs(15))
        .header("authorization", format!("Token {token}"))
        .send()
        .await
        .map_err(|_| ApiError::Message("Could not reach the Soundscape server.".into()))?;
    let status = response.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(ApiError::SignedOut);
    }
    let parsed: PlaylistsListResponse = response.json().await.map_err(|_| {
        ApiError::Message("Could not load playlists from the Soundscape server.".into())
    })?;
    if !status.is_success() {
        return Err(ApiError::Message(
            parsed
                .error
                .unwrap_or_else(|| "Could not load playlists.".into()),
        ));
    }
    Ok(parsed.playlists)
}

pub async fn create_playlist(
    server: &Url,
    token: &str,
    name: &str,
) -> Result<Option<String>, ApiError> {
    let target = server::address(server, "/api/music/playlist-songs").map_err(ApiError::from)?;
    let payload = serde_json::json!({ "name": name });
    send_playlist_action(
        server::client().post(target).json(&payload),
        token,
        "Couldn't create that playlist.",
    )
    .await
}

pub async fn add_song_to_playlist(
    server: &Url,
    token: &str,
    playlist_id: &str,
    track: &Track,
) -> Result<(), ApiError> {
    let target = server::address(server, "/api/music/playlist-songs").map_err(ApiError::from)?;
    let mut payload = serde_json::json!({
        "playlistId": playlist_id,
        "trackId": track.track_id,
    });
    if let Some(song_id) = &track.song_id {
        payload["songId"] = serde_json::Value::String(song_id.clone());
    }
    send_playlist_action(
        server::client().post(target).json(&payload),
        token,
        "Couldn't add that song to the playlist.",
    )
    .await?;
    Ok(())
}

pub async fn create_playlist_with_song(
    server: &Url,
    token: &str,
    name: &str,
    track: &Track,
) -> Result<Option<String>, ApiError> {
    let target = server::address(server, "/api/music/playlist-songs").map_err(ApiError::from)?;
    let mut payload = serde_json::json!({
        "name": name,
        "trackId": track.track_id,
    });
    if let Some(song_id) = &track.song_id {
        payload["songId"] = serde_json::Value::String(song_id.clone());
    }
    send_playlist_action(
        server::client().post(target).json(&payload),
        token,
        "Couldn't create that playlist.",
    )
    .await
}

#[derive(Debug, Clone)]
pub struct QueuePlaylistSaved {
    pub name: String,
    pub saved: usize,
    pub total: usize,
    pub missing: usize,
}

pub async fn save_queue_playlist(
    server: &Url,
    token: &str,
    name: &str,
    tracks: &[Track],
) -> Result<QueuePlaylistSaved, ApiError> {
    let target = server::address(server, "/api/music/queue-playlist").map_err(ApiError::from)?;
    let items: Vec<serde_json::Value> = tracks
        .iter()
        .take(500)
        .map(|track| {
            let mut obj = serde_json::json!({
                "trackId": track.track_id,
                "title": track.title,
                "artist": track.artist,
            });
            if let Some(song_id) = &track.song_id {
                obj["songId"] = serde_json::Value::String(song_id.clone());
            }
            obj
        })
        .collect();
    let payload = serde_json::json!({ "name": name, "tracks": items });
    let response = server::client()
        .post(target)
        .timeout(std::time::Duration::from_secs(30))
        .header("authorization", format!("Token {token}"))
        .json(&payload)
        .send()
        .await
        .map_err(|_| ApiError::Message("Could not reach the Soundscape server.".into()))?;
    let status = response.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(ApiError::SignedOut);
    }
    let body: serde_json::Value = response
        .json()
        .await
        .map_err(|_| ApiError::Message("Couldn't read the server's reply.".into()))?;
    if !status.is_success() {
        let message = body
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Couldn't save that playlist.");
        return Err(ApiError::Message(message.to_string()));
    }
    Ok(QueuePlaylistSaved {
        name: body
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(name)
            .to_string(),
        saved: body.get("saved").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
        total: body.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
        missing: body.get("missing").and_then(|v| v.as_u64()).unwrap_or(0) as usize,
    })
}

pub async fn remove_song_from_playlist(
    server: &Url,
    token: &str,
    playlist_id: &str,
    song_index: usize,
    song_id: Option<&str>,
) -> Result<(), ApiError> {
    let target = server::address(server, "/api/music/playlist-songs").map_err(ApiError::from)?;
    let mut payload = serde_json::json!({
        "playlistId": playlist_id,
        "songIndex": song_index,
    });
    if let Some(id) = song_id {
        payload["songId"] = id.into();
    }
    send_playlist_action(
        server::client().delete(target).json(&payload),
        token,
        "Couldn't remove that song from the playlist.",
    )
    .await?;
    Ok(())
}
