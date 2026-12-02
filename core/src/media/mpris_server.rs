use super::*;

#[cfg(target_os = "linux")]
pub(super) fn micros(seconds: f64) -> i64 {
    (seconds.max(0.0) * 1_000_000.0) as i64
}

#[cfg(target_os = "linux")]
pub(super) fn value(value: Value<'_>) -> OwnedValue {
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

#[cfg(target_os = "linux")]
#[derive(Default)]
pub(super) struct Shared {
    pub(super) preview: Mutex<Option<Preview>>,
    pub(super) wake: Notify,
}

#[cfg(target_os = "linux")]
impl Shared {
    pub(super) fn preview(&self) -> Option<Preview> {
        self.preview.locked().clone()
    }
}

#[cfg(target_os = "linux")]
pub(super) struct Root(pub(super) AppHandle);

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    pub(super) fn raise(&self) {
        crate::show(&self.0);
    }
    pub(super) fn quit(&self) {}
    #[zbus(property)]
    pub(super) fn can_quit(&self) -> bool {
        false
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
        "io.github.novakr12.SoundscapeDesktop".into()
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
    pub(super) app: AppHandle,
    pub(super) shared: Arc<Shared>,
}

#[cfg(target_os = "linux")]
impl Player {
    pub(super) fn run(&self, action: &str, seconds: f64) {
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
    pub(super) fn play(&self) {
        self.run("play", 0.0);
    }
    pub(super) fn pause(&self) {
        self.run("pause", 0.0);
    }
    pub(super) fn play_pause(&self) {
        self.run("toggle", 0.0);
    }
    pub(super) fn stop(&self) {
        self.run("stop", 0.0);
    }
    pub(super) fn next(&self) {
        self.run("next", 0.0);
    }
    pub(super) fn previous(&self) {
        self.run("previous", 0.0);
    }
    pub(super) fn seek(&self, offset: i64) {
        self.run("seek", offset as f64 / 1_000_000.0);
    }
    pub(super) fn set_position(&self, track: ObjectPath<'_>, position: i64) {
        if track.as_str() == TRACK {
            self.run("position", position as f64 / 1_000_000.0);
        }
    }
    pub(super) fn open_uri(&self, _uri: String) {}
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
    pub(super) fn metadata(&self) -> HashMap<String, OwnedValue> {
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
        self.shared
            .preview()
            .and_then(|preview| preview.volume)
            .unwrap_or_else(crate::native_link::current_volume)
            .clamp(0.0, 1.0)
    }
    #[zbus(property)]
    pub(super) fn set_volume(&self, value: f64) {
        set_volume(&self.app, value);
        self.shared.wake.notify_one();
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
        set_shuffle(&self.app, value);
        self.shared.wake.notify_one();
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
        set_repeat(&self.app, mode);
        self.shared.wake.notify_one();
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
pub(super) fn mpris_preview(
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
pub(super) async fn announce(
    connection: &Connection,
    old: Option<&Preview>,
    new: Option<&Preview>,
) {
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
pub(super) async fn connect(app: &AppHandle, shared: &Arc<Shared>) -> Option<Connection> {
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
            let mut current = shared.preview.locked();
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
