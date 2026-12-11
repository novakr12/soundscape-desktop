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
