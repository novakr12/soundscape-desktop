use super::*;
use crate::api::{ApiError, HandedTrack, LibraryItem, LibraryPage, RadioSeed, RemoteCommand};
use playback::tests::paused_snapshot;
use soundscape_core::native::{Command, LocalScanResult, LocalTrack, OfflineGroupKind, SavedQueue};
use soundscape_core::native_link;
use std::sync::atomic::{AtomicU32, Ordering};
use tokio::runtime::{Builder, Runtime};

struct TestApp {
    app: App,
    runtime: Option<Runtime>,
    dir: PathBuf,
}

impl TestApp {
    fn start() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "soundscape-app-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let config = Config {
            server: Some("http://127.0.0.1:9".into()),
            user: Some("listener".into()),
            token: Some("secret".into()),
            theme: Some("dark".into()),
            muted: true,
            ..Config::default()
        };
        config.save(&dir).unwrap();
        Self {
            app: App::new(dir.clone(), config, false, DesktopBridge::idle()),
            runtime: Some(
                Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_all()
                    .build()
                    .unwrap(),
            ),
            dir,
        }
    }

    fn send(&mut self, message: Message) {
        let _entered = self.runtime.as_ref().unwrap().enter();
        drop(self.app.update(message));
    }

    fn wait_for(&mut self, wanted: impl Fn(&App) -> bool) {
        let until = Instant::now() + Duration::from_secs(30);
        while !wanted(&self.app) {
            assert!(Instant::now() < until, "queue: {:?}", self.queue());
            std::thread::sleep(Duration::from_millis(10));
            self.send(Message::Tick);
        }
    }

    fn restart(&mut self) {
        self.app = App::new(self.dir.clone(), self.saved(), false, DesktopBridge::idle());
        let _entered = self.runtime.as_ref().unwrap().enter();
        drop(self.app.restore_queue());
    }

    fn restart_with(&mut self, names: &[&str], position: usize) {
        let saved = SavedQueue {
            server: "http://127.0.0.1:9/".into(),
            user: None,
            tracks: songs(names).to_vec(),
            position,
            time: 12.0,
            repeat: "all".into(),
            shuffle: false,
            unshuffled: None,
        };
        native_link::save_saved_queue(&self.dir, &saved).unwrap();
        self.restart();
        self.wait_for(|app| app.snapshot.is_some());
    }

    fn saved(&self) -> Config {
        Config::load(&self.dir)
    }

    fn queue(&self) -> Vec<&str> {
        ids(&self.app.queue_tracks)
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.app.player = None;
        drop(self.runtime.take());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn song(id: &str) -> Track {
    Track {
        track_id: id.into(),
        title: id.into(),
        ..paused_snapshot().track
    }
}

fn songs(names: &[&str]) -> Arc<[Track]> {
    names.iter().map(|id| song(id)).collect()
}

fn ids(tracks: &[Track]) -> Vec<&str> {
    tracks.iter().map(|track| track.track_id.as_str()).collect()
}

fn page(names: &[&str]) -> LibraryPage {
    LibraryPage {
        connected: true,
        title: "Page".into(),
        items: names
            .iter()
            .map(|id| LibraryItem::Song {
                track: serde_json::from_value(serde_json::json!({
                    "trackId": id,
                    "title": id,
                    "artist": "Artist",
                }))
                .unwrap(),
            })
            .collect(),
    }
}

fn failed<T>() -> Result<T, ApiError> {
    Err(ApiError::Message("The server said no.".into()))
}

#[test]
fn a_heart_the_server_refuses_goes_back() {
    let mut test = TestApp::start();
    test.app.snapshot = Some(paused_snapshot());
    test.app.extras.loved_track_id = Some("1".into());
    for before in [false, true] {
        test.app.extras.loved = before;
        test.app.status_error = None;
        test.send(Message::ToggleLove);
        assert_eq!(test.app.extras.loved, !before);
        test.send(Message::LoveSaved("1".into(), !before, failed()));
        assert_eq!(test.app.extras.loved, before);
        assert_eq!(
            test.app.status_error.as_deref(),
            Some("The server said no.")
        );
    }

    test.app.extras.loved_track_id = Some("2".into());
    test.app.extras.loved = true;
    test.send(Message::LoveSaved("1".into(), true, failed()));
    assert!(test.app.extras.loved);
}

#[test]
fn a_heart_tapped_before_the_answer_arrives_stays() {
    let mut test = TestApp::start();
    test.app.snapshot = Some(paused_snapshot());
    test.app.extras.loved_track_id = Some("1".into());
    test.send(Message::ToggleLove);
    test.send(Message::LovedLoaded("1".into(), Some(false)));
    assert!(test.app.extras.loved);
}

#[test]
fn a_late_album_or_folder_answer_does_not_replace_a_newer_choice() {
    let mut test = TestApp::start();
    test.send(Message::PlayFolderNode("album:old".into()));
    let old = test.app.playback.play_request;
    test.send(Message::PlayFolderNode("library:new".into()));
    let new = test.app.playback.play_request;
    let old_answer =
        |request| Message::FolderPlayLoaded("album:old".into(), Ok(page(&["old"])), request);
    test.send(old_answer(old));
    assert!(test.queue().is_empty());
    test.send(Message::FolderPlayLoaded(
        "library:new".into(),
        Ok(page(&["new"])),
        new,
    ));
    assert_eq!(test.queue(), ["new"]);
    test.send(old_answer(old));
    assert_eq!(test.queue(), ["new"]);

    test.send(Message::PlayFolderNode("album:old".into()));
    let old = test.app.playback.play_request;
    test.send(Message::PlayTracks(songs(&["picked"]), 0));
    test.send(old_answer(old));
    test.send(Message::FinderAlbumActionLoaded {
        action: FinderAction::Play,
        tracks: Ok(songs(&["found"])),
        request: old,
    });
    assert_eq!(test.queue(), ["picked"]);

    test.send(Message::PlayFolderNode("album:old".into()));
    let old = test.app.playback.play_request;
    test.send(Message::RemoteCommandsReceived {
        commands: vec![RemoteCommand::Take {
            tracks: vec![HandedTrack::from_native(&song("handed"))],
            position: 0,
            time: 0.0,
            playing: false,
        }],
        report_if_empty: false,
    });
    test.send(old_answer(old));
    assert_eq!(test.queue(), ["handed"]);
}

#[test]
fn the_latest_of_shuffle_radio_and_album_wins() {
    let seed = RadioSeed::Artist {
        artist_id: "a".into(),
        name: "Artist".into(),
    };
    let shuffled = |account_gen| {
        Message::LibraryLoaded(SHUFFLE_NODE.into(), account_gen, Ok(page(&["shuffled"])))
    };
    let radio = |generation| Message::RadioStarted {
        generation,
        seed: seed.clone(),
        result: Ok(songs(&["radio"]).to_vec()),
    };
    let album =
        |request| Message::FolderPlayLoaded("album:a".into(), Ok(page(&["album"])), request);

    let mut test = TestApp::start();
    let account_gen = test.app.nav.account_gen;
    test.send(Message::LoadNode(SHUFFLE_NODE.into()));
    test.send(Message::PlayTracks(songs(&["picked"]), 0));
    test.send(shuffled(account_gen));
    assert_eq!(test.queue(), ["picked"]);

    test.send(Message::PlayFolderNode("album:a".into()));
    let request = test.app.playback.play_request;
    test.send(Message::LoadNode(SHUFFLE_NODE.into()));
    test.send(album(request));
    assert_eq!(test.queue(), ["picked"]);
    test.send(shuffled(account_gen));
    assert_eq!(test.queue(), ["shuffled"]);

    test.send(Message::StartRadio(seed.clone()));
    let generation = test.app.radio.generation;
    test.send(Message::PlayFolderNode("album:a".into()));
    let request = test.app.playback.play_request;
    test.send(radio(generation));
    assert_eq!(test.queue(), ["shuffled"]);
    assert!(!test.app.radio.starting);
    test.send(album(request));
    assert_eq!(test.queue(), ["album"]);

    test.send(Message::PlayFolderNode("album:a".into()));
    let request = test.app.playback.play_request;
    test.send(Message::StartRadio(seed.clone()));
    let generation = test.app.radio.generation;
    test.send(Message::LoadNode(SHUFFLE_NODE.into()));
    test.send(Message::StartRadio(seed.clone()));
    let newest = test.app.radio.generation;
    test.send(shuffled(account_gen));
    test.send(album(request));
    test.send(radio(generation));
    assert_eq!(test.queue(), ["album"]);
    test.send(radio(newest));
    assert_eq!(test.queue(), ["radio"]);
    assert!(test.app.radio.active.is_some());
}

fn scanned(folder: &str, id: &str) -> LocalScanResult {
    LocalScanResult {
        tracks: vec![LocalTrack {
            track: song(id),
            album_tagged: false,
            album_artist: None,
            folder: folder.into(),
            file_name: format!("{id}.mp3"),
            disc_number: None,
            track_number: None,
        }],
        dir_counts: vec![(folder.into(), 1)],
        warnings: Vec::new(),
    }
}

#[test]
fn a_folder_added_during_a_scan_is_scanned_too() {
    let mut test = TestApp::start();
    let folders = ["one", "two"].map(|name| test.dir.join(name).to_string_lossy().into_owned());
    for folder in &folders {
        test.send(Message::LocalDirInputChanged(folder.clone()));
        test.send(Message::AddLocalDirSubmitted);
    }
    assert_eq!(test.saved().local_dirs, folders);
    assert!(test.app.local.scanning);

    test.send(Message::LocalFilesScanned(scanned(&folders[0], "a")));
    assert!(test.app.local.scanning);
    test.send(Message::LocalFilesScanned(scanned(&folders[1], "b")));
    assert!(!test.app.local.scanning);
    assert_eq!(ids(&test.app.local.songs_pool), ["b"]);
}

#[test]
fn folders_removed_during_a_scan_leave_no_songs() {
    let mut test = TestApp::start();
    let folder = test.dir.join("one").to_string_lossy().into_owned();
    test.send(Message::LocalDirInputChanged(folder.clone()));
    test.send(Message::AddLocalDirSubmitted);
    test.send(Message::RemoveLocalDir(folder.clone()));
    test.send(Message::LocalFilesScanned(scanned(&folder, "a")));
    assert!(test.app.local.songs_pool.is_empty());
    assert!(!test.app.local.scanning);
    assert!(test.saved().local_dirs.is_empty());
}

#[test]
fn removing_a_download_stops_it_and_it_stays_removed() {
    for remove in [
        Message::RemoveOfflineGroup("album:x".into()),
        Message::RemoveAllOffline,
    ] {
        let mut test = TestApp::start();
        let offline = test.dir.join("offline");
        std::fs::create_dir_all(&offline).unwrap();
        let downloaded = |id: &str| {
            let file_name = format!("{id}.mp3");
            std::fs::write(offline.join(&file_name), "song").unwrap();
            Message::OfflineTrackDownloaded {
                group_key: "album:x".into(),
                track: Box::new(song(id)),
                result: Ok((file_name, 4)),
            }
        };
        test.send(Message::StartOfflineDownload {
            group_key: "album:x".into(),
            kind: OfflineGroupKind::Album,
            title: "X".into(),
            subtitle: None,
            cover: None,
            tracks: songs(&["a", "b", "c"]),
        });
        test.send(downloaded("a"));
        assert_eq!(test.app.offline.store.groups()[0].track_ids, ["a"]);

        let (_, running) = Task::future(std::future::pending::<()>()).abortable();
        let job = test.app.offline.job.as_mut().unwrap();
        assert!(job.task.is_some());
        job.task = Some(running.clone().abort_on_drop());
        test.send(remove);
        assert!(running.is_aborted());

        test.send(downloaded("b"));
        assert!(test.app.offline.job.is_none());
        let after_restart = OfflineStore::load(&test.dir);
        for store in [&test.app.offline.store, &after_restart] {
            assert!(store.groups().is_empty());
            assert_eq!(store.total_tracks(), 0);
        }
        assert!(!offline.join("a.mp3").exists());
        assert!(!offline.join("b.mp3").exists());
    }
}

#[test]
fn a_song_added_late_keeps_the_next_picker_open() {
    let mut test = TestApp::start();
    test.send(Message::OpenPlaylistPicker(song("a")));
    test.send(Message::AddTrackToPlaylist {
        playlist_id: "p1".into(),
        playlist_name: "Mix".into(),
    });
    test.send(Message::ClosePlaylistPicker);
    test.send(Message::OpenPlaylistPicker(song("b")));
    test.send(Message::PlaylistTrackAdded {
        playlist_name: "Mix".into(),
        result: Ok(Some("p1".into())),
    });
    assert_eq!(
        test.app
            .playlists
            .picker_track
            .as_ref()
            .map(|track| track.track_id.as_str()),
        Some("b")
    );
    assert_eq!(test.app.playlists.notice.as_deref(), Some("Added to Mix"));

    test.send(Message::PlaylistTrackAdded {
        playlist_name: "Mix".into(),
        result: failed(),
    });
    assert!(test.app.playlists.picker_error.is_none());
    assert_eq!(
        test.app.playlists.notice.as_deref(),
        Some("The server said no.")
    );

    test.send(Message::AddTrackToPlaylist {
        playlist_id: "p1".into(),
        playlist_name: "Mix".into(),
    });
    test.send(Message::PlaylistTrackAdded {
        playlist_name: "Mix".into(),
        result: failed(),
    });
    assert!(test.app.playlists.picker_track.is_some());
    assert_eq!(
        test.app.playlists.picker_error.as_deref(),
        Some("The server said no.")
    );
    assert!(!test.app.playlists.picker_busy);

    test.send(Message::AddTrackToPlaylist {
        playlist_id: "p1".into(),
        playlist_name: "Mix".into(),
    });
    test.send(Message::PlaylistTrackAdded {
        playlist_name: "Mix".into(),
        result: Ok(Some("p1".into())),
    });
    assert!(test.app.playlists.picker_track.is_none());
}

#[test]
fn late_pages_do_not_replace_the_open_one() {
    let mut test = TestApp::start();
    test.send(Message::OpenArtist {
        name: "Old".into(),
        cover: None,
    });
    test.send(Message::OpenArtist {
        name: "New".into(),
        cover: None,
    });
    test.send(Message::ArtistDetailLoaded(
        "Old".into(),
        Box::new(Ok(ArtistDetail {
            name: "Old".into(),
            ..ArtistDetail::default()
        })),
    ));
    let detail = test.app.nav.artist_detail.as_ref().unwrap();
    assert_eq!(detail.name, "New");
    assert!(detail.loading);

    test.send(Message::OpenAlbum {
        artist: "Artist".into(),
        title: "Old".into(),
        cover: None,
    });
    test.send(Message::OpenAlbum {
        artist: "Artist".into(),
        title: "New".into(),
        cover: None,
    });
    test.send(Message::AlbumDetailLoaded(
        "Artist".into(),
        "Old".into(),
        Box::new(Ok(AlbumDetail {
            artist: "Artist".into(),
            title: "Old".into(),
            ..AlbumDetail::default()
        })),
    ));
    let detail = test.app.nav.album_detail.as_ref().unwrap();
    assert_eq!(detail.title, "New");
    assert!(detail.loading);

    let account_gen = test.app.nav.account_gen;
    test.send(Message::LoadNode("album:old".into()));
    test.send(Message::LoadNode("album:new".into()));
    test.send(Message::LibraryLoaded(
        "album:old".into(),
        account_gen,
        Ok(page(&["old"])),
    ));
    assert!(test.app.nav.page_loading);
    assert!(test.app.nav.page_songs.is_empty());
    test.send(Message::LibraryLoaded(
        "album:new".into(),
        account_gen,
        Ok(page(&["new"])),
    ));
    assert_eq!(ids(&test.app.nav.page_songs), ["new"]);
    assert!(!test.app.nav.page_loading);
}

#[test]
fn late_finder_answers_for_an_older_search_are_ignored() {
    let mut test = TestApp::start();
    let found = |id: &str| FinderResponse {
        songs: vec![
            serde_json::from_value(serde_json::json!({
                "trackId": id,
                "title": id,
                "artist": "Artist",
            }))
            .unwrap(),
        ],
        ..FinderResponse::default()
    };
    test.send(Message::FinderInputChanged("old".into()));
    test.send(Message::FinderInputChanged("new".into()));
    test.send(Message::FinderLoaded("old".into(), Ok(found("old"))));
    test.send(Message::FinderLibraryLoaded(
        "old".into(),
        Ok(page(&["old"])),
    ));
    assert!(test.app.finder.results.songs.is_empty());
    assert!(test.app.finder.library.is_empty());
    assert!(test.app.finder.loading);

    test.send(Message::FinderLoaded("new".into(), Ok(found("new"))));
    test.send(Message::FinderLibraryLoaded(
        "new".into(),
        Ok(page(&["new"])),
    ));
    assert_eq!(test.app.finder.results.songs[0].track_id, "new");
    assert_eq!(ids(&test.app.finder.library), ["new"]);
    assert!(!test.app.finder.loading);
}

#[test]
fn an_album_from_the_finder_that_fails_says_why() {
    let mut test = TestApp::start();
    let request = test.app.playback.play_request;
    test.send(Message::FinderAlbumActionLoaded {
        action: FinderAction::Play,
        tracks: failed(),
        request,
    });
    assert_eq!(
        test.app.status_error.as_deref(),
        Some("The server said no.")
    );
}

#[test]
fn failed_playlist_saves_keep_what_you_typed() {
    let mut test = TestApp::start();
    test.send(Message::PlaylistNewNameChanged("Trip".into()));
    test.send(Message::CreatePlaylist);
    assert!(test.app.playlists.creating);
    test.send(Message::PlaylistCreated {
        name: "Trip".into(),
        result: failed(),
    });
    assert_eq!(test.app.playlists.new_name, "Trip");
    assert!(!test.app.playlists.creating);
    assert_eq!(
        test.app.playlists.notice.as_deref(),
        Some("The server said no.")
    );

    test.app.queue_tracks = songs(&["a"]).to_vec();
    test.send(Message::ToggleSaveQueuePlaylist);
    test.send(Message::QueueSaveNameChanged("Trip".into()));
    test.send(Message::SaveQueuePlaylistSubmitted);
    assert!(test.app.playlists.queue_saving);
    test.send(Message::QueuePlaylistSavedResult(failed()));
    assert!(test.app.playlists.queue_save_open);
    assert_eq!(test.app.playlists.queue_save_name, "Trip");
    assert!(!test.app.playlists.queue_saving);
    assert_eq!(
        test.app.playlists.queue_save_error.as_deref(),
        Some("The server said no.")
    );
}

#[test]
fn every_screen_opens_empty_and_while_long_lists_shrink() {
    let mut test = TestApp::start();
    test.app.config.local_dirs = vec!["/music".into()];
    test.app.local.scanned = true;
    let screens = [
        Screen::Library("albums:added".into()),
        Screen::Library("playlist:p".into()),
        Screen::Artist { name: "A".into() },
        Screen::Album {
            artist: "A".into(),
            title: "T".into(),
        },
        Screen::Song {
            track_id: "1".into(),
            title: "T".into(),
            artist: "A".into(),
        },
        Screen::Theater,
        Screen::Queue,
        Screen::LocalFiles,
        Screen::Offline,
        Screen::Devices,
        Screen::Settings,
    ];
    let many: Vec<String> = (0..300).map(|i| i.to_string()).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    for count in [0, 300, 90, 1] {
        for screen in &screens {
            test.send(Message::SwitchScreen(screen.clone()));
            if let Screen::Library(node) = screen {
                let account_gen = test.app.nav.account_gen;
                test.send(Message::LibraryLoaded(
                    node.clone(),
                    account_gen,
                    Ok(page(&many[..count])),
                ));
            }
            test.app.queue_tracks = songs(&many[..count]).to_vec();
            test.app.local.songs_pool = songs(&many[..count]);
            for message in [
                Message::LibraryScrolled(20_000.0, 600.0),
                Message::QueueScrolled(20_000.0, 600.0),
                Message::LocalScrolled(20_000.0, 600.0),
            ] {
                test.send(message);
            }
            assert_eq!(test.app.nav.screen, *screen);
            drop(test.app.view(window::Id::unique()));
        }
    }
}

#[test]
fn quitting_keeps_the_queue_volume_and_device() {
    let mut test = TestApp::start();
    let device = test.app.devices.id.clone();
    test.restart_with(&["a", "b", "c"], 1);
    test.send(Message::VolumeChanged(0.3));
    test.app.send_command(Command::RemoveAt(2));
    test.wait_for(|app| ids(&app.queue_tracks) == ["a", "b"]);
    drop(test.app.quit_app());

    test.restart();
    test.wait_for(|app| app.snapshot.is_some());
    assert_eq!(test.queue(), ["a", "b"]);
    assert_eq!(test.app.queue_position, 1);
    let shown = test.app.snapshot.clone().unwrap();
    assert_eq!((shown.time, shown.playing), (12.0, false));
    assert_eq!(shown.repeat, "all");
    assert_eq!(test.app.playback.volume, 0.3);
    assert_eq!(test.app.devices.id, device);
}

#[test]
fn closing_keeps_the_window_size_but_not_the_mini_one() {
    let mut test = TestApp::start();
    test.send(Message::WindowResized(1000.0, 640.0));
    test.send(Message::CloseRequested(window::Id::unique()));
    assert_eq!(test.saved().window_size, Some((1000, 640)));

    test.restart();
    test.send(Message::WindowResized(900.0, 600.0));
    test.send(Message::ToggleMiniMode);
    test.send(Message::WindowResized(360.0, 178.0));
    test.send(Message::CloseRequested(window::Id::unique()));
    assert_eq!(test.saved().window_size, Some((1000, 640)));
}

#[test]
fn signing_out_forgets_the_login_and_the_queue() {
    let mut test = TestApp::start();
    test.restart_with(&["a", "b"], 0);
    test.send(Message::Disconnect);
    assert!(test.queue().is_empty());
    let saved = test.saved();
    assert_eq!((saved.token, saved.user), (None, None));
    assert!(!native_link::queue_path(&test.dir).exists());
}

#[test]
fn another_user_never_sees_or_loses_the_saved_queue() {
    let mut test = TestApp::start();
    test.restart_with(&["a", "b"], 0);
    let sign_in = |test: &mut TestApp, user: &str| {
        test.send(Message::SignInAgain);
        let server = Url::parse("http://127.0.0.1:9").unwrap();
        let login = (server, "new".into(), user.to_string());
        test.send(Message::ConnectionValidated(Ok(login)));
    };
    sign_in(&mut test, "other");
    assert!(test.queue().is_empty());
    test.send(Message::PlayTracks(songs(&["c"]), 0));
    sign_in(&mut test, "listener");
    assert_eq!(test.queue(), ["a", "b"]);
    sign_in(&mut test, "other");
    assert_eq!(test.queue(), ["c"]);
}

#[test]
fn an_older_queue_save_never_replaces_a_newer_one() {
    let mut test = TestApp::start();
    test.restart_with(&["a", "b"], 0);
    let path = native_link::queue_path(&test.dir);
    let saves = test.app.queue_saves.clone();

    let late = saves.next();
    drop(test.app.quit_app());
    saves.write_if_newest(late, || std::fs::write(&path, "older").unwrap());
    test.restart();
    assert_eq!(test.queue(), ["a", "b"]);

    let saves = test.app.queue_saves.clone();
    let late = saves.next();
    test.send(Message::Disconnect);
    saves.write_if_newest(late, || std::fs::write(&path, "older").unwrap());
    assert!(!path.exists());
}

#[test]
fn a_failed_move_to_another_device_keeps_playing_here() {
    let mut test = TestApp::start();
    test.send(Message::PlayTracks(songs(&["a", "b"]), 0));
    let playing = |app: &App| app.snapshot.as_ref().is_some_and(|now| now.playing);
    test.wait_for(playing);
    test.send(Message::TransferToDevice("phone".into()));
    test.wait_for(|app| !playing(app));
    test.send(Message::TransferDone {
        was_playing: true,
        result: failed(),
    });
    test.wait_for(playing);
    assert_eq!(
        test.app.devices.error.as_deref(),
        Some("The server said no.")
    );
}

#[test]
fn remote_commands_change_the_right_songs_and_ignore_impossible_ones() {
    let mut test = TestApp::start();
    test.restart_with(&["a", "b", "c", "d", "e"], 1);
    let received = |commands| Message::RemoteCommandsReceived {
        commands,
        report_if_empty: false,
    };
    test.send(received(vec![RemoteCommand::Remove { ahead: 1 }]));
    test.wait_for(|app| ids(&app.queue_tracks) == ["a", "b", "d", "e"]);
    test.send(received(vec![
        RemoteCommand::Move { from: 1, to: 2 },
        RemoteCommand::Remove { ahead: 0 },
        RemoteCommand::Remove { ahead: 3 },
        RemoteCommand::Jump { ahead: 0 },
        RemoteCommand::Jump { ahead: 3 },
        RemoteCommand::Move { from: 0, to: 1 },
        RemoteCommand::Move { from: 1, to: 3 },
        RemoteCommand::Enqueue {
            track: HandedTrack::from_native(&song("f")),
            next: false,
        },
    ]));
    test.wait_for(|app| ids(&app.queue_tracks) == ["a", "b", "e", "d", "f"]);
    assert_eq!(test.app.queue_position, 1);
    test.send(received(vec![RemoteCommand::Jump { ahead: 2 }]));
    test.wait_for(|app| app.queue_position == 3);
}

const ALBUM: [&str; 20] = [
    "s00", "s01", "s02", "s03", "s04", "s05", "s06", "s07", "s08", "s09", "s10", "s11", "s12",
    "s13", "s14", "s15", "s16", "s17", "s18", "s19",
];

fn shuffle_on(app: &App) -> bool {
    app.snapshot.as_ref().is_some_and(|now| now.shuffle)
}

#[test]
fn shuffle_stays_on_for_the_next_album_and_turning_it_off_restores_its_order() {
    let mut test = TestApp::start();
    test.send(Message::PlayTracks(songs(&["a", "b"]), 0));
    test.send(Message::ToggleShuffle);
    test.wait_for(shuffle_on);

    let mut rest = ALBUM;
    rest.rotate_left(3);
    for _ in 0..2 {
        test.send(Message::PlayTracks(songs(&ALBUM), 3));
        assert_eq!(test.queue()[0], "s03");
        assert_eq!(test.app.queue_position, 0);
        assert_ne!(test.queue(), rest);
        let mut sorted = test.queue();
        sorted.sort_unstable();
        assert_eq!(sorted, ALBUM);
    }

    test.wait_for(shuffle_on);
    test.send(Message::ToggleShuffle);
    test.wait_for(|app| ids(&app.queue_tracks) == rest);
    test.wait_for(|app| app.snapshot.is_some() && !shuffle_on(app));

    test.send(Message::PlayTracks(songs(&ALBUM), 3));
    assert_eq!(test.queue(), ALBUM);
    assert_eq!(test.app.queue_position, 3);
}

#[test]
fn a_shuffled_album_is_the_same_after_a_restart() {
    let mut test = TestApp::start();
    test.send(Message::PlayTracks(songs(&["a", "b"]), 0));
    test.send(Message::ToggleShuffle);
    test.wait_for(shuffle_on);
    test.send(Message::PlayTracks(songs(&ALBUM), 0));
    test.wait_for(shuffle_on);
    let order: Vec<String> = test.queue().iter().map(|id| id.to_string()).collect();

    drop(test.app.quit_app());
    test.restart();
    assert_eq!(test.queue(), order);

    test.wait_for(shuffle_on);
    test.send(Message::ToggleShuffle);
    test.wait_for(|app| ids(&app.queue_tracks) == ALBUM);
}

#[test]
fn a_radio_and_a_queue_from_another_device_keep_their_order() {
    let mut test = TestApp::start();
    test.send(Message::PlayTracks(songs(&["a", "b"]), 0));
    test.send(Message::ToggleShuffle);
    test.wait_for(shuffle_on);
    test.send(Message::RemoteCommandsReceived {
        commands: vec![RemoteCommand::Take {
            tracks: ALBUM
                .iter()
                .map(|id| HandedTrack::from_native(&song(id)))
                .collect(),
            position: 0,
            time: 0.0,
            playing: false,
        }],
        report_if_empty: false,
    });
    assert_eq!(test.queue(), ALBUM);

    test.send(Message::ToggleShuffle);
    test.wait_for(shuffle_on);
    let seed = RadioSeed::Artist {
        artist_id: "a".into(),
        name: "Artist".into(),
    };
    test.send(Message::StartRadio(seed.clone()));
    test.send(Message::RadioStarted {
        generation: test.app.radio.generation,
        seed,
        result: Ok(songs(&ALBUM).to_vec()),
    });
    assert_eq!(test.queue(), ALBUM);
    test.wait_for(|app| app.snapshot.is_some() && !shuffle_on(app));
}

#[test]
fn shuffle_then_back_does_not_autoplay_previous_library_page() {
    let mut test = TestApp::start();
    let account_gen = test.app.nav.account_gen;
    test.send(Message::LoadNode("album:a".into()));
    test.send(Message::LibraryLoaded(
        "album:a".into(),
        account_gen,
        Ok(page(&["a1", "a2"])),
    ));
    test.send(Message::LoadNode(SHUFFLE_NODE.into()));
    assert!(test.app.nav.play_shuffle_when_loaded);
    // Go back before shuffle loads; album:a reloads without auto-playing.
    test.app.nav.page = None;
    test.send(Message::NavBack);
    assert!(!test.app.nav.play_shuffle_when_loaded);
    test.send(Message::LibraryLoaded(
        "album:a".into(),
        account_gen,
        Ok(page(&["a1", "a2"])),
    ));
    assert!(test.queue().is_empty());
}

#[test]
fn stale_library_response_after_disconnect_is_ignored() {
    let mut test = TestApp::start();
    let old_gen = test.app.nav.account_gen;
    test.send(Message::LoadNode("albums:added".into()));
    test.send(Message::Disconnect);
    test.send(Message::LibraryLoaded(
        "albums:added".into(),
        old_gen,
        Ok(page(&["old-account"])),
    ));
    assert!(test.app.nav.page.is_none());
}

#[test]
fn waveform_transient_failure_is_not_negatively_cached() {
    let mut test = TestApp::start();
    test.send(Message::WaveformLoaded(
        1,
        "t1".into(),
        "t1|s1".into(),
        Err(()),
    ));
    assert!(!test.app.extras.waveform_cache.contains_key("t1|s1"));
    test.send(Message::WaveformLoaded(
        1,
        "t1".into(),
        "t1|s1".into(),
        Ok(None),
    ));
    assert_eq!(test.app.extras.waveform_cache.get("t1|s1"), Some(&None));
}

#[test]
fn fullscreen_to_mini_and_back_restores_windowed_size_not_monitor_size() {
    let mut test = TestApp::start();
    test.app.config.window_size = Some((1100, 720));
    test.app.window.fullscreen = true;
    test.app.window.width = 2560.0;
    test.app.window.height = 1440.0;
    test.send(Message::ToggleMiniMode);
    assert!(test.app.window.mini);
    assert!(!test.app.window.fullscreen);
    assert!(test.app.window.restore_size.is_none());
    test.send(Message::ToggleMiniMode);
    assert!(!test.app.window.mini);
    assert_eq!(
        (test.app.window.width, test.app.window.height),
        (1100.0, 720.0)
    );
}

#[test]
fn closing_playlist_add_panel_invalidates_inflight_search() {
    let mut test = TestApp::start();
    test.send(Message::TogglePlaylistAddSongs);
    let old_gen = test.app.playlists.add_gen;
    test.send(Message::TogglePlaylistAddSongs);
    assert_ne!(test.app.playlists.add_gen, old_gen);
    test.send(Message::PlaylistAddSearchLoaded {
        generation: old_gen,
        result: Ok(page(&["stale"])),
    });
    assert!(test.app.playlists.add_results.is_empty());
}

#[test]
fn keyboard_handles_shifted_slash_and_f11() {
    use iced::keyboard::{self, Location, Modifiers, key};

    let mut test = TestApp::start();
    let shifted_slash = keyboard::Event::KeyPressed {
        key: keyboard::Key::Character("7".into()),
        modified_key: keyboard::Key::Character("/".into()),
        physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
        location: Location::Standard,
        modifiers: Modifiers::SHIFT,
        text: Some("/".into()),
        repeat: false,
    };
    test.send(Message::KeyEvent(shifted_slash, false));
    assert!(test.app.finder.open);
    test.send(Message::CloseFinder);

    let f11 = keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(key::Named::F11),
        modified_key: keyboard::Key::Named(key::Named::F11),
        physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    };
    assert!(!test.app.window.fullscreen);
    test.send(Message::KeyEvent(f11.clone(), false));
    assert!(test.app.window.fullscreen);

    test.send(Message::ToggleMiniMode);
    test.send(Message::KeyEvent(f11, false));
    assert!(test.app.window.mini && !test.app.window.fullscreen);
}

#[test]
fn sleep_timer_survives_starting_new_tracks() {
    let mut test = TestApp::start();
    test.send(Message::PlayTracks(songs(&["a"]), 0));
    test.send(Message::SleepPicked(crate::app::SleepChoice::AfterSong));
    test.wait_for(|app| {
        app.snapshot
            .as_ref()
            .and_then(|s| s.sleep.as_ref())
            .is_some()
    });
    test.send(Message::PlayTracks(songs(&["b"]), 0));
    test.wait_for(|app| {
        app.snapshot.as_ref().is_some_and(|s| {
            s.track.track_id == "b"
                && matches!(
                    s.sleep,
                    Some(soundscape_core::native::SleepSnapshot::AfterSong)
                )
        })
    });
}

#[test]
fn saved_windows_drive_roots_are_repaired_when_the_app_starts() {
    let mut test = TestApp::start();
    let mut config = test.saved();
    config.local_dirs = ["E:", r"E:\", "/music"].map(String::from).to_vec();
    config.save(&test.dir).unwrap();
    test.restart();
    assert_eq!(test.app.config.local_dirs, [r"E:\", "/music"]);
}

#[test]
fn a_finder_click_keeps_its_row_while_enter_follows_the_typed_text() {
    use iced::keyboard::{self, Location, Modifiers, key};

    let mut test = TestApp::start();
    let local = |at: usize| LocalTrack {
        track: song(&format!("local:/music/{at}.mp3")),
        album_tagged: false,
        album_artist: None,
        folder: "/music".into(),
        file_name: format!("{at}.mp3"),
        disc_number: None,
        track_number: None,
    };
    test.app.local.tracks = (0..501).map(local).collect();
    let type_fast = |test: &mut TestApp| {
        test.send(Message::OpenFinder);
        test.send(Message::FinderInputChanged("q".into()));
        test.send(Message::FinderInputChanged("settings".into()));
        assert_eq!(test.app.finder.items[0].title, "Queue");
    };
    type_fast(&mut test);
    test.send(Message::FinderRowAction {
        index: 0,
        action: FinderAction::Open,
    });
    assert_eq!(test.app.nav.screen, Screen::Queue);

    type_fast(&mut test);
    let enter = keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(key::Named::Enter),
        modified_key: keyboard::Key::Named(key::Named::Enter),
        physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
        location: Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: false,
    };
    test.send(Message::KeyEvent(enter, true));
    assert_eq!(test.app.nav.screen, Screen::Settings);
}
