mod album;
mod artist;
mod song;

use crate::api::ApiError;
use crate::app::finder::{normalize_finder_text, strip_finder_punct};
use soundscape_core::native::Track;
use std::collections::HashSet;

/// Keeps the first failure, or a sign-in error. Something missing from the library is no failure.
fn record_error(slot: &mut Option<ApiError>, err: ApiError) {
    if err.is_signed_out() || (slot.is_none() && !matches!(err, ApiError::NotFound)) {
        *slot = Some(err);
    }
}

fn strip_prod_credits(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open_idx) = rest.find(['(', '[']) {
        let open_ch = rest[open_idx..].chars().next().unwrap_or('(');
        let close_ch = if open_ch == '(' { ')' } else { ']' };
        let after_open = &rest[open_idx + open_ch.len_utf8()..];
        if let Some(close_rel) = after_open.find(close_ch) {
            let inner = after_open[..close_rel].trim_start();
            if inner.starts_with("prod.") || inner.starts_with("produced by ") {
                out.push_str(rest[..open_idx].trim_end());
                rest = &after_open[close_rel + close_ch.len_utf8()..];
                continue;
            }
            let end = open_idx + open_ch.len_utf8() + close_rel + close_ch.len_utf8();
            out.push_str(&rest[..end]);
            rest = &rest[end..];
        } else {
            out.push_str(rest);
            rest = "";
        }
    }
    out.push_str(rest);

    for marker in [" prod. ", " produced by "] {
        if let Some(idx) = out.find(marker) {
            out.truncate(idx);
        }
    }
    out
}

fn split_word_joiners(segment: &str, out: &mut Vec<String>) {
    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return;
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    let mut current: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let word = words[i];
        let is_joiner = !current.is_empty()
            && i + 1 < words.len()
            && matches!(
                word,
                "feat." | "feat" | "ft." | "ft" | "featuring" | "with" | "x"
            );
        if is_joiner {
            out.push(current.join(" "));
            current.clear();
        } else {
            current.push(word);
        }
        i += 1;
    }
    if !current.is_empty() {
        out.push(current.join(" "));
    }
}

fn split_artist_credits(text: &str) -> Vec<String> {
    let normalized = strip_prod_credits(&normalize_finder_text(text));
    let mut parts = Vec::new();
    for segment in normalized.split([',', '&', ';', '/', '•', '·', '×']) {
        split_word_joiners(segment, &mut parts);
    }
    parts
}

fn part_matches(part: &str, target_norm: &str, target_strip: &str) -> bool {
    if part == target_norm {
        return true;
    }
    !target_strip.is_empty() && strip_finder_punct(part) == target_strip
}

pub(super) fn matches_artist_name(candidate: &str, wanted: &str) -> bool {
    let wanted_norm = normalize_finder_text(wanted);
    if wanted_norm.is_empty() {
        return false;
    }
    let wanted_strip = strip_finder_punct(wanted);
    let cand_norm = normalize_finder_text(candidate);
    let cand_strip = strip_finder_punct(candidate);
    if cand_norm == wanted_norm || (!wanted_strip.is_empty() && cand_strip == wanted_strip) {
        return true;
    }

    let wanted_parts = split_artist_credits(wanted);
    let cand_parts = split_artist_credits(candidate);
    if wanted_parts.len() > 1 {
        wanted_parts.iter().all(|wp| {
            let wp_strip = strip_finder_punct(wp);
            cand_parts.iter().any(|cp| part_matches(cp, wp, &wp_strip))
        })
    } else {
        cand_parts
            .iter()
            .any(|cp| part_matches(cp, &wanted_norm, &wanted_strip))
    }
}

pub(super) fn filter_related_tracks(
    tracks: impl IntoIterator<Item = Track>,
    current_track_id: &str,
    artist: &str,
    limit: usize,
) -> Vec<Track> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for track in tracks {
        if track.track_id == current_track_id || !matches_artist_name(&track.artist, artist) {
            continue;
        }
        if seen.insert(track.track_id.clone()) {
            out.push(track);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{album, filter_related_tracks, matches_artist_name, song};
    use crate::api::{ApiError, LyricsState};
    use soundscape_core::host::async_runtime::block_on;
    use soundscape_core::native::Track;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use url::Url;

    fn track(id: &str, title: &str, artist: &str) -> Track {
        Track {
            track_id: id.into(),
            song_id: None,
            title: title.into(),
            artist: artist.into(),
            album: None,
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        }
    }

    #[test]
    fn matches_exact_and_unicode_case_insensitive_artists() {
        assert!(matches_artist_name("Mgła", "Mgła"));
        assert!(matches_artist_name("MGŁA", "mgła"));
        assert!(!matches_artist_name("Taco Hemingway", "Mgła"));
    }

    #[test]
    fn matches_collaborations_and_featured_credits() {
        assert!(matches_artist_name("Mgła & Guest", "Mgła"));
        assert!(matches_artist_name("Mgła feat. Guest", "Mgła"));
        assert!(matches_artist_name(
            "Guest ft. Mgła (prod. Someone)",
            "Mgła"
        ));
    }

    #[test]
    fn rejects_substring_artist_false_positives() {
        assert!(!matches_artist_name("Fairground Attraction", "Air"));
        assert!(!matches_artist_name("Machine Girl", "Conway the Machine"));
    }

    #[test]
    fn filter_related_tracks_excludes_title_matches_current_and_dupes() {
        let items = vec![
            track("t1", "With Hearts Toward None I", "Mgła"),
            track("t2", "Mgła I (Siwe włosy)", "Taco Hemingway"),
            track("t3", "Mgła II (Mówisz, masz)", "Taco Hemingway"),
            track("t4", "With Hearts Toward None II", "Mgła"),
            track("t4", "With Hearts Toward None II", "Mgła"),
            track("t5", "Exercises in Futility I", "Mgła"),
        ];
        let related = filter_related_tracks(items, "t1", "Mgła", 16);
        let ids: Vec<&str> = related.iter().map(|t| t.track_id.as_str()).collect();
        assert_eq!(ids, vec!["t4", "t5"]);
    }

    /// Answers the lyrics with one line and everything else with `status`.
    fn server(status: &'static str) -> Url {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut asked = [0; 4096];
                let read = stream.read(&mut asked).unwrap_or(0);
                let (status, body) = if asked[..read].starts_with(b"GET /api/lyrics") {
                    let lyrics = r#"{"lyrics":{"synced":false,"instrumental":false,"lines":[{"at":null,"text":"La"}],"source":"x"}}"#;
                    ("200 OK", lyrics)
                } else {
                    (status, "{}")
                };
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                );
            }
        });
        Url::parse(&address).unwrap()
    }

    fn album(server: Url) -> Result<crate::app::AlbumDetail, ApiError> {
        let found = album::find_album(server, "t".into(), "A".into(), "B".into(), None);
        block_on(found)
    }

    #[test]
    fn something_missing_from_the_library_is_not_a_failure() {
        let missing = album(server("404 Not Found")).unwrap();
        assert!(missing.tracks.is_empty() && missing.error.is_none());
        let refused = album(server("401 Unauthorized")).unwrap_err();
        assert!(refused.is_signed_out());
        let offline = album(Url::parse("http://127.0.0.1:9/").unwrap()).unwrap_err();
        assert_eq!(offline.message(), "Could not reach the Soundscape server.");
    }

    #[test]
    fn a_song_keeps_its_lyrics_when_the_other_lookups_fail() {
        for (status, signed_out) in [
            ("404 Not Found", None),
            ("502 Bad Gateway", Some(false)),
            ("401 Unauthorized", Some(true)),
        ] {
            let found = song::find_song(server(status), "t".into(), track("1", "Song", "A"));
            let detail = block_on(found);
            assert!(matches!(detail.lyrics, LyricsState::Found(_)), "{status}");
            assert!(!detail.loading);
            let error = detail.error.as_ref().map(ApiError::is_signed_out);
            assert_eq!(error, signed_out, "{status}");
        }
    }
}
