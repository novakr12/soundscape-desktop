use super::*;

#[cfg(any(target_os = "windows", test))]
pub(super) const WINDOWS_EPOCH_OFFSET_100NS: i64 = 116_444_736_000_000_000;

pub fn smtc_is_self(aumid: &str) -> bool {
    let lower = aumid.trim().to_ascii_lowercase();
    lower.contains("io.github.novakr12.soundscapedesktop")
        || lower.contains("io.github.novakr12.soundscapenative")
        || lower.contains("soundscape-desktop")
        || lower.contains("soundscape-native")
        || lower.contains("soundscape-window")
}

fn is_firefox_install_hash(raw: &str, lower: &str) -> bool {
    !raw.contains(['\\', '/', '!', '.'])
        && lower.len() == 16
        && lower.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn smtc_identity(aumid: &str) -> Option<(String, String)> {
    let raw = aumid.trim();
    if raw.is_empty() || smtc_is_self(raw) {
        return None;
    }
    let tail = raw.rsplit(['\\', '/']).next().unwrap_or(raw);
    let pkg_part = tail.split('!').next().unwrap_or(tail);
    let without_hash = if tail.contains('!') {
        pkg_part.split('_').next().unwrap_or(pkg_part)
    } else {
        pkg_part
    };
    let base = without_hash
        .len()
        .checked_sub(4)
        .filter(|&split| split > 0 && without_hash.is_char_boundary(split))
        .filter(|&split| without_hash[split..].eq_ignore_ascii_case(".exe"))
        .map_or(without_hash, |split| &without_hash[..split]);
    let lower = base.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    let known = match lower.as_str() {
        "308046b0af4a39cb" | "e7cf176e110c211b" | "6f193ccc56814779" => {
            Some(("firefox", "Firefox"))
        }
        _ if is_firefox_install_hash(raw, &lower)
            || lower.starts_with("firefox")
            || lower.starts_with("mozilla.firefox")
            || lower.starts_with("mozillafirefox") =>
        {
            Some(("firefox", "Firefox"))
        }
        "chrome" | "google.chrome" | "googlechrome" => Some(("chrome", "Chrome")),
        _ if lower.starts_with("chrome.") => Some(("chrome", "Chrome")),
        "msedge" => Some(("msedge", "Microsoft Edge")),
        _ if lower.starts_with("msedge.") || lower.starts_with("microsoft.microsoftedge") => {
            Some(("msedge", "Microsoft Edge"))
        }
        "brave" | "bravesoftware.brave" => Some(("brave", "Brave")),
        _ if lower.starts_with("brave.") => Some(("brave", "Brave")),
        "opera" | "operabeta" | "operadeveloper" => Some(("opera", "Opera")),
        _ if lower.starts_with("opera.")
            || lower.starts_with("operasoftware.")
            || lower.starts_with("operagx")
            || lower.starts_with("operastable")
            || lower.starts_with("operawebbrowser") =>
        {
            Some(("opera", "Opera"))
        }
        "vivaldi" => Some(("vivaldi", "Vivaldi")),
        _ if lower.starts_with("vivaldi.") => Some(("vivaldi", "Vivaldi")),
        "zen" | "zenbrowser" => Some(("zen", "Zen")),
        _ if lower.starts_with("zen.") => Some(("zen", "Zen")),
        "librewolf" => Some(("librewolf", "LibreWolf")),
        _ if lower.starts_with("librewolf.") => Some(("librewolf", "LibreWolf")),
        "waterfox" => Some(("waterfox", "Waterfox")),
        _ if lower.starts_with("waterfox.") => Some(("waterfox", "Waterfox")),
        "floorp" => Some(("floorp", "Floorp")),
        _ if lower.starts_with("floorp.") => Some(("floorp", "Floorp")),
        "arc" | "thebrowsercompany.arc" => Some(("arc", "Arc")),
        "spotify" | "spotifyab.spotifymusic" => Some(("spotify", "Spotify")),
        _ if lower.starts_with("appleinc.applemusic") || lower == "applemusic" => {
            Some(("applemusic", "Apple Music"))
        }
        "microsoft.zunemusic" => Some(("mediaplayer", "Media Player")),
        "foobar2000" => Some(("foobar2000", "foobar2000")),
        _ if lower.starts_with("foobar2000.") => Some(("foobar2000", "foobar2000")),
        "musicbee" => Some(("musicbee", "MusicBee")),
        "vlc" => Some(("vlc", "VLC")),
        "tidal" => Some(("tidal", "TIDAL")),
        _ if lower.starts_with("tidal.") => Some(("tidal", "TIDAL")),
        "itunes" => Some(("itunes", "iTunes")),
        _ if lower.starts_with("appleinc.itunes") => Some(("itunes", "iTunes")),
        "aimp" => Some(("aimp", "AIMP")),
        _ if lower.starts_with("dopamine") => Some(("dopamine", "Dopamine")),
        "mpv" | "mpv.net" => Some(("mpv", "mpv")),
        _ => None,
    };
    if let Some((id, name)) = known {
        return Some((id.to_string(), name.to_string()));
    }
    let label = base
        .rsplit('.')
        .next()
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .unwrap_or_else(|| base.trim());
    let id: String = label
        .to_ascii_lowercase()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-' || *ch == '_')
        .collect();
    if id.is_empty() || IGNORED.contains(&id.as_str()) {
        return None;
    }
    Some((id, label.to_string()))
}

pub fn smtc_length_ms(start_100ns: i64, end_100ns: i64) -> Option<u64> {
    let length = end_100ns.checked_sub(start_100ns)?;
    (length > 0).then_some((length / 10_000) as u64)
}

pub fn smtc_position_ms(
    start_100ns: i64,
    end_100ns: i64,
    position_100ns: i64,
    last_updated_100ns: i64,
    now_100ns: i64,
    playing: bool,
) -> Option<u64> {
    let mut rel = position_100ns.saturating_sub(start_100ns).max(0);
    if playing && last_updated_100ns > 0 && now_100ns > last_updated_100ns {
        let elapsed = (now_100ns - last_updated_100ns).min(6 * 3600 * 10_000_000);
        rel = rel.saturating_add(elapsed);
    }
    if end_100ns > start_100ns {
        rel = rel.min(end_100ns - start_100ns);
    }
    Some((rel / 10_000) as u64)
}

#[cfg(any(target_os = "windows", test))]
pub fn windows_filetime_now_100ns() -> i64 {
    let since_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let unix_100ns = i64::try_from(since_unix.as_nanos() / 100).unwrap_or(0);
    WINDOWS_EPOCH_OFFSET_100NS.saturating_add(unix_100ns)
}
