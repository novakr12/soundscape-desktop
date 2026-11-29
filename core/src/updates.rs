use crate::host::{AppHandle, Manager};
use crate::AppState;
use serde::Deserialize;
use std::time::Duration;
use url::Url;

const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const FIRST: Duration = Duration::from_secs(2 * 60);
const LATEST: &str = "https://api.github.com/repos/novakr12/soundscape-desktop/releases/latest";
pub const DOWNLOADS: &str = "https://github.com/novakr12/soundscape-desktop/releases/latest";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

fn parts(version: &str) -> Option<Vec<u64>> {
    let plain = version.trim().trim_start_matches(['v', 'V']);
    let plain = plain.split(['-', '+']).next()?;
    plain
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect()
}

pub fn version_of(release: &Release) -> Option<String> {
    if release.draft || release.prerelease {
        return None;
    }
    parts(&release.tag_name)?;
    Some(
        release
            .tag_name
            .trim()
            .trim_start_matches(['v', 'V'])
            .to_string(),
    )
}

pub fn newer(current: &str, latest: &str) -> bool {
    match (parts(current), parts(latest)) {
        (Some(mut current), Some(mut latest)) => {
            let length = current.len().max(latest.len());
            current.resize(length, 0);
            latest.resize(length, 0);
            latest > current
        }
        _ => false,
    }
}

pub fn should_tell(available: &str, enabled: bool, told: Option<&str>) -> bool {
    enabled && told != Some(available)
}

pub fn menu_text(version: &str) -> String {
    format!("Download Soundscape Desktop {version}…")
}

pub fn menu_text_for(version: &str, self_update: bool) -> String {
    if self_update {
        format!("Install Soundscape Desktop {version}…")
    } else {
        menu_text(version)
    }
}

pub fn menu_label(version: &str) -> String {
    menu_text_for(version, can_self_update())
}

pub fn installer_asset_name(version: &str) -> String {
    format!("soundscape-desktop-{version}-x86_64-setup.exe")
}

pub fn find_installer_assets(release: &Release, version: &str) -> Option<(Url, Url)> {
    let installer_name = installer_asset_name(version);
    let mut installer = None;
    let mut sums = None;
    for asset in &release.assets {
        if asset.name == installer_name {
            let parsed = Url::parse(&asset.browser_download_url).ok()?;
            if parsed.scheme() != "https" {
                return None;
            }
            installer = Some(parsed);
        } else if asset.name == "SHA256SUMS" {
            let parsed = Url::parse(&asset.browser_download_url).ok()?;
            if parsed.scheme() != "https" {
                return None;
            }
            sums = Some(parsed);
        }
    }
    match (installer, sums) {
        (Some(installer), Some(sums)) => Some((installer, sums)),
        _ => None,
    }
}

pub fn parse_sha256sum(sums: &str, filename: &str) -> Option<String> {
    for line in sums.lines() {
        let line = line.trim();
        let Some((hash, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let hash = hash.trim();
        let name = rest.trim_start().trim_start_matches('*');
        if name == filename && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn is_installed_dir(dir: &std::path::Path) -> bool {
    dir.join("unins000.exe").is_file()
}

pub fn can_self_update() -> bool {
    #[cfg(target_os = "windows")]
    {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(is_installed_dir))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

async fn latest() -> Option<Release> {
    crate::server::client()
        .get(LATEST)
        .timeout(std::time::Duration::from_secs(10))
        .header("accept", "application/vnd.github+json")
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json::<Release>()
        .await
        .ok()
}

pub async fn run(app: AppHandle) {
    #[cfg(target_os = "windows")]
    windows_updater::cleanup_old_updates();
    crate::server::poll(app, FIRST, EVERY, |app| async move { check(&app).await }).await;
}

pub async fn check(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state.config().update_notice {
        return;
    }
    let Some(version) = latest().await.as_ref().and_then(version_of) else {
        return;
    };
    if !newer(CURRENT, &version) {
        return;
    }
    if state.set_update(Some(version.clone())) {
        crate::tray::refresh(app);
    }
    let config = state.config();
    if !should_tell(
        &version,
        config.update_notice,
        config.told_update.as_deref(),
    ) {
        return;
    }
    let body = format!(
        "You have {CURRENT}. Choose “{}” in the tray menu to get it.",
        menu_label(&version)
    );
    let title = format!("Soundscape Desktop {version} is out");
    if crate::notify::show(app, &title, &body, crate::notify::Click::Downloads)
        .await
        .is_ok()
    {
        state.update(|config| config.told_update = Some(version));
    }
}

fn open_downloads_page(app: &AppHandle) {
    if let Ok(page) = Url::parse(DOWNLOADS) {
        crate::links::open(app, &page);
    }
}

#[cfg(target_os = "windows")]
mod windows_updater {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};

    const MAX_SUMS_BYTES: u64 = 64 * 1024;
    const MAX_INSTALLER_BYTES: u64 = 256 * 1024 * 1024;
    static UPDATING: AtomicBool = AtomicBool::new(false);

    struct UpdatingGuard;

    impl Drop for UpdatingGuard {
        fn drop(&mut self) {
            UPDATING.store(false, Ordering::Release);
        }
    }

    struct PartGuard(Option<PathBuf>);

    impl PartGuard {
        fn take(&mut self) -> Option<PathBuf> {
            self.0.take()
        }
    }

    impl Drop for PartGuard {
        fn drop(&mut self) {
            if let Some(path) = self.0.take() {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    fn updates_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(crate::IDENTIFIER)
            .join("updates")
    }

    pub fn cleanup_old_updates() {
        let Ok(entries) = std::fs::read_dir(updates_dir()) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    async fn download_and_install(app: AppHandle) -> Result<(), String> {
        let release = latest()
            .await
            .ok_or_else(|| "Couldn't read release metadata.".to_string())?;
        let version =
            version_of(&release).ok_or_else(|| "No valid release version found.".to_string())?;
        if !newer(CURRENT, &version) {
            return Err("Already up to date.".into());
        }
        let filename = installer_asset_name(&version);
        let (installer_url, sums_url) = find_installer_assets(&release, &version)
            .ok_or_else(|| "Release is missing the Windows installer or SHA256SUMS.".to_string())?;

        let sums_response = crate::server::client()
            .get(sums_url)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|error| error.to_string())?
            .error_for_status()
            .map_err(|error| error.to_string())?;
        if sums_response
            .content_length()
            .is_some_and(|size| size > MAX_SUMS_BYTES)
        {
            return Err("SHA256SUMS file is too large.".into());
        }
        let sums_bytes = sums_response
            .bytes()
            .await
            .map_err(|error| error.to_string())?;
        if (sums_bytes.len() as u64) > MAX_SUMS_BYTES {
            return Err("SHA256SUMS file is too large.".into());
        }
        let sums_text =
            String::from_utf8(sums_bytes.to_vec()).map_err(|error| error.to_string())?;
        let expected = parse_sha256sum(&sums_text, &filename)
            .ok_or_else(|| format!("SHA256SUMS didn't list {filename}."))?;

        let _ = crate::notify::show(
            &app,
            &format!("Updating to Soundscape Desktop {version}"),
            "Downloading the verified installer in the background…",
            crate::notify::Click::Window,
        )
        .await;

        let dir = updates_dir();
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let part_path = dir.join(format!("{filename}.part"));
        let final_path = dir.join(&filename);
        let mut part_guard = PartGuard(Some(part_path.clone()));

        let mut file = std::fs::File::create(&part_path).map_err(|error| error.to_string())?;
        let mut response = crate::server::client()
            .get(installer_url)
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .map_err(|error| error.to_string())?
            .error_for_status()
            .map_err(|error| error.to_string())?;
        if response
            .content_length()
            .is_some_and(|size| size > MAX_INSTALLER_BYTES)
        {
            return Err("Installer download is too large.".into());
        }

        let mut hasher = Sha256::new();
        let mut total = 0u64;
        while let Some(chunk) = response.chunk().await.map_err(|error| error.to_string())? {
            total = total.saturating_add(chunk.len() as u64);
            if total > MAX_INSTALLER_BYTES {
                return Err("Installer download exceeded size limit.".into());
            }
            hasher.update(&chunk);
            file.write_all(&chunk).map_err(|error| error.to_string())?;
        }
        file.flush().map_err(|error| error.to_string())?;
        drop(file);

        let actual: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if actual != expected {
            return Err(format!("Installer checksum mismatch for {filename}."));
        }

        let _ = std::fs::remove_file(&final_path);
        let ready_part = part_guard.take().unwrap_or(part_path);
        if let Err(error) = std::fs::rename(&ready_part, &final_path) {
            let _ = std::fs::remove_file(ready_part);
            return Err(error.to_string());
        }

        std::process::Command::new(final_path)
            .args([
                "/SILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/CLOSEAPPLICATIONS",
                "/RELAUNCH=1",
            ])
            .spawn()
            .map_err(|error| error.to_string())?;
        app.exit(0);
        Ok(())
    }

    pub fn open_downloads(app: &AppHandle) {
        if !can_self_update() {
            open_downloads_page(app);
            return;
        }
        if UPDATING.swap(true, Ordering::AcqRel) {
            return;
        }
        let app = app.clone();
        crate::host::async_runtime::spawn(async move {
            let _guard = UpdatingGuard;
            if let Err(error) = download_and_install(app.clone()).await {
                eprintln!("Couldn't install the Soundscape update: {error}");
                open_downloads_page(&app);
            }
        });
    }
}

#[cfg(target_os = "windows")]
pub fn open_downloads(app: &AppHandle) {
    windows_updater::open_downloads(app);
}

#[cfg(not(target_os = "windows"))]
pub fn open_downloads(app: &AppHandle) {
    open_downloads_page(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(json: &str) -> Release {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn compares_versions_number_by_number() {
        assert!(newer("0.6.3", "0.7.0"));
        assert!(newer("0.6.3", "v0.6.10"));
        assert!(newer("0.9.9", "1.0"));
        assert!(!newer("0.6.3", "0.6.3"));
        assert!(!newer("0.6.3", "v0.6.3"));
        assert!(!newer("0.7.0", "0.6.9"));
        assert!(!newer("1.0.0", "1"));
        assert!(!newer("0.6.3", "nightly"));
    }

    #[test]
    fn reads_the_version_from_the_release() {
        let json = r#"{"tag_name":"v0.7.0","name":"0.7.0","html_url":"https://example.com","draft":false,"prerelease":false}"#;
        assert_eq!(version_of(&release(json)).as_deref(), Some("0.7.0"));
        assert_eq!(
            version_of(&release(r#"{"tag_name":"0.8.1"}"#)).as_deref(),
            Some("0.8.1")
        );
        assert_eq!(
            version_of(&release(r#"{"tag_name":"v0.8.0","prerelease":true}"#)),
            None
        );
        assert_eq!(
            version_of(&release(r#"{"tag_name":"v0.8.0","draft":true}"#)),
            None
        );
        assert_eq!(version_of(&release(r#"{"tag_name":"latest"}"#)), None);
    }

    #[test]
    fn tells_about_each_version_once() {
        assert!(should_tell("0.7.0", true, None));
        assert!(should_tell("0.7.1", true, Some("0.7.0")));
        assert!(!should_tell("0.7.0", true, Some("0.7.0")));
        assert!(!should_tell("0.7.0", false, None));
    }

    #[test]
    fn names_the_version_in_the_menu() {
        assert_eq!(menu_text("0.7.0"), "Download Soundscape Desktop 0.7.0…");
        assert_eq!(
            menu_text_for("0.7.0", false),
            "Download Soundscape Desktop 0.7.0…"
        );
        assert_eq!(
            menu_text_for("0.7.0", true),
            "Install Soundscape Desktop 0.7.0…"
        );
    }

    #[test]
    fn finds_verified_windows_installer_assets_and_sums() {
        let asset_name = installer_asset_name("0.17.0");
        assert_eq!(asset_name, "soundscape-desktop-0.17.0-x86_64-setup.exe");

        let rel = Release {
            tag_name: "v0.17.0".into(),
            draft: false,
            prerelease: false,
            assets: vec![
                Asset {
                    name: asset_name.clone(),
                    browser_download_url: format!(
                        "https://github.com/novakr12/soundscape-desktop/releases/download/v0.17.0/{asset_name}"
                    ),
                },
                Asset {
                    name: "SHA256SUMS".into(),
                    browser_download_url:
                        "https://github.com/novakr12/soundscape-desktop/releases/download/v0.17.0/SHA256SUMS"
                            .into(),
                },
            ],
        };
        assert!(find_installer_assets(&rel, "0.17.0").is_some());
        assert!(find_installer_assets(&rel, "0.18.0").is_none());

        let insecure = Release {
            assets: vec![
                Asset {
                    name: asset_name.clone(),
                    browser_download_url: "http://example.com/setup.exe".into(),
                },
                Asset {
                    name: "SHA256SUMS".into(),
                    browser_download_url: "https://example.com/SHA256SUMS".into(),
                },
            ],
            ..rel
        };
        assert!(find_installer_assets(&insecure, "0.17.0").is_none());

        let hash = "a".repeat(64);
        let sums = format!(
            "{hash}  soundscape-desktop-0.17.0-x86_64.flatpak\n{} *{}\n{}",
            "B".repeat(64),
            asset_name,
            "notahash  other.exe"
        );
        assert_eq!(parse_sha256sum(&sums, &asset_name), Some("b".repeat(64)));
        assert_eq!(parse_sha256sum(&sums, "missing.exe"), None);
        assert_eq!(parse_sha256sum(&sums, "other.exe"), None);

        let dir =
            std::env::temp_dir().join(format!("soundscape-update-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_installed_dir(&dir));
        std::fs::write(dir.join("unins000.exe"), b"mz").unwrap();
        assert!(is_installed_dir(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
