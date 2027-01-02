use super::*;

#[test]
fn prefers_playing_instance_when_a_player_has_multiple_bus_names() {
    let paused = Player {
        id: "firefox".into(),
        name: "Firefox".into(),
        bus: "org.mpris.MediaPlayer2.firefox.instance1".into(),
        art: None,
        snapshot: Snapshot {
            player: "firefox".into(),
            playing: false,
            track: None,
            position_ms: None,
        },
    };
    let playing = Player {
        bus: "org.mpris.MediaPlayer2.firefox.instance2".into(),
        snapshot: Snapshot {
            player: "firefox".into(),
            playing: true,
            track: Some(Track {
                artist: "A".into(),
                title: "B".into(),
                album: None,
                length_ms: None,
            }),
            position_ms: None,
        },
        ..paused.clone()
    };
    let mut found = Vec::new();
    merge_player(&mut found, paused.clone());
    merge_player(&mut found, playing.clone());
    assert_eq!(found.len(), 1);
    assert!(found[0].snapshot.playing);
    assert_eq!(found[0].bus, playing.bus);
    merge_player(&mut found, paused);
    assert!(found[0].snapshot.playing);
}

#[test]
fn turns_loop_status_into_repeat_and_cycles_it_like_soundscape() {
    assert_eq!(repeat_name("None"), Some("off"));
    assert_eq!(repeat_name("Playlist"), Some("all"));
    assert_eq!(repeat_name("Track"), Some("one"));
    assert_eq!(repeat_name("Weird"), None);
    assert_eq!(next_loop("None"), "Playlist");
    assert_eq!(next_loop("Playlist"), "Track");
    assert_eq!(next_loop("Track"), "None");
}
#[cfg(target_os = "linux")]
use zbus::interface;
#[cfg(target_os = "linux")]
use zbus::{Str, Variant};

#[cfg(target_os = "linux")]
struct FakeRoot;

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2")]
impl FakeRoot {
    #[zbus(property)]
    fn identity(&self) -> String {
        "Fake Player".into()
    }
}

#[cfg(target_os = "linux")]
struct FakePlayer;

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl FakePlayer {
    #[zbus(property)]
    fn playback_status(&self) -> String {
        "Playing".into()
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedVariant> {
        let mut map = HashMap::new();
        map.insert(
            "xesam:title".into(),
            OwnedVariant::try_from(Variant::from("Weird Fishes")).unwrap(),
        );
        map.insert(
            "xesam:artist".into(),
            OwnedVariant::try_from(Variant::from(vec!["Radiohead"])).unwrap(),
        );
        map.insert("mpris:length".into(), OwnedVariant::from(318_000_000i64));
        map
    }

    #[zbus(property)]
    fn position(&self) -> i64 {
        42_000_000
    }
}

#[cfg(target_os = "linux")]
#[test]
fn reads_a_running_player_from_the_session_bus() {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        eprintln!("No session bus, skipping");
        return;
    }
    crate::host::async_runtime::block_on(async {
        let name = format!(
            "org.mpris.MediaPlayer2.soundscapetest.instance{}",
            std::process::id()
        );
        let _served = zbus::connection::Builder::session()
            .name(name)
            .serve_at(PATH, FakeRoot)
            .serve_at(PATH, FakePlayer)
            .build()
            .await
            .unwrap();
        let reader = Connection::session().await.unwrap();
        assert!(
            players(&reader)
                .await
                .unwrap()
                .iter()
                .all(|p| p.id != "soundscapetest")
        );
        let found = list(&reader, false).await.unwrap();
        let player = found
            .iter()
            .find(|player| player.id == "soundscapetest")
            .expect("the test player");
        assert_eq!(player.name, "Fake Player");
        assert!(player.snapshot.playing);
        assert_eq!(player.snapshot.position_ms, Some(42_000));
        assert_eq!(
            player.snapshot.track,
            Some(Track {
                artist: "Radiohead".into(),
                title: "Weird Fishes".into(),
                album: None,
                length_ms: Some(318_000)
            })
        );
    });
}

#[cfg(target_os = "linux")]
fn owned(value: Variant<'_>) -> OwnedVariant {
    value.try_to_owned().unwrap()
}

#[test]
fn finds_the_parent_process() {
    assert_eq!(
        parent_pid("7278 (WebKitWebProces) S 7211 7210 7210 0 -1"),
        Some(7211)
    );
    assert_eq!(parent_pid("12 (odd ) name) R 34 12 12"), Some(34));
    assert_eq!(parent_pid("garbage"), None);
    #[cfg(target_os = "linux")]
    assert!(is_this_app(std::process::id()));
}

#[test]
fn names_players_by_their_bus_name() {
    assert_eq!(
        player_id("org.mpris.MediaPlayer2.spotify"),
        Some("spotify".into())
    );
    assert_eq!(
        player_id("org.mpris.MediaPlayer2.firefox.instance_1_42"),
        Some("firefox".into())
    );
    assert_eq!(
        player_id("org.mpris.MediaPlayer2.chromium.instance12345"),
        Some("chromium".into())
    );
    assert_eq!(player_id("org.mpris.MediaPlayer2.playerctld"), None);
    assert_eq!(player_id("org.freedesktop.Notifications"), None);
}

#[test]
fn leaves_browsers_off_until_you_turn_them_on() {
    assert!(on_by_default("spotify"));
    assert!(on_by_default("strawberry"));
    assert!(!on_by_default("firefox"));
    assert!(!on_by_default("chromium"));
    assert!(!on_by_default("plasma-browser-integration"));
    assert!(is_browser("firefox"));
    assert!(!is_browser("kdeconnect"));
    assert!(!is_browser("strawberry"));
    assert_eq!(player_id(crate::media::BUS_NAME), None);
}

#[cfg(target_os = "linux")]
#[test]
fn reads_song_details_the_way_players_send_them() {
    let mut metadata = HashMap::new();
    metadata.insert(
        "xesam:title".to_string(),
        owned(Variant::from("Karma Police")),
    );
    metadata.insert(
        "xesam:artist".to_string(),
        owned(Variant::from(vec!["Radiohead"])),
    );
    metadata.insert(
        "xesam:album".to_string(),
        owned(Variant::from("OK Computer")),
    );
    metadata.insert(
        "mpris:length".to_string(),
        owned(Variant::from(264_000_000i64)),
    );
    assert_eq!(
        track_from(&metadata),
        Some(Track {
            artist: "Radiohead".into(),
            title: "Karma Police".into(),
            album: Some("OK Computer".into()),
            length_ms: Some(264_000)
        })
    );

    metadata.insert(
        "xesam:artist".to_string(),
        owned(Variant::from(vec!["Daft Punk", "Pharrell Williams"])),
    );
    metadata.insert(
        "mpris:length".to_string(),
        owned(Variant::from(248_000_000u64)),
    );
    let track = track_from(&metadata).unwrap();
    assert_eq!(track.artist, "Daft Punk, Pharrell Williams");
    assert_eq!(track.length_ms, Some(248_000));

    metadata.insert(
        "xesam:artist".to_string(),
        owned(Variant::Str(Str::from("Single String Artist"))),
    );
    assert_eq!(
        track_from(&metadata).unwrap().artist,
        "Single String Artist"
    );

    let mut untagged = HashMap::new();
    untagged.insert(
        "xesam:url".to_string(),
        owned(Variant::from(
            "file:///home/me/Music/03%20-%20Air%20-%20Talisman.flac",
        )),
    );
    let track = track_from(&untagged).unwrap();
    assert_eq!(
        (track.artist.as_str(), track.title.as_str()),
        ("", "03 - Air - Talisman.flac")
    );
    untagged.insert(
        "xesam:url".to_string(),
        owned(Variant::from("https://radio.example/stream")),
    );
    assert_eq!(track_from(&untagged), None);

    metadata.remove("xesam:artist");
    assert_eq!(track_from(&metadata).unwrap().artist, "");
    metadata.insert(
        "xesam:albumArtist".to_string(),
        owned(Variant::from(vec!["Various"])),
    );
    assert_eq!(track_from(&metadata).unwrap().artist, "Various");
    metadata.remove("xesam:title");
    assert_eq!(track_from(&metadata), None);
}

#[test]
fn recognises_windows_smtc_players_and_ignores_self() {
    assert!(smtc_is_self("io.github.novakr12.SoundscapeDesktop"));
    assert!(smtc_is_self("io.github.novakr12.SoundscapeNative"));
    assert!(smtc_is_self(
        r"C:\Program Files\Soundscape\soundscape-window.exe"
    ));
    assert!(smtc_is_self("soundscape-native.exe"));
    assert_eq!(smtc_identity("io.github.novakr12.SoundscapeDesktop"), None);
    assert_eq!(smtc_identity("soundscape-desktop.exe"), None);
    assert_eq!(smtc_identity("soundscape-native.exe"), None);
    assert_eq!(player_id("org.mpris.MediaPlayer2.SoundscapeNative"), None);
    assert_eq!(smtc_identity("   "), None);

    assert_eq!(
        smtc_identity("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
        Some(("spotify".into(), "Spotify".into()))
    );
    assert_eq!(
        smtc_identity("Spotify.exe"),
        Some(("spotify".into(), "Spotify".into()))
    );
    assert_eq!(
        smtc_identity("308046B0AF4A39CB"),
        Some(("firefox".into(), "Firefox".into()))
    );
    assert_eq!(
        smtc_identity("6F193CCC56814779"),
        Some(("firefox".into(), "Firefox".into()))
    );
    assert_eq!(
        smtc_identity("F0DC299D809B9700"),
        Some(("firefox".into(), "Firefox".into()))
    );
    assert_eq!(
        smtc_identity("Mozilla.Firefox_n80bbvh6b1yt2!App"),
        Some(("firefox".into(), "Firefox".into()))
    );
    assert_eq!(
        smtc_identity("OperaStable"),
        Some(("opera".into(), "Opera".into()))
    );
    assert_eq!(
        smtc_identity("OperaGXStable"),
        Some(("opera".into(), "Opera".into()))
    );
    assert_eq!(
        smtc_identity("OperaSoftware.OperaStable"),
        Some(("opera".into(), "Opera".into()))
    );
    assert_eq!(
        smtc_identity("OperaSoftware.OperaWebBrowser.1716900000"),
        Some(("opera".into(), "Opera".into()))
    );
    assert_eq!(
        smtc_identity("OperaSoftware.OperaGXWebBrowser.1716900000"),
        Some(("opera".into(), "Opera".into()))
    );
    // Non-Latin AUMIDs must not panic on UTF-8 byte slicing when checking for ".exe".
    assert_eq!(smtc_identity("网易云音乐"), None);
    assert_eq!(smtc_identity("网易云音乐.exe"), None);
    assert_eq!(
        smtc_identity("网易云音乐Player.exe"),
        Some(("player".into(), "网易云音乐Player".into()))
    );
    assert_eq!(
        smtc_identity("MSEdge"),
        Some(("msedge".into(), "Microsoft Edge".into()))
    );
    assert_eq!(
        smtc_identity("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App"),
        Some(("applemusic".into(), "Apple Music".into()))
    );
    assert_eq!(
        smtc_identity("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
        Some(("mediaplayer".into(), "Media Player".into()))
    );
    assert_eq!(
        smtc_identity(r"C:\Tools\foobar2000\foobar2000.exe"),
        Some(("foobar2000".into(), "foobar2000".into()))
    );
    assert_eq!(
        smtc_identity("SomeVendor.CoolPlayer_12345!App"),
        Some(("coolplayer".into(), "CoolPlayer".into()))
    );
    assert!(is_browser("firefox"));
    assert!(is_browser("opera"));
    assert!(is_browser("msedge"));
    assert!(is_browser("arc"));
    assert!(!on_by_default("opera"));
    assert!(!on_by_default("1716900000"));
    assert!(!on_by_default("6f193ccc56814779"));
    assert!(on_by_default("applemusic"));
    assert!(on_by_default("deadbeef"));
    assert!(on_by_default("mediaplayer"));
}

#[test]
fn computes_windows_smtc_duration_and_position() {
    let s = 10_000_000i64; // 1s in 100ns ticks
    assert_eq!(smtc_length_ms(0, 240 * s), Some(240_000));
    assert_eq!(smtc_length_ms(5 * s, 25 * s), Some(20_000));
    assert_eq!(smtc_length_ms(0, 0), None);
    assert_eq!(smtc_length_ms(10 * s, 5 * s), None);

    let t0 = WINDOWS_EPOCH_OFFSET_100NS + 1_700_000_000 * s;
    // Paused: stays frozen at reported position
    assert_eq!(
        smtc_position_ms(0, 240 * s, 30 * s, t0, t0 + 10 * s, false),
        Some(30_000)
    );
    // Playing: interpolates forward since LastUpdatedTime
    assert_eq!(
        smtc_position_ms(0, 240 * s, 30 * s, t0, t0 + 12 * s, true),
        Some(42_000)
    );
    // Playing with non-zero StartTime & capped at EndTime
    assert_eq!(
        smtc_position_ms(10 * s, 60 * s, 45 * s, t0, t0 + 30 * s, true),
        Some(50_000)
    );
    // Unknown duration: still interpolates without clamping
    assert_eq!(
        smtc_position_ms(0, 0, 15 * s, t0, t0 + 5 * s, true),
        Some(20_000)
    );
}

#[cfg(target_os = "linux")]
struct HungPlayer;

#[cfg(target_os = "linux")]
#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl HungPlayer {
    #[zbus(property)]
    async fn playback_status(&self) -> String {
        std::future::pending().await
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_player_that_never_answers_is_skipped() {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        eprintln!("No session bus, skipping");
        return;
    }
    crate::host::async_runtime::block_on(async {
        let _served = zbus::connection::Builder::session()
            .name("org.mpris.MediaPlayer2.soundscapehung")
            .serve_at(PATH, HungPlayer)
            .build()
            .await
            .unwrap();
        let reader = Connection::session().await.unwrap();
        let found = tokio::time::timeout(PLAYER_WAIT * 10, list(&reader, false))
            .await
            .expect("the hung player blocked the list")
            .unwrap();
        assert!(found.iter().all(|player| player.id != "soundscapehung"));
    });
}
