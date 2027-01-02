use crate::api::{self, ApiError, HandedTrack, RemoteCommand, RemoteDevice};
use crate::app::{App, Message, Screen};
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, Stream};
use iced::widget::{Column, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Fill, Subscription, Task, stream};
use serde::Deserialize;
use soundscape_core::native::{Command, Track, handed_level};
use soundscape_core::native_link::{self, EventReader, command_for_me};
use soundscape_core::server;
use std::time::Duration;
use url::Url;

const SSE_RETRY_DELAY: Duration = Duration::from_secs(5);
const REPORT_DEBOUNCE: Duration = Duration::from_millis(150);
const MAX_TRANSFER_TRACKS: usize = 500;

pub(super) fn build_transfer_tracks(
    queue: &[Track],
    position: usize,
    levelling: bool,
) -> Result<(Vec<HandedTrack>, usize), &'static str> {
    let Some(current) = queue.get(position) else {
        return Err("Nothing playing to transfer.");
    };
    if current.is_local() {
        return Err("Local files can't be sent to another device.");
    }
    let mut non_local: Vec<(usize, &Track)> = Vec::with_capacity(queue.len());
    let mut mapped_pos = 0usize;
    for (idx, track) in queue.iter().enumerate() {
        if track.is_local() {
            continue;
        }
        if idx == position {
            mapped_pos = non_local.len();
        }
        non_local.push((idx, track));
    }
    if non_local.is_empty() {
        return Err("Nothing playing to transfer.");
    }
    let from = mapped_pos
        .saturating_sub(MAX_TRANSFER_TRACKS / 2)
        .min(non_local.len().saturating_sub(MAX_TRANSFER_TRACKS));
    let tracks: Vec<HandedTrack> = non_local
        .into_iter()
        .skip(from)
        .take(MAX_TRANSFER_TRACKS)
        .map(|(orig_idx, track)| HandedTrack {
            level: handed_level(queue, orig_idx, levelling),
            ..HandedTrack::from_native(track)
        })
        .collect();
    Ok((tracks, mapped_pos - from))
}

#[derive(Debug, Clone)]
pub enum DeviceStreamEvent {
    CommandsReady,
    DeviceUpdated(Box<RemoteDevice>),
    DeviceGone(String),
}

#[derive(Debug, Deserialize)]
struct DeviceEventPayload {
    device: RemoteDevice,
}

#[derive(Debug, Deserialize)]
struct DeviceGonePayload {
    id: String,
}

pub(super) fn merge_remote_device(list: &mut Vec<RemoteDevice>, incoming: RemoteDevice) {
    if let Some(existing) = list.iter_mut().find(|d| d.id == incoming.id) {
        if incoming.at >= existing.at {
            *existing = incoming;
        }
    } else {
        list.push(incoming);
    }
}

#[derive(Clone, Hash, PartialEq, Eq)]
pub(super) struct DeviceStreamKey {
    pub server: String,
    pub token: String,
    pub id: String,
}

pub(super) fn device_command_subscription(key: DeviceStreamKey) -> Subscription<Message> {
    Subscription::run_with(key, build_device_command_stream)
}

fn build_device_command_stream(key: &DeviceStreamKey) -> impl Stream<Item = Message> + use<> {
    let key = key.clone();
    stream::channel(16, move |mut tx: mpsc::Sender<Message>| async move {
        let Ok(base) = Url::parse(&key.server) else {
            return;
        };
        let Ok(address) = server::address(&base, "/api/devices/live") else {
            return;
        };
        loop {
            if let Ok(mut response) = server::client()
                .get(address.clone())
                .header("authorization", format!("Token {}", key.token))
                .header("accept", "text/event-stream")
                .send()
                .await
            {
                let status = response.status().as_u16();
                if status == 401 || status == 403 {
                    break;
                }
                if response.status().is_success() {
                    let _ = tx
                        .send(Message::DeviceStreamEvent(DeviceStreamEvent::CommandsReady))
                        .await;
                    let mut reader = EventReader::default();
                    while let Ok(Some(chunk)) = response.chunk().await {
                        for (event, data) in reader.feed_bytes(&chunk) {
                            if command_for_me(&event, &data, &key.id) {
                                let _ = tx
                                    .send(Message::DeviceStreamEvent(
                                        DeviceStreamEvent::CommandsReady,
                                    ))
                                    .await;
                            } else if event == "device"
                                && let Ok(payload) =
                                    serde_json::from_str::<DeviceEventPayload>(&data)
                                && payload.device.id != key.id
                            {
                                let _ = tx
                                    .send(Message::DeviceStreamEvent(
                                        DeviceStreamEvent::DeviceUpdated(Box::new(payload.device)),
                                    ))
                                    .await;
                            } else if event == "gone"
                                && let Ok(payload) =
                                    serde_json::from_str::<DeviceGonePayload>(&data)
                            {
                                let _ = tx
                                    .send(Message::DeviceStreamEvent(
                                        DeviceStreamEvent::DeviceGone(payload.id),
                                    ))
                                    .await;
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(SSE_RETRY_DELAY).await;
        }
    })
}

impl App {
    pub(super) fn on_device_stream_event(&mut self, event: DeviceStreamEvent) -> Task<Message> {
        match event {
            DeviceStreamEvent::CommandsReady => self.take_pending_commands(false),
            DeviceStreamEvent::DeviceUpdated(device) => {
                let cover = device.state.track.as_ref().and_then(|t| t.cover.clone());
                merge_remote_device(&mut self.devices.list, *device);
                cover
                    .and_then(|key| self.request_cover(&key))
                    .unwrap_or_else(Task::none)
            }
            DeviceStreamEvent::DeviceGone(id) => {
                self.devices.list.retain(|d| d.id != id);
                Task::none()
            }
        }
    }

    pub(super) fn on_report_device_due(&mut self, generation: u64) -> Task<Message> {
        if generation != self.devices.report_gen {
            return Task::none();
        }
        self.sync_player_state();
        let mut tasks = self.ensure_current_track_meta();
        tasks.push(self.send_device_report());
        Task::batch(tasks)
    }

    pub(super) fn on_device_report_done(&mut self, result: Result<(), ApiError>) -> Task<Message> {
        if let Err(err) = result
            && err.is_signed_out()
        {
            self.signed_out = true;
            self.status_error = Some(err.message().to_string());
        }
        Task::none()
    }

    pub(super) fn on_remote_commands_received(
        &mut self,
        commands: Vec<RemoteCommand>,
        report_if_empty: bool,
    ) -> Task<Message> {
        if commands.is_empty() {
            return if report_if_empty {
                self.send_device_report()
            } else {
                Task::none()
            };
        }
        let mut tasks = Vec::new();
        for command in commands {
            tasks.push(self.apply_remote_command(command));
        }
        tasks.push(self.schedule_device_report());
        Task::batch(tasks)
    }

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
                let prev = std::mem::take(&mut self.devices.list);
                let mut merged = Vec::with_capacity(devices.len());
                for incoming in devices {
                    let chosen = match prev.iter().find(|d| d.id == incoming.id) {
                        Some(existing) if existing.at > incoming.at => existing.clone(),
                        _ => incoming,
                    };
                    merged.push(chosen);
                }
                self.devices.list = merged;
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

    pub(super) fn take_pending_commands(&self, report_if_empty: bool) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        let id = self.devices.id.clone();
        Task::perform(
            async move {
                api::take_device_commands(&server_url, &tok, &id)
                    .await
                    .unwrap_or_default()
            },
            move |commands| Message::RemoteCommandsReceived {
                commands,
                report_if_empty,
            },
        )
    }

    pub(super) fn send_device_report(&mut self) -> Task<Message> {
        let (Some(server_url), Some(tok)) = (self.server.clone(), self.token.clone()) else {
            return Task::none();
        };
        self.devices.sync_ticks = 0;
        self.devices.last_report_key = Some(native_link::change_key(self.snapshot.as_ref()));
        let id = self.devices.id.clone();
        let name = self.devices.name.clone();
        let snapshot = self.snapshot.clone();
        let volume = self.playback.volume;
        let muted = self.playback.muted;
        Task::perform(
            async move {
                api::report_device(
                    &server_url,
                    &tok,
                    &id,
                    &name,
                    snapshot.as_ref(),
                    volume,
                    muted,
                )
                .await
            },
            Message::DeviceReportDone,
        )
    }

    pub(super) fn schedule_device_report(&mut self) -> Task<Message> {
        if self.server.is_none() || self.token.is_none() || self.signed_out {
            return Task::none();
        }
        self.devices.sync_ticks = 0;
        self.devices.report_gen = self.devices.report_gen.wrapping_add(1);
        let generation = self.devices.report_gen;
        Task::perform(
            async move {
                tokio::time::sleep(REPORT_DEBOUNCE).await;
                generation
            },
            Message::ReportDeviceDue,
        )
    }

    pub(super) fn on_device_poll_tick(&mut self) -> Task<Message> {
        if self.server.is_none() || self.token.is_none() {
            return Task::none();
        }
        let mut tasks = vec![self.take_pending_commands(true)];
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
            .queue_position
            .min(self.queue_tracks.len().saturating_sub(1));
        let (tracks, handed_position) =
            match build_transfer_tracks(&self.queue_tracks, position, self.playback.levelling) {
                Ok(built) => built,
                Err(msg) => {
                    self.devices.error = Some(msg.into());
                    self.status_error = Some(msg.into());
                    return Task::none();
                }
            };
        let command = serde_json::json!({
            "do": "take",
            "tracks": tracks,
            "position": handed_position,
            "time": snapshot.time.max(0.0),
            "playing": snapshot.playing,
        });
        self.send_command(Command::Pause);
        self.sync_player_state();
        let was_playing = snapshot.playing;
        Task::batch([
            Task::perform(
                async move { api::send_device_command(&server_url, &tok, &to, command).await },
                move |result| Message::TransferDone {
                    was_playing,
                    result,
                },
            ),
            self.schedule_device_report(),
        ])
    }

    pub(super) fn on_transfer_done(
        &mut self,
        was_playing: bool,
        result: Result<(), ApiError>,
    ) -> Task<Message> {
        if result.is_err() && was_playing {
            self.send_command(Command::Play);
            self.sync_player_state();
        }
        self.on_remote_command_done(result)
    }

    pub(super) fn on_remote_command_done(&mut self, result: Result<(), ApiError>) -> Task<Message> {
        if let Err(err) = result {
            if err.is_signed_out() {
                self.signed_out = true;
            }
            self.devices.error = Some(err.message().to_string());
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

pub use soundscape_protocol::device::{generate_device_id, is_device_id as is_valid_device_id};

#[cfg(test)]
mod tests {
    use super::{generate_device_id, is_valid_device_id, merge_remote_device};
    use crate::api::{DeviceSleep, DeviceState, RemoteCommand, RemoteDevice};

    fn fake_device(id: &str, name: &str, at: u64) -> RemoteDevice {
        RemoteDevice {
            id: id.into(),
            name: name.into(),
            kind: "android".into(),
            state: DeviceState {
                track: None,
                playing: false,
                loading: false,
                time: 0.0,
                duration: None,
                volume: 0.8,
                shuffle: None,
                repeat: None,
                sleep: None,
                up_next: Vec::new(),
                transcoding: None,
            },
            at,
        }
    }

    #[test]
    fn generates_valid_device_ids() {
        let id = generate_device_id();
        assert!(is_valid_device_id(&id));
        assert!(!is_valid_device_id("short"));
        assert!(!is_valid_device_id("bad id with spaces"));
    }

    #[test]
    fn merges_remote_devices_monotonically() {
        let mut list = vec![fake_device("abcdefgh12", "Phone", 2000)];
        merge_remote_device(&mut list, fake_device("abcdefgh12", "Stale", 1500));
        assert_eq!(list[0].name, "Phone");
        assert_eq!(list[0].at, 2000);

        merge_remote_device(&mut list, fake_device("abcdefgh12", "Fresh", 2500));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Fresh");
        assert_eq!(list[0].at, 2500);

        merge_remote_device(&mut list, fake_device("second1234", "Browser", 1000));
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn parses_and_serializes_sleep_state_and_commands() {
        let song_sleep = DeviceSleep::Song;
        let json = serde_json::to_value(&song_sleep).unwrap();
        assert_eq!(json, serde_json::json!({ "kind": "song" }));
        assert_eq!(
            serde_json::from_value::<DeviceSleep>(json).unwrap(),
            DeviceSleep::Song
        );

        let timed = DeviceSleep::Time { left: 120.0 };
        let timed_json = serde_json::to_value(&timed).unwrap();
        assert_eq!(
            timed_json,
            serde_json::json!({ "kind": "time", "left": 120.0 })
        );

        let cmd: RemoteCommand = serde_json::from_value(
            serde_json::json!({ "do": "sleep", "kind": "time", "seconds": 900 }),
        )
        .unwrap();
        assert_eq!(
            cmd,
            RemoteCommand::Sleep {
                kind: "time".into(),
                seconds: Some(900.0)
            }
        );
    }

    #[test]
    fn excludes_local_tracks_and_refuses_local_current_track_on_transfer() {
        let mk = |id: &str| soundscape_core::native::Track {
            track_id: id.into(),
            song_id: None,
            title: id.into(),
            artist: "Artist".into(),
            album: None,
            album_id: None,
            cover: None,
            gain: None,
            duration: None,
            local_path: None,
        };
        let queue = vec![
            mk("local:/a.mp3"),
            mk("srv-1"),
            mk("local:/b.mp3"),
            mk("srv-2"),
        ];
        assert!(super::build_transfer_tracks(&queue, 0, true).is_err());
        let (tracks, pos) = super::build_transfer_tracks(&queue, 3, true).unwrap();
        assert_eq!(
            tracks
                .iter()
                .map(|t| t.track_id.as_str())
                .collect::<Vec<_>>(),
            vec!["srv-1", "srv-2"]
        );
        assert_eq!(pos, 1);
    }
}
