#[cfg(target_os = "linux")]
mod mpris_server;
mod page;
#[cfg(test)]
mod tests;
#[cfg(target_os = "windows")]
mod windows_smtc;

#[cfg(target_os = "linux")]
pub use self::mpris_server::*;
pub use self::page::*;
#[cfg(target_os = "windows")]
pub use self::windows_smtc::{
    Thumbnail, make_thumbnail, publish as publish_smtc, shutdown as shutdown_smtc,
    start_with_handler as start_smtc_with_handler,
};

use crate::MAIN;
use crate::host::{AppHandle, Manager};
use serde::Deserialize;
use soundscape_protocol::Locked;
#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::Mutex;
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;
use tokio::sync::Notify;
#[cfg(target_os = "linux")]
use zbus::object_server::SignalEmitter;
#[cfg(target_os = "linux")]
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
#[cfg(target_os = "linux")]
use zbus::{Connection, interface};

pub const BUS_NAME: &str = "org.mpris.MediaPlayer2.SoundscapeDesktop";
#[cfg(target_os = "linux")]
pub const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";
#[cfg(target_os = "linux")]
const PATH: &str = MPRIS_PATH;
#[cfg(target_os = "linux")]
const TRACK: &str = "/io/github/novakr12/SoundscapeDesktop/Preview";
#[cfg(target_os = "linux")]
const JUMP_SECONDS: f64 = 2.0;
const EVERY: Duration = Duration::from_millis(1000);
const IDLE: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, PartialEq)]
pub enum MediaCommand {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    SeekBy(f64),
    SeekTo(f64),
    SetVolume(f64),
    SetShuffle(bool),
    SetRepeat(String),
    Raise,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaIdentity {
    pub desktop_entry: &'static str,
    pub can_quit: bool,
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub type MediaHandler = Arc<dyn Fn(MediaCommand) + Send + Sync>;

static POKED: Notify = Notify::const_new();

pub fn poke() {
    POKED.notify_one();
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct UpNext {
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Preview {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover: Option<String>,
    pub playing: bool,
    #[serde(default)]
    pub loading: bool,
    pub position: f64,
    pub length: Option<f64>,
    #[serde(default, rename = "hasNext")]
    pub has_next: bool,
    #[serde(default, rename = "hasPrevious")]
    pub has_previous: bool,
    #[serde(default)]
    pub shuffle: Option<bool>,
    #[serde(default)]
    pub repeat: Option<String>,
    #[serde(default)]
    pub volume: Option<f64>,
    #[serde(default, rename = "upNext")]
    pub up_next: Option<UpNext>,
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl Preview {
    pub fn same_song(&self, other: &Preview) -> bool {
        self.title == other.title
            && self.artist == other.artist
            && self.album == other.album
            && self.cover == other.cover
            && self.length.map(|l| l.round()) == other.length.map(|l| l.round())
    }
}

pub fn ticks_100ns(seconds: f64) -> i64 {
    if !seconds.is_finite() {
        return 0;
    }
    (seconds.max(0.0) * 10_000_000.0).round() as i64
}

pub fn loop_status(repeat: Option<&str>) -> &'static str {
    match repeat {
        Some("all") => "Playlist",
        Some("one") => "Track",
        _ => "None",
    }
}

pub fn repeat_from_loop(status: &str) -> Option<&'static str> {
    match status {
        "None" => Some("off"),
        "Playlist" => Some("all"),
        "Track" => Some("one"),
        _ => None,
    }
}

pub fn control(app: &AppHandle, action: &str) {
    control_at(app, action, 0.0);
}

pub fn control_at(app: &AppHandle, action: &str, seconds: f64) {
    if crate::native_link::control(app, action, seconds) {
        return;
    }
    if let (Some(window), Some(js)) = (app.get_webview_window(MAIN), script(action, seconds)) {
        let _ = window.eval(js);
    }
}

#[cfg(target_os = "windows")]
pub fn shutdown() {
    windows_smtc::shutdown();
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn shutdown() {}

#[cfg(target_os = "windows")]
pub async fn run(app: AppHandle) {
    windows_smtc::start(app.clone());
    let mut wait = IDLE;
    let mut cover: Option<(String, Option<windows_smtc::Thumbnail>)> = None;
    let mut fetching: Option<(String, CoverTask)> = None;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = POKED.notified() => {}
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        let preview = read(&app).await;
        wait = next_wait(preview.as_ref());
        app.state::<crate::AppState>().set_preview(preview.clone());
        if let Some((url, task)) = fetching.take_if(|(_, task)| task.is_finished()) {
            cover = Some((url, task.await.ok().flatten()));
        }
        let wanted = preview.as_ref().and_then(|p| p.cover.clone());
        if cover.as_ref().map(|(url, _)| url) != wanted.as_ref() {
            cover = None;
        }
        if let Some(url) = wanted
            && cover.is_none()
            && fetching.as_ref().is_none_or(|(asked, _)| *asked != url)
        {
            let task = crate::host::async_runtime::spawn(fetch_cover(app.clone(), url.clone()));
            if let Some((_, old)) = fetching.replace((url, task)) {
                old.abort();
            }
        }
        windows_smtc::publish(preview, cover.as_ref().and_then(|(_, thumb)| thumb.clone()));
    }
}

#[cfg(target_os = "windows")]
type CoverTask = tokio::task::JoinHandle<Option<windows_smtc::Thumbnail>>;

#[cfg(target_os = "windows")]
async fn fetch_cover(app: AppHandle, url: String) -> Option<windows_smtc::Thumbnail> {
    let bytes = crate::mini::picture(&app, &url).await;
    let thumb = match bytes {
        Some(bytes) => tokio::task::spawn_blocking(move || windows_smtc::make_thumbnail(&bytes))
            .await
            .ok()
            .flatten(),
        None => None,
    };
    poke();
    thumb
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn run(app: AppHandle) {
    let mut wait = IDLE;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = POKED.notified() => {}
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        let preview = read(&app).await;
        wait = next_wait(preview.as_ref());
        app.state::<crate::AppState>().set_preview(preview);
    }
}
