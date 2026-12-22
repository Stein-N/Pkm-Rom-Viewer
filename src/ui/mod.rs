pub mod browser;
pub mod model_view;
pub mod sound_view;
pub mod texture_view;
pub mod theme;

/// Drives widgets with simulated input, without a window or GPU.
#[cfg(test)]
pub mod testing {
    use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Ui, vec2};

    pub struct Driver {
        pub ctx: egui::Context,
        time: f64,
    }

    impl Driver {
        pub fn new() -> Self {
            let ctx = egui::Context::default();
            super::theme::apply(&ctx);
            Self { ctx, time: 0.0 }
        }

        pub fn frame(&mut self, events: Vec<Event>, ui: &mut dyn FnMut(&mut Ui)) {
            self.time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, vec2(400.0, 600.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let _ = self.ctx.run_ui(input, |root| ui(root));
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
