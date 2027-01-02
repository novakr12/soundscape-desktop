#[cfg(target_os = "linux")]
use crate::bus::PortalAnswer;
#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use zbus::Variant;

pub const APP_ID: &str = "io.github.novakr12.SoundscapeDesktop";
pub const BACKGROUND_FLAG: &str = "--background";
#[cfg(target_os = "windows")]
const NAME: &str = "Soundscape";
#[cfg(not(target_os = "windows"))]
const NAME: &str = "soundscape-desktop";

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
async fn ask_portal_for(command_name: &str, on: bool) -> Result<bool, String> {
    let answer = crate::bus::ask_portal(
        "soundscape",
        ("org.freedesktop.portal.Background", "RequestBackground"),
        "This desktop doesn't offer a way to start apps at login.",
        |token| {
            let options: HashMap<&str, Variant> = HashMap::from([
                ("handle_token", token),
                (
                    "reason",
                    Variant::from("Keep sending what you play to Soundscape after you log in."),
                ),
                ("autostart", Variant::from(on)),
                (
                    "commandline",
                    Variant::from(vec![command_name, BACKGROUND_FLAG]),
                ),
            ]);
            ("", options)
        },
    )
    .await?;
    match answer {
        PortalAnswer::Given(code, results) => {
            let granted = results
                .get("autostart")
                .and_then(|value| bool::try_from(value.clone()).ok())
                .unwrap_or(false);
            Ok(code == 0 && (granted || !on))
        }
        PortalAnswer::Closed => Err("Your desktop closed the login permission request.".into()),
        PortalAnswer::TimedOut => {
            Err("Your desktop didn't answer the login permission request in time.".into())
        }
    }
}

#[cfg(target_os = "linux")]
pub fn resolve_executable_with(
    exe: &Path,
    command_name: &str,
    search_path: &std::ffi::OsStr,
    exists: impl Fn(&Path) -> bool,
) -> String {
    let text = exe.to_string_lossy();
    // On Linux, replacing a running package binary appends " (deleted)" to /proc/self/exe.
    let cleaned = match text.strip_suffix(" (deleted)") {
        Some(stripped) if exists(Path::new(stripped)) => stripped,
        _ => text.as_ref(),
    };
    let path = Path::new(cleaned);
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    // Nix wrapProgram renames binaries to .<name>-wrapped; a wrapper outside /nix/store survives updates.
    let is_nix_wrapped = (file_name.starts_with('.') && file_name.ends_with("-wrapped"))
        || path.starts_with("/nix/store");
    if is_nix_wrapped && !command_name.is_empty() {
        let wrapper = std::env::split_paths(search_path)
            .filter(|dir| dir.is_absolute() && !dir.starts_with("/nix/store"))
            .map(|dir| dir.join(command_name))
            .chain([path.with_file_name(command_name)])
            .find(|candidate| exists(candidate));
        if let Some(wrapper) = wrapper {
            return wrapper.to_string_lossy().into_owned();
        }
    }
    cleaned.to_string()
}

#[cfg(target_os = "linux")]
pub fn resolve_executable(exe: &Path, command_name: &str) -> String {
    let search_path = std::env::var_os("PATH").unwrap_or_default();
    resolve_executable_with(exe, command_name, &search_path, Path::is_file)
}

#[cfg(target_os = "linux")]
pub fn is_enabled_for(app_id: &str, _command_name: &str) -> Option<bool> {
    if in_flatpak() {
        return None;
    }
    let home = config_home()?;
    Some(entry_path_for(&home, app_id).exists())
}

#[cfg(target_os = "windows")]
pub fn is_enabled_for(_app_id: &str, value_name: &str) -> Option<bool> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_ANY, RegGetValueW};

    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_SUBKEY).as_ptr(),
            wide(value_name).as_ptr(),
            RRF_RT_ANY,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    match status {
        ERROR_SUCCESS => Some(true),
        ERROR_FILE_NOT_FOUND => Some(false),
        _ => None,
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn is_enabled_for(_app_id: &str, _name: &str) -> Option<bool> {
    None
}

pub fn is_enabled() -> Option<bool> {
    is_enabled_for(APP_ID, NAME)
}

#[cfg(target_os = "linux")]
pub async fn set_for(app_id: &str, command_name: &str, on: bool) -> Result<bool, String> {
    if in_flatpak() {
        return ask_portal_for(command_name, on).await;
    }
    let home = config_home().ok_or("Couldn't find your settings folder.")?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let exec = resolve_executable(&executable, command_name);
    set_file_for(&home, app_id, &exec, on).map_err(|error| error.to_string())?;
    Ok(true)
}

pub async fn set(on: bool) -> Result<bool, String> {
    set_for(APP_ID, NAME, on).await
}

pub fn run_value(executable: &str) -> String {
    format!("\"{}\" {BACKGROUND_FLAG}", executable.replace('"', ""))
}

#[cfg(target_os = "windows")]
const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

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

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn set_for(_app_id: &str, _name: &str, _on: bool) -> Result<bool, String> {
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

    #[cfg(target_os = "linux")]
    #[test]
    fn resolves_nix_wrappers_and_deleted_upgraded_binaries() {
        let wrapped = "/nix/store/abc-soundscape/bin/.soundscape-native-wrapped";
        let sibling = "/nix/store/abc-soundscape/bin/soundscape-native";
        let resolve = |exe: &str, files: &[&str]| {
            resolve_executable_with(
                Path::new(exe),
                "soundscape-native",
                "/nix/store/abc-soundscape/bin:bin:/home/me/.nix-profile/bin:/usr/bin".as_ref(),
                |path| files.iter().any(|file| path == Path::new(file)),
            )
        };
        let profile = "/home/me/.nix-profile/bin/soundscape-native";
        assert_eq!(resolve(wrapped, &[sibling, profile]), profile);
        assert_eq!(resolve(sibling, &[sibling, profile]), profile);
        assert_eq!(resolve(wrapped, &[wrapped, sibling]), sibling);
        assert_eq!(resolve(wrapped, &[wrapped]), wrapped);
        let installed = "/usr/bin/soundscape-native";
        assert_eq!(
            resolve("/usr/bin/soundscape-native (deleted)", &[installed]),
            installed
        );
        assert_eq!(resolve(installed, &[installed, profile]), installed);
    }
}
