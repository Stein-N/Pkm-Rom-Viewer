//! Shows the license of the program and those of the libraries in it.

use super::theme;
use eframe::egui::{self, Ui, vec2};

const OWN: &str = include_str!("../../LICENSE");
const OTHERS: &str = include_str!("../../THIRD-PARTY.txt");

#[derive(Default)]
pub struct Licenses {
    open: bool,
    /// The lines of all texts, once somebody wants to see them
    lines: Vec<&'static str>,
}

impl Licenses {
    pub fn ask(&mut self) {
        self.open = true;
        if self.lines.is_empty() {
            self.lines = OWN.lines().chain(["", ""]).chain(OTHERS.lines()).collect();
        }
    }

    pub fn window(&mut self, ui: &Ui) {
        if !self.open {
            return;
        }
        let frame = theme::overlay().fill(theme::PANEL).inner_margin(20);
        let mut close = false;
        let window = egui::Modal::new(egui::Id::unique("licenses")).frame(frame).show(ui.ctx(), |ui| {
            ui.set_width(720.0);
            ui.label(theme::title("Lizenzen"));
            ui.add_space(4.0);
            ui.label("Der Viewer steht unter der MIT-Lizenz. Darunter folgen die Bibliotheken, die er enthält.");
            ui.add_space(10.0);
            egui::Frame::new().fill(theme::BG).corner_radius(theme::RADIUS).inner_margin(10).show(ui, |ui| {
                let font = egui::FontId::monospace(12.0);
                let height = ui.fonts_mut(|f| f.row_height(&font));
                ui.spacing_mut().item_spacing.y = 0.0;
                // Thousands of lines, of which only the visible ones are laid out
                egui::ScrollArea::both().max_height(440.0).auto_shrink(false).show_rows(ui, height, self.lines.len(), |ui, rows| {
                    for line in &self.lines[rows] {
                        ui.add(egui::Label::new(egui::RichText::new(*line).font(font.clone())).extend());
                    }
                });
            });
            ui.add_space(12.0);
            close = ui.add(egui::Button::new("Schließen").min_size(vec2(120.0, 32.0))).clicked();
        });
        if close || window.should_close() {
            self.open = false;
        }
    }
}
