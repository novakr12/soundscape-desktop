use crate::app::{App, FinderAction, Message, Screen};
use iced::Task;
use iced::keyboard::{self, key};
use iced::widget::operation;
use soundscape_core::native::Command;

impl App {
    fn move_finder_selection(&mut self, step: isize) -> Task<Message> {
        let count = self.current_finder_items().len();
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

    pub(super) fn on_key(&mut self, event: keyboard::Event) -> Task<Message> {
        if self.server.is_none() || self.token.is_none() {
            return Task::none();
        }
        if let keyboard::Event::KeyPressed { key, modifiers, .. } = event {
            let ctrl = modifiers.control() || modifiers.logo();
            let alt = modifiers.alt();
            if matches!(key.as_ref(), keyboard::Key::Character("k")) && ctrl {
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
                        return self.activate_finder_entry(self.finder.active, action);
                    }
                    _ => {}
                }
                return Task::none();
            }
            match key.as_ref() {
                keyboard::Key::Character("/") if !ctrl && !alt => {
                    return self.update(Message::OpenFinder);
                }
                keyboard::Key::Character("t") | keyboard::Key::Character("f") if !ctrl && !alt => {
                    let target = if self.nav.screen == Screen::Theater {
                        Screen::Library(self.nav.current_node.clone())
                    } else {
                        Screen::Theater
                    };
                    return self.navigate_to(target, true);
                }
                keyboard::Key::Character("l") if !ctrl && !alt => {
                    if self.nav.screen == Screen::Theater {
                        return self.update(Message::ToggleTheaterLyrics);
                    }
                    self.lyrics.theater_shown = true;
                    return self.navigate_to(Screen::Theater, true);
                }
                keyboard::Key::Character("q") if !ctrl && !alt => {
                    let target = if self.nav.screen == Screen::Queue {
                        Screen::Library(self.nav.current_node.clone())
                    } else {
                        Screen::Queue
                    };
                    return self.navigate_to(target, true);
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
                    if self.window.fullscreen {
                        return self.update(Message::ToggleFullscreen);
                    } else if self.nav.screen == Screen::Theater {
                        return self
                            .navigate_to(Screen::Library(self.nav.current_node.clone()), true);
                    }
                }
                keyboard::Key::Named(key::Named::Space) => {
                    self.send_command(Command::Toggle);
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
