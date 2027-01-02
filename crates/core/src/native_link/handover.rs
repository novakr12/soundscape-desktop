use super::*;

pub(super) fn scrobbles(server: Url, token: String, dir: PathBuf) -> native::Report {
    Box::new(move |kind, track| {
        let server = server.clone();
        let token = token.clone();
        let dir = dir.clone();
        async_runtime::spawn(async move {
            let listened_at = crate::config::now_seconds();
            let path = if kind == "play" {
                "/api/play"
            } else {
                "/api/now-playing"
            };
            let Ok(address) = crate::server::address(&server, path) else {
                return;
            };
            let mut body = json!({ "trackId": track.track_id });
            if let Some(song) = &track.song_id {
                body["songId"] = Value::from(song.clone());
            }
            let answer =
                crate::server::answer(crate::server::client().post(address).json(&body), &token)
                    .await;
            if kind != "play" || !matches!(answer, Err(Failure::Offline)) {
                return;
            }
            let listen = Listen {
                listened_at,
                track: crate::scrobble::Track {
                    artist: track.artist,
                    title: track.title,
                    album: track.album,
                    length_ms: track.duration.map(|seconds| (seconds * 1000.0) as u64),
                },
                player: "Soundscape Desktop".into(),
            };
            if let Err(error) = Queue::new(&dir).push(listen) {
                eprintln!("Couldn't keep a play to send later: {error}");
            }
        });
    })
}

pub fn queue_window(tracks: Vec<Track>, position: usize) -> Option<(Vec<Track>, usize)> {
    if tracks.is_empty() || position >= tracks.len() {
        return None;
    }
    let from = position
        .saturating_sub(MOST_TRACKS / 2)
        .min(tracks.len().saturating_sub(MOST_TRACKS));
    let part: Vec<Track> = tracks.into_iter().skip(from).take(MOST_TRACKS).collect();
    Some((part, position - from))
}

static PLAYER_GEN: AtomicU64 = AtomicU64::new(0);

pub(super) fn current_player_gen() -> u64 {
    PLAYER_GEN.load(Ordering::Acquire)
}

pub(super) fn start_handover(
    app: &AppHandle,
    server: Url,
    token: String,
    handover: Handover,
) -> bool {
    let state = app.state::<AppState>();
    let mut current = state.native.locked();
    current.take();
    PLAYER_GEN.fetch_add(1, Ordering::AcqRel);
    match native::start(
        server.clone(),
        token.clone(),
        handover,
        scrobbles(server, token, state.dir.clone()),
    ) {
        Ok(player) => {
            *current = Some(player);
            true
        }
        Err(error) => {
            eprintln!("The built-in player couldn't start: {error}");
            false
        }
    }
}

pub(super) fn start(
    app: &AppHandle,
    tracks: Vec<Track>,
    position: usize,
    time: f64,
    playing: bool,
) {
    let Some((tracks, position)) = queue_window(tracks, position) else {
        return;
    };
    let Some((server, token)) = crate::server::credentials(app) else {
        return;
    };
    let before = with_player(app, Player::snapshot).flatten();
    let repeat = before
        .as_ref()
        .map_or_else(|| "off".to_string(), |now| now.repeat.clone());
    let sleep = before
        .and_then(|now| now.sleep)
        .map(SleepSnapshot::into_request);
    let shuffle = SHUFFLE.load(Ordering::Relaxed);
    let handover = Handover {
        tracks,
        position,
        time: time.max(0.0),
        playing,
        volume: settings().volume,
        muted: settings().muted,
        levelling: settings().levelling,
        repeat,
        crossfade: settings().crossfade,
        stream_quality: 0,
        shuffle,
        restored: false,
        unshuffled: None,
        visualizer: settings().visualizer,
        equalizer: settings().equalizer,
        sleep,
    };
    start_handover(app, server, token, handover);
}

/// Local files exist only here, so they stay behind, and there is nothing to send while one plays.
pub(super) fn take_command(queue: &SavedQueue, levelling: bool) -> Option<Value> {
    if queue.tracks.get(queue.position)?.is_local() {
        return None;
    }
    let sendable = |track: &Track| !track.is_local();
    let position = (queue.tracks[..queue.position].iter())
        .filter(|track| sendable(track))
        .count();
    let tracks: Vec<Value> = (queue.tracks.iter().enumerate())
        .filter(|(_, track)| sendable(track))
        .map(|(at, track)| {
            let mut item = track_json(track);
            if let Some(length) = track.duration {
                item["duration"] = Value::from(length);
            }
            if let Some(level) = native::handed_level(&queue.tracks, at, levelling) {
                item["level"] = Value::from(level);
            }
            item
        })
        .collect();
    Some(json!({
        "do": "take",
        "tracks": tracks,
        "position": position,
        "time": queue.time,
        "playing": true,
    }))
}

pub(super) fn send_elsewhere(app: &AppHandle, to: String) {
    let Some((server, token)) = crate::server::credentials(app) else {
        return;
    };
    let Some(queue) = with_player(app, |player| player.saved_state(server.as_str())).flatten()
    else {
        return;
    };
    let Some(command) = take_command(&queue, settings().levelling) else {
        eprintln!("Local files can't be sent to another device.");
        return;
    };
    let body = json!({ "to": to, "command": command });
    let app = app.clone();
    async_runtime::spawn(async move {
        let Ok(address) = crate::server::address(&server, "/api/devices/command") else {
            return;
        };
        let sent = crate::server::answer(crate::server::client().post(address).json(&body), &token)
            .await
            .is_ok();
        if sent {
            with_player(&app, |player| player.send(Command::Pause));
            report_soon(&app);
        }
    });
}
