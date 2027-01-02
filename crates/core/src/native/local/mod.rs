mod picker;
mod tags;

pub use picker::pick_local_directory;
use tags::{read_audio_meta, read_embedded_cover};

use super::Track;
use std::collections::{HashMap, HashSet};
use std::fs;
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
    pub album_tagged: bool,
    pub album_artist: Option<String>,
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
            let last_number = last_track_number(&files);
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
                    .push(build_local_track(&file, raw_dir, folder_cover, last_number));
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
    } else if raw == "~"
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home);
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

fn parse_filename_fallback(stem: &str, last_number: u32) -> (Option<u32>, Option<String>, String) {
    let trimmed = stem.trim();
    let (track_num, rest) = strip_leading_track_number(trimmed, last_number);
    if let Some((artist, title)) = rest.split_once(" - ") {
        let a = artist.trim();
        let t = title.trim();
        if !a.is_empty() && !t.is_empty() {
            return (track_num, Some(a.to_string()), t.to_string());
        }
    }
    (track_num, None, rest.to_string())
}

/// The number of a name like "01 Title", with nothing but a space after two or three digits.
fn bare_number(stem: &str) -> Option<u32> {
    let (digits, rest) = stem.trim().split_once(' ')?;
    let numbered = matches!(digits.len(), 2 | 3)
        && digits.bytes().all(|byte| byte.is_ascii_digit())
        && !rest.starts_with("- ");
    numbered.then(|| digits.parse().ok()).flatten()
}

/// How far the folder counts on from its padded names: 12 for "01 Title" to "12 Title".
fn last_track_number(files: &[PathBuf]) -> u32 {
    let (mut numbers, mut last) = (HashSet::new(), None);
    for stem in files.iter().filter_map(|file| file.file_stem()) {
        let stem = stem.to_string_lossy();
        if let Some(number) = bare_number(&stem) {
            numbers.insert(number);
            if stem.trim().starts_with('0') {
                last = last.max(Some(number));
            }
        }
    }
    let Some(mut last) = last else {
        return 0;
    };
    while numbers.contains(&(last + 1)) {
        last += 1;
    }
    last
}

// "50 Cent" is a name and "12 Title" may be a track, so an unpadded bare number only counts
// when the folder's padded numbers run on to it.
fn strip_leading_track_number(input: &str, last_number: u32) -> (Option<u32>, &str) {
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
        if sep == " "
            && !input.starts_with('0')
            && bare_number(input).is_none_or(|number| number > last_number)
        {
            break;
        }
        if let Some(rest) = after.strip_prefix(sep) {
            let trimmed = rest.trim();
            if !trimmed.is_empty()
                && let Ok(num) = input[..digits].parse::<u32>()
            {
                return (Some(num), trimmed);
            }
        }
    }
    (None, input)
}

fn build_local_track(
    path: &Path,
    folder: &str,
    folder_cover: Option<String>,
    last_number: u32,
) -> LocalTrack {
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
    let (fallback_track_num, fallback_artist, fallback_title) =
        parse_filename_fallback(&stem, last_number);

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

    let album = meta.album.filter(|s| !s.is_empty());
    let album_tagged = album.is_some();
    let album = album.or(parent_name.clone());
    let album_artist = meta.album_artist.filter(|s| !s.trim().is_empty());
    let artist = meta
        .artist
        .filter(|s| !s.is_empty())
        .or_else(|| album_artist.clone())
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
        album_tagged,
        album_artist,
        folder: folder.to_string(),
        file_name,
        disc_number: meta.disc_number,
        track_number,
    }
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
            "ALBUMARTIST=Flac Band",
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
            parse_filename_fallback("01 - Blue Monday", 0),
            (Some(1), None, "Blue Monday".into())
        );
        assert_eq!(
            parse_filename_fallback("01 - New Order - Blue Monday", 0),
            (Some(1), Some("New Order".into()), "Blue Monday".into())
        );
        assert_eq!(
            parse_filename_fallback("04. Track Four", 0),
            (Some(4), None, "Track Four".into())
        );
        assert_eq!(
            parse_filename_fallback("50 Cent - In Da Club", 0),
            (None, Some("50 Cent".into()), "In Da Club".into())
        );
        assert_eq!(
            parse_filename_fallback("99 Problems", 0),
            (None, None, "99 Problems".into())
        );
        assert_eq!(bare_number("01 Intro"), Some(1));
        assert_eq!(bare_number("01 - Intro"), None);
        assert_eq!(bare_number("3 Doors Down - Kryptonite"), None);
        assert_eq!(
            parse_filename_fallback("12 Outro", 12),
            (Some(12), None, "Outro".into())
        );
    }

    #[test]
    fn a_numbered_song_in_a_mixed_folder_leaves_names_with_numbers_alone() {
        let root = temp_dir("numbers");
        let names = |folder: &str, files: &[&str]| {
            let dir = root.join(folder);
            fs::create_dir_all(&dir).unwrap();
            for file in files {
                write_wav(&dir.join(format!("{file}.wav")), 8_000, 8);
            }
            let scan = scan_local_dirs(&[dir.to_string_lossy().into_owned()]);
            let named = scan.tracks.into_iter().map(|found| {
                let Track { artist, title, .. } = found.track;
                (found.track_number, artist, title)
            });
            named.collect::<Vec<_>>()
        };
        let found = |number, artist: &str, title: &str| (number, artist.into(), title.into());
        assert_eq!(
            names(
                "mixed",
                &[
                    "01 Intro",
                    "3 Doors Down - Kryptonite",
                    "50 Cent - In Da Club",
                    "99 Problems",
                ]
            ),
            [
                found(Some(1), "Unknown Artist", "Intro"),
                found(None, "Unknown Artist", "99 Problems"),
                found(None, "50 Cent", "In Da Club"),
                found(None, "3 Doors Down", "Kryptonite"),
            ]
        );
        assert_eq!(
            names("album", &["09 Nine", "10 Ten", "11 Eleven"]),
            [
                found(Some(9), "Unknown Artist", "Nine"),
                found(Some(10), "Unknown Artist", "Ten"),
                found(Some(11), "Unknown Artist", "Eleven"),
            ]
        );
        let _ = fs::remove_dir_all(&root);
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
        assert!(!wav_t.album_tagged);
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
        assert_eq!(flac_t.album_artist.as_deref(), Some("Flac Band"));
        assert_eq!(flac_t.track.album.as_deref(), Some("Flac Album"));
        assert!(flac_t.album_tagged);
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

    fn push_ogg_packet(ogg: &mut Vec<u8>, granule: u64, packet: &[u8]) {
        let mut sizes: Vec<u8> = vec![255; packet.len() / 255];
        sizes.push((packet.len() % 255) as u8);
        let mut body = packet;
        for segs in sizes.chunks(255) {
            let length = segs.iter().map(|&seg| usize::from(seg)).sum();
            ogg.extend_from_slice(b"OggS\0\0");
            ogg.extend_from_slice(&granule.to_le_bytes());
            ogg.extend_from_slice(&[0; 12]);
            ogg.push(segs.len() as u8);
            ogg.extend_from_slice(segs);
            ogg.extend_from_slice(&body[..length]);
            body = &body[length..];
        }
    }

    #[test]
    fn reads_ogg_tags_and_covers_that_span_many_pages() {
        let root = temp_dir("ogg");
        fs::create_dir_all(&root).unwrap();
        let cover: Vec<u8> = (0..1_200_000_u32).map(|n| (n * 7) as u8).collect();
        let mut block = 3_u32.to_be_bytes().to_vec();
        block.extend_from_slice(&[0; 24]);
        block.extend_from_slice(&(cover.len() as u32).to_be_bytes());
        block.extend_from_slice(&cover);
        let picture = gstreamer::glib::base64_encode(&block);
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&0_u32.to_le_bytes());
        let comments = [
            format!("METADATA_BLOCK_PICTURE={picture}"),
            "TITLE=Opus Track".into(),
            "ARTIST=Opus Artist".into(),
        ];
        tags.extend_from_slice(&(comments.len() as u32).to_le_bytes());
        for comment in comments {
            tags.extend_from_slice(&(comment.len() as u32).to_le_bytes());
            tags.extend_from_slice(comment.as_bytes());
        }
        let mut ogg = Vec::new();
        push_ogg_packet(&mut ogg, 0, b"OpusHead\x01\x02\0\0\x80\xBB\0\0\0\0\0");
        push_ogg_packet(&mut ogg, 0, &tags);
        push_ogg_packet(&mut ogg, 48_000 * 3, &[1; 300]);
        let path = root.join("track.opus");
        fs::write(&path, ogg).unwrap();

        let meta = read_audio_meta(&path);
        assert_eq!(meta.title.as_deref(), Some("Opus Track"));
        assert_eq!(meta.artist.as_deref(), Some("Opus Artist"));
        assert_eq!(meta.duration, Some(3.0));
        assert!(meta.has_picture);
        assert!(read_embedded_cover(&path) == Some(cover));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn old_id3_pictures_do_not_hide_the_folder_cover() {
        let root = temp_dir("id3v22");
        fs::create_dir_all(&root).unwrap();
        let mut frames = b"TT2\0\0\x04\0Old".to_vec();
        frames.extend_from_slice(b"PIC\0\0\x08\0JPG\x03\0\xFF\xD8");
        let mut mp3 = b"ID3\x02\0\0\0\0\0".to_vec();
        mp3.push(frames.len() as u8);
        mp3.extend_from_slice(&frames);
        let path = root.join("old.mp3");
        fs::write(&path, mp3).unwrap();
        let meta = read_audio_meta(&path);
        assert_eq!(meta.title.as_deref(), Some("Old"));
        assert!(!meta.has_picture);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_unsynchronised_id3_tags() {
        let root = temp_dir("id3-unsync");
        let cover = b"\xFF\xD8\xFF\xE0picture\xFF\x00end".to_vec();
        let mut picture = b"\0image/jpeg\0\x03\0".to_vec();
        picture.extend_from_slice(&cover);
        let title = b"\x01\xFF\xFEH\0i\0".to_vec();
        let stuffed = |data: &[u8]| {
            let mut out = Vec::new();
            for (at, &byte) in data.iter().enumerate() {
                out.push(byte);
                let next = data.get(at + 1).copied().unwrap_or(0);
                if byte == 0xFF && (next == 0 || next >= 0xE0) {
                    out.push(0);
                }
            }
            out
        };
        // (version, header flags, frame flags)
        for (version, flags, frame_flags) in [(3, 0x80, 0), (4, 0x80, 3), (4, 0, 2), (3, 0, 0)] {
            let mut frames = Vec::new();
            for (id, payload) in [(b"TIT2", &title), (b"APIC", &picture)] {
                let mut body = if version == 4 {
                    stuffed(payload)
                } else {
                    payload.clone()
                };
                if frame_flags & 1 != 0 {
                    body.splice(0..0, [0, 0, 0, payload.len() as u8]);
                }
                frames.extend_from_slice(id);
                frames.extend_from_slice(&[0, 0, 0, body.len() as u8, 0, frame_flags]);
                frames.extend_from_slice(&body);
            }
            if version == 3 && flags == 0x80 {
                frames = stuffed(&frames);
            }
            let mut mp3 = vec![b'I', b'D', b'3', version, 0, flags, 0, 0, 0];
            mp3.push(frames.len() as u8);
            mp3.extend_from_slice(&frames);
            let path = root.join("song.mp3");
            fs::write(&path, mp3).unwrap();
            assert_eq!(read_audio_meta(&path).title.as_deref(), Some("Hi"));
            assert_eq!(read_embedded_cover(&path), Some(cover.clone()));
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mp4_parser_ignores_malformed_extended_sizes_without_panicking() {
        let root = temp_dir("mp4-malformed");
        let _ = fs::create_dir_all(&root);

        // size == 1 (extended) with ext = 12 (< 16 header bytes) on a moov box
        let mut short_ext = Vec::new();
        short_ext.extend_from_slice(&1_u32.to_be_bytes());
        short_ext.extend_from_slice(b"moov");
        short_ext.extend_from_slice(&12_u64.to_be_bytes());
        let short_path = root.join("short.m4a");
        fs::write(&short_path, &short_ext).unwrap();
        let _ = read_audio_meta(&short_path);

        // size == 1 (extended) with ext = u64::MAX after an 8-byte ftyp box
        let mut huge_ext = Vec::new();
        huge_ext.extend_from_slice(&8_u32.to_be_bytes());
        huge_ext.extend_from_slice(b"ftyp");
        huge_ext.extend_from_slice(&1_u32.to_be_bytes());
        huge_ext.extend_from_slice(b"moov");
        huge_ext.extend_from_slice(&u64::MAX.to_be_bytes());
        let huge_path = root.join("huge.m4a");
        fs::write(&huge_path, &huge_ext).unwrap();
        let _ = read_audio_meta(&huge_path);

        let _ = fs::remove_dir_all(&root);
    }
}
