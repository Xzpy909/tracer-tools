//! The window (Tauri) around the page: the title bar's buttons, the dialogs, dropped and pasted files.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(feature = "app")]
mod window;

#[cfg(feature = "app")]
fn main() {
    window::run()
}

#[cfg(not(feature = "app"))]
fn main() {
    eprintln!("Built without its window (feature \"app\"). For a browser: cargo run --release --no-default-features --example serve")
}
