use super::*;

pub(super) struct Shown {
    pub(super) preview: Option<Preview>,
    pub(super) snapshot: Option<Snapshot>,
    pub(super) snapshot_at: Instant,
    pub(super) spectrum: Option<Vec<f32>>,
}

#[derive(Clone)]
pub struct SpectrumFeed {
    pub(super) shown: Arc<Mutex<Shown>>,
}

impl SpectrumFeed {
    pub fn levels(&self) -> Option<Vec<f32>> {
        self.shown.locked().spectrum.clone()
    }
}

pub struct Player {
    pub(super) commands: Sender<Command>,
    pub(super) shown: Arc<Mutex<Shown>>,
    pub(super) queue: Arc<Mutex<Queue>>,
}

impl Player {
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn preview(&self) -> Option<Preview> {
        self.shown.locked().preview.clone()
    }

    pub fn snapshot(&self) -> Option<Snapshot> {
        self.shown.locked().snapshot.clone()
    }

    pub fn snapshot_with_time(&self) -> (Option<Snapshot>, Instant) {
        let shown = self.shown.locked();
        (shown.snapshot.clone(), shown.snapshot_at)
    }

    pub fn spectrum(&self) -> Option<Vec<f32>> {
        self.shown.locked().spectrum.clone()
    }

    pub fn spectrum_feed(&self) -> SpectrumFeed {
        SpectrumFeed {
            shown: Arc::clone(&self.shown),
        }
    }

    pub fn queue_tracks(&self) -> Vec<Track> {
        self.queue.locked().tracks.clone()
    }

    pub fn queue_position(&self) -> usize {
        self.queue.locked().at
    }

    pub fn queue_version(&self) -> u64 {
        self.queue.locked().version
    }

    pub fn saved_state(&self, server: &str) -> Option<SavedQueue> {
        const SAVED_QUEUE_WINDOW: usize = 500;
        let time = self.snapshot().map_or(0.0, |snapshot| snapshot.time);
        let queue = self.queue.locked();
        let len = queue.tracks.len();
        if len == 0 || queue.at >= len {
            return None;
        }
        let from = queue
            .at
            .saturating_sub(SAVED_QUEUE_WINDOW / 2)
            .min(len.saturating_sub(SAVED_QUEUE_WINDOW));
        let to = (from + SAVED_QUEUE_WINDOW).min(len);
        let tracks = queue.tracks[from..to].to_vec();
        let position = queue.at - from;
        let unshuffled = if len <= SAVED_QUEUE_WINDOW {
            queue.unshuffled.clone()
        } else {
            None
        };
        Some(SavedQueue {
            server: server.to_string(),
            user: None,
            tracks,
            position,
            time: if time.is_finite() && time > 0.0 {
                time
            } else {
                0.0
            },
            repeat: queue.repeat.clone(),
            shuffle: queue.unshuffled.is_some(),
            unshuffled,
        })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Stop);
    }
}

pub type Report = Box<dyn Fn(&'static str, Track) + Send>;

pub fn start(
    server: Url,
    token: String,
    handover: Handover,
    report: Report,
) -> Result<Player, String> {
    gst::init().map_err(|error| error.to_string())?;
    let relay = Relay::start(server.clone(), token)?;
    relay.set_quality(handover.stream_quality);

    let (initial_sleep, sleep_after_song) = sleep_from_request(handover.sleep);
    let handover_len = handover.tracks.len();
    let mut first = Queue {
        tracks: handover.tracks,
        at: handover.position,
        repeat: handover.repeat,
        crossfade: handover.crossfade.max(0.0),
        coming: None,
        unshuffled: None,
        sleep_after_song,
        version: 1,
    };
    if handover.restored {
        if handover.shuffle {
            first.unshuffled = handover.unshuffled.or_else(|| {
                let from = (handover.position + 1).min(handover_len);
                Some(
                    first.tracks[from..]
                        .iter()
                        .map(|track| (track.track_id.clone(), track.song_id.clone()))
                        .collect(),
                )
            });
        }
    } else if handover.shuffle {
        first.set_shuffle(true);
    }
    let queue = Arc::new(Mutex::new(first));
    let built = make_playbin(&queue, &relay, handover.visualizer.on, handover.equalizer)?;

    let shown = Arc::new(Mutex::new(Shown {
        preview: None,
        snapshot: None,
        snapshot_at: Instant::now(),
        spectrum: None,
    }));
    let (commands, receive) = channel::<Command>();
    let restored_paused = handover.restored && !handover.playing;
    let initial_time = handover.time.max(0.0);
    let mut engine = Engine {
        playbin: built.playbin,
        spectrum_element: built.spectrum,
        equalizer_element: built.equalizer,
        visualizer: handover.visualizer,
        equalizer: handover.equalizer,
        heard_ahead: VecDeque::new(),
        smooth_bins: Vec::new(),
        levels: Vec::new(),
        active: built.active,
        switching: built.switching,
        standby: None,
        outgoing: None,
        crossfade: handover.crossfade.max(0.0),
        queue: queue.clone(),
        shown: shown.clone(),
        server,
        relay,
        volume: handover.volume.clamp(0.0, 1.0),
        muted: handover.muted,
        levelling: handover.levelling,
        want_playing: handover.playing,
        buffering: false,
        seek_when_ready: None,
        seek_target: std::cell::Cell::new(None),
        last_shown: std::cell::Cell::new(initial_time),
        released: restored_paused,
        resume_time: if restored_paused { initial_time } else { 0.0 },
        paused_since: (!handover.playing).then(Instant::now),
        heard: 0.0,
        last: None,
        counted: false,
        announced: false,
        failures: 0,
        failed_from: None,
        outage: None,
        songs_failed: false,
        retry_at: Instant::now(),
        report,
        fade_gain: 1.0,
        fade: None,
        sleep: initial_sleep,
        sleep_fading: false,
    };
    std::thread::Builder::new()
        .name("soundscape-player".into())
        .spawn(move || {
            if restored_paused {
                engine.publish();
            } else {
                engine.load(handover.position, handover.time);
                engine.publish();
            }
            let mut last_tick = Instant::now() - TICK;
            loop {
                let base_wait = if engine.fade.is_some()
                    || engine.outgoing.is_some()
                    || engine.standby.is_some()
                {
                    Some(FADE_TICK)
                } else if engine.want_playing && engine.visualizer.on {
                    Some(SPECTRUM_TICK)
                } else if engine.want_playing
                    || engine.seek_when_ready.is_some()
                    || engine.seek_target.get().is_some()
                {
                    Some(TICK)
                } else if engine.released {
                    None
                } else {
                    let remaining = engine.paused_since.map_or(RELEASE_AFTER, |since| {
                        RELEASE_AFTER.saturating_sub(since.elapsed())
                    });
                    Some(remaining.clamp(Duration::from_millis(250), Duration::from_secs(1)))
                };
                let sleep_wait = match engine.sleep {
                    Some(Sleep::At(deadline)) => Some(
                        deadline
                            .saturating_duration_since(Instant::now())
                            .clamp(Duration::from_millis(20), Duration::from_secs(1)),
                    ),
                    _ => None,
                };
                let wait = match (base_wait, sleep_wait) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                let received = match wait {
                    Some(timeout) => match receive.recv_timeout(timeout) {
                        Ok(command) => Some(command),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => {
                            engine.drop_outgoing();
                            engine.drop_standby();
                            let _ = engine.playbin.set_state(gst::State::Null);
                            trim_heap();
                            break;
                        }
                    },
                    None => match receive.recv() {
                        Ok(command) => Some(command),
                        Err(_) => {
                            engine.drop_outgoing();
                            engine.drop_standby();
                            let _ = engine.playbin.set_state(gst::State::Null);
                            trim_heap();
                            break;
                        }
                    },
                };
                let was_command = received.is_some();
                if let Some(command) = received
                    && !engine.handle(command)
                {
                    break;
                }
                let prev_released = engine.released;
                let was_playing = engine.want_playing;
                let prev_sleep = engine.sleep;
                let prev_loading = engine.is_loading();
                let mut bus_changed = false;
                if engine.want_playing
                    || engine.fade.is_some()
                    || engine.outgoing.is_some()
                    || engine.standby.is_some()
                    || engine.seek_when_ready.is_some()
                    || engine.sleep.is_some()
                    || !engine.released
                {
                    engine.step_fade();
                    engine.step_outgoing();
                    bus_changed = engine.messages();
                }
                let tick_due = last_tick.elapsed() >= TICK
                    || was_command
                    || bus_changed
                    || engine.fade.is_some()
                    || engine.outgoing.is_some()
                    || engine.released != prev_released
                    || engine.sleep != prev_sleep;
                if tick_due {
                    engine.step_sleep();
                    engine.retry_after_outage();
                    if engine.want_playing
                        || engine.fade.is_some()
                        || engine.outgoing.is_some()
                        || engine.standby.is_some()
                        || engine.seek_when_ready.is_some()
                        || engine.sleep.is_some()
                        || !engine.released
                    {
                        engine.prepare_standby();
                        engine.crossfade_soon();
                        engine.seek_when_ready();
                        engine.listen();
                        engine.release_when_quiet();
                    }
                }
                let now_loading = engine.is_loading();
                if tick_due || now_loading != prev_loading {
                    if was_command
                        || bus_changed
                        || was_playing
                        || engine.want_playing
                        || engine.fade.is_some()
                        || engine.outgoing.is_some()
                        || engine.released != prev_released
                        || engine.sleep != prev_sleep
                        // The time left is carried over to the next queue, also after a long pause.
                        || matches!(engine.sleep, Some(Sleep::At(_)))
                        || now_loading != prev_loading
                    {
                        engine.publish();
                    }
                    last_tick = Instant::now();
                }
                if now_loading != prev_loading {
                    crate::native_link::wake();
                    crate::mini::wake();
                }
                engine.show_spectrum();
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(Player {
        commands,
        shown,
        queue,
    })
}
