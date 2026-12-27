use super::*;

#[cfg(target_os = "linux")]
pub(super) fn micros(seconds: f64) -> i64 {
    if !seconds.is_finite() {
        return 0;
    }
    (seconds.max(0.0) * 1_000_000.0) as i64
}

#[cfg(target_os = "linux")]
pub(super) fn value(value: Variant<'_>) -> OwnedVariant {
    OwnedVariant::try_from(value).expect("plain values always convert")
}

#[cfg(target_os = "linux")]
pub fn metadata(preview: Option<&Preview>) -> HashMap<String, OwnedVariant> {
    let mut map = HashMap::new();
    let Some(preview) = preview else {
        map.insert(
            "mpris:trackid".into(),
            value(Variant::from(ObjectPath::from_static_str_unchecked(
                "/org/mpris/MediaPlayer2/TrackList/NoTrack",
            ))),
        );
        return map;
    };
    map.insert(
        "mpris:trackid".into(),
        value(Variant::from(ObjectPath::from_static_str_unchecked(TRACK))),
    );
    map.insert(
        "xesam:title".into(),
        value(Variant::from(preview.title.clone())),
    );
    map.insert(
        "xesam:artist".into(),
        value(Variant::from(vec![preview.artist.clone()])),
    );
    if let Some(album) = &preview.album {
        map.insert("xesam:album".into(), value(Variant::from(album.clone())));
    }
    if let Some(cover) = &preview.cover {
        map.insert("mpris:artUrl".into(), value(Variant::from(cover.clone())));
    }
    if let Some(length) = preview.length {
        map.insert("mpris:length".into(), value(Variant::from(micros(length))));
    }
    map
}

#[cfg(target_os = "linux")]
pub(super) fn jumped(before: &Preview, since: Duration, now: &Preview) -> bool {
    let moved = if before.playing && !before.loading {
        since.as_secs_f64()
    } else {
        0.0
    };
    before.same_song(now) && (now.position - before.position - moved).abs() > JUMP_SECONDS
}

#[cfg(target_os = "linux")]
pub struct MprisShared {
    pub preview: Mutex<Option<Preview>>,
    pub wake: Notify,
    default_volume: Arc<dyn Fn() -> f64 + Send + Sync>,
    seen: Mutex<Option<(Preview, Instant)>>,
}

#[cfg(target_os = "linux")]
impl Default for MprisShared {
    fn default() -> Self {
        Self::new(Arc::new(|| 0.8))
    }
}

#[cfg(target_os = "linux")]
impl MprisShared {
    pub fn new(default_volume: Arc<dyn Fn() -> f64 + Send + Sync>) -> Self {
        Self {
            preview: Mutex::new(None),
            wake: Notify::new(),
            default_volume,
            seen: Mutex::new(None),
        }
    }

    pub fn preview(&self) -> Option<Preview> {
        self.preview.locked().clone()
    }

    pub fn jumped_to(&self, preview: Option<&Preview>) -> Option<f64> {
        let now = Instant::now();
        let before = std::mem::replace(
            &mut *self.seen.locked(),
            preview.map(|preview| (preview.clone(), now)),
        );
        let (preview, (before, seen)) = (preview?, before?);
        jumped(&before, now - seen, preview).then_some(preview.position)
    }

    fn resolved_volume(&self, preview: Option<&Preview>) -> f64 {
        preview
            .and_then(|p| p.volume)
            .unwrap_or_else(&*self.default_volume)
            .clamp(0.0, 1.0)
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Root {
    pub(super) identity: MediaIdentity,
    pub(super) handler: MediaHandler,
}

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    pub(super) fn raise(&self) {
        (self.handler)(MediaCommand::Raise);
    }
    pub(super) fn quit(&self) {
        if self.identity.can_quit {
            (self.handler)(MediaCommand::Quit);
        }
    }
    #[zbus(property)]
    pub(super) fn can_quit(&self) -> bool {
        self.identity.can_quit
    }
    #[zbus(property)]
    pub(super) fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    pub(super) fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    pub(super) fn identity(&self) -> String {
        "Soundscape".into()
    }
    #[zbus(property)]
    pub(super) fn desktop_entry(&self) -> String {
        self.identity.desktop_entry.into()
    }
    #[zbus(property)]
    pub(super) fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }
    #[zbus(property)]
    pub(super) fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Player {
    pub(super) handler: MediaHandler,
    pub(super) shared: Arc<MprisShared>,
}

#[cfg(target_os = "linux")]
impl Player {
    fn send(&self, command: MediaCommand) {
        (self.handler)(command);
        self.shared.wake.notify_one();
    }
}

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    pub(super) fn play(&self) {
        self.send(MediaCommand::Play);
    }
    pub(super) fn pause(&self) {
        self.send(MediaCommand::Pause);
    }
    pub(super) fn play_pause(&self) {
        self.send(MediaCommand::Toggle);
    }
    pub(super) fn stop(&self) {
        self.send(MediaCommand::Stop);
    }
    pub(super) fn next(&self) {
        self.send(MediaCommand::Next);
    }
    pub(super) fn previous(&self) {
        self.send(MediaCommand::Previous);
    }
    pub(super) fn seek(&self, offset: i64) {
        self.send(MediaCommand::SeekBy(offset as f64 / 1_000_000.0));
    }
    pub(super) fn set_position(&self, track: ObjectPath<'_>, position: i64) {
        if track.as_str() == TRACK {
            self.send(MediaCommand::SeekTo(
                (position as f64 / 1_000_000.0).max(0.0),
            ));
        }
    }
    pub(super) fn open_uri(&self, _uri: String) {}
    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;
    #[zbus(property)]
    pub(super) fn playback_status(&self) -> String {
        match self.shared.preview() {
            Some(preview) if preview.playing => "Playing",
            Some(_) => "Paused",
            None => "Stopped",
        }
        .into()
    }
    #[zbus(property)]
    pub(super) fn metadata(&self) -> HashMap<String, OwnedVariant> {
        metadata(self.shared.preview().as_ref())
    }
    #[zbus(property)]
    pub(super) fn position(&self) -> i64 {
        self.shared
            .preview()
            .map_or(0, |preview| micros(preview.position))
    }
    #[zbus(property)]
    pub(super) fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    pub(super) fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    pub(super) fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    pub(super) fn volume(&self) -> f64 {
        self.shared.resolved_volume(self.shared.preview().as_ref())
    }
    #[zbus(property)]
    pub(super) fn set_volume(&self, value: f64) {
        if value.is_finite() {
            self.send(MediaCommand::SetVolume(value.clamp(0.0, 1.0)));
        }
    }
    #[zbus(property)]
    pub(super) fn shuffle(&self) -> bool {
        self.shared
            .preview()
            .and_then(|preview| preview.shuffle)
            .unwrap_or(false)
    }
    #[zbus(property)]
    pub(super) fn set_shuffle(&self, value: bool) {
        self.send(MediaCommand::SetShuffle(value));
    }
    #[zbus(property)]
    pub(super) fn loop_status(&self) -> String {
        loop_status(
            self.shared
                .preview()
                .as_ref()
                .and_then(|preview| preview.repeat.as_deref()),
        )
        .into()
    }
    #[zbus(property)]
    pub(super) fn set_loop_status(&self, value: String) -> zbus::fdo::Result<()> {
        let Some(mode) = repeat_from_loop(&value) else {
            return Err(zbus::fdo::Error::InvalidArgs(format!(
                "Unsupported LoopStatus: {value}"
            )));
        };
        self.send(MediaCommand::SetRepeat(mode.into()));
        Ok(())
    }
    #[zbus(property)]
    pub(super) fn can_go_next(&self) -> bool {
        self.shared
            .preview()
            .is_some_and(|preview| preview.has_next)
    }
    #[zbus(property)]
    pub(super) fn can_go_previous(&self) -> bool {
        self.shared
            .preview()
            .is_some_and(|preview| preview.has_previous)
    }
    #[zbus(property)]
    pub(super) fn can_play(&self) -> bool {
        self.shared.preview().is_some()
    }
    #[zbus(property)]
    pub(super) fn can_pause(&self) -> bool {
        self.shared.preview().is_some()
    }
    #[zbus(property)]
    pub(super) fn can_seek(&self) -> bool {
        self.shared.preview().is_some()
    }
    #[zbus(property)]
    pub(super) fn can_control(&self) -> bool {
        true
    }
}

#[cfg(target_os = "linux")]
pub fn proxy_cover_preview(
    mut preview: Preview,
    server: Option<&url::Url>,
    token: Option<&str>,
    relay: &mut Option<(url::Url, String, crate::relay::Relay)>,
) -> Preview {
    let (Some(server_url), Some(tok)) = (server, token) else {
        *relay = None;
        return preview;
    };
    if relay
        .as_ref()
        .is_some_and(|(kept_server, kept_token, _)| kept_server != server_url || kept_token != tok)
    {
        *relay = None;
    }
    let resolved = preview.cover.as_deref().and_then(|cover| {
        if cover.starts_with('/') {
            server_url.join(cover).ok().map(String::from)
        } else {
            Some(cover.to_string())
        }
    });
    if let Some(full_cover) = resolved.as_deref()
        && crate::relay::cover_route(server_url, full_cover).is_some()
    {
        if relay.is_none() {
            *relay = crate::relay::Relay::start(server_url.clone(), tok.to_string())
                .ok()
                .map(|started| (server_url.clone(), tok.to_string(), started));
        }
        if let Some(proxied) = relay
            .as_ref()
            .and_then(|(_, _, active)| active.cover_url(server_url, full_cover))
        {
            preview.cover = Some(proxied);
        }
    }
    preview
}

#[cfg(target_os = "linux")]
pub(super) fn mpris_preview(
    preview: Option<Preview>,
    credentials: Option<(url::Url, String)>,
    relay: &mut Option<(url::Url, String, crate::relay::Relay)>,
) -> Option<Preview> {
    let (server, token) = match credentials {
        Some(pair) => pair,
        None => {
            *relay = None;
            return preview;
        }
    };
    preview.map(|item| proxy_cover_preview(item, Some(&server), Some(&token), relay))
}

#[cfg(target_os = "linux")]
pub async fn register_mpris(
    connection: &Connection,
    identity: MediaIdentity,
    shared: &Arc<MprisShared>,
    handler: MediaHandler,
) {
    let server = connection.object_server();
    let _ = server
        .at(
            PATH,
            Root {
                identity,
                handler: handler.clone(),
            },
        )
        .await;
    let _ = server
        .at(
            PATH,
            Player {
                handler,
                shared: shared.clone(),
            },
        )
        .await;
}

#[cfg(target_os = "linux")]
pub async fn announce_mpris(connection: &Connection, old: Option<&Preview>, new: Option<&Preview>) {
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
    let volume_pct =
        |preview: Option<&Preview>| (player.shared.resolved_volume(preview) * 100.0).round() as i64;
    if volume_pct(old) != volume_pct(new) {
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
pub async fn announce_seek(connection: &Connection, seconds: f64) {
    if let Ok(player) = connection
        .object_server()
        .interface::<_, Player>(PATH)
        .await
    {
        let _ = Player::seeked(player.signal_emitter(), micros(seconds)).await;
    }
}

#[cfg(target_os = "linux")]
pub(super) fn app_media_handler(app: AppHandle) -> MediaHandler {
    Arc::new(move |command| match command {
        MediaCommand::Raise => crate::show(&app),
        MediaCommand::Quit => {}
        MediaCommand::Play => control_at(&app, "play", 0.0),
        MediaCommand::Pause => control_at(&app, "pause", 0.0),
        MediaCommand::Toggle => control_at(&app, "toggle", 0.0),
        MediaCommand::Stop => control_at(&app, "stop", 0.0),
        MediaCommand::Next => control_at(&app, "next", 0.0),
        MediaCommand::Previous => control_at(&app, "previous", 0.0),
        MediaCommand::SeekBy(offset) => control_at(&app, "seek", offset),
        MediaCommand::SeekTo(seconds) => control_at(&app, "position", seconds),
        MediaCommand::SetVolume(value) => set_volume(&app, value),
        MediaCommand::SetShuffle(value) => set_shuffle(&app, value),
        MediaCommand::SetRepeat(mode) => set_repeat(&app, &mode),
    })
}

#[cfg(target_os = "linux")]
pub(super) async fn connect(app: &AppHandle, shared: &Arc<MprisShared>) -> Option<Connection> {
    let connection = crate::bus::session().await.ok()?;
    let identity = MediaIdentity {
        desktop_entry: "io.github.novakr12.SoundscapeDesktop",
        can_quit: false,
    };
    register_mpris(
        &connection,
        identity,
        shared,
        app_media_handler(app.clone()),
    )
    .await;
    Some(connection)
}

#[cfg(target_os = "linux")]
pub async fn run(app: AppHandle) {
    let shared = Arc::new(MprisShared::new(Arc::new(
        crate::native_link::current_volume,
    )));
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
            let mut current = shared.preview.locked();
            std::mem::replace(&mut *current, mpris.clone())
        };
        let jump = shared.jumped_to(mpris.as_ref());
        if mpris.is_some() && connection.is_none() {
            connection = connect(&app, &shared).await;
        }
        let Some(bus) = &connection else { continue };
        if mpris.is_some() && !named {
            named = bus.request_name(BUS_NAME).await.is_ok();
        }
        announce_mpris(bus, old.as_ref(), mpris.as_ref()).await;
        if let Some(seconds) = jump {
            announce_seek(bus, seconds).await;
        }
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
