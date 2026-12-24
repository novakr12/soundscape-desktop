#[cfg(target_os = "linux")]
pub async fn pick_local_directory() -> Result<Option<String>, String> {
    use std::collections::HashMap;
    use zbus::zvariant::Value;

    let answer = crate::bus::ask_portal(
        "soundscape_dir",
        ("org.freedesktop.portal.FileChooser", "OpenFile"),
        "Couldn't open the system folder picker.",
        |token| {
            let options: HashMap<&str, Value> = HashMap::from([
                ("handle_token", token),
                ("directory", Value::from(true)),
                ("multiple", Value::from(false)),
            ]);
            ("", "Choose a local music folder", options)
        },
    )
    .await?;
    let crate::bus::PortalAnswer::Given(0, results) = answer else {
        return Ok(None);
    };
    let Some(uris) = results.get("uris") else {
        return Ok(None);
    };
    let uris = Vec::<String>::try_from(uris.clone()).unwrap_or_default();
    let Some(first) = uris.first() else {
        return Ok(None);
    };
    let path = url::Url::parse(first)
        .map_err(|error| error.to_string())?
        .to_file_path()
        .map_err(|()| "Selected folder is not a local path.".to_string())?;
    Ok(Some(path.to_string_lossy().into_owned()))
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
