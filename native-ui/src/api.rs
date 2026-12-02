use image::imageops::FilterType;
use serde::{Deserialize, Serialize};
use soundscape_core::native::{Gain, Snapshot, Track};
use soundscape_core::server;
use soundscape_core::submit::Failure;
use url::Url;

const COVER_MAX_PX: u32 = 192;
const IMAGE_TIMEOUT_SECS: u64 = 15;

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct LibraryPage {
    pub connected: bool,
    pub title: String,
    #[serde(default)]
    pub items: Vec<LibraryItem>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LibraryItem {
    Folder {
        node: String,
        title: String,
        #[serde(default)]
        subtitle: Option<String>,
        #[serde(default)]
        cover: Option<String>,
        #[serde(default)]
        playable: bool,
    },
    Song {
        track: ApiTrack,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ApiTrack {
    pub track_id: String,
    #[serde(default)]
    pub song_id: Option<String>,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub album_id: Option<String>,
    #[serde(default)]
    pub disc: Option<u32>,
    #[serde(default)]
    pub track_number: Option<u32>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub gain: Option<Gain>,
    #[serde(default = "default_level")]
    pub level: f64,
}

fn default_level() -> f64 {
    1.0
}

impl ApiTrack {
    pub fn into_native(self) -> Track {
        let gain = self.gain.or_else(|| {
            (self.level.is_finite() && self.level > 0.0 && self.level < 0.9995).then(|| Gain {
                track: Some(20.0 * self.level.log10()),
                ..Gain::default()
            })
        });
        Track {
            track_id: self.track_id,
            song_id: self.song_id,
            title: self.title,
            artist: self.artist,
            album: self.album,
            cover: self.cover,
            gain,
            duration: self.duration,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct FinderResponse {
    #[serde(default)]
    pub songs: Vec<FinderSong>,
    #[serde(default)]
    pub artists: Vec<FinderArtist>,
    #[serde(default)]
    pub albums: Vec<FinderAlbum>,
    #[serde(default)]
    pub library: Vec<FinderLibrarySong>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FinderSong {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub plays: u64,
}

impl FinderSong {
    pub fn to_native(&self) -> Track {
        Track {
            track_id: self.track_id.clone(),
            song_id: None,
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: None,
            cover: self.cover.clone(),
            gain: None,
            duration: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FinderLibrarySong {
    pub track_id: String,
    #[serde(default)]
    pub song_id: Option<String>,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub album_href: Option<String>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
}

impl FinderLibrarySong {
    pub fn to_native(&self) -> Track {
        Track {
            track_id: self.track_id.clone(),
            song_id: self.song_id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            cover: self.cover.clone(),
            gain: None,
            duration: self.duration,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FinderArtist {
    pub artist_id: String,
    pub name: String,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub plays: u64,
    #[serde(default)]
    pub listeners: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FinderAlbum {
    pub album_id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub plays: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct WaveformResponse {
    #[serde(default)]
    pub peaks: Option<Vec<u8>>,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct LoveResponse {
    #[serde(default)]
    pub loved: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct LyricLine {
    #[serde(default)]
    pub at: Option<f64>,
    #[serde(default)]
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Lyrics {
    #[serde(default)]
    pub synced: bool,
    #[serde(default)]
    pub instrumental: bool,
    #[serde(default)]
    pub lines: Vec<LyricLine>,
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum LyricsState {
    #[default]
    Idle,
    Loading,
    Found(Lyrics),
    Empty,
    Unavailable,
}

#[derive(Debug, Deserialize)]
struct LyricsResponse {
    #[serde(default)]
    lyrics: Option<Lyrics>,
}

pub fn active_lyric_index(lines: &[LyricLine], seconds: f64) -> Option<usize> {
    let mut found = None;
    for (i, line) in lines.iter().enumerate() {
        let Some(at) = line.at else {
            break;
        };
        if at > seconds {
            break;
        }
        found = Some(i);
    }
    found
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceTrack {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub song_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceUpNext {
    pub track_id: String,
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceState {
    #[serde(default)]
    pub track: Option<DeviceTrack>,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub loading: bool,
    #[serde(default)]
    pub time: f64,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub volume: f64,
    #[serde(default)]
    pub shuffle: Option<bool>,
    #[serde(default)]
    pub repeat: Option<String>,
    #[serde(default)]
    pub up_next: Vec<DeviceUpNext>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct RemoteDevice {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub state: DeviceState,
    #[serde(default)]
    pub at: u64,
}

#[derive(Debug, Deserialize)]
struct DevicesResponse {
    #[serde(default)]
    devices: Vec<RemoteDevice>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HandedTrack {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
}

impl HandedTrack {
    pub fn into_native(self) -> Track {
        Track {
            track_id: self.track_id,
            song_id: self.song_id,
            title: self.title,
            artist: self.artist,
            album: self.album,
            cover: self.cover,
            gain: None,
            duration: self.duration,
        }
    }

    pub fn from_native(track: &Track) -> Self {
        Self {
            track_id: track.track_id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            cover: track.cover.clone(),
            song_id: track.song_id.clone(),
            duration: track.duration,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum RemoteCommand {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek {
        time: f64,
    },
    Volume {
        volume: f64,
    },
    Shuffle {
        on: bool,
    },
    Repeat {
        mode: String,
    },
    Take {
        tracks: Vec<HandedTrack>,
        position: usize,
        time: f64,
        playing: bool,
    },
    Send {
        to: String,
    },
    Enqueue {
        track: HandedTrack,
        next: bool,
    },
    Jump {
        ahead: usize,
    },
    Remove {
        ahead: usize,
    },
    Move {
        from: usize,
        to: usize,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
struct TakeCommandsResponse {
    #[serde(default)]
    commands: Vec<RemoteCommand>,
}

#[derive(Debug, Deserialize)]
struct ValidateTokenResponse {
    valid: Option<bool>,
    #[serde(alias = "user_name")]
    user: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    SignedOut,
    Message(String),
}

impl ApiError {
    pub fn is_signed_out(&self) -> bool {
        matches!(self, Self::SignedOut)
    }

    pub fn message(&self) -> &str {
        match self {
            Self::SignedOut => "Your session or API token was rejected. Please sign in again.",
            Self::Message(msg) => msg.as_str(),
        }
    }
}

impl From<Failure> for ApiError {
    fn from(error: Failure) -> Self {
        match error {
            Failure::SignedOut => Self::SignedOut,
            other => Self::Message(failure_message(&other).to_string()),
        }
    }
}

pub fn failure_message(error: &Failure) -> &'static str {
    match error {
        Failure::Offline => "Could not reach the Soundscape server.",
        Failure::SignedOut => "Your session or API token was rejected. Please sign in again.",
        Failure::Refused(_) => "The server could not fulfill that request.",
    }
}

pub fn connect_page_url(server: &Url) -> Option<Url> {
    server.join("/connect").ok()
}

pub fn resolve_cover_url(server: &Url, cover: &str) -> Option<Url> {
    let trimmed = cover.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        Url::parse(trimmed).ok()
    } else if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        server.join(trimmed).ok()
    } else {
        None
    }
}

pub async fn validate_connection(server: &Url, token: &str) -> Result<String, String> {
    let mut target = server
        .join("/1/validate-token")
        .map_err(|_| "Invalid server URL.".to_string())?;
    target.query_pairs_mut().append_pair("token", token.trim());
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

pub fn navidrome_album_id_from_href(href: &str) -> Option<String> {
    let base = Url::parse("https://local.invalid").ok()?;
    let url = base.join(href.trim()).ok()?;
    url.query_pairs()
        .find(|(k, _)| k == "album")
        .map(|(_, v)| v.into_owned())
        .filter(|id| !id.is_empty())
}

fn track_sort_key(track: &ApiTrack) -> (u32, u32) {
    let disc = track.disc.filter(|&d| d > 0).unwrap_or(1);
    let number = track.track_number.filter(|&n| n > 0).unwrap_or(u32::MAX);
    (disc, number)
}

pub fn sort_album_api_tracks(tracks: &mut [ApiTrack]) {
    let has_numbers = tracks
        .iter()
        .any(|t| t.disc.is_some() || t.track_number.is_some());
    if !has_numbers {
        return;
    }
    tracks.sort_by_key(track_sort_key);
}

pub fn sort_album_items(items: &mut [LibraryItem]) {
    let has_numbers = items.iter().any(|item| match item {
        LibraryItem::Song { track } => track.disc.is_some() || track.track_number.is_some(),
        LibraryItem::Folder { .. } => false,
    });
    if !has_numbers {
        return;
    }
    items.sort_by_key(|item| match item {
        LibraryItem::Song { track } => (1u8, track_sort_key(track)),
        LibraryItem::Folder { .. } => (0u8, (0, 0)),
    });
}

pub async fn fetch_library(server: &Url, token: &str, node: &str) -> Result<LibraryPage, ApiError> {
    server::get_json(server, token, "/api/app/library", &[("node", node)])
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

pub async fn fetch_waveform(
    server: &Url,
    token: &str,
    track_id: &str,
    song_id: Option<&str>,
) -> Option<Vec<u8>> {
    let mut query = vec![("trackId", track_id)];
    if let Some(id) = song_id {
        query.push(("songId", id));
    }
    let body: WaveformResponse = server::get_json(server, token, "/api/waveform", &query)
        .await
        .ok()?;
    body.peaks.filter(|peaks| !peaks.is_empty())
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
    let decoded = image::load_from_memory(&bytes).ok()?;
    let scaled = if decoded.width() > COVER_MAX_PX || decoded.height() > COVER_MAX_PX {
        decoded.resize(COVER_MAX_PX, COVER_MAX_PX, FilterType::Triangle)
    } else {
        decoded
    };
    let rgba = scaled.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

pub async fn fetch_lyrics(server: &Url, token: &str, track: &Track) -> LyricsState {
    let mut query: Vec<(&str, &str)> = vec![
        ("trackId", track.track_id.as_str()),
        ("artist", track.artist.as_str()),
        ("title", track.title.as_str()),
    ];
    if let Some(song_id) = track.song_id.as_deref() {
        query.push(("songId", song_id));
    }
    if let Some(album) = track.album.as_deref() {
        query.push(("album", album));
    }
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
            up_next: Vec::new(),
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
        let _ = server::answer(server::client().post(target).json(&payload), token).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_and_external_cover_urls() {
        let server = Url::parse("https://music.example.com").unwrap();
        assert_eq!(
            resolve_cover_url(&server, "/api/navidrome/cover/al-1")
                .unwrap()
                .as_str(),
            "https://music.example.com/api/navidrome/cover/al-1"
        );
        assert_eq!(
            resolve_cover_url(&server, "https://cdn.example.org/art.jpg")
                .unwrap()
                .as_str(),
            "https://cdn.example.org/art.jpg"
        );
        assert!(resolve_cover_url(&server, "//evil.example/art.jpg").is_none());
        assert!(resolve_cover_url(&server, "javascript:alert(1)").is_none());
        assert!(resolve_cover_url(&server, "   ").is_none());
    }

    #[test]
    fn deserializes_library_page_and_converts_track() {
        let raw = r#"{
            "connected": true,
            "title": "New albums",
            "items": [
                {
                    "kind": "folder",
                    "node": "album:al-1",
                    "title": "Discovery",
                    "subtitle": "Daft Punk",
                    "cover": "/api/navidrome/cover/al-1",
                    "playable": true
                },
                {
                    "kind": "song",
                    "track": {
                        "trackId": "daft-punk-one-more-time",
                        "songId": "s-1",
                        "title": "One More Time",
                        "artist": "Daft Punk",
                        "album": "Discovery",
                        "cover": "/api/navidrome/cover/al-1",
                        "duration": 320,
                        "level": 0.72
                    }
                }
            ]
        }"#;
        let page: LibraryPage = serde_json::from_str(raw).unwrap();
        assert!(page.connected);
        assert_eq!(page.items.len(), 2);
        match &page.items[1] {
            LibraryItem::Song { track } => {
                let native = track.clone().into_native();
                assert_eq!(native.track_id, "daft-punk-one-more-time");
                assert_eq!(native.song_id.as_deref(), Some("s-1"));
                assert_eq!(native.duration, Some(320.0));
            }
            _ => panic!("expected song"),
        }
    }

    #[test]
    fn deserializes_finder_response() {
        let raw = r#"{
            "songs": [
                { "trackId": "ken-blast-the-top", "title": "The Top", "artist": "Ken Blast", "plays": 2 }
            ],
            "artists": [
                { "artistId": "ken-blast", "name": "Ken Blast", "photo": false, "plays": 2, "listeners": 1 }
            ],
            "albums": [
                { "albumId": "al-top", "title": "Super Eurobeat", "artist": "Ken Blast", "plays": 2 }
            ],
            "library": [
                { "trackId": "a-b", "songId": "nav-1", "title": "Space Boy", "artist": "Dave Rodgers", "duration": 250 }
            ]
        }"#;
        let finder: FinderResponse = serde_json::from_str(raw).unwrap();
        assert_eq!(finder.songs[0].to_native().track_id, "ken-blast-the-top");
        assert_eq!(
            finder.library[0].to_native().song_id.as_deref(),
            Some("nav-1")
        );
        assert_eq!(finder.albums[0].title, "Super Eurobeat");
        assert_eq!(finder.artists[0].name, "Ken Blast");
    }

    #[test]
    fn maps_api_errors_and_connect_page_url() {
        let signed_out = ApiError::from(Failure::SignedOut);
        assert!(signed_out.is_signed_out());
        assert_eq!(
            signed_out.message(),
            "Your session or API token was rejected. Please sign in again."
        );

        let offline = ApiError::from(Failure::Offline);
        assert!(!offline.is_signed_out());
        assert_eq!(offline.message(), "Could not reach the Soundscape server.");

        let server = Url::parse("https://music.example.com/").unwrap();
        assert_eq!(
            connect_page_url(&server).unwrap().as_str(),
            "https://music.example.com/connect"
        );
    }

    #[test]
    fn tracks_active_lyric_line_and_deserializes_lyrics() {
        let raw = r#"{
            "synced": true,
            "instrumental": false,
            "source": "lrclib",
            "lines": [
                { "at": 1.5, "text": "Line one" },
                { "at": 5.0, "text": "Line two" },
                { "at": 12.25, "text": "Line three" }
            ]
        }"#;
        let lyrics: Lyrics = serde_json::from_str(raw).unwrap();
        assert!(lyrics.synced);
        assert_eq!(lyrics.source, "lrclib");
        assert_eq!(active_lyric_index(&lyrics.lines, 0.5), None);
        assert_eq!(active_lyric_index(&lyrics.lines, 1.5), Some(0));
        assert_eq!(active_lyric_index(&lyrics.lines, 4.9), Some(0));
        assert_eq!(active_lyric_index(&lyrics.lines, 5.0), Some(1));
        assert_eq!(active_lyric_index(&lyrics.lines, 20.0), Some(2));
    }

    #[test]
    fn deserializes_devices_and_remote_commands() {
        let devices_raw = r#"{
            "devices": [
                {
                    "id": "abc12345xyz",
                    "name": "Pixel",
                    "kind": "android",
                    "at": 1700000000,
                    "state": {
                        "track": {
                            "trackId": "t-1",
                            "title": "One More Time",
                            "artist": "Daft Punk",
                            "album": "Discovery",
                            "cover": "/api/cover/t-1",
                            "songId": "s-1"
                        },
                        "playing": true,
                        "time": 42.5,
                        "duration": 320.0,
                        "volume": 0.9,
                        "shuffle": true,
                        "repeat": "all",
                        "upNext": [
                            { "trackId": "t-2", "title": "Aerodynamic", "artist": "Daft Punk" }
                        ]
                    }
                }
            ]
        }"#;
        let parsed: DevicesResponse = serde_json::from_str(devices_raw).unwrap();
        assert_eq!(parsed.devices.len(), 1);
        assert_eq!(parsed.devices[0].name, "Pixel");
        assert_eq!(
            parsed.devices[0]
                .state
                .track
                .as_ref()
                .unwrap()
                .song_id
                .as_deref(),
            Some("s-1")
        );

        let commands_raw = r#"{
            "commands": [
                { "do": "play" },
                { "do": "seek", "time": 12.5 },
                { "do": "send", "to": "dev-99" },
                { "do": "enqueue", "track": { "trackId": "t-3", "title": "Digital Love", "artist": "Daft Punk" }, "next": true },
                { "do": "take", "tracks": [{ "trackId": "t-1", "title": "One More Time", "artist": "Daft Punk" }], "position": 0, "time": 10.0, "playing": true },
                { "do": "future_command" }
            ]
        }"#;
        let commands: TakeCommandsResponse = serde_json::from_str(commands_raw).unwrap();
        assert!(matches!(commands.commands[0], RemoteCommand::Play));
        assert!(matches!(commands.commands[1], RemoteCommand::Seek { time } if time == 12.5));
        assert!(matches!(&commands.commands[2], RemoteCommand::Send { to } if to == "dev-99"));
        assert!(matches!(
            commands.commands[3],
            RemoteCommand::Enqueue { next: true, .. }
        ));
        assert!(matches!(
            commands.commands[4],
            RemoteCommand::Take {
                position: 0,
                playing: true,
                ..
            }
        ));
        assert!(matches!(commands.commands[5], RemoteCommand::Unknown));
    }

    #[test]
    fn extracts_navidrome_album_id_and_sorts_album_tracks_by_disc_and_track() {
        assert_eq!(
            navidrome_album_id_from_href("/music?album=al-42"),
            Some("al-42".into())
        );
        assert_eq!(navidrome_album_id_from_href("/album/artist-album"), None);
        assert_eq!(navidrome_album_id_from_href("/music?album="), None);

        let make = |title: &str, disc: Option<u32>, track_number: Option<u32>| ApiTrack {
            track_id: title.into(),
            song_id: None,
            title: title.into(),
            artist: "Artist".into(),
            album: Some("Album".into()),
            album_id: Some("al-42".into()),
            disc,
            track_number,
            cover: None,
            duration: None,
            gain: None,
            level: 1.0,
        };

        let mut tracks = vec![
            make("Untagged Bonus", Some(1), None),
            make("Disc 2 Opener", Some(2), Some(1)),
            make("Track 10", Some(1), Some(10)),
            make("Track 2", Some(1), Some(2)),
            make("Track 1", None, Some(1)),
        ];
        sort_album_api_tracks(&mut tracks);
        let ordered: Vec<&str> = tracks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(
            ordered,
            vec![
                "Track 1",
                "Track 2",
                "Track 10",
                "Untagged Bonus",
                "Disc 2 Opener"
            ]
        );

        // Preserves existing order when server did not provide disc/track metadata.
        let mut metadata_less = vec![make("Second", None, None), make("First", None, None)];
        sort_album_api_tracks(&mut metadata_less);
        assert_eq!(metadata_less[0].title, "Second");
        assert_eq!(metadata_less[1].title, "First");
    }

    #[test]
    fn preserves_explicit_gain_and_converts_sub_unity_level() {
        let mut with_level = ApiTrack {
            track_id: "t-1".into(),
            song_id: Some("nd-1".into()),
            title: "Quiet Me".into(),
            artist: "Artist".into(),
            album: None,
            album_id: None,
            disc: None,
            track_number: None,
            cover: None,
            duration: None,
            gain: None,
            level: 0.501,
        };
        let converted = with_level.clone().into_native();
        assert_eq!(
            soundscape_core::native::gain_level(converted.gain.as_ref(), false),
            0.501
        );

        let explicit = Gain {
            track: Some(-6.0),
            album: Some(-3.0),
            track_peak: None,
            album_peak: None,
        };
        with_level.gain = Some(explicit.clone());
        assert_eq!(with_level.into_native().gain, Some(explicit));

        let unity = ApiTrack {
            track_id: "t-2".into(),
            song_id: None,
            title: "Unity".into(),
            artist: "Artist".into(),
            album: None,
            album_id: None,
            disc: None,
            track_number: None,
            cover: None,
            duration: None,
            gain: None,
            level: 1.0,
        };
        assert_eq!(unity.into_native().gain, None);
    }
}
