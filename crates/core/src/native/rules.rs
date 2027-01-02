use super::*;

pub(super) const SEEK_ARRIVED: f64 = 1.0;
pub(super) const SEEK_GIVE_UP: f64 = 4.0;
pub(super) const NOT_STARTED: f64 = 0.05;

pub fn shown_position(target: Option<(f64, f64)>, actual: Option<f64>) -> (Option<f64>, bool) {
    let loading = matches!(target, Some((wanted, _)) if wanted >= SEEK_ARRIVED)
        && actual.is_some_and(|now| now < NOT_STARTED);
    let actual = if loading { None } else { actual };
    match (target, actual) {
        (Some((wanted, waited)), Some(now)) => {
            if (now - wanted).abs() < SEEK_ARRIVED || waited >= SEEK_GIVE_UP {
                (Some(now), false)
            } else {
                (Some(wanted), true)
            }
        }
        (Some((wanted, _)), None) => (Some(wanted), true),
        (None, actual) => (actual, false),
    }
}

pub fn crossfade_due(crossfade: f64, length: f64, position: f64) -> bool {
    crossfade > 0.0
        && length.is_finite()
        && length >= crossfade * 3.0
        && length - position <= crossfade
}

/// Seconds before track end at which the next track begins prerolling for crossfade.
pub fn preload_lead_seconds(crossfade: f64) -> f64 {
    (crossfade.max(0.0) + PRELOAD_LEAD_MARGIN_SECONDS).max(MIN_PRELOAD_LEAD_SECONDS)
}

/// Returns whether the transition from `at` to `next` should crossfade rather than switch gaplessly.
pub fn should_crossfade(
    crossfade: f64,
    repeat: &str,
    tracks: &[Track],
    at: usize,
    next: usize,
    length: Option<f64>,
) -> bool {
    if crossfade <= 0.0 || repeat == "one" || next == at {
        return false;
    }
    if same_album(tracks.get(at), tracks.get(next)) {
        return false;
    }
    length.is_some_and(|len| len.is_finite() && len >= crossfade * 3.0)
}

/// Returns whether the active track is within the standby preload window for crossfade.
pub fn preload_due(crossfade: f64, length: f64, position: f64) -> bool {
    crossfade > 0.0
        && length.is_finite()
        && length >= crossfade * 3.0
        && length - position <= preload_lead_seconds(crossfade)
}

/// Equal-power incoming gain curve in `0.0..=1.0` across a crossfade.
pub fn crossfade_in_gain(done: f64) -> f64 {
    (done.clamp(0.0, 1.0) * std::f64::consts::FRAC_PI_2).sin()
}

/// Equal-power outgoing gain curve in `0.0..=1.0` across a crossfade.
pub fn crossfade_out_gain(done: f64) -> f64 {
    (done.clamp(0.0, 1.0) * std::f64::consts::FRAC_PI_2).cos()
}

/// Map a uniform UI slider position in `0..=1` onto a cubic perceptual loudness curve.
pub fn volume_gain(volume: f64) -> f64 {
    if !volume.is_finite() {
        return 0.0;
    }
    volume.clamp(0.0, 1.0).powi(3)
}

pub fn gain_level(gain: Option<&Gain>, by_album: bool) -> f64 {
    let Some(gain) = gain else { return 1.0 };
    let use_album = by_album && gain.album.is_some();
    let db = if use_album {
        gain.album
    } else {
        gain.track.or(gain.album)
    };
    let Some(db) = db else { return 1.0 };
    let peak = if use_album {
        gain.album_peak.or(gain.track_peak)
    } else {
        gain.track_peak.or(gain.album_peak)
    };
    let level = 10f64
        .powf(db / 20.0)
        .min(
            peak.filter(|peak| *peak > 0.0)
                .map_or(1.0, |peak| 1.0 / peak),
        )
        .min(1.0);
    (level * 1000.0).round() / 1000.0
}

/// Level to send along when handing a track to another device, if it needs turning down.
pub fn handed_level(tracks: &[Track], at: usize, levelling: bool) -> Option<f64> {
    let gain = tracks.get(at)?.gain.as_ref();
    let level = gain_level(gain, playing_an_album(tracks, at));
    (levelling && level > 0.0 && level < 1.0).then_some(level)
}

fn normalized_album(value: Option<&str>) -> Option<String> {
    let text = value?.trim();
    if text.is_empty() {
        return None;
    }
    let collapsed = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (!collapsed.is_empty()).then_some(collapsed)
}

fn normalized_album_id(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn same_local_album_dir(a: &Track, b: &Track) -> bool {
    let (Some(pa), Some(pb)) = (a.local_path.as_deref(), b.local_path.as_deref()) else {
        return false;
    };
    let (Some(da), Some(db)) = (
        std::path::Path::new(pa).parent(),
        std::path::Path::new(pb).parent(),
    ) else {
        return false;
    };
    !da.as_os_str().is_empty() && da == db
}

fn artist_credits(artist: &str) -> Vec<String> {
    let mut credits = Vec::new();
    let full = artist
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if full.is_empty() {
        return credits;
    }
    credits.push(full.clone());

    let mut normalized = String::with_capacity(full.len() + 16);
    for ch in full.chars() {
        match ch {
            '(' | ')' | '[' | ']' | '•' | '·' | ';' | ',' | '/' | '&' | '×' => {
                normalized.push('\n');
            }
            _ => normalized.push(ch),
        }
    }
    let mut with_joiners = String::with_capacity(normalized.len() + 16);
    for segment in normalized.split('\n') {
        let words: Vec<&str> = segment.split_whitespace().collect();
        let mut current: Vec<&str> = Vec::new();
        for word in words {
            if matches!(
                word,
                "feat." | "feat" | "ft." | "ft" | "featuring" | "with" | "x"
            ) {
                if !current.is_empty() {
                    with_joiners.push_str(&current.join(" "));
                    with_joiners.push('\n');
                    current.clear();
                }
            } else {
                current.push(word);
            }
        }
        if !current.is_empty() {
            with_joiners.push_str(&current.join(" "));
            with_joiners.push('\n');
        }
    }
    for piece in with_joiners.split('\n') {
        let trimmed = piece.trim();
        if !trimmed.is_empty() && !credits.iter().any(|existing| existing == trimmed) {
            credits.push(trimmed.to_string());
        }
    }
    credits
}

fn artists_overlap(a: &str, b: &str) -> bool {
    let ca = artist_credits(a);
    let cb = artist_credits(b);
    ca.iter().any(|item| cb.iter().any(|other| other == item))
}

pub(super) fn same_album(a: Option<&Track>, b: Option<&Track>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    if let (Some(id_a), Some(id_b)) = (
        normalized_album_id(a.album_id.as_deref()),
        normalized_album_id(b.album_id.as_deref()),
    ) && id_a == id_b
    {
        return true;
    }
    let (Some(alb_a), Some(alb_b)) = (
        normalized_album(a.album.as_deref()),
        normalized_album(b.album.as_deref()),
    ) else {
        return false;
    };
    if alb_a != alb_b {
        return false;
    }
    same_local_album_dir(a, b) || artists_overlap(&a.artist, &b.artist)
}

pub fn playing_an_album(tracks: &[Track], at: usize) -> bool {
    let here = tracks.get(at);
    same_album(here, at.checked_sub(1).and_then(|i| tracks.get(i)))
        || same_album(here, tracks.get(at + 1))
}

pub fn next_index(at: usize, length: usize, repeat: &str) -> Option<usize> {
    if repeat == "one" {
        return Some(at);
    }
    if at + 1 < length {
        Some(at + 1)
    } else if repeat == "all" && length > 1 {
        Some(0)
    } else {
        None
    }
}

pub fn next_repeat(repeat: &str) -> &'static str {
    match repeat {
        "off" => "all",
        "all" => "one",
        _ => "off",
    }
}

pub fn counts_as_play(heard: f64, length: f64) -> bool {
    length.is_finite()
        && length >= SHORTEST_SONG_SECONDS
        && heard >= (length / 2.0).min(LONGEST_WAIT_SECONDS)
}

pub fn heard_step(before: Option<f64>, now: f64) -> f64 {
    match before {
        Some(before) if now > before && now - before <= LONGEST_STEP_SECONDS => now - before,
        _ => 0.0,
    }
}

pub fn path_on_disk(track: &Track) -> Option<&str> {
    track
        .local_path
        .as_deref()
        .filter(|path| track.is_local() || std::path::Path::new(path).is_file())
}

pub fn source_for(relay: &Relay, track: &Track) -> Option<Url> {
    if let Some(path) = path_on_disk(track) {
        return Url::from_file_path(path).ok();
    }
    match &track.song_id {
        Some(song) => relay.song_address("full-song", song),
        None => relay.song_address("listen", &track.track_id),
    }
}

pub fn cover_for(server: &Url, track: &Track) -> Option<String> {
    let cover = track.cover.as_deref()?;
    if cover.starts_with("https://") || cover.starts_with("http://") {
        return Some(cover.to_string());
    }
    cover
        .starts_with('/')
        .then(|| server.join(cover).ok().map(String::from))
        .flatten()
}

pub(super) fn fill_track_info(
    tracks: &mut [Track],
    track_id: &str,
    album: Option<&str>,
    cover: Option<&str>,
) {
    for track in tracks.iter_mut() {
        if track.track_id != track_id {
            continue;
        }
        if track.album.is_none() {
            track.album = album.map(str::to_string);
        }
        if track.cover.is_none() {
            track.cover = cover.map(str::to_string);
        }
    }
}
