use super::*;

impl Engine {
    pub(super) fn messages(&mut self) -> bool {
        let Some(bus) = self.playbin.bus() else {
            return false;
        };
        let mut changed = false;
        while let Some(message) = bus.timed_pop(gst::ClockTime::ZERO) {
            match message.view() {
                gst::MessageView::StreamStart(_) => {
                    changed = true;
                    self.buffering = false;
                    let moved = {
                        let mut queue = self.queue.locked();
                        match queue.coming.take() {
                            Some(next) => {
                                queue.at = next;
                                true
                            }
                            None => false,
                        }
                    };
                    if moved && matches!(self.sleep, Some(Sleep::AfterSong)) {
                        self.sleep = None;
                        self.queue.locked().sleep_after_song = false;
                        self.seek_target.set(None);
                        self.last_shown.set(0.0);
                        self.heard = 0.0;
                        self.last = None;
                        self.counted = false;
                        self.set_playing(false);
                        self.seek(0.0);
                        self.apply_volume();
                    } else if moved {
                        self.seek_target.set(None);
                        self.last_shown.set(0.0);
                        self.started();
                    }
                    self.failures = 0;
                }
                gst::MessageView::Eos(_) => {
                    changed = true;
                    self.buffering = false;
                    if matches!(self.sleep, Some(Sleep::AfterSong)) {
                        self.sleep = None;
                        let next = {
                            let mut queue = self.queue.locked();
                            queue.sleep_after_song = false;
                            if queue.repeat != "one" {
                                next_index(queue.at, queue.tracks.len(), &queue.repeat)
                            } else {
                                None
                            }
                        };
                        if let Some(next) = next {
                            {
                                let mut queue = self.queue.locked();
                                queue.at = next;
                                queue.coming = None;
                            }
                            self.want_playing = false;
                            let _ = self.playbin.set_state(gst::State::Null);
                            self.released = true;
                            self.resume_time = 0.0;
                            self.last_shown.set(0.0);
                            self.seek_target.set(None);
                            self.heard = 0.0;
                            self.last = None;
                            self.counted = false;
                            self.paused_since = Some(Instant::now());
                        } else {
                            self.want_playing = false;
                            let _ = self.playbin.set_state(gst::State::Paused);
                            self.paused_since = Some(Instant::now());
                        }
                    } else {
                        let next = {
                            let queue = self.queue.locked();
                            next_index(queue.at, queue.tracks.len(), &queue.repeat)
                        };
                        if let Some(next) = next {
                            if !self.promote_standby_for(next, None) {
                                self.load(next, 0.0);
                            }
                        } else {
                            self.want_playing = false;
                            let _ = self.playbin.set_state(gst::State::Paused);
                            self.paused_since = Some(Instant::now());
                        }
                    }
                }
                gst::MessageView::Error(_) => {
                    changed = true;
                    self.buffering = false;
                    self.failures += 1;
                    let (at, length, repeat) = {
                        let queue = self.queue.locked();
                        (queue.at, queue.tracks.len(), queue.repeat.clone())
                    };
                    let repeat = if repeat == "one" {
                        "off".to_string()
                    } else {
                        repeat
                    };
                    match next_index(at, length, &repeat) {
                        Some(next) if self.failures < MOST_FAILURES_IN_A_ROW => {
                            self.load(next, 0.0)
                        }
                        _ => {
                            self.want_playing = false;
                            let _ = self.playbin.set_state(gst::State::Null);
                            self.released = true;
                            self.resume_time = 0.0;
                        }
                    }
                }
                gst::MessageView::Buffering(buffering) => {
                    changed = true;
                    self.buffering = buffering.percent() < 100;
                }
                gst::MessageView::Element(element) if self.visualizer.on => {
                    if let Some(heard) = element.structure().and_then(read_spectrum) {
                        self.heard_ahead.push_back(heard);
                    }
                }
                _ => {}
            }
        }
        changed
    }

    pub(super) fn is_loading(&self) -> bool {
        if !self.want_playing || self.released {
            return false;
        }
        let (_, current, _) = self.playbin.state(gst::ClockTime::ZERO);
        playback_loading(
            self.want_playing,
            self.released,
            current,
            self.buffering,
            self.seek_when_ready.is_some(),
        )
    }

    pub(super) fn show_spectrum(&mut self) {
        let live = self.visualizer.on
            && self.spectrum_element.is_some()
            && self.want_playing
            && !self.released
            && !self.is_loading();
        if live {
            if let Some(mags) = self
                .playbin
                .current_running_time()
                .and_then(|now| due_spectrum(&mut self.heard_ahead, now))
            {
                let smoothed =
                    smooth_spectrum_bins(&mut self.smooth_bins, &mags, self.visualizer.bounce);
                let prev = (!self.levels.is_empty()).then_some(self.levels.as_slice());
                self.levels = normalize_spectrum_db(
                    &smoothed,
                    prev,
                    self.visualizer.bars,
                    self.visualizer.bounce,
                );
            }
            self.levels.resize(self.visualizer.bars, SPECTRUM_REST);
        } else {
            self.smooth_bins.clear();
            self.levels.clear();
        }
        self.shown.locked().spectrum = live.then(|| self.levels.clone());
    }

    pub(super) fn seek_when_ready(&mut self) {
        let Some(seconds) = self.seek_when_ready else {
            return;
        };
        if self.released || self.stream_length().is_none() {
            return;
        }
        let target = gst::ClockTime::from_nseconds((seconds * 1e9) as u64);
        if self
            .playbin
            .seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, target)
            .is_ok()
        {
            self.seek_when_ready = None;
            self.last = None;
        }
    }

    pub(super) fn listen(&mut self) {
        if !self.want_playing || self.released || self.is_loading() {
            self.last = None;
            return;
        }
        let now = self.position();
        self.heard += heard_step(self.last, now);
        self.last = Some(now);
        if self.counted {
            return;
        }
        let Some(track) = self.track() else { return };
        if (track.song_id.is_some() || track.local_path.is_some())
            && counts_as_play(self.heard, self.known_length().unwrap_or(0.0))
        {
            self.counted = true;
            (self.report)("play", track);
        }
    }

    pub(super) fn release_when_quiet(&mut self) {
        if self.released || self.want_playing {
            return;
        }
        if self
            .paused_since
            .is_some_and(|since| since.elapsed() >= RELEASE_AFTER)
        {
            self.resume_time = self.position();
            self.drop_standby();
            let _ = self.playbin.set_state(gst::State::Null);
            self.released = true;
            trim_heap();
        }
    }

    pub(super) fn publish(&self) {
        let queue = self.queue.locked();
        let Some(track) = queue.tracks.get(queue.at) else {
            return;
        };
        let next = next_index(queue.at, queue.tracks.len(), &queue.repeat)
            .filter(|_| queue.repeat != "one")
            .and_then(|at| queue.tracks.get(at));
        let position = self.position();
        let playing = self.want_playing && !self.released;
        let loading = self.is_loading();
        let effective_volume = if self.muted { 0.0 } else { self.volume };
        let preview = Preview {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            cover: cover_for(&self.server, track),
            playing,
            loading,
            position,
            length: self.stream_length().or(track.duration),
            has_next: next_index(
                queue.at,
                queue.tracks.len(),
                if queue.repeat == "one" {
                    "all"
                } else {
                    &queue.repeat
                },
            )
            .is_some(),
            has_previous: true,
            shuffle: Some(queue.unshuffled.is_some()),
            repeat: Some(queue.repeat.clone()),
            volume: Some(effective_volume),
            up_next: next.map(|track| UpNext {
                title: track.title.clone(),
                artist: track.artist.clone(),
            }),
        };
        let snapshot = Snapshot {
            track: track.clone(),
            playing,
            loading,
            time: position,
            duration: self.stream_length().or(track.duration),
            volume: effective_volume,
            repeat: queue.repeat.clone(),
            shuffle: queue.unshuffled.is_some(),
            sleep: sleep_snapshot(self.sleep, Instant::now()),
            up_next: queue
                .tracks
                .iter()
                .skip(queue.at + 1)
                .take(10)
                .cloned()
                .collect(),
        };
        drop(queue);
        let mut shown = self.shown.locked();
        shown.preview = Some(preview);
        shown.snapshot = Some(snapshot);
    }
}
