use super::*;

#[cfg(target_os = "windows")]
pub async fn windows_players() -> Vec<Player> {
    tokio::task::spawn_blocking(windows_smtc::players_sync)
        .await
        .unwrap_or_default()
}

#[cfg(target_os = "windows")]
pub async fn control(bus: &str, method: &str) -> Result<(), String> {
    let bus = bus.to_string();
    let method = method.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::control_sync(&bus, &method))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn control(_bus: &str, _method: &str) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Modes {
    pub shuffle: Option<bool>,
    pub repeat: Option<&'static str>,
    pub can_seek: bool,
    pub volume: Option<f64>,
}

pub fn repeat_name(loop_status: &str) -> Option<&'static str> {
    match loop_status {
        "None" => Some("off"),
        "Playlist" => Some("all"),
        "Track" => Some("one"),
        _ => None,
    }
}

pub fn next_loop(loop_status: &str) -> &'static str {
    match loop_status {
        "None" => "Playlist",
        "Playlist" => "Track",
        _ => "None",
    }
}

#[cfg(target_os = "linux")]
pub async fn modes(bus: &str) -> Modes {
    tokio::time::timeout(PLAYER_WAIT, async {
        let Ok(connection) = session().await else {
            return Modes::default();
        };
        let Ok(player) = proxy(&connection, bus, PLAYER).await else {
            return Modes::default();
        };
        let loop_status: Option<String> = player.get_property("LoopStatus").await.ok();
        let volume = player
            .get_property::<f64>("Volume")
            .await
            .ok()
            .filter(|volume| volume.is_finite())
            .map(|volume| volume.clamp(0.0, 1.0));
        Modes {
            shuffle: player.get_property("Shuffle").await.ok(),
            repeat: loop_status.as_deref().and_then(repeat_name),
            can_seek: player.get_property("CanSeek").await.unwrap_or(false),
            volume,
        }
    })
    .await
    .unwrap_or_default()
}

#[cfg(target_os = "windows")]
pub async fn modes(bus: &str) -> Modes {
    let bus = bus.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::modes_sync(&bus))
        .await
        .unwrap_or_default()
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn modes(_bus: &str) -> Modes {
    Modes::default()
}

#[cfg(target_os = "linux")]
pub async fn set_volume(bus: &str, volume: f64) -> zbus::Result<()> {
    within_wait(async {
        let connection = session().await?;
        let player = proxy(&connection, bus, PLAYER).await?;
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        player.set_property("Volume", clamped).await?;
        Ok(())
    })
    .await
}

#[cfg(target_os = "windows")]
pub async fn set_volume(_bus: &str, _volume: f64) -> Result<(), String> {
    Err("Windows media controls don't support changing another player's volume.".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn set_volume(_bus: &str, _volume: f64) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}

#[cfg(target_os = "linux")]
pub async fn toggle_shuffle(bus: &str) -> zbus::Result<()> {
    within_wait(async {
        let connection = session().await?;
        let player = proxy(&connection, bus, PLAYER).await?;
        let shuffle: bool = player.get_property("Shuffle").await?;
        player.set_property("Shuffle", !shuffle).await?;
        Ok(())
    })
    .await
}

#[cfg(target_os = "windows")]
pub async fn toggle_shuffle(bus: &str) -> Result<(), String> {
    let bus = bus.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::toggle_shuffle_sync(&bus))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn toggle_shuffle(_bus: &str) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}

#[cfg(target_os = "linux")]
pub async fn cycle_repeat(bus: &str) -> zbus::Result<()> {
    within_wait(async {
        let connection = session().await?;
        let player = proxy(&connection, bus, PLAYER).await?;
        let loop_status: String = player.get_property("LoopStatus").await?;
        player
            .set_property("LoopStatus", next_loop(&loop_status))
            .await?;
        Ok(())
    })
    .await
}

#[cfg(target_os = "windows")]
pub async fn cycle_repeat(bus: &str) -> Result<(), String> {
    let bus = bus.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::cycle_repeat_sync(&bus))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn cycle_repeat(_bus: &str) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}

#[cfg(target_os = "linux")]
pub async fn seek_to(bus: &str, position_ms: u64) -> zbus::Result<()> {
    within_wait(async {
        let connection = session().await?;
        let player = proxy(&connection, bus, PLAYER).await?;
        let target = i64::try_from(position_ms.saturating_mul(1000)).unwrap_or(i64::MAX);
        let metadata: HashMap<String, OwnedVariant> =
            player.get_property("Metadata").await.unwrap_or_default();
        let track = metadata
            .get("mpris:trackid")
            .and_then(|value| zbus::OwnedObjectPath::try_from(value.clone()).ok());
        if let Some(track) = track
            && player
                .call_method("SetPosition", &(track, target))
                .await
                .is_ok()
        {
            return Ok(());
        }
        let now: i64 = player.get_property("Position").await?;
        player.call_method("Seek", &(target - now)).await?;
        Ok(())
    })
    .await
}

#[cfg(target_os = "windows")]
pub async fn seek_to(bus: &str, position_ms: u64) -> Result<(), String> {
    let bus = bus.to_string();
    tokio::task::spawn_blocking(move || windows_smtc::seek_to_sync(&bus, position_ms))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn seek_to(_bus: &str, _position_ms: u64) -> Result<(), String> {
    Err("External player control isn't supported on this system.".into())
}
