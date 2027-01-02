use crate::AppState;
use crate::config::try_lock_beside;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use crate::host::async_runtime::JoinHandle;
use crate::host::{AppHandle, Manager};
use crate::mpris::{self, Player};
use crate::queue::Queue;
use crate::scrobble::Track;
#[cfg(any(target_os = "linux", target_os = "windows"))]
use crate::scrobble::{Engine, Event};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use crate::submit::Listen;
use crate::submit::{self, BATCH, Failure};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const EVERY: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerChoice {
    pub id: String,
    pub name: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub scrobbling: bool,
    pub connected: bool,
    pub listening: Option<(Track, String)>,
    pub original: Option<Track>,
    pub counted: bool,
    pub paused_minutes: Option<u64>,
    pub players: Vec<PlayerChoice>,
    pub waiting: usize,
    pub signed_out: bool,
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn enabled(players: &std::collections::BTreeMap<String, bool>, id: &str) -> bool {
    players
        .get(id)
        .copied()
        .unwrap_or_else(|| mpris::on_by_default(id))
}

pub fn listening(found: &[Player], allowed: impl Fn(&str) -> bool) -> Option<(Track, String)> {
    found
        .iter()
        .filter(|player| allowed(&player.id) && player.snapshot.playing)
        .find_map(|player| {
            player
                .snapshot
                .track
                .clone()
                .map(|track| (track, player.name.clone()))
        })
}

fn desktop_turn(dir: &Path) -> PathBuf {
    dir.join("counting")
}

// Shared file lock between soundscape-desktop and soundscape-native so both apps
// don't double-scrobble the same MPRIS/SMTC player.
pub fn desktop_counts(dir: &Path) -> bool {
    try_lock_beside(&desktop_turn(dir)).is_err()
}

static SENDING: AtomicBool = AtomicBool::new(false);

struct SendingGuard;

impl Drop for SendingGuard {
    fn drop(&mut self) {
        SENDING.store(false, Ordering::Release);
    }
}

pub async fn flush_queue(dir: &Path, server: &Url, token: &str) -> Result<usize, Failure> {
    let queue = Queue::new(dir);
    if SENDING.swap(true, Ordering::AcqRel) {
        return Ok(0);
    }
    let _guard = SendingGuard;
    let Ok(_other_app) = try_lock_beside(&dir.join("sending")) else {
        return Ok(0);
    };
    let mut sent = 0usize;
    loop {
        let batch = queue.first(BATCH);
        if batch.is_empty() {
            return Ok(sent);
        }
        match submit::listens(server, token, &batch).await {
            Ok(()) => sent += batch.len(),
            // Drop malformed 400 batches instead of retrying them forever.
            Err(Failure::Refused(400)) => {}
            Err(Failure::Refused(status)) => return Err(Failure::Refused(status)),
            Err(Failure::SignedOut) => return Err(Failure::SignedOut),
            Err(Failure::Offline) => return Err(Failure::Offline),
        }
        if let Err(error) = queue.drop_sent(&batch) {
            eprintln!("Couldn't update the waiting listens: {error}");
            return Ok(sent);
        }
    }
}

pub async fn send_waiting(app: &AppHandle) -> Result<usize, Failure> {
    let state = app.state::<AppState>();
    let config = state.config();
    let (Some(server), Some(token)) = (
        config.server.as_deref().and_then(|s| Url::parse(s).ok()),
        config.token,
    ) else {
        return Ok(0);
    };
    match flush_queue(&state.dir, &server, &token).await {
        Err(Failure::SignedOut) => {
            state.set_signed_out(true);
            Err(Failure::SignedOut)
        }
        other => other,
    }
}

pub fn focus(
    found: &[Player],
    allowed: impl Fn(&str) -> bool,
    last: Option<&str>,
) -> Option<Player> {
    found
        .iter()
        .find(|player| {
            allowed(&player.id) && player.snapshot.playing && player.snapshot.track.is_some()
        })
        .or_else(|| {
            found
                .iter()
                .find(|player| Some(player.id.as_str()) == last && player.snapshot.track.is_some())
        })
        .cloned()
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
pub async fn run(app: AppHandle) {
    let mut engine = Engine::default();
    let mut last_focus: Option<String> = None;
    let mut turn: Option<std::fs::File> = None;
    #[cfg(target_os = "linux")]
    let mut connection: Option<zbus::Connection> = None;
    let mut retry_after: Option<Instant> = None;
    let mut sending: Option<JoinHandle<Result<usize, Failure>>> = None;
    loop {
        tokio::time::sleep(EVERY).await;
        let state = app.state::<AppState>();
        let config = state.config();
        let queue = Queue::new(&state.dir);

        #[cfg(target_os = "linux")]
        let found = {
            if connection.is_none() {
                connection = crate::bus::session().await.ok();
            }
            match &connection {
                Some(bus) => match mpris::players(bus).await {
                    Ok(found) => found,
                    Err(_) => {
                        if bus.is_closed() {
                            crate::bus::reset(bus).await;
                        }
                        connection = None;
                        Vec::new()
                    }
                },
                None => Vec::new(),
            }
        };
        #[cfg(target_os = "windows")]
        let found = mpris::windows_players().await;
        let allowed = |id: &str| enabled(&config.players, id);
        let now = crate::config::now_seconds();
        if config.paused_until.is_some() && config.paused_minutes(now).is_none() {
            state.update(|config| config.paused_until = None);
        }
        let original = if config.sending(now) {
            listening(&found, allowed).map(|(track, _)| track)
        } else {
            None
        };
        let found: Vec<Player> = found
            .into_iter()
            .map(|mut player| {
                player.snapshot.track = player
                    .snapshot
                    .track
                    .map(|track| crate::fixes::apply(&config.fixes, track));
                player
            })
            .collect();
        let active: Vec<_> = found
            .iter()
            .filter(|player| allowed(&player.id))
            .map(|player| player.snapshot.clone())
            .collect();
        if !config.connected() {
            turn = None;
        } else if turn.is_none() {
            turn = try_lock_beside(&desktop_turn(&state.dir)).ok().flatten();
        }
        let running = config.sending(now);
        let focused = focus(&found, allowed, last_focus.as_deref());
        last_focus = focused.as_ref().map(|player| player.id.clone());
        state.set_mini(focused.and_then(|player| {
            Some(crate::mini::Source {
                track: player.snapshot.track?,
                bus: player.bus,
                name: player.name,
                art: player.art,
                playing: player.snapshot.playing,
                position_ms: player.snapshot.position_ms,
            })
        }));
        if let Some(track) = state.take_skip_request()
            && engine.skip(&track)
        {
            state.set_skipped(Some(track));
        }
        let events = engine.update(now_ms(), if running { &active } else { &[] });
        let server = config
            .server
            .as_deref()
            .and_then(|server| Url::parse(server).ok());
        let token = config.token.clone();

        let mut scrobbled = false;
        for event in events {
            match event {
                Event::NowPlaying { player, track } => {
                    if let (Some(server), Some(token)) = (server.clone(), token.clone()) {
                        let name = found
                            .iter()
                            .find(|p| p.id == player)
                            .map(|p| p.name.clone())
                            .unwrap_or(player);
                        crate::host::async_runtime::spawn(async move {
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
                    if let Err(error) = queue.push(Listen {
                        listened_at,
                        track,
                        player: name,
                    }) {
                        eprintln!("Couldn't keep a play to send later: {error}");
                    }
                    scrobbled = true;
                }
            }
        }

        if let Some(done) = sending.take_if(|task| task.is_finished()) {
            match done.await {
                Ok(Err(Failure::Offline | Failure::Refused(_))) => {
                    retry_after = Some(Instant::now() + RETRY);
                }
                Ok(Ok(sent)) if sent > 0 => {
                    retry_after = None;
                    let app = app.clone();
                    crate::host::async_runtime::spawn(
                        async move { crate::today::check(&app).await },
                    );
                }
                _ => retry_after = None,
            }
        }
        let due = scrobbled || retry_after.is_none_or(|at| Instant::now() >= at);
        if due && sending.is_none() && !state.signed_out() && !queue.is_empty() {
            let app = app.clone();
            sending = Some(crate::host::async_runtime::spawn(async move {
                send_waiting(&app).await
            }));
        }
        let signed_out = state.signed_out();
        let now_listening = if running {
            listening(&found, allowed)
        } else {
            None
        };

        let status = Status {
            scrobbling: config.scrobbling,
            connected: config.connected(),
            counted: now_listening
                .as_ref()
                .is_some_and(|(track, _)| engine.counted(track)),
            listening: now_listening,
            paused_minutes: config.paused_minutes(now),
            original,
            players: found
                .iter()
                .map(|p| PlayerChoice {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    enabled: allowed(&p.id),
                })
                .collect(),
            waiting: queue.len(),
            signed_out,
        };
        if state.set_status(status) {
            crate::tray::refresh(&app);
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn run(app: AppHandle) {
    let mut retry_after: Option<Instant> = None;
    loop {
        tokio::time::sleep(EVERY).await;
        let state = app.state::<AppState>();
        let mut config = state.config();
        let queue = Queue::new(&state.dir);
        let now = crate::config::now_seconds();
        if config.paused_until.is_some() && config.paused_minutes(now).is_none() {
            config = state.update(|config| config.paused_until = None);
        }
        let due = retry_after.is_none_or(|at| Instant::now() >= at);
        if due && !state.signed_out() && !queue.is_empty() {
            match send_waiting(&app).await {
                Err(Failure::Offline | Failure::Refused(_)) => {
                    retry_after = Some(Instant::now() + RETRY);
                }
                Ok(sent) if sent > 0 => {
                    retry_after = None;
                    let app = app.clone();
                    crate::host::async_runtime::spawn(
                        async move { crate::today::check(&app).await },
                    );
                }
                _ => retry_after = None,
            }
        }
        let status = Status {
            scrobbling: config.scrobbling,
            connected: config.connected(),
            counted: false,
            listening: None,
            paused_minutes: config.paused_minutes(now),
            original: None,
            players: Vec::new(),
            waiting: queue.len(),
            signed_out: state.signed_out(),
        };
        if state.set_status(status) {
            crate::tray::refresh(&app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scrobble::Snapshot;
    use std::collections::BTreeMap;

    fn player(id: &str, playing: bool) -> Player {
        Player {
            id: id.into(),
            name: id.to_uppercase(),
            bus: format!("org.mpris.MediaPlayer2.{id}"),
            art: None,
            snapshot: Snapshot {
                player: id.into(),
                playing,
                track: Some(Track {
                    artist: "A".into(),
                    title: format!("from {id}"),
                    album: None,
                    length_ms: None,
                }),
                position_ms: None,
            },
        }
    }

    #[test]
    fn the_mini_player_follows_the_playing_player_and_stays_on_a_paused_one() {
        let everyone = |_: &str| true;
        let both = vec![player("spotify", false), player("strawberry", true)];
        assert_eq!(focus(&both, everyone, None).unwrap().id, "strawberry");
        let paused = vec![player("spotify", false), player("strawberry", false)];
        assert_eq!(
            focus(&paused, everyone, Some("strawberry")).unwrap().id,
            "strawberry"
        );
        assert_eq!(focus(&paused, everyone, None), None);
        assert_eq!(focus(&paused, everyone, Some("gone")), None);
        let only_browsers = |id: &str| id != "firefox";
        assert_eq!(focus(&[player("firefox", true)], only_browsers, None), None);
    }

    #[test]
    fn native_leaves_counting_to_desktop_while_it_runs() {
        let dir = std::env::temp_dir().join(format!("soundscape-turn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!desktop_counts(&dir));
        let turn = try_lock_beside(&desktop_turn(&dir)).unwrap();
        assert!(desktop_counts(&dir));
        drop(turn);
        assert!(!desktop_counts(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn your_choices_win_over_the_defaults() {
        let mut choices = BTreeMap::new();
        assert!(enabled(&choices, "spotify"));
        assert!(!enabled(&choices, "firefox"));
        choices.insert("firefox".to_string(), true);
        choices.insert("spotify".to_string(), false);
        assert!(enabled(&choices, "firefox"));
        assert!(!enabled(&choices, "spotify"));
    }

    #[test]
    fn shows_the_first_allowed_player_that_is_playing() {
        let found = vec![
            player("firefox", true),
            player("rhythmbox", false),
            player("spotify", true),
        ];
        let choices = BTreeMap::new();
        let (track, name) = listening(&found, |id| enabled(&choices, id)).unwrap();
        assert_eq!(
            (track.title.as_str(), name.as_str()),
            ("from spotify", "SPOTIFY")
        );
        assert_eq!(listening(&found[..2], |id| enabled(&choices, id)), None);
    }
}
