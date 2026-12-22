use crate::api::RadioSeed;
use crate::app::format::{format_sleep_badge, format_time};
use crate::app::{App, Message, Screen};
use crate::canvas::{VisualizerCanvas, WaveformCanvas, visualizer_size};
use crate::icons::{self, Icon};
use crate::motion;
use crate::one_line::one_line;
use crate::theme;
use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell};
use iced::mouse;
use iced::overlay;
use iced::widget::{Row, button, canvas, column, container, image, row, slider, space, text};
use iced::{
    Alignment, Color, ContentFit, Element, Event, Fill, Length, Length::FillPortion, Point,
    Rectangle, Size, Vector,
};
use soundscape_core::native::Player;

const SIDEBAR_WIDTH: f32 = 209.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BarLayout {
    stacked_right: bool,
    right_fill: bool,
    show_visualizer: bool,
    slider_width: u32,
    section_spacing: u32,
    transport_spacing: u32,
    left_portion: u16,
    center_portion: u16,
}

impl BarLayout {
    fn for_window(window_width: f32, has_sleep: bool) -> Self {
        let bar_width = (window_width - SIDEBAR_WIDTH).max(0.0);
        let wide_threshold = if has_sleep { 1420.0 } else { 1100.0 };
        let single_row_threshold = if has_sleep { 1010.0 } else { 910.0 };

        if bar_width >= wide_threshold {
            Self {
                stacked_right: false,
                right_fill: true,
                show_visualizer: true,
                slider_width: 92,
                section_spacing: 16,
                transport_spacing: 10,
                left_portion: 3,
                center_portion: 4,
            }
        } else if bar_width >= single_row_threshold {
            Self {
                stacked_right: false,
                right_fill: false,
                show_visualizer: true,
                slider_width: 92,
                section_spacing: 16,
                transport_spacing: 10,
                left_portion: 3,
                center_portion: 4,
            }
        } else if bar_width < 640.0 {
            Self {
                stacked_right: true,
                right_fill: false,
                show_visualizer: false,
                slider_width: 80,
                section_spacing: 10,
                transport_spacing: 6,
                left_portion: 2,
                center_portion: 3,
            }
        } else {
            Self {
                stacked_right: true,
                right_fill: false,
                show_visualizer: true,
                slider_width: 92,
                section_spacing: 14,
                transport_spacing: 10,
                left_portion: 3,
                center_portion: 4,
            }
        }
    }
}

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

        let sleep = self.snapshot.as_ref().and_then(|s| s.sleep.as_ref());
        let layout = BarLayout::for_window(self.window.width, sleep.is_some());

        let mut left = row![
            button(self.cover_thumb(cover, 56.0))
                .style(theme::ghost_button)
                .padding(0)
                .on_press(Message::SwitchScreen(Screen::Theater)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if self.snapshot.is_some() && self.playback.visualizer.on && layout.show_visualizer {
            let (viz_w, viz_h) = visualizer_size(
                self.playback.visualizer.bars,
                self.playback.visualizer.style,
                true,
            );
            left = left.push(
                canvas(VisualizerCanvas {
                    feed: self.player.as_ref().map(Player::spectrum_feed),
                    playing: self
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| s.playing && !s.loading),
                    style: self.playback.visualizer.style,
                    bounce: self.playback.visualizer.bounce,
                    bars: self.playback.visualizer.bars,
                    accent,
                    muted,
                    compact: true,
                })
                .width(viz_w)
                .height(viz_h),
            );
        }

        if let Some(s) = &self.snapshot {
            let is_local = s.track.is_local();
            let queue_pos =
                (self.queue_position < self.queue_tracks.len()).then_some(self.queue_position);
            let position = queue_pos
                .filter(|_| self.queue_tracks.len() > 1)
                .map(|pos| format!(" · {} of {}", pos + 1, self.queue_tracks.len()))
                .unwrap_or_default();
            let mut artist_album = row![
                button(one_line(s.track.artist.clone()).size(13))
                    .style(theme::link_button)
                    .padding(0)
                    .on_press(if is_local {
                        Message::LocalFilterChanged(s.track.artist.clone())
                    } else {
                        Message::OpenArtist {
                            name: s.track.artist.clone(),
                            cover: s.track.cover.clone(),
                        }
                    }),
            ]
            .align_y(Alignment::Center);
            if let Some(album_name) = s.track.album.as_deref()
                && !album_name.is_empty()
            {
                artist_album = artist_album
                    .push(
                        text(" · ")
                            .size(13)
                            .color(muted)
                            .wrapping(iced::widget::text::Wrapping::None),
                    )
                    .push(
                        button(one_line(album_name.to_string()).size(13))
                            .style(theme::link_button)
                            .padding(0)
                            .on_press(if is_local {
                                Message::OpenLocalAlbum(
                                    s.track.artist.clone(),
                                    album_name.to_string(),
                                )
                            } else {
                                Message::OpenAlbum {
                                    artist: s.track.artist.clone(),
                                    title: album_name.to_string(),
                                    cover: s.track.cover.clone(),
                                }
                            }),
                    );
            }
            let subtitle: Element<'_, Message> = if position.is_empty() {
                artist_album.into()
            } else {
                hug_trailing_shrink(
                    artist_album,
                    text(position)
                        .size(12)
                        .color(muted)
                        .wrapping(iced::widget::text::Wrapping::None),
                    0.0,
                )
            };

            let meta = column![
                button(
                    one_line(title.to_string())
                        .size(15)
                        .font(theme::BOLD_FONT)
                        .color(fg),
                )
                .style(theme::link_button)
                .padding(0)
                .on_press(Message::OpenSong(s.track.clone())),
                subtitle,
            ]
            .spacing(3);
            let heart = button(icons::icon(
                if !is_local && self.extras.loved {
                    Icon::HeartFilled
                } else {
                    Icon::Heart
                },
                16.0,
                if is_local {
                    Color { a: 0.35, ..muted }
                } else if self.extras.loved {
                    accent
                } else {
                    muted
                },
            ))
            .style(theme::icon_button)
            .padding([6, 6])
            .on_press_maybe((!is_local).then_some(Message::ToggleLove));
            left = left.push(hug_trailing(
                meta,
                motion::pop(heart, self.extras.love_taps),
                8.0,
            ));
        } else {
            let meta = column![
                one_line(title.to_string()).size(15).font(theme::BOLD_FONT),
                one_line(artist.to_string()).size(13).color(muted),
            ]
            .spacing(3);
            let heart = button(icons::icon(Icon::Heart, 16.0, Color { a: 0.35, ..muted }))
                .style(theme::icon_button)
                .padding([6, 6]);
            left = left.push(hug_trailing(meta, heart, 8.0));
        }
        let left = left.width(FillPortion(layout.left_portion));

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
        .spacing(layout.transport_spacing)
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
                enabled: self.config.waveform,
                loading: self.extras.waveform_loading,
            })
            .width(Fill)
            .height(24),
            text(duration.map(format_time).unwrap_or_else(|| "--:--".into()))
                .size(11)
                .color(muted),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        let center = column![transport_buttons, seek_row]
            .spacing(4)
            .width(FillPortion(layout.center_portion))
            .align_x(Alignment::Center);

        let shown_volume = if self.playback.muted {
            0.0
        } else {
            self.playback.volume
        };

        let radio_on = self.radio.active.is_some();
        let radio_msg = if radio_on {
            Some(Message::StopRadio)
        } else if self.radio.starting {
            None
        } else {
            self.snapshot
                .as_ref()
                .filter(|s| !s.track.is_local())
                .map(|s| {
                    Message::StartRadio(RadioSeed::Track {
                        track_id: s.track.track_id.clone(),
                        artist: s.track.artist.clone(),
                        title: Some(s.track.title.clone()),
                    })
                })
        };

        let action_padding = if layout.stacked_right { [4, 6] } else { [5, 7] };
        let action_buttons = vec![
            button(icons::toggle_icon(
                Icon::Radio,
                17.0,
                radio_on,
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding(action_padding)
            .on_press_maybe(radio_msg)
            .into(),
            button(icons::toggle_icon(
                Icon::Queue,
                17.0,
                self.nav.screen == Screen::Queue,
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding(action_padding)
            .on_press(Message::ToggleScreen(Screen::Queue))
            .into(),
            button(icons::toggle_icon(
                Icon::Lyrics,
                17.0,
                self.lyrics_on_screen(),
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding(action_padding)
            .on_press(if self.nav.screen == Screen::Theater {
                Message::ToggleTheaterLyrics
            } else {
                Message::ToggleLyricsPanel
            })
            .into(),
            button(icons::toggle_icon(
                Icon::Expand,
                17.0,
                self.nav.screen == Screen::Theater,
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding(action_padding)
            .on_press(Message::ToggleScreen(Screen::Theater))
            .into(),
            button(icons::toggle_icon(
                Icon::MiniPlayer,
                17.0,
                self.window.mini,
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding(action_padding)
            .on_press(Message::ToggleMiniMode)
            .into(),
            button(icons::toggle_icon(
                Icon::Devices,
                17.0,
                self.nav.screen == Screen::Devices || other_devices > 0,
                accent,
                muted,
            ))
            .style(theme::icon_button)
            .padding(action_padding)
            .on_press(Message::ToggleScreen(Screen::Devices))
            .into(),
        ];

        let speaker_padding = if layout.stacked_right { [4, 6] } else { [6, 7] };
        let mut volume_items: Vec<Element<'_, Message>> = Vec::new();
        if let Some(sleep) = sleep {
            volume_items.push(
                container(text(format_sleep_badge(sleep)).size(11))
                    .padding([3, 8])
                    .style(theme::pill)
                    .into(),
            );
        }
        volume_items.push(
            button(icons::icon(
                icons::speaker_icon(self.playback.muted, self.playback.volume),
                17.0,
                muted,
            ))
            .style(theme::icon_button)
            .padding(speaker_padding)
            .on_press(Message::ToggleMute)
            .into(),
        );
        volume_items.push(
            slider(0.0..=1.0, shown_volume, Message::VolumeChanged)
                .step(0.02)
                .width(layout.slider_width)
                .into(),
        );

        let right: Element<'_, Message> = if layout.stacked_right {
            let actions_row = Row::with_children(action_buttons)
                .spacing(2)
                .align_y(Alignment::Center);
            let volume_row = Row::with_children(volume_items)
                .spacing(4)
                .align_y(Alignment::Center);
            column![actions_row, volume_row]
                .spacing(4)
                .align_x(Alignment::End)
                .into()
        } else {
            let mut row_items = Vec::new();
            row_items.push(space::horizontal().width(Fill).into());
            row_items.extend(action_buttons);
            row_items.extend(volume_items);
            let single = Row::with_children(row_items)
                .spacing(4)
                .align_y(Alignment::Center);
            if layout.right_fill {
                single.width(FillPortion(3)).into()
            } else {
                single.into()
            }
        };

        container(
            row![left, center, right]
                .spacing(layout.section_spacing)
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
            return container(
                image(handle)
                    .width(size)
                    .height(size)
                    .content_fit(ContentFit::Cover),
            )
            .width(size)
            .height(size)
            .clip(true)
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

struct HugTrailing<'a, Message, Theme, Renderer> {
    children: [Element<'a, Message, Theme, Renderer>; 2],
    spacing: f32,
    width: Length,
}

fn hug_trailing<'a, Message: 'a>(
    leading: impl Into<Element<'a, Message>>,
    trailing: impl Into<Element<'a, Message>>,
    spacing: f32,
) -> Element<'a, Message> {
    Element::new(HugTrailing {
        children: [leading.into(), trailing.into()],
        spacing,
        width: Length::Fill,
    })
}

fn hug_trailing_shrink<'a, Message: 'a>(
    leading: impl Into<Element<'a, Message>>,
    trailing: impl Into<Element<'a, Message>>,
    spacing: f32,
) -> Element<'a, Message> {
    Element::new(HugTrailing {
        children: [leading.into(), trailing.into()],
        spacing,
        width: Length::Shrink,
    })
}

fn leading_max_width(max_w: f32, trailing_w: f32, spacing: f32) -> f32 {
    (max_w - trailing_w - spacing).max(0.0)
}

fn hug_layout(max_w: f32, leading: Size, trailing: Size, spacing: f32) -> (Point, Point, Size) {
    let height = leading.height.max(trailing.height);
    let leading_pos = Point::new(0.0, ((height - leading.height) / 2.0).max(0.0));
    let trailing_x = (leading.width + spacing).min((max_w - trailing.width).max(0.0));
    let trailing_pos = Point::new(trailing_x, ((height - trailing.height) / 2.0).max(0.0));
    let natural = Size::new(trailing_x + trailing.width, height);
    (leading_pos, trailing_pos, natural)
}

fn leading_clip(bounds: Rectangle, trailing_x: f32, viewport: &Rectangle) -> Option<Rectangle> {
    let limit = Rectangle {
        x: bounds.x,
        y: bounds.y,
        width: (trailing_x - bounds.x).max(0.0),
        height: bounds.height,
    };
    viewport.intersection(&limit)
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for HugTrailing<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max = limits.max();
        let trailing_limits = layout::Limits::new(Size::ZERO, max);
        let mut trailing_node = self.children[1].as_widget_mut().layout(
            &mut tree.children[1],
            renderer,
            &trailing_limits,
        );

        let lead_max = leading_max_width(max.width, trailing_node.size().width, self.spacing);
        let leading_limits = layout::Limits::new(Size::ZERO, Size::new(lead_max, max.height));
        let mut leading_node = self.children[0].as_widget_mut().layout(
            &mut tree.children[0],
            renderer,
            &leading_limits,
        );

        let (leading_pos, trailing_pos, natural) = hug_layout(
            max.width,
            leading_node.size(),
            trailing_node.size(),
            self.spacing,
        );
        leading_node.move_to_mut(leading_pos);
        trailing_node.move_to_mut(trailing_pos);

        layout::Node::with_children(
            limits.resolve(self.width, Length::Shrink, natural),
            vec![leading_node, trailing_node],
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((child, child_tree), child_layout) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child
                .as_widget_mut()
                .operate(child_tree, child_layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let mut layouts = layout.children();
        let (Some(l0), Some(l1)) = (layouts.next(), layouts.next()) else {
            return;
        };
        let trailing_x = l1.bounds().x;
        let lead_cursor = if cursor.position().is_some_and(|p| p.x < trailing_x) {
            cursor
        } else {
            mouse::Cursor::Unavailable
        };
        let lead_viewport = leading_clip(bounds, trailing_x, viewport).unwrap_or(Rectangle {
            width: 0.0,
            height: 0.0,
            ..bounds
        });
        let [leading, trailing] = &mut self.children;
        let [t0, t1] = tree.children.as_mut_slice() else {
            return;
        };
        leading.as_widget_mut().update(
            t0,
            event,
            l0,
            lead_cursor,
            renderer,
            clipboard,
            shell,
            &lead_viewport,
        );
        trailing
            .as_widget_mut()
            .update(t1, event, l1, cursor, renderer, clipboard, shell, viewport);
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let mut layouts = layout.children();
        let (Some(l0), Some(l1)) = (layouts.next(), layouts.next()) else {
            return;
        };
        if let Some(clip) = leading_clip(bounds, l1.bounds().x, viewport) {
            let lead_cursor = if cursor.position().is_some_and(|p| p.x < l1.bounds().x) {
                cursor
            } else {
                mouse::Cursor::Unavailable
            };
            self.children[0].as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                l0,
                lead_cursor,
                &clip,
            );
        }
        self.children[1].as_widget().draw(
            &tree.children[1],
            renderer,
            theme,
            style,
            l1,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        let mut layouts = layout.children();
        let (Some(l0), Some(l1)) = (layouts.next(), layouts.next()) else {
            return mouse::Interaction::None;
        };
        let trailing = self.children[1].as_widget().mouse_interaction(
            &tree.children[1],
            l1,
            cursor,
            viewport,
            renderer,
        );
        if trailing != mouse::Interaction::None {
            return trailing;
        }
        if let Some(clip) = leading_clip(bounds, l1.bounds().x, viewport)
            && cursor.position().is_some_and(|p| p.x < l1.bounds().x)
        {
            return self.children[0].as_widget().mouse_interaction(
                &tree.children[0],
                l0,
                cursor,
                &clip,
                renderer,
            );
        }
        mouse::Interaction::None
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let [leading, trailing] = &mut self.children;
        let [t0, t1] = tree.children.as_mut_slice() else {
            return None;
        };
        let mut layouts = layout.children();
        let l0 = layouts.next()?;
        let l1 = layouts.next()?;
        leading
            .as_widget_mut()
            .overlay(t0, l0, renderer, viewport, translation)
            .or_else(move || {
                trailing
                    .as_widget_mut()
                    .overlay(t1, l1, renderer, viewport, translation)
            })
    }
}

impl<'a, Message, Theme, Renderer> From<HugTrailing<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn from(widget: HugTrailing<'a, Message, Theme, Renderer>) -> Self {
        Element::new(widget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heart_hugs_short_metadata_with_trailing_space_left_empty() {
        let max_w = 300.0;
        let trailing = Size::new(28.0, 28.0);
        let spacing = 8.0;
        assert_eq!(leading_max_width(max_w, trailing.width, spacing), 264.0);

        let leading = Size::new(140.0, 34.0);
        let (lead_pos, trail_pos, natural) = hug_layout(max_w, leading, trailing, spacing);
        assert_eq!(lead_pos, Point::new(0.0, 0.0));
        assert_eq!(trail_pos, Point::new(148.0, 3.0));
        assert_eq!(natural, Size::new(176.0, 34.0));
    }

    #[test]
    fn heart_stays_inside_right_edge_when_metadata_fills_or_overflows() {
        let max_w = 240.0;
        let trailing = Size::new(28.0, 28.0);
        let spacing = 8.0;
        let lead_max = leading_max_width(max_w, trailing.width, spacing);
        assert_eq!(lead_max, 204.0);

        let (_, trail_pos, natural) =
            hug_layout(max_w, Size::new(lead_max, 34.0), trailing, spacing);
        assert_eq!(trail_pos.x, max_w - trailing.width);
        assert_eq!(natural.width, max_w);

        let (_, clamped_pos, clamped_natural) =
            hug_layout(max_w, Size::new(320.0, 34.0), trailing, spacing);
        assert_eq!(clamped_pos.x, max_w - trailing.width);
        assert_eq!(clamped_natural.width, max_w);
    }

    #[test]
    fn clamps_cleanly_when_bar_is_narrower_than_heart() {
        let max_w = 20.0;
        let trailing = Size::new(28.0, 28.0);
        assert_eq!(leading_max_width(max_w, trailing.width, 8.0), 0.0);

        let (lead_pos, trail_pos, _) = hug_layout(max_w, Size::new(0.0, 20.0), trailing, 8.0);
        assert_eq!(lead_pos, Point::new(0.0, 4.0));
        assert_eq!(trail_pos, Point::new(0.0, 0.0));
    }

    #[test]
    fn bar_layout_adapts_across_window_widths() {
        let min_win = BarLayout::for_window(760.0, false);
        assert!(min_win.stacked_right);
        assert!(!min_win.right_fill);
        assert!(!min_win.show_visualizer);
        assert_eq!(min_win.slider_width, 80);

        let half = BarLayout::for_window(960.0, false);
        assert!(half.stacked_right);
        assert!(!half.right_fill);
        assert!(half.show_visualizer);
        assert_eq!(half.slider_width, 92);

        let default_win = BarLayout::for_window(1100.0, false);
        assert!(default_win.stacked_right);
        assert!(!default_win.right_fill);
        assert!(default_win.show_visualizer);

        let medium = BarLayout::for_window(1200.0, false);
        assert!(!medium.stacked_right);
        assert!(!medium.right_fill);
        assert_eq!(medium.slider_width, 92);

        let wide = BarLayout::for_window(1440.0, false);
        assert!(!wide.stacked_right);
        assert!(wide.right_fill);
        assert!(wide.show_visualizer);

        let medium_sleep = BarLayout::for_window(1200.0, true);
        assert!(medium_sleep.stacked_right);
        assert!(!medium_sleep.right_fill);

        let wide_sleep = BarLayout::for_window(1440.0, true);
        assert!(!wide_sleep.stacked_right);
        assert!(!wide_sleep.right_fill);

        let ultrawide_sleep = BarLayout::for_window(1920.0, true);
        assert!(!ultrawide_sleep.stacked_right);
        assert!(ultrawide_sleep.right_fill);
    }
}
