//! Sound player with waveform.

use super::theme;
use eframe::egui::{self, Sense, Ui, vec2};
use pkm_rom_viewer::audio::{Player, Sound};

pub struct SoundView {
    player: Result<Player, String>,
    name: String,
    detail: String,
    sound: Option<Sound>,
    peaks: Vec<f32>,
    /// Position at which playback was last started.
    offset: f32,
    playing: bool,
    looping: bool,
}

impl SoundView {
    pub fn new() -> Self {
        Self {
            player: Player::new().map_err(|e| format!("{e:#}")),
            name: String::new(),
            detail: String::new(),
            sound: None,
            peaks: Vec::new(),
            offset: 0.0,
            playing: false,
            looping: false,
        }
    }

    pub fn set(&mut self, name: String, detail: String, sound: Sound) {
        self.peaks = sound.peaks(1200);
        self.sound = Some(sound);
        (self.name, self.detail) = (name, detail);
        self.start(0.0);
    }

    pub fn stop(&mut self) {
        self.offset = self.position();
        self.playing = false;
        if let Ok(p) = &mut self.player {
            p.stop();
        }
    }

    pub fn clear(&mut self) {
        self.stop();
        self.sound = None;
        self.offset = 0.0;
    }

    fn start(&mut self, at: f32) {
        self.offset = at;
        if let (Ok(p), Some(s)) = (&mut self.player, &self.sound) {
            p.play(s, at);
            self.playing = true;
        }
    }

    fn position(&self) -> f32 {
        let length = self.sound.as_ref().map_or(0.0, Sound::duration);
        let played = match &self.player {
            Ok(p) if self.playing => p.position().as_secs_f32(),
            _ => 0.0,
        };
        (self.offset + played).min(length)
    }

    /// Returns a status message, e.g. after an export.
    pub fn show(&mut self, ui: &mut Ui) -> Option<String> {
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, 0.0, theme::BG);
        let mut message = None;
        let sound = self.sound.as_ref()?;
        let (length, facts) = (
            sound.duration(),
            format!("{} · {} Hz · {}", sound.format, sound.rate, match sound.channels {
                1 => "Mono".into(),
                2 => "Stereo".into(),
                n => format!("{n} Kanäle"),
            }),
        );
        if self.playing && self.player.as_ref().is_ok_and(Player::finished) {
            if self.looping {
                self.start(0.0);
            } else {
                self.playing = false;
                self.offset = 0.0;
            }
        }
        if !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Space)) {
            self.toggle();
        }
        let width = (rect.width() - 80.0).clamp(280.0, 900.0);
        let area = egui::Rect::from_center_size(rect.center(), vec2(width, 330.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.label(egui::RichText::new(&self.name).size(24.0).strong());
            ui.label(theme::muted(format!("{} · {facts}", self.detail)));
            ui.add_space(14.0);
            let (wave, resp) = ui.allocate_exact_size(vec2(width, 150.0), Sense::click_and_drag());
            let position = self.position();
            self.waveform(ui, wave, position / length.max(1e-3));
            if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.clicked() || resp.drag_stopped()) {
                self.start((p.x - wave.left()) / wave.width() * length);
            }
            ui.horizontal(|ui| {
                ui.label(theme::muted(clock(position)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(theme::muted(clock(length))));
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let icon = if self.playing { "⏸" } else { "▶" };
                let play = egui::Button::new(egui::RichText::new(icon).size(20.0)).min_size(vec2(56.0, 38.0));
                if ui.add(play.fill(theme::ACCENT_DIM)).on_hover_text("Leertaste").clicked() {
                    self.toggle();
                }
                theme::toggle(ui, &mut self.looping, "Wiederholen");
                ui.separator();
                if let Ok(p) = &mut self.player {
                    ui.label(theme::muted("Lautstärke"));
                    let mut v = p.volume();
                    if ui.add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false).trailing_fill(true)).changed() {
                        p.set_volume(v);
                    }
                }
                ui.separator();
                if ui.button("Als WAV speichern").clicked() {
                    message = self.save();
                }
            });
            if let Err(e) = &self.player {
                ui.colored_label(theme::ERROR, e);
            }
        });
        if self.playing {
            ui.ctx().request_repaint();
        }
        message
    }

    fn toggle(&mut self) {
        if self.playing { self.stop() } else { self.start(self.offset) }
    }

    fn waveform(&self, ui: &Ui, rect: egui::Rect, progress: f32) {
        let p = ui.painter();
        p.rect_filled(rect, egui::CornerRadius::same(10), theme::PANEL);
        let inner = rect.shrink2(vec2(8.0, 12.0));
        let bars = (inner.width() / 3.0) as usize;
        let max = self.peaks.iter().fold(0.05f32, |m, v| m.max(*v));
        for b in 0..bars {
            let (a, z) = (b * self.peaks.len() / bars, ((b + 1) * self.peaks.len() / bars).max(b * self.peaks.len() / bars + 1));
            let v = self.peaks[a.min(self.peaks.len().saturating_sub(1))..z.min(self.peaks.len())].iter().fold(0.0f32, |m, v| m.max(*v));
            let x = inner.left() + (b as f32 + 0.5) * inner.width() / bars as f32;
            let h = (v / max * inner.height() * 0.5).max(1.0);
            let color = if (b as f32) < progress * bars as f32 { theme::ACCENT } else { theme::LINE.gamma_multiply(1.8) };
            p.line_segment(
                [egui::pos2(x, inner.center().y - h), egui::pos2(x, inner.center().y + h)],
                egui::Stroke::new(2.0, color),
            );
        }
    }

    fn save(&self) -> Option<String> {
        let name = self.name.replace(['·', '/', ':'], "-");
        let path = rfd::FileDialog::new().set_file_name(format!("{name}.wav")).add_filter("WAV", &["wav"]).save_file()?;
        Some(match std::fs::write(&path, self.sound.as_ref()?.to_wav()) {
            Ok(()) => format!("Gespeichert: {}", path.display()),
            Err(e) => format!("Fehler: {e}"),
        })
    }
}

fn clock(s: f32) -> String {
    format!("{}:{:04.1}", (s / 60.0) as u32, s % 60.0)
}
