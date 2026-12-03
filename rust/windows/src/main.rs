#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

#[cfg(windows)]
mod win32;

#[cfg(windows)]
mod preferences;

#[cfg(windows)]
mod tray;

#[cfg(windows)]
mod dialogs;

#[cfg(windows)]
mod keyboard;

#[cfg(windows)]
mod startup;

#[cfg(windows)]
mod system;

#[cfg(windows)]
mod updater;

#[cfg(windows)]
fn main() {
    if let Err(error) = app::run() {
        app::show_startup_error(&error);
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The UniKey Windows application requires Windows.");
    std::process::exit(2);
}
