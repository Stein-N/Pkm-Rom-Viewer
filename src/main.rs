#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod ui;

use eframe::egui;
use pkm_rom_viewer::crash;
use pkm_rom_viewer::folders::{self, Folders};
use pkm_rom_viewer::icon::pokeball;
use pkm_rom_viewer::mcp;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::ExitCode;

fn main() -> ExitCode {
    let failures = crash::file(&folders::settings());
    crash::watch(failures.clone());
    let args = app::Args::parse(std::env::args().skip(1));
    if args.mcp {
        // For AI agents, without a window
        mcp::run(std::io::stdin().lock(), std::io::stdout(), args.folder.as_deref().map(Folders::at));
        return ExitCode::SUCCESS;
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
    let window = || eframe::run_native("pkm-rom-viewer", options, Box::new(|cc| Ok(Box::new(app::App::new(cc, args)))));
    // Without a console nobody would see why the window is gone.
    let reason = match catch_unwind(AssertUnwindSafe(window)) {
        Ok(Ok(())) => return ExitCode::SUCCESS,
        Ok(Err(e)) => {
            crash::note(&failures, &format!("{e}"));
            format!("Das Fenster lässt sich nicht öffnen. Der Viewer braucht eine Grafikkarte mit DirectX 12 oder Vulkan und einen aktuellen Treiber.\n\n{e}")
        }
        Err(e) => format!("Der Viewer musste wegen eines Fehlers beendet werden.\n\n{}", crash::message(&*e)),
    };
    let text = format!("{reason}\n\nMehr dazu steht in {}", failures.display());
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Pkm ROM Viewer").set_description(text).show();
    ExitCode::FAILURE
}
