use super::*;
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use soundscape_core::media::{publish_smtc, shutdown_smtc, start_smtc_with_handler};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, TranslateMessage, WM_APP, WM_QUIT,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

const WM_TRAY_UPDATE: u32 = WM_APP + 1;

const MENU_SHOW: &str = "native-show";
const MENU_TOGGLE: &str = "native-toggle";
const MENU_PREV: &str = "native-prev";
const MENU_NEXT: &str = "native-next";
const MENU_LOVE: &str = "native-love";
const MENU_QUIT: &str = "native-quit";

struct TrayState {
    summary: TraySummary,
    accent: Option<u32>,
    summary_dirty: bool,
    icon_dirty: bool,
}

static TRAY_THREAD_ID: OnceLock<u32> = OnceLock::new();
static TRAY_STATE: OnceLock<Arc<Mutex<TrayState>>> = OnceLock::new();

fn tray_icon(accent: Option<u32>) -> Option<Icon> {
    let shown = soundscape_core::tray::small_picture(accent)?;
    Icon::from_rgba(shown.rgba, shown.width, shown.height).ok()
}

fn note_item(label: &str) -> MenuItem {
    MenuItem::with_id(
        "native-note",
        soundscape_core::tray::escape_mnemonic(label),
        false,
        None,
    )
}

fn action_item(label: &str, id: &str, enabled: bool) -> MenuItem {
    MenuItem::with_id(
        id,
        soundscape_core::tray::escape_mnemonic(label),
        enabled,
        None,
    )
}

fn check_item(label: &str, id: &str, enabled: bool, checked: bool) -> CheckMenuItem {
    CheckMenuItem::with_id(
        id,
        soundscape_core::tray::escape_mnemonic(label),
        enabled,
        checked,
        None,
    )
}

fn build_menu(summary: &TraySummary) -> Menu {
    let menu = Menu::new();
    let loaded = summary.title.is_some();
    let play_label = if summary.playing { "Pause" } else { "Play" };
    let love_label = if loaded && summary.loved {
        "♥ Loved"
    } else {
        "♥ Love this song"
    };
    let _ = menu.append(&note_item(&summary.song_label()));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&action_item(play_label, MENU_TOGGLE, loaded));
    let _ = menu.append(&action_item("Previous", MENU_PREV, summary.has_previous));
    let _ = menu.append(&action_item("Next", MENU_NEXT, summary.has_next));
    let _ = menu.append(&check_item(
        love_label,
        MENU_LOVE,
        loaded,
        loaded && summary.loved,
    ));
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&action_item("Show Soundscape", MENU_SHOW, true));
    let _ = menu.append(&action_item("Quit", MENU_QUIT, true));
    menu
}

fn apply_tray(tray: &tray_icon::TrayIcon, shared: &Mutex<TrayState>) {
    let (summary, accent) = {
        let mut state = shared.locked();
        let summary = state.summary_dirty.then(|| {
            state.summary_dirty = false;
            state.summary.clone()
        });
        let accent = state.icon_dirty.then(|| {
            state.icon_dirty = false;
            state.accent
        });
        (summary, accent)
    };
    if let Some(summary) = summary {
        tray.set_menu(Some(Box::new(build_menu(&summary))));
        let (title, status) = summary.tooltip_text();
        let tip: String = format!("{title} ({status})").chars().take(127).collect();
        let _ = tray.set_tooltip(Some(tip));
    }
    if let Some(accent) = accent
        && let Some(icon) = tray_icon(accent)
    {
        let _ = tray.set_icon(Some(icon));
    }
}

pub fn start(accent: Option<u32>, tx: Sender<DesktopAction>) {
    let shared = TRAY_STATE
        .get_or_init(|| {
            Arc::new(Mutex::new(TrayState {
                summary: TraySummary::default(),
                accent,
                summary_dirty: false,
                icon_dirty: false,
            }))
        })
        .clone();

    let click_tx = tx.clone();
    TrayIconEvent::set_event_handler(Some(move |event| match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
        | TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => {
            let _ = click_tx.send(DesktopAction::ShowWindow);
        }
        _ => {}
    }));

    let menu_tx = tx.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let action = match event.id.as_ref() {
            MENU_SHOW => Some(DesktopAction::ShowWindow),
            MENU_TOGGLE => Some(DesktopAction::Toggle),
            MENU_PREV => Some(DesktopAction::Previous),
            MENU_NEXT => Some(DesktopAction::Next),
            MENU_LOVE => Some(DesktopAction::ToggleLove),
            MENU_QUIT => Some(DesktopAction::Quit),
            _ => None,
        };
        if let Some(action) = action {
            let _ = menu_tx.send(action);
        }
    })));

    let _ = std::thread::Builder::new()
        .name("soundscape-native-tray".into())
        .spawn(move || {
            let (first_summary, first_accent) = {
                let state = shared.locked();
                (state.summary.clone(), state.accent)
            };
            let mut builder = TrayIconBuilder::new()
                .with_id("soundscape-native")
                .with_menu(Box::new(build_menu(&first_summary)))
                .with_tooltip("Soundscape")
                .with_menu_on_left_click(false)
                .with_menu_on_right_click(true);
            if let Some(icon) = tray_icon(first_accent) {
                builder = builder.with_icon(icon);
            }
            let Ok(tray) = builder.build() else {
                return;
            };
            let tid = unsafe { GetCurrentThreadId() };
            let _ = TRAY_THREAD_ID.set(tid);
            apply_tray(&tray, &shared);

            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, None, 0, 0).0 } > 0 {
                if msg.message != WM_TRAY_UPDATE {
                    unsafe {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                // Apply pending updates after every dispatched message so updates arriving while
                // TrackPopupMenu's modal loop discards PostThreadMessageW are never lost.
                apply_tray(&tray, &shared);
            }
        });

    start_smtc_with_handler("SoundscapeNativeSmtcWindow", desktop_media_handler(tx));
}

pub fn update_summary(summary: TraySummary) {
    let Some(shared) = TRAY_STATE.get() else {
        return;
    };
    {
        let mut state = shared.locked();
        state.summary = summary;
        state.summary_dirty = true;
    }
    if let Some(&tid) = TRAY_THREAD_ID.get() {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_TRAY_UPDATE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn recolor(accent: Option<u32>) {
    let Some(shared) = TRAY_STATE.get() else {
        return;
    };
    {
        let mut state = shared.locked();
        state.accent = accent;
        state.icon_dirty = true;
    }
    if let Some(&tid) = TRAY_THREAD_ID.get() {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_TRAY_UPDATE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn publish(preview: Option<Preview>) {
    publish_smtc(preview, None);
}

pub fn shutdown() {
    if let Some(&tid) = TRAY_THREAD_ID.get() {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    shutdown_smtc();
}
