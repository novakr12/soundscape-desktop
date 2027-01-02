use super::*;

pub(super) const QUEUE_FILE: &str = "player-queue.json";

pub(super) const SAVE_QUEUE_EVERY: Duration = Duration::from_secs(15);

pub(super) static QUEUE_IO: Mutex<()> = Mutex::new(());

pub fn queue_path(dir: &Path) -> PathBuf {
    dir.join(QUEUE_FILE)
}

pub fn save_saved_queue(dir: &Path, saved: &SavedQueue) -> std::io::Result<()> {
    let _guard = QUEUE_IO.locked();
    fs::create_dir_all(dir)?;
    let path = queue_path(dir);
    let temporary = dir.join(format!("player-queue.json.new.{}", std::process::id()));
    let bytes = serde_json::to_vec(saved)?;
    let written = (|| -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temporary)?;
        #[cfg(unix)]
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

pub fn clear_saved_queue(dir: &Path) {
    let _guard = QUEUE_IO.locked();
    let _ = fs::remove_file(queue_path(dir));
}

pub fn load_saved_queue(dir: &Path, server: &Url) -> Option<SavedQueue> {
    let _guard = QUEUE_IO.locked();
    let text = fs::read_to_string(queue_path(dir)).ok()?;
    let saved: SavedQueue = serde_json::from_str(&text).ok()?;
    if saved.server != server.as_str() {
        return None;
    }
    let (tracks, position) = queue_window(saved.tracks, saved.position)?;
    let repeat = if REPEAT_MODES.contains(&saved.repeat.as_str()) {
        saved.repeat
    } else {
        "off".into()
    };
    let time = if saved.time.is_finite() && saved.time > 0.0 {
        saved.time
    } else {
        0.0
    };
    let unshuffled = if saved.shuffle {
        saved.unshuffled
    } else {
        None
    };
    Some(SavedQueue {
        server: saved.server,
        tracks,
        position,
        time,
        repeat,
        shuffle: saved.shuffle,
        unshuffled,
    })
}

pub fn save_now(app: &AppHandle) {
    let Some((server, _)) = crate::server::credentials(app) else {
        return;
    };
    let Some(Some(saved)) = with_player(app, |player| player.saved_state(server.as_str())) else {
        return;
    };
    let dir = app.state::<AppState>().dir.clone();
    let _ = save_saved_queue(&dir, &saved);
}

pub fn clear_saved(app: &AppHandle) {
    let dir = app.state::<AppState>().dir.clone();
    clear_saved_queue(&dir);
}

pub fn restore(app: &AppHandle) {
    if !wanted(app) || active(app) {
        return;
    }
    let Some((server, token)) = crate::server::credentials(app) else {
        return;
    };
    let dir = app.state::<AppState>().dir.clone();
    let Some(saved) = load_saved_queue(&dir, &server) else {
        return;
    };
    SHUFFLE.store(saved.shuffle, Ordering::Relaxed);
    let handover = Handover {
        tracks: saved.tracks,
        position: saved.position,
        time: saved.time,
        playing: false,
        volume: settings().volume,
        muted: settings().muted,
        levelling: settings().levelling,
        repeat: saved.repeat,
        crossfade: settings().crossfade,
        stream_quality: 0,
        shuffle: saved.shuffle,
        restored: true,
        unshuffled: saved.unshuffled,
        visualizer: settings().visualizer,
        equalizer: settings().equalizer,
        sleep: None,
    };
    if start_handover(app, server, token, handover) {
        crate::media::poke();
        crate::mini::wake();
        report_soon(app);
    }
}

pub(super) fn save_queue_as_playlist(app: &AppHandle, id: String, name: String) {
    let fail = |message: &str| {
        let detail = json!({ "id": id, "ok": false, "error": message });
        app.host().eval(MAIN, queue_saved_script(&detail));
    };
    let name = name.trim().to_string();
    if name.is_empty() {
        fail("Give the playlist a name.");
        return;
    }
    let tracks = with_player(app, Player::queue_tracks).unwrap_or_default();
    if tracks.is_empty() {
        fail("The queue is empty.");
        return;
    }
    let Some((server, token)) = crate::server::credentials(app) else {
        fail("Log in to save playlists.");
        return;
    };
    let payload_tracks: Vec<Value> = tracks
        .into_iter()
        .take(MOST_TRACKS)
        .map(|track| {
            let mut item = json!({
                "trackId": track.track_id,
                "title": track.title,
                "artist": track.artist,
            });
            if let Some(song_id) = track.song_id {
                item["songId"] = Value::from(song_id);
            }
            item
        })
        .collect();
    let body = json!({ "name": name, "tracks": payload_tracks });
    let app = app.clone();
    async_runtime::spawn(async move {
        let detail = match crate::server::address(&server, "/api/music/queue-playlist") {
            Err(_) => json!({ "id": id, "ok": false, "error": "Could not save playlist." }),
            Ok(address) => {
                let sent = crate::server::client()
                    .post(address)
                    .timeout(Duration::from_secs(30))
                    .header("authorization", format!("Token {token}"))
                    .json(&body)
                    .send()
                    .await;
                match sent {
                    Err(_) => {
                        json!({ "id": id, "ok": false, "error": "Could not reach Soundscape." })
                    }
                    Ok(response) => {
                        let ok = response.status().is_success();
                        let answered = response.json::<Value>().await.ok();
                        if ok {
                            let saved = answered
                                .as_ref()
                                .and_then(|v| v.get("saved"))
                                .and_then(Value::as_u64)
                                .unwrap_or(0);
                            let total = answered
                                .as_ref()
                                .and_then(|v| v.get("total"))
                                .and_then(Value::as_u64)
                                .unwrap_or(0);
                            let missing = answered
                                .as_ref()
                                .and_then(|v| v.get("missing"))
                                .and_then(Value::as_u64)
                                .unwrap_or(0);
                            let saved_name = answered
                                .as_ref()
                                .and_then(|v| v.get("name"))
                                .and_then(Value::as_str)
                                .unwrap_or(&name);
                            json!({
                                "id": id,
                                "ok": true,
                                "name": saved_name,
                                "saved": saved,
                                "total": total,
                                "missing": missing,
                            })
                        } else {
                            let message = answered
                                .as_ref()
                                .and_then(|v| v.get("error"))
                                .and_then(Value::as_str)
                                .unwrap_or("Could not save playlist.");
                            json!({ "id": id, "ok": false, "error": message })
                        }
                    }
                }
            }
        };
        app.host().eval(MAIN, queue_saved_script(&detail));
    });
}
