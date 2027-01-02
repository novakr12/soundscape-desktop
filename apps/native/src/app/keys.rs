use crate::app::{App, FinderAction, Message, Screen};
use iced::Task;
use iced::keyboard::{self, key};
use iced::widget::operation;
use soundscape_core::native::Command;

impl App {
    pub(super) fn should_forward_key(event: &keyboard::Event, captured: bool) -> bool {
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return false;
        };
        if !captured {
            return true;
        }
        let ctrl = modifiers.control() || modifiers.logo();
        (ctrl && matches!(key.as_ref(), keyboard::Key::Character("p")))
            || matches!(
                key.as_ref(),
                keyboard::Key::Named(
                    key::Named::Escape
                        | key::Named::ArrowDown
                        | key::Named::ArrowUp
                        | key::Named::Enter,
                )
            )
    }

    fn move_finder_selection(&mut self, step: isize) -> Task<Message> {
        let count = self.finder.items.len();
        if count == 0 {
            return Task::none();
        }
        self.finder.active =
            (self.finder.active as isize + step).rem_euclid(count as isize) as usize;
        let rel = if count > 1 {
            self.finder.active as f32 / (count - 1) as f32
        } else {
            0.0
        };
        operation::snap_to(
            Self::finder_scroll_id(),
            operation::RelativeOffset {
                x: Some(0.0),
                y: Some(rel),
            },
        )
    }

    pub(super) fn on_key(&mut self, event: keyboard::Event, captured: bool) -> Task<Message> {
        if self.server.is_none() || self.token.is_none() {
            return Task::none();
        }
        if let keyboard::Event::KeyPressed {
            key,
            modified_key,
            modifiers,
            ..
        } = event
        {
            let ctrl = modifiers.control() || modifiers.logo();
            let alt = modifiers.alt();
            if matches!(key.as_ref(), keyboard::Key::Character("p")) && ctrl {
                self.close_playlist_picker();
                if self.window.mini {
                    return Task::batch([
                        self.update(Message::ToggleMiniMode),
                        self.update(Message::OpenFinder),
                    ]);
                }
                return self.update(Message::ToggleFinder);
            }
            if self.finder.open {
                match key.as_ref() {
                    keyboard::Key::Named(key::Named::Escape) => {
                        return self.update(Message::CloseFinder);
                    }
                    keyboard::Key::Named(key::Named::ArrowDown) => {
                        return self.move_finder_selection(1);
                    }
                    keyboard::Key::Named(key::Named::ArrowUp) => {
                        return self.move_finder_selection(-1);
                    }
                    keyboard::Key::Named(key::Named::Enter) => {
                        let action = if modifiers.shift() {
                            FinderAction::Play
                        } else if alt {
                            FinderAction::PlayNext
                        } else if ctrl {
                            FinderAction::QueueAdd
                        } else {
                            FinderAction::Open
                        };
                        if self.finder.built_query != self.finder.query {
                            self.rebuild_finder_items();
                            self.finder.active = 0;
                        }
                        return self.activate_finder_entry(self.finder.active, action);
                    }
                    _ => {}
                }
                return Task::none();
            }
            if self.playlists.picker_track.is_some() {
                if matches!(key.as_ref(), keyboard::Key::Named(key::Named::Escape)) {
                    self.close_playlist_picker();
                }
                return Task::none();
            }
            if captured {
                return Task::none();
            }
            if !ctrl
                && !alt
                && (matches!(key.as_ref(), keyboard::Key::Character("/"))
                    || matches!(modified_key.as_ref(), keyboard::Key::Character("/")))
            {
                if self.window.mini {
                    return Task::batch([
                        self.update(Message::ToggleMiniMode),
                        self.update(Message::OpenFinder),
                    ]);
                }
                return self.update(Message::OpenFinder);
            }
            match key.as_ref() {
                keyboard::Key::Named(key::Named::F11) if !ctrl && !alt => {
                    return self.update(Message::ToggleFullscreen);
                }
                keyboard::Key::Character("t") | keyboard::Key::Character("f") if !ctrl && !alt => {
                    return self.toggle_screen(Screen::Theater);
                }
                keyboard::Key::Character("l") if !ctrl && !alt => {
                    if self.nav.screen == Screen::Theater {
                        return self.update(Message::ToggleTheaterLyrics);
                    }
                    self.lyrics.theater_shown = true;
                    return self.navigate_to(Screen::Theater, true);
                }
                keyboard::Key::Character("q") if !ctrl && !alt => {
                    return self.toggle_screen(Screen::Queue);
                }
                keyboard::Key::Character("s") if !ctrl && !alt => {
                    return self.update(Message::ToggleShuffle);
                }
                keyboard::Key::Character("r") if !ctrl && !alt => {
                    return self.update(Message::CycleRepeat);
                }
                keyboard::Key::Named(key::Named::ArrowLeft) if alt => {
                    return self.update(Message::NavBack);
                }
                keyboard::Key::Named(key::Named::ArrowRight) if alt => {
                    return self.update(Message::NavForward);
                }
                keyboard::Key::Named(key::Named::Home) if alt => {
                    return self.update(Message::NavHome);
                }
                keyboard::Key::Named(key::Named::Escape) => {
                    if self.window.mini {
                        return self.update(Message::ToggleMiniMode);
                    } else if self.window.fullscreen {
                        return self.update(Message::ToggleFullscreen);
                    } else if self.nav.screen == Screen::Theater {
                        return self.leave_screen();
                    }
                }
                keyboard::Key::Named(key::Named::Space) => {
                    self.send_command(Command::Toggle);
                }
                keyboard::Key::Character(c)
                    if !ctrl && !alt && modifiers.shift() && c.eq_ignore_ascii_case("m") =>
                {
                    return self.update(Message::ToggleMiniMode);
                }
                keyboard::Key::Character("m") if !ctrl => {
                    return self.update(Message::ToggleMute);
                }
                keyboard::Key::Named(key::Named::ArrowLeft) => {
                    self.send_command(Command::SeekBy(-5.0));
                }
                keyboard::Key::Named(key::Named::ArrowRight) => {
                    self.send_command(Command::SeekBy(5.0));
                }
                _ => {}
            }
        }
        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::App;
    use iced::keyboard::{self, Location, Modifiers, key};

    fn press(k: keyboard::Key, modifiers: Modifiers) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: k.clone(),
            modified_key: k,
            physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    #[test]
    fn filters_key_releases_and_captured_typing_from_subscription() {
        assert!(!App::should_forward_key(
            &keyboard::Event::ModifiersChanged(Modifiers::CTRL),
            false,
        ));
        assert!(!App::should_forward_key(
            &keyboard::Event::KeyReleased {
                key: keyboard::Key::Character("a".into()),
                modified_key: keyboard::Key::Character("a".into()),
                physical_key: key::Physical::Unidentified(key::NativeCode::Unidentified),
                location: Location::Standard,
                modifiers: Modifiers::empty(),
            },
            true,
        ));

        // Plain typing while an input captures focus must not wake App::update/view.
        assert!(!App::should_forward_key(
            &press(keyboard::Key::Character("a".into()), Modifiers::empty()),
            true,
        ));
        assert!(!App::should_forward_key(
            &press(keyboard::Key::Character("/".into()), Modifiers::empty()),
            true,
        ));

        // Captured finder controls and Ctrl+P pass through.
        assert!(App::should_forward_key(
            &press(keyboard::Key::Character("p".into()), Modifiers::CTRL),
            true,
        ));
        for named in [
            key::Named::Escape,
            key::Named::ArrowDown,
            key::Named::ArrowUp,
            key::Named::Enter,
        ] {
            assert!(App::should_forward_key(
                &press(keyboard::Key::Named(named), Modifiers::empty()),
                true,
            ));
        }

        // Uncaptured shortcuts still reach on_key.
        assert!(App::should_forward_key(
            &press(keyboard::Key::Character("/".into()), Modifiers::empty()),
            false,
        ));
        assert!(App::should_forward_key(
            &press(keyboard::Key::Named(key::Named::Space), Modifiers::empty()),
            false,
        ));
    }
}
