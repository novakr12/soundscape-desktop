use super::*;
#[cfg(target_os = "linux")]
use futures_util::StreamExt;

#[test]
fn looks_often_only_while_something_is_loaded() {
    let preview = parse(
        r#"{"title":"Says","artist":"Nils Frahm","album":null,"cover":null,"playing":false,"position":3,"length":60}"#,
    );
    assert_eq!(next_wait(preview.as_ref()), EVERY);
    assert_eq!(next_wait(None), IDLE);
}

#[test]
fn reads_what_the_page_reports() {
    let preview = parse(r#"{"title":"Says","artist":"Nils Frahm","album":"30-second preview","cover":null,"playing":true,"position":3.2,"length":29.9}"#).unwrap();
    assert_eq!(preview.title, "Says");
    assert!(preview.playing);
    assert_eq!(parse("null"), None);
    assert_eq!(parse("not json"), None);
    assert_eq!(
        parse(
            r#"{"title":" ","artist":"x","album":null,"cover":null,"playing":true,"position":0,"length":null}"#
        ),
        None
    );
}

#[test]
fn reads_shuffle_repeat_volume_and_the_next_song() {
    let preview = parse(r#"{"title":"Says","artist":"Nils Frahm","album":null,"cover":null,"playing":true,"position":3,"length":60,"shuffle":true,"repeat":"all","volume":0.35,"upNext":{"title":"Teardrop","artist":"Massive Attack"}}"#).unwrap();
    assert_eq!(preview.shuffle, Some(true));
    assert_eq!(preview.repeat.as_deref(), Some("all"));
    assert_eq!(preview.volume, Some(0.35));
    assert_eq!(preview.up_next.unwrap().title, "Teardrop");
    assert_eq!(loop_status(preview.repeat.as_deref()), "Playlist");
    assert_eq!(loop_status(Some("one")), "Track");
    assert_eq!(loop_status(Some("off")), "None");
    assert_eq!(loop_status(None), "None");
    assert_eq!(repeat_from_loop("None"), Some("off"));
    assert_eq!(repeat_from_loop("Playlist"), Some("all"));
    assert_eq!(repeat_from_loop("Track"), Some("one"));
    assert_eq!(repeat_from_loop("Bogus"), None);
    let older = parse(r#"{"title":"Says","artist":"Nils Frahm","album":null,"cover":null,"playing":true,"position":3,"length":60}"#).unwrap();
    assert_eq!(
        (older.shuffle, older.repeat, older.volume, older.up_next),
        (None, None, None, None)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn describes_the_preview_for_media_keys() {
    let preview = parse(r#"{"title":"Says","artist":"Nils Frahm","album":"30-second preview","cover":"https://example.com/a.jpg","playing":true,"position":3.2,"length":29.9}"#).unwrap();
    let map = metadata(Some(&preview));
    assert_eq!(
        String::try_from(map["xesam:title"].clone()).unwrap(),
        "Says"
    );
    assert_eq!(
        i64::try_from(map["mpris:length"].clone()).unwrap(),
        29_900_000
    );
    assert!(map.contains_key("mpris:artUrl"));
    assert!(!metadata(None).contains_key("xesam:title"));
}

#[test]
fn turns_media_keys_into_page_actions() {
    assert!(
        script("toggle", 0.0)
            .unwrap()
            .contains("a.paused || a.ended ? a.play() : a.pause()")
    );
    assert!(script("seek", -5.0).unwrap().contains("a.currentTime + -5"));
    assert!(
        script("position", -1.0)
            .unwrap()
            .contains("a.currentTime = 0")
    );
    assert_eq!(script("rm -rf", 0.0), None);
    assert_eq!(
        script("shuffle", 0.0).unwrap(),
        "document.querySelector('[data-player=\"shuffle\"]:not([disabled])')?.click()"
    );
    assert_eq!(
        script("next", 0.0).unwrap(),
        "document.querySelector('[data-player=\"next\"]:not([disabled])')?.click()"
    );
    assert!(set_shuffle_script(true).contains("!== true"));
    assert!(
        set_repeat_script("one")
            .unwrap()
            .contains("b.dataset.repeat !== \"one\"")
    );
    assert_eq!(set_repeat_script("forever"), None);
}

#[cfg(target_os = "linux")]
#[test]
fn tells_a_seek_from_normal_playing() {
    let at = |position: f64, playing: bool| {
        let mut preview = parse(r#"{"title":"Says","artist":"Nils Frahm","album":null,"cover":null,"playing":true,"position":0,"length":600}"#).unwrap();
        (preview.position, preview.playing) = (position, playing);
        preview
    };
    let second = Duration::from_secs(1);
    assert!(!jumped(&at(10.0, true), second, &at(11.0, true)));
    assert!(!jumped(&at(10.0, true), second * 60, &at(70.0, true)));
    assert!(jumped(&at(10.0, true), second, &at(90.0, true)));
    assert!(jumped(&at(90.0, true), second, &at(10.0, true)));
    assert!(!jumped(&at(10.0, false), second * 60, &at(10.0, false)));
    assert!(jumped(&at(10.0, false), second, &at(40.0, false)));
    let mut other = at(0.0, true);
    other.title = "Other".into();
    assert!(!jumped(&at(90.0, true), second, &other));
}

#[cfg(target_os = "linux")]
#[test]
fn exposes_and_updates_mpris_volume_shuffle_and_loop_status() {
    if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        eprintln!("No session bus, skipping");
        return;
    }
    struct NoHost;
    impl crate::host::Host for NoHost {
        fn exists(&self, _: &str) -> bool {
            false
        }
        fn eval(&self, _: &str, _: String) {}
        fn evaluate(&self, _: &str, _: String, reply: crate::host::Reply) {
            reply(None);
        }
        fn show(&self, _: &str) {}
        fn hide(&self, _: &str) {}
        fn focus(&self, _: &str) {}
        fn close(&self, _: &str) {}
        fn is_visible(&self, _: &str) -> bool {
            false
        }
        fn url(&self, _: &str) -> Option<url::Url> {
            None
        }
        fn navigate(&self, _: &str, _: url::Url) {}
        fn open_window(
            &self,
            _: &str,
            _: &str,
            _: &crate::host::WindowOptions,
        ) -> crate::host::Result<()> {
            Ok(())
        }
        fn run_on_main(&self, _: Box<dyn FnOnce() + Send>) {}
        fn smooth_scrolling(&self, _: bool) {}
        fn running(&self) -> crate::host::Running {
            crate::host::Running::default()
        }
        fn restart(&self) {}
        fn exit(&self, _: i32) {}
        fn mini_view(&self, _: &crate::mini::MiniView) {}
        fn mini_problem(&self, _: &str) {}
    }
    crate::host::async_runtime::block_on(async {
        let dir =
            std::env::temp_dir().join(format!("soundscape-media-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = AppHandle::new(Box::new(NoHost));
        app.manage(crate::AppState::new(
            dir.clone(),
            crate::config::Config::default(),
        ));
        let shared = Arc::new(MprisShared::new(Arc::new(
            crate::native_link::current_volume,
        )));
        *shared.preview.lock().unwrap() = Some(Preview {
            title: "Says".into(),
            artist: "Nils Frahm".into(),
            album: None,
            cover: None,
            playing: true,
            loading: false,
            position: 3.0,
            length: Some(60.0),
            has_next: true,
            has_previous: true,
            shuffle: Some(true),
            repeat: Some("all".into()),
            volume: Some(0.45),
            up_next: None,
        });
        let bus_name = format!(
            "org.mpris.MediaPlayer2.SoundscapeTest{}",
            std::process::id()
        );
        let identity = MediaIdentity {
            desktop_entry: "io.github.novakr12.SoundscapeDesktop",
            can_quit: false,
        };
        let handler = app_media_handler(app);
        let _served = zbus::connection::Builder::session()
            .unwrap()
            .name(bus_name.as_str())
            .unwrap()
            .serve_at(
                PATH,
                Root {
                    identity,
                    handler: handler.clone(),
                },
            )
            .unwrap()
            .serve_at(PATH, Player { handler, shared })
            .unwrap()
            .build()
            .await
            .unwrap();
        let client = Connection::session().await.unwrap();
        let proxy = zbus::proxy::Builder::<zbus::Proxy>::new(&client)
            .destination(bus_name.as_str())
            .unwrap()
            .path(PATH)
            .unwrap()
            .interface("org.mpris.MediaPlayer2.Player")
            .unwrap()
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
            .unwrap();
        let volume: f64 = proxy.get_property("Volume").await.unwrap();
        let shuffle: bool = proxy.get_property("Shuffle").await.unwrap();
        let loop_mode: String = proxy.get_property("LoopStatus").await.unwrap();
        assert!((volume - 0.45).abs() < 1e-6);
        assert!(shuffle);
        assert_eq!(loop_mode, "Playlist");
        assert!(proxy.set_property("LoopStatus", "Track").await.is_ok());
        assert!(
            proxy
                .set_property("LoopStatus", "InvalidMode")
                .await
                .is_err()
        );
        assert!(proxy.set_property("Volume", 0.25f64).await.is_ok());
        assert!(proxy.set_property("Shuffle", false).await.is_ok());
        let mut jumps = proxy.receive_signal("Seeked").await.unwrap();
        announce_seek(&_served, 42.0).await;
        let heard = tokio::time::timeout(Duration::from_secs(5), jumps.next())
            .await
            .expect("no Seeked signal")
            .unwrap();
        assert_eq!(heard.body().deserialize::<i64>().unwrap(), 42_000_000);
        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[cfg(target_os = "linux")]
#[test]
fn proxies_only_same_server_covers_for_mpris() {
    let server = url::Url::parse("https://box.tail1234.ts.net/").unwrap();
    let creds = Some((server.clone(), "tok".into()));
    let mut relay = None;
    let base = Preview {
        title: "Dopesmoker".into(),
        artist: "Sleep".into(),
        album: Some("Dopesmoker".into()),
        cover: Some("https://box.tail1234.ts.net/api/navidrome/cover/al-1".into()),
        playing: true,
        loading: false,
        position: 10.0,
        length: Some(3800.0),
        has_next: false,
        has_previous: false,
        shuffle: None,
        repeat: None,
        volume: None,
        up_next: None,
    };
    let proxied = mpris_preview(Some(base.clone()), creds.clone(), &mut relay).unwrap();
    let cover = proxied.cover.as_deref().unwrap();
    assert!(cover.starts_with("http://127.0.0.1:"));
    assert!(cover.ends_with("/navidrome-cover/al-1"));
    assert!(relay.is_some());

    let track_cover = Preview {
        cover: Some("https://box.tail1234.ts.net/api/cover/sleep-dopesmoker".into()),
        ..base.clone()
    };
    let proxied_track = mpris_preview(Some(track_cover), creds.clone(), &mut relay).unwrap();
    assert_eq!(
        proxied_track.cover.as_deref().map(|s| s.rsplit('/').next()),
        Some(Some("sleep-dopesmoker"))
    );

    let external = Preview {
        cover: Some("https://cdn-images.dzcdn.net/images/cover/abc/300x300.jpg".into()),
        ..base.clone()
    };
    let unchanged = mpris_preview(Some(external.clone()), creds, &mut relay).unwrap();
    assert_eq!(unchanged.cover, external.cover);

    let cleared = mpris_preview(Some(base), None, &mut relay).unwrap();
    assert!(relay.is_none());
    assert!(
        cleared
            .cover
            .unwrap()
            .starts_with("https://box.tail1234.ts.net/")
    );
}

#[test]
fn converts_seconds_to_winrt_100ns_ticks() {
    assert_eq!(ticks_100ns(1.5), 15_000_000);
    assert_eq!(ticks_100ns(0.0), 0);
    assert_eq!(ticks_100ns(-2.0), 0);
    assert_eq!(ticks_100ns(f64::NAN), 0);
}
