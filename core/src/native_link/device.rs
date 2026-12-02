use super::*;

pub fn is_device_id(text: &str) -> bool {
    (8..=64).contains(&text.len())
        && text
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_' || letter == '-')
}

pub fn new_device_id(seed: u128) -> String {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut left = seed;
    (0..20)
        .map(|_| {
            let letter = LETTERS[(left % LETTERS.len() as u128) as usize] as char;
            left /= LETTERS.len() as u128;
            letter
        })
        .collect()
}

pub(super) fn seed() -> u128 {
    use std::hash::{BuildHasher, Hasher};
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_nanos())
        .unwrap_or(0);
    let mut first = std::collections::hash_map::RandomState::new().build_hasher();
    first.write_u128(time);
    first.write_u32(std::process::id());
    let mut second = std::collections::hash_map::RandomState::new().build_hasher();
    second.write_u64(first.finish());
    (u128::from(first.finish()) << 64) | u128::from(second.finish())
}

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
