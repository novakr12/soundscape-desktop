use soundscape_protocol::server::{Navigation, classify};
use soundscape_protocol::setup;
use std::time::Duration;
use url::Url;

pub const HANDLER_NAME: &str = "soundscape";
pub const WINDOW_KEY_PREFIX: &str = "soundscape-window-key ";
pub const COPY_PREFIX: &str = "soundscape-copy ";
const CRASH_AGAIN: Duration = Duration::from_secs(10);
pub const SMOOTH_SCROLL: &str = include_str!("smooth_scroll.js");

pub const LINUX_BRIDGE: &str = r#"(() => {
  if (window.top !== window) return;
  const post = (msg) => {
    try {
      window.webkit?.messageHandlers?.soundscape?.postMessage(String(msg));
    } catch {}
  };
  window.ipc = { postMessage: post };
  window.soundscapeDesktopCopy = (text) => {
    if (typeof text !== "string") return false;
    post("soundscape-copy " + text);
    return true;
  };
  const pushHistory = () => {
    const nav = window.navigation;
    const state = {
      back: Boolean(nav && nav.canGoBack),
      forward: Boolean(nav && nav.canGoForward),
    };
    window.soundscapeDesktopHistory = state;
    window.dispatchEvent(new CustomEvent("soundscape-desktop-history", { detail: state }));
  };
  pushHistory();
  if (window.navigation && typeof window.navigation.addEventListener === "function") {
    window.navigation.addEventListener("currententrychange", pushHistory);
  }
})();"#;

pub fn crashes_in_a_row(before: Option<(u32, Duration)>) -> u32 {
    match before {
        Some((count, since)) if since < CRASH_AGAIN => count + 1,
        _ => 1,
    }
}

pub fn smooth_scroll_script(on: bool) -> String {
    format!(
        "window.__soundscapeSmoothScroll={on};if(window.__soundscapeSetSmoothScroll)window.__soundscapeSetSmoothScroll({on});"
    )
}

pub fn history_script(back: bool, forward: bool) -> String {
    format!(
        "window.soundscapeDesktopHistory={{back:{back},forward:{forward}}};window.dispatchEvent(new CustomEvent(\"soundscape-desktop-history\",{{detail:window.soundscapeDesktopHistory}}));"
    )
}

pub fn jsc_text(value: &webkit6::javascriptcore::Value) -> Option<String> {
    if value.is_string() {
        Some(value.to_str().to_string())
    } else if value.is_boolean() {
        Some(value.to_boolean().to_string())
    } else if value.is_number() {
        let num = value.to_double();
        if num.is_finite() {
            Some(num.to_string())
        } else {
            None
        }
    } else if value.is_null() {
        Some("null".into())
    } else if value.is_undefined() {
        Some("undefined".into())
    } else {
        None
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum LinkPolicy {
    Allow,
    Follow(String),
    Block,
}

pub fn classify_url(server: Option<&Url>, raw: &str) -> LinkPolicy {
    let Ok(parsed) = Url::parse(raw) else {
        return LinkPolicy::Block;
    };
    if parsed.scheme() == "about" {
        return LinkPolicy::Allow;
    }
    if setup::asked(&parsed).is_some() {
        return LinkPolicy::Follow(parsed.to_string());
    }
    match classify(server, &parsed) {
        Navigation::Allow => LinkPolicy::Allow,
        Navigation::Block => LinkPolicy::Block,
        _ => LinkPolicy::Follow(parsed.to_string()),
    }
}
