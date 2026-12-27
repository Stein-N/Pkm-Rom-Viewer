pub mod agents;
pub mod browser;
pub mod download;
pub mod home;
pub mod keyart;
pub mod model_view;
pub mod setup;
pub mod sound_view;
pub mod texture_view;
pub mod theme;
pub mod update;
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
        .show(ui.ctx(), |ui| theme::overlay().show(ui, |ui| add(ui)));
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
