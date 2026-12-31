pub mod agents;
pub mod browser;
pub mod data_view;
pub mod download;
pub mod home;
pub mod keyart;
pub mod licenses;
pub mod map_view;
pub mod model_view;
pub mod pictures;
pub mod setup;
pub mod sound_view;
pub mod steps;
pub mod texture_view;
pub mod theme;
pub mod update;
pub mod world_marks;
pub mod world_view;

use eframe::egui::{self, Rect, Ui};
use eframe::{egui_wgpu, wgpu};
use pkm_rom_viewer::library::Kind;
use pkm_rom_viewer::render::Renderer;

/// Shows the output of a [`Renderer`] as an image.
#[derive(Default)]
pub struct Viewport(Option<egui::TextureId>);

impl Viewport {
    pub fn paint(
        &mut self, ui: &Ui, rect: Rect, state: &egui_wgpu::RenderState, view: &wgpu::TextureView, recreated: bool,
    ) {
        let mut renderer = state.renderer.write();
        let filter = wgpu::FilterMode::Linear;
        let id = *self.0.get_or_insert_with(|| renderer.register_native_texture(&state.device, view, filter));
        if recreated {
            renderer.update_egui_texture_from_wgpu_texture(&state.device, view, filter, id);
        }
        drop(renderer);
        let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(id, rect, uv, egui::Color32::WHITE);
    }
}

/// A panel over the viewport, in one of its corners.
pub fn floating(ui: &Ui, rect: Rect, id: &str, align: egui::Align2, add: &mut dyn FnMut(&mut Ui)) {
    let offset = -align.to_sign() * 12.0;
    egui::Area::new(ui.scope_id().with(id))
        .order(egui::Order::Middle)
        .constrain_to(rect)
        .pivot(align)
        .fixed_pos(align.pos_in_rect(&rect) + offset)
        .show(ui.ctx(), |ui| {
            // With large letters, rows of buttons may need a second line.
            ui.set_max_width((rect.width() - 48.0).max(120.0));
            theme::overlay().show(ui, |ui| add(ui))
        });
}

/// A speech bubble for something on a map. It belongs to its place there and
/// moves out of view together with it.
#[derive(Default)]
pub struct Bubble {
    /// What it is about
    of: Option<egui::Id>,
    /// Size in the last frame
    size: Option<egui::Vec2>,
    /// Direction from the place to the bubble, 1 or -1 on each axis
    side: Option<egui::Vec2>,
}

impl Bubble {
    /// Between the place and the closest corner of the bubble
    const GAP: f32 = 34.0;

    /// Forgets where it was, so that it looks for a free side again.
    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Shows it at `tip`, a position on screen, within the map in `rect`.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, of: impl std::hash::Hash + std::fmt::Debug, tip: egui::Pos2, add: &mut dyn FnMut(&mut Ui)) {
        let of = egui::Id::unique(of);
        if self.of != Some(of) {
            *self = Self { of: Some(of), ..Self::default() };
        }
        let known = self.size;
        let size = known.unwrap_or(egui::vec2(280.0, 60.0));
        // The side stays while the map moves, otherwise the bubble would jump.
        if known.is_some() && self.side.is_none() {
            let free = |before: f32, after: f32, need: f32| if after >= need || after >= before { 1.0 } else { -1.0 };
            let need = size + egui::Vec2::splat(Self::GAP);
            self.side = Some(egui::vec2(free(tip.x - rect.left(), rect.right() - tip.x, need.x), free(tip.y - rect.top(), rect.bottom() - tip.y, need.y)));
        }
        let side = self.side.unwrap_or(egui::Vec2::splat(1.0));
        let corner = tip + side * Self::GAP;
        let area = Rect::from_two_pos(corner, corner + side * size);
        if known.is_some() && !area.expand(Self::GAP).intersects(rect) {
            return;
        }
        // Part of the map's own layer: below its toolbars and cut off at its edge
        let space = Rect::from_min_size(area.min, egui::vec2(280.0, f32::INFINITY));
        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(("bubble", of)).max_rect(space));
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        if known.is_none() {
            // Its size is only known after the first time.
            ui.set_invisible();
        } else {
            // The map does not notice the mouse here.
            ui.interact(area, ui.scope_id().with("back"), egui::Sense::click_and_drag());
        }
        let back = ui.painter().add(egui::Shape::Noop);
        let style = theme::overlay();
        let shown = egui::Frame::new().inner_margin(style.inner_margin).show(&mut ui, |ui| add(ui)).response.rect;
        if self.size != Some(shown.size()) {
            self.size = Some(shown.size());
            ui.ctx().request_repaint();
        }
        let fill = style.fill.to_opaque();
        let line = egui::Stroke::new(1.0, theme::MUTED);
        let from = [corner + egui::vec2(side.x * 30.0, side.y), corner + egui::vec2(side.x, side.y * 30.0)];
        let mut shapes = vec![
            egui::Shape::rect_filled(shown, style.corner_radius, fill),
            egui::Shape::rect_stroke(shown, style.corner_radius, line, egui::StrokeKind::Inside),
            egui::Shape::convex_polygon(vec![tip, from[0], from[1]], fill, egui::Stroke::NONE),
        ];
        shapes.extend(from.map(|f| egui::Shape::line_segment([tip, f], line)));
        ui.painter().set(back, egui::Shape::Vec(shapes));
    }
}

/// Moving and zooming a picture with the mouse
#[derive(Default)]
pub struct Pan {
    /// Points on screen for each pixel; 0 until the picture was fitted
    pub zoom: f32,
    pan: egui::Vec2,
    /// Pixel to put into the middle, and how large
    center: Option<(egui::Pos2, f32)>,
}

impl Pan {
    pub fn center_on(&mut self, pixel: egui::Pos2, zoom: f32) {
        self.center = Some((pixel, zoom));
    }

    /// Follows the mouse and returns where the picture is. At first it fills
    /// the given part of the space.
    pub fn update(&mut self, ui: &Ui, resp: &egui::Response, rect: Rect, size: egui::Vec2, part: f32) -> Rect {
        if self.zoom == 0.0 || resp.double_clicked() {
            let fit = (rect.width() / size.x).min(rect.height() / size.y) * part;
            // Whole-number zoom keeps pixel art crisp.
            self.zoom = if fit >= 1.0 { fit.floor() } else { fit };
            self.pan = egui::Vec2::ZERO;
        }
        if let Some((pixel, zoom)) = self.center.take() {
            self.zoom = self.zoom.max(zoom);
            self.pan = (size / 2.0 - pixel.to_vec2()) * self.zoom;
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
        Rect::from_center_size(rect.center() + self.pan, size * self.zoom)
    }
}

/// "1 Modell", "12 Texturen"
pub fn amount(kind: Kind, n: usize) -> String {
    let (one, many) = match kind {
        Kind::Texture => ("Textur", "Texturen"),
        Kind::World => ("Karte", "Karten"),
        Kind::Sound => ("Sound", "Sounds"),
        _ => ("Modell", "Modelle"),
    };
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Where a file belongs in the folder for exports
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// The asset with this number
    Asset(usize),
    /// One of the pictures of this texture, all of which have a name
    Picture(usize, Vec<String>, usize),
    /// Path without an extension
    File(String),
    /// A snapshot with this name, never replaces an earlier one
    Snapshot(String),
}

/// A file to put into the folder for exports
pub struct Output {
    pub place: Place,
    pub extension: &'static str,
    pub data: anyhow::Result<Vec<u8>>,
}

impl Output {
    pub fn png(place: Place, image: anyhow::Result<image::RgbaImage>) -> Self {
        let encode = |i: image::RgbaImage| {
            let mut out = std::io::Cursor::new(Vec::new());
            i.write_to(&mut out, image::ImageFormat::Png)?;
            Ok(out.into_inner())
        };
        Self { place, extension: "png", data: image.and_then(encode) }
    }
}

/// The last rendered image
pub fn snapshot(r: &Renderer, name: &str) -> Output {
    Output::png(Place::Snapshot(name.to_owned()), r.read_back())
}

#[cfg(test)]
mod tests {
    use super::testing::Driver;
    use super::*;
    use egui::{Pos2, pos2, vec2};

    /// Shows a bubble with a square of 100 points at each of the places and
    /// returns where the square was last.
    fn places(tips: &[Pos2]) -> Vec<Pos2> {
        let (mut d, mut b) = (Driver::wide(), Bubble::default());
        let mut show = |tip: Pos2| {
            let mut at = Pos2::ZERO;
            for _ in 0..3 {
                d.frame(vec![], &mut |ui| {
                    let rect = ui.max_rect();
                    b.show(ui, rect, 1, tip, &mut |ui| at = ui.allocate_exact_size(vec2(100.0, 100.0), egui::Sense::hover()).0.min);
                });
            }
            at
        };
        tips.iter().map(|t| show(*t)).collect()
    }

    #[test]
    fn a_bubble_moves_with_its_place() {
        // Also to where a new one would open on the other side
        let tips = [pos2(300.0, 300.0), pos2(340.0, 250.0), pos2(1200.0, 700.0)];
        let at = places(&tips);
        assert!(at[0].x > tips[0].x && at[0].y > tips[0].y);
        assert!(at.iter().zip(tips).all(|(a, t)| *a - t == at[0] - tips[0]), "{at:?}");
    }

    #[test]
    fn a_bubble_opens_where_there_is_room() {
        let tip = pos2(1200.0, 700.0);
        let at = places(&[tip])[0];
        assert!(at.x + 100.0 < tip.x && at.y + 100.0 < tip.y, "{at:?}");
    }
}

/// Drives widgets with simulated input, without a window or GPU.
#[cfg(test)]
pub mod testing {
    use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Ui, vec2};

    pub struct Driver {
        pub ctx: egui::Context,
        time: f64,
        size: egui::Vec2,
    }

    impl Driver {
        pub fn new() -> Self {
            let ctx = egui::Context::default();
            super::theme::apply(&ctx);
            Self { ctx, time: 0.0, size: vec2(400.0, 600.0) }
        }

        /// As large as a small window of the program
        pub fn wide() -> Self {
            Self { size: vec2(1240.0, 800.0), ..Self::new() }
        }

        pub fn frame(&mut self, events: Vec<Event>, ui: &mut dyn FnMut(&mut Ui)) {
            self.time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            // Nothing is drawn, and egui insists on having its textures handled.
            self.ctx.run_ui(input, |root| ui(root)).textures_delta.clear();
        }

        pub fn click(&mut self, pos: Pos2, ui: &mut dyn FnMut(&mut Ui)) {
            let button = |pressed| Event::PointerButton {
                pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)], ui);
            self.frame(vec![button(true)], ui);
            self.frame(vec![button(false)], ui);
            self.frame(vec![], ui);
        }

        pub fn drag(&mut self, from: Pos2, to: Pos2, button: PointerButton, ui: &mut dyn FnMut(&mut Ui)) {
            let press = |pos, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![Event::PointerMoved(from)], ui);
            self.frame(vec![press(from, true)], ui);
            for i in 1..=4 {
                self.frame(vec![Event::PointerMoved(from + (to - from) * (i as f32 / 4.0))], ui);
            }
            self.frame(vec![press(to, false)], ui);
        }

        pub fn key(&mut self, key: egui::Key, ui: &mut dyn FnMut(&mut Ui)) {
            let event =
                |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
            self.frame(vec![event(true)], ui);
            self.frame(vec![event(false)], ui);
        }
    }
}
