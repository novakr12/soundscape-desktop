mod commands;
mod delegate;
mod events;
mod input;
mod navigation;
mod page;
mod runner;
mod startup;
#[cfg(test)]
mod tests;
mod visibility;

pub use self::{input::*, startup::*};
use self::{page::*, runner::*};

use crate::{
    clipboard, font, glide, host, keys, memory, pickers, profile, scroll, software, theme, valve,
};

use euclid::Scale;
use pickers::{Answer, Ask, Picked};
use profile::Profile;
use servo::{
    CompositionEvent, CompositionState, CreateNewWebViewRequest, Cursor, DevicePoint,
    DeviceVector2D, EmbedderControl, EmbedderControlId, EventLoopWaker, FilePicker, ImeEvent,
    InputEvent, MouseButton, MouseButtonAction, MouseButtonEvent, MouseLeftViewportEvent,
    MouseMoveEvent, NavigationRequest, Opts, RenderingContext, Scroll, SelectElement, Servo,
    ServoBuilder, SimpleDialog, Theme, UserContentManager, UserScript, WebView, WebViewBuilder,
    WebViewDelegate, WebViewPoint, WebViewVector, WheelDelta, WheelEvent, WheelMode,
    WindowRenderingContext,
};
use soundscape_protocol::{self as ipc, FromWindow, Start, ToWindow};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use url::Url;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{
    ElementState, Ime, MouseButton as WinitButton, MouseScrollDelta, TouchPhase, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WinitKey, ModifiersState, NamedKey as WinitNamed};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::platform::x11::WindowAttributesExtX11;
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::{CursorIcon, Fullscreen, Icon, Window, WindowAttributes, WindowId};

const FRAME_COUNTER: &str = include_str!("../frame_counter.js");
const FORM_ENTER: &str = include_str!("../form_enter.js");
const CONTROLS: &str = include_str!("../controls.css");
const SVG_FIX: &str = include_str!("../svg_fix.js");
const LOGO_MOTION: &str = include_str!("../logo_motion.js");
const LOGO_STYLE: &str = ".animated .logo-line, .animated .logo-area, .animated .logo-dot, .lockup.animated .wordmark, .lockup.animated .tagline, .lockup.animated .app-version { animation: none !important; }\n";
const VALVE: &str = include_str!("../valve.js");
const COVERS: &str = include_str!("../covers.js");
const ICON_PNG: &[u8] = include_bytes!("../../../icons/128x128.png");
const LINE_HEIGHT: f64 = 96.0;
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(3);
const POLL_EVERY: Duration = Duration::from_millis(400);
const APP_ID: &str = soundscape_protocol::IDENTIFIER;

pub enum Wake {
    Servo,
    Push,
    Park(u64, bool),
    Quit,
    Answer(u64, Answer),
    Call(host::Call),
}

#[derive(Clone)]
struct Waker(EventLoopProxy<Wake>);

impl EventLoopWaker for Waker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        let _ = self.0.send_event(Wake::Servo);
    }
}

enum Waiting {
    Dialog(SimpleDialog),
    Files(FilePicker),
}

struct Shell {
    window: RefCell<Option<Rc<Window>>>,
    lingering: Cell<Option<std::time::Instant>>,
    painted: Cell<bool>,
    scripts: Rc<UserContentManager>,
    theme: Cell<Theme>,
    icon: Cell<Option<u32>>,
    desktop_font: RefCell<Option<String>>,
    font_script: RefCell<Rc<UserScript>>,
    native_code: RefCell<Option<String>>,
    native_script: RefCell<Option<Rc<UserScript>>>,
    size: Cell<PhysicalSize<u32>>,
    maximized: Cell<bool>,
    servo: Servo,
    context: Rc<WindowRenderingContext>,
    clipboard: Option<Rc<clipboard::WaylandClipboard>>,
    webview: RefCell<Option<WebView>>,
    openers: RefCell<Vec<WebView>>,
    select: RefCell<Option<SelectElement>>,
    waiting: RefCell<HashMap<u64, Waiting>>,
    asked: Cell<u64>,
    typing: RefCell<Option<EmbedderControlId>>,
    composing: Cell<bool>,
    smooth: Cell<bool>,
    memory_limit: Cell<u32>,
    keep_window: Cell<i64>,
    armed: Cell<bool>,
    loaded_at: Cell<std::time::Instant>,
    hidden_since: Cell<Option<Instant>>,
    hide_gen: Cell<u64>,
    parked: RefCell<Option<Url>>,
    asking: Cell<Option<u64>>,
    park_after: Duration,
    storage: Option<std::path::PathBuf>,
    glide: RefCell<glide::Glide>,
    fling: RefCell<glide::Fling>,
    link: Rc<host::Link>,
    nonce: String,
    debug: bool,
    proxy: EventLoopProxy<Wake>,
    held: Cell<ModifiersState>,
    pointer: Cell<PhysicalPosition<f64>>,
    over_slider: Cell<bool>,
}

enum App {
    Starting(EventLoopProxy<Wake>, Profile, Launched),
    Running(Rc<Shell>),
    Stopped,
}

#[used]
#[unsafe(export_name = "_rjem_malloc_conf")]
pub static MALLOC_CONF: &[u8; 77] =
    b"narenas:4,dirty_decay_ms:5000,muzzy_decay_ms:5000,lg_tcache_max:13,thp:never\0";

thread_local! {
    static ME: RefCell<Weak<Shell>> = const { RefCell::new(Weak::new()) };
}
