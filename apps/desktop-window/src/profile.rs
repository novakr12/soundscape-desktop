use soundscape_protocol::Start;
use std::path::PathBuf;

pub use soundscape_protocol::wants;

pub struct Profile {
    pub cpu_rendering: bool,
    pub dark: bool,
    pub storage: Option<PathBuf>,
    pub show_fps: bool,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn data_dir(data_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    data_home
        .filter(|dir| dir.is_absolute())
        .or_else(|| home.map(|home| home.join(".local/share")))
}

pub fn storage_dir(data_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    data_dir(data_home, home).map(|dir| dir.join(soundscape_protocol::IDENTIFIER).join("webkit"))
}

pub fn from_start(start: &Start) -> Profile {
    let data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let storage = storage_dir(data_home, home());
    let dark =
        soundscape_protocol::theme::chosen_dark(std::env::var("SOUNDSCAPE_THEME").ok().as_deref())
            .unwrap_or(start.dark);
    Profile {
        cpu_rendering: start.cpu_rendering,
        dark,
        storage,
        show_fps: wants(std::env::var("SOUNDSCAPE_SHOW_FPS").ok().as_deref()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soundscape_protocol::server_from;

    #[test]
    fn prefers_the_given_server() {
        assert_eq!(
            server_from(Some(" https://a.example/ "), Some("https://b.example/"))
                .unwrap()
                .as_str(),
            "https://a.example/"
        );
        assert_eq!(
            server_from(None, Some("http://b.example:3000"))
                .unwrap()
                .as_str(),
            "http://b.example:3000/"
        );
        assert!(server_from(Some("file:///etc"), None).is_none());
        assert!(server_from(None, None).is_none());
    }

    #[test]
    fn keeps_its_own_storage() {
        assert_eq!(
            storage_dir(None, Some("/h".into())),
            Some(PathBuf::from(
                "/h/.local/share/io.github.novakr12.SoundscapeDesktop/webkit"
            ))
        );
        assert_eq!(
            storage_dir(Some("/d".into()), Some("/h".into())),
            Some(PathBuf::from(
                "/d/io.github.novakr12.SoundscapeDesktop/webkit"
            ))
        );
        assert_eq!(
            storage_dir(Some("relative".into()), Some("/h".into())),
            Some(PathBuf::from(
                "/h/.local/share/io.github.novakr12.SoundscapeDesktop/webkit"
            ))
        );
        assert!(wants(Some("1")));
        assert!(!wants(Some("0")));
        assert!(!wants(None));
    }
}
