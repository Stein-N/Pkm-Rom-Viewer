//! Zoomable texture viewer.

use super::theme;
use eframe::egui::{self, Rect, Sense, Ui, Vec2, vec2};
use pkm_rom_viewer::scene::Texture;

/// Longest side of the pictures in the list
const THUMB: u32 = 128;

#[derive(Default)]
pub struct TextureView {
    name: String,
    textures: Vec<Texture>,
    thumbs: Vec<egui::TextureHandle>,
    /// The selected texture, each time at half the size
    levels: Vec<egui::TextureHandle>,
    selected: usize,
    zoom: f32,
    pan: Vec2,
    alpha: bool,
    /// Blend between pixels when enlarged
    smooth: bool,
}

/// Some textures keep data for the game in their alpha channel or none at all.
fn invisible(t: &Texture) -> bool {
    t.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0)
}

/// Half the size. Transparent pixels do not bleed their color.
fn halve(t: &Texture) -> Texture {
    let (w, h) = ((t.width / 2).max(1), (t.height / 2).max(1));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = ((2 * x + dx).min(t.width - 1), (2 * y + dy).min(t.height - 1));
                let p = &t.rgba[4 * (sy * t.width + sx) as usize..][..4];
                (0..3).for_each(|k| sum[k] += p[k] as u32 * p[3] as u32);
                sum[3] += p[3] as u32;
            }
            let a = sum[3].max(1);
            rgba.extend([sum[0] / a, sum[1] / a, sum[2] / a, sum[3] / 4].map(|v| v as u8));
        }
    }
    Texture { name: t.name.clone(), width: w, height: h, rgba, format: t.format.clone() }
}

pub fn upload(ctx: &egui::Context, t: &Texture, nearest: bool) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgba_unmultiplied([t.width as usize, t.height as usize], &t.rgba);
    // Only enlarged pictures may show their pixels; skipping some looks bad.
    let magnification = if nearest { egui::TextureFilter::Nearest } else { egui::TextureFilter::Linear };
    let options = egui::TextureOptions { magnification, ..egui::TextureOptions::LINEAR };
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
    /// `pixels` is for games whose pictures are made of visible pixels.
    pub fn set(&mut self, ctx: &egui::Context, name: String, textures: Vec<Texture>, pixels: bool) {
        // Small pictures are pixel art on every platform.
        let smooth = !pixels && textures.iter().any(|t| t.width.max(t.height) > 64);
        *self = Self { name, textures, zoom: 0.0, alpha: true, smooth, ..Default::default() };
        self.thumbs = self
            .textures
            .iter()
            .map(|t| {
                let mut t = self.look(t);
                while t.width.max(t.height) > THUMB {
                    t = halve(&t);
                }
                upload(ctx, &t, false)
            })
            .collect();
        self.refresh(ctx);
    }

    /// The texture as it is shown.
    fn look(&self, t: &Texture) -> Texture {
        let mut t = t.clone();
        if !self.alpha || invisible(&t) {
            t.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        }
        t
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        self.levels.clear();
        let Some(mut t) = self.textures.get(self.selected).map(|t| self.look(t)) else { return };
        self.levels.push(upload(ctx, &t, !self.smooth));
        while t.width.max(t.height) > 64 {
            t = halve(&t);
            self.levels.push(upload(ctx, &t, false));
        }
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
            if theme::toggle(ui, &mut self.smooth, "Geglättet").on_hover_text("Weiche Übergänge beim Vergrößern").changed() {
                self.refresh(ui.ctx());
            }
        });
        if invisible(&self.textures[self.selected]) {
            ui.label(theme::muted("Im Spiel vollständig durchsichtig, hier deckend gezeigt"));
        }
        if ui.button("Als PNG speichern").clicked() {
            message = save(&self.look(&self.textures[self.selected]));
        }
        if self.textures.len() > 1 {
            ui.add_space(4.0);
            ui.label(theme::heading(format!("{} TEXTUREN", self.textures.len())));
            let before = self.selected;
            egui::ScrollArea::vertical().id_salt("set").auto_shrink(false).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (i, (t, h)) in self.textures.iter().zip(&self.thumbs).enumerate() {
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
                self.refresh(ui.ctx());
            }
        }
        message
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        ui.painter().rect_filled(rect, 0.0, theme::BG);
        let Some(t) = self.textures.get(self.selected).filter(|_| !self.levels.is_empty()) else { return };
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
        // The level closest to the size on screen
        let shown = self.zoom * ui.ctx().pixels_per_point();
        let level = (-shown.log2()).round().clamp(0.0, (self.levels.len() - 1) as f32) as usize;
        let whole = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        p.image(self.levels[level].id(), r, whole, egui::Color32::WHITE);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::testing::Driver;

    fn texture(size: u32, pixel: [u8; 4]) -> Texture {
        let rgba = pixel.repeat((size * size) as usize);
        Texture { name: "t".into(), width: size, height: size, rgba, format: String::new() }
    }

    #[test]
    fn halving_ignores_the_color_of_clear_pixels() {
        let mut t = texture(2, [0, 0, 0, 0]);
        t.rgba[..4].copy_from_slice(&[200, 100, 0, 255]);
        let half = halve(&t);
        assert_eq!((half.width, &half.rgba[..]), (1, &[200, 100, 0, 63][..]));
        assert_eq!(halve(&half).width, 1);
    }

    #[test]
    fn invisible_textures_are_shown_solid() {
        let mut d = Driver::new();
        let mut v = TextureView::default();
        d.frame(vec![], &mut |ui: &mut Ui| {
            v.set(ui.ctx(), "a".into(), vec![texture(256, [9, 9, 9, 0]), texture(8, [9, 9, 9, 100])], false);
            v.show(ui);
        });
        assert_eq!((v.levels.len(), v.thumbs[0].size(), v.smooth), (3, [128, 128], true));
        assert_eq!(v.look(&v.textures[0]).rgba[3], 255);
        assert_eq!(v.look(&v.textures[1]).rgba[3], 100);
    }
}
