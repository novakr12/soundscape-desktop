use super::{MAX_COVER_BYTES, MAX_TAG_BYTES, OGG_TAIL_BYTES};
use std::borrow::Cow;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const MOST_OGG_PACKETS: usize = 16;

#[derive(Default)]
pub(super) struct AudioMeta {
    pub(super) title: Option<String>,
    pub(super) artist: Option<String>,
    pub(super) album_artist: Option<String>,
    pub(super) album: Option<String>,
    pub(super) disc_number: Option<u32>,
    pub(super) track_number: Option<u32>,
    pub(super) duration: Option<f64>,
    pub(super) has_picture: bool,
}

pub(super) fn read_audio_meta(path: &Path) -> AudioMeta {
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
        parse_ogg(&mut file, &mut meta, false);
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

pub(super) fn read_embedded_cover(path: &Path) -> Option<Vec<u8>> {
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
    if head.starts_with(b"OggS") {
        return parse_ogg(&mut file, &mut meta, true);
    }
    None
}

pub(super) fn parse_track_or_disc_num(raw: &str) -> Option<u32> {
    let head = raw.split('/').next()?.trim();
    head.parse::<u32>().ok().filter(|&n| n > 0)
}

fn parse_vorbis_comment(data: &[u8], meta: &mut AudioMeta) -> Option<Vec<u8>> {
    let mut picture = None;
    if data.len() < 4 {
        return None;
    }
    let vendor_len = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let mut off = 4 + vendor_len;
    if off + 4 > data.len() {
        return None;
    }
    let count =
        u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize;
    off += 4;
    for _ in 0..count {
        if off + 4 > data.len() {
            break;
        }
        let len =
            u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize;
        off += 4;
        if off + len > data.len() {
            break;
        }
        if let Ok(text) = std::str::from_utf8(&data[off..off + len])
            && let Some((key, val)) = text.split_once('=')
        {
            let val = val.trim();
            if !val.is_empty() {
                if key.eq_ignore_ascii_case("TITLE") && meta.title.is_none() {
                    meta.title = Some(val.to_string());
                } else if key.eq_ignore_ascii_case("ARTIST") && meta.artist.is_none() {
                    meta.artist = Some(val.to_string());
                } else if key.eq_ignore_ascii_case("ALBUMARTIST") && meta.album_artist.is_none() {
                    meta.album_artist = Some(val.to_string());
                } else if key.eq_ignore_ascii_case("ALBUM") && meta.album.is_none() {
                    meta.album = Some(val.to_string());
                } else if key.eq_ignore_ascii_case("TRACKNUMBER") && meta.track_number.is_none() {
                    meta.track_number = parse_track_or_disc_num(val);
                } else if key.eq_ignore_ascii_case("DISCNUMBER") && meta.disc_number.is_none() {
                    meta.disc_number = parse_track_or_disc_num(val);
                } else if key.eq_ignore_ascii_case("METADATA_BLOCK_PICTURE")
                    && picture.is_none()
                    && !val.contains('\0')
                {
                    picture = extract_flac_picture(&gstreamer::glib::base64_decode(val));
                }
            }
        }
        off += len;
    }
    picture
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
                if file.read_exact(&mut buf).is_ok()
                    && let Some(pic) = extract_flac_picture(&buf)
                {
                    return Some(pic);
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

// Taggers insert a zero after every 0xFF so that players don't mistake tags for sound.
fn undo_unsynchronisation(data: &[u8]) -> Cow<'_, [u8]> {
    // Such a pair can't be in unsynchronised data, so the flag is wrong.
    if data
        .windows(2)
        .any(|pair| pair[0] == 0xFF && pair[1] >= 0xE0)
    {
        return Cow::Borrowed(data);
    }
    let mut after_ff = false;
    let kept = data.iter().copied().filter(|&byte| {
        let inserted = after_ff && byte == 0;
        after_ff = byte == 0xFF;
        !inserted
    });
    Cow::Owned(kept.collect())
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
    let unsynchronised = (flags & 0x80) != 0;
    if unsynchronised && version != 4 {
        data = undo_unsynchronisation(&data).into_owned();
    }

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
        let frame_flags = if version == 4 { data[off + 9] } else { 0 };
        let size = if version == 4 {
            synchsafe_u32(raw_size)
        } else {
            u32::from_be_bytes(raw_size) as usize
        };
        off += 10;
        if size == 0 || off + size > data.len() {
            break;
        }
        let mut payload = Cow::Borrowed(&data[off..off + size]);
        if (frame_flags & 0x01) != 0 {
            payload = Cow::Borrowed(data.get(off + 4..off + size).unwrap_or(&[]));
        }
        if version == 4 && (unsynchronised || (frame_flags & 0x02) != 0) {
            payload = undo_unsynchronisation(&payload).into_owned().into();
        }
        let payload = payload.as_ref();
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
            if want_picture && let Some(pic) = extract_id3_apic(payload) {
                return Some(pic);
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

fn parse_ogg(file: &mut File, meta: &mut AudioMeta, want_picture: bool) -> Option<Vec<u8>> {
    let mut sample_rate: u32 = 0;
    let mut packet = Vec::new();
    let mut packets = 0;
    let mut reader = BufReader::new(&mut *file);
    'pages: while packets < MOST_OGG_PACKETS {
        let mut header = [0_u8; 27];
        if reader.read_exact(&mut header).is_err() || !header.starts_with(b"OggS") {
            break;
        }
        let mut segs = vec![0_u8; usize::from(header[26])];
        if reader.read_exact(&mut segs).is_err() {
            break;
        }
        for seg in segs {
            let start = packet.len();
            packet.resize(start + usize::from(seg), 0);
            if packet.len() > MAX_TAG_BYTES || reader.read_exact(&mut packet[start..]).is_err() {
                break 'pages;
            }
            if seg < 255 {
                let mut comments = None;
                if packet.starts_with(b"\x01vorbis") && packet.len() >= 16 {
                    sample_rate =
                        u32::from_le_bytes([packet[12], packet[13], packet[14], packet[15]]);
                } else if packet.starts_with(b"OpusHead") && packet.len() >= 16 {
                    sample_rate = 48_000;
                } else if packet.starts_with(b"\x03vorbis") {
                    comments = Some(7);
                } else if packet.starts_with(b"OpusTags") {
                    comments = Some(8);
                }
                if let Some(from) = comments {
                    let picture = parse_vorbis_comment(&packet[from..], meta);
                    if want_picture {
                        return picture;
                    }
                    meta.has_picture = picture.is_some();
                    break 'pages;
                }
                packet.clear();
                packets += 1;
            }
        }
    }

    if sample_rate > 0
        && let Ok(file_len) = file.seek(SeekFrom::End(0))
    {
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
    None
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
        let header_len = payload_start - off;
        let Some(end) = off.checked_add(size) else {
            break;
        };
        if size < header_len || end > file_len {
            break;
        }
        if &box_type == b"moov" {
            let cap = if want_picture {
                MAX_COVER_BYTES
            } else {
                MAX_TAG_BYTES
            };
            let Ok(payload_len) = usize::try_from(end - payload_start) else {
                return None;
            };
            if payload_len <= cap {
                let mut buf = vec![0_u8; payload_len];
                file.seek(SeekFrom::Start(payload_start)).ok()?;
                file.read_exact(&mut buf).ok()?;
                return parse_mp4_moov(&buf, meta, want_picture);
            }
            return None;
        }
        off = end;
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
                        if &mkind == b"ilst"
                            && let Some(pic) = parse_mp4_ilst(mpayload, meta, want_picture)
                        {
                            return Some(pic);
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
