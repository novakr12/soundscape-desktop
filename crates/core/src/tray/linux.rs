use super::{
    CONNECT, FIX, FIX_TEXT, LARGE_ICON, LOVE, MINI, MUSIC_OPEN, OPEN, PAUSE, QUIT, SCROBBLING,
    SETTINGS, SKIP, SMALL_ICON, UPDATE, View, escape_dbus_menu, handle, picture, short, view,
};
use crate::AppState;
use crate::friends::Friend;
use crate::host::{AppHandle, Manager, async_runtime};
use crate::music::Playlist;
use crate::scrobbler::PlayerChoice;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem, Submenu};
use ksni::{Handle, Icon, ToolTip, TrayMethods};
use std::sync::OnceLock;

static HANDLE: OnceLock<Handle<SoundscapeTray>> = OnceLock::new();

pub struct SoundscapeTray {
    app: AppHandle,
    view: View,
    icons: Vec<Icon>,
}

fn icon(bytes: &[u8], accent: Option<u32>) -> Option<Icon> {
    let shown = picture(bytes, accent)?;
    Some(Icon {
        width: shown.width as i32,
        height: shown.height as i32,
        data: shown
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|[red, green, blue, alpha]| [*alpha, *red, *green, *blue])
            .collect(),
    })
}

pub fn icons(accent: Option<u32>) -> Vec<Icon> {
    [SMALL_ICON, LARGE_ICON]
        .into_iter()
        .filter_map(|bytes| icon(bytes, accent))
        .collect()
}

const DYNAMIC_LAUNCHER_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(400);

pub fn recolor_launcher(accent: Option<u32>) {
    super::launcher::schedule_launcher_icon(
        crate::IDENTIFIER,
        "soundscape",
        accent,
        std::time::Duration::ZERO,
    );
}

pub fn recolor_launcher_debounced(accent: Option<u32>) {
    super::launcher::schedule_launcher_icon(
        crate::IDENTIFIER,
        "soundscape",
        accent,
        DYNAMIC_LAUNCHER_DEBOUNCE,
    );
}

pub fn recolor_tray(accent: Option<u32>) {
    let Some(handle) = HANDLE.get() else {
        return;
    };
    let handle = handle.clone();
    let fresh = icons(accent);
    async_runtime::spawn(async move {
        handle
            .update(move |tray: &mut SoundscapeTray| tray.icons = fresh)
            .await;
    });
}

pub fn recolor(accent: Option<u32>) {
    recolor_launcher(accent);
    recolor_tray(accent);
}

fn item(label: impl Into<String>, id: &str, enabled: bool) -> MenuItem<SoundscapeTray> {
    let id = id.to_string();
    StandardItem {
        label: escape_dbus_menu(&label.into()),
        enabled,
        activate: Box::new(move |tray: &mut SoundscapeTray, _| handle(&tray.app, &id)),
        ..Default::default()
    }
    .into()
}

fn note(label: impl Into<String>) -> MenuItem<SoundscapeTray> {
    StandardItem {
        label: escape_dbus_menu(&label.into()),
        enabled: false,
        ..Default::default()
    }
    .into()
}

fn check(
    label: impl Into<String>,
    id: &str,
    enabled: bool,
    checked: bool,
) -> MenuItem<SoundscapeTray> {
    let id = id.to_string();
    CheckmarkItem {
        label: escape_dbus_menu(&label.into()),
        enabled,
        checked,
        activate: Box::new(move |tray: &mut SoundscapeTray, _| handle(&tray.app, &id)),
        ..Default::default()
    }
    .into()
}

fn submenu(
    label: impl Into<String>,
    items: Vec<MenuItem<SoundscapeTray>>,
) -> MenuItem<SoundscapeTray> {
    Submenu {
        label: escape_dbus_menu(&label.into()),
        submenu: items,
        ..Default::default()
    }
    .into()
}

pub(super) fn players_items(players: &[PlayerChoice]) -> Vec<MenuItem<SoundscapeTray>> {
    if players.is_empty() {
        return vec![note("No players open")];
    }
    players
        .iter()
        .map(|player| {
            check(
                short(&player.name),
                &format!("player:{}", player.id),
                true,
                player.enabled,
            )
        })
        .collect()
}

pub(super) fn friends_items(friends: &[Friend]) -> Vec<MenuItem<SoundscapeTray>> {
    if friends.is_empty() {
        return vec![note("Nobody you follow is playing")];
    }
    friends
        .iter()
        .map(|friend| {
            submenu(
                short(&crate::friends::label(friend)),
                vec![
                    item(
                        "▶ Play this song",
                        &format!("friend-play:{}", friend.user),
                        friend.track_id.is_some(),
                    ),
                    item(
                        format!("Open {}'s profile", friend.user),
                        &format!("friend:{}", friend.user),
                        true,
                    ),
                ],
            )
        })
        .collect()
}

pub(super) fn music_items(playlists: &[Playlist]) -> Vec<MenuItem<SoundscapeTray>> {
    let mut items = vec![item("Open Music", MUSIC_OPEN, true)];
    if playlists.is_empty() {
        return items;
    }
    items.push(MenuItem::Separator);
    items.push(note("Play a playlist"));
    items.extend(playlists.iter().map(|playlist| {
        item(
            short(&format!("▶ {}", crate::music::label(playlist))),
            &format!("music-playlist:{}", playlist.id),
            true,
        )
    }));
    items
}

pub fn menu(view: &View) -> Vec<MenuItem<SoundscapeTray>> {
    let mut items = vec![item("Open Soundscape", OPEN, true)];
    if let Some(version) = &view.update {
        items.push(item(crate::updates::menu_label(version), UPDATE, true));
    }
    items.extend([MenuItem::Separator, note(view.listening.clone())]);
    if let Some(today) = &view.today {
        items.push(note(today.clone()));
    }
    items.extend([
        check(
            view.actions.love_text,
            LOVE,
            view.actions.can_love,
            view.actions.loved,
        ),
        item(view.actions.skip_text, SKIP, view.actions.can_skip),
        item(FIX_TEXT, FIX, true),
        note(view.status.clone()),
        item("Connect this app…", CONNECT, view.can_connect),
        MenuItem::Separator,
        check("Scrobbling", SCROBBLING, true, view.scrobbling),
        item(view.pause.clone(), PAUSE, view.can_pause),
        submenu("Players", players_items(&view.players)),
        submenu("Friends listening", friends_items(&view.friends)),
        MenuItem::Separator,
        submenu("Music", music_items(&view.playlists)),
        item("Mini player", MINI, true),
        item("Settings…", SETTINGS, true),
        item("Quit", QUIT, true),
    ]);
    items
}

impl ksni::Tray for SoundscapeTray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "soundscape-desktop".into()
    }

    fn title(&self) -> String {
        "Soundscape".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icons.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        let mut lines = self.view.tooltip.splitn(2, '\n');
        ToolTip {
            title: lines.next().unwrap_or("Soundscape").to_string(),
            description: lines.next().unwrap_or_default().to_string(),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        menu(&self.view)
    }
}

pub fn create(app: &AppHandle) {
    let accent = app.state::<AppState>().config().icon_accent;
    let tray = SoundscapeTray {
        app: app.clone(),
        view: view(app),
        icons: icons(accent),
    };
    async_runtime::spawn(async move {
        let _ = tokio::task::spawn_blocking(move || {
            super::launcher::sync_launcher_icon(crate::IDENTIFIER, "soundscape", accent);
        })
        .await;
        let spawned = tray
            .disable_dbus_name(crate::autostart::in_flatpak())
            .assume_sni_available(true)
            .spawn()
            .await;
        match spawned {
            Ok(handle) => {
                let _ = HANDLE.set(handle);
            }
            Err(error) => eprintln!("No tray: {error}"),
        }
    });
}

pub fn refresh(app: &AppHandle) {
    let Some(handle) = HANDLE.get() else {
        return;
    };
    let fresh = view(app);
    let handle = handle.clone();
    async_runtime::spawn(async move {
        handle
            .update(move |tray: &mut SoundscapeTray| {
                if tray.view != fresh {
                    tray.view = fresh;
                }
            })
            .await;
    });
}

pub fn shutdown() {}
