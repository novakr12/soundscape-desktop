use super::*;

#[test]
fn formats_tray_summary_and_drains_actions() {
    let empty = TraySummary::default();
    assert_eq!(empty.song_label(), "Nothing playing");
    assert_eq!(
        empty.tooltip_text(),
        ("Soundscape".to_string(), "Idle".to_string())
    );

    let preview = Preview {
        title: "Veridis Quo".into(),
        artist: "Daft Punk".into(),
        album: Some("Discovery".into()),
        cover: None,
        playing: true,
        loading: false,
        position: 12.0,
        length: Some(345.0),
        has_next: true,
        has_previous: false,
        shuffle: Some(false),
        repeat: Some("off".into()),
        volume: Some(0.8),
        up_next: None,
    };
    let summary = TraySummary::from_preview(Some(&preview), true);
    assert_eq!(summary.song_label(), "♫ Veridis Quo — Daft Punk");
    assert!(summary.loved);
    assert_eq!(
        summary.tooltip_text(),
        ("Veridis Quo — Daft Punk".to_string(), "Playing".to_string())
    );

    let (tx, rx) = mpsc::channel();
    tx.send(DesktopAction::Toggle).unwrap();
    tx.send(DesktopAction::Next).unwrap();
    tx.send(DesktopAction::ShowWindow).unwrap();
    let mut drained = Vec::new();
    while let Ok(action) = rx.try_recv() {
        drained.push(action);
    }
    assert_eq!(
        drained,
        vec![
            DesktopAction::Toggle,
            DesktopAction::Next,
            DesktopAction::ShowWindow
        ]
    );
}

#[test]
fn a_show_request_made_before_the_app_is_ready_is_kept() {
    let mut slot = WakeSlot::default();
    let (tx, rx) = mpsc::channel();
    slot.show();
    slot.connect(tx);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [DesktopAction::ShowWindow]
    );
    slot.show();
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        [DesktopAction::ShowWindow]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn tray_updates_and_recolors_before_registration_are_kept_pending() {
    let mut bridge = DesktopBridge::idle();
    let preview = Preview {
        title: "Veridis Quo".into(),
        artist: "Daft Punk".into(),
        album: Some("Discovery".into()),
        cover: None,
        playing: false,
        loading: false,
        position: 0.0,
        length: Some(345.0),
        has_next: true,
        has_previous: false,
        shuffle: Some(false),
        repeat: Some("off".into()),
        volume: Some(0.8),
        up_next: None,
    };

    // Syncing before tray registration must not mark last_tray as sent.
    bridge.sync(Some(preview.clone()), true, None, None);
    assert_eq!(bridge.last_tray, TraySummary::default());
    assert_eq!(
        bridge.pending_tray.locked().summary,
        Some(TraySummary::from_preview(Some(&preview), true))
    );

    // Recoloring before tray registration stores the accent for replay.
    bridge.recolor_tray(Some(0x336699));
    assert_eq!(bridge.pending_tray.locked().accent, Some(Some(0x336699)));
    bridge.recolor_tray(None);
    assert_eq!(bridge.pending_tray.locked().accent, Some(None));
}

#[test]
fn a_pause_or_switch_in_desktop_also_holds_back_native() {
    let dir = std::env::temp_dir().join(format!("soundscape-pause-{}", std::process::id()));
    let save = |config: Config| config.save(&dir).unwrap();
    save(Config::default());
    assert!(!held_back(&dir, true, 1000));
    save(Config {
        paused_until: Some(2000),
        ..Config::default()
    });
    assert!(held_back(&dir, false, 1000));
    assert!(!held_back(&dir, true, 2000));
    save(Config {
        scrobbling: false,
        ..Config::default()
    });
    assert!(held_back(&dir, false, 1000));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(held_back(&dir, true, 1000));
    assert!(!held_back(&dir, false, 1000));
}
