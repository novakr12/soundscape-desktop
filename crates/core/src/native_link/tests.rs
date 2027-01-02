use super::*;

fn track(id: &str) -> Track {
    Track {
        track_id: id.into(),
        song_id: Some(format!("nd-{id}")),
        title: format!("Song {id}"),
        artist: "Band".into(),
        album: Some("Album".into()),
        album_id: None,
        cover: Some("/api/navidrome/cover/al-1".into()),
        gain: None,
        duration: Some(200.0),
        local_path: None,
    }
}

#[test]
fn asks_for_more_songs_only_near_the_end_with_autoplay_on() {
    let snapshot = |left: usize, repeat: &str| Snapshot {
        track: track("now"),
        playing: true,
        loading: false,
        time: 10.0,
        duration: Some(200.0),
        volume: 0.8,
        repeat: repeat.into(),
        shuffle: false,
        sleep: None,
        up_next: (0..left).map(|at| track(&format!("next{at}"))).collect(),
        server_unreachable: false,
        songs_failed: false,
        transcoding: None,
    };
    assert!(needs_more(&snapshot(0, "off"), true));
    assert!(needs_more(&snapshot(2, "off"), true));
    assert!(!needs_more(&snapshot(3, "off"), true));
    assert!(!needs_more(&snapshot(0, "off"), false));
    assert!(!needs_more(&snapshot(0, "all"), true));
    let mut played = VecDeque::new();
    remember_played(&mut played, "earlier");
    remember_played(&mut played, "now");
    remember_played(&mut played, "now");
    let body = radio_body(&snapshot(2, "off"), &played);
    assert_eq!(body["trackId"], "now");
    assert_eq!(body["continuing"], true);
    assert_eq!(body["exclude"], json!(["nd-now", "nd-next0", "nd-next1"]));
    assert_eq!(
        body["skipTracks"],
        json!(["earlier", "now", "now", "next0", "next1"])
    );
}

#[test]
fn asks_the_server_about_a_song_by_its_id() {
    assert_eq!(
        track_path("massive-attack-teardrop"),
        "/api/listen/massive-attack-teardrop"
    );
    assert_eq!(track_path("a b/c?"), "/api/listen/a%20b%2Fc%3F");
}

#[test]
fn reads_what_the_page_asks_for() {
    assert_eq!(
        asked(r#"soundscape-native {"do":"hello"}"#),
        Some(Asked::Hello)
    );
    assert_eq!(
        asked(r#"soundscape-native {"do":"seek","time":42.5}"#),
        Some(Asked::Seek { time: 42.5 })
    );
    let take = asked(
        r#"soundscape-native {"do":"take","tracks":[{"trackId":"a","title":"A","artist":"B","albumHref":"/album/x","duration":180}],"position":0,"time":3,"playing":true}"#,
    );
    let Some(Asked::Take {
        tracks,
        position,
        time,
        playing,
    }) = take
    else {
        panic!("take");
    };
    assert_eq!((tracks.len(), position, time, playing), (1, 0, 3.0, true));
    assert_eq!(tracks[0].duration, Some(180.0));
    assert_eq!(
        asked(r#"soundscape-native {"do":"enqueue","track":{"trackId":"a","title":"A","artist":"B"},"next":true}"#)
            .map(|asked| matches!(asked, Asked::Enqueue { next: true, .. })),
        Some(true)
    );
    assert_eq!(asked(r#"soundscape-native {"do":"dance"}"#), None);
    assert_eq!(
        asked(r#"soundscape-native {"do":"hello","settings":{"volume":0.5}}"#),
        Some(Asked::Hello)
    );
    assert_eq!(
        asked(r#"soundscape-native {"do":"seek","time":3,"settings":null}"#),
        Some(Asked::Seek { time: 3.0 })
    );
    assert_eq!(asked(r#"something else {"do":"play"}"#), None);
}

#[test]
fn reports_like_the_phone_does() {
    let now = Snapshot {
        track: track("a"),
        playing: true,
        loading: false,
        time: 12.0,
        duration: Some(200.0),
        volume: 0.6,
        repeat: "all".into(),
        shuffle: true,
        sleep: Some(SleepSnapshot::Remaining(120.0)),
        up_next: vec![track("b")],
        server_unreachable: false,
        songs_failed: false,
        transcoding: None,
    };
    let report: Value =
        serde_json::from_str(&report_json("abcdefgh12", "Desktop app", Some(&now), 0.8)).unwrap();
    assert_eq!(report["kind"], "desktop");
    assert_eq!(report["state"]["playing"], true);
    assert_eq!(report["state"]["loading"], false);
    assert_eq!(report["state"]["track"]["trackId"], "a");
    assert_eq!(report["state"]["track"]["songId"], "nd-a");
    assert_eq!(report["state"]["upNext"][0]["title"], "Song b");
    assert_eq!(report["state"]["repeat"], "all");
    assert_eq!(report["state"]["shuffle"], true);
    assert_eq!(report["state"]["sleep"]["kind"], "time");
    assert_eq!(report["state"]["sleep"]["left"], 120.0);
    let buffering = Snapshot {
        loading: true,
        ..now.clone()
    };
    let loading_report: Value = serde_json::from_str(&report_json(
        "abcdefgh12",
        "Desktop app",
        Some(&buffering),
        0.8,
    ))
    .unwrap();
    assert_eq!(loading_report["state"]["playing"], true);
    assert_eq!(loading_report["state"]["loading"], true);
    let idle: Value =
        serde_json::from_str(&report_json("abcdefgh12", "Desktop app", None, 0.5)).unwrap();
    assert_eq!(idle["state"]["track"], Value::Null);
    assert_eq!(idle["state"]["playing"], false);
    assert_eq!(idle["state"]["loading"], false);
    assert_eq!(idle["state"]["volume"], 0.5);
    assert_eq!(idle["state"]["sleep"], Value::Null);
    assert!(report_script("{}").contains("soundscapeNativeReport"));
}

#[test]
fn follows_the_page_player_settings() {
    let page: PageSettings =
        serde_json::from_str(r#"{"volume":0.35,"muted":false,"levelling":false,"crossfade":6}"#)
            .unwrap();
    let now = Settings::DEFAULT.with(page);
    assert_eq!(now.volume, 0.35);
    assert!(now.volume_known);
    assert!(!now.levelling);
    assert_eq!(now.crossfade, 6.0);
    let odd: PageSettings = serde_json::from_str(r#"{"volume":null,"crossfade":5}"#).unwrap();
    let kept = now.with(odd);
    assert_eq!(kept.volume, 0.35);
    assert_eq!(kept.crossfade, 0.0);
    assert!(kept.levelling);
    let lowered = kept.with_volume(0.1);
    let stale: PageSettings = serde_json::from_str(
        r##"{"volume":1.0,"muted":true,"levelling":false,"crossfade":4,"visualizer":false,"accent":"#8B5CF6"}"##,
    )
    .unwrap();
    let reopened = lowered.with(stale);
    assert_eq!(reopened.volume, 0.1);
    assert!(!reopened.muted);
    assert!(reopened.volume_known);
    assert!(!reopened.levelling);
    assert_eq!(reopened.crossfade, 4.0);
    assert!(!reopened.visualizer.on);
    assert_eq!(reopened.accent, 0x8b5cf6);
    assert_eq!(volume_from_percent(volume_percent(0.1)), 0.1);
    assert_eq!(volume_percent(1.5), 100);
    assert_eq!(volume_from_percent(150), 1.0);
    assert_eq!(
        carried(r#"soundscape-native {"do":"hello","settings":{"volume":0.5,"muted":true,"levelling":true,"crossfade":0}}"#)
            .map(|page| (page.volume, page.muted)),
        Some((Some(0.5), true))
    );
    assert_eq!(carried(r#"soundscape-native {"do":"hello"}"#), None);
    assert_eq!(now.accent, DEFAULT_ACCENT);
    let accent = |json: &str| {
        Settings::DEFAULT
            .with(serde_json::from_str(json).unwrap())
            .accent
    };
    assert_eq!(accent(r##"{"accent":"#8B5CF6"}"##), 0x8b5cf6);
    assert_eq!(accent(r#"{"accent":"purple"}"#), DEFAULT_ACCENT);
    assert_eq!(accent(r##"{"accent":"#12345"}"##), DEFAULT_ACCENT);
    assert_eq!(accent(r#"{"accent":null}"#), DEFAULT_ACCENT);
    assert_eq!(icon_accent(true, 0x8b5cf6), Some(0x8b5cf6));
    assert_eq!(icon_accent(false, 0x8b5cf6), None);
    assert_eq!(icon_accent(true, DEFAULT_ACCENT), None);
    assert_eq!(
        effective_tray_accent(true, Some(0x8b5cf6), true, true, Some(0xe03c3c)),
        Some(0xe03c3c)
    );
    assert_eq!(
        effective_tray_accent(true, Some(0x8b5cf6), true, true, Some(DEFAULT_ACCENT)),
        None
    );
    assert_eq!(
        effective_tray_accent(true, Some(0x8b5cf6), true, false, Some(0xe03c3c)),
        Some(0x8b5cf6)
    );
    assert_eq!(
        effective_tray_accent(true, Some(0x8b5cf6), false, true, Some(0xe03c3c)),
        Some(0x8b5cf6)
    );
    assert_eq!(
        effective_tray_accent(true, None, true, true, Some(0xe03c3c)),
        Some(0xe03c3c)
    );
    assert_eq!(
        effective_tray_accent(false, Some(0x8b5cf6), true, true, Some(0xe03c3c)),
        None
    );
    assert_eq!(
        effective_tray_accent(false, None, true, true, Some(0xe03c3c)),
        None
    );
    assert_eq!(
        asked(
            r##"soundscape-native {"do":"accent","accent":"#e03c3c","fromCover":true,"coverMatched":true}"##
        ),
        Some(Asked::Accent {
            accent: Some(0xe03c3c),
            from_cover: true,
            cover_matched: true,
        })
    );
    let page: PageSettings = serde_json::from_str(r#"{"accent_icon":true}"#).unwrap();
    assert!(page.accent_icon);
    assert_eq!(theme_choice(Some(true)).as_deref(), Some("dark"));
    assert_eq!(theme_choice(Some(false)).as_deref(), Some("light"));
    assert_eq!(theme_choice(None), None);
    let theme_of = |json: &str| serde_json::from_str::<PageSettings>(json).unwrap().theme;
    assert_eq!(theme_of(r#"{"theme":"dark"}"#), Some(true));
    assert_eq!(theme_of(r#"{"theme":" light "}"#), Some(false));
    assert_eq!(theme_of(r#"{"theme":"system"}"#), None);
    assert_eq!(theme_of(r#"{"theme":"sepia"}"#), None);
    assert_eq!(theme_of(r#"{"theme":null}"#), None);
    let with_eq: PageSettings = serde_json::from_str(
        r#"{"equalizer":{"enabled":true,"bands":[5,4.5,3.5,2,0.5,0,-1,-2,3,15]}}"#,
    )
    .unwrap();
    let updated = now.with(with_eq);
    assert!(updated.equalizer.on);
    assert_eq!(
        updated.equalizer.bands,
        [5.0, 4.5, 3.5, 2.0, 0.5, 0.0, -1.0, -2.0, 3.0, 12.0]
    );
    let without_eq: PageSettings = serde_json::from_str(r#"{"levelling":false}"#).unwrap();
    assert_eq!(updated.with(without_eq).equalizer, updated.equalizer);
}

#[test]
fn reads_the_server_event_stream() {
    let mut reader = EventReader::default();
    assert!(reader.feed("event: comm").is_empty());
    let found = reader.feed("and\ndata: {\"to\":\"abcdefgh12\"}\n\nevent: device\ndata: {}\n\n");
    assert_eq!(found.len(), 2);
    assert!(command_for_me(&found[0].0, &found[0].1, "abcdefgh12"));
    assert!(!command_for_me(&found[0].0, &found[0].1, "someone-else"));
    assert!(!command_for_me(&found[1].0, &found[1].1, "abcdefgh12"));
    let mut split = EventReader::default();
    let raw = "event: command\ndata: {\"title\":\"🎵 café\"}\n\n".as_bytes();
    let cut = raw.iter().position(|&b| b == 0xF0).unwrap() + 2;
    assert!(split.feed_bytes(&raw[..cut]).is_empty());
    let decoded = split.feed_bytes(&raw[cut..]);
    assert_eq!(
        decoded,
        vec![("command".into(), r#"{"title":"🎵 café"}"#.into())]
    );
}

#[test]
fn tells_the_server_when_something_changes() {
    let now = Snapshot {
        track: track("a"),
        playing: true,
        loading: false,
        time: 12.0,
        duration: Some(200.0),
        volume: 0.6,
        repeat: "off".into(),
        shuffle: false,
        sleep: None,
        up_next: Vec::new(),
        server_unreachable: false,
        songs_failed: false,
        transcoding: None,
    };
    let later = Snapshot {
        time: 15.0,
        ..now.clone()
    };
    assert_eq!(change_key(Some(&now)), change_key(Some(&later)));
    let loading = Snapshot {
        loading: true,
        ..now.clone()
    };
    assert_ne!(change_key(Some(&now)), change_key(Some(&loading)));
    let transcoding = Snapshot {
        transcoding: Some("FLAC 1024 to Opus 160 kbps".into()),
        ..now.clone()
    };
    assert_ne!(change_key(Some(&now)), change_key(Some(&transcoding)));
    let sleeping = Snapshot {
        sleep: Some(SleepSnapshot::AfterSong),
        ..now.clone()
    };
    assert_ne!(change_key(Some(&now)), change_key(Some(&sleeping)));
    let paused = Snapshot {
        playing: false,
        ..now.clone()
    };
    assert_ne!(change_key(Some(&now)), change_key(Some(&paused)));
    let shuffled = Snapshot {
        shuffle: true,
        ..now.clone()
    };
    assert_ne!(change_key(Some(&now)), change_key(Some(&shuffled)));
    let other_album = Snapshot {
        track: Track {
            album: Some("Other Album".into()),
            ..now.track.clone()
        },
        ..now.clone()
    };
    assert_ne!(change_key(Some(&now)), change_key(Some(&other_album)));
    let other_cover = Snapshot {
        track: Track {
            cover: Some("/api/cover/a".into()),
            ..now.track.clone()
        },
        ..now.clone()
    };
    assert_ne!(change_key(Some(&now)), change_key(Some(&other_cover)));
    let missing_cover = Snapshot {
        track: Track {
            cover: None,
            ..now.track.clone()
        },
        ..now.clone()
    };
    assert_ne!(change_key(Some(&now)), change_key(Some(&missing_cover)));
    assert_ne!(change_key(Some(&now)), change_key(None));
}

#[test]
fn filters_safe_track_info_covers() {
    assert_eq!(
        safe_cover_value(Some("  https://cdn.example/cover.jpg ".into())).as_deref(),
        Some("https://cdn.example/cover.jpg")
    );
    assert_eq!(
        safe_cover_value(Some("/api/navidrome/cover/al-1".into())).as_deref(),
        Some("/api/navidrome/cover/al-1")
    );
    assert_eq!(safe_cover_value(Some("//evil.example/a.jpg".into())), None);
    assert_eq!(safe_cover_value(Some("javascript:alert(1)".into())), None);
    assert_eq!(safe_cover_value(Some("   ".into())), None);
}

#[test]
fn reads_sleep_commands_from_the_page() {
    assert_eq!(
        asked(r#"soundscape-native {"do":"sleep","kind":"off"}"#),
        Some(Asked::Sleep {
            kind: "off".into(),
            seconds: None
        })
    );
    assert_eq!(
        asked(r#"soundscape-native {"do":"sleep","kind":"song"}"#),
        Some(Asked::Sleep {
            kind: "song".into(),
            seconds: None
        })
    );
    assert_eq!(
        asked(r#"soundscape-native {"do":"sleep","kind":"time","seconds":900}"#),
        Some(Asked::Sleep {
            kind: "time".into(),
            seconds: Some(900.0)
        })
    );
}

#[test]
fn saves_and_loads_the_last_queue_privately_per_server() {
    let dir = std::env::temp_dir().join(format!(
        "soundscape-desktop-queue-test-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    let server = Url::parse("https://music.example.com/").unwrap();
    let other = Url::parse("https://other.example.com/").unwrap();
    let saved = SavedQueue {
        server: server.as_str().into(),
        user: None,
        tracks: vec![track("a"), track("b")],
        position: 1,
        time: 37.5,
        repeat: "all".into(),
        shuffle: true,
        unshuffled: Some(vec![("a".into(), Some("nd-a".into()))]),
    };
    save_saved_queue(&dir, &saved).unwrap();
    #[cfg(unix)]
    {
        let mode = fs::metadata(queue_path(&dir)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let ana = Some("ana");
    assert_eq!(load_saved_queue(&dir, &server, ana), Some(saved.clone()));
    assert_eq!(load_saved_queue(&dir, &other, ana), None);

    let of = |server: &Url, user: Option<&str>| SavedQueue {
        server: server.as_str().into(),
        user: user.map(str::to_string),
        ..saved.clone()
    };
    save_saved_queue(&dir, &of(&other, ana)).unwrap();
    assert_eq!(load_saved_queue(&dir, &server, ana), Some(saved.clone()));
    assert_eq!(load_saved_queue(&dir, &server, Some("ben")), None);
    for user in [ana, Some("ben")] {
        save_saved_queue(&dir, &of(&server, user)).unwrap();
    }
    assert_eq!(
        load_saved_queue(&dir, &server, Some("Ana")),
        Some(of(&server, ana))
    );
    clear_saved_queue(&dir, &server, Some("ben"));
    assert_eq!(load_saved_queue(&dir, &server, Some("ben")), None);
    clear_saved_queue(&dir, &server, ana);
    assert_eq!(load_saved_queue(&dir, &server, ana), None);
    assert!(load_saved_queue(&dir, &other, ana).is_some());

    save_saved_queue(&dir, &saved).unwrap();
    claim_saved_queue(&dir, &server, "ana");
    assert_eq!(load_saved_queue(&dir, &server, Some("ben")), None);
    assert_eq!(load_saved_queue(&dir, &server, ana), Some(saved));
    fs::write(queue_path(&dir), "not json").unwrap();
    assert_eq!(load_saved_queue(&dir, &server, Some("ben")), None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn makes_ids_the_server_accepts() {
    let id = new_device_id(123_456_789_012_345_678_901_234_567_890);
    assert_eq!(id.len(), 20);
    assert!(is_device_id(&id));
    assert!(!is_device_id("short"));
    assert!(!is_device_id("has spaces in it"));
    assert_ne!(new_device_id(1), new_device_id(2));
}

#[test]
fn gives_the_page_a_way_to_reach_the_player() {
    let script = page_script("abcdefgh12", "Desktop app on \"box\"");
    assert!(script.contains(r#"window.soundscapeDeviceId = "abcdefgh12";"#));
    assert!(script.contains(r#"Desktop app on \"box\""#));
    assert!(script.contains("soundscape-native "));
    assert!(script.contains("window.soundscapeDeviceHeld = true;"));
    assert!(script.contains("window.soundscapeNativeQueueSave = true;"));
    assert!(script.contains("window.soundscapeNativeFullscreen = true;"));
    assert!(script.contains("window.soundscapeNativeEq = true;"));
    assert!(script.contains("soundscape-native-ready"));
    assert!(script.contains("equalizer"));
    assert!(script.contains("soundscape:player-options"));
    assert!(script.contains("soundscape-volume"));
    assert!(script.contains("soundscape-set-volume"));
    let sync = volume_script(0.1);
    assert!(sync.contains("soundscape-volume"));
    assert!(sync.contains("soundscape-set-volume"));
    assert!(sync.contains("0.1"));
    let saved = queue_saved_script(&json!({ "id": "1", "ok": true, "saved": 4 }));
    assert!(saved.contains("soundscape-queue-saved"));
    assert!(saved.contains("\"saved\":4"));
}

#[test]
fn reads_queue_management_and_save_commands_from_the_page() {
    assert_eq!(
        asked(r#"soundscape-native {"do":"remove","ahead":2}"#),
        Some(Asked::Remove { ahead: 2 })
    );
    assert_eq!(
        asked(r#"soundscape-native {"do":"move","from":3,"to":1}"#),
        Some(Asked::Move { from: 3, to: 1 })
    );
    assert_eq!(
        asked(r#"soundscape-native {"do":"savequeue","id":"req-1","name":"Late Night"}"#),
        Some(Asked::SaveQueue {
            id: "req-1".into(),
            name: "Late Night".into(),
        })
    );
    assert_eq!(
        asked(r#"soundscape-native {"do":"fullscreen"}"#),
        Some(Asked::Fullscreen { on: None })
    );
    assert_eq!(
        asked(r#"soundscape-native {"do":"fullscreen","on":false}"#),
        Some(Asked::Fullscreen { on: Some(false) })
    );
}

#[test]
fn keeps_a_long_queue_around_the_song() {
    let tracks: Vec<Track> = (0..800).map(|index| track(&index.to_string())).collect();
    let (part, at) = queue_window(tracks, 700).unwrap();
    assert_eq!(part.len(), 500);
    assert_eq!(part[at].track_id, "700");
    assert_eq!(queue_window(Vec::new(), 0), None);
    assert_eq!(queue_window(vec![track("a")], 1), None);
}

#[test]
fn a_play_made_offline_waits_in_the_queue() {
    let dir = std::env::temp_dir().join(format!("soundscape-offline-play-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let closed = Url::parse("http://127.0.0.1:9/").unwrap();
    let report = scrobbles(closed, "t".into(), dir.clone());
    report("now-playing", track("a"));
    report("play", track("b"));
    let queue = Queue::new(&dir);
    let kept = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        !queue.is_empty()
    });
    assert!(kept, "the play was lost");
    std::thread::sleep(Duration::from_millis(200));
    let waiting = queue.all();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].track.title, "Song b");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn unknown_fields_on_handed_tracks_are_ignored() {
    let take = asked(
        r#"soundscape-native {"do":"take","tracks":[{"trackId":"a","title":"A","artist":"B","level":0.5,"later":{"x":1}}],"position":0,"time":3,"playing":true,"level":2}"#,
    );
    assert!(matches!(&take, Some(Asked::Take { tracks, .. }) if tracks[0].title == "A"));
    let Some(Asked::Take { tracks, .. }) = take else {
        return;
    };
    assert_eq!(native::gain_level(tracks[0].gain.as_ref(), false), 0.5);
}

fn test_app(name: &str, server: &str) -> (AppHandle, PathBuf) {
    let dir = std::env::temp_dir().join(format!("soundscape-link-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let app = AppHandle::new(Box::new(crate::host::NoHost));
    let config = crate::config::Config {
        server: Some(server.into()),
        token: Some("t".into()),
        ..Default::default()
    };
    app.manage(AppState::new(dir.clone(), config));
    (app, dir)
}

fn shows(app: &AppHandle, wanted: impl Fn(&Snapshot) -> bool) -> bool {
    (0..200).any(|_| {
        std::thread::sleep(Duration::from_millis(25));
        with_player(app, Player::snapshot)
            .flatten()
            .is_some_and(|now| wanted(&now))
    })
}

/// Held by tests that change `SHUFFLE`, which the whole process shares.
static CHANGES_SHUFFLE: Mutex<()> = Mutex::new(());

#[test]
fn a_running_player_keeps_obeying_and_hands_over_its_whole_queue() {
    let _turn = CHANGES_SHUFFLE.locked();
    let (app, dir) = test_app("running", "http://127.0.0.1:9/");
    handle_asked(&app, Asked::Shuffle { on: true }, false);
    let songs: Vec<Track> = (0..50).map(|at| track(&at.to_string())).collect();
    start(&app, songs.clone(), 20, 3.0, false);
    assert!(shows(&app, |now| now.shuffle));
    assert!(control(&app, "shuffle", 0.0));
    assert!(shows(&app, |now| !now.shuffle));
    start(&app, songs, 20, 3.0, false);
    assert!(shows(&app, |now| !now.shuffle));

    let state = app.state::<AppState>();
    let mut queue = with_player(&app, |player| player.saved_state("x"))
        .flatten()
        .unwrap();
    queue.tracks[20].gain = Gain::from_level(0.5);
    let command = take_command(&queue, true).unwrap();
    assert_eq!(command["tracks"].as_array().unwrap().len(), 50);
    assert_eq!(command["position"], 20);
    assert_eq!(command["tracks"][20]["level"], 0.5);
    for at in [5, 30] {
        queue.tracks[at].track_id = format!("local:/music/{at}.mp3");
    }
    let command = take_command(&queue, true).unwrap();
    assert_eq!(command["tracks"].as_array().unwrap().len(), 48);
    assert_eq!(command["position"], 19);
    assert_eq!(command["tracks"][19]["trackId"], "20");
    assert_eq!(command["tracks"][19]["level"], 0.5);
    queue.position = 30;
    assert_eq!(take_command(&queue, true), None);

    state.update(|config| config.native_player = false);
    assert!(wanted(&app));
    state.set_signed_out(true);
    assert!(!wanted(&app));
    let mode = "all".to_string();
    handle_asked(&app, Asked::Repeat { mode }, false);
    assert!(shows(&app, |now| now.repeat == "all"));
    state.native.locked().take();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_sleep_timer_keeps_running_while_paused_and_moves_to_the_next_queue() {
    let (app, dir) = test_app("sleep", "http://127.0.0.1:9/");
    let left = |now: &Snapshot| match now.sleep {
        Some(SleepSnapshot::Remaining(left)) => left,
        _ => f64::INFINITY,
    };
    start(&app, vec![track("a")], 0, 0.0, false);
    let sleep = Command::Sleep(Some(SleepRequest::Seconds(60.0)));
    with_player(&app, |player| player.send(sleep));
    assert!(shows(&app, |now| left(now) <= 60.0));
    assert!(shows(&app, |now| left(now) < 58.5));
    start(&app, vec![track("b")], 0, 0.0, false);
    assert!(shows(&app, |now| now.track.track_id == "b"));
    assert!(
        with_player(&app, Player::snapshot)
            .flatten()
            .is_some_and(|now| left(&now) < 58.5)
    );
    app.state::<AppState>().native.locked().take();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn connecting_again_keeps_each_queue_for_its_user() {
    let _turn = CHANGES_SHUFFLE.locked();
    let info_server = || {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = std::io::Read::read(&mut stream, &mut [0; 2048]);
                let body = r#"{"app":"soundscape","api":1}"#;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        address
    };
    let (home, away) = (info_server(), info_server());
    let (app, dir) = test_app("reconnect", &home);
    let state = app.state::<AppState>();
    state.update(|config| config.user = Some("ana".into()));
    let connect = |address: &str| {
        async_runtime::block_on(crate::setup::connect(&app, address)).unwrap();
    };
    let log_in = |user: &str| {
        let target = format!("soundscape-desktop://connected?token=new&user={user}");
        assert!(crate::connected_through(
            &app,
            &Url::parse(&target).unwrap()
        ));
    };
    let queued = || -> Vec<String> {
        with_player(&app, Player::queue_tracks)
            .unwrap_or_default()
            .into_iter()
            .map(|track| track.track_id)
            .collect()
    };
    start(&app, vec![track("a"), track("b")], 1, 0.0, false);
    state.set_signed_out(true);
    connect(&home);
    assert_eq!(queued(), ["a", "b"]);
    log_in("ana");
    assert_eq!(queued(), ["a", "b"]);

    connect(&home);
    log_in("ben");
    assert!(queued().is_empty());
    start(&app, vec![track("c")], 0, 0.0, false);

    connect(&away);
    log_in("ana");
    assert!(queued().is_empty());
    connect(&home);
    log_in("ana");
    assert_eq!(queued(), ["a", "b"]);
    log_in("ben");
    assert_eq!(queued(), ["c"]);
    state.native.locked().take();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_command_stream_closes_when_the_login_changes() {
    use std::io::Read;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let opened = std::sync::Arc::new(AtomicBool::new(false));
    let live = opened.clone();
    std::thread::spawn(move || {
        let mut open = Vec::new();
        for mut stream in listener.incoming().flatten() {
            let mut asked = [0; 1024];
            let read = stream.read(&mut asked).unwrap_or(0);
            if !String::from_utf8_lossy(&asked[..read]).contains("/api/devices/live") {
                continue;
            }
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n");
            live.store(true, Ordering::Relaxed);
            open.push(stream);
        }
    });
    let (app, dir) = test_app("stream", &address);
    async_runtime::block_on(async {
        let stream = tokio::spawn({
            let app = app.clone();
            async move { listen_once(&app).await }
        });
        while !opened.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!stream.is_finished());
        app.state::<AppState>()
            .update(|config| config.token = Some("new".into()));
        assert!(tokio::time::timeout(RETRY_AFTER * 2, stream).await.is_ok());
    });
    let _ = fs::remove_dir_all(&dir);
}
