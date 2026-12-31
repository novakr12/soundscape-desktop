use super::*;

impl Engine {
    pub(super) fn drop_standby(&mut self) {
        if let Some(standby) = self.standby.take() {
            standby.built.active.store(false, Ordering::Relaxed);
            let _ = standby.built.playbin.set_state(gst::State::Null);
        }
    }

    pub(super) fn planned_crossfade_target(&self) -> Option<(usize, Track, Url, f64)> {
        if self.crossfade <= 0.0
            || !self.want_playing
            || self.released
            || self.outgoing.is_some()
            || self.seek_when_ready.is_some()
            || matches!(self.sleep, Some(Sleep::AfterSong))
            || self.sleep_fading
        {
            return None;
        }
        let length = self.known_length()?;
        let queue = self.queue.locked();
        if queue.coming.is_some() {
            return None;
        }
        let next = next_index(queue.at, queue.tracks.len(), &queue.repeat)?;
        if !should_crossfade(
            self.crossfade,
            &queue.repeat,
            &queue.tracks,
            queue.at,
            next,
            Some(length),
        ) {
            return None;
        }
        let track = queue.tracks.get(next)?.clone();
        let uri = source_for(&self.relay, &track)?;
        Some((next, track, uri, length))
    }

    pub(super) fn poll_standby(&mut self) {
        let Some(standby) = &mut self.standby else {
            return;
        };
        if let Some(bus) = standby.built.playbin.bus() {
            while let Some(message) = bus.timed_pop(gst::ClockTime::ZERO) {
                if matches!(message.view(), gst::MessageView::Error(_)) {
                    standby.failed = true;
                    break;
                }
            }
        }
        if standby.failed {
            self.drop_standby();
        }
    }

    // Preload a paused playbin at zero volume shortly before the crossfade point
    // so the next track can start right away without waiting on the network.
    pub(super) fn prepare_standby(&mut self) {
        self.poll_standby();
        let Some((next, track, uri, length)) = self.planned_crossfade_target() else {
            self.drop_standby();
            return;
        };
        if !preload_due(self.crossfade, length, self.position()) {
            self.drop_standby();
            return;
        }
        if self
            .standby
            .as_ref()
            .is_some_and(|standby| !standby.failed && standby.matches(next, &track, uri.as_str()))
        {
            return;
        }
        self.drop_standby();
        let Ok(built) = make_playbin(&self.queue, &self.relay, false, self.equalizer) else {
            return;
        };
        built.active.store(false, Ordering::Relaxed);
        built.playbin.set_property("uri", uri.as_str());
        built.playbin.set_property("volume", 0.0f64);
        built.playbin.set_property("mute", self.muted);
        let _ = built.playbin.set_state(gst::State::Paused);
        self.standby = Some(Standby {
            index: next,
            track_id: track.track_id,
            song_id: track.song_id,
            uri: uri.to_string(),
            built,
            failed: false,
        });
    }

    // Swap the preloaded standby playbin into the active slot and move the current
    // one to outgoing so it can finish fading out.
    pub(super) fn promote_standby_for(
        &mut self,
        target: usize,
        crossfade_seconds: Option<f64>,
    ) -> bool {
        let Some(standby) = self.standby.take() else {
            return false;
        };
        let track_uri = {
            let queue = self.queue.locked();
            queue
                .tracks
                .get(target)
                .and_then(|track| source_for(&self.relay, track).map(|uri| (track.clone(), uri)))
        };
        let Some((target_track, uri)) = track_uri else {
            standby.built.active.store(false, Ordering::Relaxed);
            let _ = standby.built.playbin.set_state(gst::State::Null);
            return false;
        };
        let ready = !standby.failed
            && standby.matches(target, &target_track, uri.as_str())
            && (crossfade_seconds.is_some() || standby.is_ready());
        if !ready {
            standby.built.active.store(false, Ordering::Relaxed);
            let _ = standby.built.playbin.set_state(gst::State::Null);
            return false;
        }

        self.end_gapless();
        let old_level = {
            let mut queue = self.queue.locked();
            let current = queue.tracks.get(queue.at);
            let old_gain = current.and_then(|track| track.gain.clone());
            let old_by_album = playing_an_album(&queue.tracks, queue.at);
            queue.at = target;
            queue.coming = None;
            (old_gain, old_by_album)
        };

        let old = std::mem::replace(&mut self.playbin, standby.built.playbin);
        let old_eq = std::mem::replace(&mut self.equalizer_element, standby.built.equalizer);
        self.spectrum_element = standby.built.spectrum;
        if let Some(ref spec) = self.spectrum_element {
            spec.set_property("post-messages", self.visualizer.on);
        }
        if let Some(ref eq) = self.equalizer_element {
            apply_equalizer(eq, self.equalizer);
        }
        self.active = standby.built.active;
        self.switching = standby.built.switching;
        self.active.store(true, Ordering::Relaxed);
        self.heard_ahead.clear();
        self.smooth_bins.clear();
        self.buffering = false;
        self.seek_when_ready = None;
        self.seek_target.set(None);
        self.last_shown.set(0.0);
        self.released = false;

        if let Some(seconds) = crossfade_seconds {
            self.fade_from(old, old_eq, old_level, seconds.max(0.2));
        } else {
            let _ = old.set_state(gst::State::Null);
            self.fade = None;
            self.fade_gain = 1.0;
        }

        self.apply_volume();
        let state = if self.want_playing {
            gst::State::Playing
        } else {
            gst::State::Paused
        };
        let _ = self.playbin.set_state(state);
        self.started();
        true
    }

    fn fade_from(
        &mut self,
        playbin: gst::Element,
        equalizer_element: Option<gst::Element>,
        (gain, by_album): (Option<Gain>, bool),
        seconds: f64,
    ) {
        let length = Duration::from_secs_f64(seconds);
        let began = Instant::now();
        self.outgoing = Some(Outgoing {
            playbin,
            equalizer_element,
            gain,
            by_album,
            began,
            length,
        });
        self.fade_gain = 0.0;
        self.fade = Some(Fade {
            kind: FadeKind::CrossfadeIn,
            from: 0.0,
            to: 1.0,
            began,
            length,
        });
    }

    pub(super) fn crossfade_soon(&mut self) {
        let Some((next, track, uri, length)) = self.planned_crossfade_target() else {
            return;
        };
        let pos = self.position();
        if !crossfade_due(self.crossfade, length, pos) {
            return;
        }
        let remaining = (length - pos).max(0.0);
        let fade_secs = remaining.clamp(0.2, self.crossfade);
        if let Some(standby) = &self.standby
            && !standby.failed
            && standby.matches(next, &track, uri.as_str())
        {
            if !standby.is_ready() && remaining > PRELOAD_WAIT_CUTOFF_SECONDS {
                return;
            }
            if self.promote_standby_for(next, Some(fade_secs)) {
                return;
            }
        }
        self.drop_standby();
        let Ok(built) = make_playbin(&self.queue, &self.relay, self.visualizer.on, self.equalizer)
        else {
            return;
        };
        let old_level = {
            let queue = self.queue.locked();
            (
                queue.tracks.get(queue.at).and_then(|t| t.gain.clone()),
                playing_an_album(&queue.tracks, queue.at),
            )
        };
        self.end_gapless();
        let old = std::mem::replace(&mut self.playbin, built.playbin);
        let old_eq = std::mem::replace(&mut self.equalizer_element, built.equalizer);
        self.spectrum_element = built.spectrum;
        self.heard_ahead.clear();
        self.smooth_bins.clear();
        self.active = built.active;
        self.switching = built.switching;
        self.fade_from(old, old_eq, old_level, fade_secs);
        self.load(next, 0.0);
    }

    pub(super) fn apply_outgoing_volume(&self) -> Option<f64> {
        let outgoing = self.outgoing.as_ref()?;
        let done = (outgoing.began.elapsed().as_secs_f64()
            / outgoing.length.as_secs_f64().max(0.001))
        .min(1.0);
        let level = if self.levelling {
            gain_level(outgoing.gain.as_ref(), outgoing.by_album)
        } else {
            1.0
        };
        outgoing.playbin.set_property(
            "volume",
            (volume_gain(self.volume) * level * crossfade_out_gain(done)).clamp(0.0, 1.0),
        );
        outgoing.playbin.set_property("mute", self.muted);
        Some(done)
    }

    pub(super) fn step_outgoing(&mut self) {
        let ended_early = self
            .outgoing
            .as_ref()
            .and_then(|outgoing| outgoing.playbin.bus())
            .is_some_and(|bus| {
                while let Some(message) = bus.timed_pop(gst::ClockTime::ZERO) {
                    if matches!(
                        message.view(),
                        gst::MessageView::Eos(_) | gst::MessageView::Error(_)
                    ) {
                        return true;
                    }
                }
                false
            });
        if ended_early {
            self.drop_outgoing();
            return;
        }
        if self.apply_outgoing_volume().is_some_and(|done| done >= 1.0) {
            self.drop_outgoing();
        }
    }

    pub(super) fn drop_outgoing(&mut self) {
        if let Some(outgoing) = self.outgoing.take() {
            let _ = outgoing.playbin.set_state(gst::State::Null);
        }
    }

    pub(super) fn step_sleep(&mut self) {
        let Some(Sleep::At(deadline)) = self.sleep else {
            return;
        };
        if Instant::now() < deadline {
            return;
        }
        self.sleep = None;
        if self.want_playing && !self.released {
            self.drop_outgoing();
            self.drop_standby();
            self.fade = Some(Fade {
                kind: FadeKind::Linear,
                from: self.fade_gain,
                to: 0.0,
                began: Instant::now(),
                length: SLEEP_FADE,
            });
            self.sleep_fading = true;
        } else if self.outage.is_some() {
            self.set_playing(false);
        }
    }

    pub(super) fn step_fade(&mut self) {
        let Some(fade) = self.fade.as_ref() else {
            return;
        };
        let done =
            (fade.began.elapsed().as_secs_f64() / fade.length.as_secs_f64().max(0.001)).min(1.0);
        self.fade_gain = match fade.kind {
            FadeKind::CrossfadeIn => crossfade_in_gain(done),
            FadeKind::Linear => fade.from + (fade.to - fade.from) * done,
        };
        if done >= 1.0 {
            self.fade = None;
            if self.sleep_fading {
                self.sleep_fading = false;
                self.fade_gain = 0.0;
                self.apply_volume();
                self.set_playing(false);
                let _ = self.playbin.state(Some(gst::ClockTime::from_mseconds(50)));
                self.fade_gain = 1.0;
            }
        }
        self.apply_volume();
    }
}
