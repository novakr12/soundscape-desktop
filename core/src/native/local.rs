use super::Track;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const LOCAL_COVER_EMBEDDED_PREFIX: &str = "local-embedded:";
pub const LOCAL_COVER_FILE_PREFIX: &str = "local-file:";

const MAX_SCAN_FILES: usize = 50_000;
const MAX_TAG_BYTES: usize = 16 * 1024 * 1024;
const MAX_COVER_BYTES: usize = 16 * 1024 * 1024;
const MAX_LRC_BYTES: usize = 512 * 1024;
const OGG_TAIL_BYTES: usize = 64 * 1024;

const AUDIO_EXTENSIONS: [&str; 16] = [
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "mp4", "aac", "wav", "aiff", "aif", "wma", "wv",
    "ape", "mka", "webm",
];

const FOLDER_COVER_NAMES: [&str; 4] = ["cover", "folder", "front", "album"];
const FOLDER_COVER_EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

#[derive(Clone, Debug, PartialEq)]
pub struct LocalTrack {
    pub track: Track,
    pub folder: String,
    pub file_name: String,
    pub disc_number: Option<u32>,
    pub track_number: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalScanResult {
    pub tracks: Vec<LocalTrack>,
    pub dir_counts: Vec<(String, usize)>,
    pub warnings: Vec<String>,
}

#[derive(Default)]
struct AudioMeta {
    title: Option<String>,
    artist: Option<String>,
    album_artist: Option<String>,
    album: Option<String>,
    disc_number: Option<u32>,
    track_number: Option<u32>,
    duration: Option<f64>,
    has_picture: bool,
}

pub fn is_audio_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            AUDIO_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

pub fn is_local_cover_key(key: &str) -> bool {
    key.starts_with(LOCAL_COVER_EMBEDDED_PREFIX) || key.starts_with(LOCAL_COVER_FILE_PREFIX)
}

pub fn scan_local_dirs(dirs: &[String]) -> LocalScanResult {
    let mut result = LocalScanResult::default();
    let mut visited_dirs: HashSet<PathBuf> = HashSet::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    let mut folder_covers: HashMap<PathBuf, Option<String>> = HashMap::new();

    for raw_dir in dirs {
        let trimmed = raw_dir.trim();
        if trimmed.is_empty() {
            continue;
        }
        let root = expand_home(trimmed);
        if !root.is_dir() {
            result
                .warnings
                .push(format!("Folder not found: {}", root.display()));
            result.dir_counts.push((raw_dir.clone(), 0));
            continue;
        }

        let before = result.tracks.len();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            if result.tracks.len() >= MAX_SCAN_FILES {
                result.warnings.push(format!(
                    "Stopped scanning after {MAX_SCAN_FILES} audio files."
                ));
                break;
            }
            let canonical = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            if !visited_dirs.insert(canonical) {
                continue;
            }
            let entries = match fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(err) => {
                    if dir == root {
                        result
                            .warnings
                            .push(format!("Couldn't open {}: {err}", dir.display()));
                    }
                    continue;
                }
            };
            let mut subdirs = Vec::new();
            let mut files = Vec::new();
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_string_lossy().starts_with('.') {
                    continue;
                }
                let path = entry.path();
                if path.is_dir() {
                    subdirs.push(path);
                } else if path.is_file() && is_audio_file(&path) {
                    files.push(path);
                }
            }
            subdirs.sort();
            files.sort();
            for sub in subdirs.into_iter().rev() {
                stack.push(sub);
            }
            for file in files {
                if result.tracks.len() >= MAX_SCAN_FILES {
                    break;
                }
                let canonical_file = fs::canonicalize(&file).unwrap_or_else(|_| file.clone());
                if !seen_files.insert(canonical_file) {
                    continue;
                }
                let parent_dir = file.parent().unwrap_or(root.as_path()).to_path_buf();
                let folder_cover = folder_covers
                    .entry(parent_dir.clone())
                    .or_insert_with(|| find_folder_cover(&parent_dir))
                    .clone();
                result
                    .tracks
                    .push(build_local_track(&file, raw_dir, folder_cover));
            }
        }
        let added = result.tracks.len() - before;
        result.dir_counts.push((raw_dir.clone(), added));
    }

    result.tracks.sort_by(|a, b| {
        a.folder
            .cmp(&b.folder)
            .then_with(|| {
                a.track
                    .album
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .cmp(&b.track.album.as_deref().unwrap_or("").to_lowercase())
            })
            .then_with(|| {
                a.disc_number
                    .unwrap_or(u32::MAX)
                    .cmp(&b.disc_number.unwrap_or(u32::MAX))
            })
            .then_with(|| {
                a.track_number
                    .unwrap_or(u32::MAX)
                    .cmp(&b.track_number.unwrap_or(u32::MAX))
            })
            .then_with(|| {
                a.track
                    .title
                    .to_lowercase()
                    .cmp(&b.track.title.to_lowercase())
            })
            .then_with(|| a.file_name.to_lowercase().cmp(&b.file_name.to_lowercase()))
    });

    result
}

pub fn read_local_cover_bytes(cover_key: &str) -> Option<Vec<u8>> {
    if let Some(path_str) = cover_key.strip_prefix(LOCAL_COVER_FILE_PREFIX) {
        let meta = fs::metadata(path_str).ok()?;
        if meta.len() > MAX_COVER_BYTES as u64 {
            return None;
        }
        let bytes = fs::read(path_str).ok()?;
        return (!bytes.is_empty()).then_some(bytes);
    }
    if let Some(path_str) = cover_key.strip_prefix(LOCAL_COVER_EMBEDDED_PREFIX) {
        return read_embedded_cover(Path::new(path_str));
    }
    None
}

pub fn read_local_lrc(audio_path: &Path) -> Option<String> {
    let lrc_path = audio_path.with_extension("lrc");
    let meta = fs::metadata(&lrc_path).ok()?;
    if meta.len() == 0 || meta.len() > MAX_LRC_BYTES as u64 {
        return None;
    }
    fs::read_to_string(&lrc_path).ok()
}

fn expand_home(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    } else if raw == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home);
        }
    }
    PathBuf::from(raw)
}

fn find_folder_cover(dir: &Path) -> Option<String> {
    let entries = fs::read_dir(dir).ok()?;
    let mut candidates: Vec<(usize, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !FOLDER_COVER_EXTS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
        {
            continue;
        }
        if let Some(rank) = FOLDER_COVER_NAMES
            .iter()
            .position(|known| stem.eq_ignore_ascii_case(known))
        {
            candidates.push((rank, path));
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    candidates
        .into_iter()
        .next()
        .map(|(_, path)| format!("{LOCAL_COVER_FILE_PREFIX}{}", path.to_string_lossy()))
}

fn parse_filename_fallback(stem: &str) -> (Option<u32>, Option<String>, String) {
    let trimmed = stem.trim();
    let (track_num, rest) = strip_leading_track_number(trimmed);
    if let Some((artist, title)) = rest.split_once(" - ") {
        let a = artist.trim();
        let t = title.trim();
        if !a.is_empty() && !t.is_empty() {
            return (track_num, Some(a.to_string()), t.to_string());
        }
    }
    (track_num, None, rest.to_string())
}

fn strip_leading_track_number(input: &str) -> (Option<u32>, &str) {
    let bytes = input.as_bytes();
    let mut digits = 0;
    while digits < bytes.len() && digits < 3 && bytes[digits].is_ascii_digit() {
        digits += 1;
    }
    if digits == 0 {
        return (None, input);
    }
    let after = &input[digits..];
    for sep in [" - ", ". ", " "] {
        if let Some(rest) = after.strip_prefix(sep) {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                if let Ok(num) = input[..digits].parse::<u32>() {
                    return (Some(num), trimmed);
                }
            }
        }
    }
    (None, input)
}

fn build_local_track(path: &Path, folder: &str, folder_cover: Option<String>) -> LocalTrack {
    let path_str = path.to_string_lossy().into_owned();
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path_str.clone());
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| file_name.clone());

    let meta = read_audio_meta(path);
    let (fallback_track_num, fallback_artist, fallback_title) = parse_filename_fallback(&stem);

    let title = meta
        .title
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_title);

    let parent_name = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| {
            !s.is_empty() && Path::new(folder).file_name().and_then(|f| f.to_str()) != Some(*s)
        })
        .map(str::to_string);

    let grandparent_name = path
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| {
            !s.is_empty() && Path::new(folder).file_name().and_then(|f| f.to_str()) != Some(*s)
        })
        .map(str::to_string);

    let album = meta.album.filter(|s| !s.is_empty()).or(parent_name.clone());
    let artist = meta
        .artist
        .filter(|s| !s.is_empty())
        .or_else(|| meta.album_artist.filter(|s| !s.is_empty()))
        .or(fallback_artist)
        .or_else(|| parent_name.and(grandparent_name))
        .unwrap_or_else(|| "Unknown Artist".to_string());

    let track_number = meta.track_number.or(fallback_track_num);
    let cover = if meta.has_picture {
        Some(format!("{LOCAL_COVER_EMBEDDED_PREFIX}{path_str}"))
    } else {
        folder_cover
    };

    LocalTrack {
        track: Track {
            track_id: format!("local:{path_str}"),
            song_id: None,
            title,
            artist,
            album,
            album_id: None,
            cover,
            gain: None,
            duration: meta.duration.filter(|d| d.is_finite() && *d > 0.0),
            local_path: Some(path_str),
        },
        folder: folder.to_string(),
        file_name,
        disc_number: meta.disc_number,
        track_number,
    }
}

fn read_audio_meta(path: &Path) -> AudioMeta {
    let mut meta = AudioMeta::default();
    let Ok(mut file) = File::open(path) else {
        return meta;
    };
    let mut head = [0_u8; 16];
    let Ok(n) = file.read(&mut head) else {
        return meta;
    };
    if n < 4 {
        return meta;
    }

    if head.starts_with(b"fLaC") {
        let _ = file.seek(SeekFrom::Start(0));
        parse_flac(&mut file, &mut meta, false);
    } else if n >= 3 && head.starts_with(b"ID3") {
        let _ = file.seek(SeekFrom::Start(0));
        parse_id3(&mut file, &mut meta, false);
    } else if head.starts_with(b"OggS") {
        let _ = file.seek(SeekFrom::Start(0));
        parse_ogg(&mut file, &mut meta);
    } else if n >= 8 && &head[4..8] == b"ftyp" {
        let _ = file.seek(SeekFrom::Start(0));
        parse_mp4(&mut file, &mut meta, false);
    } else if n >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WAVE" {
        let _ = file.seek(SeekFrom::Start(0));
        parse_wav(&mut file, &mut meta);
    }

    if meta.title.is_none() && meta.artist.is_none() && meta.album.is_none() {
        parse_id3v1_tail(&mut file, &mut meta);
    }
    meta
}

fn read_embedded_cover(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut head = [0_u8; 16];
    let n = file.read(&mut head).ok()?;
    if n < 4 {
        return None;
    }
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut meta = AudioMeta::default();
    if head.starts_with(b"fLaC") {
        return parse_flac(&mut file, &mut meta, true);
    }
    if n >= 3 && head.starts_with(b"ID3") {
        return parse_id3(&mut file, &mut meta, true);
    }
    if n >= 8 && &head[4..8] == b"ftyp" {
        return parse_mp4(&mut file, &mut meta, true);
    }
    None
}

fn parse_track_or_disc_num(raw: &str) -> Option<u32> {
    let head = raw.split('/').next()?.trim();
    head.parse::<u32>().ok().filter(|&n| n > 0)
}

fn parse_vorbis_comment(data: &[u8], meta: &mut AudioMeta) {
    if data.len() < 4 {
        return;
    }
    let vendor_len = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let mut off = 4 + vendor_len;
    if off + 4 > data.len() {
        return;
    }
    let count =
        u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize;
    off += 4;
    for _ in 0..count.min(256) {
        if off + 4 > data.len() {
            break;
        }
        let len =
            u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize;
        off += 4;
        if off + len > data.len() {
            break;
        }
        if let Ok(text) = std::str::from_utf8(&data[off..off + len]) {
            if let Some((key, val)) = text.split_once('=') {
                let val = val.trim();
                if !val.is_empty() {
                    if key.eq_ignore_ascii_case("TITLE") && meta.title.is_none() {
                        meta.title = Some(val.to_string());
                    } else if key.eq_ignore_ascii_case("ARTIST") && meta.artist.is_none() {
                        meta.artist = Some(val.to_string());
                    } else if key.eq_ignore_ascii_case("ALBUMARTIST") && meta.album_artist.is_none()
                    {
                        meta.album_artist = Some(val.to_string());
                    } else if key.eq_ignore_ascii_case("ALBUM") && meta.album.is_none() {
                        meta.album = Some(val.to_string());
                    } else if key.eq_ignore_ascii_case("TRACKNUMBER") && meta.track_number.is_none()
                    {
                        meta.track_number = parse_track_or_disc_num(val);
                    } else if key.eq_ignore_ascii_case("DISCNUMBER") && meta.disc_number.is_none() {
                        meta.disc_number = parse_track_or_disc_num(val);
                    }
                }
            }
        }
        off += len;
    }
}

fn parse_flac(file: &mut File, meta: &mut AudioMeta, want_picture: bool) -> Option<Vec<u8>> {
    let mut magic = [0_u8; 4];
    file.read_exact(&mut magic).ok()?;
    if &magic != b"fLaC" {
        return None;
    }
    let mut header = [0_u8; 4];
    for _ in 0..128 {
        if file.read_exact(&mut header).is_err() {
            break;
        }
        let is_last = (header[0] & 0x80) != 0;
        let block_type = header[0] & 0x7F;
        let block_len = u32::from_be_bytes([0, header[1], header[2], header[3]]) as usize;

        if block_type == 0 && (18..=1024).contains(&block_len) {
            let mut buf = vec![0_u8; block_len];
            if file.read_exact(&mut buf).is_err() {
                break;
            }
            let sample_rate = ((u32::from(buf[10]) << 12)
                | (u32::from(buf[11]) << 4)
                | (u32::from(buf[12]) >> 4)) as u64;
            let total_samples = (u64::from(buf[13] & 0x0F) << 32)
                | u64::from(u32::from_be_bytes([buf[14], buf[15], buf[16], buf[17]]));
            if sample_rate > 0 && total_samples > 0 {
                meta.duration = Some(total_samples as f64 / sample_rate as f64);
            }
        } else if block_type == 4 && block_len <= MAX_TAG_BYTES {
            let mut buf = vec![0_u8; block_len];
            if file.read_exact(&mut buf).is_err() {
                break;
            }
            parse_vorbis_comment(&buf, meta);
        } else if block_type == 6 {
            meta.has_picture = true;
            if want_picture && block_len <= MAX_COVER_BYTES {
                let mut buf = vec![0_u8; block_len];
                if file.read_exact(&mut buf).is_ok() {
                    if let Some(pic) = extract_flac_picture(&buf) {
                        return Some(pic);
                    }
                }
            } else if file.seek(SeekFrom::Current(block_len as i64)).is_err() {
                break;
            }
        } else if file.seek(SeekFrom::Current(block_len as i64)).is_err() {
            break;
        }

        if is_last {
            break;
        }
    }
    None
}

fn extract_flac_picture(block: &[u8]) -> Option<Vec<u8>> {
    if block.len() < 32 {
        return None;
    }
    let mut off = 4;
    let mime_len =
        u32::from_be_bytes([block[off], block[off + 1], block[off + 2], block[off + 3]]) as usize;
    off = off.checked_add(4)?.checked_add(mime_len)?;
    if off + 4 > block.len() {
        return None;
    }
    let desc_len =
        u32::from_be_bytes([block[off], block[off + 1], block[off + 2], block[off + 3]]) as usize;
    off = off.checked_add(4)?.checked_add(desc_len)?.checked_add(16)?;
    if off + 4 > block.len() {
        return None;
    }
    let data_len =
        u32::from_be_bytes([block[off], block[off + 1], block[off + 2], block[off + 3]]) as usize;
    off += 4;
    if data_len == 0 || off + data_len > block.len() {
        return None;
    }
    Some(block[off..off + data_len].to_vec())
}

fn synchsafe_u32(bytes: [u8; 4]) -> usize {
    ((usize::from(bytes[0] & 0x7F)) << 21)
        | ((usize::from(bytes[1] & 0x7F)) << 14)
        | ((usize::from(bytes[2] & 0x7F)) << 7)
        | usize::from(bytes[3] & 0x7F)
}

fn parse_id3(file: &mut File, meta: &mut AudioMeta, want_picture: bool) -> Option<Vec<u8>> {
    let mut header = [0_u8; 10];
    file.read_exact(&mut header).ok()?;
    if &header[..3] != b"ID3" {
        return None;
    }
    let version = header[3];
    if !(2..=4).contains(&version) {
        return None;
    }
    let flags = header[5];
    let tag_size = synchsafe_u32([header[6], header[7], header[8], header[9]]);
    let cap = if want_picture {
        MAX_COVER_BYTES
    } else {
        MAX_TAG_BYTES
    };
    let read_len = tag_size.min(cap);
    let mut data = vec![0_u8; read_len];
    let actual = file.read(&mut data).ok()?;
    data.truncate(actual);

    let mut off = 0;
    if (flags & 0x40) != 0 && off + 4 <= data.len() {
        let ext_len = if version == 4 {
            synchsafe_u32([data[off], data[off + 1], data[off + 2], data[off + 3]])
        } else {
            u32::from_be_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize
                + 4
        };
        off = off.saturating_add(ext_len).min(data.len());
    }

    if version == 2 {
        while off + 6 <= data.len() {
            let id = &data[off..off + 3];
            if id == [0, 0, 0] {
                break;
            }
            let size =
                u32::from_be_bytes([0, data[off + 3], data[off + 4], data[off + 5]]) as usize;
            off += 6;
            if size == 0 || off + size > data.len() {
                break;
            }
            let payload = &data[off..off + size];
            if id == b"TT2" && meta.title.is_none() {
                meta.title = decode_id3_text(payload);
            } else if id == b"TP1" && meta.artist.is_none() {
                meta.artist = decode_id3_text(payload);
            } else if id == b"TP2" && meta.album_artist.is_none() {
                meta.album_artist = decode_id3_text(payload);
            } else if id == b"TAL" && meta.album.is_none() {
                meta.album = decode_id3_text(payload);
            } else if id == b"TRK" && meta.track_number.is_none() {
                meta.track_number =
                    decode_id3_text(payload).and_then(|s| parse_track_or_disc_num(&s));
            } else if id == b"TPA" && meta.disc_number.is_none() {
                meta.disc_number =
                    decode_id3_text(payload).and_then(|s| parse_track_or_disc_num(&s));
            } else if id == b"PIC" {
                meta.has_picture = true;
            }
            off += size;
        }
        return None;
    }

    while off + 10 <= data.len() {
        let id = &data[off..off + 4];
        if id == [0, 0, 0, 0] {
            break;
        }
        let raw_size = [data[off + 4], data[off + 5], data[off + 6], data[off + 7]];
        let size = if version == 4 {
            synchsafe_u32(raw_size)
        } else {
            u32::from_be_bytes(raw_size) as usize
        };
        off += 10;
        if size == 0 || off + size > data.len() {
            break;
        }
        let payload = &data[off..off + size];
        if id == b"TIT2" && meta.title.is_none() {
            meta.title = decode_id3_text(payload);
        } else if id == b"TPE1" && meta.artist.is_none() {
            meta.artist = decode_id3_text(payload);
        } else if id == b"TPE2" && meta.album_artist.is_none() {
            meta.album_artist = decode_id3_text(payload);
        } else if id == b"TALB" && meta.album.is_none() {
            meta.album = decode_id3_text(payload);
        } else if id == b"TRCK" && meta.track_number.is_none() {
            meta.track_number = decode_id3_text(payload).and_then(|s| parse_track_or_disc_num(&s));
        } else if id == b"TPOS" && meta.disc_number.is_none() {
            meta.disc_number = decode_id3_text(payload).and_then(|s| parse_track_or_disc_num(&s));
        } else if id == b"TLEN" && meta.duration.is_none() {
            meta.duration = decode_id3_text(payload)
                .and_then(|s| s.trim().parse::<f64>().ok())
                .filter(|&ms| ms > 0.0)
                .map(|ms| ms / 1000.0);
        } else if id == b"APIC" {
            meta.has_picture = true;
            if want_picture {
                if let Some(pic) = extract_id3_apic(payload) {
                    return Some(pic);
                }
            }
        }
        off += size;
    }
    None
}

fn decode_id3_text(payload: &[u8]) -> Option<String> {
    let (&enc, raw) = payload.split_first()?;
    let decoded = match enc {
        0 => raw
            .split(|&b| b == 0)
            .next()
            .unwrap_or(&[])
            .iter()
            .map(|&b| char::from(b))
            .collect::<String>(),
        1 => decode_utf16_with_bom(raw),
        2 => decode_utf16_bytes(raw, false),
        3 => String::from_utf8_lossy(raw.split(|&b| b == 0).next().unwrap_or(&[])).into_owned(),
        _ => return None,
    };
    let trimmed = decoded.trim().trim_matches('\0').trim().to_string();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn decode_utf16_with_bom(raw: &[u8]) -> String {
    if raw.starts_with(&[0xFF, 0xFE]) {
        decode_utf16_bytes(&raw[2..], true)
    } else if raw.starts_with(&[0xFE, 0xFF]) {
        decode_utf16_bytes(&raw[2..], false)
    } else {
        decode_utf16_bytes(raw, true)
    }
}

fn decode_utf16_bytes(raw: &[u8], little_endian: bool) -> String {
    let mut units = Vec::with_capacity(raw.len() / 2);
    for &pair in raw.as_chunks::<2>().0 {
        let code = if little_endian {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        };
        if code == 0 {
            break;
        }
        units.push(code);
    }
    String::from_utf16_lossy(&units)
}

fn extract_id3_apic(payload: &[u8]) -> Option<Vec<u8>> {
    if payload.len() < 4 {
        return None;
    }
    let enc = payload[0];
    let mut off = 1;
    while off < payload.len() && payload[off] != 0 {
        off += 1;
    }
    off += 1; // skip MIME NUL
    off += 1; // skip picture type
    if off >= payload.len() {
        return None;
    }
    if enc == 1 || enc == 2 {
        while off + 1 < payload.len() && (payload[off] != 0 || payload[off + 1] != 0) {
            off += 2;
        }
        off += 2;
    } else {
        while off < payload.len() && payload[off] != 0 {
            off += 1;
        }
        off += 1;
    }
    if off >= payload.len() {
        return None;
    }
    let data = &payload[off..];
    (!data.is_empty() && data.len() <= MAX_COVER_BYTES).then(|| data.to_vec())
}

fn parse_id3v1_tail(file: &mut File, meta: &mut AudioMeta) {
    let Ok(len) = file.seek(SeekFrom::End(0)) else {
        return;
    };
    if len < 128 || file.seek(SeekFrom::End(-128)).is_err() {
        return;
    }
    let mut buf = [0_u8; 128];
    if file.read_exact(&mut buf).is_err() || &buf[..3] != b"TAG" {
        return;
    }
    let clean = |slice: &[u8]| -> Option<String> {
        let s: String = slice
            .split(|&b| b == 0)
            .next()
            .unwrap_or(&[])
            .iter()
            .map(|&b| char::from(b))
            .collect();
        let trimmed = s.trim().to_string();
        (!trimmed.is_empty()).then_some(trimmed)
    };
    if meta.title.is_none() {
        meta.title = clean(&buf[3..33]);
    }
    if meta.artist.is_none() {
        meta.artist = clean(&buf[33..63]);
    }
    if meta.album.is_none() {
        meta.album = clean(&buf[63..93]);
    }
    if meta.track_number.is_none() && buf[125] == 0 && buf[126] > 0 {
        meta.track_number = Some(u32::from(buf[126]));
    }
}

fn parse_ogg(file: &mut File, meta: &mut AudioMeta) {
    let mut head = vec![0_u8; OGG_TAIL_BYTES];
    let Ok(read_len) = file.read(&mut head) else {
        return;
    };
    head.truncate(read_len);

    let mut sample_rate: u32 = 0;
    let mut packet = Vec::new();
    let mut off = 0;
    let mut pages = 0;
    while off + 27 <= head.len() && pages < 16 {
        if &head[off..off + 4] != b"OggS" {
            break;
        }
        let seg_count = usize::from(head[off + 26]);
        if off + 27 + seg_count > head.len() {
            break;
        }
        let segs = &head[off + 27..off + 27 + seg_count];
        let body_len: usize = segs.iter().map(|&s| usize::from(s)).sum();
        let body_start = off + 27 + seg_count;
        if body_start + body_len > head.len() {
            break;
        }
        let mut cur = body_start;
        for &seg in segs {
            let slen = usize::from(seg);
            packet.extend_from_slice(&head[cur..cur + slen]);
            cur += slen;
            if seg < 255 {
                if packet.starts_with(b"\x01vorbis") && packet.len() >= 16 {
                    sample_rate =
                        u32::from_le_bytes([packet[12], packet[13], packet[14], packet[15]]);
                } else if packet.starts_with(b"OpusHead") && packet.len() >= 16 {
                    sample_rate = 48_000;
                } else if packet.starts_with(b"\x03vorbis") && packet.len() > 7 {
                    parse_vorbis_comment(&packet[7..], meta);
                } else if packet.starts_with(b"OpusTags") && packet.len() > 8 {
                    parse_vorbis_comment(&packet[8..], meta);
                }
                packet.clear();
            }
        }
        off = body_start + body_len;
        pages += 1;
    }

    if sample_rate > 0 {
        if let Ok(file_len) = file.seek(SeekFrom::End(0)) {
            let tail_start = file_len.saturating_sub(OGG_TAIL_BYTES as u64);
            if file.seek(SeekFrom::Start(tail_start)).is_ok() {
                let mut tail = Vec::new();
                if file
                    .take(OGG_TAIL_BYTES as u64)
                    .read_to_end(&mut tail)
                    .is_ok()
                {
                    let mut pos = tail.len();
                    while pos >= 14 {
                        if let Some(found) = tail[..pos].windows(4).rposition(|w| w == b"OggS") {
                            if found + 14 <= tail.len() {
                                let granule = u64::from_le_bytes([
                                    tail[found + 6],
                                    tail[found + 7],
                                    tail[found + 8],
                                    tail[found + 9],
                                    tail[found + 10],
                                    tail[found + 11],
                                    tail[found + 12],
                                    tail[found + 13],
                                ]);
                                if granule != u64::MAX && granule > 0 {
                                    meta.duration = Some(granule as f64 / f64::from(sample_rate));
                                    break;
                                }
                            }
                            pos = found;
                        } else {
                            break;
                        }
                    }
                }
            }
        }
    }
}

fn parse_mp4(file: &mut File, meta: &mut AudioMeta, want_picture: bool) -> Option<Vec<u8>> {
    let file_len = file.seek(SeekFrom::End(0)).ok()?;
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut off = 0_u64;
    while off + 8 <= file_len {
        file.seek(SeekFrom::Start(off)).ok()?;
        let mut hdr = [0_u8; 8];
        file.read_exact(&mut hdr).ok()?;
        let mut size = u64::from(u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]));
        let box_type = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let mut payload_start = off + 8;
        if size == 1 {
            let mut ext = [0_u8; 8];
            file.read_exact(&mut ext).ok()?;
            size = u64::from_be_bytes(ext);
            payload_start += 8;
        } else if size == 0 {
            size = file_len - off;
        }
        if size < 8 || off + size > file_len {
            break;
        }
        if &box_type == b"moov" {
            let cap = if want_picture {
                MAX_COVER_BYTES
            } else {
                MAX_TAG_BYTES
            };
            let payload_len = (off + size - payload_start) as usize;
            if payload_len <= cap {
                let mut buf = vec![0_u8; payload_len];
                file.seek(SeekFrom::Start(payload_start)).ok()?;
                file.read_exact(&mut buf).ok()?;
                return parse_mp4_moov(&buf, meta, want_picture);
            }
            return None;
        }
        off += size;
    }
    None
}

fn mp4_children(buf: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut off = 0;
    std::iter::from_fn(move || {
        if off + 8 > buf.len() {
            return None;
        }
        let size =
            u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]) as usize;
        if size < 8 || off + size > buf.len() {
            return None;
        }
        let kind = [buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]];
        let payload = &buf[off + 8..off + size];
        off += size;
        Some((kind, payload))
    })
}

fn parse_mp4_moov(buf: &[u8], meta: &mut AudioMeta, want_picture: bool) -> Option<Vec<u8>> {
    for (kind, payload) in mp4_children(buf) {
        if &kind == b"mvhd" && payload.len() >= 20 {
            let version = payload[0];
            if version == 0 && payload.len() >= 20 {
                let timescale =
                    u32::from_be_bytes([payload[12], payload[13], payload[14], payload[15]]);
                let duration =
                    u32::from_be_bytes([payload[16], payload[17], payload[18], payload[19]]);
                if timescale > 0 && duration > 0 {
                    meta.duration = Some(f64::from(duration) / f64::from(timescale));
                }
            } else if version == 1 && payload.len() >= 32 {
                let timescale =
                    u32::from_be_bytes([payload[20], payload[21], payload[22], payload[23]]);
                let duration = u64::from_be_bytes([
                    payload[24],
                    payload[25],
                    payload[26],
                    payload[27],
                    payload[28],
                    payload[29],
                    payload[30],
                    payload[31],
                ]);
                if timescale > 0 && duration > 0 {
                    meta.duration = Some(duration as f64 / f64::from(timescale));
                }
            }
        } else if &kind == b"udta" {
            for (ukind, upayload) in mp4_children(payload) {
                if &ukind == b"meta" && upayload.len() > 4 {
                    for (mkind, mpayload) in mp4_children(&upayload[4..]) {
                        if &mkind == b"ilst" {
                            if let Some(pic) = parse_mp4_ilst(mpayload, meta, want_picture) {
                                return Some(pic);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn parse_mp4_ilst(buf: &[u8], meta: &mut AudioMeta, want_picture: bool) -> Option<Vec<u8>> {
    for (kind, payload) in mp4_children(buf) {
        for (dkind, dpayload) in mp4_children(payload) {
            if &dkind != b"data" || dpayload.len() <= 8 {
                continue;
            }
            let val = &dpayload[8..];
            if &kind == b"\xa9nam" && meta.title.is_none() {
                let s = String::from_utf8_lossy(val).trim().to_string();
                if !s.is_empty() {
                    meta.title = Some(s);
                }
            } else if &kind == b"\xa9ART" && meta.artist.is_none() {
                let s = String::from_utf8_lossy(val).trim().to_string();
                if !s.is_empty() {
                    meta.artist = Some(s);
                }
            } else if &kind == b"aART" && meta.album_artist.is_none() {
                let s = String::from_utf8_lossy(val).trim().to_string();
                if !s.is_empty() {
                    meta.album_artist = Some(s);
                }
            } else if &kind == b"\xa9alb" && meta.album.is_none() {
                let s = String::from_utf8_lossy(val).trim().to_string();
                if !s.is_empty() {
                    meta.album = Some(s);
                }
            } else if &kind == b"trkn" && val.len() >= 4 && meta.track_number.is_none() {
                let num = u16::from_be_bytes([val[2], val[3]]);
                if num > 0 {
                    meta.track_number = Some(u32::from(num));
                }
            } else if &kind == b"disk" && val.len() >= 4 && meta.disc_number.is_none() {
                let num = u16::from_be_bytes([val[2], val[3]]);
                if num > 0 {
                    meta.disc_number = Some(u32::from(num));
                }
            } else if &kind == b"covr" {
                meta.has_picture = true;
                if want_picture && !val.is_empty() && val.len() <= MAX_COVER_BYTES {
                    return Some(val.to_vec());
                }
            }
        }
    }
    None
}

fn parse_wav(file: &mut File, meta: &mut AudioMeta) {
    let mut header = [0_u8; 12];
    if file.read_exact(&mut header).is_err() || &header[..4] != b"RIFF" || &header[8..12] != b"WAVE"
    {
        return;
    }
    let mut byte_rate: u32 = 0;
    let mut chunk_hdr = [0_u8; 8];
    for _ in 0..64 {
        if file.read_exact(&mut chunk_hdr).is_err() {
            break;
        }
        let id = [chunk_hdr[0], chunk_hdr[1], chunk_hdr[2], chunk_hdr[3]];
        let size = u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]]);
        if &id == b"fmt " && size >= 16 {
            let mut fmt = [0_u8; 16];
            if file.read_exact(&mut fmt).is_err() {
                break;
            }
            byte_rate = u32::from_le_bytes([fmt[8], fmt[9], fmt[10], fmt[11]]);
            let skip = i64::from(size - 16) + i64::from(size & 1);
            if skip > 0 && file.seek(SeekFrom::Current(skip)).is_err() {
                break;
            }
        } else if &id == b"data" {
            if byte_rate > 0 && size > 0 {
                meta.duration = Some(f64::from(size) / f64::from(byte_rate));
            }
            break;
        } else {
            let skip = i64::from(size) + i64::from(size & 1);
            if file.seek(SeekFrom::Current(skip)).is_err() {
                break;
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub async fn pick_local_directory() -> Result<Option<String>, String> {
    use futures_util::Stream;
    use std::future::poll_fn;
    use std::pin::Pin;
    use std::time::Duration;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    static REQUEST_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let connection = crate::bus::session()
        .await
        .map_err(|error| error.to_string())?;
    let seq = REQUEST_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let token = format!("soundscape_dir_{}_{seq}", std::process::id());
    let unique = connection
        .unique_name()
        .ok_or_else(|| "Couldn't read the D-Bus connection name.".to_string())?;
    let expected =
        OwnedObjectPath::try_from(crate::autostart::request_path(unique.as_str(), &token))
            .map_err(|error| error.to_string())?;
    let proxy = zbus::Proxy::new(
        &connection,
        "org.freedesktop.portal.Desktop",
        expected.clone(),
        "org.freedesktop.portal.Request",
    )
    .await
    .map_err(|error| error.to_string())?;
    let mut fallback_proxy = None;
    let mut responses = proxy
        .receive_signal("Response")
        .await
        .map_err(|error| error.to_string())?;

    let mut options: HashMap<&str, Value> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("directory", Value::from(true));
    options.insert("multiple", Value::from(false));
    let reply = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.FileChooser"),
            "OpenFile",
            &("", "Choose a local music folder", options),
        )
        .await
        .map_err(|_| "Couldn't open the system folder picker.".to_string())?;
    let actual: OwnedObjectPath = reply
        .body()
        .deserialize()
        .map_err(|error| error.to_string())?;
    if actual != expected {
        let fallback = fallback_proxy.insert(
            zbus::Proxy::new(
                &connection,
                "org.freedesktop.portal.Desktop",
                actual,
                "org.freedesktop.portal.Request",
            )
            .await
            .map_err(|error| error.to_string())?,
        );
        responses = fallback
            .receive_signal("Response")
            .await
            .map_err(|error| error.to_string())?;
    }

    let next_msg = poll_fn(|context| Pin::new(&mut responses).poll_next(context));
    match tokio::time::timeout(Duration::from_secs(120), next_msg).await {
        Ok(Some(message)) => {
            let (code, results): (u32, HashMap<String, OwnedValue>) = message
                .body()
                .deserialize()
                .map_err(|error| error.to_string())?;
            if code != 0 {
                return Ok(None);
            }
            let Some(uris_val) = results.get("uris") else {
                return Ok(None);
            };
            let uris = Vec::<String>::try_from(uris_val.clone()).unwrap_or_default();
            let Some(first) = uris.first() else {
                return Ok(None);
            };
            let parsed = url::Url::parse(first).map_err(|e| e.to_string())?;
            let path = parsed
                .to_file_path()
                .map_err(|()| "Selected folder is not a local path.".to_string())?;
            Ok(Some(path.to_string_lossy().into_owned()))
        }
        Ok(None) | Err(_) => Ok(None),
    }
}

#[cfg(target_os = "windows")]
pub async fn pick_local_directory() -> Result<Option<String>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    tokio::task::spawn_blocking(|| {
        let script = concat!(
            "Add-Type -AssemblyName System.Windows.Forms; ",
            "$d = New-Object System.Windows.Forms.FolderBrowserDialog; ",
            "$d.Description = 'Choose a local music folder'; ",
            "$d.ShowNewFolderButton = $false; ",
            "if ($d.ShowDialog() -eq 'OK') { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Write-Output $d.SelectedPath }"
        );
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Couldn't open the folder picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok((!path.is_empty()).then_some(path))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn pick_local_directory() -> Result<Option<String>, String> {
    Err("Enter a folder path manually on this platform.".into())
}

#[cfg(test)]
mod local_tests {
    use super::*;
    use crate::native::source_for;
    use crate::relay::Relay;
    use url::Url;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "soundscape-local-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_wav(path: &Path, sample_rate: u32, samples: usize) {
        let data_bytes = (samples * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&1_u16.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2_u16.to_le_bytes());
        wav.extend_from_slice(&16_u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        wav.resize(44 + data_bytes as usize, 0);
        fs::write(path, wav).unwrap();
    }

    fn push_flac_block(out: &mut Vec<u8>, last: bool, block_type: u8, data: &[u8]) {
        let flag = if last { 0x80 } else { 0x00 } | (block_type & 0x7F);
        let len = data.len() as u32;
        let len_be = len.to_be_bytes();
        out.push(flag);
        out.extend_from_slice(&len_be[1..4]);
        out.extend_from_slice(data);
    }

    fn write_flac(path: &Path, pic_bytes: &[u8]) {
        let mut flac = Vec::new();
        flac.extend_from_slice(b"fLaC");

        // STREAMINFO (34 bytes): 44100 Hz, 441000 samples (10.0s)
        let mut info = vec![0_u8; 34];
        let sr: u32 = 44_100;
        info[10] = (sr >> 12) as u8;
        info[11] = (sr >> 4) as u8;
        info[12] = ((sr & 0x0F) << 4) as u8;
        let total: u32 = 441_000;
        info[14..18].copy_from_slice(&total.to_be_bytes());
        push_flac_block(&mut flac, false, 0, &info);

        // VORBIS_COMMENT
        let comments = [
            "TITLE=Flac Track",
            "ARTIST=Flac Artist",
            "ALBUM=Flac Album",
            "TRACKNUMBER=2/10",
            "DISCNUMBER=1",
        ];
        let mut vc = Vec::new();
        vc.extend_from_slice(&0_u32.to_le_bytes()); // empty vendor
        vc.extend_from_slice(&(comments.len() as u32).to_le_bytes());
        for c in comments {
            vc.extend_from_slice(&(c.len() as u32).to_le_bytes());
            vc.extend_from_slice(c.as_bytes());
        }
        push_flac_block(&mut flac, false, 4, &vc);

        // PICTURE (type 6)
        let mime = b"image/png";
        let mut pic = Vec::new();
        pic.extend_from_slice(&3_u32.to_be_bytes());
        pic.extend_from_slice(&(mime.len() as u32).to_be_bytes());
        pic.extend_from_slice(mime);
        pic.extend_from_slice(&0_u32.to_be_bytes()); // desc
        pic.extend_from_slice(&[0_u8; 16]); // dimensions
        pic.extend_from_slice(&(pic_bytes.len() as u32).to_be_bytes());
        pic.extend_from_slice(pic_bytes);
        push_flac_block(&mut flac, true, 6, &pic);

        fs::write(path, flac).unwrap();
    }

    fn write_id3_mp3(path: &Path, pic_bytes: &[u8]) {
        let mut frames = Vec::new();
        let mut push_text = |id: &[u8; 4], val: &str| {
            frames.extend_from_slice(id);
            let size = (1 + val.len()) as u32;
            frames.extend_from_slice(&size.to_be_bytes());
            frames.extend_from_slice(&[0, 0]);
            frames.push(3); // UTF-8
            frames.extend_from_slice(val.as_bytes());
        };
        push_text(b"TIT2", "MP3 Title");
        push_text(b"TPE1", "MP3 Artist");
        push_text(b"TALB", "MP3 Album");
        push_text(b"TRCK", "3");
        push_text(b"TLEN", "125000");

        let mut apic = Vec::new();
        apic.push(0); // latin1
        apic.extend_from_slice(b"image/jpeg\0");
        apic.push(3); // front cover
        apic.push(0); // empty desc
        apic.extend_from_slice(pic_bytes);
        frames.extend_from_slice(b"APIC");
        frames.extend_from_slice(&(apic.len() as u32).to_be_bytes());
        frames.extend_from_slice(&[0, 0]);
        frames.extend_from_slice(&apic);

        let len = frames.len();
        let sync = [
            ((len >> 21) & 0x7F) as u8,
            ((len >> 14) & 0x7F) as u8,
            ((len >> 7) & 0x7F) as u8,
            (len & 0x7F) as u8,
        ];
        let mut mp3 = Vec::new();
        mp3.extend_from_slice(b"ID3\x03\x00\x00");
        mp3.extend_from_slice(&sync);
        mp3.extend_from_slice(&frames);
        fs::write(path, mp3).unwrap();
    }

    #[test]
    fn recognizes_audio_extensions_case_insensitively() {
        assert!(is_audio_file(Path::new("/music/a.mp3")));
        assert!(is_audio_file(Path::new("/music/b.FLAC")));
        assert!(is_audio_file(Path::new("/music/c.Opus")));
        assert!(!is_audio_file(Path::new("/music/cover.jpg")));
        assert!(!is_audio_file(Path::new("/music/lyrics.lrc")));
    }

    #[test]
    fn parses_filename_fallbacks_cleanly() {
        assert_eq!(
            parse_filename_fallback("01 - Blue Monday"),
            (Some(1), None, "Blue Monday".into())
        );
        assert_eq!(
            parse_filename_fallback("01 - New Order - Blue Monday"),
            (Some(1), Some("New Order".into()), "Blue Monday".into())
        );
        assert_eq!(
            parse_filename_fallback("04. Track Four"),
            (Some(4), None, "Track Four".into())
        );
    }

    #[test]
    fn scans_local_directories_tags_covers_and_lrc() {
        let root = temp_dir("scan");
        let album_dir = root.join("Artist Folder").join("Album Folder");
        fs::create_dir_all(&album_dir).unwrap();
        let missing_dir = root.join("missing-folder");

        let cover_file_bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3];
        fs::write(album_dir.join("cover.jpg"), &cover_file_bytes).unwrap();

        let wav_path = album_dir.join("01 - Bare Wav.wav");
        write_wav(&wav_path, 8_000, 16_000); // 2.0s
        fs::write(wav_path.with_extension("lrc"), "[00:01.00]Hello WAV").unwrap();

        let flac_path = root.join("track.flac");
        let flac_pic = vec![0x89, b'P', b'N', b'G', 9, 8, 7];
        write_flac(&flac_path, &flac_pic);

        let mp3_path = root.join("track.mp3");
        let mp3_pic = vec![0xFF, 0xD8, 0xFF, 0xDB, 5, 6];
        write_id3_mp3(&mp3_path, &mp3_pic);

        let scan = scan_local_dirs(&[
            root.to_string_lossy().into_owned(),
            missing_dir.to_string_lossy().into_owned(),
        ]);
        assert_eq!(scan.tracks.len(), 3);
        assert_eq!(scan.dir_counts.len(), 2);
        assert_eq!(scan.dir_counts[0].1, 3);
        assert_eq!(scan.dir_counts[1].1, 0);
        assert_eq!(scan.warnings.len(), 1);

        let wav_t = scan
            .tracks
            .iter()
            .find(|t| t.file_name == "01 - Bare Wav.wav")
            .unwrap();
        assert_eq!(wav_t.track.title, "Bare Wav");
        assert_eq!(wav_t.track.artist, "Artist Folder");
        assert_eq!(wav_t.track.album.as_deref(), Some("Album Folder"));
        assert!((wav_t.track.duration.unwrap() - 2.0).abs() < 0.01);
        let folder_cover_key = wav_t.track.cover.as_deref().unwrap();
        assert!(folder_cover_key.starts_with(LOCAL_COVER_FILE_PREFIX));
        assert_eq!(
            read_local_cover_bytes(folder_cover_key).as_deref(),
            Some(cover_file_bytes.as_slice())
        );
        assert_eq!(
            read_local_lrc(&wav_path).as_deref(),
            Some("[00:01.00]Hello WAV")
        );

        let flac_t = scan
            .tracks
            .iter()
            .find(|t| t.file_name == "track.flac")
            .unwrap();
        assert_eq!(flac_t.track.title, "Flac Track");
        assert_eq!(flac_t.track.artist, "Flac Artist");
        assert_eq!(flac_t.track.album.as_deref(), Some("Flac Album"));
        assert_eq!(flac_t.track_number, Some(2));
        assert_eq!(flac_t.disc_number, Some(1));
        assert!((flac_t.track.duration.unwrap() - 10.0).abs() < 0.01);
        assert_eq!(
            read_local_cover_bytes(flac_t.track.cover.as_deref().unwrap()).as_deref(),
            Some(flac_pic.as_slice())
        );

        let mp3_t = scan
            .tracks
            .iter()
            .find(|t| t.file_name == "track.mp3")
            .unwrap();
        assert_eq!(mp3_t.track.title, "MP3 Title");
        assert_eq!(mp3_t.track.artist, "MP3 Artist");
        assert_eq!(mp3_t.track.album.as_deref(), Some("MP3 Album"));
        assert_eq!(mp3_t.track_number, Some(3));
        assert!((mp3_t.track.duration.unwrap() - 125.0).abs() < 0.01);
        assert_eq!(
            read_local_cover_bytes(mp3_t.track.cover.as_deref().unwrap()).as_deref(),
            Some(mp3_pic.as_slice())
        );

        let relay =
            Relay::start(Url::parse("https://music.example/").unwrap(), "t".into()).unwrap();
        let file_uri = source_for(&relay, &flac_t.track).unwrap();
        assert_eq!(file_uri.scheme(), "file");
        assert_eq!(file_uri.to_file_path().unwrap(), flac_path);

        let _ = fs::remove_dir_all(&root);
    }
}
