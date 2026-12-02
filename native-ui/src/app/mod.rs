mod chrome;
mod connection;
mod cover_requests;
mod detail;
mod devices;
mod finder;
mod format;
mod keys;
mod library;
mod lyrics;
mod playback;
mod player_bar;
mod queue;
mod settings;
mod theater;
mod update;

use chrome::*;
use devices::*;
use finder::*;
use format::*;
use lyrics::*;
use settings::*;

use crate::api::{
    self, ApiError, FinderResponse, HandedTrack, LibraryItem, LibraryPage, LyricsState,
    RemoteCommand, RemoteDevice,
};
use crate::canvas::{TheaterBackdropCanvas, VisualizerCanvas, WaveformCanvas};
use crate::covers::{self, CoverCache};
use crate::desktop::{DesktopAction, DesktopBridge, ExternalScrobbleStatus};
use crate::icons::{self, Icon};
use crate::one_line::one_line;
use crate::smooth_scroll::smooth_scroll;
use crate::theme::{self, DEFAULT_ACCENT};
use iced::keyboard::{self, key};
use iced::time::{self, Duration};
use iced::widget::{
    Column, Row, button, canvas, column, container, image, opaque, operation, pick_list, row,
    scrollable, slider, space, stack, text, text_input, toggler,
};
use iced::{
    Alignment, Color, ContentFit, Element, Fill, Length::FillPortion, Padding, Subscription, Task,
    Theme, window,
};
use soundscape_core::autostart;
use soundscape_core::config::Config;
use soundscape_core::friends::{self, Friend};
use soundscape_core::host::async_runtime;
use soundscape_core::keyring;
use soundscape_core::media::Preview;
use soundscape_core::native::{
    self, Bounce, Command, EQ_BAND_COUNT, EQ_MAX_DB, EQ_MIN_DB, Equalizer, Handover, Player,
    SleepRequest, SleepSnapshot, Snapshot, Style as VisualizerStyle, Track, Visualizer,
};
use soundscape_core::native_link;
use soundscape_core::scrobble;
use soundscape_core::server;
use soundscape_core::submit::{self, Listen};
use soundscape_core::today::{self, Today};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const SHUFFLE_NODE: &str = "shuffle";
const SLEEP_CHOICES: [SleepChoice; 6] = [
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

#[derive(Debug, Clone)]
pub enum FinderEntryKind {
    Page {
        target: Screen,
        icon: Icon,
    },
    Song(Track),
    Artist {
        name: String,
        cover: Option<String>,
    },
    Album {
        artist: String,
        title: String,
        cover: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct FinderEntry {
    pub title: String,
    pub detail: String,
    pub kind_label: &'static str,
    pub cover: Option<String>,
    pub kind: FinderEntryKind,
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
    KeyEvent(keyboard::Event),
    WindowResized(f32, f32),
    ScaleFactorChanged(f32),
    CloseRequested(window::Id),
    SwitchScreen(Screen),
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
    FinderLoaded(String, Result<(FinderResponse, LibraryPage), ApiError>),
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
    SidebarPlaylistsLoaded(Result<LibraryPage, ApiError>),
    CoverLoaded(String, Option<(u32, u32, Vec<u8>)>),
    PlayTracks(Arc<[Track]>, usize),
    PlayShuffled(Arc<[Track]>),
    EnqueueTrack(Track, bool),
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
    WaveformLoaded(String, Option<Vec<u8>>),
    LyricsLoaded(String, LyricsState),
    LovedLoaded(String, Option<bool>),
    ToggleLove,
    LoveSaved(String, Result<bool, ApiError>),
    ToggleFullscreen,
    ToggleTheaterLyrics,
    ToggleLyricsPanel,
    RefreshDevices,
    DevicesLoaded(Result<Vec<RemoteDevice>, ApiError>),
    DevicePollTick,
    RemoteCommandsReceived(Vec<RemoteCommand>),
    SendRemoteCommand(String, serde_json::Value),
    TransferToDevice(String),
    PullFromDevice(String),
    RemoteCommandDone(Result<(), ApiError>),
    DeviceReportDone(Result<(), ApiError>),
    QueueJump(usize),
    QueueMove(usize, usize),
    QueueRemove(usize),
    ToggleLevelling(bool),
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
    Disconnect,
}

pub struct App {
    dir: PathBuf,
    config: Config,
    in_keyring: bool,
    server: Option<Url>,
    token: Option<String>,
    setup_server: String,
    setup_token: String,
    setup_error: Option<String>,
    connecting: bool,
    screen: Screen,
    nav_back: Vec<Screen>,
    nav_forward: Vec<Screen>,
    current_node: String,
    play_shuffle_when_loaded: bool,
    page: Option<LibraryPage>,
    sidebar_playlists: Vec<(String, String)>,
    page_loading: bool,
    page_error: Option<String>,
    finder_query: String,
    finder_loading: bool,
    finder_error: Option<String>,
    finder_results: FinderResponse,
    finder_library: Vec<Track>,
    finder_open: bool,
    finder_active: usize,
    artist_detail: Option<ArtistDetail>,
    album_detail: Option<AlbumDetail>,
    song_detail: Option<SongDetail>,
    covers: CoverCache,
    cover_queue: VecDeque<String>,
    player: Option<Player>,
    snapshot: Option<Snapshot>,
    queue_tracks: Vec<Track>,
    last_lyric_frame: Option<std::time::Instant>,
    waveform_track_id: Option<String>,
    waveform_peaks: Option<Vec<u8>>,
    lyrics_track_id: Option<String>,
    lyrics: LyricsState,
    last_lyric_idx: Option<usize>,
    lyrics_scroll_current: f32,
    lyrics_scroll_target: f32,
    loved_track_id: Option<String>,
    loved: bool,
    volume: f64,
    muted: bool,
    levelling: bool,
    crossfade: f64,
    visualizer: Visualizer,
    equalizer: Equalizer,
    dark: bool,
    window_width: f32,
    window_height: f32,
    window_size_dirty: bool,
    hidden_to_tray: bool,
    window: Option<window::Id>,
    fullscreen: bool,
    theater_show_lyrics: bool,
    lyrics_panel_open: bool,
    status_error: Option<String>,
    signed_out: bool,
    save_counter: u32,
    device_id: String,
    device_name: String,
    devices: Vec<RemoteDevice>,
    devices_loading: bool,
    devices_error: Option<String>,
    device_sync_ticks: u32,
    discord_app_id_input: String,
    today: Option<Today>,
    friends: Vec<Friend>,
    social_sync_ticks: u32,
    brand_logo: Option<image::Handle>,
    scale_factor: f32,
    scrobble_status: ExternalScrobbleStatus,
    autostart_error: Option<String>,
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
        let brand_logo = brand_logo(config.icon_accent, 1.0);

        let mut app = Self {
            dir: dir.clone(),
            setup_server: config.server.clone().unwrap_or_default(),
            setup_token: String::new(),
            setup_error: None,
            connecting: false,
            screen: Screen::Library("albums:added".into()),
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            current_node: "albums:added".into(),
            play_shuffle_when_loaded: false,
            page: None,
            sidebar_playlists: Vec::new(),
            page_loading: false,
            page_error: None,
            finder_query: String::new(),
            finder_loading: false,
            finder_error: None,
            finder_results: FinderResponse::default(),
            finder_library: Vec::new(),
            finder_open: false,
            finder_active: 0,
            artist_detail: None,
            album_detail: None,
            song_detail: None,
            covers: CoverCache::default(),
            cover_queue: VecDeque::new(),
            player: None,
            snapshot: None,
            queue_tracks: Vec::new(),
            last_lyric_frame: None,
            waveform_track_id: None,
            waveform_peaks: None,
            lyrics_track_id: None,
            lyrics: LyricsState::Idle,
            last_lyric_idx: None,
            lyrics_scroll_current: 0.0,
            lyrics_scroll_target: 0.0,
            loved_track_id: None,
            loved: false,
            volume,
            muted: false,
            levelling: config.levelling,
            crossfade: saved_crossfade(config.crossfade),
            visualizer: Visualizer::new(
                config.visualizer,
                VisualizerStyle::Bars,
                Bounce::Lively,
                8,
            ),
            equalizer,
            dark,
            window_width,
            window_height,
            window_size_dirty: false,
            hidden_to_tray: start_hidden,
            window: None,
            fullscreen: false,
            theater_show_lyrics: true,
            lyrics_panel_open: false,
            status_error: None,
            signed_out: false,
            save_counter: 0,
            device_id,
            device_name,
            devices: Vec::new(),
            devices_loading: false,
            devices_error: None,
            device_sync_ticks: 0,
            discord_app_id_input,
            today: None,
            friends: Vec::new(),
            social_sync_ticks: 0,
            brand_logo,
            scale_factor: 1.0,
            scrobble_status: ExternalScrobbleStatus::default(),
            autostart_error: None,
            desktop,
            in_keyring,
            server: server.clone(),
            token: token.clone(),
            config,
        };

        let mut tasks = Vec::new();
        if let (Some(server_url), Some(tok)) = (server, token) {
            app.page_loading = true;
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
                    volume: app.volume,
                    muted: false,
                    levelling: app.levelling,
                    repeat: saved.repeat,
                    crossfade: app.crossfade,
                    shuffle: saved.shuffle,
                    restored: true,
                    unshuffled: saved.unshuffled,
                    visualizer: app.visualizer,
                    equalizer: app.equalizer,
                };
                if let Err(err) = app.start_player(handover) {
                    app.status_error = Some(err);
                } else {
                    tasks.extend(app.refresh_current_track_meta());
                }
            }
        }

        if !start_hidden {
            tasks.push(app.open_window());
        }
        (app, Task::batch(tasks))
    }

    fn window_settings(&self) -> window::Settings {
        let (width, height) = self.config.window_size.unwrap_or((1100, 720));
        window::Settings {
            size: iced::Size::new(
                width.clamp(760, 3840) as f32,
                height.clamp(520, 2160) as f32,
            ),
            min_size: Some(iced::Size::new(760.0, 520.0)),
            icon: crate::app_icon(self.config.icon_accent),
            exit_on_close_request: false,
            ..window::Settings::default()
        }
    }

    fn open_window(&mut self) -> Task<Message> {
        let (id, opened) = window::open(self.window_settings());
        self.window = Some(id);
        self.hidden_to_tray = false;
        let fullscreen = self.fullscreen;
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
        theme::soundscape_theme(self.dark, self.config.icon_accent)
    }

    fn accent_color(&self) -> iced::Color {
        theme::rgb(self.config.icon_accent.unwrap_or(DEFAULT_ACCENT))
    }

    fn navigate_to(&mut self, next: Screen, record: bool) -> Task<Message> {
        if record {
            push_history(
                &mut self.nav_back,
                &mut self.nav_forward,
                &mut self.screen,
                next.clone(),
            );
        } else {
            self.screen = next.clone();
        }
        self.open_screen(next)
    }

    fn open_screen(&mut self, screen: Screen) -> Task<Message> {
        self.finder_open = false;
        match screen {
            Screen::Library(node) if self.shows_loaded_shuffle(&node) => Task::none(),
            Screen::Library(node) => self.fetch_node(node),
            Screen::Queue => self.fetch_missing_queue_covers(),
            Screen::Devices => self.update(Message::RefreshDevices),
            Screen::Artist { name } => {
                if self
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
                if self.album_detail.as_ref().is_some_and(|d| {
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
                        cover: None,
                        gain: None,
                        duration: None,
                    };
                    self.load_song_detail(stub)
                }
            }
            _ => Task::none(),
        }
    }

    fn shows_loaded_shuffle(&self, node: &str) -> bool {
        node == SHUFFLE_NODE
            && self.current_node == SHUFFLE_NODE
            && !self.play_shuffle_when_loaded
            && !self.page_loading
            && self.page.is_some()
    }

    fn fetch_node(&mut self, node: String) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.cover_queue.clear();
        self.current_node = node.clone();
        self.screen = Screen::Library(node.clone());
        self.page_loading = true;
        self.page_error = None;
        let wanted = node.clone();
        Task::perform(
            async move { api::fetch_library(&server_url, &tok, &wanted).await },
            move |res| Message::LibraryLoaded(node.clone(), res),
        )
    }

    fn fetch_sidebar_playlists(&self) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        Task::perform(
            async move { api::fetch_library(&server_url, &tok, "playlists").await },
            Message::SidebarPlaylistsLoaded,
        )
    }

    fn finder_input_id() -> iced::widget::Id {
        iced::widget::Id::new("finder-input")
    }

    fn finder_scroll_id() -> iced::widget::Id {
        iced::widget::Id::new("finder-scroll")
    }

    fn lyrics_on_screen(&self) -> bool {
        match self.screen {
            Screen::Theater => self.theater_show_lyrics,
            _ => self.lyrics_panel_open,
        }
    }

    fn lyrics_scroll_id() -> iced::widget::Id {
        iced::widget::Id::new("lyrics-scroll")
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            time::every(Duration::from_millis(250)).map(|_| Message::Tick),
            keyboard::listen().map(Message::KeyEvent),
            window::resize_events()
                .map(|(_, size)| Message::WindowResized(size.width, size.height)),
            window::close_requests().map(Message::CloseRequested),
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Window(window::Event::Rescaled(scale)) => {
                    Some(Message::ScaleFactorChanged(scale))
                }
                _ => None,
            }),
        ];
        let lyric_scrolling = self.lyrics_on_screen()
            && (self.lyrics_scroll_current - self.lyrics_scroll_target).abs() > 0.0005;
        if !self.hidden_to_tray && lyric_scrolling {
            subs.push(time::every(Duration::from_micros(8_000)).map(Message::LyricScrollFrame));
        }
        Subscription::batch(subs)
    }

    pub fn view(&self, _window: window::Id) -> Element<'_, Message> {
        if self.server.is_none() || self.token.is_none() {
            return self.view_setup();
        }

        let base: Element<'_, Message> = if self.screen == Screen::Theater {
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

        if self.finder_open {
            stack![base, self.view_finder_modal()]
                .width(Fill)
                .height(Fill)
                .into()
        } else {
            base
        }
    }

    fn view_main(&self) -> Element<'_, Message> {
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

        let inner: Element<'_, Message> = match &self.screen {
            Screen::Library(_) => self.view_library(),
            Screen::Artist { .. } => self.view_artist_detail(),
            Screen::Album { .. } => self.view_album_detail(),
            Screen::Song { .. } => self.view_song_detail(),
            Screen::Theater => self.view_theater(),
            Screen::Queue => self.view_queue(),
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
