use super::*;

pub fn insert_at(at: usize, length: usize, next: bool) -> usize {
    if next { (at + 1).min(length) } else { length }
}

pub fn shuffle_tracks(tracks: &mut [Track], seed: u64) {
    let mut state = seed | 1;
    for i in (1..tracks.len()).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state % (i as u64 + 1)) as usize;
        tracks.swap(i, j);
    }
}

pub fn restore_order(original: &[(String, Option<String>)], upcoming: Vec<Track>) -> Vec<Track> {
    let mut slots: std::collections::HashMap<
        (String, Option<String>),
        std::collections::VecDeque<usize>,
    > = std::collections::HashMap::with_capacity(upcoming.len());
    for (idx, track) in upcoming.iter().enumerate() {
        slots
            .entry((track.track_id.clone(), track.song_id.clone()))
            .or_default()
            .push_back(idx);
    }
    let mut left: Vec<Option<Track>> = upcoming.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(left.len());
    for key in original {
        if let Some(track) = slots
            .get_mut(key)
            .and_then(|indices| indices.pop_front())
            .and_then(|idx| left[idx].take())
        {
            out.push(track);
        }
    }
    out.extend(left.into_iter().flatten());
    out
}

pub(super) fn seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |since| since.as_nanos() as u64)
}

pub fn shifted(coming: Option<usize>, inserted: usize) -> Option<usize> {
    coming.map(|index| if index >= inserted { index + 1 } else { index })
}

pub fn repeat_coming(
    at: usize,
    len: usize,
    coming: Option<usize>,
    repeat: &str,
) -> (Option<usize>, bool) {
    if coming.is_some() && next_index(at, len, repeat) != coming {
        (None, true)
    } else {
        (coming, false)
    }
}

pub fn remove_upcoming(
    tracks: &mut Vec<Track>,
    at: usize,
    ahead: usize,
    coming: Option<usize>,
    unshuffled: &mut Option<Vec<(String, Option<String>)>>,
) -> Option<(Option<usize>, bool)> {
    if ahead == 0 || at + ahead >= tracks.len() {
        return None;
    }
    let target = at + ahead;
    let removed = tracks.remove(target);
    if let Some(original) = unshuffled.as_mut()
        && let Some(found) = original
            .iter()
            .position(|(id, song_id)| *id == removed.track_id && *song_id == removed.song_id)
    {
        original.remove(found);
    }
    Some(match coming {
        Some(c) if c == target => (None, true),
        Some(c) if c > target => (Some(c - 1), false),
        other => (other, false),
    })
}

pub fn move_upcoming(
    tracks: &mut Vec<Track>,
    at: usize,
    from: usize,
    to: usize,
    coming: Option<usize>,
    repeat: &str,
) -> Option<(Option<usize>, bool)> {
    if from == 0 || to == 0 || from == to || at + from >= tracks.len() || at + to >= tracks.len() {
        return None;
    }
    let src = at + from;
    let dst = at + to;
    let item = tracks.remove(src);
    tracks.insert(dst, item);
    let shifted_coming = coming.map(|c| {
        if c == src {
            dst
        } else if src < dst && src < c && c <= dst {
            c - 1
        } else if dst < src && dst <= c && c < src {
            c + 1
        } else {
            c
        }
    });
    if coming.is_some() && next_index(at, tracks.len(), repeat) != shifted_coming {
        Some((None, true))
    } else {
        Some((shifted_coming, false))
    }
}

pub fn remove_at(
    tracks: &mut Vec<Track>,
    at: &mut usize,
    target: usize,
    coming: Option<usize>,
    unshuffled: &mut Option<Vec<(String, Option<String>)>>,
) -> Option<(Option<usize>, bool)> {
    if target >= tracks.len() || target == *at {
        return None;
    }
    let removed = tracks.remove(target);
    if target < *at {
        *at -= 1;
    }
    if let Some(original) = unshuffled.as_mut()
        && let Some(found) = original
            .iter()
            .position(|(id, song_id)| *id == removed.track_id && *song_id == removed.song_id)
    {
        original.remove(found);
    }
    Some(match coming {
        Some(c) if c == target => (None, true),
        Some(c) if c > target => (Some(c - 1), false),
        other => (other, false),
    })
}

pub fn move_at(
    tracks: &mut Vec<Track>,
    at: &mut usize,
    from: usize,
    to: usize,
    coming: Option<usize>,
    repeat: &str,
) -> Option<(Option<usize>, bool)> {
    if from == to || from >= tracks.len() || to >= tracks.len() {
        return None;
    }
    let item = tracks.remove(from);
    tracks.insert(to, item);
    if from == *at {
        *at = to;
    } else if from < *at && to >= *at {
        *at -= 1;
    } else if from > *at && to <= *at {
        *at += 1;
    }
    let shifted_coming = coming.map(|c| {
        if c == from {
            to
        } else if from < to && from < c && c <= to {
            c - 1
        } else if to < from && to <= c && c < from {
            c + 1
        } else {
            c
        }
    });
    if coming.is_some() && next_index(*at, tracks.len(), repeat) != shifted_coming {
        Some((None, true))
    } else {
        Some((shifted_coming, false))
    }
}

pub fn enqueue_many(
    tracks: &mut Vec<Track>,
    at: usize,
    batch: Vec<Track>,
    next: bool,
    coming: Option<usize>,
    repeat: &str,
    unshuffled: &mut Option<Vec<(String, Option<String>)>>,
) -> (Option<usize>, bool) {
    if batch.is_empty() {
        return (coming, false);
    }
    let count = batch.len();
    let pos = insert_at(at, tracks.len(), next);
    if let Some(original) = unshuffled.as_mut() {
        let entries = batch
            .iter()
            .map(|track| (track.track_id.clone(), track.song_id.clone()));
        if next {
            original.splice(0..0, entries);
        } else {
            original.extend(entries);
        }
    }
    tracks.splice(pos..pos, batch);
    let shifted_coming = coming.map(|c| if c >= pos { c + count } else { c });
    if coming.is_some() && next_index(at, tracks.len(), repeat) != shifted_coming {
        (None, true)
    } else {
        (shifted_coming, false)
    }
}

pub fn append_radio(
    tracks: &mut Vec<Track>,
    at: &mut usize,
    batch: Vec<Track>,
    coming: Option<usize>,
    repeat: &str,
    unshuffled: &mut Option<Vec<(String, Option<String>)>>,
) -> (Option<usize>, bool) {
    const KEEP_BEFORE: usize = 25;
    const FROM_LENGTH: usize = 100;
    if batch.is_empty() {
        return (coming, false);
    }
    if let Some(original) = unshuffled.as_mut() {
        original.extend(
            batch
                .iter()
                .map(|track| (track.track_id.clone(), track.song_id.clone())),
        );
    }
    tracks.extend(batch);
    let mut next_coming = coming;
    if tracks.len() > FROM_LENGTH && *at > KEEP_BEFORE {
        let cut = *at - KEEP_BEFORE;
        tracks.drain(0..cut);
        *at -= cut;
        next_coming = next_coming.and_then(|c| c.checked_sub(cut));
    }
    if coming.is_some() && next_index(*at, tracks.len(), repeat) != next_coming {
        (None, true)
    } else {
        (next_coming, false)
    }
}

pub(super) struct Queue {
    pub(super) tracks: Vec<Track>,
    pub(super) at: usize,
    pub(super) repeat: String,
    pub(super) crossfade: f64,
    pub(super) coming: Option<usize>,
    pub(super) unshuffled: Option<Vec<(String, Option<String>)>>,
    pub(super) sleep_after_song: bool,
    pub(super) version: u64,
}

impl Queue {
    pub(super) fn bump(&mut self) {
        self.version = self.version.wrapping_add(1).max(1);
    }

    pub(super) fn shuffle_from(&self) -> usize {
        self.coming.unwrap_or(self.at).max(self.at) + 1
    }

    pub(super) fn set_shuffle(&mut self, on: bool) {
        let from = self.shuffle_from().min(self.tracks.len());
        match (on, self.unshuffled.take()) {
            (true, None) => {
                self.unshuffled = Some(
                    self.tracks[from..]
                        .iter()
                        .map(|track| (track.track_id.clone(), track.song_id.clone()))
                        .collect(),
                );
                shuffle_tracks(&mut self.tracks[from..], seed());
                self.bump();
            }
            (false, Some(original)) => {
                let upcoming = self.tracks.split_off(from);
                self.tracks.extend(restore_order(&original, upcoming));
                self.bump();
            }
            (_, kept) => self.unshuffled = kept,
        }
    }
}
