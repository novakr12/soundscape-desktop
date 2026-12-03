use crate::api::RadioSeed;
use crate::app::format::{format_sleep_badge, format_time};
use crate::app::{App, Message, Screen};
use crate::canvas::{VisualizerCanvas, WaveformCanvas};
use crate::icons::{self, Icon};
use crate::one_line::one_line;
use crate::theme;
use iced::widget::{button, canvas, column, container, image, row, slider, space, text};
use iced::{Alignment, Color, ContentFit, Element, Fill, Length::FillPortion};
use soundscape_core::native::Player;

impl App {
    pub(super) fn view_player_bar(&self) -> Element<'_, Message> {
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

        let (title, artist, cover, time, duration, playing, shuffle, repeat) =
            if let Some(s) = &self.snapshot {
                (
                    s.track.title.as_str(),
                    s.track.artist.as_str(),
                    s.track.cover.as_deref(),
                    s.time.max(0.0),
                    s.duration.or(s.track.duration),
                    s.playing,
                    s.shuffle,
                    s.repeat.as_str(),
                )
            } else {
                (
                    "Nothing playing",
                    "Pick a song to start",
                    None,
                    0.0,
                    None,
                    false,
                    false,
                    "off",
                )
            };

        let mut left = row![
            button(self.cover_thumb(cover, 48.0))
                .style(theme::ghost_button)
                .padding(0)
                .on_press(Message::SwitchScreen(Screen::Theater)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if self.playback.visualizer.on {
            left = left.push(
                canvas(VisualizerCanvas {
                    feed: self.player.as_ref().map(Player::spectrum_feed),
                    playing,
                    style: self.playback.visualizer.style,
                    accent,
                    compact: true,
                })
                .width(48)
                .height(22),
            );
        }

        if let Some(s) = &self.snapshot {
            let queue_pos =
                (self.queue_position < self.queue_tracks.len()).then_some(self.queue_position);
            let position = queue_pos
                .filter(|_| self.queue_tracks.len() > 1)
                .map(|pos| format!(" · {} of {}", pos + 1, self.queue_tracks.len()))
                .unwrap_or_default();
            let mut subtitle_row = row![
                button(one_line(s.track.artist.clone()).size(12))
                    .style(theme::link_button)
                    .padding(0)
                    .on_press(Message::OpenArtist {
                        name: s.track.artist.clone(),
                        cover: s.track.cover.clone(),
                    }),
            ]
            .align_y(Alignment::Center);
            if let Some(album_name) = s.track.album.as_deref()
                && !album_name.is_empty()
            {
                subtitle_row = subtitle_row
                    .push(
                        text(" · ")
                            .size(12)
                            .color(muted)
                            .wrapping(iced::widget::text::Wrapping::None),
                    )
                    .push(
                        button(one_line(album_name.to_string()).size(12))
                            .style(theme::link_button)
                            .padding(0)
                            .on_press(Message::OpenAlbum {
                                artist: s.track.artist.clone(),
                                title: album_name.to_string(),
                                cover: s.track.cover.clone(),
                            }),
                    );
            }
            if !position.is_empty() {
                subtitle_row = subtitle_row.push(
                    text(position)
                        .size(11)
                        .color(muted)
                        .wrapping(iced::widget::text::Wrapping::None),
                );
            }

            left = left
                .push(
                    column![
                        button(
                            one_line(title.to_string())
                                .size(13)
                                .font(theme::BOLD_FONT)
                                .color(fg),
                        )
                        .style(theme::link_button)
                        .padding(0)
                        .on_press(Message::OpenSong(s.track.clone())),
                        subtitle_row,
                    ]
                    .spacing(2)
                    .width(Fill),
                )
                .push(
                    button(icons::icon(
                        if self.extras.loved {
                            Icon::HeartFilled
                        } else {
                            Icon::Heart
                        },
                        16.0,
                        if self.extras.loved { accent } else { muted },
                    ))
                    .style(theme::icon_button)
                    .padding([6, 6])
                    .on_press(Message::ToggleLove),
                );
        } else {
            left = left
                .push(
                    column![
                        one_line(title.to_string()).size(13).font(theme::BOLD_FONT),
                        one_line(artist.to_string()).size(12).color(muted),
                    ]
                    .spacing(2)
                    .width(Fill),
                )
                .push(
                    button(icons::icon(Icon::Heart, 16.0, Color { a: 0.35, ..muted }))
                        .style(theme::icon_button)
                        .padding([6, 6]),
                );
        }
        let left = left.width(FillPortion(3));

        let nav_fg = if self.player.is_some() { fg } else { muted };
        let play_pause_btn = button(
            container(icons::icon(
                if playing { Icon::Pause } else { Icon::Play },
                16.0,
                bg,
            ))
            .center_x(Fill)
            .center_y(Fill),
        )
        .width(38)
        .height(38)
        .padding(0)
        .style(theme::circle_play)
        .on_press_maybe(self.player.as_ref().map(|_| Message::TogglePlayPause));

        let transport_buttons = row![
            button(icons::toggle_icon(
                Icon::Shuffle,
                17.0,
                shuffle,
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding([5, 7])
            .on_press_maybe(self.player.as_ref().map(|_| Message::ToggleShuffle)),
            button(icons::icon(Icon::Previous, 17.0, nav_fg))
                .style(theme::icon_button)
                .padding([6, 8])
                .on_press_maybe(self.player.as_ref().map(|_| Message::PreviousTrack)),
            play_pause_btn,
            button(icons::icon(Icon::Next, 17.0, nav_fg))
                .style(theme::icon_button)
                .padding([6, 8])
                .on_press_maybe(self.player.as_ref().map(|_| Message::NextTrack)),
            button(icons::toggle_icon(
                if repeat == "one" {
                    Icon::RepeatOne
                } else {
                    Icon::Repeat
                },
                17.0,
                repeat != "off",
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding([5, 7])
            .on_press_maybe(self.player.as_ref().map(|_| Message::CycleRepeat)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let progress = match duration {
            Some(total) if total > 0.0 => (time / total).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        };
        let seek_row = row![
            text(format_time(time)).size(11).color(muted),
            canvas(WaveformCanvas {
                peaks: self.extras.waveform_peaks.clone(),
                progress,
                duration,
                accent,
            })
            .width(Fill)
            .height(22),
            text(duration.map(format_time).unwrap_or_else(|| "--:--".into()))
                .size(11)
                .color(muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let center = column![transport_buttons, seek_row]
            .spacing(4)
            .width(FillPortion(4))
            .align_x(Alignment::Center);

        let mut right = row![space::horizontal().width(Fill)]
            .spacing(4)
            .align_y(Alignment::Center);
        let shown_volume = if self.playback.muted {
            0.0
        } else {
            self.playback.volume
        };
        let queue_target = if self.nav.screen == Screen::Queue {
            Screen::Library(self.nav.current_node.clone())
        } else {
            Screen::Queue
        };
        let theater_target = if self.nav.screen == Screen::Theater {
            Screen::Library(self.nav.current_node.clone())
        } else {
            Screen::Theater
        };
        let devices_target = if self.nav.screen == Screen::Devices {
            Screen::Library(self.nav.current_node.clone())
        } else {
            Screen::Devices
        };

        let radio_on = self.radio.active.is_some();
        let radio_msg = if radio_on {
            Some(Message::StopRadio)
        } else if self.radio.starting {
            None
        } else {
            self.snapshot.as_ref().map(|s| {
                Message::StartRadio(RadioSeed::Track {
                    track_id: s.track.track_id.clone(),
                    artist: s.track.artist.clone(),
                    title: Some(s.track.title.clone()),
                })
            })
        };

        right = right
            .push(
                button(icons::toggle_icon(
                    Icon::Radio,
                    17.0,
                    radio_on,
                    accent,
                    muted,
                ))
                .style(theme::icon_button)
                .padding([5, 7])
                .on_press_maybe(radio_msg),
            )
            .push(
                button(icons::toggle_icon(
                    Icon::Queue,
                    17.0,
                    self.nav.screen == Screen::Queue,
                    accent,
                    muted,
                ))
                .style(theme::icon_button)
                .padding([5, 7])
                .on_press(Message::SwitchScreen(queue_target)),
            )
            .push(
                button(icons::toggle_icon(
                    Icon::Lyrics,
                    17.0,
                    self.lyrics_on_screen(),
                    accent,
                    muted,
                ))
                .style(theme::icon_button)
                .padding([5, 7])
                .on_press(if self.nav.screen == Screen::Theater {
                    Message::ToggleTheaterLyrics
                } else {
                    Message::ToggleLyricsPanel
                }),
            )
            .push(
                button(icons::toggle_icon(
                    Icon::Expand,
                    17.0,
                    self.nav.screen == Screen::Theater,
                    accent,
                    muted,
                ))
                .style(theme::icon_button)
                .padding([5, 7])
                .on_press(Message::SwitchScreen(theater_target)),
            )
            .push(
                button(icons::toggle_icon(
                    Icon::Devices,
                    17.0,
                    self.nav.screen == Screen::Devices || other_devices > 0,
                    accent,
                    muted,
                ))
                .style(theme::icon_button)
                .padding([5, 7])
                .on_press(Message::SwitchScreen(devices_target)),
            );

        if let Some(sleep) = self.snapshot.as_ref().and_then(|s| s.sleep.as_ref()) {
            right = right.push(
                container(text(format_sleep_badge(sleep)).size(11))
                    .padding([3, 8])
                    .style(theme::pill),
            );
        }

        right = right
            .push(
                button(icons::icon(
                    icons::speaker_icon(self.playback.muted, self.playback.volume),
                    17.0,
                    muted,
                ))
                .style(theme::icon_button)
                .padding([6, 7])
                .on_press(Message::ToggleMute),
            )
            .push(
                slider(0.0..=1.0, shown_volume, Message::VolumeChanged)
                    .step(0.02)
                    .width(92),
            )
            .width(FillPortion(3));

        container(
            row![left, center, right]
                .spacing(16)
                .align_y(Alignment::Center),
        )
        .width(Fill)
        .padding([10, 16])
        .style(theme::player_bar)
        .into()
    }

    pub(super) fn cover_thumb(&self, cover: Option<&str>, size: f32) -> Element<'_, Message> {
        if let Some(key) = cover
            && let Some(handle) = self.covers.peek(key).cloned()
        {
            return image(handle)
                .width(size)
                .height(size)
                .content_fit(ContentFit::Cover)
                .into();
        }
        container(text("♪").size((size * 0.4).round()))
            .width(size)
            .height(size)
            .center_x(size)
            .center_y(size)
            .style(theme::placeholder_art)
            .into()
    }
}
