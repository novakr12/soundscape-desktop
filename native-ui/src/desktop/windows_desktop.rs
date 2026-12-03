use super::*;
use muda::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use soundscape_core::media::ticks_100ns;
use std::sync::atomic::{AtomicIsize, Ordering};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    AutoRepeatModeChangeRequestedEventArgs, MediaPlaybackAutoRepeatMode, MediaPlaybackStatus,
    MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
    ShuffleEnabledChangeRequestedEventArgs, SystemMediaTransportControls,
    SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties,
};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
    PostMessageW, PostThreadMessageW, RegisterClassW, TranslateMessage, WM_APP, WM_QUIT, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, w};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

const WM_TRAY_UPDATE: u32 = WM_APP + 1;
const WM_SMTC_UPDATE: u32 = WM_APP + 2;
const WM_SMTC_STOP: u32 = WM_APP + 3;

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

#[derive(Default)]
struct SmtcPending {
    dirty: bool,
    preview: Option<Preview>,
}

#[derive(Default)]
struct SmtcApplied {
    preview: Option<Preview>,
    timeline_pos: f64,
    timeline_len: Option<f64>,
    timeline_playing: bool,
}

struct ComGuard(bool);

impl ComGuard {
    fn sta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

static TRAY_THREAD_ID: OnceLock<u32> = OnceLock::new();
static TRAY_STATE: OnceLock<Arc<Mutex<TrayState>>> = OnceLock::new();
static SMTC_HWND: AtomicIsize = AtomicIsize::new(0);
static SMTC_PENDING: OnceLock<Arc<Mutex<SmtcPending>>> = OnceLock::new();

fn smtc_pending() -> &'static Arc<Mutex<SmtcPending>> {
    SMTC_PENDING.get_or_init(|| Arc::new(Mutex::new(SmtcPending::default())))
}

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

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn apply_smtc(smtc: &SystemMediaTransportControls, state: &mut SmtcApplied) {
    let preview = {
        let mut guard = smtc_pending().locked();
        if !guard.dirty {
            return;
        }
        guard.dirty = false;
        guard.preview.clone()
    };
    let Some(next) = preview else {
        if state.preview.is_some() {
            let _ = smtc.SetIsEnabled(false);
            let _ = smtc.SetPlaybackStatus(MediaPlaybackStatus::Stopped);
            if let Ok(updater) = smtc.DisplayUpdater() {
                let _ = updater.ClearAll();
                let _ = updater.Update();
            }
            *state = SmtcApplied::default();
        }
        return;
    };

    let song_changed = state
        .preview
        .as_ref()
        .is_none_or(|prev| !same_song(prev, &next));

    let _ = smtc.SetIsEnabled(true);
    let _ = smtc.SetIsPlayEnabled(true);
    let _ = smtc.SetIsPauseEnabled(true);
    let _ = smtc.SetIsStopEnabled(true);
    let _ = smtc.SetIsNextEnabled(next.has_next);
    let _ = smtc.SetIsPreviousEnabled(next.has_previous);
    let _ = smtc.SetPlaybackStatus(if next.playing {
        MediaPlaybackStatus::Playing
    } else {
        MediaPlaybackStatus::Paused
    });
    let _ = smtc.SetShuffleEnabled(next.shuffle.unwrap_or(false));
    let _ = smtc.SetAutoRepeatMode(match next.repeat.as_deref() {
        Some("all") => MediaPlaybackAutoRepeatMode::List,
        Some("one") => MediaPlaybackAutoRepeatMode::Track,
        _ => MediaPlaybackAutoRepeatMode::None,
    });

    if song_changed && let Ok(updater) = smtc.DisplayUpdater() {
        let _ = updater.SetType(MediaPlaybackType::Music);
        if let Ok(music) = updater.MusicProperties() {
            let _ = music.SetTitle(&HSTRING::from(next.title.as_str()));
            let _ = music.SetArtist(&HSTRING::from(next.artist.as_str()));
            let _ = music.SetAlbumTitle(&HSTRING::from(next.album.as_deref().unwrap_or("")));
        }
        let _ = updater.Update();
    }

    if let Some(length) = next.length.filter(|l| l.is_finite() && *l > 0.0) {
        let length_changed = state.timeline_len.map(|l| l.round()) != Some(length.round());
        let drifted = (next.position - state.timeline_pos).abs() > 3.0;
        if song_changed || state.timeline_playing != next.playing || length_changed || drifted {
            let end = ticks_100ns(length);
            let pos = ticks_100ns(next.position).min(end);
            if let Ok(timeline) = SystemMediaTransportControlsTimelineProperties::new() {
                let _ = timeline.SetStartTime(TimeSpan { Duration: 0 });
                let _ = timeline.SetMinSeekTime(TimeSpan { Duration: 0 });
                let _ = timeline.SetEndTime(TimeSpan { Duration: end });
                let _ = timeline.SetMaxSeekTime(TimeSpan { Duration: end });
                let _ = timeline.SetPosition(TimeSpan { Duration: pos });
                let _ = smtc.UpdateTimelineProperties(&timeline);
            }
            state.timeline_pos = next.position;
            state.timeline_len = Some(length);
            state.timeline_playing = next.playing;
        }
    } else if song_changed && state.timeline_len.is_some() {
        state.timeline_len = None;
    }

    state.preview = Some(next);
}

fn run_smtc(tx: Sender<DesktopAction>) {
    let _com = ComGuard::sta();
    let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let instance: HINSTANCE = module.into();
    let class_name = w!("SoundscapeNativeSmtcWindow");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance,
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class_name,
            w!("Soundscape"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }) else {
        return;
    };
    let Ok(interop) = windows::core::factory::<
        SystemMediaTransportControls,
        ISystemMediaTransportControlsInterop,
    >() else {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    };
    let Ok(smtc) = (unsafe { interop.GetForWindow::<SystemMediaTransportControls>(hwnd) }) else {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    };

    let btn_tx = tx.clone();
    let _ = smtc.ButtonPressed(&TypedEventHandler::<
        SystemMediaTransportControls,
        SystemMediaTransportControlsButtonPressedEventArgs,
    >::new(move |_sender, args| {
        if let Some(args) = args.as_ref()
            && let Ok(button) = args.Button()
        {
            let action = match button {
                SystemMediaTransportControlsButton::Play => Some(DesktopAction::Play),
                SystemMediaTransportControlsButton::Pause => Some(DesktopAction::Pause),
                SystemMediaTransportControlsButton::Stop => Some(DesktopAction::Stop),
                SystemMediaTransportControlsButton::Next => Some(DesktopAction::Next),
                SystemMediaTransportControlsButton::Previous => Some(DesktopAction::Previous),
                _ => None,
            };
            if let Some(action) = action {
                let _ = btn_tx.send(action);
            }
        }
        Ok(())
    }));

    let pos_tx = tx.clone();
    let _ = smtc.PlaybackPositionChangeRequested(&TypedEventHandler::<
        SystemMediaTransportControls,
        PlaybackPositionChangeRequestedEventArgs,
    >::new(move |_sender, args| {
        if let Some(args) = args.as_ref()
            && let Ok(pos) = args.RequestedPlaybackPosition()
        {
            let seconds = (pos.Duration.max(0) as f64) / 10_000_000.0;
            let _ = pos_tx.send(DesktopAction::SeekTo(seconds));
        }
        Ok(())
    }));

    let shuf_tx = tx.clone();
    let _ = smtc.ShuffleEnabledChangeRequested(&TypedEventHandler::<
        SystemMediaTransportControls,
        ShuffleEnabledChangeRequestedEventArgs,
    >::new(move |_sender, args| {
        if let Some(args) = args.as_ref()
            && let Ok(on) = args.RequestedShuffleEnabled()
        {
            let _ = shuf_tx.send(DesktopAction::SetShuffle(on));
        }
        Ok(())
    }));

    let _ = smtc.AutoRepeatModeChangeRequested(&TypedEventHandler::<
        SystemMediaTransportControls,
        AutoRepeatModeChangeRequestedEventArgs,
    >::new(move |_sender, args| {
        if let Some(args) = args.as_ref()
            && let Ok(mode) = args.RequestedAutoRepeatMode()
        {
            let name = match mode {
                MediaPlaybackAutoRepeatMode::List => "all",
                MediaPlaybackAutoRepeatMode::Track => "one",
                _ => "off",
            };
            let _ = tx.send(DesktopAction::SetRepeat(name.into()));
        }
        Ok(())
    }));

    SMTC_HWND.store(hwnd.0 as isize, Ordering::Release);
    let mut applied = SmtcApplied::default();
    apply_smtc(&smtc, &mut applied);

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0).0 } > 0 {
        if msg.message == WM_SMTC_STOP {
            break;
        }
        if msg.message == WM_SMTC_UPDATE {
            apply_smtc(&smtc, &mut applied);
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    SMTC_HWND.store(0, Ordering::Release);
    let _ = smtc.SetIsEnabled(false);
    unsafe {
        let _ = DestroyWindow(hwnd);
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
                if msg.message == WM_TRAY_UPDATE {
                    apply_tray(&tray, &shared);
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });

    let _ = std::thread::Builder::new()
        .name("soundscape-native-smtc".into())
        .spawn(move || run_smtc(tx));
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

pub fn publish_smtc(preview: Option<Preview>) {
    {
        let mut guard = smtc_pending().locked();
        guard.preview = preview;
        guard.dirty = true;
    }
    let raw = SMTC_HWND.load(Ordering::Acquire);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw as *mut core::ffi::c_void)),
                WM_SMTC_UPDATE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

pub fn shutdown() {
    if let Some(&tid) = TRAY_THREAD_ID.get() {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
    let raw = SMTC_HWND.swap(0, Ordering::AcqRel);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(raw as *mut core::ffi::c_void)),
                WM_SMTC_STOP,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}
