#[cfg(windows)]
fn parse_packed_version(version: &str) -> Option<u64> {
    let clean = version.trim().trim_start_matches(['v', 'V']);
    let clean = clean.split(['-', '+']).next()?;
    let mut parts = [0u16; 4];
    let mut count = 0usize;
    for part in clean.split('.') {
        if count >= 4 {
            return None;
        }
        parts[count] = part.parse::<u16>().ok()?;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    Some(
        (u64::from(parts[0]) << 48)
            | (u64::from(parts[1]) << 32)
            | (u64::from(parts[2]) << 16)
            | u64::from(parts[3]),
    )
}

fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-env-changed=SOUNDSCAPE_VERSION");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../icons/icon.ico");
        if let Some(version) = std::env::var("SOUNDSCAPE_VERSION")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
        {
            res.set("FileVersion", &version);
            res.set("ProductVersion", &version);
            if let Some(packed) = parse_packed_version(&version) {
                res.set_version_info(winresource::VersionInfo::FILEVERSION, packed);
                res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed);
            }
        }
        if let Err(error) = res.compile() {
            panic!("Failed to embed Windows icon resource: {error}");
        }
    }
}
