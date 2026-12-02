use crate::api::{self, ApiError, HandedTrack, RemoteDevice};
use crate::app::format::now_seed;
use crate::app::{App, Message, Screen};
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::widget::{Column, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::native::Command;

impl App {
    pub(super) fn on_refresh_devices(&mut self) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.devices.loading = true;
        self.devices.error = None;
        Task::perform(
            async move { api::fetch_devices(&server_url, &tok).await },
            Message::DevicesLoaded,
        )
    }

    pub(super) fn on_devices_loaded(
        &mut self,
        result: Result<Vec<RemoteDevice>, ApiError>,
    ) -> Task<Message> {
        self.devices.loading = false;
        match result {
            Ok(devices) => {
                self.signed_out = false;
                self.devices.error = None;
                self.devices.list = devices;
                let keys: Vec<String> = self
                    .devices
                    .list
                    .iter()
                    .filter_map(|d| d.state.track.as_ref()?.cover.clone())
                    .collect();
                let tasks: Vec<Task<Message>> = keys
                    .into_iter()
                    .filter_map(|key| self.request_cover(&key))
                    .collect();
                return Task::batch(tasks);
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.devices.error = Some(err.message().to_string());
            }
        }
        Task::none()
    }

    pub(super) fn on_device_poll_tick(&mut self) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        let id = self.devices.id.clone();
        let name = self.devices.name.clone();
        let snapshot = self.snapshot.clone();
        let volume = self.playback.volume;
        let muted = self.playback.muted;
        let report_server = server_url.clone();
        let report_token = tok.clone();
        let report_id = id.clone();

        let mut tasks = vec![
            Task::perform(
                async move {
                    api::report_device(
                        &report_server,
                        &report_token,
                        &report_id,
                        &name,
                        snapshot.as_ref(),
                        volume,
                        muted,
                    )
                    .await
                },
                Message::DeviceReportDone,
            ),
            Task::perform(
                async move {
                    api::take_device_commands(&server_url, &tok, &id)
                        .await
                        .unwrap_or_default()
                },
                Message::RemoteCommandsReceived,
            ),
        ];

        if self.nav.screen == Screen::Devices {
            tasks.push(self.update(Message::RefreshDevices));
        }
        Task::batch(tasks)
    }

    pub(super) fn on_transfer_to_device(&mut self, to: String) -> Task<Message> {
        let (Some(server_url), Some(tok), Some(snapshot)) = (
            self.server.clone(),
            self.token.clone(),
            self.snapshot.clone(),
        ) else {
            return Task::none();
        };
        let position = self
            .queue_tracks
            .iter()
            .position(|t| t.track_id == snapshot.track.track_id)
            .unwrap_or(0);
        let tracks: Vec<HandedTrack> = self
            .queue_tracks
            .iter()
            .take(500)
            .map(HandedTrack::from_native)
            .collect();
        if tracks.is_empty() {
            return Task::none();
        }
        let command = serde_json::json!({
            "do": "take",
            "tracks": tracks,
            "position": position,
            "time": snapshot.time.max(0.0),
            "playing": snapshot.playing,
        });
        self.send_command(Command::Pause);
        self.sync_player_state();
        Task::perform(
            async move { api::send_device_command(&server_url, &tok, &to, command).await },
            Message::RemoteCommandDone,
        )
    }

    pub(super) fn on_remote_command_done(&mut self, result: Result<(), ApiError>) -> Task<Message> {
        match result {
            Ok(()) => {
                if self.nav.screen == Screen::Devices {
                    return self.update(Message::RefreshDevices);
                }
            }
            Err(err) => {
                if err.is_signed_out() {
                    self.signed_out = true;
                }
                self.devices.error = Some(err.message().to_string());
            }
        }
        Task::none()
    }

    pub(super) fn view_devices(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let accent = self.accent_color();

        let header = row![
            text("Devices").size(22).width(Fill),
            button(
                text(if self.devices.loading {
                    "Refreshing..."
                } else {
                    "Refresh"
                })
                .size(13),
            )
            .style(theme::ghost_button)
            .on_press_maybe((!self.devices.loading).then_some(Message::RefreshDevices)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let local_summary = if let Some(s) = &self.snapshot {
            format!(
                "{} — {} ({})",
                s.track.title,
                s.track.artist,
                if s.playing { "Playing" } else { "Paused" }
            )
        } else {
            "Idle — nothing queued".to_string()
        };
        let this_device = container(
            row![
                column![
                    row![
                        text(&self.devices.name).size(15),
                        container(text("This device").size(11))
                            .padding([2, 8])
                            .style(theme::pill),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    text(local_summary).size(13).color(muted),
                    text(format!("ID: {}", self.devices.id))
                        .size(11)
                        .color(muted),
                ]
                .spacing(4)
                .width(Fill),
            ]
            .align_y(Alignment::Center),
        )
        .padding(14)
        .style(theme::active_card);

        let mut list = Column::new().spacing(10);
        list = list.push(this_device);

        if let Some(error) = &self.devices.error {
            list = list.push(text(error).size(13).color(theme.palette().danger));
        }

        let others: Vec<&RemoteDevice> = self
            .devices
            .list
            .iter()
            .filter(|d| d.id != self.devices.id)
            .collect();

        if others.is_empty() {
            list = list.push(
                container(
                    text("No other Soundscape devices are online right now. Open Soundscape on Android or web to control or hand off playback.")
                        .size(13)
                        .color(muted),
                )
                .padding(16)
                .style(theme::card),
            );
        } else {
            list = list.push(text("Other online devices").size(16));
            for device in others {
                let track_line = match &device.state.track {
                    Some(t) => format!(
                        "{} — {} ({})",
                        t.title,
                        t.artist,
                        if device.state.playing {
                            "Playing"
                        } else {
                            "Paused"
                        }
                    ),
                    None => "Nothing playing".to_string(),
                };
                let cover = device.state.track.as_ref().and_then(|t| t.cover.as_deref());
                let kind_badge = match device.kind.as_str() {
                    "android" => "Android",
                    "browser" => "Browser",
                    "desktop" => "Desktop",
                    other => other,
                };
                let has_track = device.state.track.is_some();
                let mut controls = row![
                    button(text("Prev").size(12))
                        .style(theme::ghost_button)
                        .padding([5, 8])
                        .on_press_maybe(has_track.then(|| {
                            Message::SendRemoteCommand(
                                device.id.clone(),
                                serde_json::json!({ "do": "previous" }),
                            )
                        })),
                    button(
                        text(if device.state.playing {
                            "Pause"
                        } else {
                            "Play"
                        })
                        .size(12),
                    )
                    .padding([5, 10])
                    .on_press_maybe(has_track.then(|| {
                        Message::SendRemoteCommand(
                            device.id.clone(),
                            serde_json::json!({ "do": "toggle" }),
                        )
                    })),
                    button(text("Next").size(12))
                        .style(theme::ghost_button)
                        .padding([5, 8])
                        .on_press_maybe(has_track.then(|| {
                            Message::SendRemoteCommand(
                                device.id.clone(),
                                serde_json::json!({ "do": "next" }),
                            )
                        })),
                ]
                .spacing(6);

                if self.snapshot.is_some() {
                    controls = controls.push(
                        button(text("Send mine →").size(12))
                            .style(theme::ghost_button)
                            .padding([5, 8])
                            .on_press(Message::TransferToDevice(device.id.clone())),
                    );
                }
                if has_track {
                    controls = controls.push(
                        button(text("← Pull here").size(12).color(accent))
                            .style(theme::ghost_button)
                            .padding([5, 8])
                            .on_press(Message::PullFromDevice(device.id.clone())),
                    );
                }

                list = list.push(
                    container(
                        row![
                            self.cover_thumb(cover, 48.0),
                            column![
                                row![
                                    text(&device.name).size(14),
                                    container(text(kind_badge).size(11))
                                        .padding([2, 7])
                                        .style(theme::pill),
                                ]
                                .spacing(8)
                                .align_y(Alignment::Center),
                                text(track_line).size(12).color(muted),
                            ]
                            .spacing(4)
                            .width(Fill),
                            controls,
                        ]
                        .spacing(12)
                        .align_y(Alignment::Center),
                    )
                    .padding(12)
                    .style(theme::card),
                );
            }
        }

        column![header, smooth_scroll(scrollable(list).height(Fill))]
            .spacing(14)
            .height(Fill)
            .into()
    }
}

pub fn is_valid_device_id(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn generate_device_id() -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut state = now_seed() | 1;
    let mut out = String::with_capacity(20);
    for _ in 0..20 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let idx = (state as usize) % CHARS.len();
        out.push(CHARS[idx] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{generate_device_id, is_valid_device_id};

    #[test]
    fn generates_valid_device_ids() {
        let id = generate_device_id();
        assert!(is_valid_device_id(&id));
        assert!(!is_valid_device_id("short"));
        assert!(!is_valid_device_id("bad id with spaces"));
    }
}
