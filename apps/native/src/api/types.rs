use serde::{Deserialize, Serialize};
use soundscape_core::native::{Gain, Track};
use soundscape_core::submit::Failure;
use url::Url;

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
        let gain = self.gain.or_else(|| Gain::from_level(self.level));
        Track {
            track_id: self.track_id,
            song_id: self.song_id,
            title: self.title,
            artist: self.artist,
            album: self.album,
            album_id: self.album_id,
            cover: self.cover,
            gain,
            duration: self.duration,
            local_path: None,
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
            album_id: None,
            cover: self.cover.clone(),
            gain: None,
            duration: None,
            local_path: None,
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
            album_id: self
                .album_href
                .as_deref()
                .and_then(crate::api::navidrome_album_id_from_href),
            cover: self.cover.clone(),
            gain: None,
            duration: self.duration,
            local_path: None,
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
    #[serde(default)]
    pub href: Option<String>,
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
pub(super) struct LyricsResponse {
    #[serde(default)]
    pub(super) lyrics: Option<Lyrics>,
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
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum DeviceSleep {
    Song,
    Time { left: f64 },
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep: Option<DeviceSleep>,
    #[serde(default)]
    pub up_next: Vec<DeviceUpNext>,
    #[serde(default)]
    pub transcoding: Option<String>,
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
pub(super) struct DevicesResponse {
    #[serde(default)]
    pub(super) devices: Vec<RemoteDevice>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSummary {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub song_count: usize,
}

#[derive(Debug, Deserialize)]
pub(super) struct PlaylistsListResponse {
    #[serde(default)]
    pub(super) playlists: Vec<PlaylistSummary>,
    #[serde(default)]
    pub(super) error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct CreatedPlaylist {
    #[serde(default)]
    pub(super) id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct PlaylistActionResponse {
    #[serde(default)]
    pub(super) playlist: Option<CreatedPlaylist>,
    #[serde(default)]
    pub(super) error: Option<String>,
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
    pub album_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<f64>,
}

impl HandedTrack {
    pub fn into_native(self) -> Track {
        Track {
            track_id: self.track_id,
            song_id: self.song_id,
            title: self.title,
            artist: self.artist,
            album: self.album,
            album_id: self.album_id,
            cover: self.cover,
            gain: self.level.and_then(Gain::from_level),
            duration: self.duration,
            local_path: None,
        }
    }

    pub fn from_native(track: &Track) -> Self {
        Self {
            track_id: track.track_id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            album_id: track.album_id.clone(),
            cover: track.cover.clone(),
            song_id: track.song_id.clone(),
            duration: track.duration,
            level: None,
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
    Sleep {
        kind: String,
        #[serde(default)]
        seconds: Option<f64>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Deserialize)]
pub(super) struct TakeCommandsResponse {
    #[serde(default)]
    pub(super) commands: Vec<RemoteCommand>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ValidateTokenResponse {
    pub(super) valid: Option<bool>,
    #[serde(alias = "user_name")]
    pub(super) user: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    SignedOut,
    NotFound,
    Conflict(String),
    Message(String),
}

impl ApiError {
    pub fn is_signed_out(&self) -> bool {
        matches!(self, Self::SignedOut)
    }

    pub fn message(&self) -> &str {
        match self {
            Self::SignedOut => "Your session or API token was rejected. Please sign in again.",
            Self::NotFound => failure_message(&Failure::Refused(404)),
            Self::Conflict(msg) | Self::Message(msg) => msg.as_str(),
        }
    }
}

impl From<Failure> for ApiError {
    fn from(error: Failure) -> Self {
        match error {
            Failure::SignedOut => Self::SignedOut,
            Failure::Refused(404) => Self::NotFound,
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadioSeed {
    Track {
        track_id: String,
        artist: String,
        title: Option<String>,
    },
    Artist {
        artist_id: String,
        name: String,
    },
}

impl RadioSeed {
    pub fn label(&self) -> String {
        match self {
            Self::Track { title, artist, .. } => title
                .as_deref()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or(artist.as_str())
                .to_string(),
            Self::Artist { name, .. } => name.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RadioRequest<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuing: Option<bool>,
    pub exclude: &'a [String],
    #[serde(skip_serializing_if = "slice_is_empty")]
    pub skip_tracks: &'a [String],
}

fn slice_is_empty(values: &&[String]) -> bool {
    values.is_empty()
}

impl<'a> RadioRequest<'a> {
    pub(super) fn from_seed(
        seed: &'a RadioSeed,
        exclude: &'a [String],
        skip_tracks: &'a [String],
        continuing: bool,
    ) -> Self {
        match seed {
            RadioSeed::Track {
                track_id,
                artist,
                title,
            } => Self {
                track_id: Some(track_id.as_str()),
                artist_id: None,
                artist: (!artist.trim().is_empty()).then_some(artist.as_str()),
                title: title.as_deref().filter(|t| !t.trim().is_empty()),
                continuing: continuing.then_some(true),
                exclude,
                skip_tracks,
            },
            RadioSeed::Artist { artist_id, .. } => Self {
                track_id: None,
                artist_id: Some(artist_id.as_str()),
                artist: None,
                title: None,
                continuing: continuing.then_some(true),
                exclude,
                skip_tracks,
            },
        }
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct RadioResponse {
    #[serde(default)]
    pub songs: Vec<ApiTrack>,
    #[serde(default)]
    pub error: Option<String>,
}
