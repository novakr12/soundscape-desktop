use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExternalScrobbleStatus {
    pub listening: Option<(ScrobbleTrack, String)>,
    pub players: Vec<PlayerChoice>,
    pub waiting: usize,
    pub signed_out: bool,
    pub held_back: bool,
}

#[derive(Clone, Debug)]
pub(super) struct ScrobblerSettings {
    pub(super) dir: PathBuf,
    pub(super) enabled: bool,
    pub(super) players: BTreeMap<String, bool>,
    pub(super) fixes: Vec<Fix>,
    pub(super) server: Option<Url>,
    pub(super) token: Option<String>,
    pub(super) force_retry: bool,
}

/// Desktop can pause or switch off scrobbling in the shared settings at any time.
/// A file that can't be read right now keeps the last answer.
pub(super) fn held_back(dir: &Path, before: bool, now: i64) -> bool {
    Config::read(dir).map_or(before, |shared| shared.held_back(now))
}

pub(super) fn epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone)]
pub struct ListenQueueHandle {
    pub(super) pending: Arc<Mutex<Vec<Listen>>>,
    pub(super) nudge: Arc<Notify>,
}

impl ListenQueueHandle {
    pub fn push(&self, listen: Listen) {
        self.pending.locked().push(listen);
        self.nudge.notify_one();
    }
}

pub(super) fn spawn_scrobbler_worker(
    settings: Arc<Mutex<ScrobblerSettings>>,
    status: Arc<Mutex<ExternalScrobbleStatus>>,
    pending: Arc<Mutex<Vec<Listen>>>,
    nudge: Arc<Notify>,
) {
    soundscape_core::host::async_runtime::spawn(async move {
        let mut engine = Engine::default();
        let mut retry_after: Option<Instant> = None;
        let mut was_signed_out = false;
        let mut paused = false;
        let mut last_creds: Option<(Url, String)> = None;
        #[cfg(target_os = "linux")]
        let mut connection: Option<Connection> = None;

        loop {
            let mut forced_flush = false;
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                _ = nudge.notified() => {
                    forced_flush = true;
                }
            }

            let (cfg, retry_clicked) = {
                let mut guard = settings.locked();
                let retry = std::mem::take(&mut guard.force_retry);
                (guard.clone(), retry)
            };
            let current_creds = cfg.server.clone().zip(cfg.token.clone());
            if current_creds != last_creds {
                last_creds = current_creds.clone();
                was_signed_out = false;
                retry_after = None;
            }
            if retry_clicked {
                was_signed_out = false;
                retry_after = None;
            } else if forced_flush {
                retry_after = None;
            }

            #[cfg(target_os = "linux")]
            let raw_players: Vec<ExternalPlayer> = {
                if connection.is_none() {
                    connection = soundscape_core::bus::session().await.ok();
                }
                match &connection {
                    Some(bus) => match mpris::players(bus).await {
                        Ok(found) => found,
                        Err(_) => {
                            if bus.is_closed() {
                                soundscape_core::bus::reset(bus).await;
                            }
                            connection = None;
                            Vec::new()
                        }
                    },
                    None => Vec::new(),
                }
            };
            #[cfg(target_os = "windows")]
            let raw_players: Vec<ExternalPlayer> = mpris::windows_players().await;
            #[cfg(not(any(target_os = "linux", target_os = "windows")))]
            let raw_players: Vec<ExternalPlayer> = Vec::new();

            let found: Vec<ExternalPlayer> = raw_players
                .into_iter()
                .map(|mut player| {
                    player.snapshot.track = player
                        .snapshot
                        .track
                        .map(|track| fixes::apply(&cfg.fixes, track));
                    player
                })
                .collect();

            let allowed = |id: &str| scrobbler::enabled(&cfg.players, id);
            let active: Vec<_> = found
                .iter()
                .filter(|player| allowed(&player.id))
                .map(|player| player.snapshot.clone())
                .collect();

            paused = held_back(&cfg.dir, paused, now_seconds());
            let counting = cfg.enabled && !paused;
            let mut events = engine.update(epoch_ms(), if counting { &active } else { &[] });
            if scrobbler::desktop_counts(&cfg.dir) {
                events.clear();
            }
            let queue = Queue::new(&cfg.dir);
            let mut scrobbled = false;

            for event in events {
                match event {
                    Event::NowPlaying { player, track } => {
                        if let Some((server, token)) = current_creds.clone() {
                            let name = found
                                .iter()
                                .find(|p| p.id == player)
                                .map(|p| p.name.clone())
                                .unwrap_or(player);
                            soundscape_core::host::async_runtime::spawn(async move {
                                let _ = submit::now_playing(&server, &token, &track, &name).await;
                            });
                        }
                    }
                    Event::Scrobble {
                        player,
                        track,
                        listened_at,
                    } => {
                        let name = found
                            .iter()
                            .find(|p| p.id == player)
                            .map(|p| p.name.clone())
                            .unwrap_or(player);
                        if let Err(err) = queue.push(Listen {
                            listened_at,
                            track,
                            player: name,
                        }) {
                            eprintln!("Couldn't keep a play to send later: {err}");
                        }
                        scrobbled = true;
                    }
                }
            }

            let queued = std::mem::take(&mut *pending.locked());
            for listen in queued {
                if let Err(err) = queue.push(listen) {
                    eprintln!("Couldn't keep a play to send later: {err}");
                }
                scrobbled = true;
            }

            let due = if was_signed_out {
                retry_clicked || retry_after.is_none_or(|at| Instant::now() >= at)
            } else {
                scrobbled
                    || forced_flush
                    || retry_clicked
                    || retry_after.is_none_or(|at| Instant::now() >= at)
            };
            if due
                && !queue.is_empty()
                && let Some((server, token)) = current_creds.as_ref()
            {
                match scrobbler::flush_queue(&cfg.dir, server, token).await {
                    Ok(_) => {
                        was_signed_out = false;
                        retry_after = None;
                    }
                    Err(Failure::Offline | Failure::Refused(_)) => {
                        retry_after = Some(Instant::now() + Duration::from_secs(60))
                    }
                    Err(Failure::SignedOut) => {
                        was_signed_out = true;
                        retry_after = Some(Instant::now() + Duration::from_secs(300));
                    }
                }
            }

            let next_status = ExternalScrobbleStatus {
                listening: if counting {
                    scrobbler::listening(&found, allowed)
                } else {
                    None
                },
                players: found
                    .iter()
                    .map(|p| PlayerChoice {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        enabled: allowed(&p.id),
                    })
                    .collect(),
                waiting: queue.len(),
                signed_out: was_signed_out,
                held_back: paused,
            };
            *status.locked() = next_status;
        }
    });
}
