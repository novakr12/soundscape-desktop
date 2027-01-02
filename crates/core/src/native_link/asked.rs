use super::*;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Asked {
    Hello,
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek {
        time: f64,
    },
    Volume {
        volume: f64,
    },
    Take {
        #[serde(deserialize_with = "handed_tracks")]
        tracks: Vec<Track>,
        position: usize,
        #[serde(default)]
        time: f64,
        #[serde(default = "yes")]
        playing: bool,
    },
    Send {
        to: String,
    },
    Enqueue {
        #[serde(deserialize_with = "handed_track")]
        track: Box<Track>,
        #[serde(default)]
        next: bool,
    },
    Shuffle {
        on: bool,
    },
    Repeat {
        mode: String,
    },
    Jump {
        ahead: usize,
    },
    Remove {
        ahead: usize,
    },
    Move {
        from: usize,
        to: usize,
    },
    SaveQueue {
        id: String,
        name: String,
    },
    Sleep {
        kind: String,
        #[serde(default)]
        seconds: Option<f64>,
    },
    Autoplay {
        on: bool,
    },
    Fullscreen {
        #[serde(default)]
        on: Option<bool>,
    },
    Accent {
        #[serde(default, deserialize_with = "hex_color")]
        accent: Option<u32>,
        #[serde(default, rename = "fromCover")]
        from_cover: bool,
        #[serde(default, rename = "coverMatched")]
        cover_matched: bool,
    },
}

#[derive(Deserialize)]
struct Handed {
    #[serde(flatten)]
    track: Track,
    #[serde(default)]
    level: Option<f64>,
}

impl Handed {
    fn into_track(self) -> Track {
        let gain = self.track.gain.or(self.level.and_then(Gain::from_level));
        Track { gain, ..self.track }
    }
}

fn handed_track<'de, D: serde::Deserializer<'de>>(found: D) -> Result<Box<Track>, D::Error> {
    Ok(Box::new(Handed::deserialize(found)?.into_track()))
}

fn handed_tracks<'de, D: serde::Deserializer<'de>>(found: D) -> Result<Vec<Track>, D::Error> {
    let tracks = Vec::<Handed>::deserialize(found)?;
    Ok(tracks.into_iter().map(Handed::into_track).collect())
}

pub fn asked(message: &str) -> Option<Asked> {
    serde_json::from_str(message.strip_prefix(ASKED)?).ok()
}

pub(super) fn with_player<T>(app: &AppHandle, read: impl FnOnce(&Player) -> T) -> Option<T> {
    let state = app.state::<AppState>();
    let player = state.native.locked();
    player.as_ref().map(read)
}

pub(super) fn settled(app: &AppHandle) -> Option<Option<Snapshot>> {
    match with_player(app, Player::snapshot) {
        Some(None) => None,
        Some(snapshot) => Some(snapshot),
        None => Some(None),
    }
}

pub fn active(app: &AppHandle) -> bool {
    with_player(app, |_| ()).is_some()
}

pub fn preview(app: &AppHandle) -> Option<Preview> {
    with_player(app, Player::preview).flatten()
}

pub fn control(app: &AppHandle, action: &str, seconds: f64) -> bool {
    if action == "shuffle" {
        return set_shuffle(app, !SHUFFLE.load(Ordering::Relaxed));
    }
    let Some(command) = native::command_for(action, seconds) else {
        return false;
    };
    let sent = with_player(app, |player| player.send(command)).is_some();
    if sent {
        report_soon(app);
    }
    sent
}

pub fn wanted(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let config = state.config();
    state.native_player && config.connected() && !state.signed_out()
}

/// A player that is still playing stays in charge, even once the server signed the app out.
pub(super) fn in_use(app: &AppHandle) -> bool {
    active(app) || wanted(app)
}

pub fn heard(app: &AppHandle, message: &str) -> bool {
    let Some(asked) = asked(message) else {
        return false;
    };
    let setting_volume = matches!(asked, Asked::Volume { volume } if (0.0..=1.0).contains(&volume));
    if let Some(mut page) = carried(message) {
        if setting_volume {
            page.volume = None;
        }
        apply(app, page);
    }
    handle_asked(app, asked, false);
    true
}

pub fn from_page(app: &AppHandle, asked: Asked) {
    handle_asked(app, asked, true);
}

pub(super) fn handle_asked(app: &AppHandle, asked: Asked, sync_page: bool) {
    if !in_use(app) {
        return;
    }
    let send = |command: Command| {
        with_player(app, |player| player.send(command));
    };
    match asked {
        Asked::Hello => {
            reset_report();
            RUN_WAKE.notify_one();
        }
        Asked::Play => send(Command::Play),
        Asked::Pause => send(Command::Pause),
        Asked::Toggle => send(Command::Toggle),
        Asked::Next => send(Command::Next),
        Asked::Previous => send(Command::Previous),
        Asked::Seek { time } if time.is_finite() && time >= 0.0 => send(Command::SeekTo(time)),
        Asked::Volume { volume } if (0.0..=1.0).contains(&volume) => {
            {
                let mut stored = SETTINGS.locked();
                *stored = stored.with_volume(volume);
            }
            send(Command::Volume(volume));
            if sync_page {
                app.host().eval(MAIN, volume_script(volume));
            }
            save_volume_later(app);
            crate::mini::wake();
            crate::media::poke();
            return;
        }
        Asked::Take {
            tracks,
            position,
            time,
            playing,
        } => start(app, tracks, position, time, playing),
        Asked::Send { to } if is_device_id(&to) => send_elsewhere(app, to),
        Asked::Enqueue { track, next } => {
            if active(app) {
                send(Command::Enqueue(track, next));
            } else {
                start(app, vec![*track], 0, 0.0, true);
            }
        }
        Asked::Repeat { mode } if REPEAT_MODES.contains(&mode.as_str()) => {
            send(Command::SetRepeat(mode))
        }
        Asked::Shuffle { on } => {
            SHUFFLE.store(on, Ordering::Relaxed);
            send(Command::Shuffle(Some(on)));
        }
        Asked::Jump { ahead } if (1..=MOST_UP_NEXT).contains(&ahead) => send(Command::Jump(ahead)),
        Asked::Remove { ahead } if (1..=MOST_UP_NEXT).contains(&ahead) => {
            send(Command::Remove(ahead))
        }
        Asked::Move { from, to }
            if (1..=MOST_UP_NEXT).contains(&from)
                && (1..=MOST_UP_NEXT).contains(&to)
                && from != to =>
        {
            send(Command::Move(from, to))
        }
        Asked::SaveQueue { id, name } => {
            save_queue_as_playlist(app, id, name);
            return;
        }
        Asked::Sleep { kind, seconds } => {
            let request = match kind.as_str() {
                "song" => Some(SleepRequest::AfterSong),
                "time" => seconds
                    .filter(|s| s.is_finite() && *s >= 1.0)
                    .map(SleepRequest::Seconds),
                _ => None,
            };
            send(Command::Sleep(request));
        }
        Asked::Autoplay { on } => {
            let state = app.state::<AppState>();
            if state.config().autoplay != on {
                state.update(|config| config.autoplay = on);
            }
            return;
        }
        Asked::Fullscreen { on } => {
            app.host().fullscreen(on);
            return;
        }
        Asked::Accent {
            accent,
            from_cover,
            cover_matched,
        } => {
            apply_dynamic_accent(app, accent, from_cover, cover_matched);
            return;
        }
        _ => {}
    }
    report_soon(app);
    crate::mini::wake();
    crate::media::poke();
}
