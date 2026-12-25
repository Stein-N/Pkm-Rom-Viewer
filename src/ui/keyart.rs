//! Pictures of the games on the start page, loaded in the background.

use super::theme;
use eframe::egui::{self, Color32, CornerRadius, Rect, Ui, vec2};
use pkm_rom_viewer::keyart;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

const SIDE: f32 = 68.0;
const PAD: f32 = 8.0;
pub const ENTRY: egui::Vec2 = vec2(460.0, SIDE + 2.0 * PAD);

enum Art {
    Loading,
    Missing,
    Ready(egui::TextureHandle),
}

type Reply = (PathBuf, Option<egui::ColorImage>);

pub struct Keyarts {
    arts: HashMap<PathBuf, Art>,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
}

impl Keyarts {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self { arts: HashMap::new(), tx, rx }
    }

    pub fn is_loading(&self) -> bool {
        self.arts.values().any(|a| matches!(a, Art::Loading))
    }

    fn request(&mut self, ctx: &egui::Context, game: &Path, store: Option<PathBuf>) {
        if self.arts.contains_key(game) {
            return;
        }
        self.arts.insert(game.to_owned(), Art::Loading);
        let size = (SIDE * ctx.pixels_per_point()).round() as u32;
        let (tx, ctx, game) = (self.tx.clone(), ctx.clone(), game.to_owned());
        std::thread::spawn(move || {
            // A damaged file only costs its picture.
            let load = std::panic::AssertUnwindSafe(|| keyart::load(&game, store.as_deref(), size));
            let art = std::panic::catch_unwind(load).ok().flatten();
            let art = art.map(|i| egui::ColorImage::from_rgba_unmultiplied([size as usize; 2], i.as_raw()));
            let _ = tx.send((game, art));
            ctx.request_repaint();
        });
    }

    /// Wide button with the picture on the left and both lines next to it.
    pub fn entry(&mut self, ui: &mut Ui, game: &Path, store: Option<PathBuf>, title: &str, detail: &str) -> bool {
        self.request(ui.ctx(), game, store);
        while let Ok((path, art)) = self.rx.try_recv() {
            let art = art.map(|i| ui.ctx().load_texture("keyart", i, egui::TextureOptions::LINEAR));
            self.arts.insert(path, art.map_or(Art::Missing, Art::Ready));
        }

        let (rect, resp) = ui.allocate_exact_size(ENTRY, egui::Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{title}, {detail}")));
        let fill = if resp.hovered() || resp.has_focus() { theme::HOVER } else { theme::CARD };
        ui.painter().rect_filled(rect, CornerRadius::same(10), fill);

        let art = Rect::from_min_size(rect.min + vec2(PAD, PAD), vec2(SIDE, SIDE));
        let corners = CornerRadius::same(6);
        match self.arts.get(game) {
            Some(Art::Ready(t)) => {
                egui::Image::new(t).corner_radius(corners).paint_at(ui, art);
            }
            other => {
                ui.painter().rect_filled(art, corners, theme::BG);
                if matches!(other, Some(Art::Missing)) {
                    let initial = title.chars().next().unwrap_or('?').to_string();
                    let font = egui::FontId::proportional(26.0);
                    ui.painter().text(art.center(), egui::Align2::CENTER_CENTER, initial, font, theme::MUTED);
                }
            }
        }

        let left = art.right() + 14.0;
        let line = |text: &str, size, color: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), egui::FontId::proportional(size), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.right() - 14.0 - left);
            ui.painter().layout_job(job)
        };
        let (title, detail) = (line(title, 16.0, theme::TEXT), line(detail, 12.5, theme::MUTED));
        let gap = 3.0;
        let top = rect.center().y - (title.size().y + gap + detail.size().y) / 2.0;
        let below = top + title.size().y + gap;
        ui.painter().galley(egui::pos2(left, top), title, theme::TEXT);
        ui.painter().galley(egui::pos2(left, below), detail, theme::MUTED);
        resp.clicked()
    }
}
