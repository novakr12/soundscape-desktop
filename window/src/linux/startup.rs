use super::*;

impl App {
    pub(super) fn start(
        event_loop: &ActiveEventLoop,
        proxy: EventLoopProxy<Wake>,
        profile: Profile,
        launched: Launched,
    ) -> Rc<Shell> {
        let start = &launched.start;
        let saved_size = start
            .size
            .filter(|(width, height)| *width >= 200 && *height >= 200)
            .map(|(width, height)| PhysicalSize::new(width, height));
        let window = event_loop
            .create_window(attributes(saved_size, start.maximized, start.icon))
            .expect("window");
        let display = event_loop.display_handle().expect("display");
        let raw_display = display.as_raw();
        let handle = window.window_handle().expect("window handle");
        let context = Rc::new(
            WindowRenderingContext::new(display, handle, window.inner_size()).expect("drawing"),
        );
        let _ = context.make_current();
        let clipboard = clipboard::WaylandClipboard::new(raw_display);
        let mut opts = Opts::default();
        if let Some(dir) = &profile.storage {
            let _ = std::fs::create_dir_all(dir);
            opts.config_dir = Some(dir.clone());
        }
        let preferences = servo::Preferences {
            dom_async_clipboard_enabled: true,
            dom_gamepad_enabled: false,
            dom_webxr_enabled: false,
            dom_webxr_glwindow_enabled: false,
            dom_webxr_hands_enabled: false,
            dom_webxr_openxr_enabled: false,
            dom_sharedworker_enabled: false,
            network_http_cache_size: 512,
            layout_threads: 2,
            thread_pool_workers_max: 2,
            thread_pool_fallback_workers: 2,
            thread_pool_async_runtime_workers_max: 2,
            thread_pool_canvas_workers: 0,
            thread_pool_webrender_workers_max: 2,
            js_wasm_enabled: false,
            js_asmjs_enabled: false,
            js_mem_gc_empty_chunk_count_min: 0,
            js_mem_gc_high_frequency_low_limit_mb: 32,
            js_mem_gc_high_frequency_high_limit_mb: 128,
            js_mem_gc_high_frequency_heap_growth_max: 150,
            js_mem_gc_high_frequency_heap_growth_min: 125,
            js_mem_gc_low_frequency_heap_growth: 125,
            js_mem_gc_malloc_threshold_base_mb: 16,
            session_history_max_length: 0,
            expose_servointernals_globally: true,
            shell_background_color_rgba: theme::backdrop(profile.theme),
            js_ion_enabled: profile.faster_scripts,
            js_baseline_jit_enabled: profile.faster_scripts,
            ..Default::default()
        };
        let servo = ServoBuilder::default()
            .preferences(preferences)
            .opts(opts)
            .event_loop_waker(Box::new(Waker(proxy.clone())))
            .build();
        servo.setup_logging();
        let nonce = nonce();
        let scripts = Rc::new(UserContentManager::new(&servo));
        scripts.add_script(Rc::new(UserScript::new(
            clipboard::page_script(&nonce),
            None,
        )));
        scripts.add_script(Rc::new(UserScript::new(scroll::page_script(&nonce), None)));
        scripts.add_script(Rc::new(UserScript::new(FORM_ENTER.into(), None)));
        scripts.add_script(Rc::new(UserScript::new(COVERS.into(), None)));
        scripts.add_script(Rc::new(UserScript::new(VALVE.into(), None)));
        if !profile::wants(std::env::var("SOUNDSCAPE_PLAIN_SVG").ok().as_deref()) {
            scripts.add_script(Rc::new(UserScript::new(SVG_FIX.into(), None)));
            scripts.add_script(Rc::new(UserScript::new(LOGO_MOTION.into(), None)));
            if let Ok(place) = Url::parse("soundscape://logo_motion.css") {
                scripts.add_stylesheet(Rc::new(servo::user_contents::UserStyleSheet::new(
                    LOGO_STYLE.into(),
                    place,
                )));
            }
        }
        if let Ok(place) = Url::parse("soundscape://controls.css") {
            scripts.add_stylesheet(Rc::new(servo::user_contents::UserStyleSheet::new(
                CONTROLS.into(),
                place,
            )));
        }
        scripts.add_script(Rc::new(UserScript::new(
            soundscape_protocol::same_window_script(),
            None,
        )));
        let native_code = start.native.clone();
        let native_script = native_code.as_ref().map(|native| {
            let script = Rc::new(UserScript::new(native.clone(), None));
            scripts.add_script(script.clone());
            script
        });
        let desktop_font = std::env::var("SOUNDSCAPE_FONT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("sans-serif"))
            .or_else(|| start.font.clone());
        let font_script = add_font(&scripts, desktop_font.as_deref());
        if let Some(extra) = std::env::var_os("SOUNDSCAPE_EXTRA_SCRIPT")
            .and_then(|path| std::fs::read_to_string(path).ok())
        {
            scripts.add_script(Rc::new(UserScript::new(extra, None)));
        }
        if profile.show_fps {
            scripts.add_script(Rc::new(UserScript::new(FRAME_COUNTER.into(), None)));
        }
        let size = saved_size.unwrap_or_else(|| window.inner_size());
        let shell = Rc::new(Shell {
            window: RefCell::new(Some(Rc::new(window))),
            lingering: Cell::new(None),
            painted: Cell::new(false),
            scripts: scripts.clone(),
            theme: Cell::new(profile.theme),
            icon: Cell::new(start.icon),
            desktop_font: RefCell::new(desktop_font),
            font_script: RefCell::new(font_script),
            native_code: RefCell::new(native_code),
            native_script: RefCell::new(native_script),
            size: Cell::new(size),
            maximized: Cell::new(start.maximized),
            servo,
            context,
            clipboard: clipboard.clone(),
            webview: RefCell::new(None),
            openers: RefCell::new(Vec::new()),
            select: RefCell::new(None),
            waiting: RefCell::new(HashMap::new()),
            asked: Cell::new(0),
            typing: RefCell::new(None),
            composing: Cell::new(false),
            smooth: Cell::new(start.smooth),
            memory_limit: Cell::new(start.memory_limit),
            keep_window: Cell::new(start.keep_window),
            armed: Cell::new(false),
            loaded_at: Cell::new(std::time::Instant::now()),
            hidden_since: Cell::new(None),
            hide_gen: Cell::new(0),
            parked: RefCell::new(None),
            asking: Cell::new(None),
            park_after: valve::park_after(std::env::var("SOUNDSCAPE_PARK_SECONDS").ok().as_deref()),
            storage: profile.storage.clone(),
            glide: RefCell::new(glide::Glide::default()),
            fling: RefCell::new(glide::Fling::default()),
            link: launched.link.clone(),
            nonce,
            debug: profile::wants(std::env::var("SOUNDSCAPE_DEBUG").ok().as_deref()),
            proxy: proxy.clone(),
            held: Cell::new(ModifiersState::empty()),
            pointer: Cell::new(PhysicalPosition::new(0.0, 0.0)),
            over_slider: Cell::new(false),
        });
        ME.with(|me| *me.borrow_mut() = Rc::downgrade(&shell));
        let first = Url::parse(&start.url).unwrap_or_else(|_| notice());
        shell.link.url(&first);
        let mut builder = WebViewBuilder::new(&shell.servo, shell.context.clone())
            .url(first)
            .hidpi_scale_factor(Scale::new(
                shell.window().map_or(1.0, |window| window.scale_factor()) as f32,
            ))
            .user_content_manager(scripts)
            .delegate(shell.clone());
        if let Some(clipboard) = clipboard {
            builder = builder.clipboard_delegate(clipboard);
        }
        let webview = builder.build();
        webview.set_focused(true);
        *shell.webview.borrow_mut() = Some(webview.clone());
        webview.notify_theme_change(profile.theme);
        shell.set_hidden(false);
        shell
    }
}

pub(super) fn attributes(
    size: Option<PhysicalSize<u32>>,
    maximized: bool,
    icon: Option<u32>,
) -> WindowAttributes {
    let attributes = Window::default_attributes()
        .with_title("Soundscape")
        .with_min_inner_size(LogicalSize::new(380.0, 480.0));
    let attributes = named(attributes, "soundscape");
    let attributes = match size {
        Some(size) => attributes.with_inner_size(size),
        None => attributes.with_inner_size(LogicalSize::new(1200.0, 820.0)),
    };
    attributes
        .with_maximized(maximized)
        .with_window_icon(window_icon(icon))
}

pub(super) fn named(attributes: WindowAttributes, instance: &str) -> WindowAttributes {
    let attributes = WindowAttributesExtWayland::with_name(attributes, APP_ID, instance);
    WindowAttributesExtX11::with_name(attributes, APP_ID, instance)
}

pub(super) fn window_icon(accent: Option<u32>) -> Option<Icon> {
    let decoder = png::Decoder::new(std::io::Cursor::new(ICON_PNG));
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    if frame.color_type != png::ColorType::Rgba || frame.bit_depth != png::BitDepth::Eight {
        return None;
    }
    pixels.truncate(frame.buffer_size());
    if let Some(accent) = accent {
        soundscape_protocol::tint(&mut pixels, accent);
    }
    Icon::from_rgba(pixels, frame.width, frame.height).ok()
}

pub(super) struct Launched {
    pub(super) start: Start,
    pub(super) link: Rc<host::Link>,
}

pub(super) fn protocol_out() -> host::Out {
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
    let link = Rc::new(host::Link::new(out.clone(), server));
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
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let event_loop = EventLoop::<Wake>::with_user_event()
        .build()
        .expect("event loop");
    let proxy = event_loop.create_proxy();
    let quitter = proxy.clone();
    if let Ok(mut signals) = signal_hook::iterator::Signals::new([
        signal_hook::consts::SIGTERM,
        signal_hook::consts::SIGINT,
        signal_hook::consts::SIGHUP,
    ]) {
        std::thread::spawn(move || {
            if signals.forever().next().is_some() {
                let _ = quitter.send_event(Wake::Quit);
            }
        });
    }
    let listener = proxy.clone();
    let answers = out.clone();
    std::thread::spawn(move || {
        while let Some(message) = ipc::read::<ToWindow>(&mut input) {
            let Some(call) = message.and_then(|message| host::call_for(message, &answers)) else {
                continue;
            };
            if listener.send_event(Wake::Call(call)).is_err() {
                return;
            }
        }
        let _ = listener.send_event(Wake::Quit);
    });
    let mut runner = Runner {
        app: App::Starting(proxy, profile, Launched { start, link }),
        storage: storage.clone(),
        settled_at: Some(Instant::now() + software::SETTLED_AFTER),
        next_poll: Instant::now() + POLL_EVERY,
    };
    if let Err(error) = event_loop.run_app(&mut runner) {
        eprintln!("The Soundscape window stopped: {error}");
    }
    drop(runner);
    software::settled(storage.as_deref());
}
