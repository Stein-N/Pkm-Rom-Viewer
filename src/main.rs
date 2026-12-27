#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod ui;

use eframe::egui;
use pkm_rom_viewer::folders::Folders;
use pkm_rom_viewer::icon::pokeball;
use pkm_rom_viewer::mcp;

fn main() -> eframe::Result {
    let args = app::Args::parse(std::env::args().skip(1));
    if args.mcp {
        // For AI agents, without a window
        mcp::run(std::io::stdin().lock(), std::io::stdout(), args.folder.as_deref().map(Folders::at));
        return Ok(());
    }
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
