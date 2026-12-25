use super::*;

#[cfg(target_os = "windows")]
pub fn setup_gstreamer() {
    if std::env::var_os("GST_PLUGIN_PATH_1_0").is_some() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = exe.parent() else {
        return;
    };
    let plugins = dir.join("gstreamer-plugins");
    if !plugins.is_dir() {
        return;
    }
    unsafe {
        std::env::set_var("GST_PLUGIN_PATH_1_0", &plugins);
        std::env::set_var("GST_PLUGIN_SYSTEM_PATH_1_0", plugins);
        std::env::set_var("GST_REGISTRY_FORK", "no");
    }
    if std::env::var_os("GST_REGISTRY_1_0").is_none()
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        let registry_dir = std::path::PathBuf::from(local).join(crate::IDENTIFIER);
        let _ = std::fs::create_dir_all(&registry_dir);
        unsafe {
            std::env::set_var("GST_REGISTRY_1_0", registry_dir.join("gst-registry.bin"));
        }
    }
}

static EQUALIZER_SETUP: Mutex<()> = Mutex::new(());

pub(super) fn apply_equalizer(element: &gst::Element, equalizer: Equalizer) {
    let gains = equalizer.effective_gains();
    for (name, gain) in EQ_BAND_NAMES.iter().zip(gains) {
        element.set_property(name, gain);
    }
}

pub(super) fn make_audio_filter(
    visualizer: bool,
    equalizer: Equalizer,
) -> (
    Option<gst::Element>,
    Option<gst::Element>,
    Option<gst::Element>,
) {
    let spectrum = gst::ElementFactory::make("spectrum").build().ok();
    if let Some(ref spec) = spectrum {
        spec.set_property("bands", SPECTRUM_RAW_BANDS);
        spec.set_property("threshold", SPECTRUM_THRESHOLD_DB);
        spec.set_property("interval", SPECTRUM_EVERY.as_nanos() as u64);
        spec.set_property("post-messages", visualizer);
    }
    let eq = {
        let _one_at_a_time = EQUALIZER_SETUP.locked();
        gst::ElementFactory::make("equalizer-10bands").build().ok()
    };
    if let Some(ref eq_elem) = eq {
        apply_equalizer(eq_elem, equalizer);
    }
    match (eq, spectrum) {
        (Some(eq_elem), Some(spec)) => {
            let bin = gst::Bin::default();
            if bin.add_many([&eq_elem, &spec]).is_ok()
                && eq_elem.link(&spec).is_ok()
                && let (Some(sink_pad), Some(src_pad)) =
                    (eq_elem.static_pad("sink"), spec.static_pad("src"))
                && let (Ok(ghost_sink), Ok(ghost_src)) = (
                    gst::GhostPad::with_target(&sink_pad),
                    gst::GhostPad::with_target(&src_pad),
                )
                && bin.add_pad(&ghost_sink).is_ok()
                && bin.add_pad(&ghost_src).is_ok()
            {
                return (Some(bin.upcast()), Some(spec), Some(eq_elem));
            }
            (Some(spec.clone()), Some(spec), None)
        }
        (None, Some(spec)) => (Some(spec.clone()), Some(spec), None),
        (Some(eq_elem), None) => (Some(eq_elem.clone()), None, Some(eq_elem)),
        (None, None) => (None, None, None),
    }
}

pub(super) struct BuiltPlaybin {
    pub(super) playbin: gst::Element,
    pub(super) active: Arc<AtomicBool>,
    pub(super) switching: Arc<AtomicBool>,
    pub(super) spectrum: Option<gst::Element>,
    pub(super) equalizer: Option<gst::Element>,
}

pub(super) fn make_playbin(
    queue: &Arc<Mutex<Queue>>,
    relay: &Relay,
    visualizer: bool,
    equalizer: Equalizer,
) -> Result<BuiltPlaybin, String> {
    let playbin = gst::ElementFactory::make("playbin")
        .build()
        .map_err(|_| "GStreamer's playbin is missing".to_string())?;
    playbin.set_property_from_str("flags", "audio+soft-volume");
    playbin.set_property("buffer-size", 2i32 * 1024 * 1024);
    playbin.set_property("buffer-duration", 10_000_000_000i64);
    if let Some(sink) = audio_sink() {
        playbin.set_property("audio-sink", &sink);
    }
    let (filter, spectrum, equalizer_element) = make_audio_filter(visualizer, equalizer);
    if let Some(ref audio_filter) = filter {
        playbin.set_property("audio-filter", audio_filter);
    }
    if let Ok(fake) = gst::ElementFactory::make("fakesink").build() {
        playbin.set_property("video-sink", &fake);
    }
    let switching = Arc::new(AtomicBool::new(false));
    let switched = switching.clone();
    playbin.connect("source-setup", false, move |values| {
        switched.store(false, Ordering::Release);
        if let Ok(source) = values[1].get::<gst::Element>()
            && source.find_property("timeout").is_some()
        {
            source.set_property_from_str("timeout", "60");
        }
        None
    });
    let active = Arc::new(AtomicBool::new(true));
    let still = active.clone();
    let switches = switching.clone();
    let next_queue = queue.clone();
    let next_relay = relay.clone();
    playbin.connect("about-to-finish", false, move |values| {
        let Ok(playbin) = values[0].get::<gst::Element>() else {
            return None;
        };
        let mut queue = next_queue.locked();
        if !still.load(Ordering::Relaxed) || queue.sleep_after_song {
            return None;
        }
        if let Some(next) = next_index(queue.at, queue.tracks.len(), &queue.repeat) {
            let length = playbin
                .query_duration::<gst::ClockTime>()
                .map(|time| time.nseconds() as f64 / 1e9)
                .filter(|seconds| *seconds > 0.0)
                .or_else(|| queue.tracks.get(queue.at).and_then(|track| track.duration));
            if should_crossfade(
                queue.crossfade,
                &queue.repeat,
                &queue.tracks,
                queue.at,
                next,
                length,
            ) {
                return None;
            }
            if let Some(uri) = queue
                .tracks
                .get(next)
                .and_then(|track| source_for(&next_relay, track))
            {
                switches.store(true, Ordering::Relaxed);
                playbin.set_property("uri", uri.as_str());
                queue.coming = Some(next);
            }
        }
        None
    });
    Ok(BuiltPlaybin {
        playbin,
        active,
        switching,
        spectrum,
        equalizer: equalizer_element,
    })
}

pub(super) fn playback_loading(
    want_playing: bool,
    released: bool,
    state: gst::State,
    buffering: bool,
    seek_when_ready: bool,
) -> bool {
    want_playing && !released && (buffering || seek_when_ready || state != gst::State::Playing)
}

pub(super) fn audio_sink() -> Option<gst::Element> {
    let description = std::env::var("SOUNDSCAPE_AUDIO_SINK").ok()?;
    gst::parse::launch(&description).ok()
}
