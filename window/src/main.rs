#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
extern crate servo_allocator;

mod font;
mod host;

#[cfg(target_os = "linux")]
mod clipboard;
#[cfg(target_os = "linux")]
mod glide;
#[cfg(target_os = "linux")]
mod keys;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod memory;
#[cfg(target_os = "linux")]
mod pickers;
#[cfg(target_os = "linux")]
mod profile;
#[cfg(target_os = "linux")]
mod scroll;
#[cfg(target_os = "linux")]
mod software;
#[cfg(target_os = "linux")]
mod theme;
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
