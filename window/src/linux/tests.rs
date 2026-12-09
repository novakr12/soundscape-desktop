use super::*;

#[test]
fn scrolls_a_notch_at_a_time() {
    assert_eq!(
        wheel(MouseScrollDelta::LineDelta(0.0, -1.0), 1.0),
        (0.0, -96.0)
    );
    assert_eq!(
        wheel(MouseScrollDelta::LineDelta(0.0, 1.0), 2.0),
        (0.0, 192.0)
    );
    assert_eq!(
        wheel(
            MouseScrollDelta::PixelDelta(PhysicalPosition::new(1.5, -3.0)),
            2.0
        ),
        (1.5, -3.0)
    );
}

#[test]
fn maps_cursors_and_buttons() {
    assert_eq!(icon(Cursor::Pointer), CursorIcon::Pointer);
    assert_eq!(icon(Cursor::Text), CursorIcon::Text);
    assert_eq!(icon(Cursor::Default), CursorIcon::Default);
    assert!(matches!(button(WinitButton::Left), MouseButton::Primary));
    assert!(matches!(button(WinitButton::Right), MouseButton::Secondary));
    assert!(matches!(
        button(WinitButton::Other(7)),
        MouseButton::Other(7)
    ));
}

#[test]
fn tells_the_page_when_back_and_forward_are_ready() {
    assert_eq!(
        history_script(true, false),
        "window.soundscapeDesktopHistory={back:true,forward:false};window.dispatchEvent(new CustomEvent(\"soundscape-desktop-history\",{detail:window.soundscapeDesktopHistory}));"
    );
    assert_eq!(
        history_script(false, true),
        "window.soundscapeDesktopHistory={back:false,forward:true};window.dispatchEvent(new CustomEvent(\"soundscape-desktop-history\",{detail:window.soundscapeDesktopHistory}));"
    );
}

#[test]
fn drives_lockup_reveal_without_css_keyframe_races() {
    assert!(LOGO_STYLE.contains(".lockup.animated .wordmark"));
    assert!(LOGO_STYLE.contains(".lockup.animated .tagline"));
    assert!(LOGO_STYLE.contains(".lockup.animated .app-version"));
    assert!(LOGO_STYLE.contains("animation: none !important;"));
    assert!(LOGO_MOTION.contains("clearLockup"));
    assert!(!LOGO_MOTION.contains("clipPath"));
}

#[test]
fn suppresses_leaky_servo_transitions_and_one_shot_animations() {
    assert!(CONTROLS.contains("*:not(#soundscape-scrollbar)"));
    assert!(CONTROLS.contains("transition: none !important;"));
    assert!(CONTROLS.contains(".theater"));
    assert!(CONTROLS.contains("animation: none !important;"));
    assert!(COVERS.contains("let again = false;"));
    assert!(COVERS.contains("if (again)"));
}

#[test]
fn avoids_nudge_eviction_and_severs_detached_svgs() {
    assert!(SVG_FIX.contains("fixTree(added, false)"));
    assert!(SVG_FIX.contains("!svg.isConnected"));
    assert!(SVG_FIX.contains("svg.remove()"));
}

#[test]
fn overrides_servo_selection_highlight() {
    assert!(CONTROLS.contains("::selection"));
    assert!(CONTROLS.contains("input::selection"));
    assert!(CONTROLS.contains("textarea::selection"));
    assert!(CONTROLS.contains("color-mix(in srgb, var(--accent, #1db954) 32%, transparent)"));
}

#[test]
fn clears_servo_radio_button_box() {
    assert!(CONTROLS.contains("input[type=\"radio\"]"));
    assert!(CONTROLS.contains("background: transparent;"));
    assert!(CONTROLS.contains("border: 0;"));
    assert!(CONTROLS.contains("border-radius: 50%;"));
    assert!(CONTROLS.contains("padding: 0;"));
}

#[test]
fn overrides_servo_select_hover_highlight() {
    assert!(CONTROLS.contains("select,\ninput[type=\"file\"]::file-selector-button"));
    assert!(CONTROLS.contains("select:hover:not(:disabled)"));
    assert!(CONTROLS.contains("select:active:not(:disabled)"));
    assert!(CONTROLS.contains("select:disabled"));
}
