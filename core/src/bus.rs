use futures_util::StreamExt;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::Mutex;
use zbus::Connection;
use zbus::zvariant::DynamicType;
use zbus::{OwnedObjectPath, OwnedVariant, Variant};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_WAIT: Duration = Duration::from_secs(120);

pub enum PortalAnswer {
    Given(u32, HashMap<String, OwnedVariant>),
    Closed,
    TimedOut,
}

static SESSION: Mutex<Option<Connection>> = Mutex::const_new(None);

pub async fn session() -> zbus::Result<Connection> {
    let mut guard = SESSION.lock().await;
    if let Some(connection) = guard.as_ref()
        && !connection.is_closed()
    {
        return Ok(connection.clone());
    }
    let connection = Connection::session().await?;
    *guard = Some(connection.clone());
    Ok(connection)
}

pub async fn reset(stale: &Connection) {
    let mut guard = SESSION.lock().await;
    if guard
        .as_ref()
        .is_some_and(|current| current.unique_name() == stale.unique_name())
    {
        *guard = None;
    }
}

pub async fn ask_portal<B: serde::Serialize + DynamicType>(
    token_prefix: &str,
    (interface, method): (&str, &str),
    refused: &str,
    body: impl FnOnce(Variant<'static>) -> B,
) -> Result<PortalAnswer, String> {
    static REQUEST_SEQ: AtomicU64 = AtomicU64::new(0);
    let failed = |error: zbus::Error| error.to_string();
    let connection = session().await.map_err(failed)?;
    let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let token = format!("{token_prefix}_{}_{seq}", std::process::id());
    let unique = connection
        .unique_name()
        .ok_or_else(|| "Couldn't read the D-Bus connection name.".to_string())?;
    let path = crate::autostart::request_path(unique.as_str(), &token);
    let expected = OwnedObjectPath::try_from(path).map_err(|error| error.to_string())?;
    let request = "org.freedesktop.portal.Request";
    let mut responses = zbus::Proxy::new(&connection, PORTAL, expected.clone(), request)
        .await
        .map_err(failed)?
        .receive_signal("Response")
        .await
        .map_err(failed)?;
    let reply = connection
        .call_method(
            Some(PORTAL),
            "/org/freedesktop/portal/desktop",
            Some(interface),
            method,
            &body(Variant::from(token)),
        )
        .await
        .map_err(|_| refused.to_string())?;
    let actual: OwnedObjectPath = reply.body().deserialize().map_err(failed)?;
    if actual != expected {
        responses = zbus::Proxy::new(&connection, PORTAL, actual, request)
            .await
            .map_err(failed)?
            .receive_signal("Response")
            .await
            .map_err(failed)?;
    }
    match tokio::time::timeout(PORTAL_WAIT, responses.next()).await {
        Ok(Some(message)) => {
            let (code, results) = message.body().deserialize().map_err(failed)?;
            Ok(PortalAnswer::Given(code, results))
        }
        Ok(None) => Ok(PortalAnswer::Closed),
        Err(_) => Ok(PortalAnswer::TimedOut),
    }
}
