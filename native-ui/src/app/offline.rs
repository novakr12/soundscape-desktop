use crate::app::state::OfflineDownloadJob;
use crate::app::{App, Message};
use crate::one_line::one_line;
use crate::smooth_scroll::smooth_scroll;
use crate::theme;
use iced::widget::{Column, button, column, container, row, space, text};
use iced::{Alignment, Element, Fill, Task};
use soundscape_core::native::{
    OfflineGroup, OfflineGroupKind, Track, download_track_to_dir, format_bytes,
};
use std::collections::HashSet;
use std::sync::Arc;

pub(super) struct OfflineGroupSpec {
    pub group_key: String,
    pub kind: OfflineGroupKind,
    pub title: String,
    pub subtitle: Option<String>,
    pub cover: Option<String>,
    pub tracks: Arc<[Track]>,
}

pub(super) fn offline_album_key(artist: &str, title: &str) -> String {
    format!(
        "album:{}::{}",
        artist.trim().to_lowercase(),
        title.trim().to_lowercase()
    )
}

fn lacks_songs(group: &OfflineGroup, tracks: &[Track]) -> bool {
    let stored: HashSet<&str> = group.track_ids.iter().map(String::as_str).collect();
    tracks
        .iter()
        .any(|track| !track.is_local() && !stored.contains(track.track_id.as_str()))
}

impl App {
    pub(super) fn fetch_missing_offline_covers(&mut self) -> Task<Message> {
        let keys: Vec<String> = self
            .offline
            .store
            .groups()
            .iter()
            .filter_map(|group| group.cover.clone())
            .collect();
        self.request_cover_batch(keys)
    }

    pub(super) fn on_start_offline_download(&mut self, spec: OfflineGroupSpec) -> Task<Message> {
        if spec.tracks.is_empty() {
            return Task::none();
        }
        if self.server.is_none() || self.token.is_none() {
            self.offline.status = Some("Connect to Soundscape to download.".into());
            return Task::none();
        }
        if self.offline.job.is_some() {
            self.offline.status = Some("Finish or cancel the current download first.".into());
            return Task::none();
        }
        let tracks = spec.tracks.to_vec();
        let total = tracks.len();
        self.offline.status = None;
        self.offline.job = Some(OfflineDownloadJob {
            group_key: spec.group_key,
            kind: spec.kind,
            title: spec.title,
            subtitle: spec.subtitle,
            cover: spec.cover,
            tracks,
            completed: 0,
            failed: 0,
            total,
            next_index: 0,
            task: None,
        });
        self.advance_offline_download()
    }

    fn advance_offline_download(&mut self) -> Task<Message> {
        let (Some(server), Some(token)) = (self.server.clone(), self.token.clone()) else {
            self.offline.job = None;
            self.offline.status = Some("Connect to Soundscape to download.".into());
            return Task::none();
        };

        while let Some(job) = self.offline.job.as_mut() {
            if job.next_index >= job.tracks.len() {
                break;
            }
            let track = job.tracks[job.next_index].clone();
            job.next_index += 1;
            if track.is_local() || self.offline.store.contains_track(&track.track_id) {
                job.completed += 1;
                continue;
            }
            let group_key = job.group_key.clone();
            let dir = self.offline.store.dir().to_path_buf();
            let download_track = track.clone();
            let quality = self.config.download_quality;
            let (task, handle) = Task::perform(
                async move {
                    download_track_to_dir(&server, &token, &dir, &download_track, quality).await
                },
                move |result| Message::OfflineTrackDownloaded {
                    group_key,
                    track: Box::new(track),
                    result,
                },
            )
            .abortable();
            job.task = Some(handle.abort_on_drop());
            return task;
        }

        if let Some(job) = self.offline.job.take() {
            let cached_ids: Vec<String> = job
                .tracks
                .iter()
                .filter(|t| self.offline.store.contains_track(&t.track_id))
                .map(|t| t.track_id.clone())
                .collect();
            let saved = cached_ids.len();
            if saved > 0 {
                let _ = self.offline.store.upsert_group(OfflineGroup {
                    key: job.group_key,
                    kind: job.kind,
                    title: job.title.clone(),
                    subtitle: job.subtitle,
                    cover: job.cover,
                    track_ids: cached_ids,
                });
            }
            let message = if job.failed > 0 {
                format!(
                    "Saved {saved} of {} songs from \"{}\" ({} failed).",
                    job.total, job.title, job.failed
                )
            } else if saved == 0 {
                format!("No songs were saved for \"{}\".", job.title)
            } else {
                format!(
                    "Saved {saved} {} from \"{}\" for offline playback.",
                    if saved == 1 { "song" } else { "songs" },
                    job.title
                )
            };
            self.offline.status = Some(message.clone());
            self.set_playlist_notice(message);
        }
        Task::none()
    }

    pub(super) fn on_offline_track_downloaded(
        &mut self,
        group_key: String,
        track: Box<Track>,
        result: Result<(String, u64), String>,
    ) -> Task<Message> {
        let is_active = self.offline.job.as_ref().is_some_and(|job| {
            job.group_key == group_key
                && job
                    .next_index
                    .checked_sub(1)
                    .is_some_and(|at| job.tracks[at].track_id == track.track_id)
        });
        if !is_active {
            if let Ok((file_name, _)) = result
                && !self.offline.store.contains_track(&track.track_id)
            {
                let _ = std::fs::remove_file(self.offline.store.dir().join(file_name));
            }
            return Task::none();
        }
        let recorded = match result {
            Ok((file_name, bytes)) => {
                if let Err(err) = self.offline.store.record_track(*track, file_name, bytes) {
                    self.offline.status = Some(err);
                    false
                } else {
                    true
                }
            }
            Err(err) => {
                self.offline.status = Some(err);
                false
            }
        };

        if let Some(job) = self.offline.job.as_mut() {
            if recorded {
                job.completed += 1;
            } else {
                job.failed += 1;
            }
            let partial_ids: Vec<String> = job
                .tracks
                .iter()
                .filter(|t| self.offline.store.contains_track(&t.track_id))
                .map(|t| t.track_id.clone())
                .collect();
            if recorded && !partial_ids.is_empty() {
                let _ = self.offline.store.upsert_group(OfflineGroup {
                    key: job.group_key.clone(),
                    kind: job.kind,
                    title: job.title.clone(),
                    subtitle: job.subtitle.clone(),
                    cover: job.cover.clone(),
                    track_ids: partial_ids,
                });
            }
        }
        self.advance_offline_download()
    }

    pub(super) fn on_cancel_offline_download(&mut self) -> Task<Message> {
        self.offline.job = None;
        self.offline.status = Some("Download cancelled.".into());
        Task::none()
    }

    pub(super) fn on_remove_offline_group(&mut self, key: String) -> Task<Message> {
        if self
            .offline
            .job
            .as_ref()
            .is_some_and(|job| job.group_key == key)
        {
            self.offline.job = None;
        }
        match self.offline.store.remove_group(&key) {
            Ok(()) => {
                let msg = "Removed offline copy.".to_string();
                self.offline.status = Some(msg.clone());
                self.set_playlist_notice(msg);
            }
            Err(err) => {
                self.offline.status = Some(err);
            }
        }
        Task::none()
    }

    pub(super) fn on_remove_all_offline(&mut self) -> Task<Message> {
        self.offline.job = None;
        match self.offline.store.remove_all() {
            Ok(()) => {
                let msg = "Removed all offline downloads.".to_string();
                self.offline.status = Some(msg.clone());
                self.set_playlist_notice(msg);
            }
            Err(err) => {
                self.offline.status = Some(err);
            }
        }
        Task::none()
    }

    pub(super) fn offline_action_button(&self, spec: OfflineGroupSpec) -> Element<'_, Message> {
        if let Some(job) = &self.offline.job
            && job.group_key == spec.group_key
        {
            return button(
                text(format!(
                    "Downloading {}/{} · Cancel",
                    job.completed + job.failed,
                    job.total
                ))
                .size(13),
            )
            .style(theme::subtle_button)
            .padding([8, 14])
            .on_press(Message::CancelOfflineDownload)
            .into();
        }
        let stored = self
            .offline
            .store
            .groups()
            .iter()
            .find(|group| group.key == spec.group_key);
        let mut buttons = row![].spacing(8);
        if stored.is_none_or(|group| lacks_songs(group, &spec.tracks)) {
            let label = if stored.is_some() {
                "Finish download"
            } else {
                "Download"
            };
            buttons = buttons.push(
                button(text(label).size(13))
                    .style(theme::subtle_button)
                    .padding([8, 14])
                    .on_press(Message::StartOfflineDownload {
                        group_key: spec.group_key.clone(),
                        kind: spec.kind,
                        title: spec.title,
                        subtitle: spec.subtitle,
                        cover: spec.cover,
                        tracks: spec.tracks,
                    }),
            );
        }
        if stored.is_some() {
            buttons = buttons.push(
                button(text("Remove offline").size(13))
                    .style(theme::subtle_button)
                    .padding([8, 14])
                    .on_press(Message::RemoveOfflineGroup(spec.group_key)),
            );
        }
        buttons.into()
    }

    pub(super) fn view_offline(&self) -> Element<'_, Message> {
        let theme = self.theme();
        let muted = theme::muted_color(&theme);
        let total_tracks = self.offline.store.total_tracks();
        let total_bytes = self.offline.store.total_bytes();
        let all_pool: Arc<[Track]> = self.offline.store.all_tracks().into();

        let mut header_actions = row![text("Offline").size(26).font(theme::BOLD_FONT).width(Fill)]
            .spacing(8)
            .align_y(Alignment::Center);
        if !all_pool.is_empty() {
            header_actions = header_actions
                .push(
                    button(text("▶ Play all").size(13))
                        .style(theme::play_pill)
                        .padding([7, 16])
                        .on_press(Message::PlayTracks(Arc::clone(&all_pool), 0)),
                )
                .push(
                    button(text("Shuffle").size(13))
                        .style(theme::subtle_button)
                        .padding([7, 14])
                        .on_press(Message::PlayShuffled(Arc::clone(&all_pool))),
                )
                .push(
                    button(text("Remove all").size(13))
                        .style(theme::ghost_button)
                        .padding([7, 12])
                        .on_press(Message::RemoveAllOffline),
                );
        }

        let summary_text = if total_tracks == 0 {
            "Nothing cached for offline playback yet.".to_string()
        } else {
            format!(
                "{total_tracks} {} · {}",
                if total_tracks == 1 { "song" } else { "songs" },
                format_bytes(total_bytes)
            )
        };

        let mut content = Column::new()
            .spacing(12)
            .push(header_actions)
            .push(text(summary_text).size(13).color(muted));

        if let Some(job) = &self.offline.job {
            content = content.push(
                container(
                    row![
                        text(format!(
                            "Downloading \"{}\": {}/{}…",
                            job.title,
                            job.completed + job.failed,
                            job.total
                        ))
                        .size(13)
                        .width(Fill),
                        button(text("Cancel").size(12))
                            .style(theme::subtle_button)
                            .padding([6, 12])
                            .on_press(Message::CancelOfflineDownload),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding(12)
                .style(theme::card),
            );
        }

        if let Some(status) = &self.offline.status {
            content = content.push(text(status).size(13).color(muted));
        }

        let groups = self.offline.store.groups();
        if groups.is_empty() && self.offline.job.is_none() {
            content = content.push(
                container(
                    text("Open any album or playlist and click Download to keep it available offline.")
                        .size(14)
                        .color(muted),
                )
                .padding(18)
                .style(theme::card),
            );
        } else {
            let mut list = Column::new().spacing(10);
            for group in groups {
                let pool: Arc<[Track]> = self.offline.store.group_tracks(&group.key).into();
                let kind_label = match group.kind {
                    OfflineGroupKind::Album => "Album",
                    OfflineGroupKind::Playlist => "Playlist",
                };
                let mut meta_parts = vec![kind_label.to_string()];
                if let Some(sub) = &group.subtitle
                    && !sub.is_empty()
                {
                    meta_parts.push(sub.clone());
                }
                meta_parts.push(format!(
                    "{} {}",
                    pool.len(),
                    if pool.len() == 1 { "song" } else { "songs" }
                ));
                meta_parts.push(format_bytes(self.offline.store.group_bytes(group)));

                let mut actions = row![].spacing(8).align_y(Alignment::Center);
                if !pool.is_empty() {
                    actions = actions
                        .push(
                            button(text("▶ Play").size(12))
                                .style(theme::play_pill)
                                .padding([6, 14])
                                .on_press(Message::PlayTracks(Arc::clone(&pool), 0)),
                        )
                        .push(
                            button(text("Shuffle").size(12))
                                .style(theme::subtle_button)
                                .padding([6, 12])
                                .on_press(Message::PlayShuffled(Arc::clone(&pool))),
                        )
                        .push(
                            button(text("Queue").size(12))
                                .style(theme::subtle_button)
                                .padding([6, 12])
                                .on_press(Message::EnqueueTracks(Arc::clone(&pool), false)),
                        );
                }
                actions = actions.push(
                    button(text("Remove").size(12))
                        .style(theme::ghost_button)
                        .padding([6, 10])
                        .on_press(Message::RemoveOfflineGroup(group.key.clone())),
                );

                list = list.push(
                    container(
                        row![
                            self.cover_thumb(group.cover.as_deref(), 64.0),
                            column![
                                one_line(group.title.clone())
                                    .size(16)
                                    .font(theme::BOLD_FONT),
                                one_line(meta_parts.join(" · ")).size(12).color(muted),
                                space().height(2),
                                actions,
                            ]
                            .spacing(4)
                            .width(Fill),
                        ]
                        .spacing(14)
                        .align_y(Alignment::Center),
                    )
                    .padding(12)
                    .style(theme::card),
                );
            }
            content = content.push(smooth_scroll(list));
        }

        container(content).width(Fill).height(Fill).into()
    }
}

#[cfg(test)]
mod tests {
    use super::lacks_songs;
    use crate::app::playback::tests::paused_snapshot;
    use soundscape_core::native::{OfflineGroup, OfflineGroupKind, Track};

    #[test]
    fn a_partly_stored_group_can_be_finished() {
        let group = OfflineGroup {
            key: "playlist:1".into(),
            kind: OfflineGroupKind::Playlist,
            title: "Mix".into(),
            subtitle: None,
            cover: None,
            track_ids: vec!["a".into(), "b".into()],
        };
        let songs = |ids: &[&str]| -> Vec<Track> {
            ids.iter()
                .map(|id| Track {
                    track_id: (*id).into(),
                    ..paused_snapshot().track
                })
                .collect()
        };
        assert!(!lacks_songs(&group, &songs(&["a", "b"])));
        assert!(!lacks_songs(&group, &songs(&["a", "local:/music/x.mp3"])));
        assert!(lacks_songs(&group, &songs(&["a", "b", "c"])));
    }
}
