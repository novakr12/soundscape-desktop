use super::*;
use iced::widget::column;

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
                cover: None,
                gain: None,
                duration: None,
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
            text_input("https://soundscape.example", &self.setup_server)
                .on_input(Message::SetupServerChanged)
                .on_submit(Message::ConnectSubmitted)
                .style(theme::search_input)
                .padding(10),
            text("API token").size(13),
            text_input("Paste token", &self.setup_token)
                .secure(true)
                .on_input(Message::SetupTokenChanged)
                .on_submit(Message::ConnectSubmitted)
                .style(theme::search_input)
                .padding(10),
        ]
        .spacing(10)
        .width(420);

        if let Some(error) = &self.setup_error {
            form = form.push(text(error).size(13).color(self.theme().palette().danger));
        }

        let connect_btn = if self.connecting {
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
            .iter()
            .filter(|d| d.id != self.device_id)
            .count();

        let mut brand_row = Row::new().spacing(10).align_y(Alignment::Center);
        if let Some(handle) = &self.brand_icon {
            brand_row = brand_row.push(
                image(handle.clone())
                    .width(24)
                    .height(24)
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
                text(self.config.user.as_deref().unwrap_or("Native Player"))
                    .size(11)
                    .color(muted),
            ]
            .spacing(1),
        );

        let finder_active = self.finder_open;
        let find_btn = button(
            row![
                icons::icon(
                    Icon::Search,
                    14.0,
                    if finder_active { accent } else { muted }
                ),
                text("Find").size(13).width(Fill),
                text("Ctrl+K").size(11).color(muted),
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
                Screen::Library(self.current_node.clone()),
                matches!(self.screen, Screen::Library(_)),
            ),
            (
                "Now Playing",
                Screen::Theater,
                self.screen == Screen::Theater,
            ),
            ("Queue", Screen::Queue, self.screen == Screen::Queue),
            ("Devices", Screen::Devices, self.screen == Screen::Devices),
            (
                "Settings",
                Screen::Settings,
                self.screen == Screen::Settings,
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

        if !self.friends.is_empty() {
            items = items.push(text("Friends listening").size(11).color(muted));
            for friend in self.friends.iter().take(4) {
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

        if let Some(today_stats) = &self.today {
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
        let at_home = self.screen == Screen::Library("albums:added".into());
        let title = screen_title(&self.screen, self.page.as_ref().map(|p| p.title.as_str()));

        let mut bar = row![
            button(icons::icon(
                Icon::ArrowLeft,
                15.0,
                if self.nav_back.is_empty() {
                    disabled
                } else {
                    active_fg
                }
            ))
            .style(theme::subtle_button)
            .padding([6, 9])
            .on_press_maybe((!self.nav_back.is_empty()).then_some(Message::NavBack)),
            button(icons::icon(
                Icon::ArrowRight,
                15.0,
                if self.nav_forward.is_empty() {
                    disabled
                } else {
                    active_fg
                }
            ))
            .style(theme::subtle_button)
            .padding([6, 9])
            .on_press_maybe((!self.nav_forward.is_empty()).then_some(Message::NavForward)),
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

const BRAND_ICON_PX: u32 = 48;

pub(super) fn brand_icon_handle(accent: Option<u32>) -> Option<image::Handle> {
    let picture = soundscape_core::tray::window_picture(accent)?;
    let rgba = shrink_rgba(&picture.rgba, picture.width, picture.height, BRAND_ICON_PX)?;
    Some(image::Handle::from_rgba(BRAND_ICON_PX, BRAND_ICON_PX, rgba))
}

pub(super) fn shrink_rgba(rgba: &[u8], width: u32, height: u32, size: u32) -> Option<Vec<u8>> {
    let premultiplied = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| {
            let scale = |channel: u8| (u16::from(channel) * u16::from(a) / 255) as u8;
            [scale(r), scale(g), scale(b), a]
        })
        .collect();
    let full = ::image::RgbaImage::from_raw(width, height, premultiplied)?;
    let small =
        ::image::imageops::resize(&full, size, size, ::image::imageops::FilterType::Lanczos3);
    Some(
        small
            .into_raw()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, a]| {
                let unscale = |channel: u8| match a {
                    0 => 0,
                    _ => (u16::from(channel) * 255 / u16::from(a)).min(255) as u8,
                };
                [unscale(r), unscale(g), unscale(b), a]
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinks_icons_without_colour_from_transparent_pixels() {
        let rgba: Vec<u8> = (0..16)
            .flat_map(|at| {
                if at % 4 < 2 {
                    [255, 0, 0, 0]
                } else {
                    [0, 0, 255, 255]
                }
            })
            .collect();
        let small = shrink_rgba(&rgba, 4, 4, 2).unwrap();
        assert_eq!(small.len(), 16);
        assert!(small.as_chunks::<4>().0.iter().all(|&[r, ..]| r == 0));
        assert!(shrink_rgba(&rgba, 5, 4, 2).is_none());
    }
}
