mod bridge;
mod discord;
#[cfg(target_os = "linux")]
mod mpris_service;
mod scrobbling;
mod single_instance;
#[cfg(test)]
mod tests;
#[cfg(target_os = "linux")]
mod tray;
#[cfg(target_os = "windows")]
mod windows_desktop;

use self::discord::*;
pub use self::{bridge::*, scrobbling::*, single_instance::*};
#[cfg(target_os = "linux")]
use self::{mpris_service::*, tray::*};

#[cfg(target_os = "linux")]
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
#[cfg(target_os = "linux")]
use ksni::{Handle, Icon, ToolTip, TrayMethods};
use soundscape_core::discord::{Playing as DiscordPlaying, Song as DiscordSong};
use soundscape_core::fixes::{self, Fix};
use soundscape_core::instance::{self, Claim, Guard};
use soundscape_core::media::Preview;
#[cfg(target_os = "linux")]
use soundscape_core::media::{loop_status, metadata, repeat_from_loop};
use soundscape_core::mpris::{self, Player as ExternalPlayer};
use soundscape_core::queue::Queue;
#[cfg(target_os = "linux")]
use soundscape_core::relay::Relay;
use soundscape_core::scrobble::{Engine, Event, Track as ScrobbleTrack};
use soundscape_core::scrobbler::{self, PlayerChoice};
use soundscape_core::submit::{self, Failure, Listen};
use soundscape_protocol::Locked;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;
use url::Url;
#[cfg(target_os = "linux")]
use zbus::object_server::SignalEmitter;
#[cfg(target_os = "linux")]
use zbus::{Connection, interface};

#[cfg(target_os = "linux")]
pub const INSTANCE_BUS: &str = "io.github.novakr12.SoundscapeNative";
#[cfg(target_os = "linux")]
pub const INSTANCE_PATH: &str = "/io/github/novakr12/SoundscapeNative";
#[cfg(target_os = "windows")]
pub const INSTANCE_MUTEX: &str = r"Local\io.github.novakr12.SoundscapeNative";
#[cfg(target_os = "windows")]
pub const INSTANCE_PIPE: &str = r"\\.\pipe\io.github.novakr12.SoundscapeNative.wake";

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn same_song(a: &Preview, b: &Preview) -> bool {
    a.title == b.title
        && a.artist == b.artist
        && a.album == b.album
        && a.cover == b.cover
        && a.length.map(f64::round) == b.length.map(f64::round)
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
