use super::types::{
    ApiError, ApiTrack, DevicesResponse, FinderResponse, LibraryItem, LibraryPage, Lyrics,
    RadioRequest, RadioResponse, RadioSeed, RemoteCommand, TakeCommandsResponse,
    active_lyric_index, connect_page_url, navidrome_album_id_from_href, resolve_cover_url,
    sort_album_api_tracks,
};
use super::{remove_song_from_playlist, track_waveform, validate_connection};
use soundscape_core::host::async_runtime::block_on;
use soundscape_core::native::{Gain, Track};
use soundscape_core::submit::Failure;
use std::io::{Read, Write};
use std::thread::JoinHandle;
use url::Url;

#[test]
fn resolves_relative_and_external_cover_urls() {
    let server = Url::parse("https://music.example.com").unwrap();
    assert_eq!(
        resolve_cover_url(&server, "/api/navidrome/cover/al-1")
            .unwrap()
            .as_str(),
        "https://music.example.com/api/navidrome/cover/al-1"
    );
    assert_eq!(
        resolve_cover_url(&server, "https://cdn.example.org/art.jpg")
            .unwrap()
            .as_str(),
        "https://cdn.example.org/art.jpg"
    );
    assert!(resolve_cover_url(&server, "//evil.example/art.jpg").is_none());
    assert!(resolve_cover_url(&server, "javascript:alert(1)").is_none());
    assert!(resolve_cover_url(&server, "   ").is_none());
}

#[test]
fn deserializes_library_page_and_converts_track() {
    let raw = r#"{
        "connected": true,
        "title": "New albums",
        "items": [
            {
                "kind": "folder",
                "node": "album:al-1",
                "title": "Discovery",
                "subtitle": "Daft Punk",
                "cover": "/api/navidrome/cover/al-1",
                "playable": true
            },
            {
                "kind": "song",
                "track": {
                    "trackId": "daft-punk-one-more-time",
                    "songId": "s-1",
                    "title": "One More Time",
                    "artist": "Daft Punk",
                    "album": "Discovery",
                    "cover": "/api/navidrome/cover/al-1",
                    "duration": 320,
                    "level": 0.72
                }
            }
        ]
    }"#;
    let page: LibraryPage = serde_json::from_str(raw).unwrap();
    assert!(page.connected);
    assert_eq!(page.items.len(), 2);
    match &page.items[1] {
        LibraryItem::Song { track } => {
            let native = track.clone().into_native();
            assert_eq!(native.track_id, "daft-punk-one-more-time");
            assert_eq!(native.song_id.as_deref(), Some("s-1"));
            assert_eq!(native.duration, Some(320.0));
        }
        _ => panic!("expected song"),
    }
}

#[test]
fn deserializes_finder_response() {
    let raw = r#"{
        "songs": [
            { "trackId": "ken-blast-the-top", "title": "The Top", "artist": "Ken Blast", "plays": 2 }
        ],
        "artists": [
            { "artistId": "ken-blast", "name": "Ken Blast", "photo": false, "plays": 2, "listeners": 1 }
        ],
        "albums": [
            { "albumId": "al-top", "title": "Super Eurobeat", "artist": "Ken Blast", "plays": 2 }
        ],
        "library": [
            { "trackId": "a-b", "songId": "nav-1", "title": "Space Boy", "artist": "Dave Rodgers", "duration": 250 }
        ]
    }"#;
    let finder: FinderResponse = serde_json::from_str(raw).unwrap();
    assert_eq!(finder.songs[0].to_native().track_id, "ken-blast-the-top");
    assert_eq!(
        finder.library[0].to_native().song_id.as_deref(),
        Some("nav-1")
    );
    assert_eq!(finder.albums[0].title, "Super Eurobeat");
    assert_eq!(finder.artists[0].name, "Ken Blast");
}

#[test]
fn maps_api_errors_and_connect_page_url() {
    let signed_out = ApiError::from(Failure::SignedOut);
    assert!(signed_out.is_signed_out());
    assert_eq!(
        signed_out.message(),
        "Your session or API token was rejected. Please sign in again."
    );

    let offline = ApiError::from(Failure::Offline);
    assert!(!offline.is_signed_out());
    assert_eq!(offline.message(), "Could not reach the Soundscape server.");

    let server = Url::parse("https://music.example.com/").unwrap();
    assert_eq!(
        connect_page_url(&server).unwrap().as_str(),
        "https://music.example.com/connect"
    );
}

#[test]
fn tracks_active_lyric_line_and_deserializes_lyrics() {
    let raw = r#"{
        "synced": true,
        "instrumental": false,
        "source": "lrclib",
        "lines": [
            { "at": 1.5, "text": "Line one" },
            { "at": 5.0, "text": "Line two" },
            { "at": 12.25, "text": "Line three" }
        ]
    }"#;
    let lyrics: Lyrics = serde_json::from_str(raw).unwrap();
    assert!(lyrics.synced);
    assert_eq!(lyrics.source, "lrclib");
    assert_eq!(active_lyric_index(&lyrics.lines, 0.5), None);
    assert_eq!(active_lyric_index(&lyrics.lines, 1.5), Some(0));
    assert_eq!(active_lyric_index(&lyrics.lines, 4.9), Some(0));
    assert_eq!(active_lyric_index(&lyrics.lines, 5.0), Some(1));
    assert_eq!(active_lyric_index(&lyrics.lines, 20.0), Some(2));
}

#[test]
fn lyrics_query_params_include_valid_duration_only() {
    let base = soundscape_core::native::Track {
        track_id: "t-1".into(),
        song_id: Some("s-1".into()),
        title: "Koala".into(),
        artist: "Oliver Heldens".into(),
        album: Some("Koala (Radio Edit) [feat. KStewart]".into()),
        album_id: None,
        cover: None,
        gain: None,
        duration: Some(196.24),
        local_path: None,
    };
    let with_dur = super::client::lyrics_query_params(&base);
    assert!(
        with_dur
            .iter()
            .any(|(k, v)| *k == "duration" && v == "196.2")
    );
    assert!(with_dur.iter().any(|(k, v)| *k == "songId" && v == "s-1"));
    assert!(
        with_dur
            .iter()
            .any(|(k, v)| *k == "album" && v == "Koala (Radio Edit) [feat. KStewart]")
    );

    for bad in [
        None,
        Some(0.0),
        Some(-5.0),
        Some(f64::NAN),
        Some(f64::INFINITY),
    ] {
        let mut t = base.clone();
        t.duration = bad;
        let params = super::client::lyrics_query_params(&t);
        assert!(
            !params.iter().any(|(k, _)| *k == "duration"),
            "unexpected duration param for {bad:?}"
        );
    }
}

#[test]
fn deserializes_devices_and_remote_commands() {
    let devices_raw = r#"{
        "devices": [
            {
                "id": "abc12345xyz",
                "name": "Pixel",
                "kind": "android",
                "at": 1700000000,
                "state": {
                    "track": {
                        "trackId": "t-1",
                        "title": "One More Time",
                        "artist": "Daft Punk",
                        "album": "Discovery",
                        "cover": "/api/cover/t-1",
                        "songId": "s-1"
                    },
                    "playing": true,
                    "time": 42.5,
                    "duration": 320.0,
                    "volume": 0.9,
                    "shuffle": true,
                    "repeat": "all",
                    "upNext": [
                        { "trackId": "t-2", "title": "Aerodynamic", "artist": "Daft Punk" }
                    ]
                }
            }
        ]
    }"#;
    let parsed: DevicesResponse = serde_json::from_str(devices_raw).unwrap();
    assert_eq!(parsed.devices.len(), 1);
    assert_eq!(parsed.devices[0].name, "Pixel");
    assert_eq!(
        parsed.devices[0]
            .state
            .track
            .as_ref()
            .unwrap()
            .song_id
            .as_deref(),
        Some("s-1")
    );

    let commands_raw = r#"{
        "commands": [
            { "do": "play" },
            { "do": "seek", "time": 12.5 },
            { "do": "send", "to": "dev-99" },
            { "do": "enqueue", "track": { "trackId": "t-3", "title": "Digital Love", "artist": "Daft Punk" }, "next": true },
            { "do": "take", "tracks": [{ "trackId": "t-1", "title": "One More Time", "artist": "Daft Punk" }], "position": 0, "time": 10.0, "playing": true },
            { "do": "future_command" }
        ]
    }"#;
    let commands: TakeCommandsResponse = serde_json::from_str(commands_raw).unwrap();
    assert!(matches!(commands.commands[0], RemoteCommand::Play));
    assert!(matches!(commands.commands[1], RemoteCommand::Seek { time } if time == 12.5));
    assert!(matches!(&commands.commands[2], RemoteCommand::Send { to } if to == "dev-99"));
    assert!(matches!(
        commands.commands[3],
        RemoteCommand::Enqueue { next: true, .. }
    ));
    assert!(matches!(
        commands.commands[4],
        RemoteCommand::Take {
            position: 0,
            playing: true,
            ..
        }
    ));
    assert!(matches!(commands.commands[5], RemoteCommand::Unknown));
}

#[test]
fn extracts_navidrome_album_id_and_sorts_album_tracks_by_disc_and_track() {
    assert_eq!(
        navidrome_album_id_from_href("/music?album=al-42"),
        Some("al-42".into())
    );
    assert_eq!(navidrome_album_id_from_href("/album/artist-album"), None);
    assert_eq!(navidrome_album_id_from_href("/music?album="), None);

    let make = |title: &str, disc: Option<u32>, track_number: Option<u32>| ApiTrack {
        track_id: title.into(),
        song_id: None,
        title: title.into(),
        artist: "Artist".into(),
        album: Some("Album".into()),
        album_id: Some("al-42".into()),
        disc,
        track_number,
        cover: None,
        duration: None,
        gain: None,
        level: 1.0,
    };

    let mut tracks = vec![
        make("Untagged Bonus", Some(1), None),
        make("Disc 2 Opener", Some(2), Some(1)),
        make("Track 10", Some(1), Some(10)),
        make("Track 2", Some(1), Some(2)),
        make("Track 1", None, Some(1)),
    ];
    sort_album_api_tracks(&mut tracks);
    let ordered: Vec<&str> = tracks.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(
        ordered,
        vec![
            "Track 1",
            "Track 2",
            "Track 10",
            "Untagged Bonus",
            "Disc 2 Opener"
        ]
    );

    // Preserves existing order when server did not provide disc/track metadata.
    let mut metadata_less = vec![make("Second", None, None), make("First", None, None)];
    sort_album_api_tracks(&mut metadata_less);
    assert_eq!(metadata_less[0].title, "Second");
    assert_eq!(metadata_less[1].title, "First");
}

#[test]
fn preserves_explicit_gain_and_converts_sub_unity_level() {
    let mut with_level = ApiTrack {
        track_id: "t-1".into(),
        song_id: Some("nd-1".into()),
        title: "Quiet Me".into(),
        artist: "Artist".into(),
        album: None,
        album_id: None,
        disc: None,
        track_number: None,
        cover: None,
        duration: None,
        gain: None,
        level: 0.501,
    };
    let converted = with_level.clone().into_native();
    assert_eq!(
        soundscape_core::native::gain_level(converted.gain.as_ref(), false),
        0.501
    );

    let explicit = Gain {
        track: Some(-6.0),
        album: Some(-3.0),
        track_peak: None,
        album_peak: None,
    };
    with_level.gain = Some(explicit.clone());
    assert_eq!(with_level.into_native().gain, Some(explicit));

    let unity = ApiTrack {
        track_id: "t-2".into(),
        song_id: None,
        title: "Unity".into(),
        artist: "Artist".into(),
        album: None,
        album_id: None,
        disc: None,
        track_number: None,
        cover: None,
        duration: None,
        gain: None,
        level: 1.0,
    };
    assert_eq!(unity.into_native().gain, None);
}

#[test]
fn serializes_radio_requests_and_parses_responses() {
    let exclude = vec!["nd-1".to_string()];
    let skip_tracks = vec!["band-one".to_string()];

    let artist_seed = RadioSeed::Artist {
        artist_id: "band".into(),
        name: "Band".into(),
    };
    let req = serde_json::to_value(RadioRequest::from_seed(
        &artist_seed,
        &exclude,
        &skip_tracks,
        true,
    ))
    .unwrap();
    assert_eq!(req["artistId"], "band");
    assert_eq!(req["continuing"], true);
    assert_eq!(req["exclude"], serde_json::json!(["nd-1"]));
    assert_eq!(req["skipTracks"], serde_json::json!(["band-one"]));
    assert!(req.get("trackId").is_none());

    let track_seed = RadioSeed::Track {
        track_id: "band-one".into(),
        artist: "Band".into(),
        title: Some("One".into()),
    };
    let track_req =
        serde_json::to_value(RadioRequest::from_seed(&track_seed, &[], &[], false)).unwrap();
    assert_eq!(track_req["trackId"], "band-one");
    assert_eq!(track_req["artist"], "Band");
    assert_eq!(track_req["title"], "One");
    assert!(track_req.get("continuing").is_none());
    assert!(track_req.get("skipTracks").is_none());

    let err_payload: RadioResponse =
        serde_json::from_str(r#"{"error":"Connect Navidrome to start a radio"}"#).unwrap();
    assert!(err_payload.songs.is_empty());
    assert_eq!(
        err_payload.error.as_deref(),
        Some("Connect Navidrome to start a radio")
    );
}

#[test]
fn crops_non_square_covers_to_square_without_upscaling() {
    let make = |w: u32, h: u32| image::DynamicImage::new_rgba8(w, h);

    // Narrow portrait keeps the shorter side (120x120) instead of upscaling to 192.
    let (w, h, rgba) = super::client::prepare_cover_rgba(make(120, 240));
    assert_eq!((w, h), (120, 120));
    assert_eq!(rgba.len(), 120 * 120 * 4);

    // Oversized portrait crops and scales down to COVER_MAX_PX x COVER_MAX_PX (192x192).
    let (w, h, rgba) = super::client::prepare_cover_rgba(make(400, 600));
    assert_eq!((w, h), (192, 192));
    assert_eq!(rgba.len(), 192 * 192 * 4);

    // Landscape crops to square on the shorter side.
    let (w, h, _) = super::client::prepare_cover_rgba(make(400, 150));
    assert_eq!((w, h), (150, 150));

    // Square cover within COVER_MAX_PX stays unchanged.
    let (w, h, _) = super::client::prepare_cover_rgba(make(128, 128));
    assert_eq!((w, h), (128, 128));
}

fn answers_once(status: &str, body: &'static str) -> (Url, JoinHandle<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let request = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        let mut chunk = [0; 4096];
        loop {
            let length = stream.read(&mut chunk).unwrap();
            request.push_str(&String::from_utf8_lossy(&chunk[..length]));
            let whole = request.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                let expected = head
                    .to_ascii_lowercase()
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok())
                    .unwrap_or(0);
                body.len() >= expected
            });
            if length == 0 || whole {
                break;
            }
        }
        write!(stream, "{head}{body}").unwrap();
        request
    });
    (address, request)
}

#[test]
fn sign_in_keeps_the_token_out_of_the_address() {
    let (server, request) = answers_once("200 OK", r#"{"valid":true,"user":"ann"}"#);
    let user = block_on(validate_connection(&server, " secret "));
    assert_eq!(user.as_deref(), Ok("ann"));
    let request = request.join().unwrap();
    assert!(request.starts_with("GET /1/validate-token HTTP/1.1\r\n"));
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: token secret")
    );
}

#[test]
fn removing_a_playlist_song_names_it_and_reports_a_changed_list() {
    let (server, request) = answers_once("409 Conflict", r#"{"error":"The playlist changed"}"#);
    let removed = block_on(remove_song_from_playlist(&server, "t", "p1", 3, Some("s1")));
    assert!(matches!(removed, Err(ApiError::Conflict(text)) if text == "The playlist changed"));
    let request = request.join().unwrap();
    assert!(request.starts_with("DELETE /api/music/playlist-songs "));
    let sent: serde_json::Value =
        serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(
        sent,
        serde_json::json!({"playlistId": "p1", "songIndex": 3, "songId": "s1"})
    );
}

#[test]
fn downloaded_songs_ask_the_server_for_the_waveform_and_fall_back_to_the_file() {
    let path = std::env::temp_dir().join(format!("soundscape-peaks-{}.wav", std::process::id()));
    let samples: Vec<u8> = (0..16_000)
        .flat_map(|at: i16| ((at % 80 - 40) * 400).to_le_bytes())
        .collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + samples.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(8000_u32.to_le_bytes());
    wav.extend(16_000_u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend((samples.len() as u32).to_le_bytes());
    wav.extend(samples);
    std::fs::write(&path, wav).unwrap();
    let mut song = Track {
        track_id: "t1".into(),
        song_id: Some("s1".into()),
        title: "Song".into(),
        artist: "Artist".into(),
        album: None,
        album_id: None,
        cover: None,
        gain: None,
        duration: None,
        local_path: Some(path.to_string_lossy().into_owned()),
    };
    let nobody = Url::parse("http://127.0.0.1:1").unwrap();
    let ask =
        |server: Url, song: &Track| block_on(track_waveform(Some((server, "t".into())), song));

    let offline = ask(nobody.clone(), &song);
    song.local_path = Some("/nowhere/song.flac".into());
    let missing = ask(nobody, &song);
    let (server, request) = answers_once("503 No", "{}");
    let refused = ask(server, &song);
    std::fs::remove_file(&path).unwrap();

    assert!(offline.is_some_and(|peaks| !peaks.is_empty()));
    assert_eq!((missing, refused), (None, None));
    assert!(
        request
            .join()
            .unwrap()
            .starts_with("GET /api/waveform?trackId=t1&songId=s1 ")
    );
}

#[test]
fn handed_songs_keep_their_level() {
    let handed: crate::api::HandedTrack =
        serde_json::from_str(r#"{"trackId":"a","title":"A","artist":"B","level":0.501}"#).unwrap();
    let tracks = [handed.into_native()];
    let level = |on| soundscape_core::native::handed_level(&tracks, 0, on);
    assert_eq!(level(true), Some(0.501));
    assert_eq!(level(false), None);
}
