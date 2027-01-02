use super::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Gain {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<f64>,
    #[serde(default, rename = "trackPeak", skip_serializing_if = "Option::is_none")]
    pub track_peak: Option<f64>,
    #[serde(default, rename = "albumPeak", skip_serializing_if = "Option::is_none")]
    pub album_peak: Option<f64>,
}

impl Gain {
    /// Other devices hand over the volume they worked out instead of the tags.
    pub fn from_level(level: f64) -> Option<Gain> {
        (level.is_finite() && level > 0.0 && level < 0.9995).then(|| Gain {
            track: Some(20.0 * level.log10()),
            ..Gain::default()
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Track {
    #[serde(rename = "trackId")]
    pub track_id: String,
    #[serde(default, rename = "songId", skip_serializing_if = "Option::is_none")]
    pub song_id: Option<String>,
    pub title: String,
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(default, rename = "albumId", skip_serializing_if = "Option::is_none")]
    pub album_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain: Option<Gain>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(default, rename = "localPath", skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
}

impl Track {
    pub fn is_local(&self) -> bool {
        self.track_id.starts_with("local:")
    }
}

pub(super) fn default_repeat() -> String {
    "off".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SavedQueue {
    pub server: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    pub tracks: Vec<Track>,
    pub position: usize,
    #[serde(default)]
    pub time: f64,
    #[serde(default = "default_repeat")]
    pub repeat: String,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unshuffled: Option<Vec<(String, Option<String>)>>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Handover {
    pub tracks: Vec<Track>,
    pub position: usize,
    pub time: f64,
    pub playing: bool,
    pub volume: f64,
    pub muted: bool,
    pub levelling: bool,
    pub repeat: String,
    #[serde(default)]
    pub crossfade: f64,
    #[serde(skip)]
    pub stream_quality: u8,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default)]
    pub restored: bool,
    #[serde(default)]
    pub unshuffled: Option<Vec<(String, Option<String>)>>,
    #[serde(skip)]
    pub visualizer: Visualizer,
    #[serde(skip)]
    pub equalizer: Equalizer,
    #[serde(skip)]
    pub sleep: Option<SleepRequest>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SleepRequest {
    AfterSong,
    Seconds(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Sleep {
    AfterSong,
    At(Instant),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SleepSnapshot {
    AfterSong,
    Remaining(f64),
}

impl SleepSnapshot {
    pub fn into_request(self) -> SleepRequest {
        match self {
            SleepSnapshot::AfterSong => SleepRequest::AfterSong,
            SleepSnapshot::Remaining(seconds) => SleepRequest::Seconds(seconds),
        }
    }
}

pub(super) fn sleep_from_request(request: Option<SleepRequest>) -> (Option<Sleep>, bool) {
    match request {
        None => (None, false),
        Some(SleepRequest::AfterSong) => (Some(Sleep::AfterSong), true),
        Some(SleepRequest::Seconds(secs)) => {
            let bounded = if secs.is_finite() {
                secs.clamp(1.0, 86_400.0)
            } else {
                1.0
            };
            (
                Some(Sleep::At(Instant::now() + Duration::from_secs_f64(bounded))),
                false,
            )
        }
    }
}

pub(super) fn sleep_snapshot(sleep: Option<Sleep>, now: Instant) -> Option<SleepSnapshot> {
    match sleep {
        Some(Sleep::AfterSong) => Some(SleepSnapshot::AfterSong),
        Some(Sleep::At(deadline)) => Some(SleepSnapshot::Remaining(
            deadline.saturating_duration_since(now).as_secs_f64(),
        )),
        None => None,
    }
}

pub enum Command {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    SeekBy(f64),
    SeekTo(f64),
    Repeat,
    SetRepeat(String),
    Shuffle(Option<bool>),
    Volume(f64),
    Sleep(Option<SleepRequest>),
    Enqueue(Box<Track>, bool),
    EnqueueMany(Vec<Track>, bool),
    AppendRadio(Vec<Track>),
    TrackInfo {
        track_id: String,
        album: Option<String>,
        cover: Option<String>,
    },
    Jump(usize),
    JumpAt(usize),
    Remove(usize),
    RemoveAt(usize),
    Move(usize, usize),
    MoveAt(usize, usize),
    Settings {
        volume: f64,
        muted: bool,
        levelling: bool,
        crossfade: f64,
        stream_quality: u8,
        visualizer: Visualizer,
        equalizer: Equalizer,
    },
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub track: Track,
    pub playing: bool,
    pub loading: bool,
    pub time: f64,
    pub duration: Option<f64>,
    pub volume: f64,
    pub repeat: String,
    pub shuffle: bool,
    pub sleep: Option<SleepSnapshot>,
    pub up_next: Vec<Track>,
    pub server_unreachable: bool,
    pub songs_failed: bool,
    pub transcoding: Option<String>,
}

pub fn command_for(action: &str, seconds: f64) -> Option<Command> {
    Some(match action {
        "play" => Command::Play,
        "pause" => Command::Pause,
        "toggle" => Command::Toggle,
        "stop" => Command::Pause,
        "next" => Command::Next,
        "previous" => Command::Previous,
        "seek" => Command::SeekBy(seconds),
        "position" => Command::SeekTo(seconds),
        "repeat" => Command::Repeat,
        "shuffle" => Command::Shuffle(None),
        _ => return None,
    })
}
