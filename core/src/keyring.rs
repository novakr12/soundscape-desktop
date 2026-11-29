use crate::config::Config;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
const WAIT: Duration = Duration::from_secs(10);
#[cfg(target_os = "linux")]
const LABEL: &str = "Soundscape server login";

#[cfg(target_os = "linux")]
fn attributes() -> [(&'static str, &'static str); 2] {
    [("application", crate::IDENTIFIER), ("kind", "server-token")]
}

#[cfg(target_os = "linux")]
async fn opened() -> Result<oo7::Keyring, String> {
    let keyring = oo7::Keyring::new()
        .await
        .map_err(|error| error.to_string())?;
    keyring.unlock().await.map_err(|error| error.to_string())?;
    Ok(keyring)
}

#[cfg(target_os = "linux")]
pub async fn read() -> Result<Option<String>, String> {
    tokio::time::timeout(WAIT, async {
        let keyring = opened().await?;
        let items = keyring
            .search_items(&attributes())
            .await
            .map_err(|error| error.to_string())?;
        let Some(item) = items.first() else {
            return Ok(None);
        };
        item.unlock().await.map_err(|error| error.to_string())?;
        let secret = item.secret().await.map_err(|error| error.to_string())?;
        let token = String::from_utf8(secret.to_vec()).map_err(|error| error.to_string())?;
        Ok(Some(token).filter(|token| !token.is_empty()))
    })
    .await
    .map_err(|_| "the keyring didn't answer".to_string())?
}

#[cfg(target_os = "linux")]
pub async fn write(token: Option<String>) -> Result<(), String> {
    tokio::time::timeout(WAIT, async {
        let keyring = opened().await?;
        match token {
            Some(token) => keyring
                .create_item(LABEL, &attributes(), token.as_str(), true)
                .await
                .map_err(|error| error.to_string()),
            None => keyring
                .delete(&attributes())
                .await
                .map_err(|error| error.to_string()),
        }
    })
    .await
    .map_err(|_| "the keyring didn't answer".to_string())?
}

pub const WINDOWS_TARGET: &str = "io.github.novakr12.SoundscapeDesktop:server-token";

#[cfg(target_os = "windows")]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
pub async fn read() -> Result<Option<String>, String> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::{
        CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
    };

    let target = wide(WINDOWS_TARGET);
    let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();
    let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
    if ok == 0 {
        let error = unsafe { GetLastError() };
        if error == ERROR_NOT_FOUND {
            return Ok(None);
        }
        return Err(format!("CredReadW failed ({error})"));
    }
    if cred_ptr.is_null() {
        return Ok(None);
    }
    let bytes = unsafe {
        let cred = &*cred_ptr;
        let slice = if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
        };
        let copied = slice.to_vec();
        CredFree(cred_ptr.cast());
        copied
    };
    let token = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    Ok(Some(token).filter(|token| !token.is_empty()))
}

#[cfg(target_os = "windows")]
pub async fn write(token: Option<String>) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_NOT_FOUND};
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    let mut target = wide(WINDOWS_TARGET);
    match token {
        Some(token) => {
            let mut user = wide("soundscape");
            let mut blob = token.into_bytes();
            let size = u32::try_from(blob.len()).map_err(|_| {
                "Server token is too large for Windows Credential Manager.".to_string()
            })?;
            let mut cred: CREDENTIALW = unsafe { std::mem::zeroed() };
            cred.Type = CRED_TYPE_GENERIC;
            cred.TargetName = target.as_mut_ptr();
            cred.UserName = user.as_mut_ptr();
            cred.CredentialBlobSize = size;
            cred.CredentialBlob = blob.as_mut_ptr();
            cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
            let ok = unsafe { CredWriteW(&cred, 0) };
            if ok == 0 {
                let error = unsafe { GetLastError() };
                Err(format!("CredWriteW failed ({error})"))
            } else {
                Ok(())
            }
        }
        None => {
            let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
            if ok == 0 {
                let error = unsafe { GetLastError() };
                if error == ERROR_NOT_FOUND {
                    return Ok(());
                }
                return Err(format!("CredDeleteW failed ({error})"));
            }
            Ok(())
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn read() -> Result<Option<String>, String> {
    Err("Keyring storage isn't supported on this system.".into())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn write(_token: Option<String>) -> Result<(), String> {
    Err("Keyring storage isn't supported on this system.".into())
}

pub fn for_disk(config: &Config, in_keyring: bool) -> Config {
    let mut copy = config.clone();
    if in_keyring {
        copy.token = None;
    }
    copy
}

pub fn save(config: &Config, dir: &Path, in_keyring: bool) {
    if let Err(error) = for_disk(config, in_keyring).save(dir) {
        eprintln!("Couldn't save settings: {error}");
    }
}

pub async fn settle(dir: &Path, mut config: Config) -> (Config, bool) {
    match read().await {
        Ok(Some(token)) => {
            let had_file_token = config.token.is_some();
            config.token = Some(token);
            if had_file_token {
                save(&config, dir, true);
            }
            (config, true)
        }
        Ok(None) => match config.token.clone() {
            Some(token) => match write(Some(token)).await {
                Ok(()) => {
                    save(&config, dir, true);
                    (config, true)
                }
                Err(error) => {
                    eprintln!("Keeping the login in the settings file: {error}");
                    (config, false)
                }
            },
            None => (config, true),
        },
        Err(error) => {
            eprintln!("No keyring, keeping the login in the settings file: {error}");
            (config, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_the_token_out_of_the_file_only_when_the_keyring_has_it() {
        let config = Config {
            server: Some("https://music.example.com/".into()),
            token: Some("secret".into()),
            ..Config::default()
        };
        assert_eq!(for_disk(&config, true).token, None);
        assert_eq!(for_disk(&config, true).server, config.server);
        assert_eq!(for_disk(&config, false).token.as_deref(), Some("secret"));
    }
}
