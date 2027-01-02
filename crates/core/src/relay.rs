use crate::submit::Failure;
use soundscape_protocol::Locked;
use std::collections::{HashMap, HashSet};
#[cfg(not(target_os = "windows"))]
use std::io::Read;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::timeout;
use url::Url;

const LONGEST_HEAD: usize = 16 * 1024;
const SONG_LIMIT: Duration = Duration::from_secs(50);
const PREPARE: &str = "bytes=0-0";
const HEALTH_LIMIT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Song,
    Server,
}

type LastTrouble = Arc<Mutex<Option<Trouble>>>;
type Transcoding = Arc<Mutex<HashMap<String, String>>>;
type FullSongs = Arc<Mutex<HashSet<String>>>;

// Local loopback proxy that attaches auth headers when streaming audio to GStreamer,
// keeping the server token out of playbin URIs. Each run uses a random per-process secret.
#[derive(Clone, Debug)]
pub struct Relay {
    inner: Arc<RelayInner>,
}

#[derive(Debug)]
struct RelayInner {
    port: u16,
    secret: String,
    stop: watch::Sender<bool>,
    quality: AtomicU8,
    trouble: LastTrouble,
    transcoding: Transcoding,
    full: FullSongs,
}

impl Drop for RelayInner {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
    }
}

#[cfg(not(target_os = "windows"))]
fn new_secret() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(&mut bytes))
        .map_err(|error| error.to_string())?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(target_os = "windows")]
fn new_secret() -> Result<String, String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    let mut bytes = [0u8; 16];
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        return Err(format!("BCryptGenRandom failed: {status}"));
    }
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex_value(*bytes.get(i + 1)?)?;
            let lo = hex_value(*bytes.get(i + 2)?)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn clean_id(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.contains('/') {
        return None;
    }
    let id = percent_decode(raw)?;
    if id.is_empty() || id.contains('/') || id.contains('\\') || id == "." || id == ".." {
        return None;
    }
    Some(id)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Asked {
    pub kind: String,
    pub id: String,
    pub quality: u8,
    pub live: bool,
    pub range: Option<String>,
}

// 0 means original quality; 160 and 128 are kbps transcode caps.
pub const SOUND_QUALITIES: [u8; 3] = [0, 160, 128];

pub fn known_quality(quality: u8) -> u8 {
    if SOUND_QUALITIES.contains(&quality) {
        quality
    } else {
        0
    }
}

pub fn is_live(url: &Url) -> bool {
    url.query_pairs().any(|(name, _)| name == "live")
}

pub fn settled(mut url: Url) -> Url {
    if is_live(&url) {
        let quality = url
            .query_pairs()
            .find(|(name, _)| name == "bitrate")
            .and_then(|(_, value)| value.parse().ok())
            .unwrap_or(0);
        url.set_query(None);
        ask_quality(&mut url, quality);
    }
    url
}

pub fn ask_quality(url: &mut Url, quality: u8) {
    if quality != 0 {
        url.query_pairs_mut()
            .append_pair("bitrate", &quality.to_string());
    }
}

pub fn parse_head(head: &str, secret: &str) -> Option<Asked> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    if first.next()? != "GET" {
        return None;
    }
    let path = first.next()?;
    let mut parts = path.trim_start_matches('/').splitn(4, '/');
    if parts.next()? != "s" || parts.next()? != secret {
        return None;
    }
    let kind = parts.next()?;
    if !matches!(kind, "full-song" | "listen" | "navidrome-cover" | "cover") {
        return None;
    }
    let (id, query) = {
        let last = parts.next()?;
        last.split_once('?').unwrap_or((last, ""))
    };
    let id = clean_id(id)?;
    let mut quality = 0;
    let mut live = false;
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match name.as_ref() {
            "bitrate" => quality = known_quality(value.parse().unwrap_or(0)),
            "live" => live = value == "1",
            _ => {}
        }
    }
    let range = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("range")
            .then(|| value.trim().to_string())
    });
    Some(Asked {
        kind: kind.to_string(),
        id,
        quality,
        live,
        range,
    })
}

fn upstream_target(server: &Url, asked: &Asked) -> Option<Url> {
    let mut target = server.join("/").ok()?;
    {
        let mut segments = target.path_segments_mut().ok()?;
        segments.clear().push("api");
        match asked.kind.as_str() {
            "full-song" | "listen" | "cover" => {
                segments.push(&asked.kind);
            }
            "navidrome-cover" => {
                segments.push("navidrome").push("cover");
            }
            _ => return None,
        }
        segments.push(&asked.id);
    }
    ask_quality(&mut target, asked.quality);
    if asked.live {
        target.query_pairs_mut().append_pair("live", "1");
    }
    Some(target)
}

pub fn cover_route(server: &Url, art: &str) -> Option<(&'static str, String)> {
    let url = if art.starts_with('/') {
        server.join(art).ok()?
    } else {
        Url::parse(art).ok()?
    };
    if url.origin() != server.origin() {
        return None;
    }
    let segments: Vec<&str> = url.path_segments()?.collect();
    let (kind, raw_id) = match segments.as_slice() {
        ["api", "navidrome", "cover", raw_id] => ("navidrome-cover", *raw_id),
        ["api", "cover", raw_id] => ("cover", *raw_id),
        _ => return None,
    };
    Some((kind, clean_id(raw_id)?))
}

pub fn content_range(value: &str) -> Option<(u64, u64, u64)> {
    let rest = value.trim().strip_prefix("bytes ")?;
    let (span, total) = rest.split_once('/')?;
    let (start, end) = span.split_once('-')?;
    let start: u64 = start.parse().ok()?;
    let end: u64 = end.parse().ok()?;
    let total: u64 = total.parse().ok()?;
    (start <= end).then_some((start, end, total))
}

pub fn response_head(status: u16, kind: &str, range: Option<&str>, length: Option<u64>) -> String {
    let reason = match status {
        200 => "OK",
        206 => "Partial Content",
        416 => "Range Not Satisfiable",
        404 => "Not Found",
        _ => "Bad Gateway",
    };
    let mut head =
        format!("HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nConnection: close\r\n");
    let length = range
        .and_then(content_range)
        .and_then(|(start, end, _)| end.checked_sub(start)?.checked_add(1))
        .or(length);
    if let Some(range) = range {
        head.push_str(&format!("Content-Range: {range}\r\n"));
    }
    if let Some(length) = length {
        head.push_str(&format!(
            "Accept-Ranges: bytes\r\nContent-Length: {length}\r\n"
        ));
    }
    head.push_str("\r\n");
    head
}

async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut reader = BufReader::new(stream.take(LONGEST_HEAD as u64 + 1));
    let mut head = String::new();
    loop {
        let mut line = String::new();
        let read = timeout(Duration::from_secs(10), reader.read_line(&mut line))
            .await
            .ok()?
            .ok()?;
        if read == 0 {
            return None;
        }
        head.push_str(&line);
        if head.len() > LONGEST_HEAD {
            return None;
        }
        if line == "\r\n" || line == "\n" {
            return Some(head.replace("\r\n", "\n").replace('\n', "\r\n"));
        }
    }
}

fn audio_response_head(
    status: u16,
    kind: &str,
    range: Option<&str>,
    content_length: Option<u64>,
    whole: bool,
) -> String {
    let range = range.filter(|_| status == 206);
    match range.and_then(content_range) {
        Some((0, end, total)) if whole && end + 1 == total => {
            response_head(200, kind, None, Some(total))
        }
        _ => response_head(status, kind, range, content_length),
    }
}

async fn fail(stream: &mut TcpStream, status: u16) {
    let _ = stream
        .write_all(response_head(status, "text/plain", None, Some(0)).as_bytes())
        .await;
}

async fn find_trouble(server: &Url, token: &str) -> Trouble {
    let Ok(address) = crate::server::address(server, "/health") else {
        return Trouble::Server;
    };
    let request = crate::server::client().get(address);
    match crate::server::answer_with_timeout(request, token, HEALTH_LIMIT).await {
        Err(Failure::Offline) => Trouble::Server,
        _ => Trouble::Song,
    }
}

async fn serve(
    mut stream: TcpStream,
    server: Url,
    token: String,
    secret: String,
    trouble: LastTrouble,
    transcoding: Transcoding,
    full: FullSongs,
) {
    let Some(asked) = read_head(&mut stream)
        .await
        .as_deref()
        .and_then(|head| parse_head(head, &secret))
    else {
        fail(&mut stream, 404).await;
        return;
    };
    let Some(target) = upstream_target(&server, &asked) else {
        fail(&mut stream, 502).await;
        return;
    };
    let is_cover = matches!(asked.kind.as_str(), "navidrome-cover" | "cover");
    let whole = asked.range.is_none();
    let request = crate::server::client()
        .get(target)
        .header("authorization", format!("Token {token}"));
    let request = if is_cover {
        request.timeout(Duration::from_secs(15))
    } else {
        request.header("range", asked.range.as_deref().unwrap_or("bytes=0-"))
    };
    let answer = timeout(SONG_LIMIT, request.send()).await;
    let too_slow = answer.is_err();
    let upstream = answer
        .ok()
        .and_then(Result::ok)
        .filter(|answer| !answer.status().is_server_error());
    if !is_cover {
        let found = match upstream {
            Some(_) => None,
            None => Some(find_trouble(&server, &token).await),
        };
        *trouble.locked() = found.filter(|found| !too_slow || *found == Trouble::Server);
    }
    let Some(mut upstream) = upstream else {
        fail(&mut stream, 502).await;
        return;
    };
    let status = upstream.status().as_u16();
    if is_cover {
        if status != 200 {
            fail(&mut stream, 404).await;
            return;
        }
    } else if status != 200 && status != 206 {
        fail(&mut stream, if status == 416 { 416 } else { 404 }).await;
        return;
    }
    if asked.kind == "listen" {
        // The server redirects to the whole song when the library has it, otherwise to a preview.
        if upstream.url().path().starts_with("/api/full-song/") {
            full.locked().insert(asked.id.clone());
        } else {
            full.locked().remove(&asked.id);
        }
    }
    let header = |name: &str| {
        upstream
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    };
    if !is_cover && asked.range.as_deref() != Some(PREPARE) {
        let mut known = transcoding.locked();
        match header("x-soundscape-transcoding") {
            Some(text) => known.insert(asked.id, text),
            None => known.remove(&asked.id),
        };
    }
    let kind = header("content-type").unwrap_or_else(|| "application/octet-stream".into());
    let head = if is_cover {
        response_head(200, &kind, None, upstream.content_length())
    } else {
        let range = header("content-range");
        audio_response_head(
            status,
            &kind,
            range.as_deref(),
            upstream.content_length(),
            whole,
        )
    };
    if stream.write_all(head.as_bytes()).await.is_err() {
        return;
    }
    loop {
        match upstream.chunk().await {
            Ok(Some(chunk)) => {
                if stream.write_all(&chunk).await.is_err() {
                    return;
                }
            }
            Ok(None) => return,
            Err(_) => {
                if !is_cover {
                    let found = find_trouble(&server, &token).await;
                    *trouble.locked() = Some(found);
                }
                return;
            }
        }
    }
}

const ACCEPT_RETRY: std::time::Duration = std::time::Duration::from_millis(100);

impl Relay {
    pub fn start(server: Url, token: String) -> Result<Relay, String> {
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let secret = new_secret()?;
        let expected = secret.clone();
        let (stop, mut stopped) = watch::channel(false);
        let trouble = LastTrouble::default();
        let last_trouble = trouble.clone();
        let transcoding = Transcoding::default();
        let known_transcoding = transcoding.clone();
        let full = FullSongs::default();
        let known_full = full.clone();
        let _guard = crate::host::async_runtime::runtime().enter();
        let listener = TcpListener::from_std(listener).map_err(|error| error.to_string())?;
        crate::host::async_runtime::spawn(async move {
            loop {
                if *stopped.borrow() {
                    break;
                }
                tokio::select! {
                    biased;
                    changed = stopped.changed() => {
                        if changed.is_err() || *stopped.borrow() {
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else {
                            tokio::time::sleep(ACCEPT_RETRY).await;
                            continue;
                        };
                        let server = server.clone();
                        let token = token.clone();
                        let secret = expected.clone();
                        let trouble = last_trouble.clone();
                        let transcoding = known_transcoding.clone();
                        let full = known_full.clone();
                        tokio::spawn(async move {
                            serve(stream, server, token, secret, trouble, transcoding, full).await;
                        });
                    }
                }
            }
        });
        Ok(Relay {
            inner: Arc::new(RelayInner {
                port,
                secret,
                stop,
                quality: AtomicU8::new(0),
                trouble,
                transcoding,
                full,
            }),
        })
    }

    pub fn address(&self, kind: &str, id: &str) -> Option<Url> {
        let mut url = Url::parse(&format!("http://127.0.0.1:{}/", self.inner.port)).ok()?;
        url.path_segments_mut()
            .ok()?
            .clear()
            .push("s")
            .push(&self.inner.secret)
            .push(kind)
            .push(id);
        Some(url)
    }

    pub fn trouble(&self) -> Option<Trouble> {
        *self.inner.trouble.locked()
    }

    pub fn transcoding(&self, id: &str) -> Option<String> {
        self.inner.transcoding.locked().get(id).cloned()
    }

    pub fn is_full(&self, track_id: &str) -> bool {
        self.inner.full.locked().contains(track_id)
    }

    pub fn set_quality(&self, quality: u8) {
        self.inner
            .quality
            .store(known_quality(quality), Ordering::Relaxed);
    }

    pub fn song_address(&self, kind: &str, id: &str) -> Option<Url> {
        let mut url = self.address(kind, id)?;
        let quality = self.inner.quality.load(Ordering::Relaxed);
        if quality != 0 {
            ask_quality(&mut url, quality);
            url.query_pairs_mut().append_pair("live", "1");
        }
        Some(url)
    }

    pub fn prepare(&self, song: Url) {
        if song.query().is_none() {
            return;
        }
        crate::host::async_runtime::spawn(async move {
            let _ = crate::server::client()
                .get(song)
                .header("range", PREPARE)
                .send()
                .await;
        });
    }

    pub fn cover_url(&self, server: &Url, art: &str) -> Option<String> {
        let (kind, id) = cover_route(server, art)?;
        self.address(kind, &id).map(String::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_player_asks_for() {
        let head =
            "GET /s/k3y/full-song/nd-1 HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=100-\r\n\r\n";
        assert_eq!(
            parse_head(head, "k3y"),
            Some(Asked {
                kind: "full-song".into(),
                id: "nd-1".into(),
                quality: 0,
                live: false,
                range: Some("bytes=100-".into()),
            })
        );
        let smaller = parse_head(
            "GET /s/k3y/full-song/nd-1?bitrate=160&live=1 HTTP/1.1\r\n\r\n",
            "k3y",
        )
        .unwrap();
        assert_eq!(
            (smaller.id.as_str(), smaller.quality, smaller.live),
            ("nd-1", 160, true)
        );
        let server = Url::parse("https://music.example/").unwrap();
        assert_eq!(
            upstream_target(&server, &smaller).unwrap().as_str(),
            "https://music.example/api/full-song/nd-1?bitrate=160&live=1"
        );
        assert_eq!(
            parse_head("GET /s/k3y/listen/band-song HTTP/1.1\r\n\r\n", "k3y")
                .map(|asked| asked.range),
            Some(None)
        );
        assert_eq!(
            parse_head("GET /s/full-song/nd-1 HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
        assert_eq!(
            parse_head("GET /s/wrong/full-song/nd-1 HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
        assert_eq!(
            parse_head("GET /s/k3y/admin/x HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
        assert_eq!(
            parse_head("POST /s/k3y/full-song/x HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
        assert_eq!(
            parse_head("GET /s/k3y/full-song/a/b HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
        assert_eq!(parse_head("GET /other HTTP/1.1\r\n\r\n", "k3y"), None);
        assert_eq!(new_secret().unwrap().len(), 32);
        assert_ne!(new_secret().unwrap(), new_secret().unwrap());
    }

    #[test]
    fn decodes_song_ids_once_and_rejects_separators() {
        let server = Url::parse("https://music.example/").unwrap();
        let relay = Relay::start(server.clone(), "t".into()).unwrap();
        let address = relay.address("listen", "band-a b%20c#1?x").unwrap();
        let head = format!("GET {} HTTP/1.1\r\n\r\n", address.path());
        let asked = parse_head(&head, &relay.inner.secret).unwrap();
        assert_eq!(asked.id, "band-a b%20c#1?x");
        let mut target = server.join("/").unwrap();
        target
            .path_segments_mut()
            .unwrap()
            .clear()
            .push("api")
            .push(&asked.kind)
            .push(&asked.id);
        assert_eq!(
            target.as_str(),
            "https://music.example/api/listen/band-a%20b%2520c%231%3Fx"
        );
        assert_eq!(
            parse_head("GET /s/k3y/full-song/a%2Fb HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
        assert_eq!(
            parse_head("GET /s/k3y/full-song/a%5Cb HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
        assert_eq!(
            parse_head("GET /s/k3y/full-song/%2e%2e HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
        assert_eq!(
            parse_head("GET /s/k3y/full-song/%ZZ HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
    }

    #[test]
    fn tells_the_player_how_long_the_song_is() {
        assert_eq!(
            content_range("bytes 0-482732/482733"),
            Some((0, 482_732, 482_733))
        );
        assert_eq!(content_range("bytes */100"), None);
        assert_eq!(content_range("bytes 200-100/1000"), None);
        let head = response_head(206, "audio/mpeg", Some("bytes 100-199/1000"), None);
        assert!(head.starts_with("HTTP/1.1 206 Partial Content\r\n"));
        assert!(head.contains("Content-Length: 100\r\n"));
        assert!(head.contains("Content-Range: bytes 100-199/1000\r\n"));
        assert!(head.contains("Accept-Ranges: bytes\r\n"));
        let bad = response_head(206, "audio/mpeg", Some("bytes 200-100/1000"), None);
        assert!(!bad.contains("Content-Length"));
        let plain = response_head(200, "audio/mpeg", None, Some(5000));
        assert!(plain.contains("Content-Length: 5000\r\n"));
        assert!(!plain.contains("Content-Range"));
        assert!(!response_head(200, "audio/mpeg", None, None).contains("Content-Length"));
    }

    #[test]
    fn proxies_same_server_cover_art() {
        let server = Url::parse("https://music.example/").unwrap();
        let relay = Relay::start(server.clone(), "t".into()).unwrap();

        let nav = relay
            .cover_url(&server, "https://music.example/api/navidrome/cover/al-1")
            .unwrap();
        assert!(nav.starts_with("http://127.0.0.1:"));
        let nav_url = Url::parse(&nav).unwrap();
        let nav_asked = parse_head(
            &format!("GET {} HTTP/1.1\r\n\r\n", nav_url.path()),
            &relay.inner.secret,
        )
        .unwrap();
        assert_eq!(nav_asked.kind, "navidrome-cover");
        assert_eq!(nav_asked.id, "al-1");
        assert_eq!(
            upstream_target(&server, &nav_asked).unwrap().as_str(),
            "https://music.example/api/navidrome/cover/al-1"
        );

        let sized = relay
            .cover_url(&server, "/api/navidrome/cover/al-2?size=300")
            .unwrap();
        assert!(sized.ends_with("/navidrome-cover/al-2"));

        let track_cover = relay
            .cover_url(
                &server,
                "https://music.example/api/cover/sleep%20-%20dopesmoker",
            )
            .unwrap();
        let track_asked = parse_head(
            &format!(
                "GET {} HTTP/1.1\r\n\r\n",
                Url::parse(&track_cover).unwrap().path()
            ),
            &relay.inner.secret,
        )
        .unwrap();
        assert_eq!(track_asked.kind, "cover");
        assert_eq!(track_asked.id, "sleep - dopesmoker");
        assert_eq!(
            upstream_target(&server, &track_asked).unwrap().as_str(),
            "https://music.example/api/cover/sleep%20-%20dopesmoker"
        );

        assert_eq!(
            relay.cover_url(
                &server,
                "https://cdn-images.dzcdn.net/images/cover/abc/300x300.jpg"
            ),
            None
        );
        assert_eq!(
            relay.cover_url(&server, "https://other.example/api/navidrome/cover/al-1"),
            None
        );
        assert_eq!(
            relay.cover_url(&server, "https://music.example/api/songs/1"),
            None
        );
        assert_eq!(
            parse_head("GET /s/k3y/navidrome-cover/%2e%2e HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
        assert_eq!(
            parse_head("GET /s/k3y/cover/a%2Fb HTTP/1.1\r\n\r\n", "k3y"),
            None
        );
    }

    #[test]
    fn rewrites_only_full_range_206_and_closes_listener_on_drop() {
        let partial = audio_response_head(
            206,
            "audio/mpeg",
            Some("bytes 0-65535/5000000"),
            Some(65536),
            true,
        );
        assert!(partial.starts_with("HTTP/1.1 206 Partial Content\r\n"));
        assert!(partial.contains("Content-Range: bytes 0-65535/5000000\r\n"));
        assert!(partial.contains("Content-Length: 65536\r\n"));

        let whole = audio_response_head(
            206,
            "audio/mpeg",
            Some("bytes 0-4999999/5000000"),
            Some(5000000),
            true,
        );
        assert!(whole.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(!whole.contains("Content-Range:"));
        assert!(whole.contains("Content-Length: 5000000\r\n"));

        let server = Url::parse("https://music.example").unwrap();
        let relay = Relay::start(server, "tok".into()).unwrap();
        let port = relay.inner.port;
        drop(relay);
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut closed = false;
        while std::time::Instant::now() < deadline {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
                closed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(closed, "relay listener should close promptly after drop");
    }
}
