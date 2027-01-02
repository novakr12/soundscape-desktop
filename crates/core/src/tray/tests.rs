use super::{
    LONGEST, LOVE_TEXT, SKIP_TEXT, escape_mnemonic, listening_text, song_actions, status_text,
    window_picture,
};
use crate::config::Config;
use crate::scrobble::Track;
use crate::scrobbler::Status;

#[cfg(target_os = "linux")]
use super::linux::{friends_items, icons, menu, music_items, players_items};
#[cfg(target_os = "linux")]
use super::{FIX_TEXT, PAUSE_TEXT, View, pause_text, tooltip};
#[cfg(target_os = "linux")]
use crate::friends::Friend;
#[cfg(target_os = "linux")]
use crate::music::Playlist;
#[cfg(target_os = "linux")]
use ksni::MenuItem;

fn connected() -> Config {
    Config {
        server: Some("https://a.example/".into()),
        user: Some("u".into()),
        token: Some("t".into()),
        ..Config::default()
    }
}

#[test]
fn offers_love_and_skip_only_while_a_song_plays() {
    let mut status = Status {
        connected: true,
        ..Status::default()
    };
    let idle = song_actions(&status, None, false);
    assert!(!idle.can_love && !idle.can_skip);
    status.listening = Some((
        Track {
            artist: "Air".into(),
            title: "Alone in Kyoto".into(),
            album: None,
            length_ms: None,
        },
        "Strawberry".into(),
    ));
    let fresh = song_actions(&status, None, false);
    assert_eq!(
        (fresh.love_text, fresh.loved, fresh.can_love),
        (LOVE_TEXT, false, true)
    );
    assert_eq!((fresh.skip_text, fresh.can_skip), (SKIP_TEXT, true));
    assert_eq!(
        song_actions(&status, Some(true), false).love_text,
        "♥ Loved"
    );
    status.counted = true;
    assert_eq!(
        song_actions(&status, None, true).skip_text,
        "Won't be scrobbled"
    );
    assert_eq!(
        song_actions(&status, None, false).skip_text,
        "Already scrobbled"
    );
    assert!(!song_actions(&status, None, false).can_skip);
    status.signed_out = true;
    assert!(!song_actions(&status, Some(true), false).can_love);
}

#[test]
fn says_what_is_playing_in_a_short_line() {
    let mut status = Status::default();
    assert_eq!(listening_text(&status), "Nothing playing");
    status.listening = Some((
        Track {
            artist: "Radiohead".into(),
            title: "Airbag".into(),
            album: None,
            length_ms: None,
        },
        "Strawberry".into(),
    ));
    assert_eq!(listening_text(&status), "♫ Airbag — Radiohead");
    status.listening = Some((
        Track {
            artist: "A".repeat(80),
            title: "T".into(),
            album: None,
            length_ms: None,
        },
        "x".into(),
    ));
    assert_eq!(listening_text(&status).chars().count(), LONGEST);
}

#[test]
fn explains_the_state_of_scrobbling() {
    let mut status = Status::default();
    assert_eq!(
        status_text(&status, &Config::default()),
        "Not connected to a server"
    );
    assert_eq!(status_text(&status, &connected()), "All plays sent");
    status.waiting = 1;
    assert_eq!(
        status_text(&status, &connected()),
        "1 play waiting to be sent"
    );
    status.waiting = 12;
    assert_eq!(
        status_text(&status, &connected()),
        "12 plays waiting to be sent"
    );
    let paused = Config {
        scrobbling: false,
        ..connected()
    };
    assert_eq!(status_text(&status, &paused), "Scrobbling is paused");
    status.signed_out = true;
    assert!(status_text(&status, &connected()).starts_with("Signed out"));
}

#[cfg(target_os = "linux")]
fn labels(items: &[MenuItem<super::SoundscapeTray>]) -> Vec<String> {
    items
        .iter()
        .map(|item| match item {
            MenuItem::Standard(item) => item.label.clone(),
            MenuItem::Checkmark(item) => item.label.clone(),
            MenuItem::Submenu(item) => item.label.clone(),
            MenuItem::Separator => "-".into(),
            MenuItem::RadioGroup(_) => "radio".into(),
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn quiet() -> View {
    let status = Status::default();
    View {
        listening: listening_text(&status),
        today: None,
        status: status_text(&status, &connected()),
        tooltip: tooltip(&status, None),
        scrobbling: true,
        can_connect: false,
        actions: song_actions(&status, None, false),
        pause: pause_text(&status),
        can_pause: true,
        players: Vec::new(),
        friends: Vec::new(),
        playlists: Vec::new(),
        update: None,
    }
}

#[cfg(target_os = "linux")]
#[test]
fn lays_out_the_tray_menu_like_before() {
    assert_eq!(
        labels(&menu(&quiet())),
        [
            "Open Soundscape",
            "-",
            "Nothing playing",
            LOVE_TEXT,
            SKIP_TEXT,
            FIX_TEXT,
            "All plays sent",
            "Connect this app…",
            "-",
            "Scrobbling",
            PAUSE_TEXT,
            "Players",
            "Friends listening",
            "-",
            "Music",
            "Mini player",
            "Settings…",
            "Quit",
        ]
    );
    let busy = View {
        today: Some("Today: 3 plays".into()),
        update: Some("1.0.0".into()),
        ..quiet()
    };
    let shown = labels(&menu(&busy));
    assert_eq!(shown[1], crate::updates::menu_label("1.0.0"));
    assert_eq!(shown[4], "Today: 3 plays");
}

#[cfg(target_os = "linux")]
#[test]
fn fills_the_submenus() {
    let friend = Friend {
        user: "ana".into(),
        title: "Airbag".into(),
        artist: "Radiohead".into(),
        url: String::new(),
        track_id: None,
    };
    let playlist = Playlist {
        id: "p1".into(),
        name: "Morning".into(),
        song_count: 3,
    };
    let MenuItem::Submenu(friends) = &friends_items(std::slice::from_ref(&friend))[0] else {
        panic!("friend submenu");
    };
    assert_eq!(
        labels(&friends.submenu),
        ["▶ Play this song", "Open ana's profile"]
    );
    let MenuItem::Standard(play) = &friends.submenu[0] else {
        panic!("play item");
    };
    assert!(!play.enabled);
    assert_eq!(
        labels(&friends_items(&[])),
        ["Nobody you follow is playing"]
    );
    assert_eq!(labels(&music_items(&[])), ["Open Music"]);
    assert_eq!(labels(&music_items(&[playlist])).len(), 4);
    assert_eq!(labels(&players_items(&[])), ["No players open"]);
}

#[cfg(target_os = "linux")]
#[test]
fn draws_the_icon_from_the_bundled_pictures() {
    let shown = icons(None);
    assert_eq!(shown.len(), 2);
    assert_eq!((shown[0].width, shown[0].height), (32, 32));
    assert_eq!(shown[0].data.len(), 32 * 32 * 4);
}

#[test]
fn escapes_ampersands_for_windows_tray_menus() {
    assert_eq!(escape_mnemonic("Simon & Garfunkel"), "Simon && Garfunkel");
    assert_eq!(escape_mnemonic("Plain"), "Plain");
    assert!(window_picture(None).is_some());
}

#[cfg(target_os = "linux")]
#[test]
fn syncs_and_resets_launcher_icon_in_temp_tree() {
    use super::launcher::{OVERRIDE_MARKER, sync_launcher_icon_in};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "soundscape-launcher-test-{}-{unique}",
        std::process::id()
    ));
    let data_home = root.join("data_home");
    let sys_share = root.join("usr_share");
    let sys_apps = sys_share.join("applications");
    let app_id = "io.github.novakr12.SoundscapeDesktop";
    let dir_name = "soundscape";

    // No system desktop entry yet -> does nothing.
    assert!(!sync_launcher_icon_in(
        &data_home,
        std::slice::from_ref(&sys_share),
        app_id,
        dir_name,
        Some(0x3b82f6)
    ));
    assert!(!data_home.exists());

    fs::create_dir_all(&sys_apps).unwrap();
    let sys_desktop = sys_apps.join(format!("{app_id}.desktop"));
    fs::write(
        &sys_desktop,
        "[Desktop Entry]\nType=Application\nName=Soundscape\nExec=soundscape-desktop\nIcon=io.github.novakr12.SoundscapeDesktop\n",
    )
    .unwrap();

    // Applies accent and creates tinted SVG + override desktop file.
    assert!(sync_launcher_icon_in(
        &data_home,
        std::slice::from_ref(&sys_share),
        app_id,
        dir_name,
        Some(0x3b82f6)
    ));
    let icon_dir = data_home.join("icons").join(dir_name);
    let blue_svg = icon_dir.join("soundscape-3b82f6.svg");
    let override_desktop = data_home
        .join("applications")
        .join(format!("{app_id}.desktop"));
    let svg_text = fs::read_to_string(&blue_svg).unwrap();
    assert!(!svg_text.contains("#05B851"));
    assert!(!svg_text.contains("#00FF66"));
    let desktop_text = fs::read_to_string(&override_desktop).unwrap();
    assert!(desktop_text.contains("Exec=soundscape-desktop"));
    assert!(desktop_text.contains(&format!("Icon={}", blue_svg.display())));
    assert!(desktop_text.contains(OVERRIDE_MARKER));

    // Idempotent second call returns false.
    assert!(!sync_launcher_icon_in(
        &data_home,
        std::slice::from_ref(&sys_share),
        app_id,
        dir_name,
        Some(0x3b82f6)
    ));

    // Changing accent removes old SVG and writes the new one.
    assert!(sync_launcher_icon_in(
        &data_home,
        std::slice::from_ref(&sys_share),
        app_id,
        dir_name,
        Some(0xef4444)
    ));
    let red_svg = icon_dir.join("soundscape-ef4444.svg");
    assert!(!blue_svg.exists());
    assert!(red_svg.exists());
    let desktop_text = fs::read_to_string(&override_desktop).unwrap();
    assert!(desktop_text.contains(&format!("Icon={}", red_svg.display())));

    // Resetting removes override desktop and icon_dir.
    assert!(sync_launcher_icon_in(
        &data_home,
        std::slice::from_ref(&sys_share),
        app_id,
        dir_name,
        None
    ));
    assert!(!override_desktop.exists());
    assert!(!icon_dir.exists());

    // Applying an accent does NOT overwrite a user-authored desktop entry.
    fs::create_dir_all(override_desktop.parent().unwrap()).unwrap();
    let custom_entry = "[Desktop Entry]\nType=Application\nExec=custom-soundscape\nIcon=custom\n";
    fs::write(&override_desktop, custom_entry).unwrap();
    assert!(!sync_launcher_icon_in(
        &data_home,
        std::slice::from_ref(&sys_share),
        app_id,
        dir_name,
        Some(0x3b82f6)
    ));
    assert_eq!(fs::read_to_string(&override_desktop).unwrap(), custom_entry);

    // Resetting does NOT remove a user-authored desktop entry lacking our marker/icon_dir.
    assert!(!sync_launcher_icon_in(
        &data_home,
        std::slice::from_ref(&sys_share),
        app_id,
        dir_name,
        None
    ));
    assert!(override_desktop.exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn escapes_underscores_for_linux_dbus_menus() {
    assert_eq!(super::escape_dbus_menu("dj_anna"), "dj__anna");
    assert_eq!(
        super::escape_dbus_menu("Simon & Garfunkel"),
        "Simon & Garfunkel"
    );
    #[cfg(target_os = "linux")]
    {
        let friend = Friend {
            user: "dj_anna".into(),
            title: "my_song".into(),
            artist: "Simon & Garfunkel".into(),
            url: String::new(),
            track_id: None,
        };
        let MenuItem::Submenu(sub) = &friends_items(std::slice::from_ref(&friend))[0] else {
            panic!("friend submenu");
        };
        assert!(sub.label.contains("dj__anna"));
        assert!(sub.label.contains("my__song"));
        assert!(sub.label.contains("Simon & Garfunkel"));
    }
}

#[test]
fn pending_tray_retries_dirty_view_and_flushes_after_modal_menu() {
    let sample_view = |listening: &str| View {
        tooltip: listening.into(),
        listening: listening.into(),
        today: None,
        actions: song_actions(&Status::default(), None, false),
        status: String::new(),
        can_connect: false,
        scrobbling: true,
        pause: String::new(),
        can_pause: false,
        players: Vec::new(),
        friends: Vec::new(),
        playlists: Vec::new(),
        update: None,
    };

    let mut pending = super::PendingTray::new(sample_view("Song A"), None);
    assert!(!pending.mark_view(sample_view("Song A")));
    assert_eq!(pending.take_dirty(), (None, None));

    // A song change while the tray menu is open marks the view dirty.
    assert!(pending.mark_view(sample_view("Song B")));
    // A subsequent refresh with the same view still requests a wake until applied.
    assert!(pending.mark_view(sample_view("Song B")));
    pending.mark_accent(Some(0x336699));

    // Flushing after DispatchMessageW returns applies both pending view and accent.
    assert_eq!(
        pending.take_dirty(),
        (Some(sample_view("Song B")), Some(Some(0x336699)))
    );
    assert!(!pending.mark_view(sample_view("Song B")));
    assert_eq!(pending.take_dirty(), (None, None));
}
