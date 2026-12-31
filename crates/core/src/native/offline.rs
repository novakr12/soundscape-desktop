use super::Track;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use url::Url;

pub const MAX_OFFLINE_TRACK_BYTES: u64 = 250 * 1024 * 1024;
const INDEX_FILE: &str = "index.json";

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

impl OfflineStore {
    pub fn load(config_dir: &Path) -> Self {
        let dir = config_dir.join("offline");
        let index_path = dir.join(INDEX_FILE);
        let mut index = std::fs::read_to_string(&index_path)
            .ok()
            .and_then(|text| serde_json::from_str::<OfflineIndex>(&text).ok())
            .unwrap_or_default();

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

        Self { dir, index }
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
            .and_then(|()| file.flush())
            .map_err(|err| {
                let _ = std::fs::remove_file(&tmp_path);
                format!("Couldn't write offline index: {err}")
            })?;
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
        self.index.entries.insert(
            id,
            OfflineEntry {
                track,
                file_name,
                bytes,
            },
        );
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
        for id in unreferenced {
            if let Some(entry) = self.index.entries.remove(&id)
                && valid_file_name(&entry.file_name)
            {
                let _ = std::fs::remove_file(self.dir.join(&entry.file_name));
            }
        }
        self.save()
    }

    pub fn remove_all(&mut self) -> Result<(), String> {
        for entry in self.index.entries.values() {
            if valid_file_name(&entry.file_name) {
                let _ = std::fs::remove_file(self.dir.join(&entry.file_name));
            }
        }
        self.index.entries.clear();
        self.index.groups.clear();
        self.save()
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

    if let Err(err) = file.flush() {
        return Err(format!("Couldn't flush \"{}\": {err}", track.title));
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
}
