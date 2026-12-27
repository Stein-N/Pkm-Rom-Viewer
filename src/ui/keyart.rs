//! Pictures of the games, loaded in the background.

use super::theme;
use eframe::egui::{self, CornerRadius, Rect, Ui};
use pkm_rom_viewer::keyart;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

/// Side of the pictures on the start page, the largest place they are shown
pub const SIDE: f32 = 172.0;

enum Art {
    Loading,
    Missing,
    Ready(egui::TextureHandle),
}

type Reply = (PathBuf, Option<egui::ColorImage>);

pub struct Keyarts {
    /// Folder that keeps downloaded pictures
    pub store: Option<PathBuf>,
    arts: HashMap<PathBuf, Art>,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
}

impl Keyarts {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self { store: None, arts: HashMap::new(), tx, rx }
    }

    pub fn is_loading(&self) -> bool {
        self.arts.values().any(|a| matches!(a, Art::Loading))
    }

    fn request(&mut self, ctx: &egui::Context, game: &Path) {
        if self.arts.contains_key(game) {
            return;
        }
        self.arts.insert(game.to_owned(), Art::Loading);
        let size = (SIDE * ctx.pixels_per_point()).round() as u32;
        let (tx, ctx, game, store) = (self.tx.clone(), ctx.clone(), game.to_owned(), self.store.clone());
        std::thread::spawn(move || {
            // A damaged file only costs its picture.
            let load = std::panic::AssertUnwindSafe(|| keyart::load(&game, store.as_deref(), size));
            let art = std::panic::catch_unwind(load).ok().flatten();
            let art = art.map(|i| egui::ColorImage::from_rgba_unmultiplied([size as usize; 2], i.as_raw()));
            let _ = tx.send((game, art));
            ctx.request_repaint();
        });
    }

    /// Takes over what has arrived.
    pub fn receive(&mut self, ctx: &egui::Context) {
        while let Ok((path, art)) = self.rx.try_recv() {
            let options = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
            let art = art.map(|i| ctx.load_texture("keyart", i, options));
            self.arts.insert(path, art.map_or(Art::Missing, Art::Ready));
        }
    }

    /// Paints the picture of a game, or its first letters as long as there is none.
    pub fn paint(&mut self, ui: &Ui, game: &Path, title: &str, rect: Rect, corners: CornerRadius, faded: bool) {
        self.request(ui.ctx(), game);
        match self.arts.get(game) {
            Some(Art::Ready(t)) => {
                let tint = if faded { egui::Color32::from_gray(90) } else { egui::Color32::WHITE };
                egui::Image::new(t).corner_radius(corners).tint(tint).paint_at(ui, rect);
            }
            other => {
                ui.painter().rect_filled(rect, corners, theme::HOVER);
                if matches!(other, Some(Art::Missing)) {
                    // What sets the title apart: "Pokémon-Legenden: Z-A" -> "Z-A"
                    let name = title.rsplit(": ").next().unwrap_or(title).trim_start_matches("Pokémon ");
                    let size = (rect.width() * 1.5 / name.chars().count().max(1) as f32).min(rect.width() * 0.34);
                    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, name, theme::bold(size), theme::MUTED);
                }
            }
        }
    }
}
