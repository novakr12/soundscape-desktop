use super::*;

/// Takes requests to show the window, and keeps one made before the app is ready for it.
#[derive(Default)]
pub(super) struct WakeSlot {
    tx: Option<Sender<DesktopAction>>,
    show_pending: bool,
}

impl WakeSlot {
    pub(super) fn show(&mut self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(DesktopAction::ShowWindow);
        } else {
            self.show_pending = true;
        }
    }

    pub(super) fn connect(&mut self, tx: Sender<DesktopAction>) {
        self.tx = Some(tx);
        if std::mem::take(&mut self.show_pending) {
            self.show();
        }
    }

    pub(super) fn disconnect(&mut self) {
        self.tx = None;
    }
}

static WAKE: Mutex<WakeSlot> = Mutex::new(WakeSlot {
    tx: None,
    show_pending: false,
});

pub(super) fn wake_slot() -> &'static Mutex<WakeSlot> {
    &WAKE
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
    let show: instance::Wanted = Box::new(|| wake_slot().locked().show());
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
