use super::*;

pub use soundscape_protocol::device::{is_device_id, new_device_id, seed};

pub fn device_id(app: &AppHandle) -> String {
    let state = app.state::<AppState>();
    if let Some(id) = state.config().device_id.filter(|id| is_device_id(id)) {
        return id;
    }
    let id = new_device_id(seed());
    state.update(|config| config.device_id = Some(id.clone()));
    id
}

pub fn device_name() -> String {
    crate::server::device_name()
}
