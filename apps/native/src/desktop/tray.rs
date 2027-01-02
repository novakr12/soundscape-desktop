use super::*;

#[cfg(target_os = "linux")]
pub(super) struct NativeTray {
    pub(super) tx: Sender<DesktopAction>,
    pub(super) summary: TraySummary,
    pub(super) icons: Vec<Icon>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for NativeTray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "soundscape-native".into()
    }

    fn title(&self) -> String {
        "Soundscape".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icons.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        let (title, description) = self.summary.tooltip_text();
        ToolTip {
            title,
            description,
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let loaded = self.summary.title.is_some();
        let play_label = if self.summary.playing {
            "Pause"
        } else {
            "Play"
        };
        let love_label = if loaded && self.summary.loved {
            "♥ Loved"
        } else {
            "♥ Love this song"
        };
        vec![
            StandardItem {
                label: soundscape_core::tray::escape_dbus_menu(&self.summary.song_label()),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: play_label.into(),
                enabled: loaded,
                activate: Box::new(|tray: &mut NativeTray, _| {
                    let _ = tray.tx.send(DesktopAction::Toggle);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Previous".into(),
                enabled: self.summary.has_previous,
                activate: Box::new(|tray: &mut NativeTray, _| {
                    let _ = tray.tx.send(DesktopAction::Previous);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Next".into(),
                enabled: self.summary.has_next,
                activate: Box::new(|tray: &mut NativeTray, _| {
                    let _ = tray.tx.send(DesktopAction::Next);
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: love_label.into(),
                enabled: loaded,
                checked: loaded && self.summary.loved,
                activate: Box::new(|tray: &mut NativeTray, _| {
                    let _ = tray.tx.send(DesktopAction::ToggleLove);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Show Soundscape".into(),
                enabled: true,
                activate: Box::new(|tray: &mut NativeTray, _| {
                    let _ = tray.tx.send(DesktopAction::ShowWindow);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                enabled: true,
                activate: Box::new(|tray: &mut NativeTray, _| {
                    let _ = tray.tx.send(DesktopAction::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}
