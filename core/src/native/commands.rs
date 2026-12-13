use super::*;

impl Engine {
    pub(super) fn handle(&mut self, command: Command) -> bool {
        if !matches!(
            command,
            Command::Volume(_)
                | Command::Settings { .. }
                | Command::SetRepeat(_)
                | Command::Shuffle(_)
                | Command::Sleep(_)
                | Command::Enqueue(..)
                | Command::EnqueueMany(..)
                | Command::AppendRadio(_)
                | Command::TrackInfo { .. }
                | Command::Remove(_)
                | Command::RemoveAt(_)
                | Command::Move(..)
                | Command::MoveAt(..)
        ) {
            self.drop_outgoing();
            if self.fade.is_some() {
                self.fade = None;
                self.sleep_fading = false;
                self.fade_gain = 1.0;
                self.apply_volume();
            }
        }
        match command {
            Command::Play => self.set_playing(true),
            Command::Pause => self.set_playing(false),
            Command::Toggle => self.set_playing(!self.want_playing),
            Command::Next => self.move_by(1),
            Command::Previous => self.move_by(-1),
            Command::SeekBy(step) => {
                let now = self.position();
                self.seek(now + step);
            }
            Command::SeekTo(seconds) => self.seek(seconds),
            Command::Repeat => {
                let mut queue = self.queue.locked();
                queue.repeat = next_repeat(&queue.repeat).to_string();
            }
            Command::SetRepeat(mode) => {
                self.queue.locked().repeat = mode;
            }
            Command::Shuffle(on) => {
                let mut queue = self.queue.locked();
                let on = on.unwrap_or(queue.unshuffled.is_none());
                queue.set_shuffle(on);
            }
            Command::Volume(volume) => {
                self.volume = volume.clamp(0.0, 1.0);
                self.muted = false;
                self.apply_volume();
            }
            Command::Sleep(request) => {
                if self.sleep_fading {
                    self.sleep_fading = false;
                    self.fade = None;
                    self.fade_gain = 1.0;
                    self.apply_volume();
                }
                let (next_sleep, after_song) = match request {
                    None => (None, false),
                    Some(SleepRequest::AfterSong) => (Some(Sleep::AfterSong), true),
                    Some(SleepRequest::Seconds(secs)) => {
                        let bounded = if secs.is_finite() {
                            secs.clamp(1.0, 86_400.0)
                        } else {
                            1.0
                        };
                        (
                            Some(Sleep::At(Instant::now() + Duration::from_secs_f64(bounded))),
                            false,
                        )
                    }
                };
                self.sleep = next_sleep;
                self.queue.locked().sleep_after_song = after_song;
            }
            Command::TrackInfo {
                track_id,
                album,
                cover,
            } => {
                let mut queue = self.queue.locked();
                fill_track_info(
                    &mut queue.tracks,
                    &track_id,
                    album.as_deref(),
                    cover.as_deref(),
                );
                queue.bump();
            }
            Command::Enqueue(track, next) => {
                let mut queue = self.queue.locked();
                let at = insert_at(queue.at, queue.tracks.len(), next);
                if let Some(original) = queue.unshuffled.as_mut() {
                    let entry = (track.track_id.clone(), track.song_id.clone());
                    if next {
                        original.insert(0, entry);
                    } else {
                        original.push(entry);
                    }
                }
                queue.tracks.insert(at, *track);
                queue.coming = shifted(queue.coming, at);
                queue.bump();
            }
            Command::EnqueueMany(batch, next) => {
                let changed = !batch.is_empty();
                let needs_reload = {
                    let mut queue = self.queue.locked();
                    let at = queue.at;
                    let coming = queue.coming;
                    let repeat = queue.repeat.clone();
                    let Queue {
                        tracks, unshuffled, ..
                    } = &mut *queue;
                    let (next_coming, reload) =
                        enqueue_many(tracks, at, batch, next, coming, &repeat, unshuffled);
                    queue.coming = next_coming;
                    if changed {
                        queue.bump();
                    }
                    reload
                };
                if needs_reload {
                    self.reload_current_in_place();
                }
            }
            Command::AppendRadio(batch) => {
                let changed = !batch.is_empty();
                let needs_reload = {
                    let mut queue = self.queue.locked();
                    let mut at = queue.at;
                    let coming = queue.coming;
                    let repeat = queue.repeat.clone();
                    let Queue {
                        tracks, unshuffled, ..
                    } = &mut *queue;
                    let (next_coming, reload) =
                        append_radio(tracks, &mut at, batch, coming, &repeat, unshuffled);
                    queue.at = at;
                    queue.coming = next_coming;
                    if changed {
                        queue.bump();
                    }
                    reload
                };
                if needs_reload {
                    self.reload_current_in_place();
                }
            }
            Command::Settings {
                volume,
                muted,
                levelling,
                crossfade,
                visualizer,
                equalizer,
            } => {
                self.volume = volume.clamp(0.0, 1.0);
                self.muted = muted;
                self.levelling = levelling;
                self.crossfade = crossfade.max(0.0);
                self.queue.locked().crossfade = self.crossfade;
                if self.visualizer != visualizer {
                    self.visualizer = visualizer;
                    if let Some(ref spec) = self.spectrum_element {
                        spec.set_property("post-messages", visualizer.on);
                    }
                    self.levels.clear();
                    self.smooth_bins.clear();
                    if !visualizer.on {
                        self.heard_ahead.clear();
                    }
                    self.show_spectrum();
                }
                if self.equalizer != equalizer {
                    self.equalizer = equalizer;
                    if let Some(ref eq) = self.equalizer_element {
                        apply_equalizer(eq, equalizer);
                    }
                    if let Some(ref outgoing) = self.outgoing {
                        if let Some(ref eq) = outgoing.equalizer_element {
                            apply_equalizer(eq, equalizer);
                        }
                    }
                    if let Some(ref standby) = self.standby {
                        if let Some(ref eq) = standby.built.equalizer {
                            apply_equalizer(eq, equalizer);
                        }
                    }
                }
                self.apply_volume();
            }
            Command::Jump(ahead) => {
                let (at, length) = {
                    let queue = self.queue.locked();
                    (queue.at, queue.tracks.len())
                };
                if ahead > 0 && at + ahead < length {
                    let target = at + ahead;
                    if !self.promote_standby_for(target, None) {
                        self.load(target, 0.0);
                    }
                }
            }
            Command::JumpAt(target) => {
                let length = self.queue.locked().tracks.len();
                if target < length && !self.promote_standby_for(target, None) {
                    self.load(target, 0.0);
                }
            }
            Command::Remove(ahead) => {
                let needs_reload = {
                    let mut queue = self.queue.locked();
                    let at = queue.at;
                    let coming = queue.coming;
                    let Queue {
                        tracks, unshuffled, ..
                    } = &mut *queue;
                    if let Some((next_coming, reload)) =
                        remove_upcoming(tracks, at, ahead, coming, unshuffled)
                    {
                        queue.coming = next_coming;
                        queue.bump();
                        reload
                    } else {
                        false
                    }
                };
                if needs_reload {
                    self.reload_current_in_place();
                }
            }
            Command::RemoveAt(target) => {
                let needs_reload = {
                    let mut queue = self.queue.locked();
                    let mut at = queue.at;
                    let coming = queue.coming;
                    let Queue {
                        tracks, unshuffled, ..
                    } = &mut *queue;
                    if let Some((next_coming, reload)) =
                        remove_at(tracks, &mut at, target, coming, unshuffled)
                    {
                        queue.at = at;
                        queue.coming = next_coming;
                        queue.bump();
                        reload
                    } else {
                        false
                    }
                };
                if needs_reload {
                    self.reload_current_in_place();
                }
            }
            Command::Move(from, to) => {
                let needs_reload = {
                    let mut queue = self.queue.locked();
                    let at = queue.at;
                    let coming = queue.coming;
                    let repeat = queue.repeat.clone();
                    if let Some((next_coming, reload)) =
                        move_upcoming(&mut queue.tracks, at, from, to, coming, &repeat)
                    {
                        queue.coming = next_coming;
                        queue.bump();
                        reload
                    } else {
                        false
                    }
                };
                if needs_reload {
                    self.reload_current_in_place();
                }
            }
            Command::MoveAt(from, to) => {
                let needs_reload = {
                    let mut queue = self.queue.locked();
                    let mut at = queue.at;
                    let coming = queue.coming;
                    let repeat = queue.repeat.clone();
                    if let Some((next_coming, reload)) =
                        move_at(&mut queue.tracks, &mut at, from, to, coming, &repeat)
                    {
                        queue.at = at;
                        queue.coming = next_coming;
                        queue.bump();
                        reload
                    } else {
                        false
                    }
                };
                if needs_reload {
                    self.reload_current_in_place();
                }
            }
            Command::Stop => {
                self.buffering = false;
                self.drop_standby();
                let _ = self.playbin.set_state(gst::State::Null);
                trim_heap();
                return false;
            }
        }
        true
    }
}
