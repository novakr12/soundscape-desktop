use crate::config::Config;
use crate::host::async_runtime::{self, JoinHandle};
use std::path::Path;
use std::pin::Pin;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_secs(15);

pub type LateLogin = Pin<Box<dyn Future<Output = Result<Option<String>, String>> + Send>>;

#[derive(Debug)]
enum Trouble {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Cancelled,
    Other(String),
}

impl Trouble {
    fn into_message(self) -> String {
        match self {
            Trouble::Cancelled => "The keyring wasn't unlocked.".into(),
            Trouble::Other(error) => error,
        }
    }
}

type Answer = Result<Option<String>, Trouble>;

#[cfg(target_os = "linux")]
const LABEL: &str = "Soundscape server login";

#[cfg(target_os = "linux")]
fn attributes() -> [(&'static str, &'static str); 2] {
    [("application", crate::IDENTIFIER), ("kind", "server-token")]
}

#[cfg(target_os = "linux")]
fn trouble(error: oo7::Error) -> Trouble {
    match error {
        oo7::Error::DBus(oo7::dbus::Error::Dismissed) => Trouble::Cancelled,
        error => Trouble::Other(error.to_string()),
    }
}

#[cfg(target_os = "linux")]
async fn opened() -> Result<oo7::Keyring, oo7::Error> {
    let keyring = oo7::Keyring::new().await?;
    keyring.unlock().await?;
    Ok(keyring)
}

#[cfg(target_os = "linux")]
async fn read() -> Answer {
    let keyring = opened().await.map_err(trouble)?;
    let items = keyring.search_items(&attributes()).await.map_err(trouble)?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    item.unlock().await.map_err(trouble)?;
    let secret = item.secret().await.map_err(trouble)?;
    let token =
        String::from_utf8(secret.to_vec()).map_err(|error| Trouble::Other(error.to_string()))?;
    Ok(Some(token).filter(|token| !token.is_empty()))
}

#[cfg(target_os = "linux")]
pub async fn write(token: Option<String>) -> Result<(), String> {
    tokio::time::timeout(WAIT, async {
        let keyring = opened().await.map_err(|error| error.to_string())?;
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
async fn read() -> Answer {
    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
    use windows_sys::Win32::Security::Credentials::{
        CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW,
    };

    let target = wide(WINDOWS_TARGET);
    let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();
    let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
    if ok == 0 {
        let error = unsafe { GetLastError() };
        if error == ERROR_NOT_FOUND {
            return Ok(None);
        }
        return Err(Trouble::Other(format!("CredReadW failed ({error})")));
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
    let token = String::from_utf8(bytes).map_err(|error| Trouble::Other(error.to_string()))?;
    Ok(Some(token).filter(|token| !token.is_empty()))
}

#[cfg(target_os = "windows")]
pub async fn write(token: Option<String>) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredWriteW,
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
async fn read() -> Answer {
    Err(Trouble::Other(
        "Keyring storage isn't supported on this system.".into(),
    ))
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

async fn keep_asking<F: Future<Output = Answer>>(
    mut asked: Option<JoinHandle<Answer>>,
    ask: impl Fn() -> F,
    pause: Duration,
) -> Result<Option<String>, String> {
    loop {
        let answer = match asked.take() {
            Some(asked) => asked
                .await
                .unwrap_or_else(|error| Err(Trouble::Other(error.to_string()))),
            None => ask().await,
        };
        match answer {
            Ok(token) => return Ok(token),
            Err(Trouble::Cancelled) => return Err(Trouble::Cancelled.into_message()),
            Err(Trouble::Other(_)) => tokio::time::sleep(pause).await,
        }
    }
}

pub fn ask_again() -> LateLogin {
    Box::pin(keep_asking(None, read, RETRY))
}

pub async fn settle(dir: &Path, config: Config) -> (Config, bool, Option<LateLogin>) {
    settle_with(dir, config, read, write, WAIT, RETRY).await
}

async fn settle_with<RF, WF>(
    dir: &Path,
    mut config: Config,
    read_keyring: impl Fn() -> RF + Send + 'static,
    write_keyring: impl Fn(Option<String>) -> WF,
    wait: Duration,
    retry: Duration,
) -> (Config, bool, Option<LateLogin>)
where
    RF: Future<Output = Answer> + Send + 'static,
    WF: Future<Output = Result<(), String>>,
{
    if let Some(token) = config.token.clone() {
        let in_keyring = match write_keyring(Some(token)).await {
            Ok(()) => {
                save(&config, dir, true);
                true
            }
            Err(error) => {
                eprintln!("Keeping the login in the settings file: {error}");
                false
            }
        };
        return (config, in_keyring, None);
    }
    let signed_in = config.account().is_some();
    let mut asked = async_runtime::spawn(read_keyring());
    let answer = match tokio::time::timeout(wait, &mut asked).await {
        Ok(answer) => answer.unwrap_or_else(|error| Err(Trouble::Other(error.to_string()))),
        Err(_) => {
            eprintln!("The keyring didn't answer yet.");
            if !signed_in {
                asked.abort();
                return (config, false, None);
            }
            let late: LateLogin = Box::pin(keep_asking(Some(asked), read_keyring, retry));
            return (config, false, Some(late));
        }
    };
    match answer {
        Ok(token) => {
            if signed_in {
                config.token = token;
            } else if token.is_some() {
                let _ = write_keyring(None).await;
            }
            (config, true, None)
        }
        Err(trouble) => {
            let late = signed_in.then(|| match &trouble {
                Trouble::Cancelled => {
                    Box::pin(std::future::ready(Err(Trouble::Cancelled.into_message())))
                        as LateLogin
                }
                Trouble::Other(_) => Box::pin(keep_asking(None, read_keyring, retry)) as LateLogin,
            });
            eprintln!(
                "No keyring, keeping the login in the settings file: {}",
                trouble.into_message()
            );
            (config, false, late)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn a_locked_keyring_is_asked_until_it_opens_or_you_cancel() {
        let asked = AtomicU32::new(0);
        let run = |answers: fn(u32) -> Answer| {
            asked.store(0, Ordering::Relaxed);
            async_runtime::block_on(keep_asking(
                None,
                || std::future::ready(answers(asked.fetch_add(1, Ordering::Relaxed))),
                Duration::from_millis(1),
            ))
        };
        assert_eq!(
            run(|n| match n {
                0 | 1 => Err(Trouble::Other("locked".into())),
                _ => Ok(Some("t".into())),
            }),
            Ok(Some("t".into()))
        );
        assert_eq!(asked.load(Ordering::Relaxed), 3);
        assert!(run(|_| Err(Trouble::Cancelled)).is_err());
        assert_eq!(asked.load(Ordering::Relaxed), 1);
    }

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

    #[test]
    fn signed_out_config_clears_stale_keyring_token_instead_of_signing_back_in() {
        let dir =
            std::env::temp_dir().join(format!("soundscape-keyring-test-{}", std::process::id()));
        let writes: Mutex<Vec<Option<String>>> = Mutex::new(Vec::new());

        // Signed-out config (server kept, user cleared) must not adopt stale token T1.
        let signed_out = Config {
            server: Some("https://music.example.com/".into()),
            user: None,
            token: None,
            ..Config::default()
        };
        let (config, in_keyring, late) = async_runtime::block_on(settle_with(
            &dir,
            signed_out,
            || std::future::ready(Ok(Some("stale-token".into()))),
            |token| {
                writes.lock().unwrap().push(token);
                std::future::ready(Ok(()))
            },
            Duration::from_secs(1),
            Duration::from_millis(10),
        ));
        assert_eq!(config.token, None);
        assert!(!config.connected());
        assert!(in_keyring);
        assert!(late.is_none());
        assert_eq!(*writes.lock().unwrap(), vec![None]);

        // Signed-in config (both server and user present) adopts the keyring token.
        writes.lock().unwrap().clear();
        let signed_in = Config {
            server: Some("https://music.example.com/".into()),
            user: Some("alice".into()),
            token: None,
            ..Config::default()
        };
        let (config, in_keyring, late) = async_runtime::block_on(settle_with(
            &dir,
            signed_in,
            || std::future::ready(Ok(Some("fresh-token".into()))),
            |token| {
                writes.lock().unwrap().push(token);
                std::future::ready(Ok(()))
            },
            Duration::from_secs(1),
            Duration::from_millis(10),
        ));
        assert_eq!(config.token.as_deref(), Some("fresh-token"));
        assert!(config.connected());
        assert!(in_keyring);
        assert!(late.is_none());
        assert!(writes.lock().unwrap().is_empty());
    }
}
