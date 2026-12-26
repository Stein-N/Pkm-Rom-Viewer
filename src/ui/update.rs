//! Tells about a newer version, installs it on request and shows the progress.

use super::theme;
use eframe::egui::{self, Ui, vec2};
use pkm_rom_viewer::update::{self, PAGE, Progress, Release, VERSION};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, channel};

pub struct Update {
    /// The file to replace; builds of Cargo have none.
    exe: Option<PathBuf>,
    search: Option<Receiver<Release>>,
    release: Option<Release>,
    /// The window with the release notes
    asking: bool,
    running: Option<(Arc<Progress>, Receiver<Result<bool, String>>)>,
    result: Option<Result<(), String>>,
    /// The new version is in place, but this is still the old one.
    installed: bool,
}

impl Update {
    /// Looks for a newer version in the background. Without a connection
    /// there is simply none.
    pub fn search(ctx: &egui::Context) -> Self {
        let exe = update::own_exe();
        if let Some(exe) = exe.clone() {
            std::thread::spawn(move || update::clean(&exe));
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            if let Ok(Some(release)) = update::check() {
                let _ = tx.send(release);
                ctx.request_repaint();
            }
        });
        Self { exe, search: Some(rx), release: None, asking: false, running: None, result: None, installed: false }
    }

    /// Leads to the window once there is something new.
    pub fn button(&mut self, ui: &mut Ui) {
        if let Some(r) = self.search.as_ref().and_then(|s| s.try_recv().ok()) {
            (self.search, self.release) = (None, Some(r));
        }
        let Some(r) = self.release.as_ref().filter(|_| !self.installed && self.running.is_none()) else { return };
        let button = egui::Button::new(format!("Version {} verfügbar", r.version)).fill(theme::ACCENT_DIM);
        if ui.add(button).on_hover_text("Neuerungen ansehen und aktualisieren").clicked() {
            self.asking = true;
        }
    }

    /// The question; starts the download if the user agrees.
    pub fn window(&mut self, ui: &Ui) {
        let Some(r) = self.release.as_ref().filter(|_| self.asking) else { return };
        if let Some(yes) = question(ui.ctx(), r, self.exe.is_some()) {
            self.asking = false;
            if yes {
                self.start(ui.ctx());
            }
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (Some(exe), Some(release)) = (self.exe.clone(), self.release.clone()) else { return };
        let progress = Arc::new(Progress::default());
        let (tx, rx) = channel();
        self.running = Some((progress.clone(), rx));
        self.result = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(update::run(&release, &exe, &progress).map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
    }

    /// Progress and outcome below everything else. Returns whether to restart
    /// now, which has to wait while the viewer is `busy`.
    pub fn bar(&mut self, ui: &mut Ui, busy: bool) -> bool {
        let mut restart = false;
        if let Some(r) = self.running.as_ref().and_then(|r| r.1.try_recv().ok()) {
            self.running = None;
            self.installed = r == Ok(true);
            restart = self.installed && !busy;
            self.result = r.map(|done| done.then_some(())).transpose();
        }
        let Some(release) = self.release.as_ref().filter(|_| self.running.is_some() || self.result.is_some()) else {
            return false;
        };
        let (mut close, mut again, mut cancelled) = (false, false, false);
        let line = egui::Stroke::new(1.0, theme::LINE);
        let frame = theme::panel(theme::PANEL, 0).inner_margin(egui::Margin::symmetric(16, 10)).stroke(line);
        egui::Panel::bottom("update").show_separator_line(false).frame(frame).show(ui, |ui| {
            if let Some((p, _)) = &self.running {
                cancelled = running(ui, release, p);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = ui.button("Schließen").clicked();
                let (text, color) = match &self.result {
                    Some(Err(e)) => {
                        again = ui.button("Erneut versuchen").clicked();
                        if ui.button("Release-Seite öffnen").clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(PAGE));
                        }
                        (e.clone(), theme::ERROR)
                    }
                    _ => {
                        let button = ui.add_enabled(!busy, egui::Button::new("Jetzt neu starten"));
                        restart |= button.on_disabled_hover_text("Erst muss fertig werden, was gerade läuft").clicked();
                        (format!("Version {} ist installiert und läuft ab dem nächsten Start.", release.version), theme::TEXT)
                    }
                };
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(text).color(color)).wrap());
                });
            });
        });
        if cancelled {
            // Its thread notices that by itself.
            self.running = None;
        } else if again {
            self.start(ui.ctx());
        } else if close {
            self.result = None;
        }
        restart
    }

    /// Starts the new version and closes this one.
    pub fn restart(&mut self, ctx: &egui::Context, args: &[String]) {
        let Some(exe) = &self.exe else { return };
        match update::restart(exe, args) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => (self.installed, self.result) = (false, Some(Err(format!("{e:#}")))),
        }
    }
}

/// Returns whether the user cancelled in time.
fn running(ui: &mut Ui, r: &Release, p: &Progress) -> bool {
    let mut cancelled = false;
    let (bytes, all) = (p.bytes.load(Relaxed) as f32 / 1e6, r.size as f32 / 1e6);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        cancelled = ui.button("Abbrechen").clicked() && p.cancel();
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(format!("Version {} wird geladen: {bytes:.0} von {all:.0} MB", r.version));
            let width = ui.available_width().max(20.0);
            ui.add(egui::ProgressBar::new(bytes / all).desired_width(width).desired_height(8.0));
        });
    });
    cancelled
}

/// The user's answer, once there is one
fn question(ctx: &egui::Context, r: &Release, replaceable: bool) -> Option<bool> {
    let mut answer = None;
    let frame = theme::overlay().fill(theme::PANEL).inner_margin(20);
    let window = egui::Modal::new(egui::Id::unique("update")).frame(frame).show(ctx, |ui| {
        ui.set_width(480.0);
        ui.label(egui::RichText::new(format!("Version {} ist verfügbar", r.version)).size(17.0).strong());
        ui.label(theme::muted(format!("Installiert ist {VERSION}. Der Download hat {:.0} MB.", r.size as f32 / 1e6)));
        ui.add_space(8.0);
        ui.label(theme::heading("NEUERUNGEN"));
        theme::card().show(ui, |ui| {
            egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                let notes = plain(&r.notes);
                let notes = if notes.is_empty() { "Zu dieser Version gibt es keine Beschreibung." } else { &notes };
                ui.add(egui::Label::new(notes).wrap());
            });
        });
        ui.add_space(6.0);
        if !replaceable {
            ui.label("Dieser selbst gebaute Viewer aktualisiert sich nicht. Die fertige Exe gibt es auf der Release-Seite.");
        }
        ui.hyperlink_to("Release-Seite öffnen", PAGE);
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let size = vec2((ui.available_width() - 8.0) / 2.0, 32.0);
            let go = egui::Button::new("Aktualisieren und neu starten").fill(theme::ACCENT_DIM).min_size(size);
            if replaceable && ui.add(go).clicked() {
                answer = Some(true);
            }
            if ui.add(egui::Button::new(if replaceable { "Später" } else { "Schließen" }).min_size(size)).clicked() {
                answer = Some(false);
            }
        });
    });
    if answer.is_none() && window.should_close() {
        answer = Some(false);
    }
    answer
}

/// Release notes without the signs of Markdown
fn plain(notes: &str) -> String {
    let line = |l: &str| {
        let text = l.trim_start();
        let indent = &l[..l.len() - text.len()];
        let item = text.strip_prefix("- ").or(text.strip_prefix("* "));
        let text = item.map_or_else(|| text.trim_start_matches('#').trim_start().to_owned(), |t| format!("•  {t}"));
        format!("{indent}{}", text.replace("**", "").replace('`', ""))
    };
    notes.lines().map(line).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::testing::Driver;
    use eframe::egui::{Key, pos2};

    fn offer() -> Update {
        let mut release = Release::default();
        (release.version, release.size) = ("9.0.0".into(), 20_000_000);
        Update {
            exe: Some("does/not/exist/viewer.exe".into()),
            search: None,
            release: Some(release),
            asking: false,
            running: None,
            result: None,
            installed: false,
        }
    }

    #[test]
    fn nothing_is_loaded_without_consent() {
        let mut u = offer();
        let mut d = Driver::new();
        // In the same frame, as in the program
        let mut show = |ui: &mut Ui| {
            u.button(ui);
            u.window(ui);
        };
        d.click(pos2(40.0, 15.0), &mut show);
        d.frame(vec![], &mut show);
        assert!(u.asking && u.running.is_none());
        d.key(Key::Escape, &mut |ui| u.window(ui));
        assert!(!u.asking && u.running.is_none());
        // Builds of Cargo have nothing to replace.
        u.exe = None;
        u.start(&d.ctx);
        assert!(u.running.is_none());
    }

    #[test]
    fn restarts_only_after_the_installation() {
        let mut u = offer();
        let mut d = Driver::new();
        let begin = |u: &mut Update| {
            let progress = Arc::new(Progress::default());
            let (tx, rx) = channel();
            u.running = Some((progress.clone(), rx));
            (progress, tx)
        };
        // The button at the right end of the bar at the bottom
        let (progress, _tx) = begin(&mut u);
        d.click(pos2(360.0, 575.0), &mut |ui| assert!(!u.bar(ui, false)));
        assert!(!progress.cancel() && u.running.is_none() && u.result.is_none());

        // Too late, it is already being installed.
        let (progress, tx) = begin(&mut u);
        progress.cancel();
        d.click(pos2(360.0, 575.0), &mut |ui| assert!(!u.bar(ui, false)));
        assert!(u.running.is_some());
        tx.send(Err("Der Ordner ist nicht beschreibbar.".into())).unwrap();
        d.frame(vec![], &mut |ui| assert!(!u.bar(ui, false)));
        assert!(!u.installed && matches!(u.result, Some(Err(_))));

        // Waits for a running export, then for the user
        let (_, tx) = begin(&mut u);
        tx.send(Ok(true)).unwrap();
        d.frame(vec![], &mut |ui| assert!(!u.bar(ui, true)));
        d.frame(vec![], &mut |ui| assert!(!u.bar(ui, false)));
        assert!(u.installed);

        let (_, tx) = begin(&mut u);
        tx.send(Ok(true)).unwrap();
        let mut restarts = 0;
        for _ in 0..3 {
            d.frame(vec![], &mut |ui| restarts += u.bar(ui, false) as u32);
        }
        assert_eq!(restarts, 1);
    }

    #[test]
    fn notes_lose_their_markup() {
        assert_eq!(plain("## Neu\r\n\r\n- **Karten** als `glb`\n  * mehr"), "Neu\n\n•  Karten als glb\n  •  mehr");
    }
}
