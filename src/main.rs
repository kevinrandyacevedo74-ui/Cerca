#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(not(target_os = "android"))]
fn main() -> eframe::Result {
    cerca::desktop()
}

#[cfg(target_os = "android")]
fn main() {}
