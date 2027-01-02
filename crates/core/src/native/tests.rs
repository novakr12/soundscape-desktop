use super::*;

fn track(title: &str, album: Option<&str>) -> Track {
    Track {
        track_id: format!("band-{}", title.to_lowercase()),
        song_id: Some(format!("nd-{title}")),
        title: title.into(),
        artist: "Band".into(),
        album: album.map(str::to_string),
        album_id: None,
        cover: Some("/api/navidrome/cover/al-1".into()),
        gain: None,
        duration: Some(60.0),
        local_path: None,
    }
}

#[test]
fn levels_like_the_web_player() {
    let gain = Gain {
        track: Some(-6.0),
        album: Some(-3.0),
        track_peak: None,
        album_peak: None,
    };
    assert_eq!(gain_level(None, false), 1.0);
    assert_eq!(gain_level(Some(&gain), false), 0.501);
    assert_eq!(gain_level(Some(&gain), true), 0.708);
    let loud = Gain {
        track: Some(-1.0),
        track_peak: Some(1.25),
        ..Gain::default()
    };
    assert_eq!(gain_level(Some(&loud), false), 0.8);
    let quiet = Gain {
        track: Some(4.0),
        ..Gain::default()
    };
    assert_eq!(gain_level(Some(&quiet), false), 1.0);
}

#[test]
fn scales_volume_like_the_web_player() {
    assert_eq!(volume_gain(0.0), 0.0);
    assert_eq!(volume_gain(1.0), 1.0);
    assert!((volume_gain(0.05) - 1.25e-4).abs() < 1e-12);
    assert!((volume_gain(0.5) - 0.125).abs() < 1e-12);
    assert!((volume_gain(0.8) - 0.512).abs() < 1e-12);
    assert_eq!(volume_gain(-0.2), 0.0);
    assert_eq!(volume_gain(1.5), 1.0);
    assert_eq!(volume_gain(f64::NAN), 0.0);
    assert_eq!(volume_gain(f64::INFINITY), 0.0);
}

#[test]
fn knows_when_an_album_is_playing() {
    let tracks = vec![
        track("One", Some("X")),
        track("Two", Some("X")),
        track("Three", Some("Y")),
    ];
    assert!(playing_an_album(&tracks, 0));
    assert!(playing_an_album(&tracks, 1));
    assert!(!playing_an_album(&tracks, 2));
}

#[test]
fn moves_through_the_queue_like_the_web_player() {
    assert_eq!(next_index(0, 3, "off"), Some(1));
    assert_eq!(next_index(2, 3, "off"), None);
    assert_eq!(next_index(2, 3, "all"), Some(0));
    assert_eq!(next_index(1, 3, "one"), Some(1));
    assert_eq!(next_index(0, 1, "all"), None);
    assert_eq!(next_repeat("off"), "all");
    assert_eq!(next_repeat("all"), "one");
    assert_eq!(next_repeat("one"), "off");
}

#[test]
fn counts_a_play_like_the_web_player() {
    assert!(!counts_as_play(100.0, 25.0));
    assert!(counts_as_play(60.0, 120.0));
    assert!(!counts_as_play(59.0, 120.0));
    assert!(counts_as_play(240.0, 1200.0));
    assert_eq!(heard_step(None, 5.0), 0.0);
    assert_eq!(heard_step(Some(5.0), 5.5), 0.5);
    assert_eq!(heard_step(Some(5.0), 40.0), 0.0);
    assert_eq!(heard_step(Some(5.0), 4.0), 0.0);
}

#[test]
fn streams_through_the_relay_with_full_songs_first() {
    let server = Url::parse("https://music.example/").unwrap();
    let relay = Relay::start(server.clone(), "t".into()).unwrap();
    let full = track("One", None);
    let address = source_for(&relay, &full).unwrap();
    assert_eq!(address.host_str(), Some("127.0.0.1"));
    let parts: Vec<&str> = address.path().split('/').collect();
    assert_eq!(parts.len(), 5);
    assert_eq!((parts[1], parts[3], parts[4]), ("s", "full-song", "nd-One"));
    assert_eq!(parts[2].len(), 32);
    relay.set_quality(160);
    let smaller = source_for(&relay, &full).unwrap();
    assert_eq!(smaller.query(), Some("bitrate=160&live=1"));
    assert_eq!(crate::relay::settled(smaller).query(), Some("bitrate=160"));
    relay.set_quality(77);
    assert_eq!(source_for(&relay, &full).unwrap(), address);
    let preview = Track {
        song_id: None,
        track_id: "band-a b".into(),
        ..full.clone()
    };
    assert!(
        source_for(&relay, &preview)
            .unwrap()
            .path()
            .ends_with("/listen/band-a%20b")
    );
    let downloaded = Track {
        local_path: Some(std::env::current_exe().unwrap().display().to_string()),
        ..full.clone()
    };
    assert!(!downloaded.is_local());
    assert_eq!(source_for(&relay, &downloaded).unwrap().scheme(), "file");
    let missing = std::env::temp_dir().join("soundscape-nowhere/song.flac");
    let deleted = Track {
        local_path: Some(missing.display().to_string()),
        ..full.clone()
    };
    assert_eq!(source_for(&relay, &deleted).unwrap(), address);
    let own_file = Track {
        track_id: "local:/nowhere/song.flac".into(),
        ..deleted
    };
    assert!(own_file.is_local());
    assert_eq!(source_for(&relay, &own_file).unwrap().scheme(), "file");
    assert_eq!(
        cover_for(&server, &full).as_deref(),
        Some("https://music.example/api/navidrome/cover/al-1")
    );
}

#[test]
fn maps_media_controls_to_the_player() {
    assert!(matches!(command_for("toggle", 0.0), Some(Command::Toggle)));
    assert!(matches!(command_for("seek", 5.0), Some(Command::SeekBy(s)) if s == 5.0));
    assert!(matches!(command_for("position", 30.0), Some(Command::SeekTo(s)) if s == 30.0));
    assert!(matches!(
        command_for("shuffle", 0.0),
        Some(Command::Shuffle(None))
    ));
}

#[test]
fn fills_missing_album_and_cover_without_overwriting_existing_values() {
    let mut tracks = named(&["a", "b", "a"]);
    tracks[2].album = Some("Existing".into());
    fill_track_info(&mut tracks, "a", Some("Resolved"), Some("/api/cover/a"));
    assert_eq!(tracks[0].album.as_deref(), Some("Resolved"));
    assert_eq!(tracks[0].cover.as_deref(), Some("/api/cover/a"));
    assert_eq!(tracks[1].album, None);
    assert_eq!(tracks[1].cover, None);
    assert_eq!(tracks[2].album.as_deref(), Some("Existing"));
    assert_eq!(tracks[2].cover.as_deref(), Some("/api/cover/a"));
}

fn named(ids: &[&str]) -> Vec<Track> {
    ids.iter()
        .map(|id| Track {
            track_id: (*id).into(),
            song_id: Some(format!("nd-{id}")),
            title: (*id).into(),
            artist: "Band".into(),
            album: None,
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        })
        .collect()
}

fn ids(tracks: &[Track]) -> Vec<&str> {
    tracks.iter().map(|track| track.track_id.as_str()).collect()
}

#[test]
fn shuffles_only_what_is_still_to_come_and_puts_it_back() {
    let mut queue = Queue {
        tracks: named(&["a", "b", "c", "d", "e", "f", "g", "h"]),
        at: 1,
        repeat: "off".into(),
        crossfade: 0.0,
        coming: None,
        unshuffled: None,
        sleep_after_song: false,
        version: 1,
    };
    queue.set_shuffle(true);
    assert_eq!(queue.version, 2);
    assert_eq!(ids(&queue.tracks[..2]), ["a", "b"]);
    let mut rest: Vec<&str> = ids(&queue.tracks[2..]);
    assert_ne!(rest, ["c", "d", "e", "f", "g", "h"]);
    rest.sort();
    assert_eq!(rest, ["c", "d", "e", "f", "g", "h"]);
    queue.at = 3;
    let playing = queue.tracks[3].track_id.clone();
    queue.set_shuffle(false);
    assert_eq!(queue.version, 3);
    assert!(queue.unshuffled.is_none());
    assert_eq!(queue.tracks[3].track_id, playing);
    let after = ids(&queue.tracks[4..]);
    let mut sorted = after.clone();
    sorted.sort();
    assert_eq!(after, sorted);
    assert_eq!(queue.tracks.len(), 8);
}

#[test]
fn keeps_the_song_already_lined_up_next() {
    let mut queue = Queue {
        tracks: named(&["a", "b", "c", "d", "e"]),
        at: 0,
        repeat: "off".into(),
        crossfade: 0.0,
        coming: Some(1),
        unshuffled: None,
        sleep_after_song: false,
        version: 1,
    };
    queue.set_shuffle(true);
    assert_eq!(ids(&queue.tracks[..2]), ["a", "b"]);
}

#[test]
fn puts_songs_back_in_order_with_new_ones_last() {
    let original: Vec<(String, Option<String>)> = ["c", "d", "e"]
        .into_iter()
        .map(|id| (id.to_string(), Some(format!("nd-{id}"))))
        .collect();
    let upcoming = named(&["x", "e", "c"]);
    assert_eq!(ids(&restore_order(&original, upcoming)), ["c", "e", "x"]);
}

#[test]
fn adds_songs_where_the_page_asks() {
    assert_eq!(insert_at(2, 5, true), 3);
    assert_eq!(insert_at(2, 5, false), 5);
    assert_eq!(insert_at(4, 5, true), 5);
    assert_eq!(shifted(Some(3), 3), Some(4));
    assert_eq!(shifted(Some(2), 3), Some(2));
    assert_eq!(shifted(None, 0), None);
}

#[test]
fn removes_and_reorders_upcoming_songs() {
    let mut tracks = named(&["a", "b", "c", "d"]);
    let mut unshuffled = Some(vec![
        ("b".into(), Some("nd-b".into())),
        ("c".into(), Some("nd-c".into())),
        ("d".into(), Some("nd-d".into())),
    ]);
    assert_eq!(
        remove_upcoming(&mut tracks, 0, 0, None, &mut unshuffled),
        None
    );
    assert_eq!(
        remove_upcoming(&mut tracks, 0, 4, None, &mut unshuffled),
        None
    );
    assert_eq!(
        remove_upcoming(&mut tracks, 0, 2, Some(3), &mut unshuffled),
        Some((Some(2), false))
    );
    assert_eq!(ids(&tracks), ["a", "b", "d"]);
    assert_eq!(
        unshuffled,
        Some(vec![
            ("b".into(), Some("nd-b".into())),
            ("d".into(), Some("nd-d".into())),
        ])
    );
    assert_eq!(
        remove_upcoming(&mut tracks, 0, 1, Some(1), &mut unshuffled),
        Some((None, true))
    );
    assert_eq!(ids(&tracks), ["a", "d"]);

    let mut list = named(&["a", "b", "c", "d"]);
    assert_eq!(move_upcoming(&mut list, 0, 0, 1, None, "off"), None);
    assert_eq!(move_upcoming(&mut list, 0, 2, 2, None, "off"), None);
    assert_eq!(move_upcoming(&mut list, 0, 1, 4, None, "off"), None);
    assert_eq!(
        move_upcoming(&mut list, 0, 3, 2, Some(1), "off"),
        Some((Some(1), false))
    );
    assert_eq!(ids(&list), ["a", "b", "d", "c"]);
    assert_eq!(
        move_upcoming(&mut list, 0, 2, 1, Some(1), "off"),
        Some((None, true))
    );
    assert_eq!(ids(&list), ["a", "d", "b", "c"]);
    assert_eq!(
        move_upcoming(&mut list, 0, 1, 3, Some(1), "off"),
        Some((None, true))
    );
    assert_eq!(ids(&list), ["a", "b", "c", "d"]);
}

#[test]
fn crossfades_only_near_the_end_of_long_enough_songs() {
    assert!(crossfade_due(6.0, 200.0, 195.0));
    assert!(!crossfade_due(6.0, 200.0, 190.0));
    assert!(!crossfade_due(0.0, 200.0, 199.0));
    assert!(!crossfade_due(6.0, 15.0, 14.0));
    assert!(crossfade_due(2.0, 6.0, 4.5));
}

#[test]
fn switches_gaplessly_for_same_album_and_crossfades_across_albums() {
    let same = vec![
        track("One", Some("Record")),
        track("Two", Some("Record")),
        track("Three", Some("Other")),
    ];
    assert!(!should_crossfade(6.0, "off", &same, 0, 1, Some(200.0)));
    assert!(should_crossfade(6.0, "off", &same, 1, 2, Some(200.0)));
    assert!(!should_crossfade(0.0, "off", &same, 1, 2, Some(200.0)));
    assert!(!should_crossfade(6.0, "one", &same, 1, 2, Some(200.0)));
    assert!(!should_crossfade(6.0, "all", &same, 1, 1, Some(200.0)));
    assert!(!should_crossfade(6.0, "off", &same, 1, 2, Some(15.0)));
    assert!(!should_crossfade(6.0, "off", &same, 1, 2, None));

    // Featured/collab artists on the same album must also switch gaplessly.
    let mut featured = track("Two", Some("Immersion"));
    featured.artist = "Pendulum • In Flames".into();
    let mut main = track("One", Some("Immersion"));
    main.artist = "Pendulum".into();
    let collab_album = vec![main, featured];
    assert!(!should_crossfade(
        6.0,
        "off",
        &collab_album,
        0,
        1,
        Some(200.0)
    ));
    assert!(playing_an_album(&collab_album, 0));
    assert!(playing_an_album(&collab_album, 1));

    // Shared albumId identifies compilation / soundtrack albums across different artists.
    let mut ost_a = track("Track A", Some("Compilation"));
    ost_a.artist = "Artist One".into();
    ost_a.album_id = Some("al-ost-1".into());
    let mut ost_b = track("Track B", Some("Compilation"));
    ost_b.artist = "Artist Two".into();
    ost_b.album_id = Some("al-ost-1".into());
    let ost = vec![ost_a, ost_b];
    assert!(!should_crossfade(6.0, "off", &ost, 0, 1, Some(200.0)));
    assert!(playing_an_album(&ost, 0));

    // Local tracks in the same folder with the same album title stay gapless across guest credits.
    let mut local_a = track("Local A", Some("Sampler"));
    local_a.artist = "Artist One".into();
    local_a.local_path = Some("/music/Sampler/01.flac".into());
    let mut local_b = track("Local B", Some("Sampler"));
    local_b.artist = "Artist Two".into();
    local_b.local_path = Some("/music/Sampler/02.flac".into());
    let local_album = vec![local_a, local_b];
    assert!(!should_crossfade(
        6.0,
        "off",
        &local_album,
        0,
        1,
        Some(200.0)
    ));

    // Unrelated artists sharing an album title without albumId or local folder still crossfade.
    let mut unrelated_a = track("Song A", Some("One"));
    unrelated_a.artist = "Band".into();
    let mut unrelated_b = track("Song B", Some("One"));
    unrelated_b.artist = "Other".into();
    let unrelated = vec![unrelated_a, unrelated_b];
    assert!(should_crossfade(6.0, "off", &unrelated, 0, 1, Some(200.0)));
}

#[test]
fn preloads_before_crossfade_and_uses_equal_power_curve() {
    assert_eq!(preload_lead_seconds(0.0), 10.0);
    assert_eq!(preload_lead_seconds(2.0), 10.0);
    assert_eq!(preload_lead_seconds(6.0), 14.0);
    assert_eq!(preload_lead_seconds(12.0), 20.0);
    assert!(preload_due(6.0, 200.0, 187.0));
    assert!(!preload_due(6.0, 200.0, 180.0));
    assert!(!preload_due(6.0, 15.0, 10.0));
    assert!(!preload_due(0.0, 200.0, 195.0));

    assert!((crossfade_in_gain(0.0) - 0.0).abs() < 1e-12);
    assert!((crossfade_in_gain(1.0) - 1.0).abs() < 1e-12);
    assert!((crossfade_out_gain(0.0) - 1.0).abs() < 1e-12);
    assert!((crossfade_out_gain(1.0) - 0.0).abs() < 1e-12);
    for step in 0..=10 {
        let t = step as f64 / 10.0;
        let power = crossfade_in_gain(t).powi(2) + crossfade_out_gain(t).powi(2);
        assert!(
            (power - 1.0).abs() < 1e-12,
            "equal-power sum drifted at t={t}: {power}"
        );
    }
}

#[test]
fn shows_where_a_seek_is_going_until_it_gets_there() {
    assert_eq!(
        shown_position(Some((120.0, 0.1)), Some(30.0)),
        (Some(120.0), true)
    );
    assert_eq!(
        shown_position(Some((120.0, 0.3)), Some(120.4)),
        (Some(120.4), false)
    );
    assert_eq!(
        shown_position(Some((120.0, 5.0)), Some(30.0)),
        (Some(30.0), false)
    );
    assert_eq!(
        shown_position(Some((120.0, 0.2)), None),
        (Some(120.0), true)
    );
    assert_eq!(
        shown_position(Some((120.0, 9.0)), None),
        (Some(120.0), true)
    );
    assert_eq!(
        shown_position(Some((120.0, 9.0)), Some(0.0)),
        (Some(120.0), true)
    );
    assert_eq!(
        shown_position(Some((0.4, 0.2)), Some(0.0)),
        (Some(0.0), false)
    );
    assert_eq!(shown_position(None, Some(42.0)), (Some(42.0), false));
}

#[test]
fn shows_each_reading_when_it_is_heard() {
    let ms = gst::ClockTime::from_mseconds;
    let mut ahead = VecDeque::from([
        (ms(90_000), vec![9.0]),
        (ms(100), vec![1.0]),
        (ms(145), vec![2.0]),
        (ms(300), vec![3.0]),
    ]);
    assert_eq!(due_spectrum(&mut ahead, ms(50)), None);
    assert_eq!(ahead.len(), 3, "a reading from before a seek has to go");
    assert_eq!(due_spectrum(&mut ahead, ms(150)), Some(vec![2.0]));
    assert_eq!(due_spectrum(&mut ahead, ms(200)), None);
    assert_eq!(due_spectrum(&mut ahead, ms(300)), Some(vec![3.0]));
}

#[test]
fn reads_and_normalizes_spectrum_messages_from_gstreamer() {
    let _ = gst::init();
    let silent = vec![-70.0f32; 128];
    let shape = |mags: &[f32], previous: Option<&[f32]>| {
        normalize_spectrum_db(mags, previous, 8, Bounce::Lively)
    };
    assert_eq!(shape(&silent, None), [SPECTRUM_REST; 8]);
    for bars in SPECTRUM_BAR_CHOICES {
        assert_eq!(
            normalize_spectrum_db(&silent, None, bars, Bounce::Normal).len(),
            bars
        );
    }

    let mut bass_hit = vec![-70.0f32; 128];
    bass_hit[0] = -6.0;
    let bars = shape(&bass_hit, None);
    assert!(bars[0] > 0.85, "bass bar was {}", bars[0]);
    assert_eq!(bars[7], 0.15);
    let mut loud = silent.clone();
    loud[0] = -15.0;
    for bounce in [
        Bounce::Gentle,
        Bounce::Normal,
        Bounce::Lively,
        Bounce::Extreme,
    ] {
        let level = normalize_spectrum_db(&loud, None, 8, bounce)[0];
        assert!(level < 0.97, "loud bass filled the {bounce:?} bar: {level}");
    }
    let decayed = shape(&silent, Some(&bars));
    assert!(decayed[0] < bars[0] && decayed[0] > 0.15);

    let mut dense = vec![-44.0f32; 512];
    let edges_512 = band_edges(8, 512);
    assert_eq!(edges_512[0], 1);
    for slot in &mut dense[edges_512[2]..edges_512[3]] {
        *slot = -18.0;
    }
    for slot in &mut dense[edges_512[3]..edges_512[4]] {
        *slot = -36.0;
    }
    for slot in &mut dense[edges_512[4]..edges_512[5]] {
        *slot = -18.0;
    }
    let gentle_mix = normalize_spectrum_db(&dense, None, 8, Bounce::Gentle);
    let extreme_mix = normalize_spectrum_db(&dense, None, 8, Bounce::Extreme);
    assert!(extreme_mix[2] - extreme_mix[3] > gentle_mix[2] - gentle_mix[3]);

    let mut hit = vec![-70.0f32; 512];
    for slot in &mut hit[edges_512[4]..edges_512[5]] {
        *slot = -26.0;
    }
    let rest_prev = [SPECTRUM_REST; 8];
    let steady = normalize_spectrum_db(&hit, None, 8, Bounce::Extreme)[4];
    let punched = normalize_spectrum_db(&hit, Some(&rest_prev), 8, Bounce::Extreme)[4];
    assert!(steady > SPECTRUM_REST && steady < 1.0);
    assert!(punched > steady);

    let Ok(pipeline) = gst::parse::launch(
        "audiotestsrc num-buffers=5 wave=sine freq=440 ! spectrum bands=512 threshold=-70 interval=10000000 post-messages=true ! fakesink",
    ) else {
        return;
    };
    let _ = pipeline.set_state(gst::State::Playing);
    let mut received = None;
    if let Some(bus) = pipeline.bus() {
        for _ in 0..30 {
            let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(50)) else {
                break;
            };
            if let gst::MessageView::Element(element) = msg.view()
                && let Some((_, mags)) = element.structure().and_then(read_spectrum)
            {
                received = Some(mags);
                break;
            }
        }
    }
    let _ = pipeline.set_state(gst::State::Null);
    let mags = received.expect("GStreamer spectrum element should emit magnitude list");
    assert_eq!(mags.len(), 512);
    let normalized = shape(&mags, None);
    assert!(
        normalized.iter().any(|&v| v > 0.4),
        "440Hz sine wave should raise a spectrum bar: {normalized:?}"
    );
}

#[test]
fn pre_smooths_spectrum_bins_by_bounce_profile() {
    assert_eq!(Bounce::Gentle.smoothing(), 0.65);
    assert_eq!(Bounce::Extreme.smoothing(), 0.12);
    assert_eq!(Bounce::Gentle.glide_ms(), (28.0, 52.0));
    assert_eq!(Bounce::Extreme.glide_ms(), (10.0, 28.0));

    let quiet = [-60.0_f32; 8];
    let loud = [-10.0_f32; 8];

    let mut gentle_state = Vec::new();
    let first = smooth_spectrum_bins(&mut gentle_state, &loud, Bounce::Gentle);
    assert_eq!(first, loud);

    let after_quiet_gentle = smooth_spectrum_bins(&mut gentle_state, &quiet, Bounce::Gentle);

    let mut extreme_state = Vec::new();
    let _ = smooth_spectrum_bins(&mut extreme_state, &loud, Bounce::Extreme);
    let after_quiet_extreme = smooth_spectrum_bins(&mut extreme_state, &quiet, Bounce::Extreme);

    assert!(
        after_quiet_gentle[0] > after_quiet_extreme[0],
        "Gentle ({}) should hold previous energy longer than Extreme ({})",
        after_quiet_gentle[0],
        after_quiet_extreme[0]
    );

    let resized = [-20.0_f32; 4];
    let reset = smooth_spectrum_bins(&mut gentle_state, &resized, Bounce::Gentle);
    assert_eq!(reset, resized);

    assert!(smooth_spectrum_bins(&mut gentle_state, &[], Bounce::Gentle).is_empty());
    assert!(gentle_state.is_empty());
}

#[test]
fn describes_sleep_snapshots_and_saved_queues() {
    let now = Instant::now();
    assert_eq!(sleep_snapshot(None, now), None);
    assert_eq!(
        sleep_snapshot(Some(Sleep::AfterSong), now),
        Some(SleepSnapshot::AfterSong)
    );
    let later = sleep_snapshot(Some(Sleep::At(now + Duration::from_secs(90))), now);
    assert!(matches!(later, Some(SleepSnapshot::Remaining(secs)) if (secs - 90.0).abs() < 0.01));
    assert!(matches!(
        sleep_snapshot(Some(Sleep::At(now - Duration::from_secs(5))), now),
        Some(SleepSnapshot::Remaining(secs)) if secs == 0.0
    ));

    let saved = SavedQueue {
        server: "https://music.example.com/".into(),
        user: Some("ana".into()),
        tracks: vec![track("One", Some("Album"))],
        position: 0,
        time: 42.5,
        repeat: "all".into(),
        shuffle: true,
        unshuffled: Some(vec![("band-one".into(), Some("nd-One".into()))]),
    };
    let encoded = serde_json::to_string(&saved).unwrap();
    let decoded: SavedQueue = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, saved);
}

#[test]
fn clamps_and_saves_equalizer_bands() {
    let eq = Equalizer::new(true, &[-20.0, 1.24, f64::NAN, -0.1, 15.0, 3.5]);
    assert_eq!(
        eq.bands,
        [-12.0, 1.0, 0.0, 0.0, 12.0, 3.5, 0.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(eq.effective_gains(), eq.bands);
    let disabled = Equalizer { on: false, ..eq };
    assert_eq!(disabled.effective_gains(), [0.0; EQ_BAND_COUNT]);
    let roundtrip = Equalizer::from_saved(eq.to_saved());
    assert_eq!(roundtrip, eq);
}

#[test]
fn creates_equalizers_on_several_threads_at_once() {
    let _ = gst::init();
    let start_together = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                start_together.wait();
                make_audio_filter(false, Equalizer::default());
            });
        }
    });
}

#[test]
fn shapes_audio_through_10band_equalizer_and_spectrum_bin() {
    let _ = gst::init();
    let make_peak = |eq: Equalizer| -> Option<f32> {
        let (Some(filter), _, _) = make_audio_filter(true, eq) else {
            return None;
        };
        let pipeline = gst::Pipeline::default();
        let src = gst::ElementFactory::make("audiotestsrc")
            .property("num-buffers", 15i32)
            .property_from_str("wave", "sine")
            .property("freq", 440.0f64)
            .build()
            .ok()?;
        let sink = gst::ElementFactory::make("fakesink").build().ok()?;
        pipeline.add_many([&src, &filter, &sink]).ok()?;
        gst::Element::link_many([&src, &filter, &sink]).ok()?;
        let _ = pipeline.set_state(gst::State::Playing);
        let mut last_peak = None;
        if let Some(bus) = pipeline.bus() {
            for _ in 0..40 {
                let Some(msg) = bus.timed_pop(gst::ClockTime::from_mseconds(50)) else {
                    break;
                };
                if let gst::MessageView::Element(element) = msg.view() {
                    if let Some((_, mags)) = element.structure().and_then(read_spectrum) {
                        last_peak = Some(mags.iter().copied().fold(f32::NEG_INFINITY, f32::max));
                    }
                } else if matches!(msg.view(), gst::MessageView::Eos(_)) {
                    break;
                }
            }
        }
        let _ = pipeline.set_state(gst::State::Null);
        last_peak
    };

    let mut boost = [0.0; EQ_BAND_COUNT];
    boost[4] = 12.0;
    let mut cut = [0.0; EQ_BAND_COUNT];
    cut[4] = -12.0;

    let Some(boosted_peak) = make_peak(Equalizer::new(true, &boost)) else {
        return;
    };
    let cut_peak = make_peak(Equalizer::new(true, &cut))
        .expect("equalizer + spectrum bin should emit spectrum under cut");
    assert!(
        boosted_peak > cut_peak + 10.0,
        "expected +12 dB at 474 Hz ({boosted_peak} dB) to be >10 dB hotter than -12 dB ({cut_peak} dB)"
    );
}

#[test]
fn reports_loading_only_when_playing_and_not_ready() {
    assert!(!playback_loading(
        false,
        false,
        gst::State::Paused,
        true,
        true
    ));
    assert!(!playback_loading(true, true, gst::State::Null, true, true));
    assert!(playback_loading(
        true,
        false,
        gst::State::Paused,
        false,
        false
    ));
    assert!(playback_loading(
        true,
        false,
        gst::State::Ready,
        false,
        false
    ));
    assert!(playback_loading(
        true,
        false,
        gst::State::Playing,
        true,
        false
    ));
    assert!(playback_loading(
        true,
        false,
        gst::State::Playing,
        false,
        true
    ));
    assert!(!playback_loading(
        true,
        false,
        gst::State::Playing,
        false,
        false
    ));
}

#[test]
fn removes_and_moves_at_arbitrary_queue_indices() {
    let mut tracks = named(&["a", "b", "c", "d"]);
    let mut at = 2usize;
    let mut unshuffled = Some(vec![
        ("d".into(), Some("nd-d".into())),
        ("b".into(), Some("nd-b".into())),
    ]);
    assert_eq!(
        remove_at(&mut tracks, &mut at, 2, None, &mut unshuffled),
        None
    );
    assert_eq!(
        remove_at(&mut tracks, &mut at, 9, None, &mut unshuffled),
        None
    );
    assert_eq!(
        remove_at(&mut tracks, &mut at, 0, Some(3), &mut unshuffled),
        Some((Some(2), false))
    );
    assert_eq!(ids(&tracks), ["b", "c", "d"]);
    assert_eq!(at, 1);
    assert_eq!(
        remove_at(&mut tracks, &mut at, 2, Some(2), &mut unshuffled),
        Some((None, true))
    );
    assert_eq!(ids(&tracks), ["b", "c"]);
    assert_eq!(at, 1);

    let mut list = named(&["a", "b", "c", "d"]);
    let mut pos = 1usize;
    assert_eq!(move_at(&mut list, &mut pos, 2, 2, None, "off"), None);
    assert_eq!(move_at(&mut list, &mut pos, 0, 4, None, "off"), None);
    assert_eq!(
        move_at(&mut list, &mut pos, 3, 0, Some(2), "off"),
        Some((Some(3), false))
    );
    assert_eq!(ids(&list), ["d", "a", "b", "c"]);
    assert_eq!(pos, 2);
    assert_eq!(
        move_at(&mut list, &mut pos, 2, 0, Some(3), "off"),
        Some((None, true))
    );
    assert_eq!(ids(&list), ["b", "d", "a", "c"]);
    assert_eq!(pos, 0);
    assert_eq!(
        move_at(&mut list, &mut pos, 3, 1, Some(1), "off"),
        Some((None, true))
    );
    assert_eq!(ids(&list), ["b", "c", "d", "a"]);
    assert_eq!(pos, 0);
}

#[test]
fn enqueues_batches_and_appends_radio_with_trimming() {
    let mut tracks = named(&["a", "b", "c"]);
    let mut unshuffled = Some(vec![("c".into(), Some("nd-c".into()))]);
    assert_eq!(
        enqueue_many(
            &mut tracks,
            0,
            named(&["x", "y"]),
            true,
            Some(1),
            "off",
            &mut unshuffled
        ),
        (None, true)
    );
    assert_eq!(ids(&tracks), ["a", "x", "y", "b", "c"]);
    assert_eq!(
        unshuffled,
        Some(vec![
            ("x".into(), Some("nd-x".into())),
            ("y".into(), Some("nd-y".into())),
            ("c".into(), Some("nd-c".into())),
        ])
    );

    assert_eq!(
        enqueue_many(
            &mut tracks,
            0,
            named(&["z"]),
            false,
            Some(1),
            "off",
            &mut unshuffled
        ),
        (Some(1), false)
    );
    assert_eq!(ids(&tracks), ["a", "x", "y", "b", "c", "z"]);

    let initial_names: Vec<String> = (0..95).map(|i| format!("t{i}")).collect();
    let refs: Vec<&str> = initial_names.iter().map(String::as_str).collect();
    let mut radio_tracks = named(&refs);
    let mut at = 40usize;
    let mut radio_unshuffled = None;
    let (coming, reload) = append_radio(
        &mut radio_tracks,
        &mut at,
        named(&["r1", "r2", "r3", "r4", "r5", "r6"]),
        Some(41),
        "off",
        &mut radio_unshuffled,
    );
    assert!(!reload);
    assert_eq!(at, 25);
    assert_eq!(coming, Some(26));
    assert_eq!(radio_tracks.len(), 86);
    assert_eq!(radio_tracks[0].track_id, "t15");
    assert_eq!(radio_tracks.last().unwrap().track_id, "r6");
}

#[test]
fn restores_large_queue_with_duplicates_and_extras_in_linear_time() {
    let total = 5_000usize;
    let labels: Vec<String> = (0..total).map(|i| format!("t{i}")).collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let mut tracks = named(&label_refs);
    tracks[10].title = "first-dup".into();
    let mut original: Vec<(String, Option<String>)> = labels
        .iter()
        .map(|id| (id.clone(), Some(format!("nd-{id}"))))
        .collect();
    original.push(("t10".to_string(), Some("nd-t10".to_string())));

    let mut dup_second = named(&["t10"]).pop().unwrap();
    dup_second.title = "second-dup".into();
    tracks.push(dup_second);
    tracks.push(named(&["extra-added"]).pop().unwrap());

    // Reverse upcoming list so every entry requires indexing rather than linear prefix hits.
    tracks.reverse();
    let restored = restore_order(&original, tracks);
    assert_eq!(restored.len(), total + 2);
    assert_eq!(restored[0].track_id, "t0");
    assert_eq!(restored[10].title, "second-dup");
    assert_eq!(restored[total].title, "first-dup");
    assert_eq!(restored[total + 1].track_id, "extra-added");
}

#[test]
fn play_next_single_track_and_repeat_mode_invalidate_stale_coming_track() {
    let mut tracks = named(&["a", "b", "c"]);
    let mut unshuffled = None;
    assert_eq!(
        enqueue_many(
            &mut tracks,
            0,
            named(&["next-single"]),
            true,
            Some(1),
            "off",
            &mut unshuffled
        ),
        (None, true)
    );
    assert_eq!(ids(&tracks), ["a", "next-single", "b", "c"]);

    // Mid-queue off -> one changes next track from index 1 to index 0, so pre-queued track is stale.
    assert_eq!(repeat_coming(0, 3, Some(1), "one"), (None, true));
    // End-of-queue all -> off changes next track from index 0 to None, so pre-queued track is stale.
    assert_eq!(repeat_coming(2, 3, Some(0), "off"), (None, true));
    // Mid-queue off -> all keeps index 1 as next track, so no reload is needed.
    assert_eq!(repeat_coming(0, 3, Some(1), "all"), (Some(1), false));
}

fn silent_wav(samples: u32) -> Vec<u8> {
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + samples * 2).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend_from_slice(&8000u32.to_le_bytes());
    wav.extend_from_slice(&16000u32.to_le_bytes());
    wav.extend_from_slice(b"\x02\0\x10\0data");
    wav.extend_from_slice(&(samples * 2).to_le_bytes());
    wav.resize(wav.len() + samples as usize * 2, 0);
    wav
}

fn playing_from(tracks: Vec<Track>, position: usize, time: f64) -> Handover {
    Handover {
        tracks,
        position,
        time,
        playing: true,
        volume: 0.0,
        muted: true,
        levelling: false,
        repeat: "off".into(),
        crossfade: 0.0,
        stream_quality: 0,
        shuffle: false,
        restored: false,
        unshuffled: None,
        visualizer: Visualizer::default(),
        equalizer: Equalizer::default(),
        sleep: None,
    }
}

#[test]
fn play_starts_the_last_song_again_after_the_queue_ends() {
    let dir = std::env::temp_dir().join(format!("soundscape-replay-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("short.wav");
    std::fs::write(&path, silent_wav(8000)).unwrap();

    let mut song = track("Short", None);
    song.duration = Some(1.0);
    song.local_path = Some(path.to_string_lossy().into_owned());
    let handover = playing_from(vec![song], 0, 0.0);
    let server = Url::parse("http://127.0.0.1:9").unwrap();
    let player = start(server, String::new(), handover, Box::new(|_, _| {})).unwrap();
    let wait_for = |wanted: &dyn Fn(&Snapshot) -> bool| {
        (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            player.snapshot().is_some_and(|shown| wanted(&shown))
        })
    };
    let started = wait_for(&|shown| shown.playing && !shown.loading && shown.time > 0.1);
    let ended = started && wait_for(&|shown| !shown.playing);
    player.send(Command::Play);
    let replayed =
        wait_for(&|shown| shown.playing && !shown.loading && shown.time > 0.1 && shown.time < 0.8);
    player.send(Command::Stop);
    let _ = std::fs::remove_dir_all(&dir);
    if !started {
        return;
    }
    assert!(ended, "the song never ended");
    assert!(replayed, "play did nothing after the queue ended");
}

struct FakeServer {
    address: Url,
    status: Arc<std::sync::atomic::AtomicU16>,
}

const CUT_OFF: u16 = 299;

fn fake_server(status: u16) -> FakeServer {
    use std::io::{BufRead, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let status = Arc::new(std::sync::atomic::AtomicU16::new(status));
    let answer = status.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let status = answer.load(Ordering::Relaxed);
            let cut = status == CUT_OFF;
            if cut {
                answer.store(503, Ordering::Relaxed);
            }
            std::thread::spawn(move || {
                let mut from = 0;
                let mut ranged = false;
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut asked = String::new();
                let _ = reader.read_line(&mut asked);
                let gone = status == 200 && asked.contains("gone");
                let owned = asked.contains("/api/listen/owned");
                let status = if gone { 502 } else { status };
                let seconds = if asked.contains("short") { 32 } else { 60 };
                let sound = silent_wav(8000 * seconds);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        ranged = true;
                        from = range.split('-').next().unwrap().parse().unwrap_or(0);
                    }
                }
                let mut stream = stream;
                let total = sound.len();
                let (head, body) = if status != 200 && !cut {
                    (format!("{status} No\r\nContent-Length: 0"), &sound[..0])
                } else if ranged {
                    let body = &sound[from.min(total)..];
                    let range = format!("Content-Range: bytes {from}-{}/{total}", total - 1);
                    let length = body.len();
                    (
                        format!("206 Partial Content\r\n{range}\r\nContent-Length: {length}"),
                        body,
                    )
                } else {
                    (format!("200 OK\r\nContent-Length: {total}"), &sound[..])
                };
                let mut kind = "Content-Type: audio/x-wav\r\nConnection: close".to_string();
                if asked.contains("flac") {
                    kind.push_str("\r\nX-Soundscape-Transcoding: FLAC 1024 to Opus 160 kbps");
                }
                if owned {
                    let place = "/api/full-song/owned-short";
                    let _ = write!(
                        stream,
                        "HTTP/1.1 302 Found\r\nLocation: {place}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    return;
                }
                let _ = write!(stream, "HTTP/1.1 {head}\r\n{kind}\r\n\r\n");
                let sent = if cut {
                    body.len().min(80_000)
                } else {
                    body.len()
                };
                let _ = stream.write_all(&body[..sent]);
            });
        }
    });
    FakeServer { address, status }
}

fn shows(player: &Player, wanted: impl Fn(&Snapshot) -> bool) -> bool {
    (0..600).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        player.snapshot().is_some_and(|shown| wanted(&shown))
    })
}

#[test]
fn an_outage_keeps_the_song_and_continues_when_the_server_answers() {
    let server = fake_server(503);
    let handover = playing_from(named(&["a", "b", "c", "d", "e", "f"]), 1, 20.0);
    let player = start(
        server.address.clone(),
        String::new(),
        handover,
        Box::new(|_, _| {}),
    )
    .unwrap();
    assert!(shows(&player, |shown| shown.server_unreachable));
    let waiting = player.snapshot().unwrap();
    assert_eq!(
        (player.queue_position(), waiting.time, waiting.playing),
        (1, 20.0, true)
    );
    player.send(Command::Pause);
    assert!(shows(&player, |shown| !shown.playing && !shown.server_unreachable));
    server.status.store(200, Ordering::Relaxed);
    std::thread::sleep(RETRY_EVERY + Duration::from_secs(1));
    let paused = player.snapshot().unwrap();
    assert_eq!(
        (player.queue_position(), paused.time, paused.playing),
        (1, 20.0, false)
    );
    server.status.store(503, Ordering::Relaxed);
    player.send(Command::Play);
    assert!(shows(&player, |shown| shown.server_unreachable));
    server.status.store(200, Ordering::Relaxed);
    assert!(shows(&player, |shown| !shown.server_unreachable
        && shown.playing
        && !shown.loading
        && shown.time > 20.0));
    assert_eq!(player.queue_position(), 1);
}

#[test]
fn shows_what_the_server_transcodes_for_the_playing_song() {
    let server = fake_server(200);
    let mut songs = named(&["flac", "small", "flac"]);
    songs[2].local_path = Some("/deleted/download.flac".into());
    let handover = playing_from(songs, 0, 0.0);
    let player = start(
        server.address.clone(),
        String::new(),
        handover,
        Box::new(|_, _| {}),
    )
    .unwrap();
    let playing = |at: usize, transcoding: Option<&str>| {
        shows(&player, |shown| {
            player.queue_position() == at
                && !shown.loading
                && shown.time > 0.1
                && shown.transcoding.as_deref() == transcoding
        })
    };
    let label = Some("FLAC 1024 to Opus 160 kbps");
    assert!(playing(0, label));
    player.send(Command::Next);
    assert!(playing(1, None));
    player.send(Command::Next);
    assert!(playing(2, label));
}

#[test]
fn broken_songs_are_skipped_and_giving_up_returns_to_the_first_one() {
    let server = fake_server(404);
    let handover = playing_from(named(&["a", "b", "c", "d", "e", "f", "g"]), 1, 20.0);
    let player = start(
        server.address.clone(),
        String::new(),
        handover,
        Box::new(|_, _| {}),
    )
    .unwrap();
    assert!(shows(&player, |shown| !shown.playing));
    let stopped = player.snapshot().unwrap();
    assert_eq!(
        (
            player.queue_position(),
            stopped.time,
            stopped.server_unreachable,
            stopped.songs_failed
        ),
        (1, 20.0, false, true)
    );
    player.send(Command::Pause);
    assert!(shows(&player, |shown| !shown.songs_failed));
}

#[test]
fn a_connection_lost_during_a_song_continues_the_same_song() {
    let server = fake_server(CUT_OFF);
    let player = start(
        server.address.clone(),
        String::new(),
        playing_from(named(&["a", "b", "c"]), 0, 0.0),
        Box::new(|_, _| {}),
    )
    .unwrap();
    assert!(shows(&player, |shown| shown.server_unreachable));
    let stopped = player.snapshot().unwrap().time;
    assert_eq!(player.queue_position(), 0);
    server.status.store(200, Ordering::Relaxed);
    assert!(shows(&player, |shown| !shown.server_unreachable
        && !shown.loading
        && shown.time > stopped));
    assert_eq!(player.queue_position(), 0);
}

#[test]
fn a_song_the_server_cannot_send_is_skipped_and_the_previous_one_stays_over() {
    let server = fake_server(200);
    let player = start(
        server.address.clone(),
        String::new(),
        playing_from(named(&["a", "gone", "c"]), 0, 57.0),
        Box::new(|_, _| {}),
    )
    .unwrap();
    assert!(shows(&player, |shown| shown.track.track_id == "gone"));
    let since = Instant::now();
    assert!(shows(&player, |shown| {
        assert_ne!(shown.track.track_id, "a");
        assert!(!shown.server_unreachable);
        shown.track.track_id == "c" && !shown.loading
    }));
    assert!(since.elapsed() >= RETRY_EVERY);
    assert!(since.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_song_first_reached_during_an_outage_is_reported_and_counted() {
    let dir = std::env::temp_dir().join(format!("soundscape-outage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("local.wav");
    std::fs::write(&path, silent_wav(8000 * 32)).unwrap();
    let mut tracks = named(&["local", "short"]);
    tracks[0].local_path = Some(path.to_string_lossy().into_owned());

    let server = fake_server(503);
    let reports = Arc::new(Mutex::new(Vec::new()));
    let heard = reports.clone();
    let player = start(
        server.address.clone(),
        String::new(),
        playing_from(tracks, 0, 14.0),
        Box::new(move |kind, track| heard.locked().push((kind, track.track_id))),
    )
    .unwrap();
    assert!(shows(&player, |shown| shown.server_unreachable));
    assert_eq!(player.queue_position(), 1);
    assert!(reports.locked().contains(&("play", "local".to_string())));
    server.status.store(200, Ordering::Relaxed);
    for kind in ["now-playing", "play"] {
        assert!(shows(&player, |_| {
            reports.locked().contains(&(kind, "short".to_string()))
        }));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_full_song_found_by_the_server_counts_but_a_preview_does_not() {
    let server = fake_server(200);
    let reports = Arc::new(Mutex::new(Vec::new()));
    let heard = reports.clone();
    let mut tracks = named(&["short", "owned-short"]);
    for track in &mut tracks {
        track.song_id = None;
    }
    let player = start(
        server.address.clone(),
        String::new(),
        playing_from(tracks, 0, 15.0),
        Box::new(move |kind, track| heard.locked().push((kind, track.track_id))),
    )
    .unwrap();
    assert!(shows(&player, |_| !reports.locked().is_empty()));
    assert!(shows(&player, |_| reports.locked().len() == 2));
    let owned = "owned-short".to_string();
    assert_eq!(
        *reports.locked(),
        [("now-playing", owned.clone()), ("play", owned)]
    );
}

#[test]
fn a_song_resumed_after_its_stream_was_released_counts_once() {
    let server = fake_server(200);
    let plays = Arc::new(Mutex::new(0));
    let counted = plays.clone();
    let player = start(
        server.address.clone(),
        String::new(),
        playing_from(named(&["short"]), 0, 0.0),
        Box::new(move |kind, _| *counted.locked() += usize::from(kind == "play")),
    )
    .unwrap();
    assert!(shows(&player, |_| *plays.locked() == 1));
    server.status.store(503, Ordering::Relaxed);
    player.send(Command::SeekTo(1.0));
    assert!(shows(&player, |shown| shown.server_unreachable));
    player.send(Command::Pause);
    assert!(shows(&player, |shown| !shown.playing));
    server.status.store(200, Ordering::Relaxed);
    player.send(Command::Play);
    assert!(shows(&player, |shown| shown.playing
        && !shown.loading
        && shown.time > 19.0));
    assert_eq!(*plays.locked(), 1);
}

fn songs_on_disk(dir: &std::path::Path, count: usize) -> Vec<Track> {
    std::fs::create_dir_all(dir).unwrap();
    (0..count)
        .map(|i| {
            let path = dir.join(format!("{i}.wav"));
            std::fs::write(&path, silent_wav(8000 * (8 + i as u32))).unwrap();
            let mut song = track(&format!("S{i}"), None);
            song.duration = Some(8.0 + i as f64);
            song.local_path = Some(path.to_string_lossy().into_owned());
            song
        })
        .collect()
}

#[test]
fn skipping_while_the_next_song_is_prepared_plays_the_chosen_one() {
    let dir = std::env::temp_dir().join(format!("soundscape-skipping-{}", std::process::id()));
    let songs = songs_on_disk(&dir, 12);
    let workers: Vec<_> = (0..8u64)
        .map(|n| {
            let songs = songs.clone();
            std::thread::spawn(move || {
                let mut problems: Vec<String> = Vec::new();
                let server = Url::parse("http://127.0.0.1:9").unwrap();
                let player = start(
                    server,
                    String::new(),
                    playing_from(songs.clone(), 0, 0.0),
                    Box::new(|_, _| {}),
                )
                .unwrap();
                if !shows(&player, |now| now.playing && !now.loading && now.time > 0.1) {
                    return problems;
                }
                let mut at = 0usize;
                for round in 0..20u64 {
                    player.send(Command::SeekTo(songs[at].duration.unwrap() - 1.0));
                    std::thread::sleep(Duration::from_micros(
                        3000 + (round * 7919 + n * 1013) % 12000,
                    ));
                    at = (at + 5) % 11;
                    player.send(Command::JumpAt(at));
                    std::thread::sleep(Duration::from_millis(400));
                    let right = (0..40).any(|_| {
                        std::thread::sleep(Duration::from_millis(50));
                        player.snapshot().is_some_and(|now| {
                            now.track.title == songs[at].title && now.duration == songs[at].duration
                        })
                    });
                    if !right {
                        problems.push(format!("{} was not shown", songs[at].title));
                    }
                }
                player.send(Command::Stop);
                problems
            })
        })
        .collect();
    let mut problems = Vec::new();
    for worker in workers {
        problems.extend(worker.join().unwrap());
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn seeking_back_near_the_end_stays_in_the_same_song() {
    let dir = std::env::temp_dir().join(format!("soundscape-seek-back-{}", std::process::id()));
    let songs = songs_on_disk(&dir, 2);
    let server = Url::parse("http://127.0.0.1:9").unwrap();
    let player = start(
        server,
        String::new(),
        playing_from(songs, 0, 0.0),
        Box::new(|_, _| {}),
    )
    .unwrap();
    if !shows(&player, |now| now.playing && !now.loading && now.time > 0.1) {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    player.send(Command::SeekTo(7.0));
    std::thread::sleep(Duration::from_millis(200));
    player.send(Command::SeekTo(3.0));
    let stayed = shows(&player, |now| {
        now.track.title == "S0" && !now.loading && (3.3..6.0).contains(&now.time)
    });
    player.send(Command::Stop);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(stayed, "seeking back left the song");
}
