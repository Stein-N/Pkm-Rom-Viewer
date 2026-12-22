//! Zoomable texture viewer.

use super::theme;
use eframe::egui::{self, Rect, Sense, Ui, Vec2, vec2};
use pkm_rom_viewer::scene::Texture;

#[derive(Default)]
pub struct TextureView {
    name: String,
    textures: Vec<Texture>,
    handles: Vec<egui::TextureHandle>,
    selected: usize,
    zoom: f32,
    pan: Vec2,
    alpha: bool,
}

pub fn upload(ctx: &egui::Context, t: &Texture, nearest: bool) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied([t.width as usize, t.height as usize], &t.rgba);
    let options = if nearest { egui::TextureOptions::NEAREST } else { egui::TextureOptions::LINEAR };
    ctx.load_texture(&t.name, image, options)
}

/// Paints an image centered in `area`, keeping its aspect ratio.
pub fn paint(ui: &Ui, h: &egui::TextureHandle, w: u32, hgt: u32, area: Rect) {
    let k = (area.width() / w as f32).min(area.height() / hgt as f32);
    let r = Rect::from_center_size(area.center(), vec2(w as f32 * k, hgt as f32 * k));
    let p = ui.painter().with_clip_rect(ui.clip_rect());
    theme::checkerboard(&p, r);
    p.image(h.id(), r, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
}

impl TextureView {
    pub fn set(&mut self, ctx: &egui::Context, name: String, textures: Vec<Texture>) {
        *self = Self { name, textures, zoom: 0.0, alpha: true, ..Default::default() };
        self.refresh(ctx);
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let opaque = |t: &Texture| {
            let mut t = t.clone();
            t.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
            t
        };
        self.handles =
            self.textures.iter().map(|t| if self.alpha { upload(ctx, t, true) } else { upload(ctx, &opaque(t), true) }).collect();
    }

    pub fn show_side(&mut self, ui: &mut Ui) -> Option<String> {
        let mut message = None;
        ui.label(egui::RichText::new(&self.name).size(17.0).strong());
        let t = self.textures.get(self.selected)?;
        theme::card().show(ui, |ui| {
            egui::Grid::new("tex_info").num_columns(2).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                for (k, v) in
                    [("Name", t.name.clone()), ("Größe", format!("{} × {}", t.width, t.height)), ("Format", t.format.clone())]
                {
                    ui.label(theme::muted(k));
                    ui.add(egui::Label::new(v).truncate());
                    ui.end_row();
                }
            });
        });
        ui.horizontal(|ui| {
            if theme::toggle(ui, &mut self.alpha, "Transparenz").changed() {
                self.refresh(ui.ctx());
            }
            if ui.button("Als PNG speichern").clicked() {
                message = save(&self.textures[self.selected]);
            }
        });
        if self.textures.len() > 1 {
            ui.add_space(4.0);
            ui.label(theme::heading(format!("{} TEXTUREN", self.textures.len())));
            let before = self.selected;
            egui::ScrollArea::vertical().id_salt("set").auto_shrink(false).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (i, (t, h)) in self.textures.iter().zip(&self.handles).enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::click());
                        if ui.is_rect_visible(rect) {
                            ui.painter().rect_filled(rect, 4.0, theme::CARD);
                            paint(ui, h, t.width, t.height, rect.shrink(3.0));
                            theme::outline(ui.painter(), rect, i == self.selected);
                        }
                        if resp.on_hover_text(&t.name).clicked() {
                            self.selected = i;
                        }
                    }
                });
            });
            if before != self.selected {
                (self.zoom, self.pan) = (0.0, Vec2::ZERO);
            }
        }
        message
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, theme::BG);
        let (Some(t), Some(h)) = (self.textures.get(self.selected), self.handles.get(self.selected)) else { return };
        let size = vec2(t.width as f32, t.height as f32);
        if self.zoom == 0.0 || resp.double_clicked() {
            let fit = (rect.width() / size.x).min(rect.height() / size.y) * 0.85;
            // Whole-number zoom keeps pixel art crisp.
            self.zoom = if fit >= 1.0 { fit.floor() } else { fit };
            self.pan = Vec2::ZERO;
        }
        self.pan += resp.drag_delta();
        if let Some(p) = resp.hover_pos() {
            let scroll = ui.input(|i| i.smooth_scroll_delta().y);
            if scroll != 0.0 {
                let old = self.zoom;
                self.zoom = (old * (scroll * 0.004).exp()).clamp(0.05, 64.0);
                // Zoom around the pointer.
                let rel = p - rect.center() - self.pan;
                self.pan -= rel * (self.zoom / old - 1.0);
            }
        }
        let r = Rect::from_center_size(rect.center() + self.pan, size * self.zoom);
        let p = ui.painter().with_clip_rect(rect);
        theme::checkerboard(&p, r);
        p.image(h.id(), r, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        let label = format!("{:.0} %", self.zoom * 100.0);
        p.text(
            rect.left_bottom() + vec2(14.0, -12.0),
            egui::Align2::LEFT_BOTTOM,
            label,
            egui::FontId::proportional(12.0),
            theme::MUTED,
        );
    }
}

fn save(t: &Texture) -> Option<String> {
    let path = rfd::FileDialog::new().set_file_name(format!("{}.png", t.name)).add_filter("PNG", &["png"]).save_file()?;
    let image = image::RgbaImage::from_raw(t.width, t.height, t.rgba.clone())?;
    Some(match image.save(&path) {
        Ok(()) => format!("Gespeichert: {}", path.display()),
        Err(e) => format!("Fehler: {e}"),
    })
}
