use super::scoring::{
    Query, canonical_track_key, is_primary_artist_only, normalize_finder_text, primary_artist_key,
};
use super::{FinderEntry, FinderEntryKind, MAX_FINDER_LIBRARY_ITEMS};
use crate::api::{self, FinderResponse};
use crate::app::{SHUFFLE_NODE, Screen};
use crate::icons::Icon;
use soundscape_core::native::{LocalTrack, Track};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

const PAGES_SHOWN: usize = 4;
const KEYWORD_FROM: usize = 3;
const TIE_BONUS: f32 = 20.0;
const MIN_ALBUM_SCORE: f32 = 120.0;
const MAX_OTHER_ENTITIES: usize = 24;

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

pub fn build_finder_items(
    query: &str,
    results: &FinderResponse,
    library: &[Track],
    playlists: &[(String, String)],
    local_tracks: &[LocalTrack],
) -> Vec<FinderEntry> {
    let wanted = query.trim();
    if wanted.is_empty() {
        return FINDER_PAGES
            .into_iter()
            .map(|(label, _, key, icon)| page_entry(label, key, icon))
            .collect();
    }
    let query = Query::new(wanted);
    let server_library: Vec<Track> = results
        .library
        .iter()
        .map(api::FinderLibrarySong::to_native)
        .collect();

    let mut pages = matching_pages(&query, playlists);
    let page_comes_first = pages
        .iter()
        .any(|page| page.title.to_lowercase().starts_with(&query.lower));
    let mut music = order_music(
        best_tracks(&query, results, library, &server_library, local_tracks),
        matching_artists(&query, results, library.iter().chain(&server_library)),
        matching_albums(
            &query,
            results,
            library.iter().chain(&server_library),
            local_tracks,
        ),
    );

    if page_comes_first {
        pages.extend(music);
        pages
    } else {
        music.extend(pages);
        music
    }
}

fn page_entry(label: &str, key: &str, icon: Icon) -> FinderEntry {
    FinderEntry {
        title: label.to_string(),
        detail: String::new(),
        kind_label: "Page",
        cover: None,
        kind: FinderEntryKind::Page {
            target: page_screen_for_key(key),
            icon,
        },
    }
}

fn matching_pages(query: &Query, playlists: &[(String, String)]) -> Vec<FinderEntry> {
    let mut scored = Vec::new();
    let mut by_keyword = Vec::new();
    let use_keywords = query.lower.chars().count() >= KEYWORD_FROM;
    for (label, keywords, key, icon) in FINDER_PAGES {
        if let Some(score) = query.fuzzy_score(label) {
            scored.push((score, page_entry(label, key, icon)));
        } else if use_keywords && keywords.contains(&query.lower) {
            by_keyword.push(page_entry(label, key, icon));
        }
    }
    for (node, name) in playlists {
        if let Some(score) = query.fuzzy_score(name) {
            let mut entry = page_entry(name, node, Icon::Queue);
            entry.detail = "Playlist".into();
            scored.push((score, entry));
        }
    }
    scored.sort_by(|(a, _), (b, _)| b.total_cmp(a));
    scored
        .into_iter()
        .map(|(_, entry)| entry)
        .chain(by_keyword)
        .take(PAGES_SHOWN)
        .collect()
}

struct TrackCandidate<'a> {
    kind_label: &'static str,
    track: Cow<'a, Track>,
}

impl TrackCandidate<'_> {
    fn into_entry(self) -> FinderEntry {
        let track = self.track.into_owned();
        let detail = match &track.album {
            Some(album) if !album.is_empty() => format!("{} · {}", track.artist, album),
            _ => track.artist.clone(),
        };
        FinderEntry {
            title: track.title.clone(),
            detail,
            kind_label: self.kind_label,
            cover: track.cover.clone(),
            kind: FinderEntryKind::Song(track),
        }
    }
}

#[derive(Default)]
struct TrackList<'a> {
    found: Vec<TrackCandidate<'a>>,
    by_id: HashMap<String, usize>,
    by_meta: HashMap<(String, String), usize>,
    by_canon: HashMap<(String, String), usize>,
}

impl<'a> TrackList<'a> {
    fn add(
        &mut self,
        kind_label: &'static str,
        track: Cow<'a, Track>,
        merge: fn(&mut Track, Track),
    ) {
        let id = track_id_key(&track);
        let meta = (track.artist.to_lowercase(), track.title.to_lowercase());
        let canon = canonical_track_key(&track.artist, &track.title);
        let known = self
            .by_id
            .get(&id)
            .or_else(|| self.by_meta.get(&meta))
            .or_else(|| canon.as_ref().and_then(|key| self.by_canon.get(key)))
            .copied();
        let idx = known.unwrap_or(self.found.len());
        if known.is_some() {
            merge(self.found[idx].track.to_mut(), track.into_owned());
        } else {
            self.found.push(TrackCandidate { kind_label, track });
        }
        self.by_id.entry(id).or_insert(idx);
        self.by_meta.entry(meta).or_insert(idx);
        if let Some(canon) = canon {
            self.by_canon.entry(canon).or_insert(idx);
        }
    }
}

fn track_id_key(track: &Track) -> String {
    track
        .song_id
        .as_deref()
        .unwrap_or(&track.track_id)
        .to_lowercase()
}

fn merge_song(existing: &mut Track, mut song: Track) {
    if !is_primary_artist_only(&existing.artist) && is_primary_artist_only(&song.artist) {
        std::mem::swap(existing, &mut song);
    }
    existing.cover = pick_preferred_cover(existing.cover.take(), song.cover);
}

fn merge_library_track(existing: &mut Track, track: Track) {
    existing.cover = track.cover.clone().or(existing.cover.take());
    fill_gaps(existing, track);
}

fn fill_gaps(existing: &mut Track, track: Track) {
    existing.song_id = existing.song_id.take().or(track.song_id);
    existing.album = existing.album.take().or(track.album);
    existing.duration = existing.duration.or(track.duration);
    existing.cover = existing.cover.take().or(track.cover);
    existing.local_path = existing.local_path.take().or(track.local_path);
}

fn best_tracks<'a>(
    query: &Query,
    results: &FinderResponse,
    library: &[Track],
    server_library: &[Track],
    local_tracks: &'a [LocalTrack],
) -> Vec<(f32, TrackCandidate<'a>)> {
    let mut list = TrackList::default();
    for song in &results.songs {
        list.add("Song", Cow::Owned(song.to_native()), merge_song);
    }
    for track in merge_finder_tracks(library, server_library) {
        list.add("Library", Cow::Owned(track), merge_library_track);
    }
    for entry in local_tracks {
        if query.matches_track(&entry.track) {
            list.add("Local", Cow::Borrowed(&entry.track), fill_gaps);
        }
    }

    let mut scored: Vec<_> = list
        .found
        .into_iter()
        .map(|found| {
            (
                query.score_track(&found.track.title, &found.track.artist),
                found,
            )
        })
        .collect();
    let best_first = |(score_a, a): &(f32, TrackCandidate),
                      (score_b, b): &(f32, TrackCandidate)| {
        score_b
            .total_cmp(score_a)
            .then_with(|| compare_lowercase(&a.track.title, &b.track.title))
            .then_with(|| compare_lowercase(&a.track.artist, &b.track.artist))
            .then_with(|| compare_lowercase(&a.track.track_id, &b.track.track_id))
    };
    if scored.len() > MAX_FINDER_LIBRARY_ITEMS {
        scored.select_nth_unstable_by(MAX_FINDER_LIBRARY_ITEMS, best_first);
        scored.truncate(MAX_FINDER_LIBRARY_ITEMS);
    }
    scored.sort_by(best_first);
    scored
}

fn compare_lowercase(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

struct ArtistCandidate {
    name: String,
    cover: Option<String>,
    plays: u64,
    listeners: u64,
    score: f32,
}

impl ArtistCandidate {
    fn into_entry(self) -> FinderEntry {
        let detail = if self.plays > 0 {
            format!("{} plays · {} listeners", self.plays, self.listeners)
        } else {
            String::new()
        };
        FinderEntry {
            title: self.name.clone(),
            detail,
            kind_label: "Artist",
            cover: self.cover.clone(),
            kind: FinderEntryKind::Artist {
                name: self.name,
                cover: self.cover,
            },
        }
    }
}

fn matching_artists<'a>(
    query: &Query,
    results: &FinderResponse,
    tracks: impl Iterator<Item = &'a Track>,
) -> Vec<ArtistCandidate> {
    let mut found: Vec<ArtistCandidate> = Vec::new();
    let mut by_name: HashMap<String, usize> = HashMap::new();
    for artist in &results.artists {
        let key = normalize_finder_text(&artist.name);
        if key.is_empty() || by_name.contains_key(&key) {
            continue;
        }
        by_name.insert(key, found.len());
        found.push(ArtistCandidate {
            name: artist.name.clone(),
            cover: artist.cover.clone(),
            plays: artist.plays,
            listeners: artist.listeners,
            score: query.score_artist(&artist.name),
        });
    }
    for track in tracks {
        let key = normalize_finder_text(&track.artist);
        if let Some(&idx) = by_name.get(&key) {
            let cover = &mut found[idx].cover;
            *cover = cover.take().or_else(|| track.cover.clone());
            continue;
        }
        let score = query.score_artist(&track.artist);
        if score > 0.0 {
            by_name.insert(key, found.len());
            found.push(ArtistCandidate {
                name: track.artist.clone(),
                cover: track.cover.clone(),
                plays: 0,
                listeners: 0,
                score,
            });
        }
    }
    found.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| compare_lowercase(&a.name, &b.name))
    });
    found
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

impl AlbumCandidate {
    fn from_track(track: &Track, artist: &str, title: &str, is_local: bool, score: f32) -> Self {
        Self {
            title: title.to_string(),
            artist: artist.to_string(),
            cover: track.cover.clone(),
            plays: 0,
            node: track
                .album_id
                .as_deref()
                .filter(|_| !is_local)
                .map(|id| format!("album:{id}")),
            is_local,
            score,
        }
    }

    fn into_entry(self) -> FinderEntry {
        let detail = if self.plays > 0 {
            format!("{} · {} plays", self.artist, self.plays)
        } else {
            self.artist.clone()
        };
        FinderEntry {
            title: self.title.clone(),
            detail,
            kind_label: "Album",
            cover: self.cover.clone(),
            kind: FinderEntryKind::Album {
                artist: self.artist,
                title: self.title,
                cover: self.cover,
                node: self.node,
                is_local: self.is_local,
            },
        }
    }
}

#[derive(Default)]
struct AlbumList {
    found: Vec<AlbumCandidate>,
    by_node: HashMap<String, usize>,
    by_meta: HashMap<(String, String), usize>,
}

impl AlbumList {
    fn add(&mut self, album: AlbumCandidate) {
        let title_key = normalize_finder_text(&album.title);
        if title_key.is_empty() {
            return;
        }
        let mut artist_key = primary_artist_key(&album.artist);
        if artist_key.is_empty() {
            artist_key = normalize_finder_text(&album.artist);
        }
        let meta = (artist_key, title_key);
        let known = album
            .node
            .as_ref()
            .and_then(|node| self.by_node.get(node))
            .or_else(|| self.by_meta.get(&meta))
            .copied();
        let idx = known.unwrap_or(self.found.len());
        if known.is_some() {
            merge_album(&mut self.found[idx], album);
        } else {
            self.found.push(album);
        }
        if let Some(node) = &self.found[idx].node {
            self.by_node.entry(node.clone()).or_insert(idx);
        }
        self.by_meta.entry(meta).or_insert(idx);
    }
}

fn merge_album(existing: &mut AlbumCandidate, album: AlbumCandidate) {
    existing.cover = pick_preferred_cover(existing.cover.take(), album.cover);
    existing.plays = existing.plays.max(album.plays);
    existing.node = existing.node.take().or(album.node);
    existing.is_local &= album.is_local;
    if !is_primary_artist_only(&existing.artist) && is_primary_artist_only(&album.artist) {
        existing.artist = album.artist;
    }
    existing.score = existing.score.max(album.score);
}

fn matching_albums<'a>(
    query: &Query,
    results: &FinderResponse,
    library: impl Iterator<Item = &'a Track>,
    local_tracks: &'a [LocalTrack],
) -> Vec<AlbumCandidate> {
    let mut list = AlbumList::default();
    for album in &results.albums {
        list.add(AlbumCandidate {
            title: album.title.clone(),
            artist: album.artist.clone(),
            cover: album.cover.clone(),
            plays: album.plays,
            node: album
                .href
                .as_deref()
                .and_then(api::navidrome_album_id_from_href)
                .map(|id| format!("album:{id}")),
            is_local: false,
            score: query.score_album(&album.title, &album.artist),
        });
    }

    let mut scores: HashMap<(&str, &str, Option<&String>), f32> = HashMap::new();
    let tracks = library.map(|track| (track, None, false)).chain(
        local_tracks
            .iter()
            .map(|entry| (&entry.track, entry.album_artist.as_ref(), true)),
    );
    for (track, album_artist, is_local) in tracks {
        let title = track.album.as_deref().unwrap_or_default().trim();
        if title.is_empty() {
            continue;
        }
        let score = *scores
            .entry((title, &track.artist, album_artist))
            .or_insert_with(|| {
                let by_album_artist = album_artist.map_or(0.0, |artist| {
                    query
                        .score_album(title, artist)
                        .max(query.score_artist(artist).min(MIN_ALBUM_SCORE))
                });
                query.score_album(title, &track.artist).max(by_album_artist)
            });
        if score >= MIN_ALBUM_SCORE {
            let artist = album_artist.unwrap_or(&track.artist);
            list.add(AlbumCandidate::from_track(
                track, artist, title, is_local, score,
            ));
        }
    }

    let mut found = list.found;
    found.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| compare_lowercase(&a.title, &b.title))
            .then_with(|| compare_lowercase(&a.artist, &b.artist))
    });
    found
}

fn order_music(
    tracks: Vec<(f32, TrackCandidate)>,
    artists: Vec<ArtistCandidate>,
    albums: Vec<AlbumCandidate>,
) -> Vec<FinderEntry> {
    let top_song_score = tracks.first().map_or(0.0, |(score, _)| *score);
    let beats_songs = |score: f32| score > 0.0 && score + TIE_BONUS >= top_song_score;
    let (top_artists, other_artists): (Vec<_>, Vec<_>) = artists
        .into_iter()
        .partition(|artist| beats_songs(artist.score));
    let (top_albums, other_albums): (Vec<_>, Vec<_>) = albums
        .into_iter()
        .partition(|album| beats_songs(album.score));

    let mut promoted: Vec<(f32, FinderEntry)> = top_artists
        .into_iter()
        .map(|artist| (artist.score, artist.into_entry()))
        .chain(
            top_albums
                .into_iter()
                .map(|album| (album.score, album.into_entry())),
        )
        .collect();
    promoted.sort_by(|(score_a, _), (score_b, _)| score_b.total_cmp(score_a));

    promoted
        .into_iter()
        .map(|(_, entry)| entry)
        .chain(tracks.into_iter().map(|(_, track)| track.into_entry()))
        .chain(
            other_artists
                .into_iter()
                .take(MAX_OTHER_ENTITIES)
                .map(ArtistCandidate::into_entry),
        )
        .chain(
            other_albums
                .into_iter()
                .take(MAX_OTHER_ENTITIES)
                .map(AlbumCandidate::into_entry),
        )
        .collect()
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
#[path = "ranking_tests.rs"]
mod tests;
