use super::*;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    AutoRepeatModeChangeRequestedEventArgs, MediaPlaybackAutoRepeatMode, MediaPlaybackStatus,
    MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
    ShuffleEnabledChangeRequestedEventArgs, SystemMediaTransportControls,
    SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::{
    DataWriter, IOutputStream, IRandomAccessStream, InMemoryRandomAccessStream,
    RandomAccessStreamReference,
};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, MSG,
    PostMessageW, RegisterClassW, TranslateMessage, WM_APP, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, Interface, w};

const WM_SMTC_UPDATE: u32 = WM_APP + 2;
const WM_SMTC_STOP: u32 = WM_APP + 3;

pub type Thumbnail = RandomAccessStreamReference;

#[derive(Default)]
struct Pending {
    dirty: bool,
    preview: Option<Preview>,
    thumb: Option<Thumbnail>,
}

#[derive(Default)]
struct Applied {
    preview: Option<Preview>,
    had_thumb: bool,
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

    fn mta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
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

static STARTED: OnceLock<()> = OnceLock::new();
static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static PENDING: OnceLock<Arc<Mutex<Pending>>> = OnceLock::new();

fn pending() -> &'static Arc<Mutex<Pending>> {
    PENDING.get_or_init(|| Arc::new(Mutex::new(Pending::default())))
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn build_thumbnail(bytes: &[u8]) -> windows::core::Result<Thumbnail> {
    let stream = InMemoryRandomAccessStream::new()?;
    let output: IOutputStream = stream.cast()?;
    let writer = DataWriter::CreateDataWriter(&output)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.FlushAsync()?.join()?;
    let _ = writer.DetachStream();
    stream.Seek(0)?;
    let ras: IRandomAccessStream = stream.cast()?;
    RandomAccessStreamReference::CreateFromStream(&ras)
}

pub fn make_thumbnail(bytes: &[u8]) -> Option<Thumbnail> {
    let _com = ComGuard::mta();
    build_thumbnail(bytes).ok()
}

fn apply(smtc: &SystemMediaTransportControls, state: &mut Applied) {
    let (preview, thumb) = {
        let mut guard = pending().locked();
        if !guard.dirty {
            return;
        }
        guard.dirty = false;
        (guard.preview.clone(), guard.thumb.take())
    };
    let Some(next) = preview else {
        if state.preview.is_some() {
            let _ = smtc.SetIsEnabled(false);
            let _ = smtc.SetPlaybackStatus(MediaPlaybackStatus::Stopped);
            if let Ok(updater) = smtc.DisplayUpdater() {
                let _ = updater.ClearAll();
                let _ = updater.Update();
            }
            *state = Applied::default();
        }
        return;
    };

    let song_changed = state
        .preview
        .as_ref()
        .is_none_or(|prev| !prev.same_song(&next));
    let thumb_now = thumb.is_some();
    let need_display = song_changed || (thumb_now && !state.had_thumb);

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

    if need_display {
        if let Ok(updater) = smtc.DisplayUpdater() {
            let _ = updater.SetType(MediaPlaybackType::Music);
            if let Ok(music) = updater.MusicProperties() {
                let _ = music.SetTitle(&HSTRING::from(next.title.as_str()));
                let _ = music.SetArtist(&HSTRING::from(next.artist.as_str()));
                let _ = music.SetAlbumTitle(&HSTRING::from(next.album.as_deref().unwrap_or("")));
            }
            match thumb.as_ref() {
                Some(thumb) => {
                    let _ = updater.SetThumbnail(thumb);
                }
                None => {
                    let _ = updater.SetThumbnail(Option::<&RandomAccessStreamReference>::None);
                }
            }
            let _ = updater.Update();
        }
        state.had_thumb = thumb_now;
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

fn run_thread(window_class: &'static str, handler: MediaHandler) {
    let _com = ComGuard::sta();
    let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let instance: HINSTANCE = module.into();
    let class_name = HSTRING::from(window_class);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: instance,
        lpszClassName: windows::core::PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        RegisterClassW(&wc);
    }
    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            &class_name,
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
    let interop = match windows::core::factory::<
        SystemMediaTransportControls,
        ISystemMediaTransportControlsInterop,
    >() {
        Ok(interop) => interop,
        Err(_) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        }
    };
    let Ok(smtc) = (unsafe { interop.GetForWindow::<SystemMediaTransportControls>(hwnd) }) else {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    };

    let btn_handler = handler.clone();
    let _ = smtc.ButtonPressed(&TypedEventHandler::<
        SystemMediaTransportControls,
        SystemMediaTransportControlsButtonPressedEventArgs,
    >::new(move |_sender, args| {
        if let Some(args) = args.as_ref()
            && let Ok(button) = args.Button()
        {
            let cmd = match button {
                SystemMediaTransportControlsButton::Play => Some(MediaCommand::Play),
                SystemMediaTransportControlsButton::Pause => Some(MediaCommand::Pause),
                SystemMediaTransportControlsButton::Stop => Some(MediaCommand::Stop),
                SystemMediaTransportControlsButton::Next => Some(MediaCommand::Next),
                SystemMediaTransportControlsButton::Previous => Some(MediaCommand::Previous),
                _ => None,
            };
            if let Some(cmd) = cmd {
                (btn_handler)(cmd);
            }
        }
        Ok(())
    }));

    let pos_handler = handler.clone();
    let _ = smtc.PlaybackPositionChangeRequested(&TypedEventHandler::<
        SystemMediaTransportControls,
        PlaybackPositionChangeRequestedEventArgs,
    >::new(move |_sender, args| {
        if let Some(args) = args.as_ref()
            && let Ok(pos) = args.RequestedPlaybackPosition()
        {
            let seconds = (pos.Duration.max(0) as f64) / 10_000_000.0;
            (pos_handler)(MediaCommand::SeekTo(seconds));
        }
        Ok(())
    }));

    let shuf_handler = handler.clone();
    let _ = smtc.ShuffleEnabledChangeRequested(&TypedEventHandler::<
        SystemMediaTransportControls,
        ShuffleEnabledChangeRequestedEventArgs,
    >::new(move |_sender, args| {
        if let Some(args) = args.as_ref()
            && let Ok(on) = args.RequestedShuffleEnabled()
        {
            (shuf_handler)(MediaCommand::SetShuffle(on));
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
            (handler)(MediaCommand::SetRepeat(name.into()));
        }
        Ok(())
    }));

    HWND_RAW.store(hwnd.0 as isize, Ordering::Release);
    let mut applied = Applied::default();
    apply(&smtc, &mut applied);

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0).0 } > 0 {
        if msg.message == WM_SMTC_STOP {
            break;
        }
        if msg.message == WM_SMTC_UPDATE {
            apply(&smtc, &mut applied);
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    HWND_RAW.store(0, Ordering::Release);
    let _ = smtc.SetIsEnabled(false);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

pub fn start_with_handler(window_class: &'static str, handler: MediaHandler) {
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("soundscape-smtc".into())
            .spawn(move || run_thread(window_class, handler));
    });
}

pub fn start(app: AppHandle) {
    let handler: MediaHandler = Arc::new(move |cmd| {
        match cmd {
            MediaCommand::Play => control(&app, "play"),
            MediaCommand::Pause => control(&app, "pause"),
            MediaCommand::Toggle => control(&app, "toggle"),
            MediaCommand::Stop => control(&app, "stop"),
            MediaCommand::Next => control(&app, "next"),
            MediaCommand::Previous => control(&app, "previous"),
            MediaCommand::SeekBy(offset) => control_at(&app, "seek", offset),
            MediaCommand::SeekTo(seconds) => control_at(&app, "position", seconds),
            MediaCommand::SetVolume(value) => set_volume(&app, value),
            MediaCommand::SetShuffle(on) => set_shuffle(&app, on),
            MediaCommand::SetRepeat(mode) => set_repeat(&app, &mode),
            MediaCommand::Raise => crate::show(&app),
            MediaCommand::Quit => {}
        }
        poke();
    });
    start_with_handler("SoundscapeSmtcWindow", handler);
}

pub fn publish(preview: Option<Preview>, thumb: Option<Thumbnail>) {
    {
        let mut guard = pending().locked();
        guard.preview = preview;
        guard.thumb = thumb;
        guard.dirty = true;
    }
    let raw = HWND_RAW.load(Ordering::Acquire);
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
    let raw = HWND_RAW.swap(0, Ordering::AcqRel);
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
