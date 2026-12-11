use super::bridge::{
    LinkPolicy, SMOOTH_SCROLL, classify_url, history_script, smooth_scroll_script,
};
use url::Url;

#[test]
fn formats_history_bridge_script() {
    assert_eq!(
        history_script(true, false),
        "window.soundscapeDesktopHistory={back:true,forward:false};window.dispatchEvent(new CustomEvent(\"soundscape-desktop-history\",{detail:window.soundscapeDesktopHistory}));"
    );
}

#[test]
fn formats_smooth_scroll_toggle_and_script() {
    assert_eq!(
        smooth_scroll_script(true),
        "window.__soundscapeSmoothScroll=true;if(window.__soundscapeSetSmoothScroll)window.__soundscapeSetSmoothScroll(true);"
    );
    assert_eq!(
        smooth_scroll_script(false),
        "window.__soundscapeSmoothScroll=false;if(window.__soundscapeSetSmoothScroll)window.__soundscapeSetSmoothScroll(false);"
    );
    assert!(SMOOTH_SCROLL.contains("__soundscapeSetSmoothScroll"));
    assert!(SMOOTH_SCROLL.contains("requestAnimationFrame"));
}

#[test]
fn classifies_server_setup_and_external_links() {
    let server = Url::parse("https://music.example.com").unwrap();
    assert_eq!(
        classify_url(Some(&server), "https://music.example.com/stats"),
        LinkPolicy::Allow
    );
    assert_eq!(
        classify_url(Some(&server), "about:blank"),
        LinkPolicy::Allow
    );
    assert_eq!(
        classify_url(Some(&server), "https://music.example.org/other"),
        LinkPolicy::Follow("https://music.example.org/other".into())
    );
    assert_eq!(
        classify_url(Some(&server), "javascript:alert(1)"),
        LinkPolicy::Block
    );
    assert_eq!(classify_url(Some(&server), "not a url"), LinkPolicy::Block);
    assert_eq!(
        classify_url(
            Some(&server),
            "https://soundscape.setup.invalid/?server=http://localhost:3000"
        ),
        LinkPolicy::Follow("https://soundscape.setup.invalid/?server=http://localhost:3000".into())
    );
}
