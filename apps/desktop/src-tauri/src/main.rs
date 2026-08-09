#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(error) = atlas_desktop_lib::run() {
        eprintln!("Infinite Viewer failed to start: {error}");
        std::process::exit(1);
    }
}
