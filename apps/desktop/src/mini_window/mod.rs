mod draw;
mod events;
mod input;
mod player;
#[cfg(test)]
mod tests;

use self::{draw::*, input::*, player::*};

use crate::mini_draw::{
    Fonts, Icon, Icons, MARQUEE_MIN_OVERFLOW, TextClip, baseline, centered, circle, clock, colors,
    cover_pixmap, faded, fill, marquee_delay, marquee_step, rounded, text_clipped, text_width,
    visualizer, visualizer_levels, visualizer_width,
};
use resvg::tiny_skia::{
    FillRule, FilterQuality, Paint, Pattern, Pixmap, Rect, SpreadMode, Transform,
};
use soundscape_core::host::{AppHandle, async_runtime};
use soundscape_core::mini::{self, Asked, MiniView};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
#[cfg(target_os = "linux")]
use winit::platform::wayland::EventLoopBuilderExtWayland;
#[cfg(target_os = "linux")]
use winit::platform::x11::EventLoopBuilderExtX11;
use winit::window::{CursorIcon, Theme, Window, WindowId, WindowLevel};

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 172.0;
const PAD: f32 = 16.0;
const COVER: f32 = 56.0;
const PLAY_SIZE: f32 = 38.0;
const BUTTON: f32 = 32.0;
const SKIP_STEP: f32 = 46.0;
const MODE_STEP: f32 = 92.0;
const TIME_WIDTH: f32 = 44.0;
const SEEK_ARRIVED_MS: u64 = 1500;
const SEEK_GIVE_UP: Duration = Duration::from_secs(4);
const TOGGLE_GIVE_UP: Duration = Duration::from_secs(2);
const TICK: Duration = Duration::from_millis(250);
const MARQUEE_FRAME: Duration = Duration::from_millis(33);
const VISUALIZER_PAD: f32 = 5.0;
const VOLUME_STEP: f64 = 0.05;
const VOLUME_HUD_SHOW: Duration = Duration::from_millis(1200);
const PROBLEM_SHOW: Duration = Duration::from_secs(4);
const VOLUME_GIVE_UP: Duration = Duration::from_secs(2);
const PIXEL_SCROLL_STEP: f64 = 30.0;
enum Event {
    Open,
    Close,
    View(Box<MiniView>),
    Problem(String),
    Cover(String, Option<Pixmap>),
    Dark(bool),
}

struct Handle {
    proxy: Mutex<EventLoopProxy<Event>>,
}

static HANDLE: OnceLock<Option<Handle>> = OnceLock::new();
static OPEN: AtomicBool = AtomicBool::new(false);

fn handle(app: &AppHandle) -> Option<&'static Handle> {
    HANDLE
        .get_or_init(|| {
            let (sender, receiver) = mpsc::channel();
            let app = app.clone();
            std::thread::Builder::new()
                .name("mini player".into())
                .spawn(move || run(app, sender))
                .ok()?;
            let proxy = receiver.recv().ok()??;
            Some(Handle {
                proxy: Mutex::new(proxy),
            })
        })
        .as_ref()
}

fn send(event: Event) {
    if let Some(Some(handle)) = HANDLE.get()
        && let Ok(proxy) = handle.proxy.lock()
    {
        let _ = proxy.send_event(event);
    }
}

pub fn open(app: &AppHandle) -> bool {
    let Some(handle) = handle(app) else {
        return false;
    };
    handle
        .proxy
        .lock()
        .is_ok_and(|proxy| proxy.send_event(Event::Open).is_ok())
}

pub fn close() {
    send(Event::Close);
}

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

pub fn show(view: &MiniView) {
    if is_open() {
        send(Event::View(Box::new(view.clone())));
    }
}

pub fn problem(text: &str) {
    if is_open() {
        send(Event::Problem(text.to_string()));
    }
}

fn run(app: AppHandle, sender: mpsc::Sender<Option<EventLoopProxy<Event>>>) {
    let mut builder = EventLoop::<Event>::with_user_event();
    #[cfg(target_os = "linux")]
    {
        EventLoopBuilderExtWayland::with_any_thread(&mut builder, true);
        EventLoopBuilderExtX11::with_any_thread(&mut builder, true);
    }
    #[cfg(target_os = "windows")]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        EventLoopBuilderExtWindows::with_any_thread(&mut builder, true);
    }
    let Ok(event_loop) = builder.build() else {
        let _ = sender.send(None);
        return;
    };
    let proxy = event_loop.create_proxy();
    let _ = sender.send(Some(proxy.clone()));
    let dark = match soundscape_core::theme::chosen_dark(
        std::env::var("SOUNDSCAPE_THEME").ok().as_deref(),
    ) {
        Some(dark) => dark,
        None => {
            let watcher = proxy.clone();
            let mut rx = soundscape_core::theme::subscribe();
            async_runtime::spawn(async move {
                while rx.changed().await.is_ok() {
                    if let Some(dark) = *rx.borrow_and_update()
                        && watcher.send_event(Event::Dark(dark)).is_err()
                    {
                        break;
                    }
                }
            });
            async_runtime::block_on(soundscape_core::theme::current_dark()).unwrap_or(false)
        }
    };
    let mut player = Player {
        app,
        proxy,
        shown: None,
        fonts: None,
        icons: Icons::default(),
        canvas: None,
        next_tick: None,
        marquee_since: Instant::now(),
        marquee_next: None,
        view: MiniView::default(),
        received: Instant::now(),
        problem: None,
        cover: None,
        dark,
        pointer: PhysicalPosition::new(0.0, 0.0),
        dragging: None,
        seek_hold: None,
        toggle_hold: None,
        volume_hold: None,
        volume_hud: None,
        scroll_accum: 0.0,
        last_scroll: None,
        hover: None,
        spots: Vec::new(),
    };
    let _ = event_loop.run_app(&mut player);
}

fn winit_theme(dark: bool) -> Theme {
    if dark { Theme::Dark } else { Theme::Light }
}
