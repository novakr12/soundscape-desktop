use crate::app::format::{format_today_card, screen_title, scrobble_waiting_label};
use crate::app::{App, Message, NATIVE_VERSION, Screen};
use crate::icons::{self, Icon};
use crate::one_line::one_line;
use crate::theme;
use iced::widget::{Column, Row, button, column, container, image, row, space, text, text_input};
use iced::{Alignment, Color, ContentFit, Element, Fill, Task};
use soundscape_core::friends::{self, Friend};
use soundscape_core::native::Track;
use soundscape_core::today;
use std::sync::Arc;

impl App {
    pub(super) fn on_social_poll_tick(&mut self) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        let today_server = server_url.clone();
        let today_token = tok.clone();
        Task::batch([
            Task::perform(
                async move { today::fetch(&today_server, &today_token).await.ok() },
                Message::TodayLoaded,
            ),
            Task::perform(
                async move { friends::fetch(&server_url, &tok).await.unwrap_or_default() },
                Message::FriendsLoaded,
            ),
        ])
    }

    pub(super) fn on_play_friend(&mut self, friend: Friend) -> Task<Message> {
        if let Some(track_id) = friend.track_id {
            let track = Track {
                track_id,
                song_id: None,
                title: friend.title,
                artist: friend.artist,
                album: None,
                album_id: None,
                cover: None,
                gain: None,
                duration: None,
                local_path: None,
            };
            return self.update(Message::PlayTracks(Arc::from([track]), 0));
        }
        Task::none()
    }

    pub(super) fn view_setup(&self) -> Element<'_, Message> {
        let mut form = column![
            text("Soundscape").size(30),
            text("Connect to your Soundscape server with an API token from the Connect page.")
                .size(14)
                .color(theme::muted_color(&self.theme())),
            text("Server address").size(13),
            text_input("https://soundscape.example", &self.setup.server)
                .on_input(Message::SetupServerChanged)
                .on_submit(Message::ConnectSubmitted)
                .style(theme::search_input)
                .padding(10),
            text("API token").size(13),
            text_input("Paste token", &self.setup.token)
                .secure(true)
                .on_input(Message::SetupTokenChanged)
                .on_submit(Message::ConnectSubmitted)
                .style(theme::search_input)
                .padding(10),
        ]
        .spacing(10)
        .width(420);

        if let Some(note) = &self.setup.keyring_note {
            form = form.push(
                row![
                    text(note).size(13).width(Fill),
                    button(text("Retry").size(13))
                        .style(theme::ghost_button)
                        .on_press(Message::RetryKeyring)
                        .padding([8, 14]),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            );
        }
        if let Some(error) = &self.setup.error {
            form = form.push(text(error).size(13).color(self.theme().palette().danger));
        }

        let connect_btn = if self.setup.connecting {
            button(text("Connecting...").size(14))
        } else {
            button(text("Connect").size(14)).on_press(Message::ConnectSubmitted)
        };
        let open_connect_btn = button(text("Open Connect page").size(13))
            .style(theme::ghost_button)
            .on_press(Message::OpenConnectPage)
            .padding([10, 14]);
        form = form.push(
            row![connect_btn.padding([10, 18]), open_connect_btn]
                .spacing(10)
                .align_y(Alignment::Center),
        );

        container(container(form).padding(28).style(theme::card))
            .width(Fill)
            .height(Fill)
            .center_x(Fill)
            .center_y(Fill)
            .into()
    }

    pub(super) fn view_sidebar(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let accent = self.accent_color();
        let muted = theme::muted_color(&theme);
        let other_devices = self
            .devices
            .list
            .iter()
            .filter(|d| d.id != self.devices.id)
            .count();

        let mut brand_row = Row::new().spacing(10).align_y(Alignment::Center);
        if let Some(handle) = &self.brand_logo {
            brand_row = brand_row.push(
                image(handle.clone())
                    .width(LOGO_SIZE)
                    .height(LOGO_SIZE)
                    .content_fit(ContentFit::Contain),
            );
        }
        brand_row = brand_row.push(
            column![
                row![
                    text("Sound").size(17).font(theme::BOLD_FONT),
                    text("scape").size(17).font(theme::BOLD_FONT).color(accent),
                ]
                .spacing(0),
                text(format!("v{NATIVE_VERSION}"))
                    .size(11)
                    .color(Color { a: 0.75, ..muted }),
                one_line(self.config.user.as_deref().unwrap_or("Native Player"))
                    .size(11)
                    .color(muted),
            ]
            .spacing(1),
        );

        let finder_active = self.finder.open;
        let find_btn = button(
            row![
                icons::icon(
                    Icon::Search,
                    14.0,
                    if finder_active { accent } else { muted }
                ),
                text("Find").size(13).width(Fill),
                text("Ctrl+P").size(11).color(muted),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .width(Fill)
        .padding([7, 10])
        .style(move |t, s| {
            if finder_active {
                theme::nav_button(true)(t, s)
            } else {
                theme::subtle_button(t, s)
            }
        })
        .on_press(Message::OpenFinder);

        let nav = [
            (
                "Music",
                Screen::Library(self.nav.current_node.clone()),
                matches!(self.nav.screen, Screen::Library(_)),
            ),
            (
                "Local Files",
                Screen::LocalFiles,
                self.nav.screen == Screen::LocalFiles,
            ),
            (
                "Offline",
                Screen::Offline,
                self.nav.screen == Screen::Offline,
            ),
            (
                "Now Playing",
                Screen::Theater,
                self.nav.screen == Screen::Theater,
            ),
            ("Queue", Screen::Queue, self.nav.screen == Screen::Queue),
            (
                "Devices",
                Screen::Devices,
                self.nav.screen == Screen::Devices,
            ),
            (
                "Settings",
                Screen::Settings,
                self.nav.screen == Screen::Settings,
            ),
        ];

        let mut items = Column::new().spacing(4);
        items = items.push(container(brand_row).padding([2, 6]));
        items = items.push(space().height(6));
        items = items.push(find_btn);
        items = items.push(space().height(6));

        for (label, target, active) in nav {
            let text_label = if matches!(target, Screen::Queue) && !self.queue_tracks.is_empty() {
                format!("{label} ({})", self.queue_tracks.len())
            } else if matches!(target, Screen::LocalFiles) && !self.local.tracks.is_empty() {
                format!("{label} ({})", self.local.tracks.len())
            } else if matches!(target, Screen::Offline) && self.offline.store.total_tracks() > 0 {
                format!("{label} ({})", self.offline.store.total_tracks())
            } else if matches!(target, Screen::Devices) && other_devices > 0 {
                format!("{label} ({other_devices})")
            } else {
                label.to_string()
            };
            items = items.push(
                button(text(text_label).size(14))
                    .width(Fill)
                    .padding([8, 12])
                    .style(theme::nav_button(active))
                    .on_press(Message::SwitchScreen(target)),
            );
        }

        items = items.push(space().height(Fill));

        if let Some(waiting) = scrobble_waiting_label(self.scrobble_status.waiting) {
            items = items.push(
                button(text(waiting).size(11).color(muted))
                    .width(Fill)
                    .padding([5, 8])
                    .style(theme::ghost_button)
                    .on_press(Message::SwitchScreen(Screen::Settings)),
            );
        }

        if !self.social.friends.is_empty() {
            items = items.push(text("Friends listening").size(11).color(muted));
            for friend in self.social.friends.iter().take(4) {
                let song = format!("{} · {}", friend.title, friend.artist);
                let content = column![
                    one_line(friend.user.clone()).size(12),
                    one_line(song).size(11).color(muted),
                ]
                .spacing(1);
                if friend.track_id.is_some() {
                    items = items.push(
                        button(content)
                            .width(Fill)
                            .padding([4, 8])
                            .style(theme::ghost_button)
                            .on_press(Message::PlayFriend(friend.clone())),
                    );
                } else {
                    items = items.push(container(content).padding([4, 8]));
                }
            }
            items = items.push(space().height(4));
        }

        if let Some(today_stats) = &self.social.today {
            let (summary, streak) = format_today_card(today_stats);
            let mut card_col = Column::new()
                .spacing(2)
                .push(text(summary).size(12).color(theme.palette().text));
            if let Some(streak_line) = streak {
                card_col = card_col.push(text(streak_line).size(11).color(muted));
            }
            items = items.push(
                container(card_col)
                    .width(Fill)
                    .padding([8, 10])
                    .style(theme::card),
            );
        }

        container(items)
            .width(208)
            .height(Fill)
            .padding([14, 12])
            .style(theme::sidebar)
            .into()
    }

    pub(super) fn view_app_nav(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let disabled = Color { a: 0.35, ..muted };
        let active_fg = theme.palette().text;
        let at_home = self.nav.screen == Screen::Library("albums:added".into());
        let title = screen_title(
            &self.nav.screen,
            self.nav.page.as_ref().map(|p| p.title.as_str()),
        );

        let mut bar = row![
            button(icons::icon(
                Icon::ArrowLeft,
                15.0,
                if self.nav.back.is_empty() {
                    disabled
                } else {
                    active_fg
                }
            ))
            .style(theme::subtle_button)
            .padding([6, 9])
            .on_press_maybe((!self.nav.back.is_empty()).then_some(Message::NavBack)),
            button(icons::icon(
                Icon::ArrowRight,
                15.0,
                if self.nav.forward.is_empty() {
                    disabled
                } else {
                    active_fg
                }
            ))
            .style(theme::subtle_button)
            .padding([6, 9])
            .on_press_maybe((!self.nav.forward.is_empty()).then_some(Message::NavForward)),
            button(icons::icon(
                Icon::Home,
                15.0,
                if at_home { disabled } else { active_fg }
            ))
            .style(theme::ghost_button)
            .padding([6, 9])
            .on_press_maybe((!at_home).then_some(Message::NavHome)),
            one_line(title.clone())
                .size(14)
                .font(theme::BOLD_FONT)
                .width(Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        if let Some((track, player_name)) = &self.scrobble_status.listening {
            let ext_text = format!("{player_name}: {} — {}", track.title, track.artist);
            bar = bar.push(
                container(one_line(ext_text).size(11).color(muted))
                    .padding([4, 8])
                    .style(theme::pill),
            );
        }

        container(bar)
            .width(Fill)
            .padding([9, 18])
            .style(theme::app_nav)
            .into()
    }
}

const LOGO_SIZE: f32 = 24.0;
const LOGO_SVG: &str = include_str!("../../../../icons/icon.svg");
const LOGO_GREENS: [&str; 2] = ["05B851", "00FF66"];

pub(super) fn brand_logo(accent: Option<u32>, scale_factor: f32) -> Option<image::Handle> {
    let mut source = LOGO_SVG.to_string();
    if let Some(accent) = accent {
        for green in LOGO_GREENS {
            source = source.replace(green, &tinted_hex(green, accent));
        }
    }
    let pixels = (LOGO_SIZE * scale_factor.max(1.0)).round() as u32;
    let rgba = rasterize_svg(&source, pixels)?;
    Some(image::Handle::from_rgba(pixels, pixels, rgba))
}

fn rasterize_svg(source: &str, pixels: u32) -> Option<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_str(source, &resvg::usvg::Options::default()).ok()?;
    let mut canvas = resvg::tiny_skia::Pixmap::new(pixels, pixels)?;
    let size = tree.size();
    let transform = resvg::tiny_skia::Transform::from_scale(
        pixels as f32 / size.width(),
        pixels as f32 / size.height(),
    );
    resvg::render(&tree, transform, &mut canvas.as_mut());
    Some(
        canvas
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let color = pixel.demultiply();
                [color.red(), color.green(), color.blue(), color.alpha()]
            })
            .collect(),
    )
}

fn tinted_hex(hex: &str, accent: u32) -> String {
    let value = u32::from_str_radix(hex, 16).unwrap_or_default();
    let mut pixel = [(value >> 16) as u8, (value >> 8) as u8, value as u8, 255];
    soundscape_protocol::tint(&mut pixel, accent);
    format!("{:02X}{:02X}{:02X}", pixel[0], pixel[1], pixel[2])
}

#[cfg(test)]
mod tests {
    use super::{LOGO_GREENS, LOGO_SVG, brand_logo, rasterize_svg, tinted_hex};

    #[test]
    fn tints_only_the_logo_greens_to_the_accent() {
        let red = tinted_hex("00FF66", 0xe53935);
        let (r, g) = (
            u8::from_str_radix(&red[0..2], 16).unwrap(),
            u8::from_str_radix(&red[2..4], 16).unwrap(),
        );
        assert!(r > g);
        assert!(LOGO_GREENS.iter().all(|green| LOGO_SVG.contains(green)));
    }

    #[test]
    fn rasterizes_the_logo_at_the_screen_pixel_size() {
        let rgba = rasterize_svg(LOGO_SVG, 30).unwrap();
        assert_eq!(rgba.len(), 30 * 30 * 4);
        assert!(rgba.chunks(4).any(|pixel| pixel[1] > 150 && pixel[0] < 100));
        assert!(brand_logo(None, 1.25).is_some());
    }
}
