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

pub(super) fn start_handover(
    app: &AppHandle,
    server: Url,
    token: String,
    handover: Handover,
) -> bool {
    let state = app.state::<AppState>();
    let mut current = state.native.locked();
    current.take();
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
    let shuffle = before.is_some_and(|now| now.shuffle) || SHUFFLE.load(Ordering::Relaxed);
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
    };
    start_handover(app, server, token, handover);
}

pub(super) fn send_elsewhere(app: &AppHandle, to: String) {
    let Some(now) = with_player(app, Player::snapshot).flatten() else {
        return;
    };
    let Some((server, token)) = crate::server::credentials(app) else {
        return;
    };
    let mut tracks = vec![now.track.clone()];
    tracks.extend(now.up_next.iter().cloned());
    let body = json!({
        "to": to,
        "command": {
            "do": "take",
            "tracks": tracks.iter().map(|track| {
                let mut item = track_json(track);
                if let Some(length) = track.duration {
                    item["duration"] = Value::from(length);
                }
                item
            }).collect::<Vec<_>>(),
            "position": 0,
            "time": now.time.max(0.0),
            "playing": true,
        },
    });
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
