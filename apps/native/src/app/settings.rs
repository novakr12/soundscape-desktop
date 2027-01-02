use crate::app::format::scrobble_waiting_label;
use crate::app::{App, Message, NATIVE_VERSION, SLEEP_CHOICES, SleepChoice, UpdateCheckState};
use crate::smooth_scroll::smooth_scroll;
use crate::theme::{self, DEFAULT_ACCENT};
use iced::widget::{
    Row, button, column, container, pick_list, row, scrollable, slider, text, text_input, toggler,
};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::config::Config;
use soundscape_core::native::{
    Bounce, EQ_BAND_COUNT, EQ_MAX_DB, EQ_MIN_DB, EQ_PRESETS, Equalizer, Style as VisualizerStyle,
    Visualizer,
};
use soundscape_core::relay::{SOUND_QUALITIES, known_quality};
use soundscape_core::{autostart, keyring};
use std::path::Path;

const EQ_LABELS: [&str; EQ_BAND_COUNT] = [
    "31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
];
const CROSSFADE_SECONDS: [f64; 6] = [0.0, 2.0, 4.0, 6.0, 8.0, 12.0];
const BAR_CHOICES: [usize; 4] = [4, 6, 8, 12];
const STYLES: [VisualizerStyle; 3] = [
    VisualizerStyle::Bars,
    VisualizerStyle::Wave,
    VisualizerStyle::Dots,
];
const BOUNCES: [Bounce; 4] = [
    Bounce::Gentle,
    Bounce::Normal,
    Bounce::Lively,
    Bounce::Extreme,
];
const ACCENT_PRESETS: [(&str, u32); 8] = [
    ("Green", DEFAULT_ACCENT),
    ("Teal", 0x14b8a6),
    ("Blue", 0x3b82f6),
    ("Purple", 0x8b5cf6),
    ("Pink", 0xec4899),
    ("Red", 0xef4444),
    ("Orange", 0xf97316),
    ("Yellow", 0xeab308),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossfadeChoice(pub f64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualityChoice(pub u8);

pub(super) fn saved_crossfade(seconds: u8) -> f64 {
    let secs = f64::from(seconds);
    if CROSSFADE_SECONDS.contains(&secs) {
        secs
    } else {
        0.0
    }
}

pub(super) fn saved_visualizer(config: &Config) -> Visualizer {
    Visualizer::new(
        config.visualizer,
        config.visualizer_style.unwrap_or_default(),
        config.visualizer_bounce.unwrap_or_default(),
        config
            .visualizer_bars
            .map_or(Visualizer::DEFAULT.bars, usize::from),
    )
}

impl std::fmt::Display for CrossfadeChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 <= 0.0 {
            f.write_str("Off")
        } else {
            write!(f, "{}s", self.0 as u32)
        }
    }
}

impl std::fmt::Display for QualityChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            0 => f.write_str("Original"),
            160 => f.write_str("High (Opus 160)"),
            kbps => write!(f, "Data saver (Opus {kbps})"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleChoice(pub VisualizerStyle);

impl std::fmt::Display for StyleChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            VisualizerStyle::Bars => "Bars",
            VisualizerStyle::Wave => "Wave (mirrored)",
            VisualizerStyle::Dots => "Dots",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BounceChoice(pub Bounce);

impl std::fmt::Display for BounceChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            Bounce::Gentle => "Gentle",
            Bounce::Normal => "Normal",
            Bounce::Lively => "Lively",
            Bounce::Extreme => "Extreme",
        })
    }
}

const AUTOSTART_ID: &str = "io.github.novakr12.SoundscapeNative";
const AUTOSTART_NAME: &str = "soundscape-native";

/// Shows what the system really does at login. A Flatpak can't ask, but its settings are its own,
/// so the choice older versions saved as `autostart` is moved over. Returns whether to save.
fn settle_autostart(config: &mut Config, entry: Option<bool>, flatpak: bool) -> bool {
    if let Some(on) = entry {
        config.native_autostart = on;
        return false;
    }
    let moves = flatpak && std::mem::take(&mut config.autostart);
    config.native_autostart |= moves;
    moves
}

pub(super) fn load_autostart(config: &mut Config, dir: &Path, in_keyring: bool) {
    let entry = autostart::is_enabled_for(AUTOSTART_ID, AUTOSTART_NAME);
    if settle_autostart(config, entry, autostart::in_flatpak()) {
        keyring::save(config, dir, in_keyring);
    }
}

fn resolve_autostart_outcome(
    requested: bool,
    outcome: Result<bool, String>,
) -> Result<bool, String> {
    match outcome {
        Ok(true) => Ok(requested),
        Ok(false) => Err("System denied autostart permission.".into()),
        Err(err) => Err(err),
    }
}

impl App {
    pub(super) fn on_eq_band_changed(&mut self, index: usize, db: f64) -> Task<Message> {
        if index < EQ_BAND_COUNT {
            let mut bands = self.playback.equalizer.bands;
            bands[index] = db;
            self.playback.equalizer = Equalizer::new(self.playback.equalizer.on, &bands);
            return self.save_eq_and_push();
        }
        Task::none()
    }

    pub(super) fn on_eq_preset_picked(&mut self, name: String) -> Task<Message> {
        if let Some(preset) = soundscape_core::native::EQ_PRESETS
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&name))
        {
            let enable = self.playback.equalizer.on || preset.name != "Flat";
            self.playback.equalizer = Equalizer::new(enable, &preset.bands);
            return self.save_eq_and_push();
        }
        if let Some(saved) = self
            .config
            .eq_presets
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(&name))
        {
            let eq = Equalizer::from_saved(soundscape_core::config::SavedEqualizer {
                on: true,
                bands: saved.bands,
            });
            self.playback.equalizer = eq;
            return self.save_eq_and_push();
        }
        Task::none()
    }

    pub(super) fn on_save_eq_preset(&mut self) -> Task<Message> {
        let name: String = self
            .playback
            .eq_preset_input
            .trim()
            .chars()
            .take(40)
            .collect();
        if name.is_empty() || name.eq_ignore_ascii_case("Custom") {
            return Task::none();
        }
        if soundscape_core::native::EQ_PRESETS
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&name))
        {
            return Task::none();
        }
        let bands = self.playback.equalizer.to_saved().bands;
        if let Some(existing) = self
            .config
            .eq_presets
            .iter_mut()
            .find(|p| p.name.eq_ignore_ascii_case(&name))
        {
            existing.name = name;
            existing.bands = bands;
        } else if self.config.eq_presets.len() < 20 {
            self.config
                .eq_presets
                .push(soundscape_core::config::SavedEqPreset { name, bands });
        } else {
            self.status_error = Some("You can save up to 20 presets. Remove one first.".into());
            return Task::none();
        }
        self.playback.eq_preset_input.clear();
        keyring::save(&self.config, &self.dir, self.in_keyring);
        Task::none()
    }

    pub(super) fn on_visualizer_bars_picked(&mut self, bars: usize) -> Task<Message> {
        self.playback.visualizer = Visualizer::new(
            self.playback.visualizer.on,
            self.playback.visualizer.style,
            self.playback.visualizer.bounce,
            bars,
        );
        self.save_visualizer_and_push();
        Task::none()
    }

    pub(super) fn on_toggle_autostart(&mut self, on: bool) -> Task<Message> {
        self.autostart_error = None;
        Task::perform(
            async move {
                let outcome = autostart::set_for(AUTOSTART_ID, AUTOSTART_NAME, on).await;
                resolve_autostart_outcome(on, outcome)
            },
            Message::AutostartApplied,
        )
    }

    pub(super) fn on_autostart_applied(&mut self, result: Result<bool, String>) -> Task<Message> {
        match result {
            Ok(actual) => {
                self.config.native_autostart = actual;
                self.autostart_error = None;
                keyring::save(&self.config, &self.dir, self.in_keyring);
            }
            Err(err) => {
                self.autostart_error = Some(err);
            }
        }
        Task::none()
    }

    pub(super) fn on_discord_app_id_changed(&mut self, value: String) -> Task<Message> {
        self.discord_app_id_input = value.clone();
        let trimmed = value.trim();
        if trimmed.is_empty() {
            self.config.discord_app_id = None;
            keyring::save(&self.config, &self.dir, self.in_keyring);
            self.desktop.set_discord(self.config.discord, None);
        } else if soundscape_core::discord::valid_app_id(trimmed) {
            let valid = Some(trimmed.to_string());
            self.config.discord_app_id = valid.clone();
            keyring::save(&self.config, &self.dir, self.in_keyring);
            self.desktop.set_discord(self.config.discord, valid);
        }
        Task::none()
    }

    pub(super) fn view_settings(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let crossfade_options: Vec<CrossfadeChoice> = CROSSFADE_SECONDS
            .iter()
            .copied()
            .map(CrossfadeChoice)
            .collect();
        let quality_options: Vec<QualityChoice> =
            SOUND_QUALITIES.iter().copied().map(QualityChoice).collect();
        let style_options: Vec<StyleChoice> = STYLES.iter().copied().map(StyleChoice).collect();
        let bounce_options: Vec<BounceChoice> = BOUNCES.iter().copied().map(BounceChoice).collect();
        let bar_options: Vec<usize> = BAR_CHOICES.to_vec();

        let current_sleep =
            SleepChoice::from_snapshot(self.snapshot.as_ref().and_then(|s| s.sleep.as_ref()));
        let sleep_options: Vec<SleepChoice> = SLEEP_CHOICES.to_vec();
        let active_accent = self.config.icon_accent.unwrap_or(DEFAULT_ACCENT);

        let mut accent_row = Row::new().spacing(8).align_y(Alignment::Center);
        for (name, hex) in ACCENT_PRESETS {
            let selected = active_accent == hex;
            let color = theme::rgb(hex);
            let label = text(if selected {
                format!("● {name}")
            } else {
                name.to_string()
            })
            .size(12)
            .color(if selected {
                color
            } else {
                theme.palette().text
            });
            accent_row = accent_row.push(
                button(label)
                    .padding([5, 10])
                    .style(theme::nav_button(selected))
                    .on_press(Message::AccentPicked(hex)),
            );
        }

        let playback_card = container(
            column![
                text("Playback").size(16),
                toggler(self.playback.levelling)
                    .label("ReplayGain volume levelling")
                    .on_toggle(Message::ToggleLevelling),
                toggler(self.config.autoplay)
                    .label("Autoplay similar songs when the queue ends")
                    .on_toggle(Message::ToggleAutoplay),
                toggler(self.config.waveform)
                    .label("Waveform seekbar")
                    .on_toggle(Message::ToggleWaveform),
                row![
                    column![
                        text("Crossfade").size(14),
                        text("Smoothly blends between songs (same-album tracks stay gapless)")
                            .size(11)
                            .color(muted),
                    ]
                    .spacing(2)
                    .width(Fill),
                    pick_list(
                        crossfade_options,
                        Some(CrossfadeChoice(self.playback.crossfade)),
                        Message::CrossfadePicked
                    ),
                ]
                .align_y(Alignment::Center),
                row![
                    column![
                        text("Streaming quality").size(14),
                        text("Smaller songs load faster on slow internet")
                            .size(11)
                            .color(muted),
                    ]
                    .spacing(2)
                    .width(Fill),
                    pick_list(
                        quality_options.clone(),
                        Some(QualityChoice(known_quality(self.config.stream_quality))),
                        Message::StreamQualityPicked
                    ),
                ]
                .align_y(Alignment::Center),
                row![
                    column![
                        text("Quality of new downloads").size(14),
                        text("Songs that are already small stay as they are")
                            .size(11)
                            .color(muted),
                    ]
                    .spacing(2)
                    .width(Fill),
                    pick_list(
                        quality_options,
                        Some(QualityChoice(known_quality(self.config.download_quality))),
                        Message::DownloadQualityPicked
                    ),
                ]
                .align_y(Alignment::Center),
                row![
                    text("Sleep timer").size(14).width(Fill),
                    pick_list(sleep_options, Some(current_sleep), Message::SleepPicked),
                ]
                .align_y(Alignment::Center),
                toggler(self.config.keep_running)
                    .label("Keep playing in system tray when window is closed")
                    .on_toggle(Message::ToggleKeepRunning),
                toggler(self.window.dark)
                    .label("Dark theme")
                    .on_toggle(Message::ToggleTheme),
                text("Accent color").size(14),
                scrollable(accent_row).direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::default(),
                )),
                toggler(self.config.accent_from_cover)
                    .label("Match album cover color")
                    .on_toggle(Message::ToggleAccentFromCover),
                toggler(self.config.accent_theme)
                    .label("Tint theme to accent")
                    .on_toggle(Message::ToggleAccentTheme),
            ]
            .spacing(12),
        )
        .padding(16)
        .style(theme::card);

        let mut scrobble_col = column![
            text("Scrobbling & Startup").size(16),
            toggler(self.config.native_autostart)
                .label("Start in background at login")
                .on_toggle(Message::ToggleAutostart),
        ]
        .spacing(12);
        if let Some(err) = &self.autostart_error {
            scrobble_col = scrobble_col.push(text(err).size(12).color(theme.palette().danger));
        }
        scrobble_col = scrobble_col.push(
            toggler(self.config.scrobbling)
                .label("Scrobble external media players (MPRIS / SMTC)")
                .on_toggle(Message::ToggleScrobbling),
        );
        if self.config.scrobbling && self.scrobble_status.held_back {
            scrobble_col = scrobble_col.push(
                text("Paused or switched off in Soundscape Desktop.")
                    .size(12)
                    .color(muted),
            );
        }
        if let Some((track, player_name)) = &self.scrobble_status.listening {
            scrobble_col = scrobble_col.push(
                text(format!(
                    "Listening via {player_name}: {} — {}",
                    track.title, track.artist
                ))
                .size(12)
                .color(muted),
            );
        }
        let waiting_text = scrobble_waiting_label(self.scrobble_status.waiting)
            .unwrap_or_else(|| "Offline scrobble queue is empty.".into());
        let mut waiting_row = row![text(waiting_text).size(12).color(muted).width(Fill)]
            .spacing(10)
            .align_y(Alignment::Center);
        if self.scrobble_status.waiting > 0 {
            waiting_row = waiting_row.push(
                button(text("Retry now").size(12))
                    .style(theme::subtle_button)
                    .padding([5, 12])
                    .on_press(Message::RetryScrobbleQueue),
            );
        }
        scrobble_col = scrobble_col.push(waiting_row);
        if !self.scrobble_status.players.is_empty() {
            scrobble_col =
                scrobble_col.push(text("Detected external players").size(13).color(muted));
            for player in &self.scrobble_status.players {
                let id = player.id.clone();
                scrobble_col = scrobble_col.push(
                    toggler(player.enabled)
                        .label(player.name.clone())
                        .on_toggle(move |on| Message::ToggleExternalPlayer(id.clone(), on)),
                );
            }
        }
        let scrobble_card = container(scrobble_col).padding(16).style(theme::card);

        let mut local_col = column![
            text("Local Files").size(16),
            text("Scan folders on this computer for audio files. Kept separate from your Navidrome library.")
                .size(12)
                .color(muted),
        ]
        .spacing(10);
        for dir in &self.config.local_dirs {
            let count = self
                .local
                .dir_counts
                .iter()
                .find(|(d, _)| d == dir)
                .map(|(_, c)| *c);
            let label = match count {
                Some(n) => format!("{dir} ({n} songs)"),
                None => dir.clone(),
            };
            local_col = local_col.push(
                row![
                    text(label).size(13).width(Fill),
                    button(text("Remove").size(12))
                        .style(theme::subtle_button)
                        .padding([4, 10])
                        .on_press(Message::RemoveLocalDir(dir.clone())),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            );
        }
        let add_dir_ready = !self.local.dir_input.trim().is_empty();
        local_col = local_col.push(
            row![
                button(
                    text(if self.local.picker_busy {
                        "Opening…"
                    } else {
                        "Add folder…"
                    })
                    .size(13)
                )
                .style(theme::subtle_button)
                .padding([7, 12])
                .on_press_maybe((!self.local.picker_busy).then_some(Message::PickLocalDir)),
                text_input("/path/to/music", &self.local.dir_input)
                    .on_input(Message::LocalDirInputChanged)
                    .on_submit(Message::AddLocalDirSubmitted)
                    .style(theme::search_input)
                    .padding([7, 10])
                    .width(Fill),
                button(text("Add").size(13))
                    .style(theme::subtle_button)
                    .padding([7, 12])
                    .on_press_maybe(add_dir_ready.then_some(Message::AddLocalDirSubmitted)),
                button(
                    text(if self.local.scanning {
                        "Scanning…"
                    } else {
                        "Rescan"
                    })
                    .size(13)
                )
                .style(theme::subtle_button)
                .padding([7, 12])
                .on_press_maybe(
                    (!self.local.scanning && !self.config.local_dirs.is_empty())
                        .then_some(Message::RescanLocalFiles),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        if let Some(err) = &self.local.picker_error {
            local_col = local_col.push(text(err).size(12).color(theme.palette().danger));
        }
        for warning in &self.local.warnings {
            local_col = local_col.push(text(warning).size(12).color(theme.palette().danger));
        }
        let local_files_card = container(local_col).padding(16).style(theme::card);

        let visualizer_card = container(
            column![
                text("Visualizer").size(16),
                toggler(self.playback.visualizer.on)
                    .label("Show live audio visualizer")
                    .on_toggle(Message::ToggleVisualizer),
                row![
                    text("Style").size(14).width(Fill),
                    pick_list(
                        style_options,
                        Some(StyleChoice(self.playback.visualizer.style)),
                        Message::VisualizerStylePicked
                    ),
                ]
                .align_y(Alignment::Center),
                row![
                    text("Bounciness").size(14).width(Fill),
                    pick_list(
                        bounce_options,
                        Some(BounceChoice(self.playback.visualizer.bounce)),
                        Message::VisualizerBouncePicked
                    ),
                ]
                .align_y(Alignment::Center),
                row![
                    text("Bars").size(14).width(Fill),
                    pick_list(
                        bar_options,
                        Some(self.playback.visualizer.bars),
                        Message::VisualizerBarsPicked
                    ),
                ]
                .align_y(Alignment::Center),
            ]
            .spacing(12),
        )
        .padding(16)
        .style(theme::card);

        let mut eq_bands = Row::new().spacing(12).align_y(Alignment::Center);
        for (i, label) in EQ_LABELS.iter().enumerate() {
            let db = self.playback.equalizer.bands[i];
            eq_bands = eq_bands.push(
                column![
                    text(format!("{db:+.1}")).size(11).color(muted),
                    slider(EQ_MIN_DB..=EQ_MAX_DB, db, move |v| Message::EqBandChanged(
                        i, v
                    ))
                    .step(0.5)
                    .width(68),
                    text(*label).size(11).color(muted),
                ]
                .spacing(4)
                .align_x(Alignment::Center),
            );
        }

        let mut preset_options: Vec<String> =
            EQ_PRESETS.iter().map(|p| p.name.to_string()).collect();
        for saved in &self.config.eq_presets {
            if !preset_options
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&saved.name))
            {
                preset_options.push(saved.name.clone());
            }
        }
        let matched_preset = self
            .playback
            .equalizer
            .matching_preset_name(&self.config.eq_presets);
        let active_custom_preset = matched_preset.as_ref().and_then(|name| {
            self.config
                .eq_presets
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(name))
                .map(|p| p.name.clone())
        });
        let selected_preset = matched_preset.unwrap_or_else(|| "Custom".to_string());
        if selected_preset == "Custom" {
            preset_options.push("Custom".to_string());
        }

        let mut eq_toolbar = row![
            text("Preset").size(13).color(muted),
            pick_list(
                preset_options,
                Some(selected_preset),
                Message::EqPresetPicked
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if let Some(custom_name) = active_custom_preset {
            eq_toolbar = eq_toolbar.push(
                button(text("Delete").size(12))
                    .style(theme::subtle_button)
                    .padding([5, 10])
                    .on_press(Message::DeleteEqPreset(custom_name)),
            );
        }

        let eq_save_ready = !self.playback.eq_preset_input.trim().is_empty();
        let eq_save_row = row![
            text_input("Save preset as…", &self.playback.eq_preset_input)
                .on_input(Message::EqPresetNameChanged)
                .on_submit(Message::SaveEqPreset)
                .style(theme::search_input)
                .padding([6, 10])
                .width(Fill),
            button(text("Save preset").size(12))
                .style(theme::subtle_button)
                .padding([6, 12])
                .on_press_maybe(eq_save_ready.then_some(Message::SaveEqPreset)),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let eq_card = container(
            column![
                row![
                    text("10-Band Equalizer").size(16).width(Fill),
                    toggler(self.playback.equalizer.on).on_toggle(Message::ToggleEqualizer),
                    button(text("Reset").size(12))
                        .style(theme::subtle_button)
                        .padding([5, 10])
                        .on_press(Message::ResetEq),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                eq_toolbar,
                scrollable(eq_bands).direction(scrollable::Direction::Horizontal(
                    scrollable::Scrollbar::default(),
                )),
                eq_save_row,
            ]
            .spacing(12),
        )
        .padding(16)
        .style(theme::card);

        let trimmed_app_id = self.discord_app_id_input.trim();
        let app_id_valid = soundscape_core::discord::valid_app_id(trimmed_app_id);
        let mut discord_col = column![
            text("Discord Rich Presence").size(16),
            toggler(self.config.discord)
                .label("Share what you're listening to on Discord")
                .on_toggle(Message::ToggleDiscord),
            row![
                text("Discord Application ID").size(13).width(170),
                text_input("17–20 digit Application ID", &self.discord_app_id_input)
                    .on_input(Message::DiscordAppIdChanged)
                    .style(theme::search_input)
                    .padding(8),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(10);
        if !trimmed_app_id.is_empty() && !app_id_valid {
            discord_col = discord_col.push(
                text("Application ID must be 17–20 digits.")
                    .size(12)
                    .color(theme.palette().danger),
            );
        } else {
            discord_col = discord_col.push(
                text("Uses your local Discord IPC socket; leaves private server covers private.")
                    .size(12)
                    .color(muted),
            );
        }
        let discord_card = container(discord_col).padding(16).style(theme::card);

        let account_card = container(
            row![
                column![
                    text("Server").size(15),
                    text(self.config.server.as_deref().unwrap_or(""))
                        .size(12)
                        .color(muted),
                ]
                .spacing(2)
                .width(Fill),
                button(text("Disconnect").size(13))
                    .style(button::danger)
                    .padding([8, 14])
                    .on_press(Message::Disconnect),
            ]
            .align_y(Alignment::Center),
        )
        .padding(16)
        .style(theme::card);

        let version_line = match &self.update_check {
            UpdateCheckState::Idle => format!("Soundscape Native v{NATIVE_VERSION}"),
            UpdateCheckState::Checking => {
                format!("Soundscape Native v{NATIVE_VERSION} · Checking for updates…")
            }
            UpdateCheckState::UpToDate => {
                format!("Soundscape Native v{NATIVE_VERSION} · You're up to date.")
            }
            UpdateCheckState::Available { version, .. } => {
                format!("Soundscape Native v{NATIVE_VERSION} · Version {version} is out.")
            }
            UpdateCheckState::Error(err) => {
                format!("Soundscape Native v{NATIVE_VERSION} · {err}")
            }
        };
        let mut this_app_actions = row![].spacing(8).align_y(Alignment::Center);
        if let UpdateCheckState::Available { url, .. } = &self.update_check {
            this_app_actions = this_app_actions.push(
                button(text("Download").size(13))
                    .style(theme::play_pill)
                    .padding([8, 14])
                    .on_press(Message::OpenUpdateDownload(url.clone())),
            );
        }
        let check_btn = if matches!(self.update_check, UpdateCheckState::Checking) {
            button(text("Checking…").size(13))
                .style(theme::subtle_button)
                .padding([8, 14])
        } else {
            button(text("Check for updates").size(13))
                .style(theme::subtle_button)
                .padding([8, 14])
                .on_press(Message::CheckForUpdates)
        };
        this_app_actions = this_app_actions.push(check_btn);

        let this_app_card = container(
            row![
                column![
                    text("This app").size(15),
                    text(version_line).size(12).color(
                        if matches!(self.update_check, UpdateCheckState::Error(_)) {
                            theme.palette().danger
                        } else {
                            muted
                        },
                    ),
                ]
                .spacing(2)
                .width(Fill),
                this_app_actions,
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .padding(16)
        .style(theme::card);

        smooth_scroll(
            scrollable(
                column![
                    text("Settings").size(22),
                    playback_card,
                    local_files_card,
                    scrobble_card,
                    visualizer_card,
                    eq_card,
                    discord_card,
                    account_card,
                    this_app_card,
                ]
                .spacing(14),
            )
            .height(Fill),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BounceChoice, CrossfadeChoice, EQ_LABELS, QualityChoice, StyleChoice, saved_crossfade,
        saved_visualizer,
    };
    use crate::app::SleepChoice;
    use soundscape_core::config::Config;
    use soundscape_core::native::{Bounce, EQ_BAND_COUNT, Style as VisualizerStyle, Visualizer};

    #[test]
    fn defines_ten_eq_band_labels() {
        assert_eq!(EQ_LABELS.len(), EQ_BAND_COUNT);
        assert_eq!(EQ_LABELS[0], "31");
        assert_eq!(EQ_LABELS[9], "16k");
    }

    #[test]
    fn displays_picker_labels_cleanly() {
        assert_eq!(CrossfadeChoice(0.0).to_string(), "Off");
        assert_eq!(CrossfadeChoice(4.0).to_string(), "4s");
        for seconds in [0u8, 2, 4, 6, 8, 12] {
            assert_eq!(saved_crossfade(seconds), f64::from(seconds));
        }
        assert_eq!(saved_crossfade(5), 0.0);
        assert_eq!(saved_crossfade(99), 0.0);
        assert_eq!(StyleChoice(VisualizerStyle::Bars).to_string(), "Bars");
        assert_eq!(
            StyleChoice(VisualizerStyle::Wave).to_string(),
            "Wave (mirrored)"
        );
        assert_eq!(StyleChoice(VisualizerStyle::Dots).to_string(), "Dots");
        assert_eq!(BounceChoice(Bounce::Lively).to_string(), "Lively");
        assert_eq!(QualityChoice(0).to_string(), "Original");
        assert_eq!(QualityChoice(160).to_string(), "High (Opus 160)");
        assert_eq!(QualityChoice(128).to_string(), "Data saver (Opus 128)");
        assert_eq!(SleepChoice::Off.to_string(), "Off");
        assert_eq!(SleepChoice::AfterSong.to_string(), "End of song");
        assert_eq!(SleepChoice::Minutes(30).to_string(), "30 min");
    }

    #[test]
    fn restores_saved_visualizer_with_safe_fallbacks() {
        assert_eq!(saved_visualizer(&Config::default()), Visualizer::DEFAULT);

        let custom = Config {
            visualizer: false,
            visualizer_style: Some(VisualizerStyle::Wave),
            visualizer_bounce: Some(Bounce::Extreme),
            visualizer_bars: Some(12),
            ..Config::default()
        };
        assert_eq!(
            saved_visualizer(&custom),
            Visualizer::new(false, VisualizerStyle::Wave, Bounce::Extreme, 12)
        );

        let invalid_bars = Config {
            visualizer_bars: Some(99),
            ..Config::default()
        };
        assert_eq!(
            saved_visualizer(&invalid_bars).bars,
            Visualizer::DEFAULT.bars
        );
    }

    #[test]
    fn start_at_login_follows_the_system_and_moves_over_once() {
        let old = Config {
            autostart: true,
            ..Config::default()
        };
        let settle = |config: &Config, entry, flatpak| {
            let mut config = config.clone();
            let save = super::settle_autostart(&mut config, entry, flatpak);
            (config.autostart, config.native_autostart, save)
        };
        assert_eq!(settle(&old, Some(true), false), (true, true, false));
        assert_eq!(settle(&old, Some(false), false), (true, false, false));
        assert_eq!(settle(&old, None, false), (true, false, false));
        assert_eq!(settle(&old, None, true), (false, true, true));
        let turned_off = Config::default();
        assert_eq!(settle(&turned_off, None, true), (false, false, false));
        let now_on = Config {
            native_autostart: true,
            ..Config::default()
        };
        assert_eq!(settle(&now_on, None, true), (false, true, false));
        assert_eq!(settle(&now_on, Some(false), false), (false, false, false));
    }

    #[test]
    fn maps_autostart_result_using_requested_state() {
        assert_eq!(super::resolve_autostart_outcome(true, Ok(true)), Ok(true));
        assert_eq!(super::resolve_autostart_outcome(false, Ok(true)), Ok(false));
        assert!(super::resolve_autostart_outcome(true, Ok(false)).is_err());
        assert_eq!(
            super::resolve_autostart_outcome(false, Err("boom".into())),
            Err("boom".into())
        );
    }
}
