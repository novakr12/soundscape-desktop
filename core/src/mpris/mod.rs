mod controls;
#[cfg(target_os = "linux")]
mod session_bus;
mod smtc;
#[cfg(test)]
mod tests;
#[cfg(target_os = "windows")]
mod windows_smtc;

#[cfg(target_os = "linux")]
pub use self::session_bus::*;
pub use self::{controls::*, smtc::*};

use crate::scrobble::{Snapshot, Track};
#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use zbus::proxy::{Builder, CacheProperties};
#[cfg(target_os = "linux")]
use zbus::zvariant::OwnedValue;
#[cfg(target_os = "linux")]
use zbus::{Connection, Proxy};

pub const PREFIX: &str = "org.mpris.MediaPlayer2.";
#[cfg(target_os = "linux")]
const PATH: &str = "/org/mpris/MediaPlayer2";
#[cfg(target_os = "linux")]
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
#[cfg(target_os = "linux")]
const ROOT: &str = "org.mpris.MediaPlayer2";
const BROWSERS: &[&str] = &[
    "firefox",
    "librewolf",
    "zen",
    "waterfox",
    "floorp",
    "chromium",
    "chrome",
    "google-chrome",
    "brave",
    "vivaldi",
    "opera",
    "msedge",
    "microsoft-edge",
    "arc",
    "epiphany",
    "plasma-browser-integration",
    "kdeconnect",
];
const IGNORED: &[&str] = &["playerctld", "soundscapedesktop", "soundscapenative"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub id: String,
    pub name: String,
    pub bus: String,
    pub art: Option<String>,
    pub snapshot: Snapshot,
}

pub fn player_id(bus_name: &str) -> Option<String> {
    let rest = bus_name.strip_prefix(PREFIX)?;
    let id = match rest.find(".instance") {
        Some(index) => &rest[..index],
        None => rest,
    };
    let id = id.to_lowercase();
    if id.is_empty() || IGNORED.contains(&id.as_str()) {
        None
    } else {
        Some(id)
    }
}

pub fn on_by_default(id: &str) -> bool {
    !BROWSERS
        .iter()
        .any(|browser| id == *browser || id.starts_with(&format!("{browser}.")))
}

pub fn is_browser(id: &str) -> bool {
    !on_by_default(id) && id != "kdeconnect" && !id.starts_with("kdeconnect.")
}

pub fn parent_pid(stat: &str) -> Option<u32> {
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[cfg(any(target_os = "linux", target_os = "windows", test))]
fn merge_player(found: &mut Vec<Player>, candidate: Player) {
    if let Some(existing) = found.iter_mut().find(|player| player.id == candidate.id) {
        let better = (!existing.snapshot.playing && candidate.snapshot.playing)
            || (existing.snapshot.playing == candidate.snapshot.playing
                && existing.snapshot.track.is_none()
                && candidate.snapshot.track.is_some());
        if better {
            *existing = candidate;
        }
    } else {
        found.push(candidate);
    }
}
