#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dialog;
mod drag;
mod icons;
mod layout;
mod model;
mod render;
mod scanner;
mod shortcut;
mod theme;
mod tray;

use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--export-preview" {
            let out_dir = args
                .next()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("preview"));
            if let Err(e) = app::export_preview(&out_dir) {
                eprintln!("export_preview failed: {e}");
                std::process::exit(1);
            }
            return;
        }
    }

    app::run_app();
}
