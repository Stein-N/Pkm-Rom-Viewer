#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod ui;

use eframe::egui;
use pkm_rom_viewer::icon::pokeball;

fn main() -> eframe::Result {
    let args = app::Args::parse(std::env::args().skip(1));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Pkm ROM Viewer")
            .with_icon(egui::IconData { rgba: pokeball(256), width: 256, height: 256 })
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 560.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("pkm-rom-viewer", options, Box::new(|cc| Ok(Box::new(app::App::new(cc, args)))))
}
