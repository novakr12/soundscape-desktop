#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::future::poll_fn;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::pin::Pin;
#[cfg(target_os = "linux")]
use std::time::Duration;
#[cfg(target_os = "linux")]
use zbus::export::futures_core::Stream;
#[cfg(target_os = "linux")]
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

pub const APP_ID: &str = "io.github.novakr12.SoundscapeDesktop";
pub const BACKGROUND_FLAG: &str = "--background";
#[cfg(target_os = "linux")]
const PORTAL_WAIT: Duration = Duration::from_secs(120);

pub fn in_flatpak() -> bool {
    #[cfg(target_os = "linux")]
    {
        Path::new("/.flatpak-info").exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

#[cfg(target_os = "linux")]
fn quote(path: &str) -> String {
    let mut quoted = String::from("\"");
    for character in path.chars() {
        if matches!(character, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('"');
    quoted
}

#[cfg(target_os = "linux")]
pub fn desktop_entry_for(executable: &str, icon_id: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Soundscape\nComment=Send what you play to Soundscape\nExec={} {BACKGROUND_FLAG}\nIcon={icon_id}\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
        quote(executable)
    )
}

#[cfg(target_os = "linux")]
pub fn desktop_entry(executable: &str) -> String {
    desktop_entry_for(executable, APP_ID)
}

#[cfg(target_os = "linux")]
pub fn entry_path_for(config_home: &Path, app_id: &str) -> PathBuf {
    config_home
        .join("autostart")
        .join(format!("{app_id}.desktop"))
}

#[cfg(target_os = "linux")]
pub fn entry_path(config_home: &Path) -> PathBuf {
    entry_path_for(config_home, APP_ID)
}

#[cfg(target_os = "linux")]
fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
}

#[cfg(target_os = "linux")]
pub fn set_file_for(
    config_home: &Path,
    app_id: &str,
    executable: &str,
    on: bool,
) -> std::io::Result<()> {
    let path = entry_path_for(config_home, app_id);
    if on {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, desktop_entry_for(executable, app_id))
    } else {
        match fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(target_os = "linux")]
pub fn set_file(config_home: &Path, executable: &str, on: bool) -> std::io::Result<()> {
    set_file_for(config_home, APP_ID, executable, on)
}

#[cfg(target_os = "linux")]
pub fn request_path(unique_name: &str, token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
}

#[cfg(target_os = "linux")]
async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    poll_fn(|context| Pin::new(&mut *stream).poll_next(context)).await
}

#[cfg(target_os = "linux")]
async fn ask_portal_for(command_name: &str, on: bool) -> Result<bool, String> {
    static REQUEST_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let connection = crate::bus::session()
        .await
        .map_err(|error| error.to_string())?;
    let seq = REQUEST_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let token = format!("soundscape_{}_{seq}", std::process::id());
    let unique = connection
        .unique_name()
        .ok_or_else(|| "Couldn't read the D-Bus connection name.".to_string())?;
    let expected = OwnedObjectPath::try_from(request_path(unique.as_str(), &token))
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
    options.insert(
        "reason",
        Value::from("Keep sending what you play to Soundscape after you log in."),
    );
    options.insert("autostart", Value::from(on));
    options.insert(
        "commandline",
        Value::from(vec![command_name, BACKGROUND_FLAG]),
    );
    let reply = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Background"),
            "RequestBackground",
            &("", options),
        )
        .await
        .map_err(|_| "This desktop doesn't offer a way to start apps at login.".to_string())?;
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
    match tokio::time::timeout(PORTAL_WAIT, next(&mut responses)).await {
        Ok(Some(message)) => {
            let (code, results): (u32, HashMap<String, OwnedValue>) = message
                .body()
                .deserialize()
                .map_err(|error| error.to_string())?;
            let granted = results
                .get("autostart")
                .and_then(|value| bool::try_from(value.clone()).ok())
                .unwrap_or(false);
            Ok(code == 0 && (granted || !on))
        }
        Ok(None) => Err("Your desktop closed the login permission request.".into()),
        Err(_) => Err("Your desktop didn't answer the login permission request in time.".into()),
    }
}

#[cfg(target_os = "linux")]
pub async fn set_for(app_id: &str, command_name: &str, on: bool) -> Result<bool, String> {
    if in_flatpak() {
        return ask_portal_for(command_name, on).await;
    }
    let home = config_home().ok_or("Couldn't find your settings folder.")?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    set_file_for(&home, app_id, &executable.to_string_lossy(), on)
        .map_err(|error| error.to_string())?;
    Ok(true)
}

#[cfg(target_os = "linux")]
pub async fn set(on: bool) -> Result<bool, String> {
    set_for(APP_ID, "soundscape-desktop", on).await
}

pub fn run_value(executable: &str) -> String {
    format!("\"{}\" {BACKGROUND_FLAG}", executable.replace('"', ""))
}

#[cfg(target_os = "windows")]
const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(target_os = "windows")]
const RUN_VALUE_NAME: &str = "Soundscape";

#[cfg(target_os = "windows")]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
pub async fn set_for(_app_id: &str, value_name: &str, on: bool) -> Result<bool, String> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegCreateKeyExW,
        RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    };

    let subkey = wide(RUN_SUBKEY);
    let value_name = wide(value_name);
    if on {
        let executable = std::env::current_exe().map_err(|error| error.to_string())?;
        let command = run_value(&executable.to_string_lossy());
        let data = wide(&command);
        let byte_len = u32::try_from(data.len().saturating_mul(std::mem::size_of::<u16>()))
            .map_err(|_| "Autostart path is too long.".to_string())?;
        let mut key: HKEY = std::ptr::null_mut();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut key,
                std::ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS || key.is_null() {
            return Err(format!("RegCreateKeyExW failed ({status})"));
        }
        let wrote = unsafe {
            let result = RegSetValueExW(
                key,
                value_name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                byte_len,
            );
            RegCloseKey(key);
            result
        };
        if wrote == ERROR_SUCCESS {
            Ok(true)
        } else {
            Err(format!("RegSetValueExW failed ({wrote})"))
        }
    } else {
        let mut key: HKEY = std::ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut key,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(true);
        }
        if status != ERROR_SUCCESS || key.is_null() {
            return Err(format!("RegOpenKeyExW failed ({status})"));
        }
        let deleted = unsafe {
            let result = RegDeleteValueW(key, value_name.as_ptr());
            RegCloseKey(key);
            result
        };
        if deleted == ERROR_SUCCESS || deleted == ERROR_FILE_NOT_FOUND {
            Ok(true)
        } else {
            Err(format!("RegDeleteValueW failed ({deleted})"))
        }
    }
}

#[cfg(target_os = "windows")]
pub async fn set(on: bool) -> Result<bool, String> {
    set_for(APP_ID, RUN_VALUE_NAME, on).await
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn set_for(_app_id: &str, _name: &str, _on: bool) -> Result<bool, String> {
    Err("Starting at login isn't supported on this system.".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn set(_on: bool) -> Result<bool, String> {
    Err("Starting at login isn't supported on this system.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_windows_autostart_command() {
        assert_eq!(
            run_value(r"C:\Users\me\AppData\Local\Programs\Soundscape\soundscape-desktop.exe"),
            r#""C:\Users\me\AppData\Local\Programs\Soundscape\soundscape-desktop.exe" --background"#
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn predicts_portal_request_path_from_unique_name() {
        assert_eq!(
            request_path(":1.42", "soundscape_7_0"),
            "/org/freedesktop/portal/desktop/request/1_42/soundscape_7_0"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn writes_a_login_entry_that_starts_hidden() {
        let entry = desktop_entry("/home/me/My Apps/soundscape-desktop");
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("\nExec=\"/home/me/My Apps/soundscape-desktop\" --background\n"));
        assert!(entry.contains("\nIcon=io.github.novakr12.SoundscapeDesktop\n"));
        assert!(desktop_entry("/odd/$name\"x").contains(r#"Exec="/odd/\$name\"x" --background"#));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn adds_and_removes_the_entry() {
        let home = std::env::temp_dir().join(format!(
            "soundscape-desktop-autostart-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&home);
        set_file(&home, "/usr/bin/soundscape-desktop", true).unwrap();
        assert!(
            fs::read_to_string(entry_path(&home))
                .unwrap()
                .contains("Exec=\"/usr/bin/soundscape-desktop\" --background")
        );
        set_file(&home, "/usr/bin/soundscape-desktop", false).unwrap();
        assert!(!entry_path(&home).exists());
        set_file(&home, "/usr/bin/soundscape-desktop", false).unwrap();
        let _ = fs::remove_dir_all(&home);
    }
}
