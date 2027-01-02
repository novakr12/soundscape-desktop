use super::*;

// GStreamer decoders can leave glibc holding freed arenas after track switches,
// so hand unused heap pages back to the OS.
pub(super) fn trim_heap() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
}

// Previous playbin kept alive while it fades out during a crossfade.
pub(super) struct Outgoing {
    pub(super) playbin: gst::Element,
    pub(super) equalizer_element: Option<gst::Element>,
    pub(super) gain: Option<Gain>,
    pub(super) by_album: bool,
    pub(super) began: Instant,
    pub(super) length: Duration,
}

// Next playbin pre-buffered in Paused state so crossfades start without a gap.
pub(super) struct Standby {
    pub(super) index: usize,
    pub(super) track_id: String,
    pub(super) song_id: Option<String>,
    pub(super) uri: String,
    pub(super) built: BuiltPlaybin,
    pub(super) failed: bool,
}

impl Standby {
    pub(super) fn matches(&self, index: usize, track: &Track, uri: &str) -> bool {
        self.index == index
            && self.track_id == track.track_id
            && self.song_id == track.song_id
            && self.uri == uri
    }

    pub(super) fn is_ready(&self) -> bool {
        !self.failed && self.built.playbin.state(gst::ClockTime::ZERO).1 == gst::State::Paused
    }
}

#[derive(Clone, Copy)]
pub(super) enum FadeKind {
    Linear,
    CrossfadeIn,
}

pub(super) struct Fade {
    pub(super) kind: FadeKind,
    pub(super) from: f64,
    pub(super) to: f64,
    pub(super) began: Instant,
    pub(super) length: Duration,
}

pub(super) struct Outage {
    pub(super) since: Instant,
    pub(super) song_retries: u32,
}

pub(super) struct Engine {
    pub(super) playbin: gst::Element,
    pub(super) spectrum_element: Option<gst::Element>,
    pub(super) equalizer_element: Option<gst::Element>,
    pub(super) visualizer: Visualizer,
    pub(super) equalizer: Equalizer,
    pub(super) heard_ahead: VecDeque<(gst::ClockTime, Vec<f32>)>,
    pub(super) smooth_bins: Vec<f32>,
    pub(super) levels: Vec<f32>,
    pub(super) seek_target: std::cell::Cell<Option<(f64, Instant)>>,
    pub(super) last_shown: std::cell::Cell<f64>,
    pub(super) active: Arc<AtomicBool>,
    pub(super) switching: Arc<AtomicBool>,
    pub(super) standby: Option<Standby>,
    pub(super) outgoing: Option<Outgoing>,
    pub(super) crossfade: f64,
    pub(super) queue: Arc<Mutex<Queue>>,
    pub(super) shown: Arc<Mutex<Shown>>,
    pub(super) server: Url,
    pub(super) relay: Relay,
    pub(super) volume: f64,
    pub(super) muted: bool,
    pub(super) levelling: bool,
    pub(super) want_playing: bool,
    pub(super) buffering: bool,
    pub(super) seek_when_ready: Option<f64>,
    pub(super) released: bool,
    pub(super) resume_time: f64,
    pub(super) paused_since: Option<Instant>,
    pub(super) heard: f64,
    pub(super) last: Option<f64>,
    pub(super) counted: bool,
    pub(super) announced: bool,
    pub(super) failures: u32,
    pub(super) failed_from: Option<(usize, f64)>,
    pub(super) outage: Option<Outage>,
    pub(super) songs_failed: bool,
    pub(super) retry_at: Instant,
    pub(super) report: Report,
    pub(super) fade_gain: f64,
    pub(super) fade: Option<Fade>,
    pub(super) sleep: Option<Sleep>,
    pub(super) sleep_fading: bool,
}

impl Engine {
    pub(super) fn track(&self) -> Option<Track> {
        let queue = self.queue.locked();
        queue.tracks.get(queue.at).cloned()
    }

    pub(super) fn apply_volume(&self) {
        let queue = self.queue.locked();
        let level = if self.levelling {
            gain_level(
                queue
                    .tracks
                    .get(queue.at)
                    .and_then(|track| track.gain.as_ref()),
                playing_an_album(&queue.tracks, queue.at),
            )
        } else {
            1.0
        };
        self.playbin.set_property(
            "volume",
            (volume_gain(self.volume) * level * self.fade_gain).clamp(0.0, 1.0),
        );
        self.playbin.set_property("mute", self.muted);
        drop(queue);
        let _ = self.apply_outgoing_volume();
    }

    pub(super) fn started(&mut self) {
        self.heard = 0.0;
        self.last = None;
        self.counted = false;
        self.outage = None;
        self.apply_volume();
        self.report_now_playing();
        self.prepare_next();
    }

    pub(super) fn is_full_song(&self, track: &Track) -> bool {
        track.song_id.is_some() || self.relay.is_full(&track.track_id)
    }

    pub(super) fn report_now_playing(&mut self) {
        let track = self.track().filter(|track| self.is_full_song(track));
        self.announced = track.is_some();
        if let Some(track) = track {
            (self.report)("now-playing", track);
        }
    }

    fn prepare_next(&self) {
        let next = {
            let queue = self.queue.locked();
            next_index(queue.at, queue.tracks.len(), &queue.repeat)
                .filter(|next| *next != queue.at)
                .and_then(|next| source_for(&self.relay, &queue.tracks[next]))
        };
        if let Some(song) = next {
            self.relay.prepare(song);
        }
    }

    pub(super) fn end_gapless(&self) {
        {
            let _queue = self.queue.locked();
            self.active.store(false, Ordering::Relaxed);
        }
        let began = Instant::now();
        while self.switching.load(Ordering::Acquire) && began.elapsed() < MOST_SWITCHING {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.switching.store(false, Ordering::Relaxed);
        let _ = self.playbin.property::<Option<String>>("current-uri");
    }

    pub(super) fn stop_stream(&mut self) {
        self.end_gapless();
        let _ = self.playbin.set_state(gst::State::Null);
        self.queue.locked().coming = None;
        self.active.store(true, Ordering::Relaxed);
        self.buffering = false;
    }

    pub(super) fn load(&mut self, at: usize, time: f64) {
        self.drop_standby();
        self.seek_target.set(None);
        self.seek_when_ready = None;
        self.last_shown.set(time.max(0.0));
        let Some(uri) = ({
            let mut queue = self.queue.locked();
            queue.at = at;
            queue
                .tracks
                .get(at)
                .and_then(|track| source_for(&self.relay, track))
        }) else {
            self.stop_stream();
            self.failed();
            return;
        };
        self.stop_stream();
        self.heard_ahead.clear();
        self.smooth_bins.clear();
        let uri = if time > 0.5 {
            crate::relay::settled(uri)
        } else {
            uri
        };
        self.playbin.set_property("uri", uri.as_str());
        self.seek_when_ready = (time > 0.5).then_some(time);
        self.released = false;
        let state = if self.want_playing {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        self.apply_volume();
        let _ = self.playbin.set_state(state);
        self.started();
    }

    pub(super) fn reload_current_in_place(&mut self) {
        if self.released {
            return;
        }
        self.reload_at(self.position());
    }

    fn reload_at(&mut self, pos: f64) {
        self.drop_standby();
        let uri = {
            let queue = self.queue.locked();
            queue
                .tracks
                .get(queue.at)
                .and_then(|track| source_for(&self.relay, track))
        };
        let Some(uri) = uri else {
            self.stop_stream();
            self.failed();
            return;
        };
        self.stop_stream();
        self.heard_ahead.clear();
        self.smooth_bins.clear();
        self.playbin
            .set_property("uri", crate::relay::settled(uri).as_str());
        self.seek_when_ready = (pos > 0.5).then_some(pos);
        self.seek_target.set(None);
        self.last_shown.set(pos);
        let state = if self.want_playing {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        self.apply_volume();
        let _ = self.playbin.set_state(state);
    }

    pub(super) fn position(&self) -> f64 {
        if self.released {
            return self.resume_time;
        }
        let actual = self
            .playbin
            .query_position::<gst::ClockTime>()
            .map(|time| time.nseconds() as f64 / 1e9);
        let target = self
            .seek_target
            .get()
            .map(|(wanted, asked)| (wanted, asked.elapsed().as_secs_f64()));
        let (shown, keep) = shown_position(target, actual);
        if !keep {
            self.seek_target.set(None);
        }
        let shown = shown
            .or(self.seek_when_ready)
            .unwrap_or(self.last_shown.get());
        self.last_shown.set(shown);
        shown
    }

    pub(super) fn known_length(&self) -> Option<f64> {
        self.stream_length()
            .or_else(|| self.track().and_then(|track| track.duration))
    }

    pub(super) fn stream_length(&self) -> Option<f64> {
        self.playbin
            .query_duration::<gst::ClockTime>()
            .map(|time| time.nseconds() as f64 / 1e9)
            .filter(|seconds| *seconds > 0.0)
    }

    pub(super) fn seek(&mut self, seconds: f64) {
        let seconds = match self.known_length() {
            Some(length) => seconds.clamp(0.0, length),
            None => seconds.max(0.0),
        };
        if self.released {
            self.resume_time = seconds;
            return;
        }
        self.heard_ahead.clear();
        self.smooth_bins.clear();
        self.seek_target.set(Some((seconds, Instant::now())));
        self.last = None;
        self.end_gapless();
        if self.queue.locked().coming.is_some() || self.still_converting() {
            self.reload_at(seconds);
            self.publish();
            return;
        }
        self.publish();
        self.seek_when_ready = (!self.seek_stream(seconds)).then_some(seconds);
        self.seek_target.set(Some((seconds, Instant::now())));
    }

    pub(super) fn seek_stream(&self, seconds: f64) -> bool {
        self.end_gapless();
        let target = gst::ClockTime::from_nseconds((seconds * 1e9) as u64);
        let sought = self
            .playbin
            .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, target)
            .is_ok();
        self.active.store(true, Ordering::Relaxed);
        sought
    }

    fn still_converting(&self) -> bool {
        let live = self
            .playbin
            .property::<Option<String>>("current-uri")
            .and_then(|uri| Url::parse(&uri).ok())
            .is_some_and(|uri| crate::relay::is_live(&uri));
        let mut seekable = gst::query::Seeking::new(gst::Format::Time);
        live && !(self.playbin.query(&mut seekable) && seekable.result().0)
    }

    pub(super) fn set_playing(&mut self, playing: bool) {
        self.want_playing = playing;
        self.outage = None;
        self.songs_failed = false;
        if self.released {
            if playing {
                let at = self.queue.locked().at;
                let time = self.resume_time;
                // Resuming is the same playthrough, so it keeps what was heard.
                let (heard, counted) = (self.heard, self.counted);
                self.load(at, time);
                self.heard = heard;
                self.counted = counted;
            }
            return;
        }
        let _ = self.playbin.set_state(if playing {
            gst::State::Playing
        } else {
            gst::State::Paused
        });
        self.paused_since = (!playing).then(Instant::now);
    }

    fn stop_at(&mut self, at: usize, time: f64) {
        {
            let mut queue = self.queue.locked();
            queue.at = at.min(queue.tracks.len().saturating_sub(1));
        }
        self.drop_standby();
        self.stop_stream();
        self.released = true;
        self.resume_time = time;
        self.last_shown.set(time);
        self.seek_when_ready = None;
        self.seek_target.set(None);
        self.last = None;
    }

    fn streams_from_server(&self, at: usize) -> bool {
        let queue = self.queue.locked();
        queue
            .tracks
            .get(at)
            .and_then(|track| source_for(&self.relay, track))
            .is_some_and(|source| source.scheme() != "file")
    }

    fn wait_for_server(&mut self, at: usize, time: f64) -> bool {
        let waiting = self.outage.is_some();
        let mut outage = self.outage.take().unwrap_or_else(|| Outage {
            since: Instant::now(),
            song_retries: 0,
        });
        match self.relay.trouble() {
            Some(Trouble::Server) => outage.song_retries = 0,
            None if !waiting => return false,
            _ if outage.song_retries >= MOST_SONG_RETRIES => return false,
            _ => outage.song_retries += 1,
        }
        self.stop_at(at, time);
        self.outage = Some(outage);
        self.retry_at = Instant::now() + RETRY_EVERY;
        true
    }

    pub(super) fn retry_after_outage(&mut self) {
        let Some(outage) = &self.outage else { return };
        if !self.want_playing || !self.released || Instant::now() < self.retry_at {
            return;
        }
        if outage.since.elapsed() >= RETRY_FOR {
            self.want_playing = false;
            return;
        }
        self.released = false;
        self.reload_at(self.resume_time);
    }

    fn misses_its_end(&self, at: usize) -> bool {
        self.streams_from_server(at)
            && self
                .track()
                .and_then(|track| track.duration)
                .is_some_and(|length| length - self.last_shown.get() > CUT_SHORT_SECONDS)
    }

    pub(super) fn cut_short(&mut self) -> bool {
        let at = self.queue.locked().at;
        self.relay.trouble().is_some()
            && self.misses_its_end(at)
            && self.wait_for_server(at, self.last_shown.get())
    }

    pub(super) fn failed(&mut self) {
        let time = self
            .seek_when_ready
            .or(self.seek_target.get().map(|(wanted, _)| wanted))
            .unwrap_or(self.last_shown.get());
        let (at, length, repeat, coming) = {
            let queue = self.queue.locked();
            (
                queue.at,
                queue.tracks.len(),
                queue.repeat.clone(),
                queue.coming,
            )
        };
        let next = coming.filter(|_| !self.misses_its_end(at));
        let (wanted, from) = next.map_or((at, time), |next| (next, 0.0));
        if self.streams_from_server(wanted) && self.wait_for_server(wanted, from) {
            if next.is_some() {
                self.heard = 0.0;
                self.counted = false;
            }
            return;
        }
        self.outage = None;
        self.failures += 1;
        let failed_from = *self.failed_from.get_or_insert((at, time));
        let repeat = if repeat == "one" { "off" } else { &repeat };
        match next_index(at, length, repeat) {
            Some(next) if self.failures < MOST_FAILURES_IN_A_ROW => self.load(next, 0.0),
            _ => {
                self.want_playing = false;
                self.stop_at(failed_from.0, failed_from.1);
                self.failures = 0;
                self.failed_from = None;
                self.songs_failed = true;
            }
        }
    }

    pub(super) fn park(&mut self, next: Option<usize>) {
        if let Some(next) = next {
            self.queue.locked().at = next;
        }
        self.want_playing = false;
        self.outage = None;
        self.stop_stream();
        self.released = true;
        self.resume_time = 0.0;
        self.last_shown.set(0.0);
        self.seek_target.set(None);
        self.heard = 0.0;
        self.last = None;
        self.counted = false;
        self.paused_since = Some(Instant::now());
    }

    pub(super) fn move_by(&mut self, step: i64) {
        let (at, length, repeat) = {
            let queue = self.queue.locked();
            (queue.at, queue.tracks.len(), queue.repeat.clone())
        };
        let target = if step > 0 {
            let repeat = if repeat == "one" {
                "all".to_string()
            } else {
                repeat
            };
            next_index(at, length, &repeat)
        } else if self.position() > RESTART_AFTER_SECONDS || at == 0 {
            self.seek(0.0);
            return;
        } else {
            Some(at - 1)
        };
        if let Some(target) = target {
            if step > 0 && self.promote_standby_for(target, None) {
                return;
            }
            self.load(target, 0.0);
        }
    }
}
