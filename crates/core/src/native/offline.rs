use super::Track;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use url::Url;

pub const MAX_OFFLINE_TRACK_BYTES: u64 = 250 * 1024 * 1024;
const INDEX_FILE: &str = "index.json";
const CORRUPT_INDEX_PREFIX: &str = "index.json.corrupt";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum OfflineGroupKind {
    Album,
    Playlist,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct OfflineGroup {
    pub key: String,
    pub kind: OfflineGroupKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    pub track_ids: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct OfflineEntry {
    pub track: Track,
    pub file_name: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct OfflineIndex {
    #[serde(default)]
    pub entries: HashMap<String, OfflineEntry>,
    #[serde(default)]
    pub groups: Vec<OfflineGroup>,
}

#[derive(Clone, Debug)]
pub struct OfflineStore {
    dir: PathBuf,
    index: OfflineIndex,
    pending_deletes: Vec<String>,
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3u64);
    }
    hash
}

pub fn safe_track_stem(track_id: &str) -> String {
    let prefix: String = track_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect();
    let prefix = if prefix.is_empty() {
        "track"
    } else {
        prefix.as_str()
    };
    let hash = fnv1a_64(track_id.as_bytes());
    format!("{prefix}_{hash:016x}")
}

pub fn ext_for_content_type(content_type: Option<&str>) -> &'static str {
    let mime = content_type
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match mime.as_str() {
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/aac" | "audio/x-m4a" => "m4a",
        "audio/ogg" | "application/ogg" => "ogg",
        "audio/opus" => "opus",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/webm" => "webm",
        _ => "audio",
    }
}

fn valid_id_segment(raw: &str) -> bool {
    !raw.is_empty() && raw != "." && raw != ".." && !raw.contains('/') && !raw.contains('\\')
}

fn valid_file_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/') && !name.contains('\\')
}

pub fn audio_download_url(server: &Url, track: &Track, quality: u8) -> Option<Url> {
    let (route, id) = match track.song_id.as_deref() {
        Some(song_id) if valid_id_segment(song_id) => ("full-song", song_id),
        _ if valid_id_segment(&track.track_id) => ("listen", track.track_id.as_str()),
        _ => return None,
    };
    let mut target = server.join("/").ok()?;
    {
        let mut segments = target.path_segments_mut().ok()?;
        segments.clear().push("api").push(route).push(id);
    }
    crate::relay::ask_quality(&mut target, crate::relay::known_quality(quality));
    Some(target)
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1_000_000_000.0)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{:.0} KB", bytes as f64 / 1_000.0)
    } else {
        format!("{bytes} B")
    }
}

fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(err) => {
            if to.exists() {
                let _ = std::fs::remove_file(to);
                std::fs::rename(from, to)
            } else {
                Err(err)
            }
        }
    }
}

fn is_downloadable_content_type(content_type: Option<&str>) -> bool {
    let Some(raw) = content_type else {
        return true;
    };
    let mime = raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    mime.is_empty()
        || mime.starts_with("audio/")
        || mime == "application/octet-stream"
        || mime == "application/ogg"
}

fn shared_album_id<'a>(tracks: impl IntoIterator<Item = &'a Track>) -> Option<&'a str> {
    let mut ids = tracks
        .into_iter()
        .filter_map(|track| track.album_id.as_deref());
    let first = ids.next()?;
    ids.all(|id| id == first).then_some(first)
}

/// The album id names the group; artist and title only stand in when the songs carry none.
pub fn offline_album_key(tracks: &[Track], artist: &str, title: &str) -> String {
    if let Some(id) = shared_album_id(tracks) {
        return format!("album:{id}");
    }
    format!(
        "album:{}::{}",
        artist.trim().to_lowercase(),
        title.trim().to_lowercase()
    )
}

fn backup_corrupt_index(dir: &Path, index_path: &Path) {
    let mut target = dir.join(CORRUPT_INDEX_PREFIX);
    if target.exists() {
        for n in 1..=100 {
            let candidate = dir.join(format!("{CORRUPT_INDEX_PREFIX}.{n}"));
            if !candidate.exists() {
                target = candidate;
                break;
            }
        }
    }
    match replace_file(index_path, &target) {
        Ok(()) => eprintln!(
            "Offline index was damaged; backed up to {}.",
            target.display()
        ),
        Err(err) => {
            eprintln!("Offline index was damaged and couldn't be backed up: {err}");
            // Any backup, even an empty one, keeps the next start from sweeping the songs.
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&target);
        }
    }
}

fn is_index_backup(entry: &std::fs::DirEntry) -> bool {
    let name = entry.file_name();
    name.to_string_lossy().starts_with(CORRUPT_INDEX_PREFIX)
}

fn sweep_unreferenced_files(dir: &Path, index: &OfflineIndex) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let referenced: HashSet<&str> = index
        .entries
        .values()
        .map(|entry| entry.file_name.as_str())
        .collect();
    let entries: Vec<_> = entries.flatten().collect();
    // A backed-up index may list songs the current one doesn't know.
    if entries.iter().any(is_index_backup) {
        return;
    }
    for entry in entries {
        if !entry.file_type().is_ok_and(|ft| ft.is_file()) {
            continue;
        }
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if name == INDEX_FILE || referenced.contains(name) {
            continue;
        }
        let _ = std::fs::remove_file(entry.path());
    }
}

impl OfflineStore {
    pub fn load(config_dir: &Path) -> Self {
        let dir = config_dir.join("offline");
        let index_path = dir.join(INDEX_FILE);
        let (mut index, parsed_cleanly) = match std::fs::read_to_string(&index_path) {
            Ok(text) => match serde_json::from_str::<OfflineIndex>(&text) {
                Ok(index) => (index, true),
                Err(_) => {
                    backup_corrupt_index(&dir, &index_path);
                    (OfflineIndex::default(), false)
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                (OfflineIndex::default(), false)
            }
            Err(_) => {
                backup_corrupt_index(&dir, &index_path);
                (OfflineIndex::default(), false)
            }
        };

        index.entries.retain(|_, entry| {
            valid_file_name(&entry.file_name) && dir.join(&entry.file_name).is_file()
        });
        for group in &mut index.groups {
            let mut seen = HashSet::new();
            group
                .track_ids
                .retain(|id| index.entries.contains_key(id) && seen.insert(id.clone()));
        }
        index.groups.retain(|group| !group.track_ids.is_empty());

        if parsed_cleanly {
            sweep_unreferenced_files(&dir, &index);
        }

        Self {
            dir,
            index,
            pending_deletes: Vec::new(),
        }
    }

    /// Moves `album:<artist>::<title>` groups whose songs share an album id to `album:<id>`
    /// and merges any duplicates, persisting the updated index when anything changed.
    pub fn normalize_album_keys(&mut self) -> bool {
        let mut changed = false;
        let mut merged: Vec<OfflineGroup> = Vec::with_capacity(self.index.groups.len());
        let old_groups = std::mem::take(&mut self.index.groups);
        for mut group in old_groups {
            if group.kind == OfflineGroupKind::Album && group.key.contains("::") {
                let entries = (group.track_ids.iter()).filter_map(|id| self.index.entries.get(id));
                if let Some(id) = shared_album_id(entries.map(|entry| &entry.track)) {
                    group.key = format!("album:{id}");
                    changed = true;
                }
            }
            if let Some(existing) = merged.iter_mut().find(|g| g.key == group.key) {
                changed = true;
                let mut seen: HashSet<String> = existing.track_ids.iter().cloned().collect();
                for id in group.track_ids {
                    if seen.insert(id.clone()) {
                        existing.track_ids.push(id);
                    }
                }
                if existing.cover.is_none() {
                    existing.cover = group.cover;
                }
                if existing.subtitle.is_none() {
                    existing.subtitle = group.subtitle;
                }
            } else {
                merged.push(group);
            }
        }
        self.index.groups = merged;
        if changed {
            let _ = self.save();
        }
        changed
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|err| format!("Couldn't create offline directory: {err}"))?;
        let json = serde_json::to_string_pretty(&self.index)
            .map_err(|err| format!("Couldn't encode offline index: {err}"))?;
        let tmp_path = self.dir.join(format!("{INDEX_FILE}.tmp"));
        let final_path = self.dir.join(INDEX_FILE);
        let mut file = std::fs::File::create(&tmp_path)
            .map_err(|err| format!("Couldn't write offline index: {err}"))?;
        file.write_all(json.as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|err| {
                let _ = std::fs::remove_file(&tmp_path);
                format!("Couldn't write offline index: {err}")
            })?;
        drop(file);
        replace_file(&tmp_path, &final_path).map_err(|err| {
            let _ = std::fs::remove_file(&tmp_path);
            format!("Couldn't save offline index: {err}")
        })
    }

    pub fn file_path(&self, track_id: &str) -> Option<PathBuf> {
        let entry = self.index.entries.get(track_id)?;
        if !valid_file_name(&entry.file_name) {
            return None;
        }
        let path = self.dir.join(&entry.file_name);
        path.is_file().then_some(path)
    }

    pub fn contains_track(&self, track_id: &str) -> bool {
        self.file_path(track_id).is_some()
    }

    pub fn hydrate_track(&self, track: &mut Track) {
        if track.local_path.is_none()
            && let Some(path) = self.file_path(&track.track_id)
        {
            track.local_path = Some(path.to_string_lossy().into_owned());
        }
    }

    pub fn hydrate_tracks(&self, tracks: &mut [Track]) {
        for track in tracks {
            self.hydrate_track(track);
        }
    }

    pub fn groups(&self) -> &[OfflineGroup] {
        &self.index.groups
    }

    pub fn group_bytes(&self, group: &OfflineGroup) -> u64 {
        let mut seen = HashSet::new();
        group
            .track_ids
            .iter()
            .filter(|id| seen.insert(id.as_str()))
            .filter_map(|id| self.index.entries.get(id))
            .map(|entry| entry.bytes)
            .sum()
    }

    pub fn group_tracks(&self, key: &str) -> Vec<Track> {
        let Some(group) = self.index.groups.iter().find(|group| group.key == key) else {
            return Vec::new();
        };
        group
            .track_ids
            .iter()
            .filter_map(|id| self.hydrated_entry_track(id))
            .collect()
    }

    pub fn all_tracks(&self) -> Vec<Track> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for group in &self.index.groups {
            for id in &group.track_ids {
                if seen.insert(id.as_str())
                    && let Some(track) = self.hydrated_entry_track(id)
                {
                    out.push(track);
                }
            }
        }
        let mut extras: Vec<&String> = self
            .index
            .entries
            .keys()
            .filter(|id| !seen.contains(id.as_str()))
            .collect();
        extras.sort();
        for id in extras {
            if let Some(track) = self.hydrated_entry_track(id) {
                out.push(track);
            }
        }
        out
    }

    fn hydrated_entry_track(&self, track_id: &str) -> Option<Track> {
        let entry = self.index.entries.get(track_id)?;
        let path = self.file_path(track_id)?;
        let mut track = entry.track.clone();
        track.local_path = Some(path.to_string_lossy().into_owned());
        Some(track)
    }

    pub fn total_tracks(&self) -> usize {
        self.index.entries.len()
    }

    pub fn total_bytes(&self) -> u64 {
        self.index.entries.values().map(|entry| entry.bytes).sum()
    }

    fn try_remove_file(&mut self, file_name: &str) {
        if !valid_file_name(file_name) {
            return;
        }
        match std::fs::remove_file(self.dir.join(file_name)) {
            Ok(()) => self.pending_deletes.retain(|name| name != file_name),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                self.pending_deletes.retain(|name| name != file_name);
            }
            Err(_) => {
                if !self.pending_deletes.iter().any(|name| name == file_name) {
                    self.pending_deletes.push(file_name.to_string());
                }
            }
        }
    }

    fn retry_pending_deletes(&mut self) {
        if self.pending_deletes.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_deletes);
        let referenced: HashSet<&str> = self
            .index
            .entries
            .values()
            .map(|entry| entry.file_name.as_str())
            .collect();
        for name in pending {
            if referenced.contains(name.as_str()) {
                continue;
            }
            match std::fs::remove_file(self.dir.join(&name)) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => self.pending_deletes.push(name),
            }
        }
    }

    pub fn record_track(
        &mut self,
        mut track: Track,
        file_name: String,
        bytes: u64,
    ) -> Result<(), String> {
        if !valid_file_name(&file_name) {
            return Err("Invalid offline filename.".into());
        }
        let id = track.track_id.clone();
        track.local_path = None;
        self.pending_deletes.retain(|name| name != &file_name);
        self.index.entries.insert(
            id,
            OfflineEntry {
                track,
                file_name,
                bytes,
            },
        );
        self.retry_pending_deletes();
        self.save()
    }

    pub fn upsert_group(&mut self, mut group: OfflineGroup) -> Result<(), String> {
        let mut seen = HashSet::new();
        group
            .track_ids
            .retain(|id| self.index.entries.contains_key(id) && seen.insert(id.clone()));
        if group.track_ids.is_empty() {
            return Ok(());
        }
        if let Some(existing) = self
            .index
            .groups
            .iter_mut()
            .find(|item| item.key == group.key)
        {
            *existing = group;
        } else {
            self.index.groups.push(group);
        }
        self.save()
    }

    pub fn remove_group(&mut self, key: &str) -> Result<(), String> {
        self.index.groups.retain(|group| group.key != key);
        let referenced: HashSet<&str> = self
            .index
            .groups
            .iter()
            .flat_map(|group| group.track_ids.iter().map(String::as_str))
            .collect();
        let unreferenced: Vec<String> = self
            .index
            .entries
            .keys()
            .filter(|id| !referenced.contains(id.as_str()))
            .cloned()
            .collect();
        let mut files_to_remove = Vec::with_capacity(unreferenced.len());
        for id in unreferenced {
            if let Some(entry) = self.index.entries.remove(&id) {
                files_to_remove.push(entry.file_name);
            }
        }
        for file_name in files_to_remove {
            self.try_remove_file(&file_name);
        }
        self.retry_pending_deletes();
        self.save()
    }

    pub fn remove_all(&mut self) -> Result<(), String> {
        let files_to_remove: Vec<String> = self
            .index
            .entries
            .drain()
            .map(|(_, entry)| entry.file_name)
            .collect();
        self.index.groups.clear();
        for file_name in files_to_remove {
            self.try_remove_file(&file_name);
        }
        self.retry_pending_deletes();
        self.save()?;
        // Songs that only a damaged index listed go too; the backups kept them from being swept.
        let mut had_backup = false;
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if is_index_backup(&entry) {
                had_backup |= std::fs::remove_file(entry.path()).is_ok();
            }
        }
        if had_backup {
            sweep_unreferenced_files(&self.dir, &self.index);
        }
        Ok(())
    }
}

struct PartFile(PathBuf);

impl Drop for PartFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub async fn download_track_to_dir(
    server: &Url,
    token: &str,
    offline_dir: &Path,
    track: &Track,
    quality: u8,
) -> Result<(String, u64), String> {
    let url = audio_download_url(server, track, quality)
        .ok_or_else(|| format!("Couldn't build download URL for \"{}\".", track.title))?;
    std::fs::create_dir_all(offline_dir)
        .map_err(|err| format!("Couldn't create offline directory: {err}"))?;

    let mut response = crate::server::client()
        .get(url)
        .header("authorization", format!("Token {token}"))
        .send()
        .await
        .map_err(|err| format!("Download failed for \"{}\": {err}", track.title))?;

    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err("Your API token was rejected by the server.".into());
    }
    if !status.is_success() {
        return Err(format!(
            "Server returned HTTP {} for \"{}\".",
            status.as_u16(),
            track.title
        ));
    }

    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    if !is_downloadable_content_type(content_type.as_deref()) {
        return Err(format!("Unexpected content type for \"{}\".", track.title));
    }

    if response
        .content_length()
        .is_some_and(|len| len > MAX_OFFLINE_TRACK_BYTES)
    {
        return Err(format!(
            "Track \"{}\" exceeds offline size limit.",
            track.title
        ));
    }

    let ext = ext_for_content_type(content_type.as_deref());
    let file_name = format!("{}.{}", safe_track_stem(&track.track_id), ext);
    let final_path = offline_dir.join(&file_name);
    let part = PartFile(offline_dir.join(format!("{file_name}.part")));

    let mut file = std::fs::File::create(&part.0)
        .map_err(|err| format!("Couldn't create file for \"{}\": {err}", track.title))?;

    let mut total_bytes: u64 = 0;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                total_bytes = total_bytes.saturating_add(chunk.len() as u64);
                if total_bytes > MAX_OFFLINE_TRACK_BYTES {
                    return Err(format!(
                        "Track \"{}\" exceeds offline size limit.",
                        track.title
                    ));
                }
                if let Err(err) = file.write_all(&chunk) {
                    return Err(format!("Couldn't write \"{}\": {err}", track.title));
                }
            }
            Ok(None) => break,
            Err(err) => {
                return Err(format!(
                    "Download interrupted for \"{}\": {err}",
                    track.title
                ));
            }
        }
    }

    if total_bytes == 0 {
        return Err(format!(
            "Downloaded file for \"{}\" was empty.",
            track.title
        ));
    }

    if let Err(err) = file.sync_all() {
        return Err(format!("Couldn't sync \"{}\": {err}", track.title));
    }
    drop(file);

    replace_file(&part.0, &final_path)
        .map_err(|err| format!("Couldn't finalize \"{}\": {err}", track.title))?;

    Ok((file_name, total_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_config_dir(label: &str) -> PathBuf {
        let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "soundscape-offline-test-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_track(id: &str, song_id: Option<&str>) -> Track {
        Track {
            track_id: id.into(),
            song_id: song_id.map(str::to_string),
            title: format!("Title {id}"),
            artist: "Artist".into(),
            album: Some("Album".into()),
            album_id: None,
            cover: None,
            gain: None,
            duration: Some(180.0),
            local_path: None,
        }
    }

    #[test]
    fn safe_track_stem_is_deterministic_safe_and_unique() {
        let a = safe_track_stem("track-1");
        let b = safe_track_stem("track-1");
        let c = safe_track_stem("track/1");
        let traversal = safe_track_stem("../../etc/passwd");
        let empty = safe_track_stem("///");

        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(!traversal.contains('/'));
        assert!(!traversal.contains('\\'));
        assert!(!traversal.contains(".."));
        assert!(empty.starts_with("track_"));
        assert!(a.len() <= 32 + 1 + 16);
    }

    #[test]
    fn maps_content_types_and_formats_sizes() {
        assert_eq!(ext_for_content_type(Some("audio/flac")), "flac");
        assert_eq!(
            ext_for_content_type(Some("audio/mpeg; charset=utf-8")),
            "mp3"
        );
        assert_eq!(ext_for_content_type(Some("audio/mp4")), "m4a");
        assert_eq!(ext_for_content_type(Some("application/ogg")), "ogg");
        assert_eq!(ext_for_content_type(Some("audio/opus")), "opus");
        assert_eq!(ext_for_content_type(Some("audio/x-wav")), "wav");
        assert_eq!(ext_for_content_type(Some("audio/webm")), "webm");
        assert_eq!(ext_for_content_type(None), "audio");
        assert_eq!(format_bytes(500), "500 B");
        assert_eq!(format_bytes(12_300), "12 KB");
        assert_eq!(format_bytes(4_500_000), "4.5 MB");
        assert_eq!(format_bytes(2_400_000_000), "2.4 GB");
    }

    #[test]
    fn builds_audio_download_urls_and_rejects_traversal() {
        let server = Url::parse("https://music.example.com").unwrap();
        let full = audio_download_url(&server, &sample_track("t1", Some("song-9")), 0).unwrap();
        assert_eq!(
            full.as_str(),
            "https://music.example.com/api/full-song/song-9"
        );

        let listen = audio_download_url(&server, &sample_track("t1", None), 160).unwrap();
        assert_eq!(
            listen.as_str(),
            "https://music.example.com/api/listen/t1?bitrate=160"
        );

        let fallback =
            audio_download_url(&server, &sample_track("t2", Some("../bad")), 99).unwrap();
        assert_eq!(fallback.as_str(), "https://music.example.com/api/listen/t2");

        assert!(audio_download_url(&server, &sample_track("../bad", None), 0).is_none());
    }

    #[test]
    fn store_persists_prunes_hydrates_and_gc_shared_tracks() {
        let dir = temp_config_dir("store");
        let mut store = OfflineStore::load(&dir);
        std::fs::create_dir_all(store.dir()).unwrap();

        let t1 = sample_track("t1", Some("s1"));
        let t2 = sample_track("t2", Some("s2"));
        let t3 = sample_track("t3", Some("s3"));

        let f1 = format!("{}.mp3", safe_track_stem("t1"));
        let f2 = format!("{}.flac", safe_track_stem("t2"));
        let f3 = format!("{}.mp3", safe_track_stem("t3"));
        std::fs::write(store.dir().join(&f1), vec![1u8; 100]).unwrap();
        std::fs::write(store.dir().join(&f2), vec![2u8; 250]).unwrap();
        std::fs::write(store.dir().join(&f3), vec![3u8; 50]).unwrap();

        store.record_track(t1.clone(), f1.clone(), 100).unwrap();
        store.record_track(t2.clone(), f2.clone(), 250).unwrap();
        store.record_track(t3.clone(), f3.clone(), 50).unwrap();
        store
            .upsert_group(OfflineGroup {
                key: "album:a".into(),
                kind: OfflineGroupKind::Album,
                title: "Album A".into(),
                subtitle: Some("Artist".into()),
                cover: None,
                track_ids: vec!["t1".into(), "t2".into(), "t1".into()],
            })
            .unwrap();
        store
            .upsert_group(OfflineGroup {
                key: "playlist:p".into(),
                kind: OfflineGroupKind::Playlist,
                title: "Mix".into(),
                subtitle: None,
                cover: None,
                track_ids: vec!["t2".into(), "t3".into()],
            })
            .unwrap();

        // Reload and verify persistence.
        let mut reloaded = OfflineStore::load(&dir);
        assert_eq!(reloaded.total_tracks(), 3);
        assert_eq!(reloaded.total_bytes(), 400);
        assert_eq!(reloaded.groups().len(), 2);
        assert_eq!(reloaded.group_bytes(&reloaded.groups()[0]), 350);

        let mut list = vec![
            sample_track("t1", Some("s1")),
            sample_track("missing", None),
        ];
        reloaded.hydrate_tracks(&mut list);
        assert!(list[0].local_path.is_some());
        assert!(list[1].local_path.is_none());

        // Removing album:a deletes t1 (exclusive) and keeps t2 (shared with playlist:p).
        reloaded.remove_group("album:a").unwrap();
        assert!(!reloaded.dir().join(&f1).exists());
        assert!(reloaded.dir().join(&f2).exists());
        assert!(reloaded.dir().join(&f3).exists());
        assert_eq!(reloaded.total_tracks(), 2);

        // Removing playlist:p deletes both t2 and t3.
        reloaded.remove_group("playlist:p").unwrap();
        assert!(!reloaded.dir().join(&f2).exists());
        assert!(!reloaded.dir().join(&f3).exists());
        assert_eq!(reloaded.total_tracks(), 0);
        assert!(reloaded.groups().is_empty());

        // Prune missing files on load + remove_all.
        std::fs::write(reloaded.dir().join(&f1), vec![1u8; 80]).unwrap();
        reloaded.record_track(t1, f1.clone(), 80).unwrap();
        std::fs::remove_file(reloaded.dir().join(&f1)).unwrap();
        let pruned = OfflineStore::load(&dir);
        assert_eq!(pruned.total_tracks(), 0);

        let mut for_clear = OfflineStore::load(&dir);
        std::fs::write(for_clear.dir().join(&f2), vec![2u8; 40]).unwrap();
        for_clear.record_track(t2, f2.clone(), 40).unwrap();
        for_clear.remove_all().unwrap();
        assert!(!for_clear.dir().join(&f2).exists());
        assert_eq!(for_clear.total_tracks(), 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_download_leaves_no_partial_file() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let (sent, started) = std::sync::mpsc::channel();
        let (finish, finished) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = std::io::Read::read(&mut stream, &mut [0; 4096]);
            let head = "HTTP/1.1 200 OK\r\nContent-Type: audio/flac\r\nContent-Length: 1000";
            stream
                .write_all(format!("{head}\r\n\r\nabc").as_bytes())
                .unwrap();
            sent.send(()).unwrap();
            let _ = finished.recv();
        });
        let dir = temp_config_dir("cancel");
        let song = sample_track("song", Some("s-1"));
        let parts = || std::fs::read_dir(&dir).unwrap().count();
        crate::host::async_runtime::block_on(async {
            let mut download = Box::pin(download_track_to_dir(&server, "t", &dir, &song, 0));
            while parts() == 0 {
                let early = tokio::time::timeout(Duration::from_millis(20), &mut download).await;
                assert!(early.is_err(), "{early:?}");
            }
            started.recv().unwrap();
        });
        assert_eq!(parts(), 0);
        drop(finish);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_album_has_one_key_whoever_the_page_names_as_its_artist() {
        let songs = |ids: [Option<&str>; 2]| {
            ids.map(|id| Track {
                album_id: id.map(str::to_string),
                ..sample_track("t", None)
            })
        };
        let key = |ids, artist| offline_album_key(&songs(ids), artist, "Title");
        let one = [Some("1"), Some("1")];
        assert_eq!(key(one, "X"), "album:1");
        assert_eq!(key(one, "X feat. Y"), "album:1");
        assert_eq!(key([Some("2"), Some("2")], "X"), "album:2");
        assert_eq!(key([Some("1"), Some("2")], "X"), "album:x::title");
        assert_eq!(key([None, None], " X "), "album:x::title");
    }

    #[test]
    fn normalizes_and_merges_legacy_album_keys() {
        let dir = temp_config_dir("normalize-keys");
        let mut store = OfflineStore::load(&dir);
        std::fs::create_dir_all(store.dir()).unwrap();
        let t1 = sample_track("t1", Some("s1"));
        let mut t2 = sample_track("t2", Some("s2"));
        t2.album_id = Some("nav-123".into());
        let f1 = format!("{}.mp3", safe_track_stem("t1"));
        let f2 = format!("{}.mp3", safe_track_stem("t2"));
        std::fs::write(store.dir().join(&f1), vec![1u8; 20]).unwrap();
        std::fs::write(store.dir().join(&f2), vec![2u8; 20]).unwrap();
        store.record_track(t1, f1, 20).unwrap();
        store.record_track(t2, f2, 20).unwrap();
        let by_name = offline_album_key(&[], "Radiohead", "OK Computer");
        store
            .upsert_group(OfflineGroup {
                key: "album:nav-123".into(),
                kind: OfflineGroupKind::Album,
                title: "OK Computer".into(),
                subtitle: Some("Radiohead".into()),
                cover: None,
                track_ids: vec!["t1".into()],
            })
            .unwrap();
        store
            .upsert_group(OfflineGroup {
                key: by_name.clone(),
                kind: OfflineGroupKind::Album,
                title: "OK Computer".into(),
                subtitle: Some("Radiohead".into()),
                cover: Some("/cover".into()),
                track_ids: vec!["t2".into()],
            })
            .unwrap();
        store
            .upsert_group(OfflineGroup {
                key: by_name.clone(),
                track_ids: vec!["t1".into()],
                ..store.groups()[1].clone()
            })
            .unwrap();
        assert!(!store.normalize_album_keys());
        store
            .upsert_group(OfflineGroup {
                track_ids: vec!["t2".into()],
                ..store.groups()[1].clone()
            })
            .unwrap();
        assert!(store.normalize_album_keys());
        let mut store = OfflineStore::load(&dir);
        assert_eq!(store.groups().len(), 1);
        assert_eq!(store.groups()[0].key, "album:nav-123");
        assert_eq!(store.groups()[0].track_ids, vec!["t1", "t2"]);
        assert!(!store.normalize_album_keys());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_index_is_backed_up_and_audio_files_are_not_swept() {
        let dir = temp_config_dir("corrupt-index");
        let offline_dir = dir.join("offline");
        std::fs::create_dir_all(&offline_dir).unwrap();
        let audio = offline_dir.join("track_keep.flac");
        std::fs::write(&audio, b"audio-data").unwrap();
        std::fs::write(offline_dir.join(INDEX_FILE), "{truncated").unwrap();

        let store = OfflineStore::load(&dir);
        assert_eq!(store.total_tracks(), 0);
        assert!(!offline_dir.join(INDEX_FILE).exists());
        assert_eq!(
            std::fs::read_to_string(offline_dir.join(CORRUPT_INDEX_PREFIX)).unwrap(),
            "{truncated"
        );
        assert!(audio.is_file());

        // A second corrupt index creates a numbered backup without overwriting the first.
        std::fs::write(offline_dir.join(INDEX_FILE), "broken-again").unwrap();
        let _ = OfflineStore::load(&dir);
        assert_eq!(
            std::fs::read_to_string(offline_dir.join(CORRUPT_INDEX_PREFIX)).unwrap(),
            "{truncated"
        );
        assert_eq!(
            std::fs::read_to_string(offline_dir.join(format!("{CORRUPT_INDEX_PREFIX}.1"))).unwrap(),
            "broken-again"
        );
        assert!(audio.is_file());

        // Saving after recovery writes a valid index while leaving backups intact.
        store.save().unwrap();
        assert!(offline_dir.join(INDEX_FILE).is_file());
        assert!(offline_dir.join(CORRUPT_INDEX_PREFIX).is_file());
        let mut store = OfflineStore::load(&dir);
        assert!(audio.is_file());

        // Removing everything includes songs that only the damaged index listed.
        store.remove_all().unwrap();
        assert!(!audio.exists());
        assert!(!offline_dir.join(CORRUPT_INDEX_PREFIX).exists());
        assert!(offline_dir.join(INDEX_FILE).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_load_sweeps_orphaned_files_and_pending_deletes_retry() {
        let dir = temp_config_dir("sweep-orphans");
        let mut store = OfflineStore::load(&dir);
        std::fs::create_dir_all(store.dir()).unwrap();

        let t1 = sample_track("t1", Some("s1"));
        let f1 = format!("{}.mp3", safe_track_stem("t1"));
        std::fs::write(store.dir().join(&f1), vec![1u8; 64]).unwrap();
        store.record_track(t1, f1.clone(), 64).unwrap();

        // Simulate a file left behind when removal failed on Windows plus a stale .part file.
        let orphan = store.dir().join("leftover.flac");
        let stale_part = store.dir().join("aborted.mp3.part");
        std::fs::write(&orphan, b"orphan").unwrap();
        std::fs::write(&stale_part, b"part").unwrap();

        let mut reloaded = OfflineStore::load(&dir);
        assert!(reloaded.dir().join(&f1).is_file());
        assert!(!orphan.exists());
        assert!(!stale_part.exists());
        assert!(reloaded.dir().join(INDEX_FILE).is_file());

        // Pending deletes are retried on later store operations.
        let deferred = reloaded.dir().join("deferred.mp3");
        std::fs::write(&deferred, b"later").unwrap();
        reloaded.pending_deletes.push("deferred.mp3".into());
        reloaded.retry_pending_deletes();
        assert!(!deferred.exists());
        assert!(reloaded.pending_deletes.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
