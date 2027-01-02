use super::{
    CONNECT, FIX, FIX_TEXT, LOVE, MINI, MUSIC_OPEN, OPEN, PAUSE, PendingTray, QUIT, SCROBBLING,
    SETTINGS, SKIP, SMALL_ICON, UPDATE, View, escape_mnemonic, handle, picture, short, view,
};
use crate::AppState;
use crate::host::{AppHandle, Manager};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use soundscape_protocol::Locked;
use std::sync::{Arc, Mutex, OnceLock};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, TranslateMessage, WM_APP, WM_QUIT,
};

const WM_TRAY_UPDATE: u32 = WM_APP + 1;

static THREAD_ID: OnceLock<u32> = OnceLock::new();
static STATE: OnceLock<Arc<Mutex<PendingTray>>> = OnceLock::new();

fn tray_icon(accent: Option<u32>) -> Option<Icon> {
    let shown = picture(SMALL_ICON, accent)?;
    Icon::from_rgba(shown.rgba, shown.width, shown.height).ok()
}

fn note_item(seq: &mut usize, label: &str) -> MenuItem {
    *seq += 1;
    MenuItem::with_id(
        format!("note:{}", *seq),
        escape_mnemonic(label),
        false,
        None,
    )
}

fn action_item(label: &str, id: &str, enabled: bool) -> MenuItem {
    MenuItem::with_id(id, escape_mnemonic(label), enabled, None)
}

fn check_item(label: &str, id: &str, enabled: bool, checked: bool) -> CheckMenuItem {
    CheckMenuItem::with_id(id, escape_mnemonic(label), enabled, checked, None)
}

fn build_menu(view: &View) -> Menu {
    let menu = Menu::new();
    let mut note_seq = 0usize;
    let _ = menu.append(&action_item("Open Soundscape", OPEN, true));
    if let Some(version) = &view.update {
        let _ = menu.append(&action_item(
            &crate::updates::menu_label(version),
            UPDATE,
            true,
        ));
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&note_item(&mut note_seq, &view.listening));
    if let Some(today) = &view.today {
        let _ = menu.append(&note_item(&mut note_seq, today));
    }
    let _ = menu.append(&check_item(
        view.actions.love_text,
        LOVE,
        view.actions.can_love,
        view.actions.loved,
    ));
    let _ = menu.append(&action_item(
        view.actions.skip_text,
        SKIP,
        view.actions.can_skip,
    ));
    let _ = menu.append(&action_item(FIX_TEXT, FIX, true));
    let _ = menu.append(&note_item(&mut note_seq, &view.status));
    let _ = menu.append(&action_item("Connect this app…", CONNECT, view.can_connect));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&check_item("Scrobbling", SCROBBLING, true, view.scrobbling));
    let _ = menu.append(&action_item(&view.pause, PAUSE, view.can_pause));

    let players_sub = Submenu::new("Players", true);
    if view.players.is_empty() {
        let _ = players_sub.append(&note_item(&mut note_seq, "No players open"));
    } else {
        for player in &view.players {
            let _ = players_sub.append(&check_item(
                &short(&player.name),
                &format!("player:{}", player.id),
                true,
                player.enabled,
            ));
        }
    }
    let _ = menu.append(&players_sub);

    let friends_sub = Submenu::new("Friends listening", true);
    if view.friends.is_empty() {
        let _ = friends_sub.append(&note_item(&mut note_seq, "Nobody you follow is playing"));
    } else {
        for friend in &view.friends {
            let sub = Submenu::new(
                escape_mnemonic(&short(&crate::friends::label(friend))),
                true,
            );
            let _ = sub.append(&action_item(
                "▶ Play this song",
                &format!("friend-play:{}", friend.user),
                friend.track_id.is_some(),
            ));
            let _ = sub.append(&action_item(
                &format!("Open {}'s profile", friend.user),
                &format!("friend:{}", friend.user),
                true,
            ));
            let _ = friends_sub.append(&sub);
        }
    }
    let _ = menu.append(&friends_sub);

    let _ = menu.append(&PredefinedMenuItem::separator());

    let music_sub = Submenu::new("Music", true);
    let _ = music_sub.append(&action_item("Open Music", MUSIC_OPEN, true));
    if !view.playlists.is_empty() {
        let _ = music_sub.append(&PredefinedMenuItem::separator());
        let _ = music_sub.append(&note_item(&mut note_seq, "Play a playlist"));
        for playlist in &view.playlists {
            let _ = music_sub.append(&action_item(
                &short(&format!("▶ {}", crate::music::label(playlist))),
                &format!("music-playlist:{}", playlist.id),
                true,
            ));
        }
    }
    let _ = menu.append(&music_sub);

    let _ = menu.append(&action_item("Mini player", MINI, true));
    let _ = menu.append(&action_item("Settings…", SETTINGS, true));
    let _ = menu.append(&action_item("Quit", QUIT, true));
    menu
}

fn win_tooltip(text: &str) -> String {
    text.chars().take(127).collect()
}

fn apply_updates(tray: &tray_icon::TrayIcon, shared: &Mutex<PendingTray>) {
    let (view, accent) = shared.locked().take_dirty();
    if let Some(view) = view {
        tray.set_menu(Some(Box::new(build_menu(&view))));
        let _ = tray.set_tooltip(Some(win_tooltip(&view.tooltip)));
    }
    if let Some(accent) = accent
        && let Some(icon) = tray_icon(accent)
    {
        let _ = tray.set_icon(Some(icon));
    }
}

pub fn create(app: &AppHandle) {
    let initial_view = view(app);
    let initial_accent = app.state::<AppState>().config().icon_accent;
    let shared = STATE
        .get_or_init(|| {
            Arc::new(Mutex::new(PendingTray::new(
                initial_view.clone(),
                initial_accent,
            )))
        })
        .clone();

    let click_app = app.clone();
    TrayIconEvent::set_event_handler(Some(move |event| match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
        | TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => crate::show(&click_app),
        _ => {}
    }));

    let menu_app = app.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let id = event.id.as_ref();
        if !id.starts_with("note:") {
            handle(&menu_app, id);
        }
    })));

    let _ = std::thread::Builder::new()
        .name("soundscape-tray".into())
        .spawn(move || {
            let (first_view, first_accent) = shared.locked().snapshot();
            let mut builder = TrayIconBuilder::new()
                .with_id("soundscape-desktop")
                .with_menu(Box::new(build_menu(&first_view)))
                .with_tooltip(win_tooltip(&first_view.tooltip))
                .with_menu_on_left_click(false)
                .with_menu_on_right_click(true);
            if let Some(icon) = tray_icon(first_accent) {
                builder = builder.with_icon(icon);
            }
            let tray = match builder.build() {
                Ok(tray) => tray,
                Err(error) => {
                    eprintln!("No tray: {error}");
                    return;
                }
            };
            let tid = unsafe { GetCurrentThreadId() };
            let _ = THREAD_ID.set(tid);
            apply_updates(&tray, &shared);

            let mut msg: MSG = unsafe { std::mem::zeroed() };
            while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
                if msg.message != WM_TRAY_UPDATE {
                    unsafe {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                // Apply pending updates after every dispatched message so updates arriving while
                // TrackPopupMenu's modal loop discards PostThreadMessageW are never lost.
                apply_updates(&tray, &shared);
            }
        });
}

pub fn refresh(app: &AppHandle) {
    let Some(shared) = STATE.get() else {
        return;
    };
    let fresh = view(app);
    {
        let mut state = shared.locked();
        if !state.mark_view(fresh) {
            return;
        }
    }
    if let Some(&tid) = THREAD_ID.get() {
        unsafe {
            PostThreadMessageW(tid, WM_TRAY_UPDATE, 0, 0);
        }
    }
}

pub fn recolor_launcher(_accent: Option<u32>) {}

pub fn recolor_launcher_debounced(_accent: Option<u32>) {}

pub fn recolor_tray(accent: Option<u32>) {
    recolor(accent);
}

pub fn recolor(accent: Option<u32>) {
    let Some(shared) = STATE.get() else {
        return;
    };
    shared.locked().mark_accent(accent);
    if let Some(&tid) = THREAD_ID.get() {
        unsafe {
            PostThreadMessageW(tid, WM_TRAY_UPDATE, 0, 0);
        }
    }
}

pub fn shutdown() {
    if let Some(&tid) = THREAD_ID.get() {
        unsafe {
            PostThreadMessageW(tid, WM_QUIT, 0, 0);
        }
    }
}
