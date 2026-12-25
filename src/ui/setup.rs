//! Asks where the folder for games and exports should be.

use super::theme;
use eframe::egui::{self, Ui, vec2};
use pkm_rom_viewer::folders::{self, Folders};
use std::path::PathBuf;

pub struct Setup {
    /// The chosen place, in which the folder is created
    place: PathBuf,
    /// The folder of the last start if it is gone
    missing: Option<PathBuf>,
    /// The folder in use; without one the question has to be answered.
    current: Option<Folders>,
    error: Option<String>,
}

pub enum Answer {
    Use(Folders),
    Cancel,
}

impl Setup {
    pub fn first(missing: Option<PathBuf>) -> Self {
        Self { place: folders::suggestion(), missing, current: None, error: None }
    }

    pub fn change(current: Folders) -> Self {
        let place = current.root.parent().unwrap_or(&current.root).to_owned();
        Self { place, missing: None, current: Some(current), error: None }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Answer> {
        let mut answer = None;
        let frame = theme::overlay().fill(theme::PANEL).inner_margin(20);
        let window = egui::Modal::new(egui::Id::unique("setup")).frame(frame).show(ctx, |ui| answer = self.content(ui));
        // Clicking next to the window only counts if there is a way back.
        if answer.is_none() && self.current.is_some() && window.should_close() {
            answer = Some(Answer::Cancel);
        }
        answer
    }

    fn content(&mut self, ui: &mut Ui) -> Option<Answer> {
        ui.set_width(520.0);
        let first = self.current.is_none();
        let title = if first { "Wo sollen Spiele und Exporte liegen?" } else { "Speicherort ändern" };
        ui.label(egui::RichText::new(title).size(17.0).strong());
        ui.add_space(4.0);
        if let Some(m) = &self.missing {
            ui.colored_label(theme::ERROR, format!("Der bisherige Ordner {} ist nicht erreichbar. Ist das Laufwerk angeschlossen?", m.display()));
            ui.add_space(4.0);
        }
        ui.label(if first {
            "Der Viewer legt am gewählten Ort den Ordner „PkmViewer“ an. Lege deine ROMs danach in den passenden Unterordner, sie erscheinen dann auf der Startseite."
        } else {
            "Am neuen Ort wird der Ordner „PkmViewer“ angelegt. Vorhandene Spiele und Exporte bleiben am alten Ort, bis du sie selbst verschiebst."
        });
        ui.add_space(8.0);
        ui.label(theme::heading("ORT"));
        let mut chosen = None;
        theme::card().show(ui, |ui| {
            let line = vec2(ui.available_width(), 28.0);
            ui.allocate_ui_with_layout(line, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = egui::Button::new("Ort wählen …").fill(theme::HOVER);
                if ui.add(button).clicked() {
                    chosen = rfd::FileDialog::new().set_title("Ort für den Ordner PkmViewer").set_directory(&self.place).pick_folder();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(self.place.display().to_string()).truncate());
                });
            });
        });
        if let Some(p) = chosen {
            (self.place, self.error) = (p, None);
        }
        let target = Folders::at(&self.place);
        ui.add_space(8.0);
        ui.label(theme::heading("DARAUS ENTSTEHT"));
        egui::Grid::new("structure").num_columns(2).spacing(vec2(16.0, 4.0)).show(ui, |ui| {
            for (dir, use_) in [
                (target.games(), "ROMs in nds, 3ds und switch, Pokémon Masters EX in mobile"),
                (target.exports(), "Exporte, ein Ordner je Spiel"),
            ] {
                let name = dir.strip_prefix(target.root.parent().unwrap_or(&target.root)).unwrap_or(&dir);
                ui.label(name.display().to_string());
                ui.label(theme::muted(use_));
                ui.end_row();
            }
        });
        if let Some(e) = &self.error {
            ui.add_space(4.0);
            ui.colored_label(theme::ERROR, e);
        }
        ui.add_space(12.0);
        let mut answer = None;
        ui.horizontal(|ui| {
            let parts = if first { 1.0 } else { 2.0 };
            let size = vec2((ui.available_width() - 8.0 * (parts - 1.0)) / parts, 32.0);
            let text = if target.root.is_dir() { "Vorhandenen Ordner verwenden" } else { "Ordner anlegen" };
            if ui.add(egui::Button::new(text).fill(theme::ACCENT_DIM).min_size(size)).clicked() {
                match target.create() {
                    Ok(()) => answer = Some(Answer::Use(target)),
                    Err(e) => self.error = Some(format!("{e:#}")),
                }
            }
            if !first && ui.add(egui::Button::new("Abbrechen").min_size(size)).clicked() {
                answer = Some(Answer::Cancel);
            }
        });
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::testing::Driver;
    use eframe::egui::{Key, pos2};

    #[test]
    fn the_first_question_needs_an_answer() {
        let place = std::env::temp_dir().join(format!("pkm-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&place);
        let mut s = Setup { place: place.clone(), ..Setup::first(None) };
        let mut answers = Vec::new();
        let mut d = Driver::wide();
        d.key(Key::Escape, &mut |ui| answers.extend(s.show(ui.ctx())));
        assert!(answers.is_empty());
        // Down the middle of the window until the button is hit
        for y in (300..560).step_by(8) {
            if answers.is_empty() {
                d.click(pos2(620.0, y as f32), &mut |ui| answers.extend(s.show(ui.ctx())));
            }
        }
        let Some(Answer::Use(f)) = answers.pop() else { panic!("no folder") };
        assert!(f.root == place.join("PkmViewer") && f.mobile().is_dir() && f.exports().is_dir());
        // Later there is a way back.
        let mut s = Setup::change(f);
        d.frame(vec![], &mut |ui| answers.extend(s.show(ui.ctx())));
        d.key(Key::Escape, &mut |ui| answers.extend(s.show(ui.ctx())));
        assert!(matches!(answers.first(), Some(Answer::Cancel)));
        std::fs::remove_dir_all(place).unwrap();
    }
}
