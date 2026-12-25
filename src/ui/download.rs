//! Offers the model pack of Pokémon Masters EX and shows its download.

use super::theme;
use eframe::egui::{self, Ui, vec2};
use pkm_rom_viewer::masters::pack::{self, Progress, Summary};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, channel};

type Outcome = Result<Summary, String>;

pub struct Download {
    pub dir: PathBuf,
    /// The window that asks before anything is loaded
    asking: bool,
    running: Option<(Arc<Progress>, Receiver<Outcome>)>,
    result: Option<Outcome>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Missing,
    Partial,
    Complete,
}

impl Download {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, asking: false, running: None, result: None }
    }

    pub fn state(&self) -> State {
        match () {
            _ if pack::is_complete(&self.dir) => State::Complete,
            _ if self.dir.is_dir() => State::Partial,
            _ => State::Missing,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn ask(&mut self) {
        self.asking = !self.is_running();
    }

    /// What the button that leads here says
    pub fn label(&self) -> &'static str {
        match self.state() {
            _ if self.is_running() => "Pokémon Masters EX wird heruntergeladen …",
            State::Missing => "Pokémon Masters EX herunterladen …",
            State::Partial => "Pokémon Masters EX: Download fortsetzen …",
            State::Complete => "Pokémon Masters EX: nach neuen Modellen suchen …",
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let progress = Arc::new(Progress::default());
        let (tx, rx) = channel();
        self.running = Some((progress.clone(), rx));
        self.result = None;
        let (ctx, dir) = (ctx.clone(), self.dir.clone());
        std::thread::spawn(move || {
            let _ = tx.send(pack::download(&dir, &progress).map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
    }

    /// The question; starts the download if the user agrees.
    pub fn window(&mut self, ui: &Ui) {
        if !self.asking {
            return;
        }
        let answer = question(ui.ctx(), self.state(), &self.dir);
        if let Some(yes) = answer {
            self.asking = false;
            if yes {
                self.start(ui.ctx());
            }
        }
    }

    /// Progress and outcome below everything else. Returns the pack's folder if
    /// the user wants to see it.
    pub fn bar(&mut self, ui: &mut Ui) -> Option<PathBuf> {
        if let Some(r) = self.running.as_ref().and_then(|r| r.1.try_recv().ok()) {
            self.running = None;
            self.result = Some(r);
        }
        if self.running.is_none() && self.result.is_none() {
            return None;
        }
        let (mut open, mut close, mut again) = (false, false, false);
        let line = egui::Stroke::new(1.0, theme::LINE);
        let frame = theme::panel(theme::PANEL, 0).inner_margin(egui::Margin::symmetric(16, 10)).stroke(line);
        egui::Panel::bottom("download").show_separator_line(false).frame(frame).show(ui, |ui| {
            if let Some((p, _)) = &self.running {
                running(ui, p);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            let Some(result) = &self.result else { return };
            let usable = match result {
                Ok(s) => !s.cancelled || s.new > 0,
                Err(_) => false,
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.button("Schließen").clicked();
                if usable {
                    open = ui.button("Modelle ansehen").clicked();
                }
                if !matches!(result, Ok(s) if !s.cancelled) {
                    again = ui.button("Fortsetzen").clicked();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (text, color) = match result {
                        Ok(s) => (outcome(s), theme::TEXT),
                        Err(e) => (e.clone(), theme::ERROR),
                    };
                    ui.add(egui::Label::new(egui::RichText::new(text).color(color)).wrap());
                });
            });
        });
        if again {
            self.start(ui.ctx());
        } else if open || close {
            self.result = None;
        }
        open.then(|| self.dir.clone())
    }
}

fn running(ui: &mut Ui, p: &Progress) {
    let (total, stop) = (p.total.load(Relaxed), p.cancel.load(Relaxed));
    let (bytes, all) = (p.bytes.load(Relaxed) as f32 / 1e6, p.total_bytes.load(Relaxed) as f32 / 1e6);
    let text = match total {
        _ if stop => "Download wird angehalten …".into(),
        0 => "Pokémon Masters EX: Liste der Modelle wird geladen …".into(),
        _ => format!("Pokémon Masters EX: {} von {total} Dateien  ·  {bytes:.0} von {all:.0} MB", p.done.load(Relaxed)),
    };
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let stopping = ui.add_enabled(!stop, egui::Button::new("Anhalten"));
        if stopping.on_hover_text("Geladene Modelle bleiben erhalten").clicked() {
            p.cancel.store(true, Relaxed);
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(text);
            let width = ui.available_width().max(20.0);
            ui.add(egui::ProgressBar::new(bytes / all.max(1.0)).desired_width(width).desired_height(8.0));
        });
    });
}

fn outcome(s: &Summary) -> String {
    match (s.cancelled, s.new) {
        (true, _) => "Download angehalten. Er lässt sich jederzeit fortsetzen.".into(),
        (_, 0) => "Pokémon Masters EX ist auf dem neuesten Stand.".into(),
        (_, 1) => "Pokémon Masters EX ist vollständig, 1 neue Datei.".into(),
        (_, n) => format!("Pokémon Masters EX ist vollständig, {n} neue Dateien."),
    }
}

/// The user's answer, once there is one
fn question(ctx: &egui::Context, state: State, dir: &Path) -> Option<bool> {
    let mut answer = None;
    let window = egui::Modal::new(egui::Id::unique("download")).frame(theme::overlay().fill(theme::PANEL).inner_margin(20)).show(ctx, |ui| {
        ui.set_width(480.0);
        ui.label(egui::RichText::new("Modelle aus Pokémon Masters EX").size(17.0).strong());
        ui.add_space(4.0);
        ui.label(match state {
            State::Missing => format!("Das Fan-Paket enthält {}. Es gehört nicht zum Programm und wird vom MEGA-Ordner der Autoren geladen.", pack::SIZE),
            State::Partial => "Ein Teil des Pakets ist schon da. Geladen wird nur, was noch fehlt.".into(),
            State::Complete => "Das Paket ist vollständig. Geladen wird nur, was die Autoren seitdem ergänzt haben.".into(),
        });
        ui.add_space(6.0);
        ui.label(theme::heading("QUELLE UND NUTZUNG"));
        ui.label(theme::muted(pack::CREDITS.trim_end()));
        ui.hyperlink_to("Seite der Autoren öffnen", pack::PAGE);
        ui.add_space(6.0);
        ui.label(theme::heading("SPEICHERORT"));
        ui.add(egui::Label::new(theme::muted(dir.display().to_string())).wrap());
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let size = vec2((ui.available_width() - 8.0) / 2.0, 32.0);
            let go = match state {
                State::Missing => "Herunterladen",
                State::Partial => "Fortsetzen",
                State::Complete => "Nach neuen suchen",
            };
            if ui.add(egui::Button::new(go).fill(theme::ACCENT_DIM).min_size(size)).clicked() {
                answer = Some(true);
            }
            if ui.add(egui::Button::new("Abbrechen").min_size(size)).clicked() {
                answer = Some(false);
            }
        });
    });
    if answer.is_none() && window.should_close() {
        answer = Some(false);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::testing::Driver;
    use eframe::egui::{Key, pos2};

    #[test]
    fn nothing_starts_without_consent() {
        let mut d = Download::new("does/not/exist".into());
        assert_eq!((d.state(), d.label()), (State::Missing, "Pokémon Masters EX herunterladen …"));
        let mut driver = Driver::new();
        d.ask();
        driver.frame(vec![], &mut |ui| d.window(ui));
        assert!(d.asking && !d.is_running());
        driver.key(Key::Escape, &mut |ui| d.window(ui));
        assert!(!d.asking && !d.is_running());
    }

    #[test]
    fn a_running_download_can_be_stopped_and_opened() {
        let mut d = Download::new("pack".into());
        let progress = Arc::new(Progress::default());
        let (tx, rx) = channel();
        d.running = Some((progress.clone(), rx));
        d.ask();
        assert!(!d.asking);
        let mut driver = Driver::new();
        // The button at the right end of the bar at the bottom
        driver.click(pos2(360.0, 575.0), &mut |ui| _ = d.bar(ui));
        assert!(progress.cancel.load(Relaxed));
        tx.send(Ok(Summary { new: 3, cancelled: false })).unwrap();
        let mut opened = Vec::new();
        for x in (180..300).step_by(20) {
            driver.click(pos2(x as f32, 575.0), &mut |ui| opened.extend(d.bar(ui)));
        }
        assert_eq!(opened, [PathBuf::from("pack")]);
        assert!(d.result.is_none());
    }
}
