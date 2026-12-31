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
