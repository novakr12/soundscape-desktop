use crate::api::{
    FinderResponse, LibraryPage, LyricsState, PlaylistSummary, RadioSeed, RemoteDevice,
};
use crate::app::finder::FinderEntry;
use crate::app::{AlbumDetail, ArtistDetail, Screen, SongDetail};
use crate::virtual_list::ListScroll;
use iced::window;
use soundscape_core::friends::Friend;
use soundscape_core::native::{
    Equalizer, LocalScanResult, LocalTrack, OfflineGroupKind, OfflineStore, Track, Visualizer,
};
use soundscape_core::today::Today;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

const WAVEFORM_CACHE_MAX: usize = 100;

#[derive(Default)]
pub(super) struct SetupState {
    pub server: String,
    pub token: String,
    pub error: Option<String>,
    pub connecting: bool,
    pub keyring_note: Option<String>,
    pub keyring_task: Option<iced::task::Handle>,
    pub late_token: Option<String>,
}

impl SetupState {
    pub fn keyring_opened(&mut self, token: Option<String>) -> Option<String> {
        self.keyring_note = None;
        self.late_token = token;
        if self.connecting {
            None
        } else {
            self.late_token.take()
        }
    }

    pub fn typed_token_failed(&mut self, error: String) -> Option<String> {
        self.connecting = false;
        self.error = Some(error);
        self.late_token.take()
    }
}

pub(super) struct NavState {
    pub screen: Screen,
    pub back: Vec<Screen>,
    pub forward: Vec<Screen>,
    pub current_node: String,
    pub account_gen: u64,
    pub play_shuffle_when_loaded: bool,
    pub page: Option<LibraryPage>,
    pub page_songs: Arc<[Track]>,
    pub library_scroll: ListScroll,
    pub sidebar_libraries: Vec<(String, String)>,
    pub sidebar_playlists: Vec<(String, String)>,
    pub page_loading: bool,
    pub page_error: Option<String>,
    pub artist_detail: Option<ArtistDetail>,
    pub album_detail: Option<AlbumDetail>,
    pub song_detail: Option<SongDetail>,
}

#[derive(Default)]
pub(super) struct PlaylistUiState {
    pub new_name: String,
    pub creating: bool,
    pub picker_track: Option<Track>,
    pub picker_playlists: Vec<PlaylistSummary>,
    pub picker_loading: bool,
    pub picker_new_name: String,
    pub picker_busy: bool,
    pub picker_error: Option<String>,
    pub add_open: bool,
    pub add_query: String,
    pub add_results: Vec<Track>,
    pub add_loading: bool,
    pub add_gen: u64,
    pub removing: bool,
    pub notice: Option<String>,
    pub notice_ticks: u8,
    pub queue_save_open: bool,
    pub queue_save_name: String,
    pub queue_saving: bool,
    pub queue_save_notice: Option<String>,
    pub queue_save_error: Option<String>,
}

impl PlaylistUiState {
    pub(super) fn reset_add_panel(&mut self) {
        self.add_open = false;
        self.add_query.clear();
        self.add_results.clear();
        self.add_loading = false;
        self.add_gen = self.add_gen.wrapping_add(1);
    }
}

pub(super) struct FinderState {
    pub query: String,
    pub built_query: String,
    pub loading: bool,
    pub error: Option<String>,
    pub results: FinderResponse,
    pub library: Vec<Track>,
    pub items: Vec<FinderEntry>,
    pub open: bool,
    pub active: usize,
    pub debounce_task: Option<iced::task::Handle>,
    pub search_task: Option<iced::task::Handle>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(super) struct LyricScrollGlide {
    pub start: Option<std::time::Instant>,
    pub duration_ms: f32,
    pub from: f32,
    pub total: f32,
    pub lead: f32,
}

pub(super) struct LyricsViewState {
    pub generation: u64,
    pub track_id: Option<String>,
    pub state: LyricsState,
    pub active_idx: Option<usize>,
    pub prev_idx: Option<usize>,
    pub focus_started: Option<std::time::Instant>,
    pub focus_t: f32,
    pub scroll_current: f32,
    pub scroll_glide: LyricScrollGlide,
    pub user_scroll_until: Option<std::time::Instant>,
    pub pending_snap: bool,
    pub needs_measured_snap: bool,
    pub viewport_height: Option<f32>,
    pub content_height: Option<f32>,
    pub panel_open: bool,
    pub theater_shown: bool,
}

impl LyricsViewState {
    pub(super) fn reset_track(&mut self, track_id: Option<String>, state: LyricsState) {
        self.generation = self.generation.wrapping_add(1);
        self.track_id = track_id;
        self.state = state;
        self.scroll_current = 0.0;
        self.reset_view();
    }

    pub(super) fn reset_view(&mut self) {
        self.active_idx = None;
        self.prev_idx = None;
        self.focus_started = None;
        self.focus_t = 1.0;
        self.scroll_glide.stop();
        self.user_scroll_until = None;
        self.pending_snap = false;
        self.needs_measured_snap = false;
        self.viewport_height = None;
        self.content_height = None;
    }
}

pub(super) struct PlaybackPrefs {
    pub volume: f64,
    pub muted: bool,
    pub levelling: bool,
    pub crossfade: f64,
    pub visualizer: Visualizer,
    pub equalizer: Equalizer,
    pub eq_preset_input: String,
    pub play_request: u64,
}

pub(super) struct DeviceSyncState {
    pub id: String,
    pub name: String,
    pub list: Vec<RemoteDevice>,
    pub loading: bool,
    pub error: Option<String>,
    pub sync_ticks: u32,
    pub report_gen: u64,
    pub last_report_key: Option<Option<soundscape_core::native_link::ChangeKey>>,
}

pub(super) struct WindowState {
    pub width: f32,
    pub height: f32,
    pub size_dirty: bool,
    pub hidden_to_tray: bool,
    pub id: Option<window::Id>,
    pub fullscreen: bool,
    pub mini: bool,
    pub restore_size: Option<(f32, f32)>,
    pub scale_factor: f32,
    pub dark: bool,
}

pub(super) struct SocialState {
    pub today: Option<Today>,
    pub friends: Vec<Friend>,
    pub sync_ticks: u32,
}

#[derive(Default)]
pub(super) struct TrackExtras {
    pub waveform_track_id: Option<String>,
    pub waveform_generation: u64,
    pub waveform_loading: bool,
    pub waveform_peaks: Option<Arc<[u8]>>,
    pub waveform_cache: HashMap<String, Option<Arc<[u8]>>>,
    pub waveform_cache_order: VecDeque<String>,
    pub waveform_task: Option<iced::task::Handle>,
    pub loved_track_id: Option<String>,
    pub love_tapped: Option<String>,
    pub loved: bool,
    pub love_taps: u64,
}

impl TrackExtras {
    pub fn waveform_key(track_id: &str, song_id: Option<&str>) -> String {
        format!("{track_id}|{}", song_id.unwrap_or(""))
    }

    pub fn cache_waveform(&mut self, key: String, peaks: Option<Arc<[u8]>>) {
        if self.waveform_cache.contains_key(&key) {
            if let Some(pos) = self.waveform_cache_order.iter().position(|k| k == &key) {
                self.waveform_cache_order.remove(pos);
            }
        } else if self.waveform_cache.len() >= WAVEFORM_CACHE_MAX
            && let Some(oldest) = self.waveform_cache_order.pop_front()
        {
            self.waveform_cache.remove(&oldest);
        }
        self.waveform_cache_order.push_back(key.clone());
        self.waveform_cache.insert(key, peaks);
    }

    pub fn reset_waveform(&mut self, clear_cache: bool) {
        self.waveform_generation = self.waveform_generation.wrapping_add(1);
        self.waveform_task = None;
        self.waveform_track_id = None;
        self.waveform_loading = false;
        self.waveform_peaks = None;
        if clear_cache {
            self.waveform_cache.clear();
            self.waveform_cache_order.clear();
        }
    }
}

#[derive(Default)]
pub(super) struct RadioState {
    pub active: Option<RadioSeed>,
    pub starting: bool,
    pub refilling: bool,
    pub generation: u64,
    pub history: Vec<(String, Option<String>)>,
    pub gave_up_on: Option<String>,
    pub retry_after: Option<std::time::Instant>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LocalTab {
    #[default]
    Songs,
    Albums,
    Folders,
}

#[derive(Clone)]
pub(super) struct CachedLocalAlbum {
    pub artist: String,
    pub title: String,
    pub cover: Option<String>,
    pub pool: Arc<[Track]>,
}

#[derive(Clone)]
pub(super) struct CachedLocalFolder {
    pub dir: String,
    pub count: usize,
    pub pool: Arc<[Track]>,
}

#[derive(Default)]
pub(super) struct LocalLibraryState {
    pub tracks: Vec<LocalTrack>,
    pub songs_pool: Arc<[Track]>,
    pub album_count: usize,
    pub cached_albums: Vec<CachedLocalAlbum>,
    pub cached_folders: Vec<CachedLocalFolder>,
    pub filtered_pool: Arc<[Track]>,
    pub filtered_albums: Vec<CachedLocalAlbum>,
    pub dir_counts: Vec<(String, usize)>,
    pub warnings: Vec<String>,
    pub scanning: bool,
    pub rescan_again: bool,
    pub scanned: bool,
    pub tab: LocalTab,
    pub filter: String,
    pub selected_album: Option<(String, String)>,
    pub selected_folder: Option<String>,
    pub local_scroll: ListScroll,
    pub dir_input: String,
    pub picker_busy: bool,
    pub picker_error: Option<String>,
}

fn build_cached_albums(tracks: &[&LocalTrack]) -> Vec<CachedLocalAlbum> {
    super::local::group_local_albums(tracks)
        .into_iter()
        .map(|album| CachedLocalAlbum {
            artist: album.artist,
            title: album.title,
            cover: album.cover,
            pool: album.tracks.into_iter().map(|t| t.track.clone()).collect(),
        })
        .collect()
}

impl LocalLibraryState {
    pub fn find_album(&self, artist: &str, title: &str) -> Option<&CachedLocalAlbum> {
        let titled = |album: &&CachedLocalAlbum| album.title.eq_ignore_ascii_case(title.trim());
        self.cached_albums
            .iter()
            .filter(titled)
            .find(|album| album.artist.eq_ignore_ascii_case(artist))
            .or_else(|| {
                self.cached_albums.iter().filter(titled).find(|album| {
                    album
                        .pool
                        .iter()
                        .any(|track| track.artist.eq_ignore_ascii_case(artist))
                })
            })
    }

    pub fn rebuild_folder_cache(&mut self, dirs: &[String]) {
        let mut by_dir: std::collections::HashMap<&str, Vec<Track>> =
            std::collections::HashMap::new();
        for entry in &self.tracks {
            by_dir
                .entry(entry.folder.as_str())
                .or_default()
                .push(entry.track.clone());
        }
        let mut counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for (dir, count) in &self.dir_counts {
            counts.insert(dir.as_str(), *count);
        }
        self.cached_folders = dirs
            .iter()
            .map(|dir| {
                let list = by_dir.remove(dir.as_str()).unwrap_or_default();
                let count = counts.get(dir.as_str()).copied().unwrap_or(list.len());
                CachedLocalFolder {
                    dir: dir.clone(),
                    count,
                    pool: Arc::from(list),
                }
            })
            .collect();
    }

    pub fn rebuild_filter_cache(&mut self) {
        let trimmed = self.filter.trim();
        if trimmed.is_empty() {
            self.filtered_pool = Arc::clone(&self.songs_pool);
            self.filtered_albums.clear();
            return;
        }
        let filtered = super::local::filter_local_tracks(&self.tracks, trimmed);
        self.filtered_pool = filtered.iter().map(|t| t.track.clone()).collect();
        self.filtered_albums = build_cached_albums(&filtered);
    }

    pub fn apply_scan(&mut self, result: LocalScanResult, dirs: &[String]) {
        self.songs_pool = result.tracks.iter().map(|t| t.track.clone()).collect();
        self.tracks = result.tracks;
        super::local::fill_album_artists(&mut self.tracks);
        self.dir_counts = result.dir_counts;
        self.warnings = result.warnings;
        self.scanning = false;
        self.scanned = true;
        let all: Vec<&LocalTrack> = self.tracks.iter().collect();
        self.cached_albums = build_cached_albums(&all);
        self.album_count = self.cached_albums.len();
        self.rebuild_folder_cache(dirs);
        self.rebuild_filter_cache();
    }

    pub fn clear_tracks(&mut self) {
        self.tracks.clear();
        self.songs_pool = Arc::from([]);
        self.album_count = 0;
        self.cached_albums.clear();
        self.cached_folders.clear();
        self.filtered_pool = Arc::from([]);
        self.filtered_albums.clear();
        self.dir_counts.clear();
        self.warnings.clear();
        self.selected_album = None;
        self.selected_folder = None;
        self.scanning = false;
        self.scanned = true;
        self.local_scroll.reset();
    }
}

const ACCENT_TRANSITION_MS: f32 = 420.0;

pub(super) struct AccentTransition {
    pub current: iced::Color,
    pub target: iced::Color,
    from: iced::Color,
    started: Option<std::time::Instant>,
    pub logo_hex: u32,
    pub cover_tint: Option<iced::Color>,
}

impl AccentTransition {
    pub fn new(initial: iced::Color, initial_hex: u32) -> Self {
        Self {
            current: initial,
            target: initial,
            from: initial,
            started: None,
            logo_hex: initial_hex,
            cover_tint: None,
        }
    }

    pub fn is_animating(&self) -> bool {
        self.started.is_some()
    }

    pub fn set_target(&mut self, target: iced::Color, now: std::time::Instant) -> bool {
        if (self.target.r - target.r).abs() <= 0.002
            && (self.target.g - target.g).abs() <= 0.002
            && (self.target.b - target.b).abs() <= 0.002
        {
            return false;
        }
        self.from = self.current;
        self.target = target;
        self.started = Some(now);
        true
    }

    pub fn step(&mut self, now: std::time::Instant) -> bool {
        let Some(start) = self.started else {
            return false;
        };
        let elapsed_ms = now.saturating_duration_since(start).as_secs_f32() * 1000.0;
        let t = (elapsed_ms / ACCENT_TRANSITION_MS).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        if t >= 1.0 {
            self.current = self.target;
            self.from = self.target;
            self.started = None;
            return false;
        }
        self.current = iced::Color {
            r: self.from.r + (self.target.r - self.from.r) * ease,
            g: self.from.g + (self.target.g - self.from.g) * ease,
            b: self.from.b + (self.target.b - self.from.b) * ease,
            a: 1.0,
        };
        true
    }
}

pub(super) fn resolve_dynamic_accent(
    accent_from_cover: bool,
    fallback: iced::Color,
    dark: bool,
    status: Option<crate::covers::CoverTintStatus>,
    previous_cover_tint: Option<iced::Color>,
) -> (iced::Color, Option<iced::Color>) {
    if !accent_from_cover {
        return (fallback, None);
    }
    match status {
        Some(crate::covers::CoverTintStatus::Tint(tint)) => (
            crate::covers::resolve_tint_for_theme(tint, dark),
            Some(tint),
        ),
        Some(crate::covers::CoverTintStatus::Pending) => match previous_cover_tint {
            Some(tint) => (
                crate::covers::resolve_tint_for_theme(tint, dark),
                Some(tint),
            ),
            None => (fallback, None),
        },
        Some(crate::covers::CoverTintStatus::Missing) | None => (fallback, None),
    }
}

pub(super) struct OfflineDownloadJob {
    pub group_key: String,
    pub kind: OfflineGroupKind,
    pub title: String,
    pub subtitle: Option<String>,
    pub cover: Option<String>,
    pub tracks: Vec<Track>,
    pub completed: usize,
    pub failed: usize,
    pub total: usize,
    pub next_index: usize,
    pub task: Option<iced::task::Handle>,
}

pub(super) struct OfflineState {
    pub store: OfflineStore,
    pub job: Option<OfflineDownloadJob>,
    pub status: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{AccentTransition, SetupState};
    use iced::Color;
    use std::time::{Duration, Instant};

    #[test]
    fn a_keyring_login_during_a_typed_token_check_is_used_when_that_fails() {
        let mut setup = SetupState {
            connecting: true,
            keyring_note: Some("locked".into()),
            ..SetupState::default()
        };
        assert_eq!(setup.keyring_opened(Some("saved".into())), None);
        assert_eq!(setup.keyring_note, None);
        let token = setup.typed_token_failed("refused".into());
        assert_eq!(token.as_deref(), Some("saved"));
        assert!(!setup.connecting);
        assert_eq!(setup.typed_token_failed("refused".into()), None);
        let token = setup.keyring_opened(Some("saved".into()));
        assert_eq!(token.as_deref(), Some("saved"));
    }

    #[test]
    fn eases_monotonically_settles_and_retargets_smoothly() {
        let start = Instant::now();
        let red = Color::from_rgb(0.9, 0.2, 0.2);
        let blue = Color::from_rgb(0.2, 0.5, 0.95);
        let green = Color::from_rgb(0.11, 0.72, 0.33);

        let mut anim = AccentTransition::new(red, 0xe63333);
        assert!(!anim.set_target(red, start));
        assert!(!anim.is_animating());

        assert!(anim.set_target(blue, start));
        assert!(anim.is_animating());

        assert!(anim.step(start + Duration::from_millis(120)));
        assert!(anim.current.r < red.r && anim.current.r > blue.r);
        assert!(anim.current.b > red.b && anim.current.b < blue.b);

        let mid = anim.current;
        assert!(anim.set_target(green, start + Duration::from_millis(120)));
        assert_eq!(anim.current, mid);

        assert!(!anim.step(start + Duration::from_millis(600)));
        assert_eq!(anim.current, green);
        assert!(!anim.is_animating());
    }

    #[test]
    fn holds_previous_cover_tint_while_next_cover_is_pending() {
        use super::resolve_dynamic_accent;
        use crate::covers::{CoverTintStatus, MONOCHROME_TINT_DARK, MONOCHROME_TINT_LIGHT};

        let fallback = Color::from_rgb(0.11, 0.72, 0.33);
        let red = Color::from_rgb(0.9, 0.2, 0.2);

        // Hold previous tint while loading
        assert_eq!(
            resolve_dynamic_accent(
                true,
                fallback,
                true,
                Some(CoverTintStatus::Pending),
                Some(red)
            ),
            (red, Some(red))
        );
        // Re-resolve monochrome tint for light theme while pending
        assert_eq!(
            resolve_dynamic_accent(
                true,
                fallback,
                false,
                Some(CoverTintStatus::Pending),
                Some(MONOCHROME_TINT_DARK),
            ),
            (MONOCHROME_TINT_LIGHT, Some(MONOCHROME_TINT_DARK))
        );
        // No previous tint falls back
        assert_eq!(
            resolve_dynamic_accent(true, fallback, true, Some(CoverTintStatus::Pending), None),
            (fallback, None)
        );
        // New tint replaces immediately
        let blue = Color::from_rgb(0.2, 0.5, 0.95);
        assert_eq!(
            resolve_dynamic_accent(
                true,
                fallback,
                true,
                Some(CoverTintStatus::Tint(blue)),
                Some(red),
            ),
            (blue, Some(blue))
        );
        // Missing, None, or disabled clears back to fallback
        assert_eq!(
            resolve_dynamic_accent(
                true,
                fallback,
                true,
                Some(CoverTintStatus::Missing),
                Some(red)
            ),
            (fallback, None)
        );
        assert_eq!(
            resolve_dynamic_accent(true, fallback, true, None, Some(red)),
            (fallback, None)
        );
        assert_eq!(
            resolve_dynamic_accent(
                false,
                fallback,
                true,
                Some(CoverTintStatus::Tint(blue)),
                Some(red)
            ),
            (fallback, None)
        );
    }
}
