//! Legacy WebView shell for Soundscape Desktop (GTK 4 + WebKitGTK 6.0 on Linux,
//! WebView2 on Windows).
//!
//! This crate is in **maintenance-only** mode: it receives bug fixes and security
//! fixes, but no new UI features. New desktop UI work belongs in `native-ui/`
//! (Soundscape Native), which is the primary desktop client.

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
