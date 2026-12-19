use super::{FinderEntry, FinderEntryKind, MAX_FINDER_LIBRARY_ITEMS};
use crate::api::{self, FinderResponse};
use crate::app::{SHUFFLE_NODE, Screen};
use crate::icons::Icon;
use soundscape_core::native::Track;
use std::collections::{HashMap, HashSet};

const FINDER_PAGES: [(&str, &str, &str, Icon); 11] = [
    ("Recent", "library albums added", "albums:added", Icon::Home),
    (
        "Most played",
        "library albums top",
        "albums:played",
        Icon::Home,
    ),
    (
        "All albums",
        "library albums browse",
        "albums:album",
        Icon::Home,
    ),
    ("Playlists", "library", "playlists", Icon::Queue),
    ("Shuffle", "library random", SHUFFLE_NODE, Icon::Shuffle),
    (
        "Now Playing",
        "theater lyrics player",
        "@theater",
        Icon::Expand,
    ),
    ("Queue", "up next songs", "@queue", Icon::Queue),
    (
        "Local Files",
        "local folders files offline music",
        "@local",
        Icon::Queue,
    ),
    (
        "Offline",
        "downloads cached albums playlists",
        "@offline",
        Icon::Queue,
    ),
    (
        "Devices",
        "connect transfer remote",
        "@devices",
        Icon::Devices,
    ),
    (
        "Settings",
        "preferences equalizer visualizer theme",
        "@settings",
        Icon::Search,
    ),
];

pub(super) fn page_screen_for_key(key: &str) -> Screen {
    match key {
        "@theater" => Screen::Theater,
        "@queue" => Screen::Queue,
        "@local" => Screen::LocalFiles,
        "@offline" => Screen::Offline,
        "@devices" => Screen::Devices,
        "@settings" => Screen::Settings,
        node => Screen::Library(node.to_string()),
    }
}

fn fuzzy_score(query: &str, text: &str) -> Option<f32> {
    let wanted: Vec<char> = query
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let target: Vec<char> = text.to_lowercase().chars().collect();
    if wanted.is_empty() {
        return Some(0.0);
    }
    let mut score = 0.0_f32;
    let mut from = 0_usize;
    let mut streak = 0_usize;
    let mut first: Option<usize> = None;

    for ch in &wanted {
        let rel = target[from..].iter().position(|c| c == ch)?;
        let found = from + rel;
        if first.is_none() {
            first = Some(found);
        }
        streak = if found == from && from > 0 {
            streak + 1
        } else {
            0
        };
        let starts_word = found == 0
            || matches!(
                target[found - 1],
                ' ' | '-' | '–' | '—' | '·' | '/' | '&' | ',' | '.' | '(' | ')'
            );
        score += 1.0 + (streak as f32) * 2.0 + if starts_word { 3.0 } else { 0.0 };
        from = found + 1;
    }

    let first_idx = first.unwrap_or(0) as f32;
    let extra_len = target.len().saturating_sub(wanted.len()) as f32;
    Some(score - first_idx * 0.25 - extra_len * 0.02)
}

pub(in crate::app) fn normalize_finder_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for ch in text.to_lowercase().chars() {
        let mapped = match ch {
            '‘' | '’' | '`' => '\'',
            '‐' | '‑' | '–' | '—' => '-',
            _ => ch,
        };
        if mapped.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(mapped);
            last_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub(in crate::app) fn strip_finder_punct(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for ch in normalize_finder_text(text).chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
            last_space = false;
        } else if ch.is_whitespace() && !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn tokenize_finder(text: &str) -> Vec<String> {
    normalize_finder_text(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn all_tokens_match(query_tokens: &[String], target_tokens: &[String]) -> (bool, bool) {
    if query_tokens.is_empty() {
        return (false, false);
    }
    let exact = query_tokens
        .iter()
        .all(|qt| target_tokens.iter().any(|tt| tt == qt));
    if exact {
        return (true, true);
    }
    let prefix = query_tokens
        .iter()
        .all(|qt| target_tokens.iter().any(|tt| tt.starts_with(qt)));
    (false, prefix)
}

fn squash_fuzzy(score: Option<f32>) -> f32 {
    match score {
        Some(s) if s > 0.0 => (10.0 * s) / (s + 20.0),
        _ => 0.0,
    }
}

fn is_credit_label(label: &str) -> bool {
    let lower = label.trim().to_lowercase();
    [
        "feat.",
        "feat ",
        "ft.",
        "ft ",
        "featuring ",
        "with ",
        "prod.",
        "produced by ",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix))
}

fn is_same_recording_label(label: &str) -> bool {
    let lower = label.trim().to_lowercase();
    if lower == "edit" {
        return true;
    }
    let words: Vec<&str> = lower.split_whitespace().collect();
    let is_year = |w: &str| w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit());
    let mut slice = words.as_slice();
    if let Some(first) = slice.first()
        && is_year(first)
    {
        slice = &slice[1..];
    }
    if let Some(first) = slice.first()
        && matches!(*first, "digital" | "digitally")
    {
        slice = &slice[1..];
    }
    if let Some(first) = slice.first()
        && matches!(*first, "remaster" | "remastered")
    {
        let mut rest = &slice[1..];
        if let Some(next) = rest.first()
            && is_year(next)
        {
            rest = &rest[1..];
        }
        return rest.is_empty() || rest == ["version"];
    }
    match words.as_slice() {
        [kind] => matches!(
            *kind,
            "radio"
                | "single"
                | "album"
                | "original"
                | "short"
                | "clean"
                | "explicit"
                | "dirty"
                | "mono"
                | "stereo"
        ),
        [kind, suffix] => {
            matches!(
                *kind,
                "radio"
                    | "single"
                    | "album"
                    | "original"
                    | "short"
                    | "clean"
                    | "explicit"
                    | "dirty"
                    | "mono"
                    | "stereo"
            ) && matches!(*suffix, "edit" | "version" | "mix")
        }
        _ => false,
    }
}

fn strip_credit_markers(text: &str) -> String {
    let mut without_brackets = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open_idx) = rest.find(['(', '[']) {
        let close_char = if rest.as_bytes()[open_idx] == b'(' {
            ')'
        } else {
            ']'
        };
        let after_open = &rest[open_idx + 1..];
        if let Some(close_rel) = after_open.find(close_char) {
            let inner = &after_open[..close_rel];
            if is_credit_label(inner) {
                without_brackets.push_str(rest[..open_idx].trim_end());
                rest = &after_open[close_rel + 1..];
                if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                    without_brackets.push(' ');
                }
                continue;
            }
        }
        without_brackets.push_str(&rest[..open_idx + 1]);
        rest = after_open;
    }
    without_brackets.push_str(rest);

    let bytes = without_brackets.as_bytes();
    let mut cut_at = None;
    for i in 1..bytes.len() {
        if !matches!(bytes[i - 1], b' ' | b'\t' | b',' | b';' | b':' | b'-') {
            continue;
        }
        let Some(tail) = without_brackets.get(i..) else {
            continue;
        };
        let matched_kw = [
            "feat.",
            "feat ",
            "ft.",
            "ft ",
            "featuring ",
            "prod.",
            "produced by ",
        ]
        .iter()
        .any(|kw| {
            tail.len() >= kw.len()
                && tail.is_char_boundary(kw.len())
                && tail[..kw.len()].eq_ignore_ascii_case(kw)
        });
        if matched_kw {
            let mut start = i;
            while start > 0 && matches!(bytes[start - 1], b' ' | b'\t' | b',' | b';' | b':' | b'-')
            {
                start -= 1;
            }
            cut_at = Some(start);
            break;
        }
    }
    let result = match cut_at {
        Some(idx) if idx > 0 => without_brackets[..idx].trim(),
        _ => without_brackets.trim(),
    };
    if result.is_empty() {
        text.trim().to_string()
    } else {
        result.to_string()
    }
}

fn without_trailing_labels(title: &str) -> String {
    let mut current = title.to_string();
    loop {
        let trimmed = current.trim_end();
        let next = if trimmed.ends_with(')') || trimmed.ends_with(']') {
            let open = if trimmed.ends_with(')') { '(' } else { '[' };
            trimmed.rfind(open).and_then(|start| {
                let inner = &trimmed[start + 1..trimmed.len() - 1];
                (is_same_recording_label(inner) || is_credit_label(inner))
                    .then(|| trimmed[..start].to_string())
            })
        } else {
            trimmed.rfind(" - ").and_then(|dash| {
                let label = &trimmed[dash + 3..];
                (!label.contains('-') && (is_same_recording_label(label) || is_credit_label(label)))
                    .then(|| trimmed[..dash].to_string())
            })
        };
        let Some(updated) = next else {
            return current;
        };
        current = updated;
    }
}

fn clean_title_key(title: &str) -> String {
    let trimmed = title.trim();
    let step1 = without_trailing_labels(trimmed);
    let step2 = strip_credit_markers(&step1);
    let step3 = without_trailing_labels(&step2);
    let cleaned = step3.trim();
    let effective = if cleaned.is_empty() { trimmed } else { cleaned };
    strip_finder_punct(effective)
}

fn primary_artist_key(artist: &str) -> String {
    let clean = strip_credit_markers(artist);
    let bytes = clean.as_bytes();
    let mut split_at = clean.len();
    for (idx, ch) in clean.char_indices() {
        if matches!(ch, ',' | '&' | ';' | '/' | '•' | '·' | '×') {
            split_at = idx;
            break;
        }
        if (ch == 'x' || ch == 'X') && idx > 0 {
            let prev_space = bytes[idx - 1].is_ascii_whitespace();
            let next_space = bytes
                .get(idx + ch.len_utf8())
                .is_some_and(u8::is_ascii_whitespace);
            if prev_space && next_space {
                split_at = idx;
                break;
            }
        }
    }
    let primary = clean[..split_at].trim();
    let effective = if primary.is_empty() {
        artist.trim()
    } else {
        primary
    };
    strip_finder_punct(effective)
}

fn is_primary_artist_only(artist: &str) -> bool {
    strip_finder_punct(artist) == primary_artist_key(artist)
}

fn canonical_track_key(artist: &str, title: &str) -> Option<(String, String)> {
    let primary = primary_artist_key(artist);
    let title = clean_title_key(title);
    (!primary.is_empty() && !title.is_empty()).then_some((primary, title))
}

fn is_local_cover(cover: Option<&str>) -> bool {
    cover.is_some_and(|c| c.starts_with("/api/"))
}

fn pick_preferred_cover(primary: Option<String>, secondary: Option<String>) -> Option<String> {
    if is_local_cover(primary.as_deref()) {
        primary
    } else if is_local_cover(secondary.as_deref()) {
        secondary
    } else {
        primary.or(secondary)
    }
}

fn album_base_title(title: &str) -> &str {
    let trimmed = title.trim();
    let without_brackets = if trimmed.ends_with(')') {
        trimmed
            .rfind('(')
            .map_or(trimmed, |idx| trimmed[..idx].trim_end())
    } else if trimmed.ends_with(']') {
        trimmed
            .rfind('[')
            .map_or(trimmed, |idx| trimmed[..idx].trim_end())
    } else {
        trimmed
    };
    without_brackets
        .split_once(" : ")
        .map_or(without_brackets, |(head, _)| head.trim_end())
}

fn score_title_with_artist(
    query: &str,
    title: &str,
    artist: &str,
    allow_artist_only_tokens: bool,
    base_title_tier: Option<f32>,
    fuzzy_fallback: f32,
    require_nonzero_tier: bool,
) -> f32 {
    let q_norm = normalize_finder_text(query);
    let title_norm = normalize_finder_text(title);
    if q_norm.is_empty() || title_norm.is_empty() {
        return 0.0;
    }
    let q_strip = strip_finder_punct(query);
    let q_tokens = tokenize_finder(query);

    let title_strip = strip_finder_punct(title);
    let artist_title_raw = format!("{artist} {title}");
    let title_artist_raw = format!("{title} {artist}");
    let artist_title_norm = normalize_finder_text(&artist_title_raw);
    let title_artist_norm = normalize_finder_text(&title_artist_raw);
    let artist_title_strip = strip_finder_punct(&artist_title_raw);
    let title_artist_strip = strip_finder_punct(&title_artist_raw);
    let base_match = base_title_tier.filter(|_| {
        let base = album_base_title(title);
        let base_norm = normalize_finder_text(base);
        let base_strip = strip_finder_punct(base);
        (!base_norm.is_empty() && base_norm == q_norm)
            || (!q_strip.is_empty() && base_strip == q_strip)
    });

    let contains_match = if allow_artist_only_tokens {
        title_norm.contains(&q_norm) || (!q_strip.is_empty() && title_strip.contains(&q_strip))
    } else {
        title_norm.contains(&format!(" {q_norm}"))
            || (!q_strip.is_empty() && title_strip.contains(&format!(" {q_strip}")))
    };

    let tier = if title_norm == q_norm {
        1000.0
    } else if let Some(base_tier) = base_match {
        base_tier
    } else if !q_strip.is_empty() && title_strip == q_strip {
        800.0
    } else if artist_title_norm == q_norm
        || title_artist_norm == q_norm
        || (!q_strip.is_empty() && (artist_title_strip == q_strip || title_artist_strip == q_strip))
    {
        700.0
    } else if title_norm.starts_with(&q_norm)
        || (!q_strip.is_empty() && title_strip.starts_with(&q_strip))
    {
        500.0
    } else if contains_match {
        350.0
    } else {
        let title_tokens = tokenize_finder(title);
        let (title_exact, title_prefix) = all_tokens_match(&q_tokens, &title_tokens);
        if title_exact {
            300.0
        } else if title_prefix {
            200.0
        } else {
            let any_title_match = allow_artist_only_tokens
                || q_tokens
                    .iter()
                    .any(|qt| title_tokens.iter().any(|tt| tt.starts_with(qt)));
            let both_tier = if any_title_match {
                let mut combined_tokens = title_tokens;
                combined_tokens.extend(tokenize_finder(artist));
                let (both_exact, both_prefix) = all_tokens_match(&q_tokens, &combined_tokens);
                if both_exact {
                    180.0
                } else if both_prefix {
                    120.0
                } else {
                    0.0
                }
            } else {
                0.0
            };
            if both_tier > 0.0 {
                both_tier
            } else if fuzzy_fallback > 0.0 && fuzzy_score(query, title).is_some() {
                fuzzy_fallback
            } else {
                0.0
            }
        }
    };

    if require_nonzero_tier && tier == 0.0 {
        return 0.0;
    }

    let length_penalty = ((title_norm.chars().count() as f32) * 0.04).min(5.0);
    let combined_boost = if allow_artist_only_tokens || tier < 800.0 {
        0.25 * squash_fuzzy(fuzzy_score(query, &artist_title_raw))
    } else {
        0.0
    };
    tier + squash_fuzzy(fuzzy_score(query, title)) + combined_boost - length_penalty
}

pub fn score_finder_track(query: &str, title: &str, artist: &str) -> f32 {
    score_title_with_artist(query, title, artist, true, None, 0.0, false)
}

pub fn score_finder_album(query: &str, title: &str, artist: &str) -> f32 {
    score_title_with_artist(query, title, artist, false, Some(990.0), 50.0, true)
}

pub fn score_finder_artist(query: &str, name: &str) -> f32 {
    let q_norm = normalize_finder_text(query);
    let name_norm = normalize_finder_text(name);
    if q_norm.is_empty() || name_norm.is_empty() {
        return 0.0;
    }
    let q_strip = strip_finder_punct(query);
    let name_strip = strip_finder_punct(name);
    let q_tokens = tokenize_finder(query);

    let tier = if name_norm == q_norm {
        1000.0
    } else if !q_strip.is_empty() && name_strip == q_strip {
        800.0
    } else if name_norm.starts_with(&q_norm)
        || (!q_strip.is_empty() && name_strip.starts_with(&q_strip))
    {
        500.0
    } else if name_norm.contains(&q_norm) || (!q_strip.is_empty() && name_strip.contains(&q_strip))
    {
        350.0
    } else {
        let name_tokens = tokenize_finder(name);
        let (exact, prefix) = all_tokens_match(&q_tokens, &name_tokens);
        if exact {
            300.0
        } else if prefix {
            200.0
        } else if fuzzy_score(query, name).is_some() {
            100.0
        } else {
            0.0
        }
    };

    if tier == 0.0 {
        return 0.0;
    }
    let length_penalty = ((name_norm.chars().count() as f32) * 0.04).min(5.0);
    tier + squash_fuzzy(fuzzy_score(query, name)) - length_penalty
}

pub fn build_finder_items(
    query: &str,
    results: &FinderResponse,
    library: &[Track],
    playlists: &[(String, String)],
    local_tracks: &[soundscape_core::native::LocalTrack],
) -> Vec<FinderEntry> {
    const PAGES_SHOWN: usize = 4;
    const KEYWORD_FROM: usize = 3;

    let wanted = query.trim();
    if wanted.is_empty() {
        return FINDER_PAGES
            .into_iter()
            .map(|(label, _, target_key, icon)| FinderEntry {
                title: label.to_string(),
                detail: String::new(),
                kind_label: "Page",
                cover: None,
                kind: FinderEntryKind::Page {
                    target: page_screen_for_key(target_key),
                    icon,
                },
            })
            .collect();
    }

    let wanted_lower = wanted.to_lowercase();
    let mut scored_pages: Vec<(f32, FinderEntry)> = Vec::new();
    let mut matched_keys: HashSet<String> = HashSet::new();

    for (label, _, target_key, icon) in FINDER_PAGES {
        if let Some(score) = fuzzy_score(wanted, label) {
            matched_keys.insert(target_key.to_string());
            scored_pages.push((
                score,
                FinderEntry {
                    title: label.to_string(),
                    detail: String::new(),
                    kind_label: "Page",
                    cover: None,
                    kind: FinderEntryKind::Page {
                        target: page_screen_for_key(target_key),
                        icon,
                    },
                },
            ));
        }
    }

    for (node, name) in playlists {
        if let Some(score) = fuzzy_score(wanted, name) {
            matched_keys.insert(node.clone());
            scored_pages.push((
                score,
                FinderEntry {
                    title: name.clone(),
                    detail: "Playlist".into(),
                    kind_label: "Page",
                    cover: None,
                    kind: FinderEntryKind::Page {
                        target: Screen::Library(node.clone()),
                        icon: Icon::Queue,
                    },
                },
            ));
        }
    }

    scored_pages.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    let mut page_items: Vec<FinderEntry> = scored_pages.into_iter().map(|(_, e)| e).collect();

    if wanted.chars().count() >= KEYWORD_FROM {
        for (label, keywords, target_key, icon) in FINDER_PAGES {
            if !matched_keys.contains(target_key) && keywords.to_lowercase().contains(&wanted_lower)
            {
                matched_keys.insert(target_key.to_string());
                page_items.push(FinderEntry {
                    title: label.to_string(),
                    detail: String::new(),
                    kind_label: "Page",
                    cover: None,
                    kind: FinderEntryKind::Page {
                        target: page_screen_for_key(target_key),
                        icon,
                    },
                });
            }
        }
    }
    page_items.truncate(PAGES_SHOWN);
    let any_page_starts = page_items
        .iter()
        .any(|p| p.title.to_lowercase().starts_with(&wanted_lower));

    struct TrackCandidate {
        kind_label: &'static str,
        track: Track,
        detail: String,
    }

    let mut candidates: Vec<TrackCandidate> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    let mut by_meta: HashMap<(String, String), usize> = HashMap::new();
    let mut by_canon: HashMap<(String, String), usize> = HashMap::new();

    for song in &results.songs {
        let track = song.to_native();
        let id_key = track
            .song_id
            .as_deref()
            .unwrap_or(&track.track_id)
            .to_lowercase();
        let meta_key = (track.artist.to_lowercase(), track.title.to_lowercase());
        let canon_key = canonical_track_key(&track.artist, &track.title);
        let existing_idx = by_id
            .get(&id_key)
            .or_else(|| by_meta.get(&meta_key))
            .or_else(|| canon_key.as_ref().and_then(|k| by_canon.get(k)))
            .copied();
        if let Some(existing_idx) = existing_idx {
            let existing = &mut candidates[existing_idx];
            if !is_primary_artist_only(&existing.track.artist)
                && is_primary_artist_only(&track.artist)
            {
                let mut preferred = track;
                preferred.cover =
                    pick_preferred_cover(preferred.cover, existing.track.cover.take());
                existing.detail = preferred.artist.clone();
                existing.track = preferred;
            } else {
                existing.track.cover =
                    pick_preferred_cover(existing.track.cover.take(), track.cover);
            }
            by_id.entry(id_key).or_insert(existing_idx);
            by_meta.entry(meta_key).or_insert(existing_idx);
            if let Some(ck) = canon_key {
                by_canon.entry(ck).or_insert(existing_idx);
            }
            continue;
        }
        let idx = candidates.len();
        by_id.insert(id_key, idx);
        by_meta.insert(meta_key, idx);
        if let Some(ck) = canon_key {
            by_canon.insert(ck, idx);
        }
        let detail = track.artist.clone();
        candidates.push(TrackCandidate {
            kind_label: "Song",
            track,
            detail,
        });
    }

    let secondary_lib: Vec<Track> = results
        .library
        .iter()
        .map(api::FinderLibrarySong::to_native)
        .collect();
    for track in merge_finder_tracks(library, &secondary_lib) {
        let id_key = track
            .song_id
            .as_deref()
            .unwrap_or(&track.track_id)
            .to_lowercase();
        let meta_key = (track.artist.to_lowercase(), track.title.to_lowercase());
        let canon_key = canonical_track_key(&track.artist, &track.title);
        let existing_idx = by_id
            .get(&id_key)
            .or_else(|| by_meta.get(&meta_key))
            .or_else(|| canon_key.as_ref().and_then(|k| by_canon.get(k)))
            .copied();
        if let Some(existing_idx) = existing_idx {
            let existing = &mut candidates[existing_idx];
            if existing.track.song_id.is_none() {
                existing.track.song_id = track.song_id;
            }
            if existing.track.album.is_none() {
                existing.track.album = track.album;
            }
            if existing.track.duration.is_none() {
                existing.track.duration = track.duration;
            }
            if track.cover.is_some() {
                existing.track.cover = track.cover;
            }
            if existing.track.local_path.is_none() {
                existing.track.local_path = track.local_path;
            }
            existing.detail = match &existing.track.album {
                Some(album) if !album.is_empty() => {
                    format!("{} · {}", existing.track.artist, album)
                }
                _ => existing.track.artist.clone(),
            };
            by_id.entry(id_key).or_insert(existing_idx);
            by_meta.entry(meta_key).or_insert(existing_idx);
            if let Some(ck) = canon_key {
                by_canon.entry(ck).or_insert(existing_idx);
            }
            continue;
        }
        let idx = candidates.len();
        by_id.insert(id_key, idx);
        by_meta.insert(meta_key, idx);
        if let Some(ck) = canon_key {
            by_canon.insert(ck, idx);
        }
        let detail = match &track.album {
            Some(album) if !album.is_empty() => format!("{} · {}", track.artist, album),
            _ => track.artist.clone(),
        };
        candidates.push(TrackCandidate {
            kind_label: "Library",
            track,
            detail,
        });
    }

    for entry in local_tracks {
        let haystack = match &entry.track.album {
            Some(album) if !album.is_empty() => {
                format!("{} {} {}", entry.track.title, entry.track.artist, album)
            }
            _ => format!("{} {}", entry.track.title, entry.track.artist),
        };
        if fuzzy_score(wanted, &haystack).is_none() {
            continue;
        }
        let track = entry.track.clone();
        let id_key = track
            .song_id
            .as_deref()
            .unwrap_or(&track.track_id)
            .to_lowercase();
        let meta_key = (track.artist.to_lowercase(), track.title.to_lowercase());
        let canon_key = canonical_track_key(&track.artist, &track.title);
        let existing_idx = by_id
            .get(&id_key)
            .or_else(|| by_meta.get(&meta_key))
            .or_else(|| canon_key.as_ref().and_then(|k| by_canon.get(k)))
            .copied();
        if let Some(existing_idx) = existing_idx {
            let existing = &mut candidates[existing_idx];
            if existing.track.local_path.is_none() {
                existing.track.local_path = track.local_path;
            }
            if existing.track.album.is_none() {
                existing.track.album = track.album;
            }
            if existing.track.duration.is_none() {
                existing.track.duration = track.duration;
            }
            if existing.track.cover.is_none() {
                existing.track.cover = track.cover;
            }
            existing.detail = match &existing.track.album {
                Some(album) if !album.is_empty() => {
                    format!("{} · {}", existing.track.artist, album)
                }
                _ => existing.track.artist.clone(),
            };
            continue;
        }
        let idx = candidates.len();
        by_id.insert(id_key, idx);
        by_meta.insert(meta_key, idx);
        if let Some(ck) = canon_key {
            by_canon.insert(ck, idx);
        }
        let detail = match &track.album {
            Some(album) if !album.is_empty() => format!("{} · {}", track.artist, album),
            _ => track.artist.clone(),
        };
        candidates.push(TrackCandidate {
            kind_label: "Local",
            track,
            detail,
        });
    }

    let mut scored_tracks: Vec<(f32, TrackCandidate)> = candidates
        .into_iter()
        .map(|candidate| {
            let score = score_finder_track(wanted, &candidate.track.title, &candidate.track.artist);
            (score, candidate)
        })
        .collect();
    scored_tracks.sort_by(|(score_a, a), (score_b, b)| {
        score_b
            .total_cmp(score_a)
            .then_with(|| {
                a.track
                    .title
                    .to_lowercase()
                    .cmp(&b.track.title.to_lowercase())
            })
            .then_with(|| {
                a.track
                    .artist
                    .to_lowercase()
                    .cmp(&b.track.artist.to_lowercase())
            })
            .then_with(|| {
                a.track
                    .track_id
                    .to_lowercase()
                    .cmp(&b.track.track_id.to_lowercase())
            })
    });

    const ARTIST_TIE_BONUS: f32 = 20.0;
    const ALBUM_TIE_BONUS: f32 = 20.0;

    struct ArtistCandidate {
        name: String,
        cover: Option<String>,
        plays: u64,
        listeners: u64,
        score: f32,
    }

    struct AlbumCandidate {
        title: String,
        artist: String,
        cover: Option<String>,
        plays: u64,
        node: Option<String>,
        is_local: bool,
        score: f32,
    }

    let mut artist_candidates: Vec<ArtistCandidate> = Vec::new();
    let mut artist_by_key: HashMap<String, usize> = HashMap::new();
    for artist in &results.artists {
        let key = normalize_finder_text(&artist.name);
        if key.is_empty() || artist_by_key.contains_key(&key) {
            continue;
        }
        let idx = artist_candidates.len();
        artist_by_key.insert(key, idx);
        artist_candidates.push(ArtistCandidate {
            name: artist.name.clone(),
            cover: artist.cover.clone(),
            plays: artist.plays,
            listeners: artist.listeners,
            score: score_finder_artist(wanted, &artist.name),
        });
    }
    for track in library.iter().chain(secondary_lib.iter()) {
        let key = normalize_finder_text(&track.artist);
        if key.is_empty() {
            continue;
        }
        if let Some(&existing_idx) = artist_by_key.get(&key) {
            if artist_candidates[existing_idx].cover.is_none() && track.cover.is_some() {
                artist_candidates[existing_idx].cover = track.cover.clone();
            }
            continue;
        }
        let score = score_finder_artist(wanted, &track.artist);
        if score > 0.0 {
            let idx = artist_candidates.len();
            artist_by_key.insert(key, idx);
            artist_candidates.push(ArtistCandidate {
                name: track.artist.clone(),
                cover: track.cover.clone(),
                plays: 0,
                listeners: 0,
                score,
            });
        }
    }

    artist_candidates.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let mut album_candidates: Vec<AlbumCandidate> = Vec::new();
    let mut album_by_node: HashMap<String, usize> = HashMap::new();
    let mut album_by_meta: HashMap<(String, String), usize> = HashMap::new();
    let push_album = |candidates: &mut Vec<AlbumCandidate>,
                      by_node: &mut HashMap<String, usize>,
                      by_meta: &mut HashMap<(String, String), usize>,
                      candidate: AlbumCandidate| {
        let title_key = normalize_finder_text(&candidate.title);
        if title_key.is_empty() {
            return;
        }
        let artist_key = {
            let p = primary_artist_key(&candidate.artist);
            if p.is_empty() {
                normalize_finder_text(&candidate.artist)
            } else {
                p
            }
        };
        let meta_key = (artist_key, title_key);
        let existing_idx = candidate
            .node
            .as_ref()
            .and_then(|node| by_node.get(node))
            .or_else(|| by_meta.get(&meta_key))
            .copied();
        if let Some(idx) = existing_idx {
            let existing = &mut candidates[idx];
            existing.cover = pick_preferred_cover(existing.cover.take(), candidate.cover);
            existing.plays = existing.plays.max(candidate.plays);
            if existing.node.is_none() {
                existing.node = candidate.node.clone();
            }
            if !candidate.is_local {
                existing.is_local = false;
            }
            if !is_primary_artist_only(&existing.artist)
                && is_primary_artist_only(&candidate.artist)
            {
                existing.artist = candidate.artist;
            }
            existing.score = existing.score.max(candidate.score);
            if let Some(node) = &existing.node {
                by_node.entry(node.clone()).or_insert(idx);
            }
            by_meta.entry(meta_key).or_insert(idx);
            return;
        }
        let idx = candidates.len();
        if let Some(node) = &candidate.node {
            by_node.insert(node.clone(), idx);
        }
        by_meta.insert(meta_key, idx);
        candidates.push(candidate);
    };

    for album in &results.albums {
        let node = album
            .href
            .as_deref()
            .and_then(api::navidrome_album_id_from_href)
            .map(|id| format!("album:{id}"));
        push_album(
            &mut album_candidates,
            &mut album_by_node,
            &mut album_by_meta,
            AlbumCandidate {
                title: album.title.clone(),
                artist: album.artist.clone(),
                cover: album.cover.clone(),
                plays: album.plays,
                node,
                is_local: false,
                score: score_finder_album(wanted, &album.title, &album.artist),
            },
        );
    }
    for track in library.iter().chain(secondary_lib.iter()) {
        let Some(album_title) = track
            .album
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let score = score_finder_album(wanted, album_title, &track.artist);
        if score < 120.0 {
            continue;
        }
        push_album(
            &mut album_candidates,
            &mut album_by_node,
            &mut album_by_meta,
            AlbumCandidate {
                title: album_title.to_string(),
                artist: track.artist.clone(),
                cover: track.cover.clone(),
                plays: 0,
                node: track.album_id.as_deref().map(|id| format!("album:{id}")),
                is_local: false,
                score,
            },
        );
    }
    for entry in local_tracks {
        let Some(album_title) = entry
            .track
            .album
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let score = score_finder_album(wanted, album_title, &entry.track.artist);
        if score < 120.0 {
            continue;
        }
        push_album(
            &mut album_candidates,
            &mut album_by_node,
            &mut album_by_meta,
            AlbumCandidate {
                title: album_title.to_string(),
                artist: entry.track.artist.clone(),
                cover: entry.track.cover.clone(),
                plays: 0,
                node: None,
                is_local: true,
                score,
            },
        );
    }

    album_candidates.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.artist.to_lowercase().cmp(&b.artist.to_lowercase()))
    });

    let top_song_score = scored_tracks
        .first()
        .map(|(score, _)| *score)
        .unwrap_or(0.0);

    let artist_to_entry = |artist: ArtistCandidate| {
        let detail = if artist.plays > 0 {
            format!("{} plays · {} listeners", artist.plays, artist.listeners)
        } else {
            String::new()
        };
        FinderEntry {
            title: artist.name.clone(),
            detail,
            kind_label: "Artist",
            cover: artist.cover.clone(),
            kind: FinderEntryKind::Artist {
                name: artist.name,
                cover: artist.cover,
            },
        }
    };
    let album_to_entry = |album: AlbumCandidate| {
        let detail = if album.plays > 0 {
            format!("{} · {} plays", album.artist, album.plays)
        } else {
            album.artist.clone()
        };
        FinderEntry {
            title: album.title.clone(),
            detail,
            kind_label: "Album",
            cover: album.cover.clone(),
            kind: FinderEntryKind::Album {
                artist: album.artist,
                title: album.title,
                cover: album.cover,
                node: album.node,
                is_local: album.is_local,
            },
        }
    };

    let mut promoted_entities: Vec<(f32, u8, FinderEntry)> = Vec::new();
    let mut other_artists = Vec::new();
    for artist in artist_candidates {
        if artist.score > 0.0 && artist.score + ARTIST_TIE_BONUS >= top_song_score {
            let score = artist.score;
            promoted_entities.push((score, 0, artist_to_entry(artist)));
        } else {
            other_artists.push(artist);
        }
    }

    let mut other_albums = Vec::new();
    for album in album_candidates {
        if album.score > 0.0 && album.score + ALBUM_TIE_BONUS >= top_song_score {
            let score = album.score;
            promoted_entities.push((score, 1, album_to_entry(album)));
        } else {
            other_albums.push(album);
        }
    }

    promoted_entities.sort_by(|(score_a, kind_a, entry_a), (score_b, kind_b, entry_b)| {
        score_b
            .total_cmp(score_a)
            .then_with(|| kind_a.cmp(kind_b))
            .then_with(|| {
                entry_a
                    .title
                    .to_lowercase()
                    .cmp(&entry_b.title.to_lowercase())
            })
    });

    let mut music_items = Vec::new();
    for (_, _, entry) in promoted_entities {
        music_items.push(entry);
    }
    for (_, candidate) in scored_tracks.into_iter().take(MAX_FINDER_LIBRARY_ITEMS) {
        music_items.push(FinderEntry {
            title: candidate.track.title.clone(),
            detail: candidate.detail,
            kind_label: candidate.kind_label,
            cover: candidate.track.cover.clone(),
            kind: FinderEntryKind::Song(candidate.track),
        });
    }

    other_artists.truncate(24);
    for artist in other_artists {
        music_items.push(artist_to_entry(artist));
    }

    other_albums.truncate(24);
    for album in other_albums {
        music_items.push(album_to_entry(album));
    }

    if any_page_starts {
        page_items.extend(music_items);
        page_items
    } else {
        music_items.extend(page_items);
        music_items
    }
}

pub fn merge_finder_tracks(primary: &[Track], secondary: &[Track]) -> Vec<Track> {
    let mut merged = Vec::with_capacity(primary.len() + secondary.len());
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_keys: HashSet<(String, String)> = HashSet::new();
    for track in primary.iter().chain(secondary.iter()) {
        let id_key = track
            .song_id
            .as_deref()
            .unwrap_or(&track.track_id)
            .to_lowercase();
        let meta_key = (track.artist.to_lowercase(), track.title.to_lowercase());
        if seen_ids.contains(&id_key) || seen_keys.contains(&meta_key) {
            continue;
        }
        seen_ids.insert(id_key);
        seen_keys.insert(meta_key);
        merged.push(track.clone());
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::{FINDER_PAGES, build_finder_items, fuzzy_score, merge_finder_tracks};
    use crate::api::{self, FinderResponse};
    use soundscape_core::native::Track;

    #[test]
    fn merges_finder_tracks_without_dropping_library_matches() {
        let lib = vec![
            Track {
                track_id: "1".into(),
                song_id: Some("s1".into()),
                title: "Image".into(),
                artist: "Magdalena Bay".into(),
                album: Some("Imaginal Disk".into()),
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
            Track {
                track_id: "2".into(),
                song_id: Some("s2".into()),
                title: "Tunnel Vision".into(),
                artist: "Magdalena Bay".into(),
                album: Some("Imaginal Disk".into()),
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
        ];
        let secondary = vec![
            Track {
                track_id: "dup".into(),
                song_id: Some("s1".into()),
                title: "Image".into(),
                artist: "Magdalena Bay".into(),
                album: None,
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
            Track {
                track_id: "3".into(),
                song_id: Some("s3".into()),
                title: "EXO".into(),
                artist: "Magdalena Bay".into(),
                album: None,
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
        ];
        let merged = merge_finder_tracks(&lib, &secondary);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].title, "Image");
        assert_eq!(merged[1].title, "Tunnel Vision");
        assert_eq!(merged[2].title, "EXO");
    }

    #[test]
    fn builds_web_style_finder_items_with_fuzzy_pages_and_full_library() {
        let playlists = vec![("playlist:1".into(), "Late Night Drive".into())];
        let empty = build_finder_items("", &FinderResponse::default(), &[], &playlists, &[]);
        assert_eq!(empty.len(), FINDER_PAGES.len());
        assert_eq!(empty[0].kind_label, "Page");

        assert!(fuzzy_score("npl", "Now Playing").is_some());

        let mut resp = FinderResponse::default();
        resp.songs.push(api::FinderSong {
            track_id: "t1".into(),
            title: "Settings Song".into(),
            artist: "Various".into(),
            cover: None,
            plays: 4,
        });
        resp.artists.push(api::FinderArtist {
            artist_id: "a1".into(),
            name: "Magdalena Bay".into(),
            cover: None,
            plays: 20,
            listeners: 2,
        });
        let lib = vec![Track {
            track_id: "lib1".into(),
            song_id: Some("s-lib".into()),
            title: "Death & Romance".into(),
            artist: "Magdalena Bay".into(),
            album: Some("Imaginal Disk".into()),
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        }];

        let page_first = build_finder_items("set", &resp, &lib, &playlists, &[]);
        assert_eq!(page_first[0].title, "Settings");
        assert_eq!(page_first[0].kind_label, "Page");

        let music_first = build_finder_items("mag", &resp, &lib, &playlists, &[]);
        assert_eq!(music_first[0].kind_label, "Artist");
        assert_eq!(music_first[0].title, "Magdalena Bay");
        assert_eq!(music_first[1].kind_label, "Library");
        assert_eq!(music_first[1].title, "Death & Romance");
        assert!(
            music_first
                .iter()
                .any(|e| e.title == "Settings Song" && e.kind_label == "Song")
        );
    }

    #[test]
    fn promotes_matching_artist_first_without_promoting_unrelated_or_weak_artists() {
        let mut resp = FinderResponse::default();
        resp.artists.push(api::FinderArtist {
            artist_id: "machine-girl".into(),
            name: "Machine Girl".into(),
            cover: None,
            plays: 40,
            listeners: 2,
        });
        resp.songs.push(api::FinderSong {
            track_id: "conway-intro".into(),
            title: "Conway Intro".into(),
            artist: "Conway the Machine".into(),
            cover: None,
            plays: 8,
        });
        let lib = vec![Track {
            track_id: "lib-conway".into(),
            song_id: Some("nav-conway".into()),
            title: "Scatter Brain".into(),
            artist: "Conway the Machine".into(),
            album: None,
            album_id: None,
            cover: Some("/covers/conway.jpg".into()),
            gain: None,
            duration: None,
            local_path: None,
        }];

        let conway_full = build_finder_items("conway the machine", &resp, &lib, &[], &[]);
        assert_eq!(conway_full[0].kind_label, "Artist");
        assert_eq!(conway_full[0].title, "Conway the Machine");
        assert_eq!(conway_full[0].cover.as_deref(), Some("/covers/conway.jpg"));

        let conway_prefix = build_finder_items("conway", &resp, &lib, &[], &[]);
        assert_eq!(conway_prefix[0].kind_label, "Artist");
        assert_eq!(conway_prefix[0].title, "Conway the Machine");
        assert_eq!(conway_prefix[1].title, "Conway Intro");

        let mut war_resp = FinderResponse::default();
        war_resp.songs.push(api::FinderSong {
            track_id: "war-song".into(),
            title: "War".into(),
            artist: "IDLES".into(),
            cover: None,
            plays: 5,
        });
        war_resp.artists.push(api::FinderArtist {
            artist_id: "warlock".into(),
            name: "Warlock".into(),
            cover: None,
            plays: 25,
            listeners: 2,
        });
        let war_prefix_artist = build_finder_items("war", &war_resp, &[], &[], &[]);
        assert_eq!(war_prefix_artist[0].kind_label, "Song");
        assert_eq!(war_prefix_artist[0].title, "War");
        assert_eq!(war_prefix_artist[1].kind_label, "Artist");
        assert_eq!(war_prefix_artist[1].title, "Warlock");

        war_resp.artists.push(api::FinderArtist {
            artist_id: "war".into(),
            name: "War".into(),
            cover: None,
            plays: 10,
            listeners: 1,
        });
        let war_exact_artist = build_finder_items("war", &war_resp, &[], &[], &[]);
        assert_eq!(war_exact_artist[0].kind_label, "Artist");
        assert_eq!(war_exact_artist[0].title, "War");
    }

    #[test]
    fn ranks_played_unplayed_and_local_tracks_equally() {
        let mut resp = FinderResponse::default();
        resp.songs.push(api::FinderSong {
            track_id: "played-1".into(),
            title: "Eternal War".into(),
            artist: "Bolt Thrower".into(),
            cover: None,
            plays: 99,
        });
        resp.songs.push(api::FinderSong {
            track_id: "played-tie".into(),
            title: "Alpha".into(),
            artist: "Artist B".into(),
            cover: None,
            plays: 50,
        });

        let lib = vec![Track {
            track_id: "lib-war".into(),
            song_id: Some("nav-war".into()),
            title: "War".into(),
            artist: "Heaven Pierce Her".into(),
            album: None,
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        }];

        let local = vec![soundscape_core::native::LocalTrack {
            folder: "/music".into(),
            file_name: "alpha.flac".into(),
            track_number: None,
            disc_number: None,
            track: Track {
                track_id: "local:alpha".into(),
                song_id: None,
                title: "Alpha".into(),
                artist: "Artist A".into(),
                album: None,
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: Some("/music/alpha.flac".into()),
            },
        }];

        let war_items = build_finder_items("war", &resp, &lib, &[], &local);
        assert_eq!(war_items[0].title, "War");
        assert_eq!(war_items[0].kind_label, "Library");
        assert_eq!(war_items[1].title, "Eternal War");
        assert_eq!(war_items[1].kind_label, "Song");

        let alpha_items = build_finder_items("alpha", &resp, &lib, &[], &local);
        assert_eq!(alpha_items[0].kind_label, "Local");
        assert_eq!(alpha_items[0].detail, "Artist A");
        assert_eq!(alpha_items[1].kind_label, "Song");
        assert_eq!(alpha_items[1].detail, "Artist B");
    }

    #[test]
    fn collapses_featured_and_multi_artist_song_variants_while_keeping_remixes() {
        let mut resp = FinderResponse::default();
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-in-flames-self-vs-self".into(),
            title: "Self vs. Self".into(),
            artist: "Pendulum • In Flames".into(),
            cover: None,
            plays: 2,
        });
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-self-vs-self".into(),
            title: "Self vs. Self".into(),
            artist: "Pendulum".into(),
            cover: None,
            plays: 5,
        });
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-self-vs-self-remix".into(),
            title: "Self vs. Self (Remix)".into(),
            artist: "Pendulum".into(),
            cover: None,
            plays: 1,
        });
        let lib = vec![Track {
            track_id: "pendulum-in-flames-self-vs-self".into(),
            song_id: Some("nav-self".into()),
            title: "Self vs. Self (feat. In Flames)".into(),
            artist: "Pendulum • In Flames".into(),
            album: Some("Immersion".into()),
            album_id: None,
            cover: Some("/covers/immersion.jpg".into()),
            gain: None,
            duration: Some(285.0),
            local_path: None,
        }];
        let local = vec![soundscape_core::native::LocalTrack {
            folder: "/music".into(),
            file_name: "self.flac".into(),
            track_number: None,
            disc_number: None,
            track: Track {
                track_id: "local:self".into(),
                song_id: None,
                title: "Self vs. Self".into(),
                artist: "Pendulum feat. In Flames".into(),
                album: Some("Immersion".into()),
                album_id: None,
                cover: None,
                gain: None,
                duration: Some(285.0),
                local_path: Some("/music/self.flac".into()),
            },
        }];

        let items = build_finder_items("self vs self", &resp, &lib, &[], &local);
        let song_items: Vec<_> = items
            .iter()
            .filter(|item| matches!(item.kind, super::FinderEntryKind::Song(_)))
            .collect();
        assert_eq!(song_items.len(), 2);
        assert_eq!(song_items[0].title, "Self vs. Self");
        assert_eq!(song_items[0].detail, "Pendulum · Immersion");
        if let super::FinderEntryKind::Song(track) = &song_items[0].kind {
            assert_eq!(track.song_id.as_deref(), Some("nav-self"));
            assert_eq!(track.local_path.as_deref(), Some("/music/self.flac"));
        } else {
            panic!("expected song entry");
        }
        assert_eq!(song_items[1].title, "Self vs. Self (Remix)");
    }

    #[test]
    fn prefers_navidrome_and_local_covers_over_stale_external_cover() {
        let mut resp = FinderResponse::default();
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-self-vs-self".into(),
            title: "Self vs. Self".into(),
            artist: "Pendulum".into(),
            cover: Some("https://cdn.example/rock-defiance.jpg".into()),
            plays: 2,
        });
        resp.songs.push(api::FinderSong {
            track_id: "pendulum-in-flames-self-vs-self".into(),
            title: "Self vs. Self".into(),
            artist: "Pendulum • In Flames".into(),
            cover: Some("/api/cover/pendulum-in-flames-self-vs-self".into()),
            plays: 7,
        });

        let song_only_items = build_finder_items("self vs self", &resp, &[], &[], &[]);
        let song_only: Vec<_> = song_only_items
            .iter()
            .filter(|item| matches!(item.kind, super::FinderEntryKind::Song(_)))
            .collect();
        assert_eq!(song_only.len(), 1);
        assert_eq!(song_only[0].detail, "Pendulum");
        assert_eq!(
            song_only[0].cover.as_deref(),
            Some("/api/cover/pendulum-in-flames-self-vs-self")
        );

        let lib = vec![Track {
            track_id: "pendulum-self-vs-self".into(),
            song_id: Some("nav-self".into()),
            title: "Self vs. Self".into(),
            artist: "Pendulum".into(),
            album: Some("Immersion".into()),
            album_id: None,
            cover: Some("/api/music/cover/immersion".into()),
            gain: None,
            duration: Some(285.0),
            local_path: None,
        }];
        let with_lib_items = build_finder_items("self vs self", &resp, &lib, &[], &[]);
        let with_lib: Vec<_> = with_lib_items
            .iter()
            .filter(|item| matches!(item.kind, super::FinderEntryKind::Song(_)))
            .collect();
        assert_eq!(with_lib.len(), 1);
        assert_eq!(with_lib[0].detail, "Pendulum · Immersion");
        assert_eq!(
            with_lib[0].cover.as_deref(),
            Some("/api/music/cover/immersion")
        );
    }

    #[test]
    fn promotes_matching_albums_ahead_of_songs_without_promoting_artist_only_queries() {
        let mut resp = FinderResponse::default();
        resp.songs.push(api::FinderSong {
            track_id: "eno-title".into(),
            title: "Taking Tiger Mountain".into(),
            artist: "Brian Eno".into(),
            cover: None,
            plays: 3,
        });
        resp.albums.push(api::FinderAlbum {
            album_id: "brian-eno-taking-tiger-mountain-by-strategy".into(),
            title: "Taking Tiger Mountain (by Strategy)".into(),
            artist: "Brian Eno".into(),
            cover: Some("/api/cover/tiger".into()),
            plays: 1,
            href: Some("/music?album=al-tiger".into()),
        });
        resp.albums.push(api::FinderAlbum {
            album_id: "pendulum-immersion".into(),
            title: "Immersion".into(),
            artist: "Pendulum".into(),
            cover: None,
            plays: 2,
            href: None,
        });
        let lib = vec![
            Track {
                track_id: "eno-1".into(),
                song_id: Some("nav-1".into()),
                title: "Burning Airlines Give You So Much More".into(),
                artist: "Brian Eno".into(),
                album: Some("Taking Tiger Mountain (by Strategy)".into()),
                album_id: Some("al-tiger".into()),
                cover: Some("/api/navidrome/cover/al-tiger".into()),
                gain: None,
                duration: None,
                local_path: None,
            },
            Track {
                track_id: "pendulum-1".into(),
                song_id: Some("nav-2".into()),
                title: "Watercolour".into(),
                artist: "Pendulum".into(),
                album: Some("Hold Your Colour".into()),
                album_id: Some("al-hyc".into()),
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            },
        ];
        let local = vec![soundscape_core::native::LocalTrack {
            folder: "/music".into(),
            file_name: "01.flac".into(),
            track_number: None,
            disc_number: None,
            track: Track {
                track_id: "local:vespertine".into(),
                song_id: None,
                title: "Hidden Place".into(),
                artist: "Bjork".into(),
                album: Some("Vespertine".into()),
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: Some("/music/vespertine/01.flac".into()),
            },
        }];

        // Searching an album prefix puts the Album first ahead of songs from that album (including title track).
        let tiger = build_finder_items("taking tiger mountain", &resp, &lib, &[], &local);
        assert_eq!(tiger[0].kind_label, "Album");
        assert_eq!(tiger[0].title, "Taking Tiger Mountain (by Strategy)");
        if let super::FinderEntryKind::Album { node, is_local, .. } = &tiger[0].kind {
            assert_eq!(node.as_deref(), Some("album:al-tiger"));
            assert!(!is_local);
        } else {
            panic!("expected album entry");
        }
        assert_eq!(tiger[1].title, "Taking Tiger Mountain");

        // Word-boundary phrase inside an album title also promotes the Album first.
        let tiger_phrase = build_finder_items("tiger mountain", &resp, &lib, &[], &local);
        assert_eq!(tiger_phrase[0].kind_label, "Album");
        assert_eq!(tiger_phrase[0].title, "Taking Tiger Mountain (by Strategy)");

        // Searching an unplayed Navidrome album synthesized from library promotes it ahead of songs too.
        let hyc = build_finder_items("hold your colour", &resp, &lib, &[], &local);
        assert_eq!(hyc[0].kind_label, "Album");
        assert_eq!(hyc[0].title, "Hold Your Colour");

        // Searching a local album promotes it as a local album entry.
        let vespertine = build_finder_items("vespertine", &resp, &lib, &[], &local);
        assert_eq!(vespertine[0].kind_label, "Album");
        assert_eq!(vespertine[0].title, "Vespertine");
        assert!(matches!(
            vespertine[0].kind,
            super::FinderEntryKind::Album { is_local: true, .. }
        ));

        // Searching by artist name alone promotes the Artist first and keeps albums below songs.
        let artist_only = build_finder_items("pendulum", &resp, &lib, &[], &local);
        assert_eq!(artist_only[0].kind_label, "Artist");
        assert_eq!(artist_only[0].title, "Pendulum");
        let first_song = artist_only
            .iter()
            .position(|e| matches!(e.kind, super::FinderEntryKind::Song(_)))
            .unwrap();
        let immersion_pos = artist_only
            .iter()
            .position(|e| e.kind_label == "Album" && e.title == "Immersion")
            .unwrap();
        assert!(first_song < immersion_pos);
    }

    #[test]
    fn unicode_case_expansion_never_panics_in_finder_keys() {
        assert_eq!(super::strip_credit_markers("İntro feat. Guest"), "İntro");
        assert_eq!(super::strip_credit_markers("Kelvin FT. Other"), "Kelvin");
        assert_eq!(super::strip_credit_markers("ſong (feat. B)"), "ſong");
        assert_eq!(super::clean_title_key("İntro feat. Guest"), "intro");
        assert_eq!(super::primary_artist_key("İstanbul & Ankara"), "istanbul");
        assert_eq!(super::primary_artist_key("Kelvin x Artist"), "kelvin");
        assert_eq!(super::primary_artist_key("ſong feat. Guest"), "ſong");
    }
}
