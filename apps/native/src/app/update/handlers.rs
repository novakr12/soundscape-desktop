use crate::app::chrome::brand_logo;
use crate::app::format::{pop_back, pop_forward, push_history};
use crate::app::{
    App, FULL_MIN_SIZE, MINI_DEFAULT_SIZE, MINI_MIN_SIZE, Message, Screen, UpdateCheckState,
    playlists,
};
use crate::theme::DEFAULT_ACCENT;
use iced::{Task, window};
use soundscape_core::keyring;
use soundscape_core::native::Track;
use soundscape_core::updates::NativeUpdateCheck;
use std::sync::Arc;

impl App {
    pub(super) fn on_scale_factor_changed(&mut self, scale: f32) -> Task<Message> {
        if (scale - self.window.scale_factor).abs() > f32::EPSILON {
            self.window.scale_factor = scale;
            self.brand_logo = brand_logo(
                (self.accent.logo_hex != DEFAULT_ACCENT).then_some(self.accent.logo_hex),
                scale,
            );
        }
        Task::none()
    }

    pub(super) fn on_window_resized(&mut self, width: f32, height: f32) -> Task<Message> {
        self.window.width = width;
        self.window.height = height;
        self.lyrics.viewport_height = None;
        self.lyrics.content_height = None;
        if !self.window.fullscreen && !self.window.hidden_to_tray && !self.window.mini {
            self.window.size_dirty = true;
        }
        Task::none()
    }

    pub(super) fn on_close_requested(&mut self, id: window::Id) -> Task<Message> {
        self.persist_queue();
        self.flush_window_size();
        if self.config.keep_running {
            self.window.hidden_to_tray = true;
            self.window.id = None;
            window::close(id)
        } else {
            self.quit_app()
        }
    }

    pub(super) fn on_flush_config_save(&mut self) -> Task<Message> {
        self.config_save_task = None;
        let cfg = self.config.clone();
        let dir = self.dir.clone();
        let in_keyring = self.in_keyring;
        std::thread::spawn(move || {
            keyring::save(&cfg, &dir, in_keyring);
        });
        Task::none()
    }

    pub(super) fn on_open_artist(&mut self, name: String, cover: Option<String>) -> Task<Message> {
        let target = Screen::Artist { name: name.clone() };
        push_history(
            &mut self.nav.back,
            &mut self.nav.forward,
            &mut self.nav.screen,
            target,
        );
        self.reset_finder();
        self.load_artist_detail(name, cover)
    }

    pub(super) fn on_open_album(
        &mut self,
        artist: String,
        title: String,
        cover: Option<String>,
    ) -> Task<Message> {
        let target = Screen::Album {
            artist: artist.clone(),
            title: title.clone(),
        };
        push_history(
            &mut self.nav.back,
            &mut self.nav.forward,
            &mut self.nav.screen,
            target,
        );
        self.reset_finder();
        self.load_album_detail(artist, title, cover)
    }

    pub(super) fn on_open_any_song(&mut self, track: Track) -> Task<Message> {
        if track.is_local() {
            if let Some(album) = track.album.clone().filter(|a| !a.is_empty()) {
                self.local.selected_album = Some((track.artist.clone(), album));
                self.local.selected_folder = None;
                self.show_local_list_from_top()
            } else {
                self.on_local_filter_changed(track.title)
            }
        } else {
            self.on_open_song(track)
        }
    }

    pub(super) fn on_toggle_fullscreen(&mut self) -> Task<Message> {
        if self.window.mini {
            return Task::none();
        }
        self.window.fullscreen = !self.window.fullscreen;
        let mode = if self.window.fullscreen {
            window::Mode::Fullscreen
        } else {
            window::Mode::Windowed
        };
        window::latest()
            .then(move |id| id.map_or_else(Task::none, move |wid| window::set_mode(wid, mode)))
    }

    pub(super) fn on_update_checked(&mut self, result: NativeUpdateCheck) -> Task<Message> {
        self.update_check = match result {
            NativeUpdateCheck::UpToDate => UpdateCheckState::UpToDate,
            NativeUpdateCheck::Available { version, url } => {
                UpdateCheckState::Available { version, url }
            }
            NativeUpdateCheck::Error(err) => UpdateCheckState::Error(err),
        };
        Task::none()
    }

    pub(super) fn on_nav_step(&mut self, forward: bool) -> Task<Message> {
        let was_theater = matches!(self.nav.screen, Screen::Theater);
        let target = if forward {
            pop_forward(
                &mut self.nav.back,
                &mut self.nav.forward,
                &mut self.nav.screen,
            )
        } else {
            pop_back(
                &mut self.nav.back,
                &mut self.nav.forward,
                &mut self.nav.screen,
            )
        };
        if let Some(target) = target {
            let open_task = self.open_screen(target);
            if was_theater && !matches!(self.nav.screen, Screen::Theater) && self.lyrics.panel_open
            {
                self.lyrics.viewport_height = None;
                self.lyrics.content_height = None;
                self.lyrics.user_scroll_until = None;
                return Task::batch([
                    open_task,
                    self.sync_lyrics_focus(std::time::Instant::now(), true),
                ]);
            }
            return open_task;
        }
        Task::none()
    }

    pub(super) fn on_toggle_mini_mode(&mut self) -> Task<Message> {
        if !self.window.mini {
            let was_fullscreen = self.window.fullscreen;
            self.window.restore_size = if was_fullscreen {
                None
            } else {
                Some((
                    self.window.width.max(FULL_MIN_SIZE.width),
                    self.window.height.max(FULL_MIN_SIZE.height),
                ))
            };
            self.window.mini = true;
            self.window.fullscreen = false;
            self.reset_finder();
            self.close_playlist_picker();
            self.window.width = MINI_DEFAULT_SIZE.width;
            self.window.height = MINI_DEFAULT_SIZE.height;
            window::latest().then(move |id| {
                let Some(wid) = id else {
                    return Task::none();
                };
                let mut tasks = Vec::new();
                if was_fullscreen {
                    tasks.push(window::set_mode(wid, window::Mode::Windowed));
                }
                tasks.push(window::set_min_size(wid, Some(MINI_MIN_SIZE)));
                tasks.push(window::resize(wid, MINI_DEFAULT_SIZE));
                tasks.push(window::set_level(wid, window::Level::AlwaysOnTop));
                Task::batch(tasks)
            })
        } else {
            self.window.mini = false;
            let (rw, rh) = self.window.restore_size.take().unwrap_or_else(|| {
                let (w, h) = self.config.window_size.unwrap_or((1100, 720));
                (w as f32, h as f32)
            });
            let target = iced::Size::new(rw.clamp(760.0, 3840.0), rh.clamp(520.0, 2160.0));
            self.window.width = target.width;
            self.window.height = target.height;
            let win_task = window::latest().then(move |id| {
                let Some(wid) = id else {
                    return Task::none();
                };
                Task::batch([
                    window::set_level(wid, window::Level::Normal),
                    window::set_min_size(wid, Some(FULL_MIN_SIZE)),
                    window::resize(wid, target),
                ])
            });
            if self.lyrics_on_screen() {
                self.lyrics.viewport_height = None;
                self.lyrics.content_height = None;
                self.lyrics.user_scroll_until = None;
                Task::batch([
                    win_task,
                    self.sync_lyrics_focus(std::time::Instant::now(), true),
                ])
            } else {
                win_task
            }
        }
    }

    pub(super) fn on_library_scrolled(&mut self, offset_y: f32, viewport_h: f32) -> Task<Message> {
        if self.nav.page_songs.is_empty() {
            let prev = self.library_grid_window(self.nav.library_scroll);
            self.nav.library_scroll.update(offset_y, viewport_h);
            let next = self.library_grid_window(self.nav.library_scroll);
            if prev != next && next.is_some() {
                return self.fetch_missing_page_covers();
            }
            return Task::none();
        }
        let header_h = if self.nav.current_node.starts_with("album:")
            || playlists::playlist_id_from_node(&self.nav.current_node).is_some()
            || self.nav.current_node.starts_with("library:")
        {
            170.0
        } else {
            0.0
        };
        let total = self.nav.page_songs.len();
        let prev = crate::virtual_list::visible_window(
            total,
            70.0,
            header_h,
            self.nav.library_scroll,
            self.window.height,
            crate::virtual_list::OVERSCAN_ROWS,
        );
        self.nav.library_scroll.update(offset_y, viewport_h);
        if total > crate::virtual_list::VIRTUALIZE_THRESHOLD {
            let next = crate::virtual_list::visible_window(
                total,
                70.0,
                header_h,
                self.nav.library_scroll,
                self.window.height,
                crate::virtual_list::OVERSCAN_ROWS,
            );
            if prev.start != next.start || prev.end != next.end {
                let songs = Arc::clone(&self.nav.page_songs);
                return self.fetch_visible_track_covers(&songs, next.start, next.end);
            }
        }
        Task::none()
    }

    pub(super) fn on_queue_scrolled(&mut self, offset_y: f32, viewport_h: f32) -> Task<Message> {
        let total = self.queue_tracks.len();
        let prev = crate::virtual_list::visible_window(
            total,
            66.0,
            0.0,
            self.queue_scroll,
            self.window.height,
            crate::virtual_list::OVERSCAN_ROWS,
        );
        self.queue_scroll.update(offset_y, viewport_h);
        if total > crate::virtual_list::VIRTUALIZE_THRESHOLD {
            let next = crate::virtual_list::visible_window(
                total,
                66.0,
                0.0,
                self.queue_scroll,
                self.window.height,
                crate::virtual_list::OVERSCAN_ROWS,
            );
            if prev.start != next.start || prev.end != next.end {
                return self.fetch_missing_queue_covers();
            }
        }
        Task::none()
    }

    pub(super) fn on_local_scrolled(&mut self, offset_y: f32, viewport_h: f32) -> Task<Message> {
        let prev = self.local_cover_window(self.local.local_scroll);
        self.local.local_scroll.update(offset_y, viewport_h);
        let next = self.local_cover_window(self.local.local_scroll);
        if prev != next {
            return self.fetch_missing_local_covers();
        }
        Task::none()
    }
}
