use crate::app::format::{format_sleep_badge, format_time};
use crate::app::{App, Message, SLEEP_CHOICES, Screen, SleepChoice};
use crate::canvas::{TheaterBackdropCanvas, VisualizerCanvas, WaveformCanvas, visualizer_size};
use crate::icons::{self, Icon};
use crate::motion;
use crate::one_line::one_line;
use crate::theme;
use iced::widget::{button, canvas, column, container, pick_list, row, slider, space, stack, text};
use iced::{Alignment, Element, Fill, Length::FillPortion};
use soundscape_core::native::{Player, Snapshot};

impl App {
    pub(super) fn view_theater(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();

        let current_sleep =
            SleepChoice::from_snapshot(self.snapshot.as_ref().and_then(|s| s.sleep.as_ref()));
        let sleep_options: Vec<SleepChoice> = SLEEP_CHOICES.to_vec();

        let problem = self.playback_problem().unwrap_or_default();
        let mut top_bar = row![
            text(problem)
                .size(13)
                .color(theme.palette().danger)
                .width(Fill)
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        if let Some(sleep) = self.snapshot.as_ref().and_then(|s| s.sleep.as_ref()) {
            top_bar = top_bar.push(
                container(text(format_sleep_badge(sleep)).size(11))
                    .padding([4, 10])
                    .style(theme::pill),
            );
        }

        top_bar = top_bar
            .push(pick_list(
                sleep_options,
                Some(current_sleep),
                Message::SleepPicked,
            ))
            .push(
                button(icons::toggle_icon(
                    Icon::Lyrics,
                    18.0,
                    self.lyrics.theater_shown,
                    accent,
                    muted,
                ))
                .style(theme::icon_button)
                .padding([6, 8])
                .on_press(Message::ToggleTheaterLyrics),
            )
            .push(
                button(icons::icon(Icon::MiniPlayer, 18.0, muted))
                    .style(theme::icon_button)
                    .padding([6, 8])
                    .on_press(Message::ToggleMiniMode),
            )
            .push(
                button(icons::toggle_icon(
                    if self.window.fullscreen {
                        Icon::ExitFullscreen
                    } else {
                        Icon::Fullscreen
                    },
                    18.0,
                    self.window.fullscreen,
                    accent,
                    muted,
                ))
                .style(theme::icon_button)
                .padding([6, 8])
                .on_press(Message::ToggleFullscreen),
            )
            .push(
                button(icons::icon(Icon::Close, 18.0, theme.palette().text))
                    .style(theme::icon_button)
                    .padding([6, 8])
                    .on_press(Message::ToggleScreen(Screen::Theater)),
            );

        let Some(snapshot) = &self.snapshot else {
            let empty_body = column![
                top_bar,
                container(
                    column![
                        text("Nothing is playing right now.").size(18),
                        text("Pick a song, album, or playlist to start Theater mode.")
                            .size(13)
                            .color(muted),
                        button(text("Browse Library").size(13))
                            .style(theme::play_pill)
                            .padding([8, 18])
                            .on_press(Message::SwitchScreen(Screen::Library(
                                self.nav.current_node.clone(),
                            ))),
                    ]
                    .spacing(10)
                    .align_x(Alignment::Center),
                )
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .center_y(Fill),
            ]
            .spacing(14)
            .height(Fill);

            return stack![
                canvas(TheaterBackdropCanvas { tint: accent })
                    .width(Fill)
                    .height(Fill),
                container(empty_body)
                    .width(Fill)
                    .height(Fill)
                    .padding([16, 24]),
            ]
            .width(Fill)
            .height(Fill)
            .into();
        };

        let tint = snapshot
            .track
            .cover
            .as_deref()
            .and_then(|key| self.covers.tint(key))
            .map(|tint| crate::covers::resolve_tint_for_theme(tint, self.window.dark))
            .unwrap_or(accent);
        let time = snapshot.time.max(0.0);
        let duration = snapshot.duration.or(snapshot.track.duration);
        let wide = self.window.width >= 880.0;
        let stacked = self.lyrics.theater_shown && !wide;
        let cover_size = if stacked {
            104.0
        } else {
            (self.window.height * 0.4).clamp(190.0, 280.0)
        };

        let is_local = snapshot.track.is_local();
        let mut artist_album = row![
            button(one_line(snapshot.track.artist.clone()).size(14))
                .style(theme::link_button)
                .padding(0)
                .on_press(if is_local {
                    Message::LocalFilterChanged(snapshot.track.artist.clone())
                } else {
                    Message::OpenArtist {
                        name: snapshot.track.artist.clone(),
                        cover: snapshot.track.cover.clone(),
                    }
                }),
        ]
        .align_y(Alignment::Center);
        if let Some(album) = &snapshot.track.album
            && !album.is_empty()
        {
            artist_album = artist_album.push(text(" · ").size(14).color(muted)).push(
                button(one_line(album.clone()).size(14))
                    .style(theme::link_button)
                    .padding(0)
                    .on_press(if is_local {
                        Message::OpenLocalAlbum(snapshot.track.artist.clone(), album.clone())
                    } else {
                        Message::OpenAlbum {
                            artist: snapshot.track.artist.clone(),
                            title: album.clone(),
                            cover: snapshot.track.cover.clone(),
                        }
                    }),
            );
        }

        let meta_row = row![
            column![
                button(
                    text(&snapshot.track.title)
                        .size(22)
                        .font(theme::BOLD_FONT)
                        .color(theme.palette().text),
                )
                .style(theme::link_button)
                .padding(0)
                .on_press(Message::OpenSong(snapshot.track.clone())),
                artist_album,
            ]
            .push(snapshot.transcoding.as_ref().map(|transcoding| {
                text(format!("Transcoding {transcoding}"))
                    .size(12)
                    .color(muted)
            }))
            .spacing(4)
            .width(Fill),
            motion::pop(
                button(icons::icon(
                    if !is_local && self.extras.loved {
                        Icon::HeartFilled
                    } else {
                        Icon::Heart
                    },
                    20.0,
                    if is_local {
                        iced::Color { a: 0.35, ..muted }
                    } else if self.extras.loved {
                        accent
                    } else {
                        muted
                    },
                ))
                .style(theme::icon_button)
                .padding([6, 6])
                .on_press_maybe((!is_local).then_some(Message::ToggleLove)),
                self.extras.love_taps
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Start);

        let cover = self.cover_thumb(snapshot.track.cover.as_deref(), cover_size);
        let visualizer = self.playback.visualizer.on.then(|| {
            let (viz_w, viz_h) = visualizer_size(
                self.playback.visualizer.bars,
                self.playback.visualizer.style,
                stacked,
            );
            canvas(VisualizerCanvas {
                feed: self.player.as_ref().map(Player::spectrum_feed),
                playing: snapshot.playing && !snapshot.loading,
                style: self.playback.visualizer.style,
                bounce: self.playback.visualizer.bounce,
                bars: self.playback.visualizer.bars,
                accent,
                muted,
                compact: stacked,
            })
            .width(viz_w)
            .height(viz_h)
        });

        let left_panel = if stacked {
            let mut info = column![meta_row.width(Fill)].spacing(8);
            if let Some(visualizer) = visualizer {
                info = info.push(visualizer);
            }
            container(row![cover, info].spacing(16).align_y(Alignment::Center))
                .padding([12, 16])
                .width(Fill)
        } else {
            let mut meta = column![cover, meta_row.width(cover_size)]
                .spacing(14)
                .align_x(Alignment::Center);
            if let Some(visualizer) = visualizer {
                meta = meta.push(visualizer);
            }
            container(meta)
                .padding([12, 20])
                .width(if self.lyrics.theater_shown {
                    iced::Length::Fixed(340.0)
                } else {
                    Fill
                })
                .center_x(Fill)
                .center_y(Fill)
        };

        let stage: Element<'_, Message> = if self.lyrics.theater_shown {
            let lyrics_panel = container(self.view_lyrics(20.0, time))
                .padding([12, 16])
                .width(Fill)
                .height(Fill);

            let combined: Element<'_, Message> = if wide {
                row![left_panel, lyrics_panel]
                    .spacing(32)
                    .height(Fill)
                    .into()
            } else {
                column![left_panel, lyrics_panel]
                    .spacing(16)
                    .height(Fill)
                    .into()
            };
            container(container(combined).max_width(1152).height(Fill))
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .into()
        } else {
            container(container(left_panel).max_width(1152).height(Fill))
                .width(Fill)
                .height(Fill)
                .center_x(Fill)
                .into()
        };

        let dock =
            container(container(self.view_theater_dock(snapshot, time, duration)).max_width(768))
                .width(Fill)
                .center_x(Fill);

        let theater_body = column![top_bar, stage, dock]
            .spacing(14)
            .width(Fill)
            .height(Fill);

        stack![
            canvas(TheaterBackdropCanvas { tint })
                .width(Fill)
                .height(Fill),
            container(theater_body)
                .width(Fill)
                .height(Fill)
                .padding([16, 24]),
        ]
        .width(Fill)
        .height(Fill)
        .into()
    }

    pub(super) fn view_theater_dock(
        &self,
        snapshot: &Snapshot,
        time: f64,
        duration: Option<f64>,
    ) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();
        let fg = theme.palette().text;
        let bg = theme.palette().background;
        let other_devices = self
            .devices
            .list
            .iter()
            .filter(|d| d.id != self.devices.id)
            .count();

        let progress = match duration {
            Some(total) if total > 0.0 => (time / total).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        };
        let seek_row = row![
            text(format_time(time)).size(12).color(muted),
            canvas(WaveformCanvas {
                song: self.snapshot.as_ref().map(|s| s.track.track_id.clone()),
                peaks: self.extras.waveform_peaks.clone(),
                progress,
                duration,
                accent,
                enabled: self.config.waveform,
                loading: self.extras.waveform_loading,
            })
            .width(Fill)
            .height(36),
            text(duration.map(format_time).unwrap_or_else(|| "--:--".into()))
                .size(12)
                .color(muted),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let dock_actions = row![
            button(icons::toggle_icon(Icon::Queue, 18.0, false, accent, muted,))
                .style(theme::icon_button)
                .padding([6, 8])
                .on_press(Message::SwitchScreen(Screen::Queue)),
            button(icons::toggle_icon(
                Icon::Devices,
                18.0,
                other_devices > 0,
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding([6, 8])
            .on_press(Message::SwitchScreen(Screen::Devices)),
        ]
        .spacing(4)
        .width(FillPortion(1))
        .align_y(Alignment::Center);

        let play_pause_btn = button(
            container(icons::icon(
                if snapshot.playing {
                    Icon::Pause
                } else {
                    Icon::Play
                },
                18.0,
                bg,
            ))
            .center_x(Fill)
            .center_y(Fill),
        )
        .width(42)
        .height(42)
        .padding(0)
        .style(theme::circle_play)
        .on_press(Message::TogglePlayPause);

        let dock_controls = row![
            button(icons::toggle_icon(
                Icon::Shuffle,
                18.0,
                snapshot.shuffle,
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding([6, 8])
            .on_press(Message::ToggleShuffle),
            button(icons::icon(Icon::Previous, 19.0, fg))
                .style(theme::icon_button)
                .padding([6, 8])
                .on_press(Message::PreviousTrack),
            play_pause_btn,
            button(icons::icon(Icon::Next, 19.0, fg))
                .style(theme::icon_button)
                .padding([6, 8])
                .on_press(Message::NextTrack),
            button(icons::toggle_icon(
                if snapshot.repeat == "one" {
                    Icon::RepeatOne
                } else {
                    Icon::Repeat
                },
                18.0,
                snapshot.repeat != "off",
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding([6, 8])
            .on_press(Message::CycleRepeat),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let shown_volume = if self.playback.muted {
            0.0
        } else {
            self.playback.volume
        };
        let dock_volume = row![
            space::horizontal().width(Fill),
            button(icons::icon(
                icons::speaker_icon(self.playback.muted, self.playback.volume),
                18.0,
                muted,
            ))
            .style(theme::icon_button)
            .padding([6, 8])
            .on_press(Message::ToggleMute),
            slider(0.0..=1.0, shown_volume, Message::VolumeChanged)
                .step(0.02)
                .width(104),
        ]
        .spacing(6)
        .width(FillPortion(1))
        .align_y(Alignment::Center);

        let bar = row![dock_actions, dock_controls, dock_volume]
            .spacing(12)
            .align_y(Alignment::Center);

        column![seek_row, bar].spacing(10).width(Fill).into()
    }
}
