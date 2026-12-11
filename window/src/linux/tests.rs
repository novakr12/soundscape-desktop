use super::bridge::{LinkPolicy, classify_url, history_script};
use url::Url;

#[test]
fn formats_history_bridge_script() {
    assert_eq!(
        history_script(true, false),
        "window.soundscapeDesktopHistory={back:true,forward:false};window.dispatchEvent(new CustomEvent(\"soundscape-desktop-history\",{detail:window.soundscapeDesktopHistory}));"
    );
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
