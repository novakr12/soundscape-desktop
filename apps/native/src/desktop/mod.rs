mod bridge;
mod discord;
mod scrobbling;
mod single_instance;
#[cfg(test)]
mod tests;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(target_os = "windows")]
mod windows_desktop;

use self::discord::*;
#[cfg(target_os = "linux")]
use self::tray::*;
pub use self::{bridge::*, scrobbling::*, single_instance::*};

#[cfg(target_os = "linux")]
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
#[cfg(target_os = "linux")]
use ksni::{Handle, Icon, ToolTip, TrayMethods};
use soundscape_core::config::{Config, now_seconds};
use soundscape_core::discord::{Playing as DiscordPlaying, Song as DiscordSong};
use soundscape_core::fixes::{self, Fix};
use soundscape_core::instance::{self, Claim, Guard};
use soundscape_core::media::Preview;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use soundscape_core::media::{MediaCommand, MediaHandler};
#[cfg(target_os = "linux")]
use soundscape_core::media::{
    MediaIdentity, MprisShared, announce_mpris, announce_seek, proxy_cover_preview, register_mpris,
};
use soundscape_core::mpris::{self, Player as ExternalPlayer};
use soundscape_core::queue::Queue;
#[cfg(target_os = "linux")]
use soundscape_core::relay::Relay;
use soundscape_core::scrobble::{Engine, Event, Track as ScrobbleTrack};
use soundscape_core::scrobbler::{self, PlayerChoice};
use soundscape_core::submit::{self, Failure, Listen};
use soundscape_protocol::Locked;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;
use url::Url;
#[cfg(target_os = "linux")]
use zbus::Connection;

#[cfg(target_os = "linux")]
pub const INSTANCE_BUS: &str = "io.github.novakr12.SoundscapeNative";
#[cfg(target_os = "linux")]
pub const INSTANCE_PATH: &str = "/io/github/novakr12/SoundscapeNative";
#[cfg(target_os = "linux")]
const MPRIS_BUS: &str = "org.mpris.MediaPlayer2.SoundscapeNative";
#[cfg(target_os = "windows")]
pub const INSTANCE_MUTEX: &str = r"Local\io.github.novakr12.SoundscapeNative";
#[cfg(target_os = "windows")]
pub const INSTANCE_PIPE: &str = r"\\.\pipe\io.github.novakr12.SoundscapeNative.wake";

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn desktop_media_handler(tx: Sender<DesktopAction>) -> MediaHandler {
    Arc::new(move |command| {
        let action = match command {
            MediaCommand::Play => DesktopAction::Play,
            MediaCommand::Pause => DesktopAction::Pause,
            MediaCommand::Toggle => DesktopAction::Toggle,
            MediaCommand::Stop => DesktopAction::Stop,
            MediaCommand::Next => DesktopAction::Next,
            MediaCommand::Previous => DesktopAction::Previous,
            MediaCommand::SeekBy(offset) => DesktopAction::SeekBy(offset),
            MediaCommand::SeekTo(seconds) => DesktopAction::SeekTo(seconds),
            MediaCommand::SetVolume(value) => DesktopAction::SetVolume(value),
            MediaCommand::SetShuffle(on) => DesktopAction::SetShuffle(on),
            MediaCommand::SetRepeat(mode) => DesktopAction::SetRepeat(mode),
            MediaCommand::Raise => DesktopAction::ShowWindow,
            MediaCommand::Quit => DesktopAction::Quit,
        };
        let _ = tx.send(action);
    })
}

#[derive(Debug, Clone, PartialEq)]
pub enum DesktopAction {
    Play,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    SeekBy(f64),
    SeekTo(f64),
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    SetVolume(f64),
    SetShuffle(bool),
    SetRepeat(String),
    ToggleLove,
    ShowWindow,
    Quit,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TraySummary {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub playing: bool,
    pub loved: bool,
    pub has_next: bool,
    pub has_previous: bool,
}

impl TraySummary {
    pub fn from_preview(preview: Option<&Preview>, loved: bool) -> Self {
        match preview {
            Some(p) => Self {
                title: Some(p.title.clone()),
                artist: Some(p.artist.clone()),
                playing: p.playing,
                loved,
                has_next: p.has_next,
                has_previous: p.has_previous,
            },
            None => Self::default(),
        }
    }

    pub fn song_label(&self) -> String {
        match (&self.title, &self.artist) {
            (Some(title), Some(artist)) => format!("♫ {title} — {artist}"),
            _ => "Nothing playing".to_string(),
        }
    }

    pub fn tooltip_text(&self) -> (String, String) {
        match (&self.title, &self.artist) {
            (Some(title), Some(artist)) => (
                format!("{title} — {artist}"),
                if self.playing { "Playing" } else { "Paused" }.to_string(),
            ),
            _ => ("Soundscape".to_string(), "Idle".to_string()),
        }
    }
}
