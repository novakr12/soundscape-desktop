use super::*;
use crate::api::{self, FinderResponse};
use soundscape_core::native::Track;

#[test]
fn merges_finder_tracks_without_dropping_library_matches() {
    let lib = vec![
        Track {
            track_id: "1".into(),
            song_id: Some("s1".into()),
            title: "Image".into(),
            artist: "Magdalena Bay".into(),
            album: Some("Imaginal Disk".into()),
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        },
        Track {
            track_id: "2".into(),
            song_id: Some("s2".into()),
            title: "Tunnel Vision".into(),
            artist: "Magdalena Bay".into(),
            album: Some("Imaginal Disk".into()),
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        },
    ];
    let secondary = vec![
        Track {
            track_id: "dup".into(),
            song_id: Some("s1".into()),
            title: "Image".into(),
            artist: "Magdalena Bay".into(),
            album: None,
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        },
        Track {
            track_id: "3".into(),
            song_id: Some("s3".into()),
            title: "EXO".into(),
            artist: "Magdalena Bay".into(),
            album: None,
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        },
    ];
    let merged = merge_finder_tracks(&lib, &secondary);
    assert_eq!(merged.len(), 3);
    assert_eq!(merged[0].title, "Image");
    assert_eq!(merged[1].title, "Tunnel Vision");
    assert_eq!(merged[2].title, "EXO");
}

#[test]
fn builds_web_style_finder_items_with_fuzzy_pages_and_full_library() {
    let playlists = vec![("playlist:1".into(), "Late Night Drive".into())];
    let empty = build_finder_items("", &FinderResponse::default(), &[], &playlists, &[]);
    assert_eq!(empty.len(), FINDER_PAGES.len());
    assert_eq!(empty[0].kind_label, "Page");

    assert!(Query::new("npl").fuzzy_score("Now Playing").is_some());

    let mut resp = FinderResponse::default();
    resp.songs.push(api::FinderSong {
        track_id: "t1".into(),
        title: "Settings Song".into(),
        artist: "Various".into(),
        cover: None,
        plays: 4,
    });
    resp.artists.push(api::FinderArtist {
        artist_id: "a1".into(),
        name: "Magdalena Bay".into(),
        cover: None,
        plays: 20,
        listeners: 2,
    });
    let lib = vec![Track {
        track_id: "lib1".into(),
        song_id: Some("s-lib".into()),
        title: "Death & Romance".into(),
        artist: "Magdalena Bay".into(),
        album: Some("Imaginal Disk".into()),
        album_id: None,
        cover: None,
        gain: None,
        duration: None,
        local_path: None,
    }];

    let page_first = build_finder_items("set", &resp, &lib, &playlists, &[]);
    assert_eq!(page_first[0].title, "Settings");
    assert_eq!(page_first[0].kind_label, "Page");

    let music_first = build_finder_items("mag", &resp, &lib, &playlists, &[]);
    assert_eq!(music_first[0].kind_label, "Artist");
    assert_eq!(music_first[0].title, "Magdalena Bay");
    assert_eq!(music_first[1].kind_label, "Library");
    assert_eq!(music_first[1].title, "Death & Romance");
    assert!(
        music_first
            .iter()
            .any(|e| e.title == "Settings Song" && e.kind_label == "Song")
    );
}

#[test]
fn promotes_matching_artist_first_without_promoting_unrelated_or_weak_artists() {
    let mut resp = FinderResponse::default();
    resp.artists.push(api::FinderArtist {
        artist_id: "machine-girl".into(),
        name: "Machine Girl".into(),
        cover: None,
        plays: 40,
        listeners: 2,
    });
    resp.songs.push(api::FinderSong {
        track_id: "conway-intro".into(),
        title: "Conway Intro".into(),
        artist: "Conway the Machine".into(),
        cover: None,
        plays: 8,
    });
    let lib = vec![Track {
        track_id: "lib-conway".into(),
        song_id: Some("nav-conway".into()),
        title: "Scatter Brain".into(),
        artist: "Conway the Machine".into(),
        album: None,
        album_id: None,
        cover: Some("/covers/conway.jpg".into()),
        gain: None,
        duration: None,
        local_path: None,
    }];

    let conway_full = build_finder_items("conway the machine", &resp, &lib, &[], &[]);
    assert_eq!(conway_full[0].kind_label, "Artist");
    assert_eq!(conway_full[0].title, "Conway the Machine");
    assert_eq!(conway_full[0].cover.as_deref(), Some("/covers/conway.jpg"));

    let conway_prefix = build_finder_items("conway", &resp, &lib, &[], &[]);
    assert_eq!(conway_prefix[0].kind_label, "Artist");
    assert_eq!(conway_prefix[0].title, "Conway the Machine");
    assert_eq!(conway_prefix[1].title, "Conway Intro");

    let mut war_resp = FinderResponse::default();
    war_resp.songs.push(api::FinderSong {
        track_id: "war-song".into(),
        title: "War".into(),
        artist: "IDLES".into(),
        cover: None,
        plays: 5,
    });
    war_resp.artists.push(api::FinderArtist {
        artist_id: "warlock".into(),
        name: "Warlock".into(),
        cover: None,
        plays: 25,
        listeners: 2,
    });
    let war_prefix_artist = build_finder_items("war", &war_resp, &[], &[], &[]);
    assert_eq!(war_prefix_artist[0].kind_label, "Song");
    assert_eq!(war_prefix_artist[0].title, "War");
    assert_eq!(war_prefix_artist[1].kind_label, "Artist");
    assert_eq!(war_prefix_artist[1].title, "Warlock");

    war_resp.artists.push(api::FinderArtist {
        artist_id: "war".into(),
        name: "War".into(),
        cover: None,
        plays: 10,
        listeners: 1,
    });
    let war_exact_artist = build_finder_items("war", &war_resp, &[], &[], &[]);
    assert_eq!(war_exact_artist[0].kind_label, "Artist");
    assert_eq!(war_exact_artist[0].title, "War");
}

#[test]
fn ranks_played_unplayed_and_local_tracks_equally() {
    let mut resp = FinderResponse::default();
    resp.songs.push(api::FinderSong {
        track_id: "played-1".into(),
        title: "Eternal War".into(),
        artist: "Bolt Thrower".into(),
        cover: None,
        plays: 99,
    });
    resp.songs.push(api::FinderSong {
        track_id: "played-tie".into(),
        title: "Alpha".into(),
        artist: "Artist B".into(),
        cover: None,
        plays: 50,
    });

    let lib = vec![Track {
        track_id: "lib-war".into(),
        song_id: Some("nav-war".into()),
        title: "War".into(),
        artist: "Heaven Pierce Her".into(),
        album: None,
        album_id: None,
        cover: None,
        gain: None,
        duration: None,
        local_path: None,
    }];

    let local = vec![soundscape_core::native::LocalTrack {
        album_tagged: true,
        album_artist: None,
        folder: "/music".into(),
        file_name: "alpha.flac".into(),
        track_number: None,
        disc_number: None,
        track: Track {
            track_id: "local:alpha".into(),
            song_id: None,
            title: "Alpha".into(),
            artist: "Artist A".into(),
            album: None,
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: Some("/music/alpha.flac".into()),
        },
    }];

    let war_items = build_finder_items("war", &resp, &lib, &[], &local);
    assert_eq!(war_items[0].title, "War");
    assert_eq!(war_items[0].kind_label, "Library");
    assert_eq!(war_items[1].title, "Eternal War");
    assert_eq!(war_items[1].kind_label, "Song");

    let alpha_items = build_finder_items("alpha", &resp, &lib, &[], &local);
    assert_eq!(alpha_items[0].kind_label, "Local");
    assert_eq!(alpha_items[0].detail, "Artist A");
    assert_eq!(alpha_items[1].kind_label, "Song");
    assert_eq!(alpha_items[1].detail, "Artist B");
}

#[test]
fn collapses_featured_and_multi_artist_song_variants_while_keeping_remixes() {
    let mut resp = FinderResponse::default();
    resp.songs.push(api::FinderSong {
        track_id: "pendulum-in-flames-self-vs-self".into(),
        title: "Self vs. Self".into(),
        artist: "Pendulum • In Flames".into(),
        cover: None,
        plays: 2,
    });
    resp.songs.push(api::FinderSong {
        track_id: "pendulum-self-vs-self".into(),
        title: "Self vs. Self".into(),
        artist: "Pendulum".into(),
        cover: None,
        plays: 5,
    });
    resp.songs.push(api::FinderSong {
        track_id: "pendulum-self-vs-self-remix".into(),
        title: "Self vs. Self (Remix)".into(),
        artist: "Pendulum".into(),
        cover: None,
        plays: 1,
    });
    let lib = vec![Track {
        track_id: "pendulum-in-flames-self-vs-self".into(),
        song_id: Some("nav-self".into()),
        title: "Self vs. Self (feat. In Flames)".into(),
        artist: "Pendulum • In Flames".into(),
        album: Some("Immersion".into()),
        album_id: None,
        cover: Some("/covers/immersion.jpg".into()),
        gain: None,
        duration: Some(285.0),
        local_path: None,
    }];
    let local = vec![soundscape_core::native::LocalTrack {
        album_tagged: true,
        album_artist: None,
        folder: "/music".into(),
        file_name: "self.flac".into(),
        track_number: None,
        disc_number: None,
        track: Track {
            track_id: "local:self".into(),
            song_id: None,
            title: "Self vs. Self".into(),
            artist: "Pendulum feat. In Flames".into(),
            album: Some("Immersion".into()),
            album_id: None,
            cover: None,
            gain: None,
            duration: Some(285.0),
            local_path: Some("/music/self.flac".into()),
        },
    }];

    let items = build_finder_items("self vs self", &resp, &lib, &[], &local);
    let song_items: Vec<_> = items
        .iter()
        .filter(|item| matches!(item.kind, super::FinderEntryKind::Song(_)))
        .collect();
    assert_eq!(song_items.len(), 2);
    assert_eq!(song_items[0].title, "Self vs. Self");
    assert_eq!(song_items[0].detail, "Pendulum · Immersion");
    if let super::FinderEntryKind::Song(track) = &song_items[0].kind {
        assert_eq!(track.song_id.as_deref(), Some("nav-self"));
        assert_eq!(track.local_path.as_deref(), Some("/music/self.flac"));
    } else {
        panic!("expected song entry");
    }
    assert_eq!(song_items[1].title, "Self vs. Self (Remix)");
}

#[test]
fn prefers_navidrome_and_local_covers_over_stale_external_cover() {
    let mut resp = FinderResponse::default();
    resp.songs.push(api::FinderSong {
        track_id: "pendulum-self-vs-self".into(),
        title: "Self vs. Self".into(),
        artist: "Pendulum".into(),
        cover: Some("https://cdn.example/rock-defiance.jpg".into()),
        plays: 2,
    });
    resp.songs.push(api::FinderSong {
        track_id: "pendulum-in-flames-self-vs-self".into(),
        title: "Self vs. Self".into(),
        artist: "Pendulum • In Flames".into(),
        cover: Some("/api/cover/pendulum-in-flames-self-vs-self".into()),
        plays: 7,
    });

    let song_only_items = build_finder_items("self vs self", &resp, &[], &[], &[]);
    let song_only: Vec<_> = song_only_items
        .iter()
        .filter(|item| matches!(item.kind, super::FinderEntryKind::Song(_)))
        .collect();
    assert_eq!(song_only.len(), 1);
    assert_eq!(song_only[0].detail, "Pendulum");
    assert_eq!(
        song_only[0].cover.as_deref(),
        Some("/api/cover/pendulum-in-flames-self-vs-self")
    );

    let lib = vec![Track {
        track_id: "pendulum-self-vs-self".into(),
        song_id: Some("nav-self".into()),
        title: "Self vs. Self".into(),
        artist: "Pendulum".into(),
        album: Some("Immersion".into()),
        album_id: None,
        cover: Some("/api/music/cover/immersion".into()),
        gain: None,
        duration: Some(285.0),
        local_path: None,
    }];
    let with_lib_items = build_finder_items("self vs self", &resp, &lib, &[], &[]);
    let with_lib: Vec<_> = with_lib_items
        .iter()
        .filter(|item| matches!(item.kind, super::FinderEntryKind::Song(_)))
        .collect();
    assert_eq!(with_lib.len(), 1);
    assert_eq!(with_lib[0].detail, "Pendulum · Immersion");
    assert_eq!(
        with_lib[0].cover.as_deref(),
        Some("/api/music/cover/immersion")
    );
}

#[test]
fn promotes_matching_albums_ahead_of_songs_without_promoting_artist_only_queries() {
    let mut resp = FinderResponse::default();
    resp.songs.push(api::FinderSong {
        track_id: "eno-title".into(),
        title: "Taking Tiger Mountain".into(),
        artist: "Brian Eno".into(),
        cover: None,
        plays: 3,
    });
    resp.albums.push(api::FinderAlbum {
        album_id: "brian-eno-taking-tiger-mountain-by-strategy".into(),
        title: "Taking Tiger Mountain (by Strategy)".into(),
        artist: "Brian Eno".into(),
        cover: Some("/api/cover/tiger".into()),
        plays: 1,
        href: Some("/music?album=al-tiger".into()),
    });
    resp.albums.push(api::FinderAlbum {
        album_id: "pendulum-immersion".into(),
        title: "Immersion".into(),
        artist: "Pendulum".into(),
        cover: None,
        plays: 2,
        href: None,
    });
    let lib = vec![
        Track {
            track_id: "eno-1".into(),
            song_id: Some("nav-1".into()),
            title: "Burning Airlines Give You So Much More".into(),
            artist: "Brian Eno".into(),
            album: Some("Taking Tiger Mountain (by Strategy)".into()),
            album_id: Some("al-tiger".into()),
            cover: Some("/api/navidrome/cover/al-tiger".into()),
            gain: None,
            duration: None,
            local_path: None,
        },
        Track {
            track_id: "pendulum-1".into(),
            song_id: Some("nav-2".into()),
            title: "Watercolour".into(),
            artist: "Pendulum".into(),
            album: Some("Hold Your Colour".into()),
            album_id: Some("al-hyc".into()),
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        },
    ];
    let local = vec![soundscape_core::native::LocalTrack {
        album_tagged: true,
        album_artist: Some("Bjork Band".into()),
        folder: "/music".into(),
        file_name: "01.flac".into(),
        track_number: None,
        disc_number: None,
        track: Track {
            track_id: "local:vespertine".into(),
            song_id: None,
            title: "Hidden Place".into(),
            artist: "Bjork".into(),
            album: Some("Vespertine".into()),
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: Some("/music/vespertine/01.flac".into()),
        },
    }];

    // Searching an album prefix puts the Album first ahead of songs from that album (including title track).
    let tiger = build_finder_items("taking tiger mountain", &resp, &lib, &[], &local);
    assert_eq!(tiger[0].kind_label, "Album");
    assert_eq!(tiger[0].title, "Taking Tiger Mountain (by Strategy)");
    if let super::FinderEntryKind::Album { node, is_local, .. } = &tiger[0].kind {
        assert_eq!(node.as_deref(), Some("album:al-tiger"));
        assert!(!is_local);
    } else {
        panic!("expected album entry");
    }
    assert_eq!(tiger[1].title, "Taking Tiger Mountain");

    // Word-boundary phrase inside an album title also promotes the Album first.
    let tiger_phrase = build_finder_items("tiger mountain", &resp, &lib, &[], &local);
    assert_eq!(tiger_phrase[0].kind_label, "Album");
    assert_eq!(tiger_phrase[0].title, "Taking Tiger Mountain (by Strategy)");

    // Searching an unplayed Navidrome album synthesized from library promotes it ahead of songs too.
    let hyc = build_finder_items("hold your colour", &resp, &lib, &[], &local);
    assert_eq!(hyc[0].kind_label, "Album");
    assert_eq!(hyc[0].title, "Hold Your Colour");

    // Searching a local album promotes it as a local album entry.
    let vespertine = build_finder_items("vespertine", &resp, &lib, &[], &local);
    assert_eq!(vespertine[0].kind_label, "Album");
    assert_eq!(vespertine[0].title, "Vespertine");
    assert!(matches!(
        &vespertine[0].kind,
        super::FinderEntryKind::Album { artist, is_local: true, .. } if artist == "Bjork Band"
    ));

    let by_album_artist = build_finder_items("bjork band", &resp, &lib, &[], &local);
    assert!(
        by_album_artist
            .iter()
            .any(|entry| entry.kind_label == "Album" && entry.title == "Vespertine")
    );

    // Searching by artist name alone promotes the Artist first and keeps albums below songs.
    let artist_only = build_finder_items("pendulum", &resp, &lib, &[], &local);
    assert_eq!(artist_only[0].kind_label, "Artist");
    assert_eq!(artist_only[0].title, "Pendulum");
    let first_song = artist_only
        .iter()
        .position(|e| matches!(e.kind, super::FinderEntryKind::Song(_)))
        .unwrap();
    let immersion_pos = artist_only
        .iter()
        .position(|e| e.kind_label == "Album" && e.title == "Immersion")
        .unwrap();
    assert!(first_song < immersion_pos);
}
