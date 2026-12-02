use super::*;

#[derive(Deserialize)]
pub(super) struct AlbumInfo {
    #[serde(default)]
    pub(super) album: Option<String>,
    #[serde(default)]
    pub(super) cover: Option<String>,
}

pub(super) fn safe_cover_value(cover: Option<String>) -> Option<String> {
    cover.map(|value| value.trim().to_string()).filter(|value| {
        value.starts_with("https://")
            || value.starts_with("http://")
            || (value.starts_with('/') && !value.starts_with("//"))
    })
}

pub fn track_path(track_id: &str) -> String {
    let mut path = String::from("/api/listen/");
    for byte in track_id.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            path.push(byte as char);
        } else {
            path.push_str(&format!("%{byte:02X}"));
        }
    }
    path
}

pub(super) async fn find_album(app: AppHandle, track_id: String) {
    let Some((server, token)) = crate::server::credentials(&app) else {
        return;
    };
    let Ok(info) = crate::server::get_json::<AlbumInfo>(
        &server,
        &token,
        &track_path(&track_id),
        &[("info", "")],
    )
    .await
    else {
        return;
    };
    let album = info
        .album
        .map(|album| album.trim().to_string())
        .filter(|album| !album.is_empty());
    let cover = safe_cover_value(info.cover);
    if album.is_some() || cover.is_some() {
        with_player(&app, |player| {
            player.send(Command::TrackInfo {
                track_id,
                album,
                cover,
            })
        });
        RUN_WAKE.notify_one();
        crate::mini::wake();
    }
}

pub(super) const RADIO_REMEMBERS: usize = 300;

pub(super) const REFILL_BELOW: usize = 3;

#[derive(Deserialize)]
pub(super) struct RadioSongs {
    #[serde(default)]
    pub(super) songs: Vec<Track>,
}

pub fn needs_more(snapshot: &Snapshot, autoplay: bool) -> bool {
    autoplay && snapshot.repeat == "off" && snapshot.up_next.len() < REFILL_BELOW
}

pub fn radio_body(snapshot: &Snapshot, played: &VecDeque<String>) -> Value {
    let queued = || std::iter::once(&snapshot.track).chain(snapshot.up_next.iter());
    let exclude: Vec<&str> = queued()
        .filter_map(|track| track.song_id.as_deref())
        .collect();
    let skip_tracks: Vec<&str> = played
        .iter()
        .map(String::as_str)
        .chain(queued().map(|track| track.track_id.as_str()))
        .collect();
    json!({
        "trackId": snapshot.track.track_id,
        "artist": snapshot.track.artist,
        "title": snapshot.track.title,
        "continuing": true,
        "exclude": exclude,
        "skipTracks": skip_tracks,
    })
}

pub(super) fn remember_played(played: &mut VecDeque<String>, track_id: &str) {
    if played.back().map(String::as_str) == Some(track_id) {
        return;
    }
    played.push_back(track_id.to_string());
    while played.len() > RADIO_REMEMBERS {
        played.pop_front();
    }
}

pub(super) async fn keep_going(app: AppHandle, body: Value) {
    let Some((server, token)) = crate::server::credentials(&app) else {
        return;
    };
    let Ok(address) = crate::server::address(&server, "/api/radio") else {
        return;
    };
    let request = crate::server::client().post(address).json(&body);
    let Ok(response) = crate::server::answer(request, &token).await else {
        return;
    };
    let Ok(found) = response.json::<RadioSongs>().await else {
        return;
    };
    for track in found.songs {
        with_player(&app, |player| {
            player.send(Command::Enqueue(Box::new(track), false))
        });
    }
}
