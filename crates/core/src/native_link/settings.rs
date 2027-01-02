use super::*;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub struct PageSettings {
    #[serde(default)]
    pub volume: Option<f64>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default = "yes")]
    pub levelling: bool,
    #[serde(default)]
    pub crossfade: f64,
    #[serde(default = "yes")]
    pub visualizer: bool,
    #[serde(default)]
    pub visualizer_style: Style,
    #[serde(default)]
    pub visualizer_bounce: Bounce,
    #[serde(default)]
    pub visualizer_bars: usize,
    #[serde(default, deserialize_with = "hex_color")]
    pub accent: Option<u32>,
    #[serde(default)]
    pub accent_icon: bool,
    #[serde(default, deserialize_with = "deserialize_theme")]
    pub theme: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_equalizer")]
    pub equalizer: Option<Equalizer>,
}

#[derive(Deserialize)]
pub(super) struct PageEqualizer {
    #[serde(default, alias = "on")]
    pub(super) enabled: bool,
    #[serde(default)]
    pub(super) bands: Vec<f64>,
}

pub(super) fn deserialize_equalizer<'de, D: serde::Deserializer<'de>>(
    found: D,
) -> Result<Option<Equalizer>, D::Error> {
    Ok(
        Option::<PageEqualizer>::deserialize(found)?
            .map(|eq| Equalizer::new(eq.enabled, &eq.bands)),
    )
}

pub(super) fn deserialize_theme<'de, D: serde::Deserializer<'de>>(
    found: D,
) -> Result<Option<bool>, D::Error> {
    Ok(Option::<String>::deserialize(found)?
        .and_then(|text| crate::theme::chosen_dark(Some(&text))))
}

pub(super) fn hex_color<'de, D: serde::Deserializer<'de>>(
    found: D,
) -> Result<Option<u32>, D::Error> {
    Ok(Option::<String>::deserialize(found)?.and_then(|text| {
        let digits = text.strip_prefix('#')?;
        (digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .then(|| u32::from_str_radix(digits, 16).ok())
            .flatten()
    }))
}

pub(super) fn volume_percent(volume: f64) -> u8 {
    (volume.clamp(0.0, 1.0) * 100.0).round() as u8
}

pub(super) fn volume_from_percent(percent: u8) -> f64 {
    f64::from(percent.min(100)) / 100.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub volume: f64,
    pub volume_known: bool,
    pub muted: bool,
    pub levelling: bool,
    pub crossfade: f64,
    pub visualizer: Visualizer,
    pub accent: u32,
    pub accent_icon: bool,
    pub equalizer: Equalizer,
}

impl Settings {
    pub const DEFAULT: Settings = Settings {
        volume: DEFAULT_VOLUME,
        volume_known: false,
        muted: false,
        levelling: true,
        crossfade: 0.0,
        visualizer: Visualizer::DEFAULT,
        accent: DEFAULT_ACCENT,
        accent_icon: false,
        equalizer: Equalizer::DEFAULT,
    };

    pub fn with_volume(self, volume: f64) -> Settings {
        Settings {
            volume: volume.clamp(0.0, 1.0),
            volume_known: true,
            muted: false,
            ..self
        }
    }

    pub fn with(self, page: PageSettings) -> Settings {
        let seed_volume = (!self.volume_known)
            .then_some(page.volume)
            .flatten()
            .filter(|volume| (0.0..=1.0).contains(volume));
        let (volume, muted, volume_known) = match seed_volume {
            Some(volume) => (volume, page.muted, true),
            None => (self.volume, self.muted, self.volume_known),
        };
        Settings {
            volume,
            volume_known,
            muted,
            levelling: page.levelling,
            crossfade: if CROSSFADE_CHOICES.contains(&page.crossfade) {
                page.crossfade
            } else {
                0.0
            },
            visualizer: Visualizer::new(
                page.visualizer,
                page.visualizer_style,
                page.visualizer_bounce,
                page.visualizer_bars,
            ),
            accent: page.accent.unwrap_or(DEFAULT_ACCENT),
            accent_icon: page.accent_icon,
            equalizer: page.equalizer.unwrap_or(self.equalizer),
        }
    }

    pub(super) fn command(self) -> Command {
        Command::Settings {
            volume: self.volume,
            muted: self.muted,
            levelling: self.levelling,
            crossfade: self.crossfade,
            stream_quality: 0,
            visualizer: self.visualizer,
            equalizer: self.equalizer,
        }
    }
}

pub fn init(
    saved_volume: Option<u8>,
    saved_equalizer: Option<SavedEqualizer>,
    saved_accent_icon: bool,
) {
    let mut stored = SETTINGS.locked();
    if let Some(percent) = saved_volume {
        *stored = stored.with_volume(volume_from_percent(percent));
    }
    if let Some(eq) = saved_equalizer {
        stored.equalizer = Equalizer::from_saved(eq);
    }
    stored.accent_icon = saved_accent_icon;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DynamicAccent {
    active: bool,
    accent: Option<u32>,
}

pub(super) static SETTINGS: Mutex<Settings> = Mutex::new(Settings::DEFAULT);
static DYNAMIC_ACCENT: Mutex<DynamicAccent> = Mutex::new(DynamicAccent {
    active: false,
    accent: None,
});
static LAST_TRAY_ACCENT: Mutex<Option<Option<u32>>> = Mutex::new(None);

pub(super) static SHUFFLE: AtomicBool = AtomicBool::new(false);

#[derive(Deserialize)]
pub(super) struct Carried {
    pub(super) settings: Option<PageSettings>,
}

pub fn carried(message: &str) -> Option<PageSettings> {
    serde_json::from_str::<Carried>(message.strip_prefix(ASKED)?)
        .ok()?
        .settings
}

pub(super) fn yes() -> bool {
    true
}

pub(super) fn settings() -> Settings {
    *SETTINGS.locked()
}

pub(super) fn volume() -> f64 {
    settings().volume
}

pub fn current_volume() -> f64 {
    let stored = settings();
    if stored.muted {
        0.0
    } else {
        stored.volume.clamp(0.0, 1.0)
    }
}

pub fn set_volume(app: &AppHandle, volume: f64) -> bool {
    if !active(app) {
        return false;
    }
    let volume = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    {
        let mut stored = SETTINGS.locked();
        *stored = stored.with_volume(volume);
    }
    with_player(app, |player| player.send(Command::Volume(volume)));
    app.host().eval(MAIN, volume_script(volume));
    save_volume_later(app);
    crate::mini::wake();
    crate::media::poke();
    true
}

pub fn set_shuffle(app: &AppHandle, on: bool) -> bool {
    if !active(app) {
        return false;
    }
    SHUFFLE.store(on, Ordering::Relaxed);
    with_player(app, |player| player.send(Command::Shuffle(Some(on))));
    report_soon(app);
    crate::mini::wake();
    crate::media::poke();
    true
}

pub fn set_repeat(app: &AppHandle, mode: &str) -> bool {
    if !active(app) || !REPEAT_MODES.contains(&mode) {
        return false;
    }
    with_player(app, |player| {
        player.send(Command::SetRepeat(mode.to_string()))
    });
    report_soon(app);
    crate::mini::wake();
    crate::media::poke();
    true
}

pub(super) fn apply(app: &AppHandle, page: PageSettings) {
    let dyn_accent = *DYNAMIC_ACCENT.locked();
    let (fresh, changed, eq_changed, accent_icon_changed) = {
        let mut stored = SETTINGS.locked();
        let mut fresh = stored.with(page);
        if dyn_accent.active
            && let Some(cover_accent) = dyn_accent.accent
        {
            fresh.accent = cover_accent;
        }
        let changed = *stored != fresh;
        let eq_changed = stored.equalizer != fresh.equalizer;
        let accent_icon_changed = stored.accent_icon != fresh.accent_icon;
        *stored = fresh;
        (fresh, changed, eq_changed, accent_icon_changed)
    };
    let state = app.state::<AppState>();
    if state.config().visualizer != fresh.visualizer.on {
        state.update(|config| config.visualizer = fresh.visualizer.on);
    }
    let icon = icon_accent(page.accent_icon, page.accent.unwrap_or(DEFAULT_ACCENT));
    let icon_changed = state.config().icon_accent != icon;
    if icon_changed {
        state.update(|config| config.icon_accent = icon);
    }
    if icon_changed || accent_icon_changed {
        let effective = effective_tray_accent(
            fresh.accent_icon,
            icon,
            dyn_accent.active,
            dyn_accent.active,
            dyn_accent.accent,
        );
        push_tray_accent(app, effective, true);
        crate::mini::wake();
    }
    let theme = theme_choice(page.theme);
    if state.config().theme != theme {
        state.update(|config| config.theme = theme.clone());
    }
    crate::theme::set_preference(theme.as_deref());
    if changed {
        with_player(app, |player| player.send(fresh.command()));
        crate::mini::wake();
    }
    if eq_changed {
        save_equalizer_later(app, fresh.equalizer);
    }
}

pub(super) fn apply_dynamic_accent(
    app: &AppHandle,
    accent: Option<u32>,
    from_cover: bool,
    cover_matched: bool,
) {
    let active = from_cover && cover_matched;
    {
        let mut dyn_accent = DYNAMIC_ACCENT.locked();
        dyn_accent.active = active;
        dyn_accent.accent = active.then_some(accent).flatten();
    }
    {
        let mut stored = SETTINGS.locked();
        if active {
            stored.accent = accent.unwrap_or(DEFAULT_ACCENT);
        } else if let Some(fallback) = accent {
            stored.accent = fallback;
        }
    }
    let static_icon = app.state::<AppState>().config().icon_accent;
    let accent_icon = settings().accent_icon;
    let effective =
        effective_tray_accent(accent_icon, static_icon, from_cover, cover_matched, accent);
    push_tray_accent(app, effective, !from_cover);
    crate::mini::wake();
}

fn push_tray_accent(app: &AppHandle, accent: Option<u32>, immediate_launcher: bool) {
    let mut last = LAST_TRAY_ACCENT.locked();
    if *last == Some(accent) {
        return;
    }
    *last = Some(accent);
    drop(last);
    crate::tray::recolor_tray(accent);
    app.host().icon(accent);
    if immediate_launcher {
        crate::tray::recolor_launcher(accent);
    } else {
        crate::tray::recolor_launcher_debounced(accent);
    }
}

pub fn effective_tray_accent(
    accent_icon: bool,
    static_icon: Option<u32>,
    from_cover: bool,
    cover_matched: bool,
    cover_accent: Option<u32>,
) -> Option<u32> {
    if !accent_icon {
        return None;
    }
    if from_cover && cover_matched {
        cover_accent.filter(|color| *color != DEFAULT_ACCENT)
    } else {
        static_icon
    }
}

pub fn set_visualizer(app: &AppHandle, on: bool) {
    let fresh = {
        let mut stored = SETTINGS.locked();
        stored.visualizer.on = on;
        *stored
    };
    with_player(app, |player| player.send(fresh.command()));
}

pub fn icon_accent(wanted: bool, accent: u32) -> Option<u32> {
    (wanted && accent != DEFAULT_ACCENT).then_some(accent)
}

pub fn theme_choice(dark: Option<bool>) -> Option<String> {
    match dark {
        Some(true) => Some("dark".into()),
        Some(false) => Some("light".into()),
        None => None,
    }
}

pub fn accent() -> u32 {
    settings().accent
}

pub fn visualizer(app: &AppHandle) -> Option<Visualizer> {
    let shown = settings().visualizer;
    (shown.on && active(app)).then_some(shown)
}

pub fn spectrum(app: &AppHandle) -> Option<Vec<f32>> {
    with_player(app, Player::spectrum).flatten()
}
