#[cfg(target_os = "linux")]
use crate::host::async_runtime;
#[cfg(target_os = "linux")]
use futures_util::StreamExt;
use soundscape_protocol::Locked;
use std::sync::{Mutex, OnceLock};
use tokio::sync::watch;
#[cfg(target_os = "linux")]
use zbus::Proxy;
#[cfg(target_os = "linux")]
use zbus::{OwnedVariant, Variant};

pub use soundscape_protocol::theme::{chosen_dark, from_scheme_dark};

pub fn from_apps_use_light_theme(value: u32) -> bool {
    value == 0
}

#[cfg(target_os = "linux")]
pub(crate) const DESTINATION: &str = "org.freedesktop.portal.Desktop";
#[cfg(target_os = "linux")]
pub(crate) const PATH: &str = "/org/freedesktop/portal/desktop";
#[cfg(target_os = "linux")]
pub(crate) const INTERFACE: &str = "org.freedesktop.portal.Settings";
#[cfg(target_os = "linux")]
const NAMESPACE: &str = "org.freedesktop.appearance";
#[cfg(target_os = "linux")]
const KEY: &str = "color-scheme";

#[derive(Clone, Copy, Default)]
struct ThemeState {
    preference: Option<bool>,
    portal: Option<bool>,
}

static STATE: Mutex<ThemeState> = Mutex::new(ThemeState {
    preference: None,
    portal: None,
});
static SENDER: OnceLock<watch::Sender<Option<bool>>> = OnceLock::new();
static WATCHER: OnceLock<()> = OnceLock::new();

fn env_dark() -> Option<bool> {
    chosen_dark(std::env::var("SOUNDSCAPE_THEME").ok().as_deref())
}

fn resolve_dark(env: Option<bool>, preference: Option<bool>, portal: Option<bool>) -> Option<bool> {
    env.or(preference).or(portal)
}

fn state_lock() -> std::sync::MutexGuard<'static, ThemeState> {
    STATE.locked()
}

#[cfg(target_os = "linux")]
pub fn scheme(value: &Variant) -> Option<u32> {
    match value {
        Variant::U32(scheme) => Some(*scheme),
        Variant::Variant(inner) => scheme(inner),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
async fn read(proxy: &Proxy<'_>) -> Option<bool> {
    let current = match proxy
        .call::<_, _, OwnedVariant>("ReadOne", &(NAMESPACE, KEY))
        .await
    {
        Ok(value) => Ok(value),
        Err(_) => {
            proxy
                .call::<_, _, OwnedVariant>("Read", &(NAMESPACE, KEY))
                .await
        }
    };
    current
        .ok()
        .as_deref()
        .and_then(scheme)
        .map(from_scheme_dark)
}

#[cfg(target_os = "windows")]
fn read_windows_dark() -> Option<bool> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let value_name: Vec<u16> = "AppsUseLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then(|| from_apps_use_light_theme(data))
}

#[cfg(target_os = "linux")]
pub async fn current_dark() -> Option<bool> {
    let env = env_dark();
    let cached = {
        let state = state_lock();
        resolve_dark(env, state.preference, state.portal)
    };
    if let Some(dark) = cached {
        return Some(dark);
    }
    let connection = crate::bus::session().await.ok()?;
    let proxy = Proxy::new(&connection, DESTINATION, PATH, INTERFACE)
        .await
        .ok()?;
    let found = read(&proxy).await?;
    publish_portal(found);
    let state = state_lock();
    resolve_dark(env_dark(), state.preference, state.portal)
}

#[cfg(target_os = "windows")]
pub async fn current_dark() -> Option<bool> {
    let env = env_dark();
    let cached = {
        let state = state_lock();
        resolve_dark(env, state.preference, state.portal)
    };
    if let Some(dark) = cached {
        return Some(dark);
    }
    let found = read_windows_dark()?;
    publish_portal(found);
    let state = state_lock();
    resolve_dark(env_dark(), state.preference, state.portal)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn current_dark() -> Option<bool> {
    let state = state_lock();
    resolve_dark(env_dark(), state.preference, state.portal)
}

fn sender() -> &'static watch::Sender<Option<bool>> {
    SENDER.get_or_init(|| {
        let state = state_lock();
        let initial = resolve_dark(env_dark(), state.preference, state.portal);
        let (tx, _) = watch::channel(initial);
        tx
    })
}

fn emit(dark: bool) {
    sender().send_if_modified(|current| {
        if *current == Some(dark) {
            false
        } else {
            *current = Some(dark);
            true
        }
    });
}

fn publish_portal(dark: bool) {
    let resolved = {
        let mut state = state_lock();
        state.portal = Some(dark);
        resolve_dark(env_dark(), state.preference, state.portal)
    };
    if let Some(dark) = resolved {
        emit(dark);
    }
}

pub fn set_preference(choice: Option<&str>) {
    let env = env_dark();
    let resolved = {
        let mut state = state_lock();
        state.preference = chosen_dark(choice);
        resolve_dark(env, state.preference, state.portal)
    };
    if let Some(dark) = resolved {
        emit(dark);
    } else if env.is_none() {
        ensure_portal_watcher();
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn ensure_portal_watcher() {
    WATCHER.get_or_init(|| {
        async_runtime::spawn(async {
            let Ok(connection) = crate::bus::session().await else {
                return;
            };
            let Ok(proxy) = Proxy::new(&connection, DESTINATION, PATH, INTERFACE).await else {
                return;
            };
            if let Some(found) = read(&proxy).await {
                publish_portal(found);
            }
            let Ok(mut changes) = proxy.receive_signal("SettingChanged").await else {
                return;
            };
            while let Some(change) = changes.next().await {
                let Ok((namespace, key, value)) = change
                    .body()
                    .deserialize::<(String, String, OwnedVariant)>()
                else {
                    continue;
                };
                if namespace == NAMESPACE && key == KEY {
                    if let Some(found) = scheme(&value) {
                        publish_portal(from_scheme_dark(found));
                    }
                } else if crate::font::is_font_setting(&namespace, &key) {
                    crate::font::refresh_from_portal(&proxy).await;
                }
            }
        });
    });
}

#[cfg(target_os = "windows")]
pub(crate) fn ensure_portal_watcher() {
    WATCHER.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("soundscape-theme".into())
            .spawn(|| {
                use windows_sys::Win32::Foundation::{ERROR_SUCCESS, FALSE};
                use windows_sys::Win32::System::Registry::{
                    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, RegCloseKey,
                    RegNotifyChangeKeyValue, RegOpenKeyExW,
                };

                if let Some(found) = read_windows_dark() {
                    publish_portal(found);
                }
                let subkey: Vec<u16> =
                    "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
                        .encode_utf16()
                        .collect();
                let mut key: HKEY = std::ptr::null_mut();
                let status = unsafe {
                    RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut key)
                };
                if status != ERROR_SUCCESS || key.is_null() {
                    return;
                }
                loop {
                    let wait = unsafe {
                        RegNotifyChangeKeyValue(
                            key,
                            FALSE,
                            REG_NOTIFY_CHANGE_LAST_SET,
                            std::ptr::null_mut(),
                            FALSE,
                        )
                    };
                    if wait != ERROR_SUCCESS {
                        break;
                    }
                    if let Some(found) = read_windows_dark() {
                        publish_portal(found);
                    }
                }
                unsafe {
                    RegCloseKey(key);
                }
            });
    });
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub(crate) fn ensure_portal_watcher() {}

pub fn subscribe() -> watch::Receiver<Option<bool>> {
    let rx = sender().subscribe();
    ensure_portal_watcher();
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_the_portal_color_scheme() {
        assert!(from_scheme_dark(1));
        assert!(!from_scheme_dark(2));
        assert!(!from_scheme_dark(0));
        assert!(from_apps_use_light_theme(0));
        assert!(!from_apps_use_light_theme(1));
        assert_eq!(chosen_dark(Some("dark")), Some(true));
        assert_eq!(chosen_dark(Some(" light ")), Some(false));
        assert_eq!(chosen_dark(Some("auto")), None);
        #[cfg(target_os = "linux")]
        {
            assert_eq!(scheme(&Variant::U32(1)), Some(1));
            assert_eq!(
                scheme(&Variant::Variant(Box::new(Variant::U32(2)))),
                Some(2)
            );
            assert_eq!(scheme(&Variant::from("dark")), None);
        }
    }

    #[test]
    fn resolves_env_preference_and_portal_precedence() {
        assert_eq!(
            resolve_dark(Some(false), Some(true), Some(true)),
            Some(false)
        );
        assert_eq!(resolve_dark(None, Some(true), Some(false)), Some(true));
        assert_eq!(resolve_dark(None, Some(false), Some(true)), Some(false));
        assert_eq!(resolve_dark(None, None, Some(true)), Some(true));
        assert_eq!(resolve_dark(None, None, Some(false)), Some(false));
        assert_eq!(resolve_dark(None, None, None), None);
    }
}
