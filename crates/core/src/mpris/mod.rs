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
use zbus::OwnedVariant;
#[cfg(target_os = "linux")]
use zbus::proxy::{Builder, CacheProperties};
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

fn matches_player(id: &str, name: &str) -> bool {
    id == name
        || id
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with('.'))
}

fn is_opaque_id(id: &str) -> bool {
    !id.is_empty()
        && (id.bytes().all(|b| b.is_ascii_digit())
            || (id.len() >= 8
                && id.bytes().all(|b| b.is_ascii_hexdigit())
                // DeaDBeeF is a player, not a hash.
                && id.bytes().any(|b| b.is_ascii_digit())))
}

pub fn on_by_default(id: &str) -> bool {
    !is_opaque_id(id) && !BROWSERS.iter().any(|browser| matches_player(id, browser))
}

pub fn is_browser(id: &str) -> bool {
    BROWSERS
        .iter()
        .any(|browser| *browser != "kdeconnect" && matches_player(id, browser))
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
