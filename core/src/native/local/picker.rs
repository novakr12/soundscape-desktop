#[cfg(target_os = "linux")]
pub async fn pick_local_directory() -> Result<Option<String>, String> {
    use futures_util::Stream;
    use std::collections::HashMap;
    use std::future::poll_fn;
    use std::pin::Pin;
    use std::time::Duration;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    static REQUEST_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let connection = crate::bus::session()
        .await
        .map_err(|error| error.to_string())?;
    let seq = REQUEST_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let token = format!("soundscape_dir_{}_{seq}", std::process::id());
    let unique = connection
        .unique_name()
        .ok_or_else(|| "Couldn't read the D-Bus connection name.".to_string())?;
    let expected =
        OwnedObjectPath::try_from(crate::autostart::request_path(unique.as_str(), &token))
            .map_err(|error| error.to_string())?;
    let proxy = zbus::Proxy::new(
        &connection,
        "org.freedesktop.portal.Desktop",
        expected.clone(),
        "org.freedesktop.portal.Request",
    )
    .await
    .map_err(|error| error.to_string())?;
    let mut fallback_proxy = None;
    let mut responses = proxy
        .receive_signal("Response")
        .await
        .map_err(|error| error.to_string())?;

    let mut options: HashMap<&str, Value> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("directory", Value::from(true));
    options.insert("multiple", Value::from(false));
    let reply = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.FileChooser"),
            "OpenFile",
            &("", "Choose a local music folder", options),
        )
        .await
        .map_err(|_| "Couldn't open the system folder picker.".to_string())?;
    let actual: OwnedObjectPath = reply
        .body()
        .deserialize()
        .map_err(|error| error.to_string())?;
    if actual != expected {
        let fallback = fallback_proxy.insert(
            zbus::Proxy::new(
                &connection,
                "org.freedesktop.portal.Desktop",
                actual,
                "org.freedesktop.portal.Request",
            )
            .await
            .map_err(|error| error.to_string())?,
        );
        responses = fallback
            .receive_signal("Response")
            .await
            .map_err(|error| error.to_string())?;
    }

    let next_msg = poll_fn(|context| Pin::new(&mut responses).poll_next(context));
    match tokio::time::timeout(Duration::from_secs(120), next_msg).await {
        Ok(Some(message)) => {
            let (code, results): (u32, HashMap<String, OwnedValue>) = message
                .body()
                .deserialize()
                .map_err(|error| error.to_string())?;
            if code != 0 {
                return Ok(None);
            }
            let Some(uris_val) = results.get("uris") else {
                return Ok(None);
            };
            let uris = Vec::<String>::try_from(uris_val.clone()).unwrap_or_default();
            let Some(first) = uris.first() else {
                return Ok(None);
            };
            let parsed = url::Url::parse(first).map_err(|e| e.to_string())?;
            let path = parsed
                .to_file_path()
                .map_err(|()| "Selected folder is not a local path.".to_string())?;
            Ok(Some(path.to_string_lossy().into_owned()))
        }
        Ok(None) | Err(_) => Ok(None),
    }
}

#[cfg(target_os = "windows")]
pub async fn pick_local_directory() -> Result<Option<String>, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    tokio::task::spawn_blocking(|| {
        let script = concat!(
            "Add-Type -AssemblyName System.Windows.Forms; ",
            "$d = New-Object System.Windows.Forms.FolderBrowserDialog; ",
            "$d.Description = 'Choose a local music folder'; ",
            "$d.ShowNewFolderButton = $false; ",
            "if ($d.ShowDialog() -eq 'OK') { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Write-Output $d.SelectedPath }"
        );
        let output = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Couldn't open the folder picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Ok((!path.is_empty()).then_some(path))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn pick_local_directory() -> Result<Option<String>, String> {
    Err("Enter a folder path manually on this platform.".into())
}
