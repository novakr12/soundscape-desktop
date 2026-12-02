use super::*;

#[cfg(target_os = "linux")]
pub(super) const MPRIS_BUS: &str = "org.mpris.MediaPlayer2.SoundscapeNative";

#[cfg(target_os = "linux")]
pub(super) const MPRIS_PATH: &str = "/org/mpris/MediaPlayer2";

#[cfg(target_os = "linux")]
pub(super) const MPRIS_TRACK_PATH: &str = "/io/github/novakr12/SoundscapeDesktop/Preview";

#[cfg(target_os = "linux")]
pub(super) fn micros(seconds: f64) -> i64 {
    if !seconds.is_finite() {
        return 0;
    }
    (seconds.max(0.0) * 1_000_000.0) as i64
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub(super) fn same_song(a: &Preview, b: &Preview) -> bool {
    a.title == b.title
        && a.artist == b.artist
        && a.album == b.album
        && a.cover == b.cover
        && a.length.map(f64::round) == b.length.map(f64::round)
}

#[cfg(target_os = "linux")]
pub(super) fn proxy_cover_preview(
    mut preview: Preview,
    server: Option<&Url>,
    token: Option<&str>,
    relay: &mut Option<(Url, String, Relay)>,
) -> Preview {
    let (Some(server_url), Some(tok)) = (server, token) else {
        *relay = None;
        return preview;
    };
    if relay
        .as_ref()
        .is_some_and(|(s, t, _)| s != server_url || t != tok)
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
        && soundscape_core::relay::cover_route(server_url, full_cover).is_some()
    {
        if relay.is_none() {
            *relay = Relay::start(server_url.clone(), tok.to_string())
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
#[derive(Default)]
pub(super) struct LinuxShared {
    pub(super) preview: Mutex<Option<Preview>>,
}

#[cfg(target_os = "linux")]
impl LinuxShared {
    pub(super) fn preview(&self) -> Option<Preview> {
        self.preview.locked().clone()
    }
}

#[cfg(target_os = "linux")]
pub(super) struct MprisRoot {
    pub(super) tx: Sender<DesktopAction>,
}

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2")]
impl MprisRoot {
    pub(super) fn raise(&self) {
        let _ = self.tx.send(DesktopAction::ShowWindow);
    }

    pub(super) fn quit(&self) {
        let _ = self.tx.send(DesktopAction::Quit);
    }

    #[zbus(property)]
    pub(super) fn can_quit(&self) -> bool {
        true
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
pub(super) struct MprisPlayer {
    pub(super) tx: Sender<DesktopAction>,
    pub(super) shared: Arc<LinuxShared>,
}

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl MprisPlayer {
    pub(super) fn play(&self) {
        let _ = self.tx.send(DesktopAction::Play);
    }

    pub(super) fn pause(&self) {
        let _ = self.tx.send(DesktopAction::Pause);
    }

    pub(super) fn play_pause(&self) {
        let _ = self.tx.send(DesktopAction::Toggle);
    }

    pub(super) fn stop(&self) {
        let _ = self.tx.send(DesktopAction::Stop);
    }

    pub(super) fn next(&self) {
        let _ = self.tx.send(DesktopAction::Next);
    }

    pub(super) fn previous(&self) {
        let _ = self.tx.send(DesktopAction::Previous);
    }

    pub(super) fn seek(&self, offset: i64) {
        let _ = self
            .tx
            .send(DesktopAction::SeekBy(offset as f64 / 1_000_000.0));
    }

    pub(super) fn set_position(&self, track: zbus::zvariant::ObjectPath<'_>, position: i64) {
        if track.as_str() == MPRIS_TRACK_PATH {
            let _ = self.tx.send(DesktopAction::SeekTo(
                (position as f64 / 1_000_000.0).max(0.0),
            ));
        }
    }

    pub(super) fn open_uri(&self, _uri: String) {}

    #[zbus(property)]
    pub(super) fn playback_status(&self) -> String {
        match self.shared.preview() {
            Some(p) if p.playing => "Playing",
            Some(_) => "Paused",
            None => "Stopped",
        }
        .into()
    }

    #[zbus(property)]
    pub(super) fn metadata(&self) -> std::collections::HashMap<String, zbus::zvariant::OwnedValue> {
        metadata(self.shared.preview().as_ref())
    }

    #[zbus(property)]
    pub(super) fn position(&self) -> i64 {
        self.shared.preview().map_or(0, |p| micros(p.position))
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
            .and_then(|p| p.volume)
            .unwrap_or(0.8)
            .clamp(0.0, 1.0)
    }

    #[zbus(property)]
    pub(super) fn set_volume(&self, value: f64) {
        if value.is_finite() {
            let _ = self
                .tx
                .send(DesktopAction::SetVolume(value.clamp(0.0, 1.0)));
        }
    }

    #[zbus(property)]
    pub(super) fn shuffle(&self) -> bool {
        self.shared
            .preview()
            .and_then(|p| p.shuffle)
            .unwrap_or(false)
    }

    #[zbus(property)]
    pub(super) fn set_shuffle(&self, value: bool) {
        let _ = self.tx.send(DesktopAction::SetShuffle(value));
    }

    #[zbus(property)]
    pub(super) fn loop_status(&self) -> String {
        loop_status(
            self.shared
                .preview()
                .as_ref()
                .and_then(|p| p.repeat.as_deref()),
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
        let _ = self.tx.send(DesktopAction::SetRepeat(mode.into()));
        Ok(())
    }

    #[zbus(property)]
    pub(super) fn can_go_next(&self) -> bool {
        self.shared.preview().is_some_and(|p| p.has_next)
    }

    #[zbus(property)]
    pub(super) fn can_go_previous(&self) -> bool {
        self.shared.preview().is_some_and(|p| p.has_previous)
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
pub(super) async fn announce_mpris(
    connection: &Connection,
    old: Option<&Preview>,
    new: Option<&Preview>,
) {
    let Ok(player) = connection
        .object_server()
        .interface::<_, MprisPlayer>(MPRIS_PATH)
        .await
    else {
        return;
    };
    let emitter: &SignalEmitter<'_> = player.signal_emitter();
    let player = player.get().await;
    let song_changed = match (old, new) {
        (Some(a), Some(b)) => !same_song(a, b),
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
    let vol_pct = |p: Option<&Preview>| {
        (p.and_then(|x| x.volume).unwrap_or(0.8).clamp(0.0, 1.0) * 100.0).round() as i64
    };
    if vol_pct(old) != vol_pct(new) {
        let _ = player.volume_changed(emitter).await;
    }
    if old.and_then(|p| p.shuffle).unwrap_or(false) != new.and_then(|p| p.shuffle).unwrap_or(false)
    {
        let _ = player.shuffle_changed(emitter).await;
    }
    if loop_status(old.and_then(|p| p.repeat.as_deref()))
        != loop_status(new.and_then(|p| p.repeat.as_deref()))
    {
        let _ = player.loop_status_changed(emitter).await;
    }
}
