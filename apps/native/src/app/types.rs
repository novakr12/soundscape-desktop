use crate::api::{
    ApiError, FinderResponse, LibraryPage, LyricsState, PlaylistSummary, QueuePlaylistSaved,
    RadioSeed, RemoteCommand, RemoteDevice,
};
use crate::app::devices;
use crate::app::settings::{BounceChoice, CrossfadeChoice, QualityChoice, StyleChoice};
use crate::app::state::LocalTab;
use iced::keyboard;
use iced::window;
use soundscape_core::friends::Friend;
use soundscape_core::native::{LocalScanResult, OfflineGroupKind, SleepSnapshot, Track};
use soundscape_core::today::Today;
use std::sync::Arc;
use url::Url;

pub(super) const SLEEP_CHOICES: [SleepChoice; 6] = [
    SleepChoice::Off,
    SleepChoice::AfterSong,
    SleepChoice::Minutes(15),
    SleepChoice::Minutes(30),
    SleepChoice::Minutes(45),
    SleepChoice::Minutes(60),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepChoice {
    Off,
    AfterSong,
    Minutes(u32),
}

impl SleepChoice {
    pub fn from_snapshot(sleep: Option<&SleepSnapshot>) -> Self {
        match sleep {
            Some(SleepSnapshot::AfterSong) => Self::AfterSong,
            Some(SleepSnapshot::Remaining(secs)) => {
                let mins = (secs / 60.0).ceil().max(1.0) as u32;
                if mins <= 15 {
                    Self::Minutes(15)
                } else if mins <= 30 {
                    Self::Minutes(30)
                } else if mins <= 45 {
                    Self::Minutes(45)
                } else {
                    Self::Minutes(60)
                }
            }
            None => Self::Off,
        }
    }
}

impl std::fmt::Display for SleepChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Off => f.write_str("Off"),
            Self::AfterSong => f.write_str("End of song"),
            Self::Minutes(m) => write!(f, "{m} min"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Screen {
    Library(String),
    Artist {
        name: String,
    },
    Album {
        artist: String,
        title: String,
    },
    Song {
        track_id: String,
        title: String,
        artist: String,
    },
    Theater,
    Queue,
    LocalFiles,
    Offline,
    Devices,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinderAction {
    Open,
    Play,
    PlayNext,
    QueueAdd,
}

#[derive(Debug, Clone, Default)]
pub struct ArtistAlbumCard {
    pub node: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ArtistDetail {
    pub artist_id: Option<String>,
    pub name: String,
    pub cover: Option<String>,
    pub plays: Option<u64>,
    pub listeners: Option<u64>,
    pub songs: Arc<[Track]>,
    pub albums: Vec<ArtistAlbumCard>,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AlbumDetail {
    pub artist: String,
    pub title: String,
    pub cover: Option<String>,
    pub plays: Option<u64>,
    pub tracks: Arc<[Track]>,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SongDetail {
    pub track: Track,
    pub plays: Option<u64>,
    pub listeners: Option<u64>,
    pub related: Arc<[Track]>,
    pub lyrics: LyricsState,
    pub loading: bool,
    pub error: Option<ApiError>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    LyricScrollFrame(std::time::Instant),
    LyricsUserScrolled,
    LyricsScrolled {
        relative_y: f32,
        viewport_height: f32,
        content_height: f32,
    },
    KeyEvent(keyboard::Event, bool),
    WindowResized(f32, f32),
    ScaleFactorChanged(f32),
    CloseRequested(window::Id),
    SwitchScreen(Screen),
    ToggleScreen(Screen),
    NavBack,
    NavForward,
    NavHome,
    SetupServerChanged(String),
    SetupTokenChanged(String),
    ConnectSubmitted,
    ConnectionValidated(Result<(Url, String, String), String>),
    KeyringSaved(Result<(), String>),
    LateLogin(Result<Option<String>, String>),
    RetryKeyring,
    FlushConfigSave,
    SignInAgain,
    OpenConnectPage,
    OpenFinder,
    CloseFinder,
    ToggleFinder,
    FinderRowAction {
        index: usize,
        action: FinderAction,
    },
    FinderInputChanged(String),
    FinderSearchRun(String),
    FinderLoaded(String, Result<FinderResponse, ApiError>),
    FinderLibraryLoaded(String, Result<LibraryPage, ApiError>),
    FinderAlbumActionLoaded {
        action: FinderAction,
        tracks: Result<Arc<[Track]>, ApiError>,
        request: u64,
    },
    OpenArtist {
        name: String,
        cover: Option<String>,
    },
    ArtistDetailLoaded(String, Box<Result<ArtistDetail, ApiError>>),
    OpenAlbum {
        artist: String,
        title: String,
        cover: Option<String>,
    },
    AlbumDetailLoaded(String, String, Box<Result<AlbumDetail, ApiError>>),
    OpenSong(Track),
    SongDetailLoaded(String, Box<SongDetail>),
    LoadNode(String),
    LibraryLoaded(String, u64, Result<LibraryPage, ApiError>),
    SidebarLibrariesLoaded(Result<LibraryPage, ApiError>),
    SidebarPlaylistsLoaded(Result<LibraryPage, ApiError>),
    PlaylistNewNameChanged(String),
    CreatePlaylist,
    PlaylistCreated {
        name: String,
        result: Result<Option<String>, ApiError>,
    },
    OpenPlaylistPicker(Track),
    ClosePlaylistPicker,
    PlaylistPickerLoaded(Result<Vec<PlaylistSummary>, ApiError>),
    PlaylistPickerNewNameChanged(String),
    AddTrackToPlaylist {
        playlist_id: String,
        playlist_name: String,
    },
    CreatePlaylistWithTrack,
    PlaylistTrackAdded {
        playlist_name: String,
        result: Result<Option<String>, ApiError>,
    },
    TogglePlaylistAddSongs,
    PlaylistAddQueryChanged(String),
    PlaylistAddSearchLoaded {
        generation: u64,
        result: Result<LibraryPage, ApiError>,
    },
    AddSongDirectToPlaylist {
        playlist_id: String,
        playlist_name: String,
        track: Track,
    },
    RemoveTrackFromPlaylist {
        playlist_id: String,
        song_index: usize,
        song_id: Option<String>,
    },
    PlaylistTrackRemoved(Result<(), ApiError>),
    DismissPlaylistNotice,
    CoverLoaded(String, Option<(u32, u32, Vec<u8>)>),
    PlayTracks(Arc<[Track]>, usize),
    PlayShuffled(Arc<[Track]>),
    EnqueueTrack(Track, bool),
    EnqueueTracks(Arc<[Track]>, bool),
    ClearQueue,
    PlayFolderNode(String),
    FolderPlayLoaded(String, Result<LibraryPage, ApiError>, u64),
    TogglePlayPause,
    NextTrack,
    PreviousTrack,
    SeekTo(f64),
    ToggleShuffle,
    CycleRepeat,
    VolumeChanged(f64),
    ToggleMute,
    WaveformLoaded(u64, String, String, Result<Option<Vec<u8>>, ()>),
    ToggleWaveform(bool),
    LyricsLoaded(u64, String, LyricsState),
    LovedLoaded(String, Option<bool>),
    ToggleLove,
    LoveSaved(String, bool, Result<bool, ApiError>),
    ToggleFullscreen,
    ToggleMiniMode,
    ToggleTheaterLyrics,
    ToggleLyricsPanel,
    RefreshDevices,
    DevicesLoaded(Result<Vec<RemoteDevice>, ApiError>),
    DevicePollTick,
    DeviceStreamEvent(devices::DeviceStreamEvent),
    ReportDeviceDue(u64),
    RemoteCommandsReceived {
        commands: Vec<RemoteCommand>,
        report_if_empty: bool,
    },
    SendRemoteCommand(String, serde_json::Value),
    TransferToDevice(String),
    PullFromDevice(String),
    RemoteCommandDone(Result<(), ApiError>),
    TransferDone {
        was_playing: bool,
        result: Result<(), ApiError>,
    },
    DeviceReportDone(Result<(), ApiError>),
    QueueJump(usize),
    QueueMove(usize, usize),
    QueueRemove(usize),
    ToggleSaveQueuePlaylist,
    QueueSaveNameChanged(String),
    SaveQueuePlaylistSubmitted,
    QueuePlaylistSavedResult(Result<QueuePlaylistSaved, ApiError>),
    StartRadio(RadioSeed),
    StopRadio,
    RadioStarted {
        generation: u64,
        seed: RadioSeed,
        result: Result<Vec<Track>, ApiError>,
    },
    RadioRefilled {
        generation: u64,
        result: Result<Vec<Track>, ApiError>,
    },
    ToggleLevelling(bool),
    ToggleAutoplay(bool),
    CrossfadePicked(CrossfadeChoice),
    StreamQualityPicked(QualityChoice),
    DownloadQualityPicked(QualityChoice),
    ToggleEqualizer(bool),
    EqBandChanged(usize, f64),
    EqPresetPicked(String),
    EqPresetNameChanged(String),
    SaveEqPreset,
    DeleteEqPreset(String),
    ResetEq,
    ToggleVisualizer(bool),
    VisualizerStylePicked(StyleChoice),
    VisualizerBouncePicked(BounceChoice),
    VisualizerBarsPicked(usize),
    ToggleTheme(bool),
    SleepPicked(SleepChoice),
    AccentPicked(u32),
    ToggleAccentFromCover(bool),
    ToggleAccentTheme(bool),
    ToggleKeepRunning(bool),
    ToggleAutostart(bool),
    AutostartApplied(Result<bool, String>),
    ToggleScrobbling(bool),
    ToggleExternalPlayer(String, bool),
    RetryScrobbleQueue,
    ToggleDiscord(bool),
    DiscordAppIdChanged(String),
    SocialPollTick,
    TodayLoaded(Option<Today>),
    FriendsLoaded(Vec<Friend>),
    PlayFriend(Friend),
    CheckForUpdates,
    UpdateChecked(soundscape_core::updates::NativeUpdateCheck),
    OpenUpdateDownload(String),
    LocalDirInputChanged(String),
    AddLocalDirSubmitted,
    PickLocalDir,
    LocalDirPicked(Result<Option<String>, String>),
    RemoveLocalDir(String),
    RescanLocalFiles,
    LocalFilesScanned(LocalScanResult),
    LocalTabChanged(LocalTab),
    LocalFilterChanged(String),
    OpenLocalAlbum(String, String),
    OpenLocalFolder(String),
    LocalBackToList,
    LibraryScrolled(f32, f32),
    QueueScrolled(f32, f32),
    LocalScrolled(f32, f32),
    StartOfflineDownload {
        group_key: String,
        kind: OfflineGroupKind,
        title: String,
        subtitle: Option<String>,
        cover: Option<String>,
        tracks: Arc<[Track]>,
    },
    OfflineTrackDownloaded {
        group_key: String,
        track: Box<Track>,
        result: Result<(String, u64), String>,
    },
    CancelOfflineDownload,
    RemoveOfflineGroup(String),
    RemoveAllOffline,
    Disconnect,
}
