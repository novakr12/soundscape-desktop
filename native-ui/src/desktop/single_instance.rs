use super::*;

pub(super) static WAKE_TX: OnceLock<Mutex<Option<Sender<DesktopAction>>>> = OnceLock::new();

pub(super) fn wake_slot() -> &'static Mutex<Option<Sender<DesktopAction>>> {
    WAKE_TX.get_or_init(|| Mutex::new(None))
}

pub struct PrimaryInstance {
    pub(super) guard: Option<Guard>,
}

impl Drop for PrimaryInstance {
    fn drop(&mut self) {
        if let Some(guard) = self.guard.take() {
            soundscape_core::host::async_runtime::block_on(async move {
                #[cfg(target_os = "linux")]
                instance::release_named(guard, INSTANCE_BUS).await;
                #[cfg(target_os = "windows")]
                instance::release_named(guard).await;
                #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                instance::release_named(guard, "").await;
            });
        }
    }
}

pub fn try_claim_primary() -> Option<PrimaryInstance> {
    let show: instance::Wanted = Box::new(|| {
        if let Some(tx) = wake_slot().locked().as_ref() {
            let _ = tx.send(DesktopAction::ShowWindow);
        }
    });
    soundscape_core::host::async_runtime::block_on(async move {
        #[cfg(target_os = "linux")]
        let claimed = instance::claim_named(INSTANCE_BUS, INSTANCE_PATH, show).await;
        #[cfg(target_os = "windows")]
        let claimed = instance::claim_named(INSTANCE_MUTEX, INSTANCE_PIPE, show).await;
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        let claimed = instance::claim_named("", "", show).await;

        match claimed {
            Claim::First(guard) => Some(PrimaryInstance { guard }),
            Claim::Running(remote) => {
                #[cfg(target_os = "linux")]
                let _ = instance::wake_named(&remote, INSTANCE_BUS, INSTANCE_PATH).await;
                #[cfg(target_os = "windows")]
                let _ = {
                    let _ = remote;
                    instance::wake_named(INSTANCE_PIPE).await
                };
                #[cfg(not(any(target_os = "linux", target_os = "windows")))]
                let _ = instance::wake_named(&remote, "", "").await;
                None
            }
        }
    })
}
