mod bridge;
mod shell;
#[cfg(test)]
mod tests;

use crate::{host, profile, software};
use profile::Profile;
use shell::Shell;
use soundscape_protocol::{self as ipc, FromWindow, Start, ToWindow};
use std::cell::RefCell;
use std::rc::Rc;
use url::Url;
use webkit6::gio;
use webkit6::glib;
use webkit6::prelude::*;

const APP_ID: &str = soundscape_protocol::IDENTIFIER;
const SHUTDOWN_LIMIT: std::time::Duration = std::time::Duration::from_secs(3);
const POLL_EVERY: std::time::Duration = std::time::Duration::from_millis(400);

pub enum Wake {
    Quit,
    Call(host::Call),
}

struct Launched {
    start: Start,
    link: Rc<host::Link>,
}

thread_local! {
    static SHELL: RefCell<Option<Rc<Shell>>> = const { RefCell::new(None) };
    static PENDING: RefCell<Vec<Wake>> = const { RefCell::new(Vec::new()) };
}

fn dispatch(wake: Wake) {
    let maybe_shell = SHELL.with(|cell| cell.borrow().clone());
    let Some(shell) = maybe_shell else {
        PENDING.with(|pending| pending.borrow_mut().push(wake));
        return;
    };
    match wake {
        Wake::Quit => shell.quit(),
        Wake::Call(call) => shell.obey(call),
    }
}

fn protocol_out() -> host::Out {
    use std::os::fd::FromRawFd;
    let min_fd: libc::c_int = 3;
    let copy = unsafe { libc::fcntl(1, libc::F_DUPFD_CLOEXEC, min_fd) };
    let out: Box<dyn std::io::Write + Send> = if copy >= 0 {
        unsafe { libc::dup2(2, 1) };
        Box::new(unsafe { std::fs::File::from_raw_fd(copy) })
    } else {
        Box::new(std::io::stdout())
    };
    std::sync::Arc::new(std::sync::Mutex::new(out))
}

pub fn run() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
    let out = protocol_out();
    let mut input = std::io::BufReader::new(std::io::stdin());
    let start = loop {
        match ipc::read::<ToWindow>(&mut input) {
            None => return,
            Some(Some(ToWindow::Start(start))) => break start,
            Some(_) => {}
        }
    };

    let server = start
        .server
        .as_deref()
        .and_then(|text| Url::parse(text).ok());
    let mut profile = profile::from_start(&start);
    let crashed = out.clone();
    profile.cpu_rendering = software::guard(
        profile.storage.as_deref(),
        profile.cpu_rendering,
        move |on| {
            host::tell(&crashed, &FromWindow::CpuRendering { on });
        },
    );
    let ours = software::prepare(profile.cpu_rendering);
    let storage = profile.storage.clone();
    if profile::wants(std::env::var("SOUNDSCAPE_DEBUG").ok().as_deref()) {
        for name in &ours {
            eprintln!("set {name}={}", std::env::var(name).unwrap_or_default());
        }
    }

    if let Err(error) = gtk4::init() {
        eprintln!("Failed to initialize GTK 4: {error}");
        software::settled(storage.as_deref());
        host::tell(&out, &FromWindow::Done);
        return;
    }

    glib::set_prgname(Some(APP_ID));
    glib::set_application_name("Soundscape");

    if let Ok(mut signals) = signal_hook::iterator::Signals::new([
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGHUP,
    ]) {
        std::thread::spawn(move || {
            if signals.forever().next().is_some() {
                glib::MainContext::default().invoke(|| dispatch(Wake::Quit));
            }
        });
    }

    let answers = out.clone();
    std::thread::spawn(move || {
        while let Some(message) = ipc::read::<ToWindow>(&mut input) {
            let Some(call) = message.and_then(|message| host::call_for(message, &answers)) else {
                continue;
            };
            glib::MainContext::default().invoke(move || dispatch(Wake::Call(call)));
        }
        glib::MainContext::default().invoke(|| dispatch(Wake::Quit));
    });

    let app = gtk4::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();

    let state = RefCell::new(Some((out, server, profile, start)));
    app.connect_activate(move |app| {
        if SHELL.with(|cell| cell.borrow().is_some()) {
            return;
        }
        let Some((out, server, profile, start)) = state.borrow_mut().take() else {
            return;
        };
        let link = Rc::new(host::Link::new(out, server));
        let shell = Shell::start(app, profile, Launched { start, link });
        SHELL.with(|cell| *cell.borrow_mut() = Some(shell.clone()));

        let queued: Vec<Wake> = PENDING.with(|pending| pending.borrow_mut().drain(..).collect());
        for wake in queued {
            match wake {
                Wake::Quit => shell.quit(),
                Wake::Call(call) => shell.obey(call),
            }
        }
    });

    app.run_with_args::<&str>(&[]);
    SHELL.with(|cell| cell.borrow_mut().take());
    software::settled(storage.as_deref());
}
