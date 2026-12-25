mod commands;
mod engine;
mod equalizer;
mod events;
mod local;
mod model;
mod offline;
mod pipeline;
mod player;
mod queue;
mod rules;
mod spectrum;
#[cfg(test)]
mod tests;
mod transitions;
mod waveform;

#[cfg(target_os = "windows")]
pub use self::pipeline::setup_gstreamer;
use self::{engine::*, pipeline::*};
pub use self::{
    equalizer::*, local::*, model::*, offline::*, player::*, queue::*, rules::*, spectrum::*,
    waveform::*,
};

use crate::media::{Preview, UpNext};
use crate::relay::{Relay, Trouble};
use gstreamer as gst;
use gstreamer::prelude::*;
use serde::{Deserialize, Serialize};
use soundscape_protocol::Locked;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

const TICK: Duration = Duration::from_millis(250);
pub const SPECTRUM_TICK: Duration = Duration::from_millis(8);
pub const SPECTRUM_EVERY: Duration = Duration::from_millis(24);
const FADE_TICK: Duration = Duration::from_millis(20);
const SLEEP_FADE: Duration = Duration::from_secs(10);
const SPECTRUM_BAR_CHOICES: [usize; 4] = [4, 6, 8, 12];
const SPECTRUM_BARS: usize = 8;
pub const SPECTRUM_REST: f32 = 0.15;
const SPECTRUM_RAW_BANDS: u32 = 512;
const SPECTRUM_THRESHOLD_DB: i32 = -70;
const SPECTRUM_LEAD_LIMIT: gst::ClockTime = gst::ClockTime::from_seconds(5);
const RESTART_AFTER_SECONDS: f64 = 3.0;
const SHORTEST_SONG_SECONDS: f64 = 30.0;
const LONGEST_WAIT_SECONDS: f64 = 240.0;
const LONGEST_STEP_SECONDS: f64 = 2.0;
const PRELOAD_LEAD_MARGIN_SECONDS: f64 = 8.0;
const MIN_PRELOAD_LEAD_SECONDS: f64 = 10.0;
const PRELOAD_WAIT_CUTOFF_SECONDS: f64 = 0.5;
const MOST_SWITCHING: Duration = Duration::from_secs(1);
const RELEASE_AFTER: Duration = Duration::from_secs(2 * 60);
const MOST_FAILURES_IN_A_ROW: u32 = 5;
const RETRY_EVERY: Duration = Duration::from_secs(5);
const RETRY_FOR: Duration = Duration::from_secs(5 * 60);
const MOST_SONG_RETRIES: u32 = 2;
const CUT_SHORT_SECONDS: f64 = 5.0;
pub const EQ_BAND_COUNT: usize = 10;
pub const EQ_MIN_DB: f64 = -12.0;
pub const EQ_MAX_DB: f64 = 12.0;
const EQ_BAND_NAMES: [&str; EQ_BAND_COUNT] = [
    "band0", "band1", "band2", "band3", "band4", "band5", "band6", "band7", "band8", "band9",
];
