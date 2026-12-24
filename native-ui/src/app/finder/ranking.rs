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
mod tests {
    use super::{FINDER_PAGES, Query, build_finder_items, merge_finder_tracks};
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

        assert!(Query::new("npl").fuzzy_score("Now Playing").is_some());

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
            album_tagged: true,
            album_artist: None,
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
            album_tagged: true,
            album_artist: None,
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
            album_tagged: true,
            album_artist: Some("Bjork Band".into()),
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
            &vespertine[0].kind,
            super::FinderEntryKind::Album { artist, is_local: true, .. } if artist == "Bjork Band"
        ));

        let by_album_artist = build_finder_items("bjork band", &resp, &lib, &[], &local);
        assert!(
            by_album_artist
                .iter()
                .any(|entry| entry.kind_label == "Album" && entry.title == "Vespertine")
        );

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
}
