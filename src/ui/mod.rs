pub mod agents;
pub mod browser;
pub mod data_view;
pub mod download;
pub mod home;
pub mod keyart;
pub mod map_view;
pub mod model_view;
pub mod pictures;
pub mod setup;
pub mod sound_view;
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

/// A file to put into the folder for exports
pub struct Output {
    pub name: String,
    pub extension: &'static str,
    pub data: anyhow::Result<Vec<u8>>,
}

impl Output {
    pub fn png(name: String, image: anyhow::Result<image::RgbaImage>) -> Self {
        let encode = |i: image::RgbaImage| {
            let mut out = std::io::Cursor::new(Vec::new());
            i.write_to(&mut out, image::ImageFormat::Png)?;
            Ok(out.into_inner())
        };
        Self { name, extension: "png", data: image.and_then(encode) }
    }
}

/// The last rendered image
pub fn snapshot(r: &Renderer, name: &str) -> Output {
    Output::png(format!("{name} – Ansicht"), r.read_back())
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
