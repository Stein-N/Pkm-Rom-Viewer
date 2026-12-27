//! Tells how AI agents get access to the games.

use super::theme;
use eframe::egui::{self, Ui, vec2};
use serde_json::json;

#[derive(Default)]
pub struct Agents {
    open: bool,
}

impl Agents {
    pub fn ask(&mut self) {
        self.open = true;
    }

    pub fn window(&mut self, ui: &Ui) {
        if !self.open {
            return;
        }
        let exe = std::env::current_exe().unwrap_or_default().display().to_string();
        let frame = theme::overlay().fill(theme::PANEL).inner_margin(20);
        let mut close = false;
        let window = egui::Modal::new(egui::Id::unique("agents")).frame(frame).show(ui.ctx(), |ui| {
            ui.set_width(560.0);
            ui.label(theme::title("KI-Agenten verbinden (MCP)"));
            ui.add_space(4.0);
            ui.label("Agenten wie Claude Code können deine Spiele selbst durchsuchen, Modelle und Texturen ansehen und alles exportieren. Der Agent startet den Viewer dafür ohne Fenster. Es läuft kein Server im Netzwerk.");
            ui.add_space(10.0);
            snippet(ui, "CLAUDE CODE (IM TERMINAL)", &command(&exe));
            ui.add_space(8.0);
            snippet(ui, "ANDERE PROGRAMME (JSON)", &config(&exe));
            ui.add_space(8.0);
            ui.label(theme::muted("Ohne eigene Angabe landen die Dateien im Ordner „Export“. Der Agent darf auch einen anderen Ordner nennen, zum Beispiel ein Godot-Projekt."));
            ui.add_space(12.0);
            close = ui.add(egui::Button::new("Schließen").min_size(vec2(120.0, 32.0))).clicked();
        });
        if close || window.should_close() {
            self.open = false;
        }
    }
}

fn command(exe: &str) -> String {
    format!("claude mcp add --scope user pkm-rom-viewer -- \"{exe}\" --mcp")
}

fn config(exe: &str) -> String {
    let v = json!({"mcpServers": {"pkm-rom-viewer": {"command": exe, "args": ["--mcp"]}}});
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn snippet(ui: &mut Ui, heading: &str, text: &str) {
    ui.horizontal(|ui| {
        ui.label(theme::heading(heading));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Kopieren").clicked() {
                ui.ctx().copy_text(text.to_owned());
            }
        });
    });
    egui::Frame::new().fill(theme::BG).corner_radius(theme::RADIUS).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(egui::RichText::new(text).monospace().size(12.0)).wrap().selectable(true));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_survive_both_forms() {
        let exe = r"C:\My tools\viewer.exe";
        assert_eq!(command(exe), r#"claude mcp add --scope user pkm-rom-viewer -- "C:\My tools\viewer.exe" --mcp"#);
        let v: serde_json::Value = serde_json::from_str(&config(exe)).unwrap();
        assert_eq!(v["mcpServers"]["pkm-rom-viewer"]["command"], exe);
    }
}
