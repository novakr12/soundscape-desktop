use super::*;
#[cfg(target_os = "linux")]
use zbus::OwnedVariant;

#[cfg(target_os = "linux")]
pub(super) const PLAYER_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

#[cfg(target_os = "linux")]
pub(super) async fn session() -> zbus::Result<Connection> {
    crate::bus::session().await
}

#[cfg(target_os = "linux")]
pub(super) async fn within_wait<T>(
    fut: impl std::future::Future<Output = zbus::Result<T>>,
) -> zbus::Result<T> {
    tokio::time::timeout(PLAYER_WAIT, fut)
        .await
        .map_err(|_| zbus::Error::Failure("Player didn't respond in time".into()))?
}

#[cfg(target_os = "linux")]
pub async fn control(bus: &str, method: &str) -> zbus::Result<()> {
    within_wait(async {
        let connection = session().await?;
        let player = proxy(&connection, bus, PLAYER).await?;
        player.call_method(method, &()).await?;
        Ok(())
    })
    .await
}

#[cfg(target_os = "linux")]
pub(super) fn text(value: &OwnedVariant) -> Option<String> {
    String::try_from(value.clone())
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

#[cfg(target_os = "linux")]
pub(super) fn texts(value: &OwnedVariant) -> Vec<String> {
    if let Ok(list) = Vec::<String>::try_from(value.clone()) {
        return list
            .into_iter()
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .collect();
    }
    text(value).into_iter().collect()
}

#[cfg(target_os = "linux")]
pub(super) fn micros(value: &OwnedVariant) -> Option<u64> {
    if let Ok(number) = i64::try_from(value.clone()) {
        return u64::try_from(number).ok();
    }
    if let Ok(number) = u64::try_from(value.clone()) {
        return Some(number);
    }
    f64::try_from(value.clone())
        .ok()
        .filter(|number| *number >= 0.0)
        .map(|number| number as u64)
}

#[cfg(target_os = "linux")]
pub(super) fn file_name(value: &OwnedVariant) -> Option<String> {
    let url = url::Url::parse(&text(value)?).ok()?;
    if url.scheme() != "file" {
        return None;
    }
    let path = url.to_file_path().ok()?;
    Some(path.file_name()?.to_string_lossy().into_owned())
}

#[cfg(target_os = "linux")]
pub fn track_from(metadata: &HashMap<String, OwnedVariant>) -> Option<Track> {
    let title = metadata
        .get("xesam:title")
        .and_then(text)
        .or_else(|| metadata.get("xesam:url").and_then(file_name))?;
    let mut artists = metadata.get("xesam:artist").map(texts).unwrap_or_default();
    if artists.is_empty() {
        artists = metadata
            .get("xesam:albumArtist")
            .map(texts)
            .unwrap_or_default();
    }
    Some(Track {
        artist: artists.join(", "),
        title,
        album: metadata.get("xesam:album").and_then(text),
        length_ms: metadata
            .get("mpris:length")
            .and_then(micros)
            .filter(|length| *length > 0)
            .map(|length| length / 1000),
    })
}

#[cfg(target_os = "linux")]
pub(super) async fn proxy<'a>(
    connection: &Connection,
    name: &'a str,
    interface: &'a str,
) -> zbus::Result<Proxy<'a>> {
    Builder::<Proxy>::new(connection)
        .destination(name)
        .path(PATH)
        .interface(interface)
        .cache_properties(CacheProperties::No)
        .build()
        .await
}

#[cfg(target_os = "linux")]
pub(super) async fn read(connection: &Connection, name: &str, id: String) -> zbus::Result<Player> {
    let player = proxy(connection, name, PLAYER).await?;
    let status: String = player.get_property("PlaybackStatus").await?;
    let metadata: HashMap<String, OwnedVariant> =
        player.get_property("Metadata").await.unwrap_or_default();
    let position = player
        .get_property::<i64>("Position")
        .await
        .ok()
        .and_then(|p| u64::try_from(p).ok())
        .map(|p| p / 1000);
    let root = proxy(connection, name, ROOT).await?;
    let identity: String = root
        .get_property("Identity")
        .await
        .unwrap_or_else(|_| id.clone());
    Ok(Player {
        bus: name.to_string(),
        art: metadata.get("mpris:artUrl").and_then(text),
        name: if identity.trim().is_empty() {
            id.clone()
        } else {
            identity.trim().to_string()
        },
        snapshot: Snapshot {
            player: id.clone(),
            playing: status == "Playing",
            track: track_from(&metadata).and_then(|track| {
                if is_browser(&id) {
                    crate::tidy::from_browser(track)
                } else {
                    crate::tidy::from_file(track)
                }
            }),
            position_ms: position,
        },
        id,
    })
}

#[cfg(target_os = "linux")]
pub(super) fn is_this_app(pid: u32) -> bool {
    let me = std::process::id();
    if pid == me {
        return true;
    }
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| parent_pid(&stat))
        == Some(me)
}

#[cfg(target_os = "linux")]
pub(super) async fn from_this_app(bus: &zbus::fdo::DBusProxy<'_>, name: &str) -> bool {
    let Ok(name) = zbus::names::BusName::try_from(name) else {
        return false;
    };
    bus.get_connection_unix_process_id(name)
        .await
        .is_ok_and(is_this_app)
}

#[cfg(target_os = "linux")]
pub async fn players(connection: &Connection) -> zbus::Result<Vec<Player>> {
    list(connection, true).await
}

#[cfg(target_os = "linux")]
pub(super) async fn list(
    connection: &Connection,
    skip_this_app: bool,
) -> zbus::Result<Vec<Player>> {
    let bus = zbus::fdo::DBusProxy::new(connection).await?;
    let names = bus.list_names().await?;
    let mut found: Vec<Player> = Vec::new();
    for name in names {
        let Some(id) = player_id(name.as_str()) else {
            continue;
        };
        if skip_this_app && from_this_app(&bus, name.as_str()).await {
            continue;
        }
        let answer = tokio::time::timeout(PLAYER_WAIT, read(connection, name.as_str(), id)).await;
        if let Ok(Ok(player)) = answer {
            merge_player(&mut found, player);
        }
    }
    found.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(found)
}
