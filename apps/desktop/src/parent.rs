use soundscape_core::host::{
    AppHandle, Host, Manager, Reply, Result, Running, WindowOptions, async_runtime,
};
use soundscape_core::mini::MINI;
use soundscape_core::{AppState, MAIN, SETUP};
use soundscape_protocol::Locked;
use soundscape_protocol::{self as ipc, FromWindow, Start, ToWindow, WINDOW_NAME, given_server};
use std::collections::HashMap;
use std::io::BufReader;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use url::Url;

const STOP_WAIT: Duration = Duration::from_secs(3);

fn watch_appearance(host: WindowHost) {
    static WATCHING: OnceLock<()> = OnceLock::new();
    WATCHING.get_or_init(|| {
        if soundscape_core::theme::chosen_dark(std::env::var("SOUNDSCAPE_THEME").ok().as_deref())
            .is_none()
        {
            let theme_host = host.clone();
            let mut rx = soundscape_core::theme::subscribe();
            async_runtime::spawn(async move {
                while rx.changed().await.is_ok() {
                    if let Some(dark) = *rx.borrow_and_update() {
                        theme_host.tell(&ToWindow::Theme { dark });
                    }
                }
            });
        }
        if std::env::var_os("SOUNDSCAPE_FONT").is_none() {
            let mut rx = soundscape_core::font::subscribe();
            async_runtime::spawn(async move {
                while rx.changed().await.is_ok() {
                    if let Some(family) = rx.borrow_and_update().clone() {
                        host.tell(&ToWindow::Font { family });
                    }
                }
            });
        }
    });
}

// Each spawned soundscape-window gets a generation id so exit events from an old process
// can't clear state belonging to a newer one.
struct Window {
    input: ChildStdin,
    process: Child,
    generation: u64,
}

#[derive(Default)]
struct Inner {
    window: Option<Window>,
    generation: u64,
    waiting: HashMap<u64, Reply>,
    asked: u64,
    url: Option<Url>,
    next_url: Option<Url>,
    hidden: bool,
    respawn: bool,
    done: bool,
}

impl Inner {
    fn is_closing(&self) -> bool {
        self.window.is_some() && self.done
    }

    fn live_window(&mut self) -> Option<&mut Window> {
        if self.done {
            None
        } else {
            self.window.as_mut()
        }
    }

    fn request_respawn(&mut self, url: Option<Url>) {
        self.respawn = true;
        if let Some(url) = url {
            self.next_url = Some(url);
        }
    }

    fn mark_done(&mut self, generation: u64) {
        if self
            .window
            .as_ref()
            .is_some_and(|window| window.generation == generation)
        {
            self.done = true;
        }
    }

    fn finish_window(&mut self, generation: u64) -> Option<(bool, Vec<Reply>, Option<Child>)> {
        let ours = self
            .window
            .as_ref()
            .is_some_and(|window| window.generation == generation);
        if !ours {
            return None;
        }
        let window = self.window.take();
        self.hidden = true;
        self.done = false;
        let respawn = std::mem::take(&mut self.respawn);
        let waiting: Vec<Reply> = self.waiting.drain().map(|(_, reply)| reply).collect();
        Some((respawn, waiting, window.map(|window| window.process)))
    }
}

#[derive(Clone)]
pub struct WindowHost {
    inner: Arc<Mutex<Inner>>,
    open_lock: Arc<Mutex<()>>,
    app: Arc<OnceLock<AppHandle>>,
    stop: Sender<()>,
    running: Arc<Mutex<Running>>,
}

impl WindowHost {
    pub fn new(app: Arc<OnceLock<AppHandle>>, stop: Sender<()>, running: Running) -> WindowHost {
        WindowHost {
            inner: Arc::new(Mutex::new(Inner {
                hidden: true,
                ..Inner::default()
            })),
            open_lock: Arc::new(Mutex::new(())),
            app,
            stop,
            running: Arc::new(Mutex::new(running)),
        }
    }

    fn app(&self) -> Option<&AppHandle> {
        self.app.get()
    }

    fn tell(&self, message: &ToWindow) -> bool {
        let mut inner = self.inner.locked();
        match inner.live_window() {
            Some(window) => ipc::send(&mut window.input, message),
            None => false,
        }
    }

    fn running_window(&self) -> bool {
        let inner = self.inner.locked();
        inner.window.is_some() && !inner.done
    }

    fn wake_main(&self, message: &ToWindow) {
        let should_open = {
            let mut inner = self.inner.locked();
            if inner.is_closing() {
                inner.request_respawn(None);
                false
            } else if let Some(window) = inner.window.as_mut() {
                !ipc::send(&mut window.input, message)
            } else {
                true
            }
        };
        if should_open {
            self.open(None);
        }
    }

    fn server_text(&self) -> Option<String> {
        self.app()
            .and_then(|app| app.state::<AppState>().server())
            .or_else(given_server)
            .map(String::from)
    }

    fn native_script(&self) -> Option<String> {
        self.app()
            .and_then(soundscape_core::native_link::script_for)
    }

    // open_lock serializes launches so rapid tray or shortcut clicks don't spawn two windows.
    fn open(&self, url: Option<Url>) {
        let _opening = self.open_lock.locked();
        {
            let mut inner = self.inner.locked();
            if inner.is_closing() {
                inner.request_respawn(url);
                return;
            }
        }
        if self.running_window() {
            let next = url.clone().or_else(|| self.inner.locked().next_url.take());
            if let Some(target) = &next {
                self.tell(&ToWindow::Server {
                    url: self.server_text(),
                });
                self.tell(&ToWindow::Native {
                    script: self.native_script(),
                });
                self.tell(&ToWindow::Navigate {
                    url: target.to_string(),
                });
            }
            if self.tell(&ToWindow::Show) {
                return;
            }
            let mut inner = self.inner.locked();
            if let Some(target) = next {
                inner.next_url = Some(target);
            }
            if inner.is_closing() {
                inner.request_respawn(None);
                return;
            }
        }
        let Some(app) = self.app().cloned() else {
            return;
        };
        let config = app.state::<AppState>().config();
        let url = url
            .or_else(|| self.inner.locked().next_url.take())
            .or_else(given_server)
            .unwrap_or_else(|| soundscape_core::start_page(&app));
        let dark =
            soundscape_core::theme::chosen_dark(std::env::var("SOUNDSCAPE_THEME").ok().as_deref())
                .or_else(|| async_runtime::block_on(soundscape_core::theme::current_dark()))
                .unwrap_or(false);
        let font = soundscape_core::font::desktop();
        let start = Start {
            url: url.to_string(),
            server: self.server_text(),
            native: soundscape_core::native_link::script_for(&app),
            size: config.window_size,
            maximized: config.maximized,
            smooth: config.smooth_scrolling,
            keep_window: soundscape_core::allowed_keep_window(
                config
                    .keep_window
                    .unwrap_or(soundscape_core::KEEP_WINDOW_SECONDS),
            ),
            cpu_rendering: config.cpu_rendering,
            dark,
            font,
            icon: config.icon_accent,
        };
        let Ok(me) = std::env::current_exe() else {
            return;
        };
        let binary = format!("{WINDOW_NAME}{}", std::env::consts::EXE_SUFFIX);
        let exe = {
            let sibling = me.with_file_name(&binary);
            if sibling.is_file() {
                sibling
            } else {
                std::path::PathBuf::from(&binary)
            }
        };
        let mut command = Command::new(exe);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let spawned = command.spawn();
        let mut process = match spawned {
            Ok(process) => process,
            Err(error) => {
                eprintln!("The window couldn't open: {error}");
                return;
            }
        };
        let (Some(mut input), Some(output)) = (process.stdin.take(), process.stdout.take()) else {
            let _ = process.kill();
            return;
        };
        if !ipc::send(&mut input, &ToWindow::Start(start)) {
            let _ = process.kill();
            return;
        }
        *self.running.locked() = Running {
            cpu_rendering: config.cpu_rendering,
        };
        let generation = {
            let mut inner = self.inner.locked();
            inner.generation += 1;
            inner.window = Some(Window {
                input,
                process,
                generation: inner.generation,
            });
            inner.url = Some(url);
            inner.hidden = false;
            inner.respawn = false;
            inner.done = false;
            inner.generation
        };
        let inner = self.inner.clone();
        let running = self.running.clone();
        let host_app = app.clone();
        std::thread::spawn(move || listen(host_app, inner, running, output, generation));
        watch_appearance(self.clone());
    }

    fn open_mini_window(&self) -> bool {
        self.app().is_some_and(crate::mini_window::open)
    }

    fn open_mini(&self) {
        self.open_mini_window();
    }

    pub fn stop_window(&self) {
        let sent = {
            let mut inner = self.inner.locked();
            inner.respawn = false;
            inner.done = false;
            match inner.window.as_mut() {
                Some(window) => ipc::send(&mut window.input, &ToWindow::Exit),
                None => return,
            }
        };
        let began = Instant::now();
        while sent && began.elapsed() < STOP_WAIT {
            {
                let mut inner = self.inner.locked();
                let exited = inner
                    .window
                    .as_mut()
                    .is_none_or(|window| matches!(window.process.try_wait(), Ok(Some(_))));
                if inner.done || exited {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if let Some(window) = self.inner.locked().window.as_mut() {
            let _ = window.process.kill();
        }
    }
}

fn listen(
    app: AppHandle,
    inner: Arc<Mutex<Inner>>,
    running: Arc<Mutex<Running>>,
    output: std::process::ChildStdout,
    generation: u64,
) {
    let mut reader = BufReader::new(output);
    while let Some(message) = ipc::read::<FromWindow>(&mut reader) {
        if let Some(message) = message {
            heard(&app, &inner, &running, generation, message);
        }
    }
    let Some((respawn, waiting, process)) = inner.locked().finish_window(generation) else {
        return;
    };
    if let Some(mut process) = process {
        let _ = process.wait();
    }
    for reply in waiting {
        reply(None);
    }
    soundscape_core::tray::refresh(&app);
    if respawn {
        app.host().show(MAIN);
    }
}

fn heard(
    app: &AppHandle,
    inner: &Arc<Mutex<Inner>>,
    running: &Arc<Mutex<Running>>,
    generation: u64,
    message: FromWindow,
) {
    match message {
        FromWindow::Answer { id, text } => {
            let reply = inner.locked().waiting.remove(&id);
            if let Some(reply) = reply {
                reply(text);
            }
        }
        FromWindow::Url { url } => {
            if let Ok(parsed) = Url::parse(&url) {
                let server = app.state::<AppState>().server();
                if soundscape_core::settings_page::is_settings_page(server.as_ref(), &parsed) {
                    soundscape_core::settings_page::wake();
                }
                inner.locked().url = Some(parsed);
            }
        }
        FromWindow::Hidden { hidden } => inner.locked().hidden = hidden,
        FromWindow::Page { message } => {
            soundscape_core::native_link::heard(app, &message);
        }
        FromWindow::Follow { url } => {
            if let Ok(url) = Url::parse(&url) {
                soundscape_core::follow_from_window(app, &url);
            }
        }
        FromWindow::Close => {
            inner.locked().hidden = true;
            if !soundscape_core::window_closed(app) {
                app.exit(0);
            }
        }
        FromWindow::Shortcut { name } => match name.as_str() {
            "mini" => {
                let _ = soundscape_core::mini::open(app);
            }
            "settings" => soundscape_core::settings_page::open(app),
            _ => {}
        },
        FromWindow::Poke => soundscape_core::media::poke(),
        FromWindow::WindowState {
            width,
            height,
            maximized,
        } => {
            app.state::<AppState>().update(|config| {
                config.window_size = Some((width, height));
                config.maximized = maximized;
            });
        }
        FromWindow::Done => inner.locked().mark_done(generation),
        FromWindow::CpuRendering { on } => {
            running.locked().cpu_rendering = on;
            app.state::<AppState>()
                .update(|config| config.cpu_rendering = on);
        }
    }
}

impl Host for WindowHost {
    fn exists(&self, label: &str) -> bool {
        match label {
            MAIN => true,
            MINI => crate::mini_window::is_open(),
            _ => false,
        }
    }

    fn eval(&self, label: &str, script: String) {
        if label == MAIN {
            self.tell(&ToWindow::Eval { script });
        }
    }

    fn evaluate(&self, label: &str, script: String, reply: Reply) {
        if label != MAIN {
            reply(None);
            return;
        }
        let mut inner = self.inner.locked();
        if inner.live_window().is_none() {
            drop(inner);
            reply(None);
            return;
        }
        inner.asked += 1;
        let id = inner.asked;
        inner.waiting.insert(id, reply);
        let sent = inner
            .live_window()
            .is_some_and(|window| ipc::send(&mut window.input, &ToWindow::Evaluate { id, script }));
        if !sent && let Some(reply) = inner.waiting.remove(&id) {
            drop(inner);
            reply(None);
        }
    }

    fn show(&self, label: &str) {
        match label {
            MAIN => self.wake_main(&ToWindow::Show),
            MINI => self.open_mini(),
            _ => {}
        }
    }

    fn hide(&self, label: &str) {
        match label {
            MAIN => {
                self.tell(&ToWindow::Hide);
            }
            MINI => crate::mini_window::close(),
            _ => {}
        }
    }

    fn focus(&self, label: &str) {
        match label {
            MAIN => self.wake_main(&ToWindow::Focus),
            MINI => self.open_mini(),
            _ => {}
        }
    }

    fn close(&self, label: &str) {
        self.hide(label);
    }

    fn is_visible(&self, label: &str) -> bool {
        match label {
            MAIN => {
                let inner = self.inner.locked();
                inner.window.is_some() && !inner.hidden && !inner.done
            }
            MINI => crate::mini_window::is_open(),
            _ => false,
        }
    }

    fn url(&self, label: &str) -> Option<Url> {
        if label != MAIN {
            return None;
        }
        self.inner.locked().url.clone()
    }

    fn navigate(&self, label: &str, url: Url) {
        if label != MAIN {
            return;
        }
        let server = self.server_text();
        let native = self.native_script();
        let mut inner = self.inner.locked();
        let Some(window) = inner.live_window() else {
            inner.next_url = Some(url);
            return;
        };
        let sent = ipc::send(&mut window.input, &ToWindow::Server { url: server })
            && ipc::send(&mut window.input, &ToWindow::Native { script: native })
            && ipc::send(
                &mut window.input,
                &ToWindow::Navigate {
                    url: url.to_string(),
                },
            );
        if !sent {
            inner.next_url = Some(url);
        }
    }

    fn open_window(&self, label: &str, _page: &str, _options: &WindowOptions) -> Result<()> {
        match label {
            SETUP => {
                let native = self.native_script();
                let should_open = {
                    let mut inner = self.inner.locked();
                    if inner.is_closing() {
                        inner.request_respawn(Some(soundscape_core::setup::page("", None)));
                        false
                    } else if let Some(window) = inner.window.as_mut() {
                        let _ = ipc::send(&mut window.input, &ToWindow::Native { script: native });
                        !ipc::send(&mut window.input, &ToWindow::Setup)
                    } else {
                        true
                    }
                };
                if should_open {
                    let page = soundscape_core::setup::page("", None);
                    self.open(Some(page));
                }
            }
            MINI => {
                if !self.open_mini_window() {
                    return Err(soundscape_core::host::Error(
                        "The mini player couldn't open".into(),
                    ));
                }
            }
            _ => {
                return Err(soundscape_core::host::Error(format!(
                    "There is no {label} window"
                )));
            }
        }
        Ok(())
    }

    fn run_on_main(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }

    fn smooth_scrolling(&self, on: bool) {
        self.tell(&ToWindow::Smooth { on });
    }

    fn keep_window(&self, seconds: i64) {
        self.tell(&ToWindow::KeepWindow { seconds });
    }

    fn running(&self) -> Running {
        *self.running.locked()
    }

    fn restart(&self) {
        let mut inner = self.inner.locked();
        if inner.is_closing() {
            inner.respawn = true;
            return;
        }
        let Some(window) = inner.window.as_mut() else {
            return;
        };
        if ipc::send(&mut window.input, &ToWindow::Exit) {
            inner.respawn = true;
        }
    }

    fn exit(&self, _code: i32) {
        let _ = self.stop.send(());
    }

    fn mini_view(&self, view: &soundscape_core::mini::MiniView) {
        crate::mini_window::show(view);
    }

    fn mini_problem(&self, problem: &str) {
        crate::mini_window::problem(problem);
    }

    fn icon(&self, accent: Option<u32>) {
        self.tell(&ToWindow::Icon { accent });
    }

    fn fullscreen(&self, on: Option<bool>) {
        self.tell(&ToWindow::Fullscreen { on });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn dummy_window(generation: u64) -> Window {
        let mut process = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn dummy cat process");
        let input = process.stdin.take().unwrap();
        Window {
            input,
            process,
            generation,
        }
    }

    #[cfg(unix)]
    #[test]
    fn closing_window_queues_respawn_and_url_instead_of_writing_to_dying_pipe() {
        let (stop, _stopped) = std::sync::mpsc::channel();
        let host = WindowHost::new(Arc::default(), stop, Running::default());
        {
            let mut inner = host.inner.locked();
            inner.generation = 1;
            inner.hidden = false;
            inner.window = Some(dummy_window(1));
        }

        // Stale generation Done must not mark the current window as closing.
        host.inner.locked().mark_done(99);
        assert!(host.running_window());
        assert!(host.is_visible(MAIN));

        // Current generation Done marks the window as closing.
        host.inner.locked().mark_done(1);
        assert!(!host.running_window());
        assert!(!host.is_visible(MAIN));
        assert!(!host.tell(&ToWindow::Show));

        // Navigate and show during teardown preserve next_url and request respawn.
        let target = Url::parse("https://music.example.com/settings").unwrap();
        host.navigate(MAIN, target.clone());
        host.show(MAIN);
        host.focus(MAIN);

        let (respawn, waiting, process) = host.inner.locked().finish_window(1).unwrap();
        assert!(respawn);
        assert!(waiting.is_empty());
        assert!(!host.inner.locked().done);
        assert_eq!(host.inner.locked().next_url, Some(target));

        if let Some(mut process) = process {
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}
