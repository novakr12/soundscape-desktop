use crate::host::{AppHandle, Manager};
use crate::MAIN;
use serde::Deserialize;
#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
#[cfg(target_os = "linux")]
use zbus::object_server::SignalEmitter;
#[cfg(target_os = "linux")]
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
#[cfg(target_os = "linux")]
use zbus::{interface, Connection};

pub const BUS_NAME: &str = "org.mpris.MediaPlayer2.SoundscapeDesktop";
#[cfg(target_os = "linux")]
const PATH: &str = "/org/mpris/MediaPlayer2";
#[cfg(target_os = "linux")]
const TRACK: &str = "/io/github/novakr12/SoundscapeDesktop/Preview";
const EVERY: Duration = Duration::from_millis(1000);
const IDLE: Duration = Duration::from_secs(4);

static POKED: Notify = Notify::const_new();

pub fn poke() {
    POKED.notify_one();
}

const READ: &str = r#"(() => {
  const audio = document.querySelector(".player audio") ?? document.querySelector("audio");
  const meta = navigator.mediaSession?.metadata;
  if (!audio || !meta || !audio.currentSrc) return "null";
  return JSON.stringify({
    title: meta.title,
    artist: meta.artist,
    album: meta.album || null,
    cover: meta.artwork?.[0]?.src ?? null,
    playing: !audio.paused && !audio.ended,
    loading: !audio.paused && !audio.ended && audio.readyState < 2,
    position: Number.isFinite(audio.currentTime) ? audio.currentTime : 0,
    length: Number.isFinite(audio.duration) && audio.duration > 0 ? audio.duration : (() => {
      try {
        const queue = JSON.parse(localStorage.getItem("soundscape:queue") ?? "null");
        const track = queue?.tracks?.[queue.order?.[queue.position]];
        return typeof track?.duration === "number" && track.duration > 0 ? track.duration : null;
      } catch {
        return null;
      }
    })(),
    hasNext: Boolean(document.querySelector('[data-player="next"]:not([disabled])')),
    hasPrevious: Boolean(document.querySelector('[data-player="previous"]')),
    shuffle: (() => {
      const button = document.querySelector('[data-player="shuffle"]');
      return button ? button.getAttribute("aria-pressed") === "true" : null;
    })(),
    repeat: document.querySelector('[data-player="repeat"]')?.dataset.repeat ?? null,
    volume: (() => {
      try {
        const saved = JSON.parse(localStorage.getItem("soundscape-volume") ?? "null");
        if (saved?.muted === true) return 0;
        if (typeof saved?.volume === "number" && Number.isFinite(saved.volume)) {
          return Math.min(1, Math.max(0, saved.volume));
        }
      } catch {}
      return audio.muted ? 0 : Math.cbrt(audio.volume);
    })(),
    upNext: (() => {
      try {
        const queue = JSON.parse(localStorage.getItem("soundscape:queue") ?? "null");
        const repeat = document.querySelector('[data-player="repeat"]')?.dataset.repeat;
        if (!queue || !Array.isArray(queue.order) || !Array.isArray(queue.tracks) || repeat === "one") return null;
        let at = queue.position + 1;
        if (at >= queue.order.length) at = repeat === "all" && queue.order.length > 1 ? 0 : -1;
        const track = at >= 0 ? queue.tracks[queue.order[at]] : null;
        return track && typeof track.title === "string" && typeof track.artist === "string"
          ? { title: track.title, artist: track.artist }
          : null;
      } catch {
        return null;
      }
    })(),
  });
})()"#;

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct UpNext {
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Preview {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover: Option<String>,
    pub playing: bool,
    #[serde(default)]
    pub loading: bool,
    pub position: f64,
    pub length: Option<f64>,
    #[serde(default, rename = "hasNext")]
    pub has_next: bool,
    #[serde(default, rename = "hasPrevious")]
    pub has_previous: bool,
    #[serde(default)]
    pub shuffle: Option<bool>,
    #[serde(default)]
    pub repeat: Option<String>,
    #[serde(default)]
    pub volume: Option<f64>,
    #[serde(default, rename = "upNext")]
    pub up_next: Option<UpNext>,
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl Preview {
    fn same_song(&self, other: &Preview) -> bool {
        self.title == other.title
            && self.artist == other.artist
            && self.album == other.album
            && self.cover == other.cover
            && self.length.map(|l| l.round()) == other.length.map(|l| l.round())
    }
}

pub fn ticks_100ns(seconds: f64) -> i64 {
    if !seconds.is_finite() {
        return 0;
    }
    (seconds.max(0.0) * 10_000_000.0).round() as i64
}

pub fn parse(json: &str) -> Option<Preview> {
    serde_json::from_str::<Option<Preview>>(json)
        .ok()
        .flatten()
        .filter(|preview| !preview.title.trim().is_empty())
}

#[cfg(target_os = "linux")]
fn micros(seconds: f64) -> i64 {
    (seconds.max(0.0) * 1_000_000.0) as i64
}

#[cfg(target_os = "linux")]
fn value(value: Value<'_>) -> OwnedValue {
    OwnedValue::try_from(value).expect("plain values always convert")
}

#[cfg(target_os = "linux")]
pub fn metadata(preview: Option<&Preview>) -> HashMap<String, OwnedValue> {
    let mut map = HashMap::new();
    let Some(preview) = preview else {
        map.insert(
            "mpris:trackid".into(),
            value(Value::from(ObjectPath::from_static_str_unchecked(
                "/org/mpris/MediaPlayer2/TrackList/NoTrack",
            ))),
        );
        return map;
    };
    map.insert(
        "mpris:trackid".into(),
        value(Value::from(ObjectPath::from_static_str_unchecked(TRACK))),
    );
    map.insert(
        "xesam:title".into(),
        value(Value::from(preview.title.clone())),
    );
    map.insert(
        "xesam:artist".into(),
        value(Value::from(vec![preview.artist.clone()])),
    );
    if let Some(album) = &preview.album {
        map.insert("xesam:album".into(), value(Value::from(album.clone())));
    }
    if let Some(cover) = &preview.cover {
        map.insert("mpris:artUrl".into(), value(Value::from(cover.clone())));
    }
    if let Some(length) = preview.length {
        map.insert("mpris:length".into(), value(Value::from(micros(length))));
    }
    map
}

pub fn loop_status(repeat: Option<&str>) -> &'static str {
    match repeat {
        Some("all") => "Playlist",
        Some("one") => "Track",
        _ => "None",
    }
}

pub fn repeat_from_loop(status: &str) -> Option<&'static str> {
    match status {
        "None" => Some("off"),
        "Playlist" => Some("all"),
        "Track" => Some("one"),
        _ => None,
    }
}

pub fn set_shuffle_script(on: bool) -> String {
    format!(
        "(() => {{ const b = document.querySelector('[data-player=\"shuffle\"]:not([disabled])'); if (b && (b.getAttribute('aria-pressed') === 'true') !== {on}) b.click(); }})()"
    )
}

pub fn set_repeat_script(mode: &str) -> Option<String> {
    if !matches!(mode, "off" | "all" | "one") {
        return None;
    }
    Some(format!(
        "(() => {{ const b = document.querySelector('[data-player=\"repeat\"]:not([disabled])'); if (!b) return; for (let i = 0; i < 3 && b.dataset.repeat !== \"{mode}\"; i++) b.click(); }})()"
    ))
}

pub fn set_volume(app: &AppHandle, volume: f64) {
    let volume = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if !crate::native_link::set_volume(app, volume) {
        if let Some(window) = app.get_webview_window(MAIN) {
            let _ = window.eval(crate::native_link::volume_script(volume));
        }
    }
    poke();
}

pub fn set_shuffle(app: &AppHandle, on: bool) {
    if !crate::native_link::set_shuffle(app, on) {
        if let Some(window) = app.get_webview_window(MAIN) {
            let _ = window.eval(set_shuffle_script(on));
        }
    }
    poke();
}

pub fn set_repeat(app: &AppHandle, mode: &str) {
    if !crate::native_link::set_repeat(app, mode) {
        if let (Some(window), Some(js)) = (app.get_webview_window(MAIN), set_repeat_script(mode)) {
            let _ = window.eval(js);
        }
    }
    poke();
}

pub fn next_wait(preview: Option<&Preview>) -> Duration {
    if preview.is_some() {
        EVERY
    } else {
        IDLE
    }
}

pub fn script(action: &str, seconds: f64) -> Option<String> {
    let body = match action {
        "play" => "a.play()".to_string(),
        "pause" => "a.pause()".to_string(),
        "toggle" => "a.paused || a.ended ? a.play() : a.pause()".to_string(),
        "stop" => "a.pause(); a.currentTime = 0".to_string(),
        "seek" => format!("a.currentTime = Math.max(0, a.currentTime + {seconds})"),
        "position" => format!("a.currentTime = {}", seconds.max(0.0)),
        "next" | "previous" | "shuffle" | "repeat" => {
            return Some(format!(
                "document.querySelector('[data-player=\"{action}\"]:not([disabled])')?.click()"
            ))
        }
        _ => return None,
    };
    Some(format!(
        "(() => {{ const a = document.querySelector(\".player audio\") ?? document.querySelector(\"audio\"); if (a) {{ {body}; }} }})()"
    ))
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct Shared {
    preview: Mutex<Option<Preview>>,
    wake: Notify,
}

#[cfg(target_os = "linux")]
impl Shared {
    fn preview(&self) -> Option<Preview> {
        self.preview.lock().expect("preview lock").clone()
    }
}

#[cfg(target_os = "linux")]
struct Root(AppHandle);

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        crate::show(&self.0);
    }
    fn quit(&self) {}
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> String {
        "Soundscape".into()
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        "io.github.novakr12.SoundscapeDesktop".into()
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
struct Player {
    app: AppHandle,
    shared: Arc<Shared>,
}

#[cfg(target_os = "linux")]
impl Player {
    fn run(&self, action: &str, seconds: f64) {
        if crate::native_link::control(&self.app, action, seconds) {
            self.shared.wake.notify_one();
            return;
        }
        if let (Some(window), Some(js)) =
            (self.app.get_webview_window(MAIN), script(action, seconds))
        {
            let _ = window.eval(js);
        }
        self.shared.wake.notify_one();
    }
}

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn play(&self) {
        self.run("play", 0.0);
    }
    fn pause(&self) {
        self.run("pause", 0.0);
    }
    fn play_pause(&self) {
        self.run("toggle", 0.0);
    }
    fn stop(&self) {
        self.run("stop", 0.0);
    }
    fn next(&self) {
        self.run("next", 0.0);
    }
    fn previous(&self) {
        self.run("previous", 0.0);
    }
    fn seek(&self, offset: i64) {
        self.run("seek", offset as f64 / 1_000_000.0);
    }
    fn set_position(&self, track: ObjectPath<'_>, position: i64) {
        if track.as_str() == TRACK {
            self.run("position", position as f64 / 1_000_000.0);
        }
    }
    fn open_uri(&self, _uri: String) {}
    #[zbus(property)]
    fn playback_status(&self) -> String {
        match self.shared.preview() {
            Some(preview) if preview.playing => "Playing",
            Some(_) => "Paused",
            None => "Stopped",
        }
        .into()
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        metadata(self.shared.preview().as_ref())
    }
    #[zbus(property)]
    fn position(&self) -> i64 {
        self.shared
            .preview()
            .map_or(0, |preview| micros(preview.position))
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.shared
            .preview()
            .and_then(|preview| preview.volume)
            .unwrap_or_else(crate::native_link::current_volume)
            .clamp(0.0, 1.0)
    }
    #[zbus(property)]
    fn set_volume(&self, value: f64) {
        set_volume(&self.app, value);
        self.shared.wake.notify_one();
    }
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.shared
            .preview()
            .and_then(|preview| preview.shuffle)
            .unwrap_or(false)
    }
    #[zbus(property)]
    fn set_shuffle(&self, value: bool) {
        set_shuffle(&self.app, value);
        self.shared.wake.notify_one();
    }
    #[zbus(property)]
    fn loop_status(&self) -> String {
        loop_status(
            self.shared
                .preview()
                .as_ref()
                .and_then(|preview| preview.repeat.as_deref()),
        )
        .into()
    }
    #[zbus(property)]
    fn set_loop_status(&self, value: String) -> zbus::fdo::Result<()> {
        let Some(mode) = repeat_from_loop(&value) else {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "Unsupported LoopStatus: {value}"
            )));
        };
        set_repeat(&self.app, mode);
        self.shared.wake.notify_one();
        Ok(())
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.shared
            .preview()
            .is_some_and(|preview| preview.has_next)
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.shared
            .preview()
            .is_some_and(|preview| preview.has_previous)
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        self.shared.preview().is_some()
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        self.shared.preview().is_some()
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.shared.preview().is_some()
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

pub async fn evaluate(app: &AppHandle, script: impl Into<String>) -> Option<String> {
    crate::page::evaluate(app, script.into()).await
}

async fn read(app: &AppHandle) -> Option<Preview> {
    if let Some(preview) = crate::native_link::preview(app) {
        return Some(preview);
    }
    parse(&evaluate(app, READ).await?)
}

#[cfg(target_os = "linux")]
fn mpris_preview(
    preview: Option<Preview>,
    credentials: Option<(url::Url, String)>,
    relay: &mut Option<(url::Url, String, crate::relay::Relay)>,
) -> Option<Preview> {
    let Some((server, token)) = credentials else {
        *relay = None;
        return preview;
    };
    if relay
        .as_ref()
        .is_some_and(|(kept_server, kept_token, _)| *kept_server != server || *kept_token != token)
    {
        *relay = None;
    }
    let mut preview = preview?;
    let proxied = preview.cover.as_deref().and_then(|cover| {
        crate::relay::cover_route(&server, cover)?;
        if relay.is_none() {
            *relay = crate::relay::Relay::start(server.clone(), token.clone())
                .ok()
                .map(|started| (server.clone(), token.clone(), started));
        }
        relay
            .as_ref()
            .and_then(|(_, _, active)| active.cover_url(&server, cover))
    });
    if let Some(proxied) = proxied {
        preview.cover = Some(proxied);
    }
    Some(preview)
}

#[cfg(target_os = "linux")]
async fn announce(connection: &Connection, old: Option<&Preview>, new: Option<&Preview>) {
    let Ok(player) = connection
        .object_server()
        .interface::<_, Player>(PATH)
        .await
    else {
        return;
    };
    let emitter: &SignalEmitter<'_> = player.signal_emitter();
    let player = player.get().await;
    let song_changed = match (old, new) {
        (Some(old), Some(new)) => !old.same_song(new),
        (None, None) => false,
        _ => true,
    };
    if song_changed
        || old.map(|p| (p.has_next, p.has_previous)) != new.map(|p| (p.has_next, p.has_previous))
    {
        let _ = player.can_go_next_changed(emitter).await;
        let _ = player.can_go_previous_changed(emitter).await;
    }
    if song_changed {
        let _ = player.metadata_changed(emitter).await;
        let _ = player.can_play_changed(emitter).await;
        let _ = player.can_pause_changed(emitter).await;
        let _ = player.can_seek_changed(emitter).await;
    }
    if old.map(|p| p.playing) != new.map(|p| p.playing) || old.is_some() != new.is_some() {
        let _ = player.playback_status_changed(emitter).await;
    }
    let volume_val = |preview: Option<&Preview>| {
        (preview
            .and_then(|p| p.volume)
            .unwrap_or_else(crate::native_link::current_volume)
            .clamp(0.0, 1.0)
            * 100.0)
            .round() as i64
    };
    if volume_val(old) != volume_val(new) {
        let _ = player.volume_changed(emitter).await;
    }
    let shuffle_val = |preview: Option<&Preview>| preview.and_then(|p| p.shuffle).unwrap_or(false);
    if shuffle_val(old) != shuffle_val(new) {
        let _ = player.shuffle_changed(emitter).await;
    }
    let loop_val =
        |preview: Option<&Preview>| loop_status(preview.and_then(|p| p.repeat.as_deref()));
    if loop_val(old) != loop_val(new) {
        let _ = player.loop_status_changed(emitter).await;
    }
}

#[cfg(target_os = "linux")]
async fn connect(app: &AppHandle, shared: &Arc<Shared>) -> Option<Connection> {
    let connection = crate::bus::session().await.ok()?;
    let server = connection.object_server();
    let _ = server.at(PATH, Root(app.clone())).await;
    let _ = server
        .at(
            PATH,
            Player {
                app: app.clone(),
                shared: shared.clone(),
            },
        )
        .await;
    Some(connection)
}

pub fn control(app: &AppHandle, action: &str) {
    control_at(app, action, 0.0);
}

pub fn control_at(app: &AppHandle, action: &str, seconds: f64) {
    if crate::native_link::control(app, action, seconds) {
        return;
    }
    if let (Some(window), Some(js)) = (app.get_webview_window(MAIN), script(action, seconds)) {
        let _ = window.eval(js);
    }
}

#[cfg(target_os = "linux")]
pub async fn run(app: AppHandle) {
    let shared = Arc::new(Shared::default());
    let mut connection: Option<Connection> = None;
    let mut named = false;
    let mut cover_relay: Option<(url::Url, String, crate::relay::Relay)> = None;
    let mut wait = IDLE;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = shared.wake.notified() => {}
            _ = POKED.notified() => {}
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        let preview = read(&app).await;
        wait = next_wait(preview.as_ref());
        app.state::<crate::AppState>().set_preview(preview.clone());
        let mpris = mpris_preview(preview, crate::server::credentials(&app), &mut cover_relay);
        let old = {
            let mut current = shared.preview.lock().expect("preview lock");
            std::mem::replace(&mut *current, mpris.clone())
        };
        if mpris.is_some() && connection.is_none() {
            connection = connect(&app, &shared).await;
        }
        let Some(bus) = &connection else { continue };
        if mpris.is_some() && !named {
            named = bus.request_name(BUS_NAME).await.is_ok();
        }
        announce(bus, old.as_ref(), mpris.as_ref()).await;
        if mpris.is_none() && named {
            named = bus
                .release_name(BUS_NAME)
                .await
                .map(|_| false)
                .unwrap_or(true);
        }
    }
}

#[cfg(target_os = "linux")]
pub fn shutdown() {}

#[cfg(target_os = "windows")]
mod windows_smtc {
    use super::*;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use windows::core::{w, Interface, HSTRING};
    use windows::Foundation::{TimeSpan, TypedEventHandler};
    use windows::Media::{
        AutoRepeatModeChangeRequestedEventArgs, MediaPlaybackAutoRepeatMode, MediaPlaybackStatus,
        MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
        ShuffleEnabledChangeRequestedEventArgs, SystemMediaTransportControls,
        SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
        SystemMediaTransportControlsTimelineProperties,
    };
    use windows::Storage::Streams::{
        DataWriter, IOutputStream, IRandomAccessStream, InMemoryRandomAccessStream,
        RandomAccessStreamReference,
    };
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        PostMessageW, RegisterClassW, TranslateMessage, MSG, WM_APP, WNDCLASSW, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
    };

    const WM_SMTC_UPDATE: u32 = WM_APP + 2;
    const WM_SMTC_STOP: u32 = WM_APP + 3;

    pub type Thumbnail = RandomAccessStreamReference;

    #[derive(Default)]
    struct Pending {
        dirty: bool,
        preview: Option<Preview>,
        thumb: Option<Thumbnail>,
    }

    #[derive(Default)]
    struct Applied {
        preview: Option<Preview>,
        had_thumb: bool,
        timeline_pos: f64,
        timeline_len: Option<f64>,
        timeline_playing: bool,
    }

    struct ComGuard(bool);

    impl ComGuard {
        fn sta() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            Self(hr.is_ok())
        }

        fn mta() -> Self {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Self(hr.is_ok())
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    static STARTED: OnceLock<()> = OnceLock::new();
    static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
    static PENDING: OnceLock<Arc<Mutex<Pending>>> = OnceLock::new();

    fn pending() -> &'static Arc<Mutex<Pending>> {
        PENDING.get_or_init(|| Arc::new(Mutex::new(Pending::default())))
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn build_thumbnail(bytes: &[u8]) -> windows::core::Result<Thumbnail> {
        let stream = InMemoryRandomAccessStream::new()?;
        let output: IOutputStream = stream.cast()?;
        let writer = DataWriter::CreateDataWriter(&output)?;
        writer.WriteBytes(bytes)?;
        writer.StoreAsync()?.join()?;
        writer.FlushAsync()?.join()?;
        let _ = writer.DetachStream();
        stream.Seek(0)?;
        let ras: IRandomAccessStream = stream.cast()?;
        RandomAccessStreamReference::CreateFromStream(&ras)
    }

    pub fn make_thumbnail(bytes: &[u8]) -> Option<Thumbnail> {
        let _com = ComGuard::mta();
        build_thumbnail(bytes).ok()
    }

    fn apply(smtc: &SystemMediaTransportControls, state: &mut Applied) {
        let (preview, thumb) = {
            let mut guard = pending().lock().expect("smtc lock");
            if !guard.dirty {
                return;
            }
            guard.dirty = false;
            (guard.preview.clone(), guard.thumb.take())
        };
        let Some(next) = preview else {
            if state.preview.is_some() {
                let _ = smtc.SetIsEnabled(false);
                let _ = smtc.SetPlaybackStatus(MediaPlaybackStatus::Stopped);
                if let Ok(updater) = smtc.DisplayUpdater() {
                    let _ = updater.ClearAll();
                    let _ = updater.Update();
                }
                *state = Applied::default();
            }
            return;
        };

        let song_changed = state
            .preview
            .as_ref()
            .is_none_or(|prev| !prev.same_song(&next));
        let thumb_now = thumb.is_some();
        let need_display = song_changed || (thumb_now && !state.had_thumb);

        let _ = smtc.SetIsEnabled(true);
        let _ = smtc.SetIsPlayEnabled(true);
        let _ = smtc.SetIsPauseEnabled(true);
        let _ = smtc.SetIsStopEnabled(true);
        let _ = smtc.SetIsNextEnabled(next.has_next);
        let _ = smtc.SetIsPreviousEnabled(next.has_previous);
        let _ = smtc.SetPlaybackStatus(if next.playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        });
        let _ = smtc.SetShuffleEnabled(next.shuffle.unwrap_or(false));
        let _ = smtc.SetAutoRepeatMode(match next.repeat.as_deref() {
            Some("all") => MediaPlaybackAutoRepeatMode::List,
            Some("one") => MediaPlaybackAutoRepeatMode::Track,
            _ => MediaPlaybackAutoRepeatMode::None,
        });

        if need_display {
            if let Ok(updater) = smtc.DisplayUpdater() {
                let _ = updater.SetType(MediaPlaybackType::Music);
                if let Ok(music) = updater.MusicProperties() {
                    let _ = music.SetTitle(&HSTRING::from(next.title.as_str()));
                    let _ = music.SetArtist(&HSTRING::from(next.artist.as_str()));
                    let _ =
                        music.SetAlbumTitle(&HSTRING::from(next.album.as_deref().unwrap_or("")));
                }
                match thumb.as_ref() {
                    Some(thumb) => {
                        let _ = updater.SetThumbnail(thumb);
                    }
                    None => {
                        let _ = updater.SetThumbnail(Option::<&RandomAccessStreamReference>::None);
                    }
                }
                let _ = updater.Update();
            }
            state.had_thumb = thumb_now;
        }

        if let Some(length) = next.length.filter(|l| l.is_finite() && *l > 0.0) {
            let length_changed = state.timeline_len.map(|l| l.round()) != Some(length.round());
            let drifted = (next.position - state.timeline_pos).abs() > 3.0;
            if song_changed || state.timeline_playing != next.playing || length_changed || drifted {
                let end = ticks_100ns(length);
                let pos = ticks_100ns(next.position).min(end);
                if let Ok(timeline) = SystemMediaTransportControlsTimelineProperties::new() {
                    let _ = timeline.SetStartTime(TimeSpan { Duration: 0 });
                    let _ = timeline.SetMinSeekTime(TimeSpan { Duration: 0 });
                    let _ = timeline.SetEndTime(TimeSpan { Duration: end });
                    let _ = timeline.SetMaxSeekTime(TimeSpan { Duration: end });
                    let _ = timeline.SetPosition(TimeSpan { Duration: pos });
                    let _ = smtc.UpdateTimelineProperties(&timeline);
                }
                state.timeline_pos = next.position;
                state.timeline_len = Some(length);
                state.timeline_playing = next.playing;
            }
        } else if song_changed && state.timeline_len.is_some() {
            state.timeline_len = None;
        }

        state.preview = Some(next);
    }

    fn run_thread(app: AppHandle) {
        let _com = ComGuard::sta();
        let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
            return;
        };
        let instance: HINSTANCE = module.into();
        let class_name = w!("SoundscapeSmtcWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            lpszClassName: class_name,
            ..Default::default()
        };
        unsafe {
            RegisterClassW(&wc);
        }
        let Ok(hwnd) = (unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                class_name,
                w!("Soundscape"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }) else {
            return;
        };
        let interop = match windows::core::factory::<
            SystemMediaTransportControls,
            ISystemMediaTransportControlsInterop,
        >() {
            Ok(interop) => interop,
            Err(_) => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return;
            }
        };
        let Ok(smtc) = (unsafe { interop.GetForWindow::<SystemMediaTransportControls>(hwnd) })
        else {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        };

        let btn_app = app.clone();
        let _ = smtc.ButtonPressed(&TypedEventHandler::<
            SystemMediaTransportControls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(move |_sender, args| {
            if let Some(args) = args.as_ref() {
                if let Ok(button) = args.Button() {
                    let action = match button {
                        SystemMediaTransportControlsButton::Play => Some("play"),
                        SystemMediaTransportControlsButton::Pause => Some("pause"),
                        SystemMediaTransportControlsButton::Stop => Some("stop"),
                        SystemMediaTransportControlsButton::Next => Some("next"),
                        SystemMediaTransportControlsButton::Previous => Some("previous"),
                        _ => None,
                    };
                    if let Some(action) = action {
                        control(&btn_app, action);
                        poke();
                    }
                }
            }
            Ok(())
        }));

        let pos_app = app.clone();
        let _ = smtc.PlaybackPositionChangeRequested(&TypedEventHandler::<
            SystemMediaTransportControls,
            PlaybackPositionChangeRequestedEventArgs,
        >::new(move |_sender, args| {
            if let Some(args) = args.as_ref() {
                if let Ok(pos) = args.RequestedPlaybackPosition() {
                    let seconds = (pos.Duration.max(0) as f64) / 10_000_000.0;
                    control_at(&pos_app, "position", seconds);
                    poke();
                }
            }
            Ok(())
        }));

        let shuf_app = app.clone();
        let _ = smtc.ShuffleEnabledChangeRequested(&TypedEventHandler::<
            SystemMediaTransportControls,
            ShuffleEnabledChangeRequestedEventArgs,
        >::new(move |_sender, args| {
            if let Some(args) = args.as_ref() {
                if let Ok(on) = args.RequestedShuffleEnabled() {
                    set_shuffle(&shuf_app, on);
                    poke();
                }
            }
            Ok(())
        }));

        let rep_app = app;
        let _ = smtc.AutoRepeatModeChangeRequested(&TypedEventHandler::<
            SystemMediaTransportControls,
            AutoRepeatModeChangeRequestedEventArgs,
        >::new(move |_sender, args| {
            if let Some(args) = args.as_ref() {
                if let Ok(mode) = args.RequestedAutoRepeatMode() {
                    let name = match mode {
                        MediaPlaybackAutoRepeatMode::List => "all",
                        MediaPlaybackAutoRepeatMode::Track => "one",
                        _ => "off",
                    };
                    set_repeat(&rep_app, name);
                    poke();
                }
            }
            Ok(())
        }));

        HWND_RAW.store(hwnd.0 as isize, Ordering::Release);
        let mut applied = Applied::default();
        apply(&smtc, &mut applied);

        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, None, 0, 0).0 } > 0 {
            if msg.message == WM_SMTC_STOP {
                break;
            }
            if msg.message == WM_SMTC_UPDATE {
                apply(&smtc, &mut applied);
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        HWND_RAW.store(0, Ordering::Release);
        let _ = smtc.SetIsEnabled(false);
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }

    pub fn start(app: AppHandle) {
        STARTED.get_or_init(|| {
            let _ = std::thread::Builder::new()
                .name("soundscape-smtc".into())
                .spawn(move || run_thread(app));
        });
    }

    pub fn publish(preview: Option<Preview>, thumb: Option<Thumbnail>) {
        {
            let mut guard = pending().lock().expect("smtc lock");
            guard.preview = preview;
            guard.thumb = thumb;
            guard.dirty = true;
        }
        let raw = HWND_RAW.load(Ordering::Acquire);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut core::ffi::c_void)),
                    WM_SMTC_UPDATE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn shutdown() {
        let raw = HWND_RAW.swap(0, Ordering::AcqRel);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut core::ffi::c_void)),
                    WM_SMTC_STOP,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn shutdown() {
    windows_smtc::shutdown();
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn shutdown() {}

#[cfg(target_os = "windows")]
pub async fn run(app: AppHandle) {
    windows_smtc::start(app.clone());
    let mut wait = IDLE;
    let mut last_cover: Option<(String, Option<windows_smtc::Thumbnail>)> = None;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = POKED.notified() => {}
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        let preview = read(&app).await;
        wait = next_wait(preview.as_ref());
        app.state::<crate::AppState>().set_preview(preview.clone());
        let thumb = match preview.as_ref().and_then(|p| p.cover.clone()) {
            Some(url) => match &last_cover {
                Some((prev_url, prev_thumb)) if *prev_url == url => prev_thumb.clone(),
                _ => {
                    let thumb = match crate::mini::picture(&app, &url).await {
                        Some(bytes) => tokio::task::spawn_blocking(move || {
                            windows_smtc::make_thumbnail(&bytes)
                        })
                        .await
                        .ok()
                        .flatten(),
                        None => None,
                    };
                    last_cover = Some((url, thumb.clone()));
                    thumb
                }
            },
            None => {
                last_cover = None;
                None
            }
        };
        windows_smtc::publish(preview, thumb);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn run(app: AppHandle) {
    let mut wait = IDLE;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = POKED.notified() => {}
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        let preview = read(&app).await;
        wait = next_wait(preview.as_ref());
        app.state::<crate::AppState>().set_preview(preview);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_often_only_while_something_is_loaded() {
        let preview = parse(
            r#"{"title":"Says","artist":"Nils Frahm","album":null,"cover":null,"playing":false,"position":3,"length":60}"#,
        );
        assert_eq!(next_wait(preview.as_ref()), EVERY);
        assert_eq!(next_wait(None), IDLE);
    }

    #[test]
    fn reads_what_the_page_reports() {
        let preview = parse(r#"{"title":"Says","artist":"Nils Frahm","album":"30-second preview","cover":null,"playing":true,"position":3.2,"length":29.9}"#).unwrap();
        assert_eq!(preview.title, "Says");
        assert!(preview.playing);
        assert_eq!(parse("null"), None);
        assert_eq!(parse("not json"), None);
        assert_eq!(
            parse(
                r#"{"title":" ","artist":"x","album":null,"cover":null,"playing":true,"position":0,"length":null}"#
            ),
            None
        );
    }

    #[test]
    fn reads_shuffle_repeat_volume_and_the_next_song() {
        let preview = parse(r#"{"title":"Says","artist":"Nils Frahm","album":null,"cover":null,"playing":true,"position":3,"length":60,"shuffle":true,"repeat":"all","volume":0.35,"upNext":{"title":"Teardrop","artist":"Massive Attack"}}"#).unwrap();
        assert_eq!(preview.shuffle, Some(true));
        assert_eq!(preview.repeat.as_deref(), Some("all"));
        assert_eq!(preview.volume, Some(0.35));
        assert_eq!(preview.up_next.unwrap().title, "Teardrop");
        assert_eq!(loop_status(preview.repeat.as_deref()), "Playlist");
        assert_eq!(loop_status(Some("one")), "Track");
        assert_eq!(loop_status(Some("off")), "None");
        assert_eq!(loop_status(None), "None");
        assert_eq!(repeat_from_loop("None"), Some("off"));
        assert_eq!(repeat_from_loop("Playlist"), Some("all"));
        assert_eq!(repeat_from_loop("Track"), Some("one"));
        assert_eq!(repeat_from_loop("Bogus"), None);
        let older = parse(r#"{"title":"Says","artist":"Nils Frahm","album":null,"cover":null,"playing":true,"position":3,"length":60}"#).unwrap();
        assert_eq!(
            (older.shuffle, older.repeat, older.volume, older.up_next),
            (None, None, None, None)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn describes_the_preview_for_media_keys() {
        let preview = parse(r#"{"title":"Says","artist":"Nils Frahm","album":"30-second preview","cover":"https://example.com/a.jpg","playing":true,"position":3.2,"length":29.9}"#).unwrap();
        let map = metadata(Some(&preview));
        assert_eq!(
            String::try_from(map["xesam:title"].clone()).unwrap(),
            "Says"
        );
        assert_eq!(
            i64::try_from(map["mpris:length"].clone()).unwrap(),
            29_900_000
        );
        assert!(map.contains_key("mpris:artUrl"));
        assert!(!metadata(None).contains_key("xesam:title"));
    }

    #[test]
    fn turns_media_keys_into_page_actions() {
        assert!(script("toggle", 0.0)
            .unwrap()
            .contains("a.paused || a.ended ? a.play() : a.pause()"));
        assert!(script("seek", -5.0).unwrap().contains("a.currentTime + -5"));
        assert!(script("position", -1.0)
            .unwrap()
            .contains("a.currentTime = 0"));
        assert_eq!(script("rm -rf", 0.0), None);
        assert_eq!(
            script("shuffle", 0.0).unwrap(),
            "document.querySelector('[data-player=\"shuffle\"]:not([disabled])')?.click()"
        );
        assert_eq!(
            script("next", 0.0).unwrap(),
            "document.querySelector('[data-player=\"next\"]:not([disabled])')?.click()"
        );
        assert!(set_shuffle_script(true).contains("!== true"));
        assert!(set_repeat_script("one")
            .unwrap()
            .contains("b.dataset.repeat !== \"one\""));
        assert_eq!(set_repeat_script("forever"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exposes_and_updates_mpris_volume_shuffle_and_loop_status() {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
            eprintln!("No session bus, skipping");
            return;
        }
        struct NoHost;
        impl crate::host::Host for NoHost {
            fn exists(&self, _: &str) -> bool {
                false
            }
            fn eval(&self, _: &str, _: String) {}
            fn evaluate(&self, _: &str, _: String, reply: crate::host::Reply) {
                reply(None);
            }
            fn show(&self, _: &str) {}
            fn hide(&self, _: &str) {}
            fn focus(&self, _: &str) {}
            fn close(&self, _: &str) {}
            fn is_visible(&self, _: &str) -> bool {
                false
            }
            fn url(&self, _: &str) -> Option<url::Url> {
                None
            }
            fn navigate(&self, _: &str, _: url::Url) {}
            fn open_window(
                &self,
                _: &str,
                _: &str,
                _: &crate::host::WindowOptions,
            ) -> crate::host::Result<()> {
                Ok(())
            }
            fn run_on_main(&self, _: Box<dyn FnOnce() + Send>) {}
            fn smooth_scrolling(&self, _: bool) {}
            fn memory_limit(&self, _: u32) {}
            fn running(&self) -> crate::host::Running {
                crate::host::Running::default()
            }
            fn restart(&self) {}
            fn exit(&self, _: i32) {}
            fn mini_view(&self, _: &crate::mini::MiniView) {}
            fn mini_problem(&self, _: &str) {}
        }
        crate::host::async_runtime::block_on(async {
            let dir =
                std::env::temp_dir().join(format!("soundscape-media-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let app = AppHandle::new(Box::new(NoHost));
            app.manage(crate::AppState::new(
                dir.clone(),
                crate::config::Config::default(),
            ));
            let shared = Arc::new(Shared::default());
            *shared.preview.lock().unwrap() = Some(Preview {
                title: "Says".into(),
                artist: "Nils Frahm".into(),
                album: None,
                cover: None,
                playing: true,
                loading: false,
                position: 3.0,
                length: Some(60.0),
                has_next: true,
                has_previous: true,
                shuffle: Some(true),
                repeat: Some("all".into()),
                volume: Some(0.45),
                up_next: None,
            });
            let bus_name = format!(
                "org.mpris.MediaPlayer2.SoundscapeTest{}",
                std::process::id()
            );
            let _served = zbus::connection::Builder::session()
                .unwrap()
                .name(bus_name.as_str())
                .unwrap()
                .serve_at(PATH, Root(app.clone()))
                .unwrap()
                .serve_at(PATH, Player { app, shared })
                .unwrap()
                .build()
                .await
                .unwrap();
            let client = Connection::session().await.unwrap();
            let proxy = zbus::proxy::Builder::<zbus::Proxy>::new(&client)
                .destination(bus_name.as_str())
                .unwrap()
                .path(PATH)
                .unwrap()
                .interface("org.mpris.MediaPlayer2.Player")
                .unwrap()
                .cache_properties(zbus::proxy::CacheProperties::No)
                .build()
                .await
                .unwrap();
            let volume: f64 = proxy.get_property("Volume").await.unwrap();
            let shuffle: bool = proxy.get_property("Shuffle").await.unwrap();
            let loop_mode: String = proxy.get_property("LoopStatus").await.unwrap();
            assert!((volume - 0.45).abs() < 1e-6);
            assert!(shuffle);
            assert_eq!(loop_mode, "Playlist");
            assert!(proxy.set_property("LoopStatus", "Track").await.is_ok());
            assert!(proxy
                .set_property("LoopStatus", "InvalidMode")
                .await
                .is_err());
            assert!(proxy.set_property("Volume", 0.25f64).await.is_ok());
            assert!(proxy.set_property("Shuffle", false).await.is_ok());
            let _ = std::fs::remove_dir_all(&dir);
        });
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn proxies_only_same_server_covers_for_mpris() {
        let server = url::Url::parse("https://box.tail1234.ts.net/").unwrap();
        let creds = Some((server.clone(), "tok".into()));
        let mut relay = None;
        let base = Preview {
            title: "Dopesmoker".into(),
            artist: "Sleep".into(),
            album: Some("Dopesmoker".into()),
            cover: Some("https://box.tail1234.ts.net/api/navidrome/cover/al-1".into()),
            playing: true,
            loading: false,
            position: 10.0,
            length: Some(3800.0),
            has_next: false,
            has_previous: false,
            shuffle: None,
            repeat: None,
            volume: None,
            up_next: None,
        };
        let proxied = mpris_preview(Some(base.clone()), creds.clone(), &mut relay).unwrap();
        let cover = proxied.cover.as_deref().unwrap();
        assert!(cover.starts_with("http://127.0.0.1:"));
        assert!(cover.ends_with("/navidrome-cover/al-1"));
        assert!(relay.is_some());

        let track_cover = Preview {
            cover: Some("https://box.tail1234.ts.net/api/cover/sleep-dopesmoker".into()),
            ..base.clone()
        };
        let proxied_track = mpris_preview(Some(track_cover), creds.clone(), &mut relay).unwrap();
        assert_eq!(
            proxied_track.cover.as_deref().map(|s| s.rsplit('/').next()),
            Some(Some("sleep-dopesmoker"))
        );

        let external = Preview {
            cover: Some("https://cdn-images.dzcdn.net/images/cover/abc/300x300.jpg".into()),
            ..base.clone()
        };
        let unchanged = mpris_preview(Some(external.clone()), creds, &mut relay).unwrap();
        assert_eq!(unchanged.cover, external.cover);

        let cleared = mpris_preview(Some(base), None, &mut relay).unwrap();
        assert!(relay.is_none());
        assert!(cleared
            .cover
            .unwrap()
            .starts_with("https://box.tail1234.ts.net/"));
    }

    #[test]
    fn converts_seconds_to_winrt_100ns_ticks() {
        assert_eq!(ticks_100ns(1.5), 15_000_000);
        assert_eq!(ticks_100ns(0.0), 0);
        assert_eq!(ticks_100ns(-2.0), 0);
        assert_eq!(ticks_100ns(f64::NAN), 0);
    }
}
