//! Desktop WebView host window for Soundscape Desktop: a GTK 4 + WebKitGTK 6.0 (Linux)
//! or WebView2 (Windows) shell that renders the full Soundscape web UI — stats, recaps,
//! friends, listening parties, and server settings — with a floating mini player and
//! MPRIS/SMTC scrobbling.
//!
//! Soundscape Desktop and Soundscape Native (`native-ui/`, the iced player without a
//! browser engine) are two active, complementary desktop clients that share the same
//! core crates.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod font;
mod host;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod profile;
#[cfg(target_os = "linux")]
mod software;
#[cfg(target_os = "linux")]
mod valve;

#[cfg(target_os = "windows")]
mod windows;

fn main() {
    #[cfg(target_os = "linux")]
    linux::run();
    #[cfg(target_os = "windows")]
    windows::run();
}
