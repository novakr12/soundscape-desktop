mod chrome;
mod connection;
mod cover_requests;
mod detail;
mod devices;
mod finder;
mod format;
mod keys;
mod library;
mod local;
mod lyrics;
mod mini;
mod playback;
mod player_bar;
mod playlists;
mod queue;
mod radio;
mod settings;
mod state;
mod theater;
mod update;

use chrome::brand_logo;
use devices::{generate_device_id, is_valid_device_id};
use format::push_history;
use settings::{BounceChoice, CrossfadeChoice, StyleChoice, saved_crossfade, saved_visualizer};
use state::{
    AccentTransition, DeviceSyncState, FinderState, LocalLibraryState, LocalTab, LyricScrollGlide,
    LyricsViewState, NavState, PlaybackPrefs, PlaylistUiState, RadioState, SetupState, SocialState,
    TrackExtras, WindowState,
};

use crate::api::{
    self, ApiError, FinderResponse, LibraryPage, LyricsState, PlaylistSummary, RadioSeed,
    RemoteCommand, RemoteDevice,
};
use crate::covers::CoverCache;
use crate::desktop::{DesktopBridge, ExternalScrobbleStatus};
use crate::theme::{self, DEFAULT_ACCENT};
use crate::virtual_list::ListScroll;
use iced::keyboard;
use iced::time::{self, Duration};
use iced::widget::{Column, button, column, container, image, row, space, stack, text};
use iced::{Alignment, Element, Fill, Subscription, Task, Theme, window};
use soundscape_core::autostart;
use soundscape_core::config::Config;
use soundscape_core::friends::{self, Friend};
use soundscape_core::host::async_runtime;
use soundscape_core::keyring;
use soundscape_core::native::{
    Equalizer, Handover, LocalScanResult, Player, SleepSnapshot, Snapshot, Track,
};
use soundscape_core::native_link;
use soundscape_core::server;
use soundscape_core::today::{self, Today};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use url::Url;

pub(super) const SHUFFLE_NODE: &str = "shuffle";
pub(super) const NATIVE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub(super) const FULL_MIN_SIZE: iced::Size = iced::Size::new(760.0, 520.0);
pub(super) const MINI_MIN_SIZE: iced::Size = iced::Size::new(300.0, 148.0);
pub(super) const MINI_DEFAULT_SIZE: iced::Size = iced::Size::new(360.0, 178.0);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum UpdateCheckState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        url: String,
    },
    Error(String),
}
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

#[derive(Debug, Clone, PartialEq, Eq)]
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
    pub songs: Vec<Track>,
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
    pub tracks: Vec<Track>,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SongDetail {
    pub track: Track,
    pub plays: Option<u64>,
    pub listeners: Option<u64>,
    pub related: Vec<Track>,
    pub lyrics: LyricsState,
    pub loading: bool,
    pub error: Option<String>,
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
    SongDetailLoaded(String, Box<Result<SongDetail, ApiError>>),
    LoadNode(String),
    LibraryLoaded(String, Result<LibraryPage, ApiError>),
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
    FolderPlayLoaded(String, Result<LibraryPage, ApiError>),
    TogglePlayPause,
    NextTrack,
    PreviousTrack,
    SeekTo(f64),
    ToggleShuffle,
    CycleRepeat,
    VolumeChanged(f64),
    ToggleMute,
    WaveformLoaded(u64, String, String, Option<Vec<u8>>),
    ToggleWaveform(bool),
    LyricsLoaded(u64, String, LyricsState),
    LovedLoaded(String, Option<bool>),
    ToggleLove,
    LoveSaved(String, Result<bool, ApiError>),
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
    DeviceReportDone(Result<(), ApiError>),
    QueueJump(usize),
    QueueMove(usize, usize),
    QueueRemove(usize),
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
    ToggleEqualizer(bool),
    EqBandChanged(usize, f64),
    ResetEq,
    ToggleVisualizer(bool),
    VisualizerStylePicked(StyleChoice),
    VisualizerBouncePicked(BounceChoice),
    VisualizerBarsPicked(usize),
    ToggleTheme(bool),
    SleepPicked(SleepChoice),
    AccentPicked(u32),
    ToggleAccentFromCover(bool),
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
    Disconnect,
}

pub struct App {
    dir: PathBuf,
    config: Config,
    in_keyring: bool,
    server: Option<Url>,
    token: Option<String>,
    setup: SetupState,
    nav: NavState,
    finder: FinderState,
    playlists: PlaylistUiState,
    covers: CoverCache,
    cover_queue: VecDeque<String>,
    player: Option<Player>,
    snapshot: Option<Snapshot>,
    queue_tracks: Vec<Track>,
    queue_position: usize,
    queue_version: u64,
    queue_scroll: ListScroll,
    radio: RadioState,
    local: LocalLibraryState,
    extras: TrackExtras,
    lyrics: LyricsViewState,
    playback: PlaybackPrefs,
    window: WindowState,
    status_error: Option<String>,
    signed_out: bool,
    save_counter: u32,
    devices: DeviceSyncState,
    discord_app_id_input: String,
    social: SocialState,
    accent: AccentTransition,
    brand_logo: Option<image::Handle>,
    scrobble_status: ExternalScrobbleStatus,
    autostart_error: Option<String>,
    update_check: UpdateCheckState,
    desktop: DesktopBridge,
}

impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let dir = soundscape_core::config_dir()
            .unwrap_or_else(|| std::env::temp_dir().join(soundscape_core::IDENTIFIER));
        let (mut config, in_keyring) =
            async_runtime::block_on(keyring::settle(&dir, Config::load(&dir)));

        let device_id = match config.device_id.clone().filter(|id| is_valid_device_id(id)) {
            Some(id) => id,
            None => {
                let id = generate_device_id();
                config.device_id = Some(id.clone());
                keyring::save(&config, &dir, in_keyring);
                id
            }
        };
        let device_name: String = format!("{} (Native)", server::device_name())
            .chars()
            .take(60)
            .collect();

        let (saved_w, saved_h) = config.window_size.unwrap_or((1100, 720));
        let window_width = saved_w.clamp(760, 3840) as f32;
        let window_height = saved_h.clamp(520, 2160) as f32;

        let server = config.server.as_deref().and_then(|s| Url::parse(s).ok());
        let token = config.token.clone().filter(|t| !t.is_empty());
        let volume = config.volume.map_or(0.8, |v| f64::from(v.min(100)) / 100.0);
        let equalizer = config
            .equalizer
            .map(Equalizer::from_saved)
            .unwrap_or_default();
        let dark = soundscape_core::theme::chosen_dark(config.theme.as_deref()).unwrap_or(true);
        let start_hidden = std::env::args().any(|arg| arg == autostart::BACKGROUND_FLAG);
        let discord_app_id_input = config.discord_app_id.clone().unwrap_or_default();
        let desktop = DesktopBridge::start(
            dir.clone(),
            config.icon_accent,
            config.discord,
            config.discord_app_id.clone(),
            config.scrobbling,
            config.players.clone(),
            config.fixes.clone(),
        );
        let initial_accent_hex = config.icon_accent.unwrap_or(DEFAULT_ACCENT);
        let brand_logo = brand_logo(config.icon_accent, 1.0);

        let mut app = Self {
            dir: dir.clone(),
            setup: SetupState {
                server: config.server.clone().unwrap_or_default(),
                token: String::new(),
                error: None,
                connecting: false,
            },
            nav: NavState {
                screen: Screen::Library("albums:added".into()),
                back: Vec::new(),
                forward: Vec::new(),
                current_node: "albums:added".into(),
                play_shuffle_when_loaded: false,
                page: None,
                page_songs: Arc::from([]),
                library_scroll: ListScroll::default(),
                sidebar_libraries: Vec::new(),
                sidebar_playlists: Vec::new(),
                page_loading: false,
                page_error: None,
                artist_detail: None,
                album_detail: None,
                song_detail: None,
            },
            finder: FinderState {
                query: String::new(),
                loading: false,
                error: None,
                results: FinderResponse::default(),
                library: Vec::new(),
                items: Vec::new(),
                open: false,
                active: 0,
                debounce_task: None,
                search_task: None,
            },
            playlists: PlaylistUiState::default(),
            covers: CoverCache::default(),
            cover_queue: VecDeque::new(),
            player: None,
            snapshot: None,
            queue_tracks: Vec::new(),
            queue_position: 0,
            queue_version: 0,
            queue_scroll: ListScroll::default(),
            radio: RadioState::default(),
            local: LocalLibraryState::default(),
            extras: TrackExtras::default(),
            lyrics: LyricsViewState {
                generation: 0,
                track_id: None,
                state: LyricsState::Idle,
                active_idx: None,
                prev_idx: None,
                focus_started: None,
                focus_t: 1.0,
                scroll_current: 0.0,
                scroll_glide: LyricScrollGlide::default(),
                user_scroll_until: None,
                pending_snap: false,
                needs_measured_snap: false,
                viewport_height: None,
                content_height: None,
                panel_open: false,
                theater_shown: true,
            },
            playback: PlaybackPrefs {
                volume,
                muted: config.muted,
                levelling: config.levelling,
                crossfade: saved_crossfade(config.crossfade),
                visualizer: saved_visualizer(&config),
                equalizer,
            },
            window: WindowState {
                width: window_width,
                height: window_height,
                size_dirty: false,
                hidden_to_tray: start_hidden,
                id: None,
                fullscreen: false,
                mini: false,
                restore_size: None,
                scale_factor: 1.0,
                dark,
            },
            status_error: None,
            signed_out: false,
            save_counter: 0,
            devices: DeviceSyncState {
                id: device_id,
                name: device_name,
                list: Vec::new(),
                loading: false,
                error: None,
                sync_ticks: 0,
                report_gen: 0,
                last_report_key: None,
            },
            discord_app_id_input,
            social: SocialState {
                today: None,
                friends: Vec::new(),
                sync_ticks: 0,
            },
            accent: AccentTransition::new(theme::rgb(initial_accent_hex), initial_accent_hex),
            brand_logo,
            scrobble_status: ExternalScrobbleStatus::default(),
            autostart_error: None,
            update_check: UpdateCheckState::Idle,
            desktop,
            in_keyring,
            server: server.clone(),
            token: token.clone(),
            config,
        };

        let mut tasks = Vec::new();
        if let (Some(server_url), Some(tok)) = (server, token) {
            app.nav.page_loading = true;
            let boot_server = server_url.clone();
            let boot_token = tok.clone();
            tasks.push(Task::perform(
                async move { api::fetch_library(&boot_server, &boot_token, "albums:added").await },
                |res| Message::LibraryLoaded("albums:added".into(), res),
            ));
            let pl_server = server_url.clone();
            let pl_token = tok.clone();
            tasks.push(Task::perform(
                async move { api::fetch_library(&pl_server, &pl_token, "playlists").await },
                Message::SidebarPlaylistsLoaded,
            ));
            let lib_server = server_url.clone();
            let lib_token = tok.clone();
            tasks.push(Task::perform(
                async move { api::fetch_library(&lib_server, &lib_token, "libraries").await },
                Message::SidebarLibrariesLoaded,
            ));
            let dev_server = server_url.clone();
            let dev_token = tok.clone();
            tasks.push(Task::perform(
                async move { api::fetch_devices(&dev_server, &dev_token).await },
                Message::DevicesLoaded,
            ));
            let today_server = server_url.clone();
            let today_token = tok.clone();
            tasks.push(Task::perform(
                async move { today::fetch(&today_server, &today_token).await.ok() },
                Message::TodayLoaded,
            ));
            let friends_server = server_url.clone();
            let friends_token = tok;
            tasks.push(Task::perform(
                async move {
                    friends::fetch(&friends_server, &friends_token)
                        .await
                        .unwrap_or_default()
                },
                Message::FriendsLoaded,
            ));
            if let Some(saved) = native_link::load_saved_queue(&dir, &server_url)
                && !saved.tracks.is_empty()
            {
                let handover = Handover {
                    tracks: saved.tracks.clone(),
                    position: saved.position,
                    time: saved.time,
                    playing: false,
                    volume: app.playback.volume,
                    muted: app.playback.muted,
                    levelling: app.playback.levelling,
                    repeat: saved.repeat,
                    crossfade: app.playback.crossfade,
                    shuffle: saved.shuffle,
                    restored: true,
                    unshuffled: saved.unshuffled,
                    visualizer: app.playback.visualizer,
                    equalizer: app.playback.equalizer,
                };
                if let Err(err) = app.start_player(handover) {
                    app.status_error = Some(err);
                } else {
                    tasks.extend(app.refresh_current_track_meta());
                }
            }
            tasks.push(app.send_device_report());
        }

        if !app.config.local_dirs.is_empty() {
            tasks.push(app.rescan_local_files());
        }

        if !start_hidden {
            tasks.push(app.open_window());
        }
        (app, Task::batch(tasks))
    }

    fn window_settings(&self) -> window::Settings {
        let (width, height) = self.config.window_size.unwrap_or((1100, 720));
        let (size, min_size, level) = if self.window.mini {
            (
                MINI_DEFAULT_SIZE,
                Some(MINI_MIN_SIZE),
                window::Level::AlwaysOnTop,
            )
        } else {
            (
                iced::Size::new(
                    width.clamp(760, 3840) as f32,
                    height.clamp(520, 2160) as f32,
                ),
                Some(FULL_MIN_SIZE),
                window::Level::Normal,
            )
        };
        window::Settings {
            size,
            min_size,
            level,
            icon: crate::app_icon(self.config.icon_accent),
            exit_on_close_request: false,
            #[cfg(target_os = "linux")]
            platform_specific: window::settings::PlatformSpecific {
                application_id: "io.github.novakr12.SoundscapeNative".into(),
                ..Default::default()
            },
            ..window::Settings::default()
        }
    }

    pub(super) fn open_window(&mut self) -> Task<Message> {
        let (id, opened) = window::open(self.window_settings());
        self.window.id = Some(id);
        self.window.hidden_to_tray = false;
        let fullscreen = self.window.fullscreen;
        opened.then(move |id| {
            let mut tasks = vec![
                window::scale_factor(id).map(Message::ScaleFactorChanged),
                window::gain_focus(id),
            ];
            if fullscreen {
                tasks.push(window::set_mode(id, window::Mode::Fullscreen));
            }
            Task::batch(tasks)
        })
    }

    pub fn title(&self, _window: window::Id) -> String {
        if let Some(snapshot) = &self.snapshot {
            format!(
                "{} — {} · Soundscape",
                snapshot.track.title, snapshot.track.artist
            )
        } else {
            "Soundscape".into()
        }
    }

    pub fn window_theme(&self, _window: window::Id) -> Theme {
        self.theme()
    }

    pub fn theme(&self) -> Theme {
        theme::soundscape_theme_color(self.window.dark, self.accent.current)
    }

    pub(super) fn accent_color(&self) -> iced::Color {
        self.accent.current
    }

    fn target_accent_color(&self) -> iced::Color {
        let fallback = theme::rgb(self.config.icon_accent.unwrap_or(DEFAULT_ACCENT));
        if !self.config.accent_from_cover {
            return fallback;
        }
        self.snapshot
            .as_ref()
            .and_then(|s| s.track.cover.as_deref())
            .and_then(|key| self.covers.tint(key))
            .map(|tint| crate::covers::resolve_tint_for_theme(tint, self.window.dark))
            .unwrap_or(fallback)
    }

    pub(super) fn sync_dynamic_accent(&mut self) {
        let target = self.target_accent_color();
        self.accent.set_target(target, std::time::Instant::now());
        let target_hex = theme::color_to_hex(target);
        if target_hex != self.accent.logo_hex {
            self.accent.logo_hex = target_hex;
            self.brand_logo = brand_logo(
                (target_hex != DEFAULT_ACCENT).then_some(target_hex),
                self.window.scale_factor,
            );
        }
    }

    pub(super) fn accent_animating(&self) -> bool {
        self.accent.is_animating()
    }

    pub(super) fn leave_screen(&mut self) -> Task<Message> {
        if !self.nav.back.is_empty() {
            return self.update(Message::NavBack);
        }
        self.navigate_to(Screen::Library(self.nav.current_node.clone()), true)
    }

    pub(super) fn toggle_screen(&mut self, target: Screen) -> Task<Message> {
        if self.nav.screen == target {
            self.leave_screen()
        } else {
            self.navigate_to(target, true)
        }
    }

    pub(super) fn navigate_to(&mut self, next: Screen, record: bool) -> Task<Message> {
        let was_theater = matches!(self.nav.screen, Screen::Theater);
        if record {
            push_history(
                &mut self.nav.back,
                &mut self.nav.forward,
                &mut self.nav.screen,
                next.clone(),
            );
        } else {
            self.nav.screen = next.clone();
        }
        let open_task = self.open_screen(next);
        if was_theater && !matches!(self.nav.screen, Screen::Theater) && self.lyrics.panel_open {
            self.lyrics.viewport_height = None;
            self.lyrics.content_height = None;
            self.lyrics.user_scroll_until = None;
            return Task::batch([
                open_task,
                self.sync_lyrics_focus(std::time::Instant::now(), true),
            ]);
        }
        open_task
    }

    pub(super) fn open_screen(&mut self, screen: Screen) -> Task<Message> {
        self.finder.open = false;
        match screen {
            Screen::Library(node) if self.shows_loaded_library(&node) => Task::none(),
            Screen::Library(node) => self.fetch_node(node),
            Screen::LocalFiles => {
                if !self.local.scanned && !self.local.scanning && !self.config.local_dirs.is_empty()
                {
                    self.rescan_local_files()
                } else {
                    self.fetch_missing_local_covers()
                }
            }
            Screen::Queue => self.fetch_missing_queue_covers(),
            Screen::Devices => self.update(Message::RefreshDevices),
            Screen::Artist { name } => {
                if self
                    .nav
                    .artist_detail
                    .as_ref()
                    .is_some_and(|d| d.name.eq_ignore_ascii_case(&name))
                {
                    self.fetch_missing_detail_covers()
                } else {
                    self.load_artist_detail(name, None)
                }
            }
            Screen::Album { artist, title } => {
                if self.nav.album_detail.as_ref().is_some_and(|d| {
                    d.artist.eq_ignore_ascii_case(&artist) && d.title.eq_ignore_ascii_case(&title)
                }) {
                    self.fetch_missing_detail_covers()
                } else {
                    self.load_album_detail(artist, title, None)
                }
            }
            Screen::Song {
                track_id,
                title,
                artist,
            } => {
                if self
                    .nav
                    .song_detail
                    .as_ref()
                    .is_some_and(|d| d.track.track_id == track_id)
                {
                    self.fetch_missing_detail_covers()
                } else {
                    let stub = Track {
                        track_id,
                        song_id: None,
                        title,
                        artist,
                        album: None,
                        album_id: None,
                        cover: None,
                        gain: None,
                        duration: None,
                        local_path: None,
                    };
                    self.load_song_detail(stub)
                }
            }
            Screen::Theater => {
                self.lyrics.viewport_height = None;
                self.lyrics.content_height = None;
                self.lyrics.user_scroll_until = None;
                self.sync_lyrics_focus(std::time::Instant::now(), true)
            }
            _ => Task::none(),
        }
    }

    fn shows_loaded_library(&self, node: &str) -> bool {
        self.nav.current_node == node
            && !self.nav.play_shuffle_when_loaded
            && !self.nav.page_loading
            && self.nav.page_error.is_none()
            && self.nav.page.is_some()
    }

    fn fetch_node(&mut self, node: String) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        if self.nav.current_node != node {
            self.playlists.add_open = false;
            self.playlists.add_query.clear();
            self.playlists.add_results.clear();
            self.playlists.add_loading = false;
        }
        self.cover_queue.clear();
        self.nav.library_scroll.reset();
        self.nav.page_songs = Arc::from([]);
        self.nav.current_node = node.clone();
        self.nav.screen = Screen::Library(node.clone());
        self.nav.page_loading = true;
        self.nav.page_error = None;
        let wanted = node.clone();
        Task::perform(
            async move { api::fetch_library(&server_url, &tok, &wanted).await },
            move |res| Message::LibraryLoaded(node.clone(), res),
        )
    }

    pub(super) fn fetch_sidebar_playlists(&self) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        Task::perform(
            async move { api::fetch_library(&server_url, &tok, "playlists").await },
            Message::SidebarPlaylistsLoaded,
        )
    }

    pub(super) fn finder_input_id() -> iced::widget::Id {
        iced::widget::Id::new("finder-input")
    }

    pub(super) fn finder_scroll_id() -> iced::widget::Id {
        iced::widget::Id::new("finder-scroll")
    }

    pub(super) fn lyrics_on_screen(&self) -> bool {
        if self.window.mini {
            return false;
        }
        match self.nav.screen {
            Screen::Theater => self.lyrics.theater_shown,
            _ => self.lyrics.panel_open,
        }
    }

    pub(super) fn lyrics_scroll_id() -> iced::widget::Id {
        iced::widget::Id::new("lyrics-scroll")
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            time::every(Duration::from_millis(250)).map(|_| Message::Tick),
            window::resize_events()
                .map(|(_, size)| Message::WindowResized(size.width, size.height)),
            window::close_requests().map(Message::CloseRequested),
            iced::event::listen_with(|event, status, _| match event {
                iced::Event::Window(window::Event::Rescaled(scale)) => {
                    Some(Message::ScaleFactorChanged(scale))
                }
                iced::Event::Keyboard(key_event) => {
                    let captured = status == iced::event::Status::Captured;
                    Self::should_forward_key(&key_event, captured)
                        .then_some(Message::KeyEvent(key_event, captured))
                }
                _ => None,
            }),
        ];
        if !self.window.hidden_to_tray && (self.lyrics_animating() || self.accent_animating()) {
            subs.push(window::frames().map(Message::LyricScrollFrame));
        }
        if let (Some(server), Some(token)) = (&self.server, &self.token)
            && !self.signed_out
        {
            subs.push(devices::device_command_subscription(
                devices::DeviceStreamKey {
                    server: server.as_str().to_string(),
                    token: token.clone(),
                    id: self.devices.id.clone(),
                },
            ));
        }
        Subscription::batch(subs)
    }

    pub fn view(&self, _window: window::Id) -> Element<'_, Message> {
        if self.server.is_none() || self.token.is_none() {
            return self.view_setup();
        }
        if self.window.mini {
            return self.view_mini();
        }

        let base: Element<'_, Message> = if self.nav.screen == Screen::Theater {
            self.view_theater()
        } else {
            let player_rule = container(space().height(1))
                .width(Fill)
                .style(theme::hairline);

            let top_rule = container(space().height(1))
                .width(Fill)
                .style(theme::hairline);
            let side_rule = container(space().width(1))
                .height(Fill)
                .style(theme::hairline);
            let workspace = column![
                self.view_app_nav(),
                top_rule,
                self.view_main_with_lyrics(),
                player_rule,
                self.view_player_bar(),
            ]
            .width(Fill)
            .height(Fill);

            row![self.view_sidebar(), side_rule, workspace]
                .height(Fill)
                .into()
        };

        if self.finder.open {
            stack![base, self.view_finder_modal()]
                .width(Fill)
                .height(Fill)
                .into()
        } else if self.playlists.picker_track.is_some() {
            stack![base, self.view_playlist_picker_modal()]
                .width(Fill)
                .height(Fill)
                .into()
        } else {
            base
        }
    }

    pub(super) fn view_main(&self) -> Element<'_, Message> {
        let mut content = Column::new().spacing(14);
        if let Some(error) = &self.status_error {
            let mut banner = row![text(error).size(13).color(self.theme().palette().danger)]
                .spacing(10)
                .align_y(Alignment::Center);
            if self.signed_out {
                banner = banner.push(
                    button(text("Sign in again").size(12))
                        .padding([6, 12])
                        .on_press(Message::SignInAgain),
                );
            }
            content = content.push(banner);
        }
        if let Some(notice) = &self.playlists.notice {
            let muted = theme::muted_color(&self.theme());
            content = content.push(
                container(
                    row![
                        text(notice).size(13).width(Fill),
                        button(text("✕").size(12).color(muted))
                            .style(theme::ghost_button)
                            .padding([2, 6])
                            .on_press(Message::DismissPlaylistNotice),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .padding([6, 12])
                .style(theme::card),
            );
        }

        let inner: Element<'_, Message> = match &self.nav.screen {
            Screen::Library(_) => self.view_library(),
            Screen::Artist { .. } => self.view_artist_detail(),
            Screen::Album { .. } => self.view_album_detail(),
            Screen::Song { .. } => self.view_song_detail(),
            Screen::Theater => self.view_theater(),
            Screen::Queue => self.view_queue(),
            Screen::LocalFiles => self.view_local_files(),
            Screen::Devices => self.view_devices(),
            Screen::Settings => self.view_settings(),
        };

        content = content.push(inner);

        container(content)
            .width(Fill)
            .height(Fill)
            .padding(20)
            .into()
    }
}
