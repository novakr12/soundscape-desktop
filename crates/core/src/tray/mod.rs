#[cfg(target_os = "linux")]
mod launcher;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(test)]
mod tests;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
pub use launcher::{schedule_launcher_icon, sync_launcher_icon};
#[cfg(target_os = "linux")]
pub use linux::{
    SoundscapeTray, create, icons, menu, recolor, recolor_launcher, recolor_launcher_debounced,
    recolor_tray, refresh, shutdown,
};
#[cfg(target_os = "windows")]
pub use windows::{
    create, recolor, recolor_launcher, recolor_launcher_debounced, recolor_tray, refresh, shutdown,
};

use crate::config::Config;
use crate::friends::Friend;
use crate::host::{AppHandle, Manager, async_runtime};
use crate::music::Playlist;
use crate::scrobbler::{self, PlayerChoice, Status};

pub(super) const LONGEST: usize = 60;

pub const OPEN: &str = "tray-open";
pub const MUSIC_OPEN: &str = "music-open";
pub const LOVE: &str = "love";
pub const SKIP: &str = "skip-scrobble";
pub const LOVE_TEXT: &str = "♥ Love this song";
pub const SKIP_TEXT: &str = "Don't scrobble this one";
pub const MINI: &str = "mini-player";
pub const PAUSE: &str = "pause-hour";
pub const PAUSE_TEXT: &str = "Pause scrobbling for an hour";
pub const FIX: &str = "fix-title";
pub const FIX_TEXT: &str = "Fix this title…";
pub const UPDATE: &str = "update-available";
pub const SCROBBLING: &str = "tray-scrobbling";
pub const CONNECT: &str = "connect-app";
pub const SETTINGS: &str = "settings";
pub const QUIT: &str = "quit";

pub(super) const SMALL_ICON: &[u8] = include_bytes!("../../../../icons/32x32.png");
pub(super) const LARGE_ICON: &[u8] = include_bytes!("../../../../icons/128x128.png");

pub fn escape_mnemonic(text: &str) -> String {
    text.replace('&', "&&")
}

pub fn escape_dbus_menu(text: &str) -> String {
    text.replace('_', "__")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SongActions {
    pub love_text: &'static str,
    pub loved: bool,
    pub can_love: bool,
    pub skip_text: &'static str,
    pub can_skip: bool,
}

pub fn song_actions(status: &Status, loved: Option<bool>, skipped: bool) -> SongActions {
    let playing = status.listening.is_some() && status.connected && !status.signed_out;
    let loved = playing && loved == Some(true);
    let (skip_text, can_skip) = match (playing, status.counted, skipped) {
        (false, _, _) => (SKIP_TEXT, false),
        (true, true, true) => ("Won't be scrobbled", false),
        (true, true, false) => ("Already scrobbled", false),
        (true, false, _) => (SKIP_TEXT, true),
    };
    SongActions {
        love_text: if loved { "♥ Loved" } else { LOVE_TEXT },
        loved,
        can_love: playing,
        skip_text,
        can_skip,
    }
}

pub(super) fn short(text: &str) -> String {
    if text.chars().count() <= LONGEST {
        text.to_string()
    } else {
        format!(
            "{}…",
            text.chars()
                .take(LONGEST - 1)
                .collect::<String>()
                .trim_end()
        )
    }
}

pub fn minutes_left(minutes: u64) -> String {
    if minutes == 1 {
        "1 min left".into()
    } else {
        format!("{minutes} min left")
    }
}

pub fn pause_text(status: &Status) -> String {
    match status.paused_minutes {
        Some(minutes) => format!("Resume scrobbling ({})", minutes_left(minutes)),
        None => PAUSE_TEXT.into(),
    }
}

pub fn tooltip(status: &Status, today: Option<&str>) -> String {
    let song = match &status.listening {
        Some((track, player)) => short(&format!("{} — {} ({player})", track.title, track.artist)),
        None => "Soundscape".into(),
    };
    match today {
        Some(today) => format!("{song}\n{today}"),
        None => song,
    }
}

pub fn listening_text(status: &Status) -> String {
    match &status.listening {
        Some((track, _)) => short(&format!("♫ {} — {}", track.title, track.artist)),
        None => "Nothing playing".into(),
    }
}

pub fn status_text(status: &Status, config: &Config) -> String {
    if !config.connected() {
        "Not connected to a server".into()
    } else if status.signed_out {
        "Signed out. Connect again from the window".into()
    } else if !config.scrobbling {
        "Scrobbling is paused".into()
    } else if let Some(minutes) = status.paused_minutes {
        format!("Scrobbling paused · {}", minutes_left(minutes))
    } else {
        match status.waiting {
            0 => "All plays sent".into(),
            1 => "1 play waiting to be sent".into(),
            count => format!("{count} plays waiting to be sent"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub listening: String,
    pub today: Option<String>,
    pub status: String,
    pub tooltip: String,
    pub scrobbling: bool,
    pub can_connect: bool,
    pub actions: SongActions,
    pub pause: String,
    pub can_pause: bool,
    pub players: Vec<PlayerChoice>,
    pub friends: Vec<Friend>,
    pub playlists: Vec<Playlist>,
    pub update: Option<String>,
}

#[cfg(any(target_os = "windows", test))]
pub(super) struct PendingTray {
    view: View,
    accent: Option<u32>,
    view_dirty: bool,
    icon_dirty: bool,
}

#[cfg(any(target_os = "windows", test))]
impl PendingTray {
    pub(super) fn new(view: View, accent: Option<u32>) -> Self {
        Self {
            view,
            accent,
            view_dirty: false,
            icon_dirty: false,
        }
    }

    #[cfg(target_os = "windows")]
    pub(super) fn snapshot(&self) -> (View, Option<u32>) {
        (self.view.clone(), self.accent)
    }

    pub(super) fn mark_view(&mut self, fresh: View) -> bool {
        if self.view == fresh {
            return self.view_dirty;
        }
        self.view = fresh;
        self.view_dirty = true;
        true
    }

    pub(super) fn mark_accent(&mut self, accent: Option<u32>) {
        self.accent = accent;
        self.icon_dirty = true;
    }

    pub(super) fn take_dirty(&mut self) -> (Option<View>, Option<Option<u32>>) {
        let view = self.view_dirty.then(|| {
            self.view_dirty = false;
            self.view.clone()
        });
        let accent = self.icon_dirty.then(|| {
            self.icon_dirty = false;
            self.accent
        });
        (view, accent)
    }
}

pub fn view(app: &AppHandle) -> View {
    let state = app.state::<crate::AppState>();
    let status = state.status();
    let config = state.config();
    let today = state.today().map(|today| crate::today::text(&today));
    let track = status.listening.as_ref().map(|(track, _)| track);
    let actions = song_actions(
        &status,
        track.and_then(|track| state.loved_for(track)),
        track.is_some_and(|track| state.was_skipped(track)),
    );
    View {
        listening: listening_text(&status),
        tooltip: tooltip(&status, today.as_deref()),
        today,
        status: status_text(&status, &config),
        scrobbling: config.scrobbling,
        can_connect: !config.connected() || status.signed_out,
        actions,
        pause: pause_text(&status),
        can_pause: config.scrobbling && config.connected(),
        players: status.players.clone(),
        friends: state.friends(),
        playlists: state.playlists(),
        update: state.update_available(),
    }
}

pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub(super) fn picture(bytes: &[u8], accent: Option<u32>) -> Option<Picture> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    if frame.color_type != png::ColorType::Rgba || frame.bit_depth != png::BitDepth::Eight {
        return None;
    }
    pixels.truncate(frame.buffer_size());
    if let Some(accent) = accent {
        soundscape_protocol::tint(&mut pixels, accent);
    }
    Some(Picture {
        width: frame.width,
        height: frame.height,
        rgba: pixels,
    })
}

pub fn window_picture(accent: Option<u32>) -> Option<Picture> {
    picture(LARGE_ICON, accent)
}

pub fn small_picture(accent: Option<u32>) -> Option<Picture> {
    picture(SMALL_ICON, accent)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn create(_app: &AppHandle) {}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn refresh(_app: &AppHandle) {}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn recolor(_accent: Option<u32>) {}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn recolor_launcher(_accent: Option<u32>) {}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn recolor_launcher_debounced(_accent: Option<u32>) {}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn recolor_tray(_accent: Option<u32>) {}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn shutdown() {}

fn open_friend(app: &AppHandle, user: &str, play: bool) {
    let state = app.state::<crate::AppState>();
    let Some(server) = state.server() else { return };
    let Some(friend) = state
        .friends()
        .into_iter()
        .find(|friend| friend.user == user)
    else {
        return;
    };
    let target = if play {
        crate::friends::song(&server, &friend)
    } else {
        crate::friends::page(&server, &friend)
    };
    if let Some(target) = target {
        let _ = crate::open_main(app, target);
    }
}

fn open_music(app: &AppHandle, playlist: Option<&str>) {
    let Some(server) = app.state::<crate::AppState>().server() else {
        return;
    };
    let target = match playlist {
        Some(id) => crate::music::playlist_page(&server, id),
        None => crate::music::page(&server),
    };
    if let Some(target) = target {
        let _ = crate::open_main(app, target);
    }
}

pub fn handle(app: &AppHandle, id: &str) {
    let state = app.state::<crate::AppState>();
    match id {
        OPEN => crate::show(app),
        SETTINGS => crate::settings_page::open(app),
        CONNECT => crate::connect_app(app),
        SCROBBLING => {
            state.update(|config| config.scrobbling = !config.scrobbling);
            refresh(app);
        }
        LOVE => {
            async_runtime::spawn(crate::love::toggle(app.clone()));
        }
        MINI => {
            let _ = crate::mini::open(app);
        }
        PAUSE => crate::toggle_pause(app),
        UPDATE => crate::updates::open_downloads(app),
        FIX => crate::settings_page::open(app),
        SKIP => {
            if let Some((track, _)) = state.status().listening {
                state.request_skip(track);
            }
            refresh(app);
        }
        QUIT => app.exit(0),
        MUSIC_OPEN => open_music(app, None),
        other => {
            if let Some(id) = other.strip_prefix("music-playlist:") {
                open_music(app, Some(id));
            } else if let Some(user) = other.strip_prefix("friend-play:") {
                open_friend(app, user, true);
            } else if let Some(user) = other.strip_prefix("friend:") {
                open_friend(app, user, false);
            } else if let Some(player) = other.strip_prefix("player:") {
                state.update(|config| {
                    let now = scrobbler::enabled(&config.players, player);
                    config.players.insert(player.to_string(), !now);
                });
                refresh(app);
            }
        }
    }
}
