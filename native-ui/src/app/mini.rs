use crate::app::format::format_time;
use crate::app::{App, Message};
use crate::canvas::{TheaterBackdropCanvas, VisualizerCanvas, WaveformCanvas, visualizer_size};
use crate::icons::{self, Icon};
use crate::motion;
use crate::one_line::one_line;
use crate::theme;
use iced::widget::{button, canvas, column, container, row, slider, space, stack, text};
use iced::{Alignment, Color, Element, Fill};
use soundscape_core::native::Player;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MiniLayout {
    pub tall: bool,
    pub cover_size: f32,
    pub show_volume: bool,
    pub show_visualizer: bool,
}

pub(super) fn mini_layout(width: f32, height: f32, visualizer: bool) -> MiniLayout {
    let tall = height >= 280.0;
    let show_visualizer = visualizer && height >= 350.0;
    let reserved = if show_visualizer { 230.0 } else { 196.0 };
    if tall {
        MiniLayout {
            tall: true,
            cover_size: (width - 48.0).min(height - reserved).clamp(96.0, 220.0),
            show_volume: width >= 320.0,
            show_visualizer,
        }
    } else {
        MiniLayout {
            tall: false,
            cover_size: 58.0,
            show_volume: width >= 350.0,
            show_visualizer: false,
        }
    }
}

impl App {
    pub(super) fn view_mini(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();
        let fg = theme.palette().text;
        let bg = theme.palette().background;
        let layout = mini_layout(
            self.window.width,
            self.window.height,
            self.playback.visualizer.on,
        );

        let Some(snapshot) = &self.snapshot else {
            let empty = container(
                column![
                    text("Nothing is playing").size(15).color(fg),
                    button(text("Expand").size(12))
                        .style(theme::play_pill)
                        .padding([6, 14])
                        .on_press(Message::ToggleMiniMode),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .width(Fill)
            .height(Fill)
            .center_x(Fill)
            .center_y(Fill);

            return stack![
                canvas(TheaterBackdropCanvas { tint: accent })
                    .width(Fill)
                    .height(Fill),
                container(empty).width(Fill).height(Fill).padding([10, 12]),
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
            .map(|t| crate::covers::resolve_tint_for_theme(t, self.window.dark))
            .unwrap_or(accent);

        let is_local = snapshot.track.is_local();
        let time = snapshot.time.max(0.0);
        let duration = snapshot.duration.or(snapshot.track.duration);
        let progress = match duration {
            Some(total) if total > 0.0 => (time / total).clamp(0.0, 1.0) as f32,
            _ => 0.0,
        };

        let subtitle = match (self.playback_problem(), &snapshot.track.album) {
            (Some(problem), _) => problem.into(),
            (None, Some(album)) if !album.is_empty() => {
                format!("{} · {album}", snapshot.track.artist)
            }
            _ => snapshot.track.artist.clone(),
        };

        let love_button = motion::pop(
            button(icons::icon(
                if !is_local && self.extras.loved {
                    Icon::HeartFilled
                } else {
                    Icon::Heart
                },
                15.0,
                if is_local {
                    Color { a: 0.35, ..muted }
                } else if self.extras.loved {
                    accent
                } else {
                    muted
                },
            ))
            .style(theme::icon_button)
            .padding([5, 6])
            .on_press_maybe((!is_local).then_some(Message::ToggleLove)),
            self.extras.love_taps,
        );

        let expand_button = button(icons::icon(Icon::Expand, 15.0, muted))
            .style(theme::icon_button)
            .padding([5, 6])
            .on_press(Message::ToggleMiniMode);

        let cover_btn =
            button(self.cover_thumb(snapshot.track.cover.as_deref(), layout.cover_size))
                .style(theme::link_button)
                .padding(0)
                .on_press(Message::ToggleMiniMode);

        let seek_row = row![
            text(format_time(time)).size(11).color(muted),
            canvas(WaveformCanvas {
                song: Some(snapshot.track.track_id.clone()),
                peaks: self.extras.waveform_peaks.clone(),
                progress,
                duration,
                accent,
                enabled: self.config.waveform,
                loading: self.extras.waveform_loading,
            })
            .width(Fill)
            .height(26),
            text(duration.map(format_time).unwrap_or_else(|| "--:--".into()))
                .size(11)
                .color(muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let play_size = if layout.tall { 36.0 } else { 32.0 };
        let play_icon_size = if layout.tall { 16.0 } else { 14.0 };
        let play_btn = button(
            container(icons::icon(
                if snapshot.playing {
                    Icon::Pause
                } else {
                    Icon::Play
                },
                play_icon_size,
                bg,
            ))
            .center_x(Fill)
            .center_y(Fill),
        )
        .width(play_size)
        .height(play_size)
        .padding(0)
        .style(theme::circle_play)
        .on_press_maybe(self.player.as_ref().map(|_| Message::TogglePlayPause));

        let transport = row![
            button(icons::toggle_icon(
                Icon::Shuffle,
                15.0,
                snapshot.shuffle,
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding([4, 6])
            .on_press_maybe(self.player.as_ref().map(|_| Message::ToggleShuffle)),
            button(icons::icon(Icon::Previous, 16.0, fg))
                .style(theme::icon_button)
                .padding([5, 6])
                .on_press_maybe(self.player.as_ref().map(|_| Message::PreviousTrack)),
            play_btn,
            button(icons::icon(Icon::Next, 16.0, fg))
                .style(theme::icon_button)
                .padding([5, 6])
                .on_press_maybe(self.player.as_ref().map(|_| Message::NextTrack)),
            button(icons::toggle_icon(
                if snapshot.repeat == "one" {
                    Icon::RepeatOne
                } else {
                    Icon::Repeat
                },
                15.0,
                snapshot.repeat != "off",
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding([4, 6])
            .on_press_maybe(self.player.as_ref().map(|_| Message::CycleRepeat)),
        ]
        .spacing(4)
        .align_y(Alignment::Center);

        let shown_volume = if self.playback.muted {
            0.0
        } else {
            self.playback.volume
        };
        let mut mute_and_volume = row![
            button(icons::icon(
                icons::speaker_icon(self.playback.muted, self.playback.volume),
                15.0,
                muted,
            ))
            .style(theme::icon_button)
            .padding([4, 6])
            .on_press(Message::ToggleMute),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        if layout.show_volume {
            mute_and_volume = mute_and_volume.push(
                slider(0.0..=1.0, shown_volume, Message::VolumeChanged)
                    .step(0.02)
                    .width(56),
            );
        }

        let controls_row = row![
            space::horizontal().width(Fill),
            transport,
            space::horizontal().width(Fill),
            mute_and_volume,
        ]
        .align_y(Alignment::Center);

        let body: Element<'_, Message> = if layout.tall {
            let meta_col = column![
                one_line(snapshot.track.title.clone())
                    .size(16)
                    .font(theme::BOLD_FONT)
                    .color(fg)
                    .width(Fill),
                one_line(subtitle).size(12).color(muted).width(Fill),
            ]
            .spacing(2)
            .width(Fill);

            let meta_row = row![meta_col, love_button]
                .spacing(8)
                .align_y(Alignment::Center)
                .width(Fill);

            let mut card = column![
                row![space::horizontal().width(Fill), expand_button].align_y(Alignment::Center),
                container(cover_btn).width(Fill).center_x(Fill),
                meta_row,
            ]
            .spacing(8)
            .width(Fill)
            .height(Fill);

            if layout.show_visualizer {
                let (viz_w, viz_h) = visualizer_size(
                    self.playback.visualizer.bars,
                    self.playback.visualizer.style,
                    true,
                );
                card = card.push(
                    container(
                        canvas(VisualizerCanvas {
                            feed: self.player.as_ref().map(Player::spectrum_feed),
                            playing: snapshot.playing && !snapshot.loading,
                            style: self.playback.visualizer.style,
                            bounce: self.playback.visualizer.bounce,
                            bars: self.playback.visualizer.bars,
                            accent,
                            muted,
                            compact: true,
                        })
                        .width(viz_w)
                        .height(viz_h),
                    )
                    .width(Fill)
                    .center_x(Fill),
                );
            }

            card = card
                .push(space().height(Fill))
                .push(seek_row)
                .push(controls_row);
            card.into()
        } else {
            let meta_col = column![
                one_line(snapshot.track.title.clone())
                    .size(14)
                    .font(theme::BOLD_FONT)
                    .color(fg)
                    .width(Fill),
                one_line(subtitle).size(12).color(muted).width(Fill),
            ]
            .spacing(2)
            .width(Fill);

            let top_row = row![cover_btn, meta_col, love_button, expand_button]
                .spacing(10)
                .align_y(Alignment::Center)
                .width(Fill);

            column![top_row, seek_row, controls_row]
                .spacing(6)
                .width(Fill)
                .height(Fill)
                .into()
        };

        stack![
            canvas(TheaterBackdropCanvas { tint })
                .width(Fill)
                .height(Fill),
            container(body).width(Fill).height(Fill).padding([10, 12]),
        ]
        .width(Fill)
        .height(Fill)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_layout_switches_between_compact_and_tall_cards() {
        let compact = mini_layout(360.0, 178.0, true);
        assert!(!compact.tall);
        assert_eq!(compact.cover_size, 58.0);
        assert!(compact.show_volume);
        assert!(!compact.show_visualizer);

        let narrow_compact = mini_layout(300.0, 150.0, true);
        assert!(!narrow_compact.tall);
        assert!(!narrow_compact.show_volume);

        let tall = mini_layout(340.0, 380.0, true);
        assert!(tall.tall);
        assert!(tall.cover_size >= 96.0 && tall.cover_size <= 220.0);
        assert!(tall.show_volume);
        assert!(tall.show_visualizer);
        assert_eq!(tall.cover_size, 150.0);
        let without = mini_layout(340.0, 380.0, false);
        assert!(!without.show_visualizer);
        assert_eq!(without.cover_size, 184.0);

        let short_tall = mini_layout(310.0, 300.0, true);
        assert!(short_tall.tall);
        assert!(!short_tall.show_volume);
        assert!(!short_tall.show_visualizer);
    }
}
