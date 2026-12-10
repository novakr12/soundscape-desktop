use crate::api::{
    FinderResponse, LibraryPage, LyricsState, PlaylistSummary, RadioSeed, RemoteDevice,
};
use crate::app::finder::FinderEntry;
use crate::app::{AlbumDetail, ArtistDetail, Screen, SongDetail};
use iced::window;
use soundscape_core::friends::Friend;
use soundscape_core::native::{Equalizer, LocalScanResult, LocalTrack, Track, Visualizer};
use soundscape_core::today::Today;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

const WAVEFORM_CACHE_MAX: usize = 100;

pub(super) struct SetupState {
    pub server: String,
    pub token: String,
    pub error: Option<String>,
    pub connecting: bool,
}

pub(super) struct NavState {
    pub screen: Screen,
    pub back: Vec<Screen>,
    pub forward: Vec<Screen>,
    pub current_node: String,
    pub play_shuffle_when_loaded: bool,
    pub page: Option<LibraryPage>,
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
    pub notice: Option<String>,
    pub notice_ticks: u8,
}

pub(super) struct FinderState {
    pub query: String,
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

pub(super) struct LyricsViewState {
    pub generation: u64,
    pub track_id: Option<String>,
    pub state: LyricsState,
    pub last_idx: Option<usize>,
    pub scroll_current: f32,
    pub scroll_target: f32,
    pub last_frame: Option<std::time::Instant>,
    pub user_scroll_until: Option<std::time::Instant>,
    pub panel_open: bool,
    pub theater_shown: bool,
}

pub(super) struct PlaybackPrefs {
    pub volume: f64,
    pub muted: bool,
    pub levelling: bool,
    pub crossfade: f64,
    pub visualizer: Visualizer,
    pub equalizer: Equalizer,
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
    pub loved: bool,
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

#[derive(Default)]
pub(super) struct LocalLibraryState {
    pub tracks: Vec<LocalTrack>,
    pub dir_counts: Vec<(String, usize)>,
    pub warnings: Vec<String>,
    pub scanning: bool,
    pub scanned: bool,
    pub tab: LocalTab,
    pub filter: String,
    pub selected_album: Option<(String, String)>,
    pub selected_folder: Option<String>,
    pub dir_input: String,
    pub picker_busy: bool,
    pub picker_error: Option<String>,
}

impl LocalLibraryState {
    pub fn apply_scan(&mut self, result: LocalScanResult) {
        self.tracks = result.tracks;
        self.dir_counts = result.dir_counts;
        self.warnings = result.warnings;
        self.scanning = false;
        self.scanned = true;
    }
}
