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
mod offline;
mod playback;
mod player_bar;
mod playlists;
mod queue;
mod radio;
mod settings;
mod state;
#[cfg(test)]
mod tests;
mod theater;
mod types;
mod update;

use chrome::brand_logo;
use devices::{generate_device_id, is_valid_device_id};
use format::push_history;
use settings::{saved_crossfade, saved_visualizer};
use state::{
    AccentTransition, DeviceSyncState, FinderState, LocalLibraryState, LyricScrollGlide,
    LyricsViewState, NavState, OfflineState, PlaybackPrefs, PlaylistUiState, RadioState,
    SetupState, SocialState, TrackExtras, WindowState,
};
pub use types::*;

use crate::api::{self, FinderResponse, LyricsState};
use crate::covers::CoverCache;
use crate::desktop::{DesktopBridge, ExternalScrobbleStatus};
use crate::motion;
use crate::theme::{self, DEFAULT_ACCENT};
use crate::virtual_list::ListScroll;
use iced::time::{self, Duration, Instant};
use iced::widget::{Column, button, column, container, image, operation, row, space, stack, text};
use iced::{Alignment, Element, Fill, Padding, Subscription, Task, Theme, window};
use soundscape_core::autostart;
use soundscape_core::config::Config;
use soundscape_core::friends;
use soundscape_core::host::async_runtime;
use soundscape_core::keyring;
use soundscape_core::native::{Equalizer, OfflineStore, Player, Snapshot, Track};
use soundscape_core::server;
use soundscape_core::today;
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
    snapshot_at: Instant,
    queue_tracks: Vec<Track>,
    queue_position: usize,
    queue_version: u64,
    queue_scroll: ListScroll,
    radio: RadioState,
    local: LocalLibraryState,
    offline: OfflineState,
    extras: TrackExtras,
    lyrics: LyricsViewState,
    playback: PlaybackPrefs,
    window: WindowState,
    status_error: Option<String>,
    signed_out: bool,
    save_counter: u32,
    queue_saves: Arc<playback::QueueSaves>,
    saved_queue_state: Option<playback::QueueState>,
    config_save_task: Option<iced::task::Handle>,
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

pub(super) fn scroll_to_top(id: iced::widget::Id) -> Task<Message> {
    operation::snap_to(
        id,
        operation::RelativeOffset {
            x: None,
            y: Some(0.0),
        },
    )
}

impl App {
    pub fn boot() -> (Self, Task<Message>) {
        let dir = soundscape_core::config_dir()
            .unwrap_or_else(|| std::env::temp_dir().join(soundscape_core::IDENTIFIER));
        let (mut config, in_keyring, late_login) =
            async_runtime::block_on(keyring::settle(&dir, Config::load(&dir)));
        if !config.native_autostart
            && autostart::is_enabled_for("io.github.novakr12.SoundscapeNative") == Some(true)
        {
            config.native_autostart = true;
        }
        let desktop = DesktopBridge::start(
            dir.clone(),
            config.icon_accent,
            config.discord,
            config.discord_app_id.clone(),
            config.scrobbling,
            config.players.clone(),
            config.fixes.clone(),
        );
        let mut app = Self::new(dir, config, in_keyring, desktop);
        let start_hidden = std::env::args().any(|arg| arg == autostart::BACKGROUND_FLAG);
        app.window.hidden_to_tray = start_hidden;

        let mut tasks = Vec::new();
        if let (Some(server_url), Some(tok)) = (app.server.clone(), app.token.clone()) {
            app.nav.page_loading = true;
            let boot_server = server_url.clone();
            let boot_token = tok.clone();
            let boot_gen = app.nav.account_gen;
            tasks.push(Task::perform(
                async move { api::fetch_library(&boot_server, &boot_token, "albums:added").await },
                move |res| Message::LibraryLoaded("albums:added".into(), boot_gen, res),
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
            tasks.extend(app.restore_queue());
            tasks.push(app.send_device_report());
        }

        if let Some(login) = late_login {
            tasks.push(app.wait_for_keyring(
                login,
                "Couldn't open the keyring yet. Unlock it, or paste a token.",
            ));
        }

        if !app.config.local_dirs.is_empty() {
            tasks.push(app.rescan_local_files());
        }

        if !start_hidden {
            tasks.push(app.open_window());
        }
        (app, Task::batch(tasks))
    }

    fn new(dir: PathBuf, mut config: Config, in_keyring: bool, desktop: DesktopBridge) -> Self {
        let device_id = match config
            .native_device_id
            .clone()
            .filter(|id| is_valid_device_id(id))
        {
            Some(id) => id,
            None => {
                let id = generate_device_id();
                config.native_device_id = Some(id.clone());
                keyring::save(&config, &dir, in_keyring);
                id
            }
        };
        let device_name: String = format!("{} (Native)", server::device_name())
            .chars()
            .take(60)
            .collect();

        config.local_dirs = local::normalized_local_dirs(&config.local_dirs);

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
        let discord_app_id_input = config.discord_app_id.clone().unwrap_or_default();
        let initial_accent_hex = config.icon_accent.unwrap_or(DEFAULT_ACCENT);
        let brand_logo = brand_logo(config.icon_accent, 1.0);

        Self {
            setup: SetupState {
                server: config.server.clone().unwrap_or_default(),
                token: String::new(),
                error: None,
                connecting: false,
                keyring_note: None,
                keyring_task: None,
                late_token: None,
            },
            nav: NavState {
                screen: Screen::Library("albums:added".into()),
                back: Vec::new(),
                forward: Vec::new(),
                current_node: "albums:added".into(),
                account_gen: 0,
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
                built_query: String::new(),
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
            snapshot_at: Instant::now(),
            queue_tracks: Vec::new(),
            queue_position: 0,
            queue_version: 0,
            queue_scroll: ListScroll::default(),
            radio: RadioState::default(),
            local: LocalLibraryState::default(),
            offline: OfflineState {
                store: {
                    let mut store = OfflineStore::load(&dir);
                    store.normalize_album_keys();
                    store
                },
                job: None,
                status: None,
            },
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
                eq_preset_input: String::new(),
                play_request: 0,
            },
            window: WindowState {
                width: window_width,
                height: window_height,
                size_dirty: false,
                hidden_to_tray: false,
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
            queue_saves: Arc::default(),
            saved_queue_state: None,
            config_save_task: None,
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
            dir,
            server,
            token,
            config,
        }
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
        theme::soundscape_theme_color(
            self.window.dark,
            self.accent.current,
            self.config.accent_theme,
        )
    }

    pub(super) fn accent_color(&self) -> iced::Color {
        self.accent.current
    }

    pub(super) fn sync_dynamic_accent(&mut self) {
        let fallback = theme::rgb(self.config.icon_accent.unwrap_or(DEFAULT_ACCENT));
        let status = self
            .snapshot
            .as_ref()
            .and_then(|s| s.track.cover.as_deref())
            .map(|key| {
                if !soundscape_core::native::is_local_cover_key(key)
                    && (self.server.is_none() || self.token.is_none())
                {
                    crate::covers::CoverTintStatus::Missing
                } else {
                    self.covers.tint_status(key)
                }
            });
        let (target, next_cover_tint) = state::resolve_dynamic_accent(
            self.config.accent_from_cover,
            fallback,
            self.window.dark,
            status,
            self.accent.cover_tint,
        );
        self.accent.cover_tint = next_cover_tint;
        self.accent.set_target(target, std::time::Instant::now());
        let target_hex = theme::color_to_hex(target);
        if target_hex != self.accent.logo_hex {
            self.accent.logo_hex = target_hex;
            let icon_hex = (target_hex != DEFAULT_ACCENT).then_some(target_hex);
            self.brand_logo = brand_logo(icon_hex, self.window.scale_factor);
            self.desktop.recolor_tray(icon_hex);
            self.desktop.recolor_launcher_debounced(icon_hex);
        }
    }

    pub(super) fn recolor_app_icon(&self) -> Task<Message> {
        let accent = (self.accent.logo_hex != DEFAULT_ACCENT).then_some(self.accent.logo_hex);
        self.desktop.recolor_launcher(accent);
        let icon = crate::app_icon(accent);
        window::latest().then(move |id| match (id, icon.clone()) {
            (Some(id), Some(icon)) => window::set_icon(id, icon),
            _ => Task::none(),
        })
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
            Screen::Library(node) if self.shows_loaded_library(&node) => {
                self.fetch_missing_page_covers()
            }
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
            Screen::Offline => self.fetch_missing_offline_covers(),
            Screen::Devices => self.update(Message::RefreshDevices),
            Screen::Artist { name } => {
                if self
                    .nav
                    .artist_detail
                    .as_ref()
                    .is_some_and(|d| d.name.eq_ignore_ascii_case(&name) && d.error.is_none())
                {
                    self.fetch_missing_detail_covers()
                } else {
                    self.load_artist_detail(name, None)
                }
            }
            Screen::Album { artist, title } => {
                if self.nav.album_detail.as_ref().is_some_and(|d| {
                    d.artist.eq_ignore_ascii_case(&artist)
                        && d.title.eq_ignore_ascii_case(&title)
                        && d.error.is_none()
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
                    .is_some_and(|d| d.track.track_id == track_id && d.error.is_none())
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
        let mut to_top = Task::none();
        if self.nav.current_node != node || node == SHUFFLE_NODE {
            self.nav.library_scroll.reset();
            to_top = scroll_to_top(Self::library_scroll_id());
        }
        if self.nav.current_node != node {
            self.playlists.reset_add_panel();
        }
        if node != SHUFFLE_NODE {
            self.nav.play_shuffle_when_loaded = false;
        }
        self.cover_queue.clear();
        self.nav.page_songs = Arc::from([]);
        self.nav.current_node = node.clone();
        self.nav.screen = Screen::Library(node.clone());
        self.nav.page_loading = true;
        self.nav.page_error = None;
        let wanted = node.clone();
        let account_gen = self.nav.account_gen;
        let load = Task::perform(
            async move { api::fetch_library(&server_url, &tok, &wanted).await },
            move |res| Message::LibraryLoaded(node.clone(), account_gen, res),
        );
        Task::batch([to_top, load])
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

    pub(super) fn library_scroll_id() -> iced::widget::Id {
        iced::widget::Id::new("library-scroll")
    }

    pub(super) fn local_scroll_id() -> iced::widget::Id {
        iced::widget::Id::new("local-scroll")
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

        let modal = if self.finder.open {
            Some(self.view_finder_modal())
        } else if self.playlists.picker_track.is_some() {
            Some(self.view_playlist_picker_modal())
        } else {
            None
        };
        stack![base].push(modal).width(Fill).height(Fill).into()
    }

    pub(super) fn view_main(&self) -> Element<'_, Message> {
        let problem = self.playback_problem();
        let gap = if problem.is_some()
            || self.status_error.is_some()
            || self.playlists.notice.is_some()
        {
            14.0
        } else {
            0.0
        };
        let mut notices = Column::new().spacing(14);
        if let Some(problem) = problem {
            notices = notices.push(text(problem).size(13).color(self.theme().palette().danger));
        }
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
            notices = notices.push(banner);
        }
        if let Some(notice) = &self.playlists.notice {
            let muted = theme::muted_color(&self.theme());
            notices = notices.push(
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
            Screen::Offline => self.view_offline(),
            Screen::Devices => self.view_devices(),
            Screen::Settings => self.view_settings(),
        };

        motion::page(
            container(column![notices.padding(Padding::ZERO.bottom(gap)), inner])
                .width(Fill)
                .height(Fill)
                .padding(20),
            &self.nav.screen,
        )
        .into()
    }
}
