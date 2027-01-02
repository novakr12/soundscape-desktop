mod asked;
mod device;
mod events;
mod handover;
mod saved_queue;
mod scripts;
mod server;
mod settings;
#[cfg(test)]
mod tests;
mod tracks;

pub use self::{
    asked::*, device::*, events::*, handover::*, saved_queue::*, scripts::*, server::*,
    settings::*, tracks::*,
};

use crate::config::SavedEqualizer;
use crate::host::{AppHandle, Manager, async_runtime};
use crate::media::Preview;
use crate::native::{
    self, Bounce, Command, Equalizer, Gain, Handover, Player, SavedQueue, SleepRequest,
    SleepSnapshot, Snapshot, Style, Track, Visualizer,
};
use crate::queue::Queue;
use crate::submit::{Failure, Listen};
use crate::{AppState, MAIN};
use serde::Deserialize;
use serde_json::{Value, json};
use soundscape_protocol::Locked;
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use url::Url;

pub use soundscape_protocol::NATIVE_ASKED as ASKED;
pub const KIND: &str = "desktop";
pub const DEFAULT_VOLUME: f64 = 0.8;
const EVERY: Duration = Duration::from_secs(1);
const REPORT_AFTER: Duration = Duration::from_millis(250);
const MOST_TRACKS: usize = 500;
const MOST_UP_NEXT: usize = 10;
const REPEAT_MODES: [&str; 3] = ["off", "all", "one"];

const HEARTBEAT: Duration = Duration::from_secs(30);
const RETRY_AFTER: Duration = Duration::from_secs(5);
const CROSSFADE_CHOICES: [f64; 6] = [0.0, 2.0, 4.0, 6.0, 8.0, 12.0];
pub const DEFAULT_ACCENT: u32 = 0x1db954;
