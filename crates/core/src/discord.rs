use crate::AppState;
use crate::host::{AppHandle, Manager};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(unix)]
use tokio::net::UnixStream;
use tokio::time::{sleep, timeout};

const EVERY: Duration = Duration::from_secs(3);
const RETRY_AFTER: Duration = Duration::from_secs(10);
const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const LONGEST_TEXT: usize = 128;

fn debug_enabled() -> bool {
    std::env::var("SOUNDSCAPE_DEBUG")
        .ok()
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub fn rpc_pid_for(actual: u32, salt: u32) -> u32 {
    if actual > 2 {
        actual
    } else {
        10_000 + (salt % 90_000)
    }
}

fn rpc_pid() -> u32 {
    static PID: OnceLock<u32> = OnceLock::new();
    *PID.get_or_init(|| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(1);
        rpc_pid_for(std::process::id(), nanos)
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    pub song: Song,
    pub position: Option<f64>,
    pub length: Option<f64>,
    pub art: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub song: Song,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    pub image: String,
    pub album: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Looked {
    pub image: String,
    pub album: Option<String>,
}

const NOT_ALBUMS: [&str; 4] = [
    "Soundscape",
    "30-second preview",
    "Song preview",
    "Unknown album",
];
pub const UNKNOWN_ALBUM: &str = "Unknown album";

pub fn real_album(album: Option<&str>) -> Option<&str> {
    album
        .map(str::trim)
        .filter(|album| !album.is_empty() && !NOT_ALBUMS.contains(album))
}

pub fn album_label(page: Option<&str>, looked: Option<&str>) -> String {
    real_album(page)
        .or_else(|| real_album(looked))
        .unwrap_or(UNKNOWN_ALBUM)
        .to_string()
}

pub const LOGO: &str =
    "https://raw.githubusercontent.com/novakr12/soundscape-desktop/main/icons/icon.png";
const DRIFT_MS: u64 = 2000;

fn is_private_v4(v4: Ipv4Addr) -> bool {
    let [a, b, ..] = v4.octets();
    v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_documentation()
        || (a == 100 && (64..=127).contains(&b))
}

pub fn is_private_host(host: &str) -> bool {
    let host = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".ts.net")
        || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".home")
        || host.ends_with(".home.arpa")
        || host.ends_with(".internal")
        || host.ends_with(".localdomain")
        || (!host.contains('.') && !host.contains(':'))
    {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => is_private_v4(v4),
        Ok(IpAddr::V6(v6)) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || v6.to_ipv4_mapped().is_some_and(is_private_v4)
        }
        Err(_) => false,
    }
}

pub fn public_art(art: Option<&str>, server_host: Option<&str>) -> Option<String> {
    let art = art?;
    let url = url::Url::parse(art).ok()?;
    let host = url.host_str()?;
    (url.scheme() == "https" && Some(host) != server_host && !is_private_host(host))
        .then(|| art.to_string())
}

pub fn usable_cover_link(url: Option<&str>) -> Option<String> {
    public_art(url, None)
}

pub fn timing(now_ms: u64, position: Option<f64>, length: Option<f64>) -> (u64, Option<u64>) {
    let start = now_ms.saturating_sub((position.unwrap_or(0.0).max(0.0) * 1000.0) as u64);
    let end = length
        .filter(|length| *length > 0.0)
        .map(|length| start + (length * 1000.0) as u64);
    (start, end)
}

pub fn timing_for(
    now_ms: u64,
    playing: &Playing,
    previous: Option<&Shown>,
    saw_progress: bool,
) -> (u64, Option<u64>) {
    let missing_or_stuck = match playing.position {
        None => true,
        Some(pos) if pos <= 0.0 => !saw_progress,
        Some(_) => false,
    };
    if missing_or_stuck
        && let Some(prev) = previous
        && prev.song == playing.song
    {
        let end = playing
            .length
            .filter(|length| *length > 0.0)
            .map(|length| prev.start_ms + (length * 1000.0) as u64)
            .or(prev.end_ms);
        return (prev.start_ms, end);
    }
    timing(now_ms, playing.position, playing.length)
}

pub fn needs_update(before: Option<&Shown>, after: Option<&Shown>) -> bool {
    match (before, after) {
        (None, None) => false,
        (Some(before), Some(after)) => {
            before.song != after.song
                || before.image != after.image
                || before.album != after.album
                || before.end_ms.is_some() != after.end_ms.is_some()
                || before.start_ms.abs_diff(after.start_ms) > DRIFT_MS
        }
        _ => true,
    }
}

pub fn valid_app_id(text: &str) -> bool {
    (17..=20).contains(&text.len()) && text.chars().all(|c| c.is_ascii_digit())
}

pub fn pipe_paths() -> Vec<String> {
    (0..10)
        .map(|i| format!(r"\\.\pipe\discord-ipc-{i}"))
        .collect()
}

pub fn socket_paths(runtime: Option<&str>, temp: Option<&str>) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = Vec::new();
    if let Some(runtime) = runtime {
        let runtime = PathBuf::from(runtime);
        bases.push(runtime.join("app/com.discordapp.Discord"));
        bases.push(runtime.join("app/dev.vencord.Vesktop"));
        bases.push(runtime.join("snap.discord"));
        bases.push(runtime.clone());
    }
    bases.push(PathBuf::from(temp.unwrap_or("/tmp")));
    bases
        .iter()
        .flat_map(|base| (0..10).map(move |i| base.join(format!("discord-ipc-{i}"))))
        .collect()
}

pub fn frame(op: u32, body: &Value) -> Vec<u8> {
    let text = body.to_string();
    let mut out = Vec::with_capacity(8 + text.len());
    out.extend_from_slice(&op.to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out
}

fn short(text: &str) -> String {
    let text = text.trim();
    let mut out: String = text.chars().take(LONGEST_TEXT).collect();
    while out.chars().count() < 2 {
        out.push(' ');
    }
    out
}

pub fn activity(shown: Option<&Shown>, pid: u32, nonce: u64) -> Value {
    let activity = shown.map(|shown| {
        let mut timestamps = json!({ "start": shown.start_ms });
        if let Some(end) = shown.end_ms {
            timestamps["end"] = json!(end);
        }
        json!({
            "type": 2,
            "status_display_type": 0,
            "details": short(&shown.song.title),
            "state": short(&format!("by {}", shown.song.artist)),
            "timestamps": timestamps,
            "assets": { "large_image": shown.image, "large_text": short(&shown.album) },
        })
    });
    json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": pid, "activity": activity },
        "nonce": nonce.to_string(),
    })
}

fn current(app: &AppHandle) -> Option<Playing> {
    let state = app.state::<AppState>();
    if let Some(source) = state.mini().filter(|source| source.playing) {
        return Some(Playing {
            song: Song {
                title: source.track.title,
                artist: source.track.artist,
                album: source.track.album,
            },
            position: source.position_ms.map(|ms| ms as f64 / 1000.0),
            length: source.track.length_ms.map(|ms| ms as f64 / 1000.0),
            art: source.art,
        });
    }
    state
        .preview()
        .filter(|preview| preview.playing && !preview.loading)
        .map(|preview| Playing {
            song: Song {
                title: preview.title,
                artist: preview.artist,
                album: preview.album,
            },
            position: Some(preview.position),
            length: preview.length,
            art: preview.cover,
        })
}

#[derive(serde::Deserialize)]
struct CoverLink {
    url: Option<String>,
    #[serde(default)]
    album: Option<String>,
}

#[derive(Clone, Debug)]
struct Cached {
    looked: Looked,
    retry_at: Option<std::time::Instant>,
}

const COVER_RETRY_AFTER: Duration = Duration::from_secs(60);
const MAX_FRAME: usize = 1 << 20;

async fn look_up(
    credentials: Option<(url::Url, String)>,
    playing: &Playing,
    known: &mut HashMap<Song, Cached>,
) -> Looked {
    let now = std::time::Instant::now();
    let mut previous_album = None;
    if let Some(cached) = known.get(&playing.song) {
        match cached.retry_at {
            None => return cached.looked.clone(),
            Some(at) if now < at => return cached.looked.clone(),
            Some(_) => previous_album = cached.looked.album.clone(),
        }
    }
    let server_host = credentials
        .as_ref()
        .and_then(|(server, _)| server.host_str().map(str::to_string));
    let art = public_art(playing.art.as_deref(), server_host.as_deref());
    let page_album = real_album(playing.song.album.as_deref()).map(str::to_string);
    let needs_lookup = art.is_none() || page_album.is_none();
    let mut lookup_ok = !needs_lookup;
    let mut asked: Option<CoverLink> = None;
    if needs_lookup && let Some((server, token)) = credentials {
        let song = &playing.song;
        if let Ok(link) = crate::server::get_json::<CoverLink>(
            &server,
            &token,
            "/api/cover-link",
            &[
                ("artist", song.artist.as_str()),
                ("title", song.title.as_str()),
            ],
        )
        .await
        {
            asked = Some(link);
            lookup_ok = true;
        }
    }
    let (url, album) = asked.map_or((None, None), |link| {
        (usable_cover_link(link.url.as_deref()), link.album)
    });
    let resolved_image = art.or(url);
    let resolved_album = page_album.or(album).or(previous_album);
    let looked = Looked {
        image: resolved_image.clone().unwrap_or_else(|| LOGO.to_string()),
        album: resolved_album.clone(),
    };
    let complete = resolved_image.is_some() && (resolved_album.is_some() || lookup_ok);
    let retry_at = (!complete).then(|| std::time::Instant::now() + COVER_RETRY_AFTER);
    if known.len() > 200 {
        known.clear();
    }
    known.insert(
        playing.song.clone(),
        Cached {
            looked: looked.clone(),
            retry_at,
        },
    );
    looked
}

async fn read_frame<R: tokio::io::AsyncRead + Unpin>(stream: &mut R) -> std::io::Result<String> {
    let mut header = [0u8; 8];
    timeout(Duration::from_secs(5), stream.read_exact(&mut header))
        .await
        .map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::TimedOut, "Discord frame timeout")
        })??;
    let length = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if length > MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Discord frame too large",
        ));
    }
    let mut body = vec![0u8; length];
    timeout(Duration::from_secs(5), stream.read_exact(&mut body))
        .await
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "Discord body timeout"))??;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

#[cfg(unix)]
type Stream = UnixStream;

#[cfg(windows)]
type Stream = tokio::net::windows::named_pipe::NamedPipeClient;

enum Transport {
    Ipc(Stream),
    Ws(crate::discord_ws::WsConnection),
}

impl Transport {
    async fn send_activity(
        &mut self,
        body: &Value,
        wait: Duration,
    ) -> Result<std::io::Result<()>, tokio::time::error::Elapsed> {
        match self {
            Transport::Ipc(stream) => {
                let bytes = frame(FRAME, body);
                timeout(wait, stream.write_all(&bytes)).await
            }
            Transport::Ws(ws) => {
                let text = body.to_string();
                timeout(wait, ws.send_text(&text)).await
            }
        }
    }

    async fn read_reply(&mut self) -> std::io::Result<String> {
        match self {
            Transport::Ipc(stream) => read_frame(stream).await,
            Transport::Ws(ws) => ws.read_text().await,
        }
    }

    async fn close(self) {
        match self {
            Transport::Ipc(_) => {}
            Transport::Ws(ws) => ws.close().await,
        }
    }
}

struct Connection {
    key: String,
    transport: Transport,
    synced: bool,
}

async fn connect_ws(app_id: &str) -> Option<Connection> {
    let dbg = debug_enabled();
    for port in crate::discord_ws::RPC_PORTS {
        match crate::discord_ws::WsConnection::connect(port, app_id).await {
            Ok((ws, reply)) => {
                let key = format!("ws://127.0.0.1:{port}");
                if dbg {
                    eprintln!("discord: connected to {key} as pid {}: {reply}", rpc_pid());
                }
                return Some(Connection {
                    key,
                    transport: Transport::Ws(ws),
                    synced: false,
                });
            }
            Err(err) if dbg => {
                if err.kind() != std::io::ErrorKind::ConnectionRefused {
                    eprintln!("discord: ws://127.0.0.1:{port} failed: {err}");
                }
            }
            Err(_) => {}
        }
    }
    None
}

#[cfg(unix)]
async fn connect_new_paths(
    app_id: &str,
    paths: &[PathBuf],
    existing: &[Connection],
) -> Vec<Connection> {
    let mut seen: HashSet<String> = existing.iter().map(|c| c.key.clone()).collect();
    let mut fresh = Vec::new();
    let dbg = debug_enabled();
    for path in paths {
        if !path.exists() {
            continue;
        }
        let key = std::fs::canonicalize(path)
            .unwrap_or_else(|_| path.clone())
            .to_string_lossy()
            .into_owned();
        if seen.contains(&key) {
            continue;
        }
        let mut stream = match UnixStream::connect(path).await {
            Ok(stream) => stream,
            Err(err) => {
                if dbg {
                    eprintln!("discord: failed connecting to {}: {err}", path.display());
                }
                continue;
            }
        };
        let hello = frame(HANDSHAKE, &json!({ "v": 1, "client_id": app_id }));
        let wrote = timeout(Duration::from_secs(5), stream.write_all(&hello)).await;
        match (wrote, read_frame(&mut stream).await) {
            (Ok(Ok(())), Ok(reply)) => {
                if dbg {
                    eprintln!("discord: connected to {key} as pid {}: {reply}", rpc_pid());
                }
                seen.insert(key.clone());
                fresh.push(Connection {
                    key,
                    transport: Transport::Ipc(stream),
                    synced: false,
                });
            }
            (write_res, read_res) if dbg => {
                eprintln!(
                    "discord: handshake failed on {key} (write={write_res:?}, read={read_res:?})"
                );
            }
            _ => {}
        }
    }
    fresh
}

#[cfg(unix)]
async fn connect_new(app_id: &str, existing: &[Connection]) -> Vec<Connection> {
    if existing
        .iter()
        .any(|c| matches!(c.transport, Transport::Ws(_)))
    {
        return Vec::new();
    }
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok();
    let temp = std::env::var("TMPDIR").ok();
    let paths = socket_paths(runtime.as_deref(), temp.as_deref());
    let mut fresh = connect_new_paths(app_id, &paths, existing).await;
    if existing.is_empty()
        && fresh.is_empty()
        && let Some(ws_conn) = connect_ws(app_id).await
    {
        fresh.push(ws_conn);
    }
    fresh
}

#[cfg(windows)]
async fn connect_new(app_id: &str, existing: &[Connection]) -> Vec<Connection> {
    use tokio::net::windows::named_pipe::ClientOptions;

    if existing
        .iter()
        .any(|c| matches!(c.transport, Transport::Ws(_)))
    {
        return Vec::new();
    }
    let mut seen: HashSet<String> = existing.iter().map(|c| c.key.clone()).collect();
    let mut fresh = Vec::new();
    let dbg = debug_enabled();
    for path in pipe_paths() {
        if seen.contains(&path) {
            continue;
        }
        let Ok(mut stream) = ClientOptions::new().open(&path) else {
            continue;
        };
        let hello = frame(HANDSHAKE, &json!({ "v": 1, "client_id": app_id }));
        let wrote = timeout(Duration::from_secs(5), stream.write_all(&hello)).await;
        match (wrote, read_frame(&mut stream).await) {
            (Ok(Ok(())), Ok(reply)) => {
                if dbg {
                    eprintln!("discord: connected to {path} as pid {}: {reply}", rpc_pid());
                }
                seen.insert(path.clone());
                fresh.push(Connection {
                    key: path,
                    transport: Transport::Ipc(stream),
                    synced: false,
                });
            }
            (write_res, read_res) if dbg => {
                eprintln!(
                    "discord: handshake failed on {path} (write={write_res:?}, read={read_res:?})"
                );
            }
            _ => {}
        }
    }
    if existing.is_empty()
        && fresh.is_empty()
        && let Some(ws_conn) = connect_ws(app_id).await
    {
        fresh.push(ws_conn);
    }
    fresh
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn wanted(app: &AppHandle) -> Option<String> {
    let config = app.state::<AppState>().config();
    config
        .discord_app_id
        .filter(|id| config.discord && valid_app_id(id))
}

pub async fn run(app: AppHandle) {
    run_with(
        || wanted(&app),
        || crate::server::credentials(&app),
        || current(&app),
    )
    .await;
}

async fn clear_and_disconnect(connections: &mut Vec<Connection>, pid: u32, nonce: &mut u64) {
    if connections.is_empty() {
        return;
    }
    if debug_enabled() {
        eprintln!(
            "discord: clearing & disconnecting ({} socket(s))",
            connections.len()
        );
    }
    for mut conn in connections.drain(..) {
        *nonce += 1;
        let clear = activity(None, pid, *nonce);
        let wrote = conn
            .transport
            .send_activity(&clear, Duration::from_secs(2))
            .await;
        if matches!(wrote, Ok(Ok(()))) {
            let _ = conn.transport.read_reply().await;
        }
        conn.transport.close().await;
    }
}

pub async fn run_with<W, C, P>(wanted_fn: W, credentials_fn: C, current_fn: P)
where
    W: Fn() -> Option<String> + Send + Sync,
    C: Fn() -> Option<(url::Url, String)> + Send + Sync,
    P: Fn() -> Option<Playing> + Send + Sync,
{
    let mut active_app_id: Option<String> = None;
    let mut connections: Vec<Connection> = Vec::new();
    let mut shown: Option<Option<Shown>> = None;
    let mut saw_progress = false;
    let mut last_scan: Option<std::time::Instant> = None;
    let mut looked: HashMap<Song, Cached> = HashMap::new();
    let mut nonce = 0u64;
    let pid = rpc_pid();
    let dbg = debug_enabled();
    loop {
        let Some(app_id) = wanted_fn() else {
            clear_and_disconnect(&mut connections, pid, &mut nonce).await;
            active_app_id = None;
            shown = None;
            saw_progress = false;
            last_scan = None;
            if !looked.is_empty() {
                looked.clear();
                looked.shrink_to_fit();
            }
            sleep(EVERY).await;
            continue;
        };
        if active_app_id.as_deref() != Some(app_id.as_str()) {
            active_app_id = Some(app_id.clone());
            clear_and_disconnect(&mut connections, pid, &mut nonce).await;
            shown = None;
            saw_progress = false;
            last_scan = None;
        }
        let Some(playing) = current_fn() else {
            clear_and_disconnect(&mut connections, pid, &mut nonce).await;
            shown = None;
            saw_progress = false;
            last_scan = None;
            sleep(EVERY).await;
            continue;
        };
        if connections.is_empty() || last_scan.is_none_or(|at| at.elapsed() >= RETRY_AFTER) {
            connections.extend(connect_new(&app_id, &connections).await);
            last_scan = Some(std::time::Instant::now());
            if connections.is_empty() {
                shown = None;
                if dbg {
                    eprintln!(
                        "discord: no IPC sockets ready; retrying in {}s",
                        RETRY_AFTER.as_secs()
                    );
                }
                sleep(RETRY_AFTER).await;
                continue;
            }
        }
        let prev_shown = shown.as_ref().and_then(|s| s.as_ref());
        if prev_shown.is_none_or(|prev| prev.song != playing.song) {
            saw_progress = false;
        }
        let (start_ms, end_ms) = timing_for(now_ms(), &playing, prev_shown, saw_progress);
        if playing.position.is_some_and(|pos| pos > 0.0) {
            saw_progress = true;
        } else if playing.position.is_some_and(|pos| pos <= 0.0) && saw_progress {
            saw_progress = false;
        }
        let found = look_up(credentials_fn(), &playing, &mut looked).await;
        let next = Some(Shown {
            album: album_label(playing.song.album.as_deref(), found.album.as_deref()),
            image: found.image,
            song: playing.song,
            start_ms,
            end_ms,
        });
        let changed = match &shown {
            None => true,
            Some(before) => needs_update(before.as_ref(), next.as_ref()),
        };
        let mut alive = Vec::with_capacity(connections.len());
        for mut conn in connections.drain(..) {
            if changed || !conn.synced {
                nonce += 1;
                let message = activity(next.as_ref(), pid, nonce);
                let wrote = conn
                    .transport
                    .send_activity(&message, Duration::from_secs(5))
                    .await;
                if matches!(wrote, Ok(Ok(()))) {
                    match conn.transport.read_reply().await {
                        Ok(reply) => {
                            if dbg {
                                eprintln!("discord: SET_ACTIVITY on {}: {reply}", conn.key);
                            }
                            conn.synced = true;
                            alive.push(conn);
                        }
                        Err(err) if dbg => {
                            eprintln!("discord: SET_ACTIVITY read failed on {}: {err}", conn.key);
                        }
                        Err(_) => {}
                    }
                } else if dbg {
                    eprintln!(
                        "discord: SET_ACTIVITY write failed on {}: {wrote:?}",
                        conn.key
                    );
                }
            } else {
                alive.push(conn);
            }
        }
        connections = alive;
        if connections.is_empty() {
            shown = None;
            saw_progress = false;
            last_scan = None;
            sleep(EVERY).await;
            continue;
        }
        if changed || shown.is_none() {
            shown = Some(next);
        }
        sleep(EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_non_colliding_rpc_pid_in_namespaces() {
        assert_eq!(rpc_pid_for(12_345, 999), 12_345);
        assert_eq!(rpc_pid_for(3, 999), 3);
        let p1 = rpc_pid_for(2, 123_456);
        let p2 = rpc_pid_for(2, 654_321);
        assert!((10_000..100_000).contains(&p1));
        assert!((10_000..100_000).contains(&p2));
        assert_ne!(p1, p2);
        assert!((10_000..100_000).contains(&rpc_pid_for(1, 0)));
    }

    #[test]
    fn checks_the_application_id() {
        assert!(valid_app_id("1234567890123456789"));
        assert!(!valid_app_id("12345"));
        assert!(!valid_app_id("12345678901234567x9"));
        assert!(!valid_app_id(""));
    }

    #[test]
    fn looks_for_discord_in_the_usual_places() {
        let paths = socket_paths(Some("/run/user/1000"), None);
        assert_eq!(
            paths[0],
            PathBuf::from("/run/user/1000/app/com.discordapp.Discord/discord-ipc-0")
        );
        assert!(paths.contains(&PathBuf::from(
            "/run/user/1000/app/dev.vencord.Vesktop/discord-ipc-0"
        )));
        assert!(paths.contains(&PathBuf::from("/run/user/1000/discord-ipc-0")));
        assert!(paths.contains(&PathBuf::from("/run/user/1000/snap.discord/discord-ipc-3")));
        assert_eq!(paths.last(), Some(&PathBuf::from("/tmp/discord-ipc-9")));
        assert_eq!(paths.len(), 50);
        let pipes = pipe_paths();
        assert_eq!(pipes[0], r"\\.\pipe\discord-ipc-0");
        assert_eq!(
            pipes.last().map(String::as_str),
            Some(r"\\.\pipe\discord-ipc-9")
        );
        assert_eq!(pipes.len(), 10);
    }

    #[cfg(unix)]
    #[test]
    fn connects_to_all_live_sockets_and_skips_eof_and_duplicates() {
        use tokio::net::UnixListener;

        let dir =
            std::env::temp_dir().join(format!("soundscape-discord-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let p0 = dir.join("discord-ipc-0");
        let p1 = dir.join("discord-ipc-1");
        let p2 = dir.join("discord-ipc-2");
        let p3 = dir.join("discord-ipc-3");

        crate::host::async_runtime::block_on(async {
            let l0 = UnixListener::bind(&p0).unwrap();
            let l1 = UnixListener::bind(&p1).unwrap();
            let l2 = UnixListener::bind(&p2).unwrap();
            std::os::unix::fs::symlink(&p2, &p3).unwrap();

            let s0 = tokio::spawn(async move {
                if let Ok((stream, _)) = l0.accept().await {
                    drop(stream);
                }
            });
            let spawn_ok = |listener: UnixListener| {
                tokio::spawn(async move {
                    if let Ok((mut stream, _)) = listener.accept().await {
                        let _ = read_frame(&mut stream).await;
                        let reply = frame(FRAME, &json!({ "cmd": "DISPATCH" }));
                        let _ = stream.write_all(&reply).await;
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                })
            };
            let s1 = spawn_ok(l1);
            let s2 = spawn_ok(l2);

            let paths = vec![p0.clone(), p1.clone(), p2.clone(), p3.clone()];
            let found = connect_new_paths("1234567890123456789", &paths, &[]).await;
            assert_eq!(found.len(), 2);
            assert!(
                found
                    .iter()
                    .any(|c| c.key == std::fs::canonicalize(&p1).unwrap().to_string_lossy())
            );
            assert!(
                found
                    .iter()
                    .any(|c| c.key == std::fs::canonicalize(&p2).unwrap().to_string_lossy())
            );

            let extra = connect_new_paths("1234567890123456789", &paths, &found).await;
            assert!(extra.is_empty());

            let _ = tokio::join!(s0, s1, s2);
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn frames_messages_the_way_discord_reads_them() {
        let bytes = frame(1, &json!({ "a": 1 }));
        assert_eq!(&bytes[0..4], &1u32.to_le_bytes());
        assert_eq!(&bytes[4..8], &7u32.to_le_bytes());
        assert_eq!(&bytes[8..], br#"{"a":1}"#);
        assert!(
            crate::host::async_runtime::block_on(read_frame(&mut std::io::Cursor::new(
                bytes.as_slice()
            )))
            .is_ok()
        );
        let mut huge = Vec::new();
        huge.extend_from_slice(&1u32.to_le_bytes());
        huge.extend_from_slice(&((MAX_FRAME as u32) + 1).to_le_bytes());
        let err = crate::host::async_runtime::block_on(read_frame(&mut std::io::Cursor::new(
            huge.as_slice(),
        )))
        .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }

    fn song() -> Song {
        Song {
            title: "Need It".into(),
            artist: "Migos".into(),
            album: Some("Culture III".into()),
        }
    }

    #[test]
    fn describes_the_song_like_a_music_app() {
        let shown = Shown {
            song: song(),
            start_ms: 1_700_000_000_000,
            end_ms: Some(1_700_000_200_000),
            image: "https://cdn.example/cover.jpg".into(),
            album: "Culture III".into(),
        };
        let message = activity(Some(&shown), 42, 7);
        assert_eq!(message["cmd"], "SET_ACTIVITY");
        assert_eq!(message["nonce"], "7");
        assert_eq!(message["args"]["pid"], 42);
        let sent = &message["args"]["activity"];
        assert_eq!(sent["type"], 2);
        assert_eq!(sent["details"], "Need It");
        assert_eq!(sent["state"], "by Migos");
        assert_eq!(sent["timestamps"]["start"], 1_700_000_000_000u64);
        assert_eq!(sent["timestamps"]["end"], 1_700_000_200_000u64);
        assert_eq!(
            sent["assets"]["large_image"],
            "https://cdn.example/cover.jpg"
        );
        assert_eq!(sent["assets"]["large_text"], "Culture III");
        assert!(activity(None, 42, 8)["args"]["activity"].is_null());
        let open_ended = Shown {
            end_ms: None,
            ..shown
        };
        assert!(
            activity(Some(&open_ended), 1, 1)["args"]["activity"]["timestamps"]
                .get("end")
                .is_none()
        );
    }

    #[test]
    fn always_names_an_album() {
        assert_eq!(album_label(Some("Culture III"), None), "Culture III");
        assert_eq!(
            album_label(Some("Soundscape"), Some("Culture III")),
            "Culture III"
        );
        assert_eq!(album_label(None, Some("Culture III")), "Culture III");
        assert_eq!(
            album_label(Some("30-second preview"), None),
            "Unknown album"
        );
        assert_eq!(album_label(Some("  "), Some("")), "Unknown album");
        assert_eq!(album_label(None, None), "Unknown album");
    }

    #[test]
    fn works_out_where_the_song_started_and_ends() {
        assert_eq!(
            timing(100_000, Some(30.0), Some(200.0)),
            (70_000, Some(270_000))
        );
        assert_eq!(timing(100_000, None, None), (100_000, None));
        assert_eq!(timing(10_000, Some(30.0), Some(0.0)), (0, None));
    }

    #[test]
    fn only_uses_covers_anyone_can_see() {
        assert_eq!(
            public_art(Some("https://i.scdn.co/image/abc"), Some("music.example")).as_deref(),
            Some("https://i.scdn.co/image/abc")
        );
        assert_eq!(
            public_art(
                Some("https://is1-ssl.mzstatic.com/image/thumb/Music/cover.jpg/600x600bb.jpg"),
                Some("box.tail1234.ts.net")
            )
            .as_deref(),
            Some("https://is1-ssl.mzstatic.com/image/thumb/Music/cover.jpg/600x600bb.jpg")
        );
        assert_eq!(
            public_art(
                Some("https://music.example/api/navidrome/cover/1"),
                Some("music.example")
            ),
            None
        );
        assert_eq!(
            public_art(Some("file:///home/me/cover.jpg"), Some("music.example")),
            None
        );
        assert_eq!(public_art(Some("http://cdn.example/a.jpg"), None), None);
        assert_eq!(public_art(None, None), None);

        for private in [
            "box.tail1234.ts.net",
            "100.64.0.1",
            "100.127.255.254",
            "192.168.1.5",
            "10.0.0.1",
            "172.16.0.1",
            "localhost",
            "nas.local",
            "nas",
            "[::1]",
            "[fd7a:115c:a1e0::1]",
            "[::ffff:100.64.0.1]",
        ] {
            assert!(is_private_host(private), "{private} should be private");
            let url = format!("https://{private}/api/cover/a-b");
            assert_eq!(usable_cover_link(Some(&url)), None);
        }
        assert!(!is_private_host("100.63.255.254"));
        assert!(!is_private_host("100.128.0.1"));
        assert_eq!(
            usable_cover_link(Some("https://music.example/api/cover/a-b")).as_deref(),
            Some("https://music.example/api/cover/a-b")
        );
    }

    #[test]
    fn sends_again_only_when_something_shows_differently() {
        let first = Shown {
            song: song(),
            start_ms: 100_000,
            end_ms: Some(300_000),
            image: LOGO.into(),
            album: UNKNOWN_ALBUM.into(),
        };
        let a_moment_later = Shown {
            start_ms: 100_900,
            end_ms: Some(300_900),
            ..first.clone()
        };
        let after_a_seek = Shown {
            start_ms: 60_000,
            end_ms: Some(260_000),
            ..first.clone()
        };
        assert!(!needs_update(Some(&first), Some(&a_moment_later)));
        assert!(needs_update(Some(&first), Some(&after_a_seek)));
        assert!(needs_update(Some(&first), None));
        assert!(needs_update(None, Some(&first)));
        assert!(!needs_update(None, None));
        let other_song = Shown {
            song: Song {
                title: "Bad and Boujee".into(),
                ..song()
            },
            ..first.clone()
        };
        assert!(needs_update(Some(&first), Some(&other_song)));
        let album_found = Shown {
            album: "Culture III".into(),
            ..first.clone()
        };
        assert!(needs_update(Some(&first), Some(&album_found)));
    }

    #[test]
    fn reuses_start_time_when_player_position_is_missing_or_stuck_at_zero() {
        let song = Song {
            title: "Track".into(),
            artist: "Artist".into(),
            album: Some("Album".into()),
        };
        let prev = Shown {
            song: song.clone(),
            start_ms: 100_000,
            end_ms: Some(300_000),
            image: LOGO.into(),
            album: "Album".into(),
        };
        let no_pos = Playing {
            song: song.clone(),
            position: None,
            length: Some(200.0),
            art: None,
        };
        assert_eq!(
            timing_for(106_000, &no_pos, Some(&prev), false),
            (100_000, Some(300_000))
        );
        let stuck_zero = Playing {
            position: Some(0.0),
            ..no_pos.clone()
        };
        assert_eq!(
            timing_for(106_000, &stuck_zero, Some(&prev), false),
            (100_000, Some(300_000))
        );
        // Once real progress was observed, seeking back to 0 updates start_ms.
        assert_eq!(
            timing_for(106_000, &stuck_zero, Some(&prev), true),
            (106_000, Some(306_000))
        );
    }

    #[cfg(unix)]
    #[test]
    fn clears_activity_when_disconnecting_on_idle() {
        crate::host::async_runtime::block_on(async {
            let (client, mut server) = UnixStream::pair().unwrap();
            let mut connections = vec![Connection {
                key: "test".into(),
                transport: Transport::Ipc(client),
                synced: true,
            }];
            let mut nonce = 4;
            let reader = tokio::spawn(async move {
                let body = read_frame(&mut server).await.unwrap();
                let reply = frame(FRAME, &json!({ "cmd": "SET_ACTIVITY" }));
                let _ = server.write_all(&reply).await;
                body
            });
            clear_and_disconnect(&mut connections, 42_000, &mut nonce).await;
            assert!(connections.is_empty());
            assert_eq!(nonce, 5);
            let sent: Value = serde_json::from_str(&reader.await.unwrap()).unwrap();
            assert_eq!(sent["cmd"], "SET_ACTIVITY");
            assert_eq!(sent["args"]["pid"], 42_000);
            assert!(sent["args"]["activity"].is_null());
        });
    }
}
