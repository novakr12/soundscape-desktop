#[cfg(target_os = "linux")]
use crate::IDENTIFIER;
#[cfg(target_os = "linux")]
use zbus::fdo::{RequestNameFlags, RequestNameReply};
#[cfg(target_os = "linux")]
use zbus::{interface, Connection};

#[cfg(target_os = "linux")]
pub const PATH: &str = "/io/github/novakr12/SoundscapeDesktop";

pub type Wanted = Box<dyn Fn() + Send + Sync>;

#[cfg(target_os = "linux")]
struct Window(Wanted);

#[cfg(target_os = "linux")]
#[interface(name = "io.github.novakr12.SoundscapeDesktop")]
impl Window {
    fn show(&self) {
        (self.0)();
    }
}

#[cfg(target_os = "linux")]
pub struct Guard(Connection);

#[cfg(target_os = "linux")]
pub struct Remote(Connection);

#[cfg(target_os = "windows")]
struct MutexHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
unsafe impl Send for MutexHandle {}

#[cfg(target_os = "windows")]
impl Drop for MutexHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub struct Guard {
    _mutex: MutexHandle,
    stop: std::sync::Arc<tokio::sync::Notify>,
}

#[cfg(target_os = "windows")]
pub struct Remote;

pub enum Claim {
    First(Option<Guard>),
    Running(Remote),
}

#[cfg(target_os = "linux")]
pub async fn claim(show: Wanted) -> Claim {
    let Ok(connection) = crate::bus::session().await else {
        return Claim::First(None);
    };
    if connection
        .object_server()
        .at(PATH, Window(show))
        .await
        .is_err()
    {
        return Claim::First(Some(Guard(connection)));
    }
    match connection
        .request_name_with_flags(IDENTIFIER, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            Claim::Running(Remote(connection))
        }
        _ => Claim::First(Some(Guard(connection))),
    }
}

#[cfg(target_os = "linux")]
pub async fn wake(remote: &Remote) -> bool {
    remote
        .0
        .call_method(Some(IDENTIFIER), PATH, Some(IDENTIFIER), "Show", &())
        .await
        .is_ok()
}

#[cfg(target_os = "linux")]
pub const NATIVE_INTERFACE: &str = "io.github.novakr12.Soundscape.Instance";

#[cfg(target_os = "linux")]
struct NamedWindow(Wanted);

#[cfg(target_os = "linux")]
#[interface(name = "io.github.novakr12.Soundscape.Instance")]
impl NamedWindow {
    fn show(&self) {
        (self.0)();
    }
}

#[cfg(target_os = "linux")]
pub async fn claim_named(bus_name: &'static str, path: &'static str, show: Wanted) -> Claim {
    let Ok(connection) = crate::bus::session().await else {
        return Claim::First(None);
    };
    if connection
        .object_server()
        .at(path, NamedWindow(show))
        .await
        .is_err()
    {
        return Claim::First(Some(Guard(connection)));
    }
    match connection
        .request_name_with_flags(bus_name, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            Claim::Running(Remote(connection))
        }
        _ => Claim::First(Some(Guard(connection))),
    }
}

#[cfg(target_os = "linux")]
pub async fn wake_named(remote: &Remote, bus_name: &str, path: &str) -> bool {
    remote
        .0
        .call_method(Some(bus_name), path, Some(NATIVE_INTERFACE), "Show", &())
        .await
        .is_ok()
}

#[cfg(target_os = "linux")]
pub async fn release_named(guard: Guard, bus_name: &str) {
    let _ = guard.0.release_name(bus_name).await;
}

#[cfg(target_os = "linux")]
pub async fn release(guard: Guard) {
    let _ = guard.0.release_name(IDENTIFIER).await;
}

#[cfg(target_os = "windows")]
const MUTEX_NAME: &str = r"Local\io.github.novakr12.SoundscapeDesktop";
#[cfg(target_os = "windows")]
const PIPE_NAME: &str = r"\\.\pipe\io.github.novakr12.SoundscapeDesktop.wake";

#[cfg(target_os = "windows")]
pub async fn claim(show: Wanted) -> Claim {
    claim_named(MUTEX_NAME, PIPE_NAME, show).await
}

#[cfg(target_os = "windows")]
pub async fn claim_named(mutex_name: &str, pipe_name: &str, show: Wanted) -> Claim {
    use tokio::io::AsyncReadExt;
    use tokio::net::windows::named_pipe::ServerOptions;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, FALSE};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = mutex_name
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), FALSE, name.as_ptr()) };
    if handle.is_null() {
        return Claim::First(None);
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            CloseHandle(handle);
        }
        return Claim::Running(Remote);
    }
    let mutex = MutexHandle(handle);
    let stop = std::sync::Arc::new(tokio::sync::Notify::new());
    let stopped = stop.clone();
    let show: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::from(show);
    let pipe_owned = pipe_name.to_string();
    if let Ok(mut server) = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&pipe_owned)
    {
        crate::host::async_runtime::spawn(async move {
            loop {
                tokio::select! {
                    _ = stopped.notified() => break,
                    connected = server.connect() => {
                        if connected.is_err() {
                            break;
                        }
                        let mut client = server;
                        tokio::spawn(async move {
                            let mut buf = [0u8; 1];
                            let _ = client.read(&mut buf).await;
                        });
                        (show)();
                        match ServerOptions::new().create(&pipe_owned) {
                            Ok(next) => server = next,
                            Err(_) => break,
                        }
                    }
                }
            }
        });
    }
    Claim::First(Some(Guard {
        _mutex: mutex,
        stop,
    }))
}

#[cfg(target_os = "windows")]
pub async fn wake(_remote: &Remote) -> bool {
    wake_named(PIPE_NAME).await
}

#[cfg(target_os = "windows")]
pub async fn wake_named(pipe_name: &str) -> bool {
    use tokio::io::AsyncWriteExt;
    use tokio::net::windows::named_pipe::ClientOptions;

    const ERROR_PIPE_BUSY: i32 = 231;
    for attempt in 0..10 {
        match ClientOptions::new().open(pipe_name) {
            Ok(mut client) => return client.write_all(b"1").await.is_ok(),
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempt < 9 => {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
            Err(_) => return false,
        }
    }
    false
}

#[cfg(target_os = "windows")]
pub async fn release_named(guard: Guard) {
    guard.stop.notify_one();
    drop(guard);
}

#[cfg(target_os = "windows")]
pub async fn release(guard: Guard) {
    release_named(guard).await;
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub struct Guard;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub struct Remote;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn claim(_show: Wanted) -> Claim {
    Claim::First(None)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn claim_named(_id: &str, _path: &str, _show: Wanted) -> Claim {
    Claim::First(None)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn wake(_remote: &Remote) -> bool {
    false
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn wake_named(_remote: &Remote, _id: &str, _path: &str) -> bool {
    false
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn release(_guard: Guard) {}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn release_named(_guard: Guard, _id: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_instance_interface_matches_zbus_convention() {
        #[cfg(target_os = "linux")]
        assert_eq!(NATIVE_INTERFACE, "io.github.novakr12.Soundscape.Instance");
        assert!(matches!(Claim::First(None), Claim::First(None)));
    }
}
