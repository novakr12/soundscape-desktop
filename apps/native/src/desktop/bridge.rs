use super::*;

#[cfg(target_os = "linux")]
#[derive(Default)]
pub(super) struct PendingTray {
    pub(super) summary: Option<TraySummary>,
    pub(super) accent: Option<Option<u32>>,
}

pub struct DesktopBridge {
    pub(super) rx: Receiver<DesktopAction>,
    pub(super) discord: Arc<Mutex<DiscordState>>,
    pub(super) scrobbler: Arc<Mutex<ScrobblerSettings>>,
    pub(super) scrobble_status: Arc<Mutex<ExternalScrobbleStatus>>,
    pub(super) pending_listens: Arc<Mutex<Vec<Listen>>>,
    pub(super) flush_nudge: Arc<Notify>,
    #[cfg(target_os = "linux")]
    pub(super) shared: Arc<MprisShared>,
    #[cfg(target_os = "linux")]
    pub(super) relay: Option<(Url, String, Relay)>,
    #[cfg(target_os = "linux")]
    pub(super) tray_handle: Arc<OnceLock<Handle<NativeTray>>>,
    #[cfg(target_os = "linux")]
    pub(super) pending_tray: Arc<Mutex<PendingTray>>,
    #[cfg(target_os = "linux")]
    pub(super) dbus_conn: Arc<OnceLock<Connection>>,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub(super) last_tray: TraySummary,
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub(super) last_mpris: Option<Preview>,
}

impl DesktopBridge {
    #[cfg(target_os = "linux")]
    pub fn start(
        dir: PathBuf,
        accent: Option<u32>,
        discord_enabled: bool,
        discord_app_id: Option<String>,
        scrobbling: bool,
        players: BTreeMap<String, bool>,
        fixes: Vec<Fix>,
    ) -> Self {
        let (tx, workers) = start_workers(
            dir,
            discord_enabled,
            discord_app_id,
            scrobbling,
            players,
            fixes,
        );
        let shared = Arc::new(MprisShared::default());
        let tray_handle = Arc::new(OnceLock::new());
        let pending_tray = Arc::new(Mutex::new(PendingTray::default()));
        let dbus_conn = Arc::new(OnceLock::new());

        let mpris_tx = tx.clone();
        let mpris_shared = shared.clone();
        let mpris_slot = dbus_conn.clone();
        soundscape_core::host::async_runtime::spawn(async move {
            match soundscape_core::bus::session().await {
                Ok(connection) => {
                    let identity = MediaIdentity {
                        desktop_entry: "io.github.novakr12.SoundscapeNative",
                        can_quit: true,
                    };
                    register_mpris(
                        &connection,
                        identity,
                        &mpris_shared,
                        desktop_media_handler(mpris_tx),
                    )
                    .await;
                    if let Err(err) = connection.request_name(MPRIS_BUS).await {
                        eprintln!("MPRIS name registration failed ({MPRIS_BUS}): {err}");
                    }
                    let _ = mpris_slot.set(connection);
                }
                Err(err) => {
                    eprintln!("MPRIS unavailable: {err}");
                }
            }
        });

        let tray_tx = tx.clone();
        let tray_slot = tray_handle.clone();
        let tray_pending = pending_tray.clone();
        let icons = soundscape_core::tray::icons(accent);
        soundscape_core::host::async_runtime::spawn(async move {
            soundscape_core::tray::sync_launcher_icon(INSTANCE_BUS, "soundscape-native", accent);
            let tray = NativeTray {
                tx: tray_tx,
                summary: TraySummary::default(),
                icons,
            };
            match tray
                .disable_dbus_name(soundscape_core::autostart::in_flatpak())
                .assume_sni_available(true)
                .spawn()
                .await
            {
                Ok(handle) => {
                    let _ = tray_slot.set(handle.clone());
                    let (pending_summary, pending_accent) = {
                        let mut pending = tray_pending.locked();
                        (pending.summary.take(), pending.accent.take())
                    };
                    if pending_summary.is_some() || pending_accent.is_some() {
                        let icons = pending_accent.map(soundscape_core::tray::icons);
                        handle
                            .update(move |tray: &mut NativeTray| {
                                if let Some(summary) = pending_summary {
                                    tray.summary = summary;
                                }
                                if let Some(icons) = icons {
                                    tray.icons = icons;
                                }
                            })
                            .await;
                    }
                }
                Err(err) => {
                    eprintln!("System tray unavailable: {err}");
                }
            }
        });

        Self {
            rx: workers.rx,
            discord: workers.discord,
            scrobbler: workers.scrobbler,
            scrobble_status: workers.scrobble_status,
            pending_listens: workers.pending_listens,
            flush_nudge: workers.flush_nudge,
            shared,
            relay: None,
            tray_handle,
            pending_tray,
            dbus_conn,
            last_tray: TraySummary::default(),
            last_mpris: None,
        }
    }

    #[cfg(target_os = "windows")]
    pub fn start(
        dir: PathBuf,
        accent: Option<u32>,
        discord_enabled: bool,
        discord_app_id: Option<String>,
        scrobbling: bool,
        players: BTreeMap<String, bool>,
        fixes: Vec<Fix>,
    ) -> Self {
        let (tx, workers) = start_workers(
            dir,
            discord_enabled,
            discord_app_id,
            scrobbling,
            players,
            fixes,
        );
        windows_desktop::start(accent, tx.clone());
        Self {
            rx: workers.rx,
            discord: workers.discord,
            scrobbler: workers.scrobbler,
            scrobble_status: workers.scrobble_status,
            pending_listens: workers.pending_listens,
            flush_nudge: workers.flush_nudge,
            last_tray: TraySummary::default(),
            last_mpris: None,
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    pub fn start(
        dir: PathBuf,
        _accent: Option<u32>,
        discord_enabled: bool,
        discord_app_id: Option<String>,
        scrobbling: bool,
        players: BTreeMap<String, bool>,
        fixes: Vec<Fix>,
    ) -> Self {
        let (_tx, workers) = start_workers(
            dir,
            discord_enabled,
            discord_app_id,
            scrobbling,
            players,
            fixes,
        );
        Self {
            rx: workers.rx,
            discord: workers.discord,
            scrobbler: workers.scrobbler,
            scrobble_status: workers.scrobble_status,
            pending_listens: workers.pending_listens,
            flush_nudge: workers.flush_nudge,
        }
    }

    #[cfg(test)]
    pub fn idle() -> Self {
        Self {
            rx: mpsc::channel().1,
            discord: Arc::default(),
            scrobbler: Arc::new(Mutex::new(ScrobblerSettings {
                dir: PathBuf::new(),
                enabled: false,
                players: BTreeMap::new(),
                fixes: Vec::new(),
                server: None,
                token: None,
                force_retry: false,
            })),
            scrobble_status: Arc::default(),
            pending_listens: Arc::default(),
            flush_nudge: Arc::default(),
            #[cfg(target_os = "linux")]
            shared: Arc::default(),
            #[cfg(target_os = "linux")]
            relay: None,
            #[cfg(target_os = "linux")]
            tray_handle: Arc::default(),
            #[cfg(target_os = "linux")]
            pending_tray: Arc::default(),
            #[cfg(target_os = "linux")]
            dbus_conn: Arc::default(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            last_tray: TraySummary::default(),
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            last_mpris: None,
        }
    }

    pub fn set_discord(&self, enabled: bool, app_id: Option<String>) {
        let mut guard = self.discord.locked();
        guard.enabled = enabled;
        guard.app_id = app_id;
    }

    pub fn set_scrobbler(&self, enabled: bool, players: BTreeMap<String, bool>) {
        let mut guard = self.scrobbler.locked();
        guard.enabled = enabled;
        guard.players = players;
    }

    pub fn scrobbler_status(&self) -> ExternalScrobbleStatus {
        self.scrobble_status.locked().clone()
    }

    pub fn nudge_flush(&self) {
        self.scrobbler.locked().force_retry = true;
        self.flush_nudge.notify_one();
    }

    pub fn listen_queue(&self) -> ListenQueueHandle {
        ListenQueueHandle {
            pending: self.pending_listens.clone(),
            nudge: self.flush_nudge.clone(),
        }
    }

    #[cfg(target_os = "linux")]
    pub fn recolor_launcher(&self, accent: Option<u32>) {
        soundscape_core::tray::schedule_launcher_icon(
            INSTANCE_BUS,
            "soundscape-native",
            accent,
            std::time::Duration::ZERO,
        );
    }

    #[cfg(not(target_os = "linux"))]
    pub fn recolor_launcher(&self, _accent: Option<u32>) {}

    #[cfg(target_os = "linux")]
    pub fn recolor_launcher_debounced(&self, accent: Option<u32>) {
        soundscape_core::tray::schedule_launcher_icon(
            INSTANCE_BUS,
            "soundscape-native",
            accent,
            std::time::Duration::from_millis(400),
        );
    }

    #[cfg(not(target_os = "linux"))]
    pub fn recolor_launcher_debounced(&self, _accent: Option<u32>) {}

    #[cfg(target_os = "linux")]
    pub fn recolor_tray(&self, accent: Option<u32>) {
        self.pending_tray.locked().accent = Some(accent);
        let Some(handle) = self.tray_handle.get().cloned() else {
            return;
        };
        let Some(accent) = self.pending_tray.locked().accent.take() else {
            return;
        };
        let fresh = soundscape_core::tray::icons(accent);
        soundscape_core::host::async_runtime::spawn(async move {
            handle
                .update(move |tray: &mut NativeTray| {
                    tray.icons = fresh;
                })
                .await;
        });
    }

    #[cfg(target_os = "windows")]
    pub fn recolor_tray(&self, accent: Option<u32>) {
        windows_desktop::recolor(accent);
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    pub fn recolor_tray(&self, _accent: Option<u32>) {}

    pub fn shutdown(&mut self) {
        wake_slot().locked().disconnect();
        #[cfg(target_os = "windows")]
        windows_desktop::shutdown();
    }

    fn share_state(&self, preview: Option<&Preview>, server: Option<&Url>, token: Option<&str>) {
        {
            let mut guard = self.discord.locked();
            guard.server = server.cloned();
            guard.token = token.map(str::to_string);
            guard.playing = to_discord_playing(preview);
        }
        {
            let mut guard = self.scrobbler.locked();
            guard.server = server.cloned();
            guard.token = token.map(str::to_string);
        }
    }

    #[cfg(target_os = "linux")]
    pub fn sync(
        &mut self,
        preview: Option<Preview>,
        loved: bool,
        server: Option<&Url>,
        token: Option<&str>,
    ) {
        self.share_state(preview.as_ref(), server, token);

        let next_tray = TraySummary::from_preview(preview.as_ref(), loved);
        if next_tray != self.last_tray {
            if let Some(handle) = self.tray_handle.get().cloned() {
                self.last_tray = next_tray.clone();
                self.pending_tray.locked().summary = None;
                soundscape_core::host::async_runtime::spawn(async move {
                    handle
                        .update(move |tray: &mut NativeTray| {
                            tray.summary = next_tray;
                        })
                        .await;
                });
            } else {
                self.pending_tray.locked().summary = Some(next_tray);
            }
        }

        let next_mpris = preview.map(|p| proxy_cover_preview(p, server, token, &mut self.relay));
        *self.shared.preview.locked() = next_mpris.clone();
        if let Some(seconds) = self.shared.jumped_to(next_mpris.as_ref())
            && let Some(conn) = self.dbus_conn.get().cloned()
        {
            soundscape_core::host::async_runtime::spawn(async move {
                announce_seek(&conn, seconds).await;
            });
        }

        let prev_mpris = self.last_mpris.clone();
        let should_announce = match (prev_mpris.as_ref(), next_mpris.as_ref()) {
            (None, None) => false,
            (Some(a), Some(b)) => {
                !a.same_song(b)
                    || a.playing != b.playing
                    || a.has_next != b.has_next
                    || a.has_previous != b.has_previous
                    || a.shuffle != b.shuffle
                    || a.repeat != b.repeat
                    || (a.volume.unwrap_or(0.8) * 100.0).round()
                        != (b.volume.unwrap_or(0.8) * 100.0).round()
            }
            _ => true,
        };
        if should_announce && let Some(conn) = self.dbus_conn.get().cloned() {
            self.last_mpris = next_mpris.clone();
            soundscape_core::host::async_runtime::spawn(async move {
                announce_mpris(&conn, prev_mpris.as_ref(), next_mpris.as_ref()).await;
            });
        }
    }

    #[cfg(target_os = "windows")]
    pub fn sync(
        &mut self,
        preview: Option<Preview>,
        loved: bool,
        server: Option<&Url>,
        token: Option<&str>,
    ) {
        self.share_state(preview.as_ref(), server, token);
        let next_tray = TraySummary::from_preview(preview.as_ref(), loved);
        if next_tray != self.last_tray {
            self.last_tray = next_tray.clone();
            windows_desktop::update_summary(next_tray);
        }
        let should_publish = match (self.last_mpris.as_ref(), preview.as_ref()) {
            (None, None) => false,
            (Some(a), Some(b)) => {
                !a.same_song(b)
                    || a.playing != b.playing
                    || a.has_next != b.has_next
                    || a.has_previous != b.has_previous
                    || a.shuffle != b.shuffle
                    || a.repeat != b.repeat
                    || (a.position - b.position).abs() > 3.0
            }
            _ => true,
        };
        if should_publish {
            self.last_mpris = preview.clone();
            windows_desktop::publish(preview);
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    pub fn sync(
        &mut self,
        preview: Option<Preview>,
        _loved: bool,
        server: Option<&Url>,
        token: Option<&str>,
    ) {
        self.share_state(preview.as_ref(), server, token);
    }

    pub fn drain(&self) -> Vec<DesktopAction> {
        let mut actions = Vec::new();
        while let Ok(action) = self.rx.try_recv() {
            actions.push(action);
        }
        actions
    }
}

struct Workers {
    rx: Receiver<DesktopAction>,
    discord: Arc<Mutex<DiscordState>>,
    scrobbler: Arc<Mutex<ScrobblerSettings>>,
    scrobble_status: Arc<Mutex<ExternalScrobbleStatus>>,
    pending_listens: Arc<Mutex<Vec<Listen>>>,
    flush_nudge: Arc<Notify>,
}

fn start_workers(
    dir: PathBuf,
    discord_enabled: bool,
    discord_app_id: Option<String>,
    scrobbling: bool,
    players: BTreeMap<String, bool>,
    fixes: Vec<Fix>,
) -> (Sender<DesktopAction>, Workers) {
    let (tx, rx) = mpsc::channel();
    wake_slot().locked().connect(tx.clone());
    let discord = Arc::new(Mutex::new(DiscordState {
        enabled: discord_enabled,
        app_id: discord_app_id,
        ..DiscordState::default()
    }));
    spawn_discord_worker(discord.clone());
    let scrobbler = Arc::new(Mutex::new(ScrobblerSettings {
        dir: dir.clone(),
        enabled: scrobbling,
        players,
        fixes,
        server: None,
        token: None,
        force_retry: false,
    }));
    let scrobble_status = Arc::new(Mutex::new(ExternalScrobbleStatus {
        waiting: Queue::new(&dir).len(),
        ..ExternalScrobbleStatus::default()
    }));
    let pending_listens = Arc::new(Mutex::new(Vec::new()));
    let flush_nudge = Arc::new(Notify::new());
    spawn_scrobbler_worker(
        scrobbler.clone(),
        scrobble_status.clone(),
        pending_listens.clone(),
        flush_nudge.clone(),
    );
    (
        tx,
        Workers {
            rx,
            discord,
            scrobbler,
            scrobble_status,
            pending_listens,
            flush_nudge,
        },
    )
}
