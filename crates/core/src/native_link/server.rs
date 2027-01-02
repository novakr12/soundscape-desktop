use super::*;

pub(super) static LAST_REPORT: Mutex<Option<String>> = Mutex::new(None);

pub(super) static RUN_WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

static REPORTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

static REPORT_WAITING: AtomicBool = AtomicBool::new(false);

pub(super) static VOLUME_SAVE: AtomicU64 = AtomicU64::new(0);

pub(super) static EQ_SAVE: AtomicU64 = AtomicU64::new(0);

pub(super) const IDLE_EVERY: Duration = Duration::from_secs(5);

pub(super) const VOLUME_SAVE_AFTER: Duration = Duration::from_millis(300);

pub(crate) fn wake() {
    RUN_WAKE.notify_one();
}

pub(super) fn reset_report() {
    *LAST_REPORT.locked() = None;
}

pub fn report(app: &AppHandle) {
    if !in_use(app) {
        reset_report();
        return;
    }
    let Some(snapshot) = settled(app) else {
        return;
    };
    let json = report_json(
        &device_id(app),
        &device_name(),
        snapshot.as_ref(),
        current_volume(),
    );
    {
        let mut last = LAST_REPORT.locked();
        if last.as_deref() == Some(json.as_str()) {
            return;
        }
        *last = Some(json.clone());
    }
    app.host().eval(MAIN, report_script(&json));
}

pub fn report_soon(app: &AppHandle) {
    let app = app.clone();
    async_runtime::spawn(async move {
        tokio::time::sleep(REPORT_AFTER).await;
        report(&app);
        report_to_server(&app).await;
    });
}

pub(super) fn save_volume_later(app: &AppHandle) {
    let ticket = VOLUME_SAVE.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    let app = app.clone();
    async_runtime::spawn(async move {
        tokio::time::sleep(VOLUME_SAVE_AFTER).await;
        if VOLUME_SAVE.load(Ordering::Relaxed) != ticket {
            return;
        }
        let percent = volume_percent(volume());
        let state = app.state::<AppState>();
        if state.config().volume != Some(percent) {
            state.update(|config| config.volume = Some(percent));
        }
        report(&app);
        report_to_server(&app).await;
    });
}

pub(super) fn save_equalizer_later(app: &AppHandle, eq: Equalizer) {
    let ticket = EQ_SAVE.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    let app = app.clone();
    let saved = eq.to_saved();
    async_runtime::spawn(async move {
        tokio::time::sleep(VOLUME_SAVE_AFTER).await;
        if EQ_SAVE.load(Ordering::Relaxed) != ticket {
            return;
        }
        let state = app.state::<AppState>();
        if state.config().equalizer != Some(saved) {
            state.update(|config| config.equalizer = Some(saved));
        }
    });
}

pub async fn report_to_server(app: &AppHandle) {
    if REPORT_WAITING.swap(true, Ordering::AcqRel) {
        return;
    }
    let _one_at_a_time = REPORTING.lock().await;
    REPORT_WAITING.store(false, Ordering::Release);
    if !wanted(app) {
        return;
    }
    let Some((server, token)) = crate::server::credentials(app) else {
        return;
    };
    let Some(snapshot) = settled(app) else {
        return;
    };
    let json = report_json(
        &device_id(app),
        &device_name(),
        snapshot.as_ref(),
        current_volume(),
    );
    let Ok(body) = serde_json::from_str::<Value>(&json) else {
        return;
    };
    let Ok(address) = crate::server::address(&server, "/api/devices") else {
        return;
    };
    let _ = crate::server::answer(crate::server::client().post(address).json(&body), &token).await;
}

#[derive(Deserialize)]
pub(super) struct Taken {
    #[serde(default)]
    pub(super) commands: Vec<Value>,
}

pub(super) async fn take_commands(app: &AppHandle) {
    let Some((server, token)) = crate::server::credentials(app) else {
        return;
    };
    let Ok(address) = crate::server::address(&server, "/api/devices/take") else {
        return;
    };
    let request = crate::server::client()
        .post(address)
        .json(&json!({ "id": device_id(app) }));
    let Ok(response) = crate::server::answer(request, &token).await else {
        return;
    };
    let Ok(taken) = response.json::<Taken>().await else {
        return;
    };
    for command in taken.commands {
        if let Ok(asked) = serde_json::from_value::<Asked>(command) {
            from_page(app, asked);
        }
    }
}

pub fn command_for_me(event: &str, data: &str, id: &str) -> bool {
    event == "command"
        && serde_json::from_str::<Value>(data)
            .ok()
            .and_then(|value| value.get("to").and_then(Value::as_str).map(str::to_string))
            .is_some_and(|to| to == id)
}

pub(super) fn sleep_key(sleep: Option<&SleepSnapshot>) -> Option<String> {
    match sleep {
        Some(SleepSnapshot::AfterSong) => Some("song".into()),
        Some(SleepSnapshot::Remaining(left)) => {
            Some(format!("time:{}", (left / 60.0).ceil() as i64))
        }
        None => None,
    }
}

pub type ChangeKey = (
    String,
    Option<String>,
    Option<String>,
    bool,
    bool,
    String,
    i64,
    Option<String>,
    Option<String>,
    Vec<String>,
);

pub fn change_key(snapshot: Option<&Snapshot>) -> Option<ChangeKey> {
    snapshot.map(|now| {
        (
            now.track.track_id.clone(),
            now.track.album.clone(),
            now.track.cover.clone(),
            now.playing,
            now.loading,
            format!(
                "{}{}",
                now.repeat,
                if now.shuffle { "+shuffle" } else { "" }
            ),
            (now.volume * 100.0).round() as i64,
            sleep_key(now.sleep.as_ref()),
            now.transcoding.clone(),
            now.up_next
                .iter()
                .map(|next| next.track_id.clone())
                .collect(),
        )
    })
}

pub(super) const MAX_ASKED: usize = 500;

pub async fn run(app: AppHandle) {
    restore(&app);
    async_runtime::spawn(stream_spectrum(app.clone()));
    let mut since_heartbeat = HEARTBEAT;
    let mut since_queue_save = Duration::ZERO;
    let mut told = None;
    let mut asked: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut refilled_after: Option<String> = None;
    let mut last_player_gen = current_player_gen();
    let mut played: VecDeque<String> = VecDeque::new();
    loop {
        let player_gen = current_player_gen();
        if player_gen != last_player_gen {
            last_player_gen = player_gen;
            refilled_after = None;
        }
        let autoplay = app.state::<AppState>().config().autoplay;
        let current_snapshot = settled(&app).flatten();
        if let Some(ref now) = current_snapshot {
            remember_played(&mut played, &now.track.track_id);
        }
        let low = current_snapshot
            .as_ref()
            .filter(|now| needs_more(now, autoplay))
            .filter(|now| refilled_after.as_deref() != Some(now.track.track_id.as_str()));
        if let Some(now) = low {
            let seed_track_id = now.track.track_id.clone();
            refilled_after = Some(seed_track_id.clone());
            let radio_gen = next_radio_gen();
            async_runtime::spawn(keep_going(
                app.clone(),
                radio_body(now, &played),
                player_gen,
                radio_gen,
                seed_track_id,
            ));
        }
        let missing = current_snapshot
            .as_ref()
            .filter(|now| now.track.album.is_none() || now.track.cover.is_none())
            .map(|now| now.track.track_id.clone());
        if let Some(track_id) = missing
            && !asked.contains(&track_id)
        {
            if asked.len() >= MAX_ASKED {
                asked.clear();
            }
            asked.insert(track_id.clone());
            async_runtime::spawn(find_album(app.clone(), track_id));
        }
        let now = settled(&app).map(|snapshot| change_key(snapshot.as_ref()));
        let changed = now.as_ref().is_some_and(|key| *key != told);
        let save_due = changed
            || (since_queue_save >= SAVE_QUEUE_EVERY
                && current_snapshot.as_ref().is_some_and(|s| s.playing));
        if save_due && active(&app) {
            since_queue_save = Duration::ZERO;
            save_now(&app);
        }
        let due = now
            .as_ref()
            .is_some_and(|now| since_heartbeat >= HEARTBEAT || *now != told);
        if let (true, Some(now)) = (due, now) {
            since_heartbeat = Duration::ZERO;
            told = now;
            let app = app.clone();
            async_runtime::spawn(async move { report_to_server(&app).await });
        }
        tokio::select! {
            _ = tokio::time::sleep(if in_use(&app) { EVERY } else { IDLE_EVERY }) => {}
            _ = RUN_WAKE.notified() => {}
        }
        since_heartbeat += EVERY;
        since_queue_save += EVERY;
        if active(&app) {
            report(&app);
        }
    }
}

pub(super) async fn stream_spectrum(app: AppHandle) {
    const WAITING: Duration = Duration::from_millis(250);
    let mut last: Option<Vec<f32>> = None;
    loop {
        let now = spectrum(&app);
        if now != last {
            if now.is_some() != last.is_some() {
                crate::mini::wake();
            }
            if app.host().is_visible(MAIN) {
                app.host().eval(MAIN, spectrum_script(now.as_deref()));
            }
            last = now;
        }
        let wait = if last.is_some() {
            native::SPECTRUM_TICK
        } else if active(&app) {
            WAITING
        } else {
            EVERY
        };
        tokio::time::sleep(wait).await;
    }
}
