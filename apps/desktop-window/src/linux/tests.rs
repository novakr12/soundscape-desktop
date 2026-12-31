use super::bridge::{
    LinkPolicy, SMOOTH_SCROLL, classify_url, crashes_in_a_row, history_script, smooth_scroll_script,
};
use std::time::Duration;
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

const FAKE_PAGE: &str = r#"
var window = globalThis, top = globalThis, now = 0, waiting = null, listeners = {};
var performance = { now: () => now };
class Element { closest() { return null; } }
var root = Object.assign(new Element(), { scrollTop: 0, scrollHeight: 100000, clientHeight: 800, isConnected: true });
var document = { scrollingElement: root, documentElement: root, addEventListener() {} };
var getComputedStyle = () => ({ overflowX: "visible", overflowY: "visible" });
var requestAnimationFrame = (run) => { waiting = run; return 1; };
var cancelAnimationFrame = () => { waiting = null; };
var addEventListener = (kind, run) => { listeners[kind] = run; };
var scrollBy = (by) => { root.scrollTop += by.top; };
var moved = (from, to) => { const before = root.scrollTop; frames(from, to); return root.scrollTop - before; };
var frames = (from, to) => {
  for (now = from; now <= to; now += 16) {
    const run = waiting;
    waiting = null;
    if (run) run(now);
  }
};
var taken = (at, deltaY, wheelDeltaY, deltaX = 0, target = root) => {
  let prevented = false;
  now = at;
  listeners.wheel({ target, deltaMode: 0, deltaX, deltaY, wheelDeltaX: 0, wheelDeltaY, preventDefault() { prevented = true; } });
  return prevented;
};
"#;

#[test]
fn glides_wheels_exactly_and_leaves_touchpads_to_webkit() {
    let page = webkit6::javascriptcore::Context::new();
    let run = |script: &str| page.evaluate(script).unwrap();
    run(FAKE_PAGE);
    run(SMOOTH_SCROLL);
    for delta in [2, 30, 90] {
        assert!(!run(&format!("taken(0, {delta}, {})", delta * -48)).to_boolean());
    }
    assert!(run("taken(1000, 91, -120)").to_boolean());
    run("frames(1016, 1064)");
    assert!(run("taken(1077, 91, -120)").to_boolean());
    assert!(run("moved(1080, 1080)").to_double() >= 8.0);
    run("frames(1096, 2000)");
    assert_eq!(run("root.scrollTop").to_double(), 182.0);
    for step in 0..40 {
        let at = 3000 + step * 8;
        run(&format!("frames(now + 16, {at})"));
        assert!(run(&format!("taken({at}, 4.55, -6)")).to_boolean());
    }
    run("frames(3328, 4000)");
    assert_eq!(run("root.scrollTop").to_double(), 364.0);
    run("taken(5000, 91, -120)");
    run("frames(5016, 5032)");
    run("taken(5150, 91, -120)");
    assert!(run("moved(5152, 5152)").to_double() < 60.0);
    run("frames(5168, 6000)");
    assert_eq!(run("root.scrollTop").to_double(), 546.0);
    run(
        "var table = Object.assign(new Element(), { scrollLeft: 0, scrollWidth: 900, clientWidth: 500, parentElement: root, isConnected: true });",
    );
    run(
        "getComputedStyle = (box) => ({ overflowX: box === table ? 'auto' : 'visible', overflowY: 'visible' });",
    );
    run("taken(7000, 91, -120, 4, table)");
    run("frames(7016, 8000)");
    assert_eq!(run("root.scrollTop").to_double(), 637.0);
    assert_eq!(run("table.scrollLeft").to_double(), 0.0);
    assert!(run("waiting === null").to_boolean());
}

#[test]
fn counts_page_crashes_that_follow_each_other() {
    assert_eq!(crashes_in_a_row(None), 1);
    assert_eq!(crashes_in_a_row(Some((1, Duration::from_secs(3)))), 2);
    assert_eq!(crashes_in_a_row(Some((2, Duration::from_secs(3)))), 3);
    assert_eq!(crashes_in_a_row(Some((2, Duration::from_secs(60)))), 1);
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
