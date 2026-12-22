//! Free camera over a whole map.

use super::{Viewport, floating, theme};
use eframe::egui::{self, Rect, Sense, Ui, vec2};
use eframe::egui_wgpu;
use glam::Vec3;
use pkm_rom_viewer::render::{Camera, Renderer, WorldOptions};
use pkm_rom_viewer::world::{Place, World};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Places,
    Info,
}

pub struct WorldView {
    /// Created with the first map
    renderer: Option<Renderer>,
    viewport: Viewport,
    options: WorldOptions,
    labels: bool,
    moving: bool,
    current: Option<Current>,
    tab: Tab,
    search: String,
}

struct Current {
    world: World,
    path: String,
    variant: usize,
    /// The world still has to be sent to the graphics card.
    fresh: bool,
    flight: Option<Flight>,
    time: f32,
    in_view: usize,
}

/// Camera and where it is heading.
struct Flight {
    camera: Camera,
    goal: Option<(Vec3, f32)>,
    overview: Camera,
}

pub enum Action {
    Variant(usize),
    Message(String),
}

/// Viewport input of one frame, independent of the UI library.
#[derive(Default)]
struct Steering {
    /// Pixels
    turn: [f32; 2],
    /// Viewport heights
    shift: [f32; 2],
    zoom: f32,
    /// Right, up and forward in screen lengths
    fly: Vec3,
}

impl Flight {
    fn new(world: &World, aspect: f32) -> Self {
        let (lo, hi) = world.bounds();
        let mut camera = Camera::frame((lo, hi), aspect);
        (camera.yaw, camera.pitch) = (0.0, 0.95);
        Self { camera, goal: None, overview: camera }
    }

    fn visit(&mut self, p: &Place) {
        self.goal = Some((p.position, (p.radius * 2.6).max(self.overview.radius * 0.02)));
    }

    /// Returns whether the camera is still moving on its own.
    fn steer(&mut self, s: &Steering, dt: f32) -> bool {
        let c = &mut self.camera;
        c.yaw -= s.turn[0] * 0.006;
        c.pitch = (c.pitch + s.turn[1] * 0.006).clamp(0.04, 1.54);
        c.distance = (c.distance * s.zoom).clamp(c.radius * 0.003, c.radius * 4.0);
        let (sin, cos) = c.yaw.sin_cos();
        let (right, ahead) = (Vec3::new(cos, 0.0, -sin), Vec3::new(-sin, 0.0, -cos));
        // Dragging keeps the ground under the pointer.
        let height = 2.0 * c.distance * (Camera::FOV * 0.5).tan();
        let steep = c.pitch.sin().max(0.2);
        c.target += (ahead * s.shift[1] / steep - right * s.shift[0]) * height;
        c.target += (right * s.fly.x + Vec3::Y * s.fly.y + ahead * s.fly.z) * c.distance * dt;
        let reach = c.radius * 1.5;
        c.target = c.target.clamp(self.overview.target - reach, self.overview.target + reach);

        if s.shift != [0.0; 2] || s.fly != Vec3::ZERO || s.zoom != 1.0 {
            self.goal = None;
        }
        if let Some((to, distance)) = self.goal {
            let k = 1.0 - (-dt * 6.0).exp();
            c.target = c.target.lerp(to, k);
            c.distance += (distance - c.distance) * k;
            if c.target.distance(to) < distance * 0.002 && (c.distance / distance - 1.0).abs() < 0.002 {
                (c.target, c.distance) = (to, distance);
                self.goal = None;
            }
        }
        self.goal.is_some()
    }
}

fn steering(ui: &Ui, resp: &egui::Response) -> Steering {
    let mut s = Steering { zoom: 1.0, ..Default::default() };
    let (d, h) = (resp.drag_delta(), resp.rect.height().max(1.0));
    let shift = ui.input(|i| i.modifiers.shift);
    if resp.dragged_by(egui::PointerButton::Primary) && !shift {
        s.shift = [d.x / h, d.y / h];
    } else if resp.dragged() {
        s.turn = [d.x, d.y];
    }
    if resp.contains_pointer() {
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
        s.zoom = (-scroll * 0.0025).exp() / zoom;
    }
    if !ui.ctx().egui_wants_keyboard_input() {
        use egui::Key;
        ui.input(|i| {
            let axis = |plus, minus| f32::from(i.key_down(plus)) - f32::from(i.key_down(minus));
            let fly = Vec3::new(axis(Key::D, Key::A), axis(Key::E, Key::Q), axis(Key::W, Key::S));
            s.fly = fly * if shift { 2.4 } else { 0.8 };
        });
    }
    s
}

impl WorldView {
    pub fn new() -> Self {
        Self {
            renderer: None,
            viewport: Viewport::default(),
            options: WorldOptions::default(),
            labels: true,
            moving: true,
            current: None,
            tab: Tab::Places,
            search: String::new(),
        }
    }

    pub fn clear(&mut self) {
        self.current = None;
        if let Some(r) = &mut self.renderer {
            r.set_world(None);
        }
    }

    pub fn set(&mut self, world: World, path: String, variant: usize) {
        // Another season keeps the camera.
        let before = self.current.take().filter(|c| c.path == path);
        let (flight, time) = before.map_or((None, 0.0), |c| (c.flight, c.time));
        self.tab = if world.places.is_empty() { Tab::Info } else { Tab::Places };
        self.current = Some(Current { world, path, variant, fresh: true, flight, time, in_view: 0 });
    }

    /// Flies to the first place containing `name`.
    pub fn visit(&mut self, name: &str) {
        let Some(c) = &mut self.current else { return };
        let mut f = Flight::new(&c.world, 1.5);
        if let Some(p) = c.world.places.iter().find(|p| p.name.contains(name)) {
            f.visit(p);
        }
        c.flight = Some(f);
    }

    pub fn show_side(&mut self, ui: &mut Ui) -> Option<Action> {
        let c = self.current.as_mut()?;
        let mut action = None;
        ui.label(egui::RichText::new(&c.world.name).size(17.0).strong());
        if c.world.variants.len() > 1 {
            let mut v = c.variant;
            let list: Vec<_> = c.world.variants.iter().cloned().enumerate().collect();
            if theme::segmented(ui, &mut v, &list) {
                action = Some(Action::Variant(v));
            }
        }
        if !c.world.places.is_empty() {
            let tabs = [(Tab::Places, format!("Orte {}", c.world.places.len())), (Tab::Info, "Info".into())];
            theme::segmented(ui, &mut self.tab, &tabs);
        }
        ui.add_space(2.0);
        match self.tab {
            Tab::Places => places(ui, c, &mut self.search),
            Tab::Info => info(ui, c),
        }
        action
    }

    pub fn show(&mut self, ui: &mut Ui, state: &egui_wgpu::RenderState) -> Option<Action> {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let c = self.current.as_mut()?;
        let renderer =
            self.renderer.get_or_insert_with(|| Renderer::new(state.device.clone(), state.queue.clone()));
        if std::mem::take(&mut c.fresh) {
            renderer.set_world(Some(&c.world));
        }
        let aspect = rect.width() / rect.height().max(1.0);
        if resp.double_clicked() {
            c.flight = None;
        }
        let flight = c.flight.get_or_insert_with(|| Flight::new(&c.world, aspect));
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        let steering = steering(ui, &resp);
        let animated = self.moving && !c.world.motions.is_empty();
        if flight.steer(&steering, dt) || steering.fly != Vec3::ZERO || animated {
            ui.ctx().request_repaint();
        }
        if animated {
            c.time += dt;
        }

        let scale = ui.ctx().pixels_per_point();
        let size = [(rect.width() * scale) as u32, (rect.height() * scale) as u32];
        let camera = flight.camera;
        let (view, recreated, in_view) = renderer.render_world(&c.world, &camera, &self.options, c.time, size);
        c.in_view = in_view;
        self.viewport.paint(ui, rect, state, view, recreated);
        if self.labels {
            for (p, at) in labels(&c.world.places, &camera, rect) {
                name_tag(ui, rect, at, &p.name);
            }
        }

        let mut action = None;
        floating(ui, rect, "world_options", egui::Align2::RIGHT_TOP, &mut |ui| {
            ui.horizontal(|ui| {
                let o = &mut self.options;
                theme::toggle(ui, &mut o.objects, "Objekte").on_hover_text("Einzeln platzierte Gebäude, Türen und Gegenstände");
                if c.world.has_backdrop() {
                    theme::toggle(ui, &mut o.backdrop, "Kulisse").on_hover_text("Gemalter Himmel und Fernsicht");
                }
                if !c.world.places.is_empty() {
                    theme::toggle(ui, &mut self.labels, "Ortsnamen");
                }
                theme::toggle(ui, &mut self.moving, "Animation");
                theme::toggle(ui, &mut o.textures, "Texturen");
                theme::toggle(ui, &mut o.wireframe, "Drahtgitter");
                ui.separator();
                if ui.button("Übersicht").on_hover_text("Auch per Doppelklick").clicked() {
                    c.flight = None;
                }
                if ui.button("Als PNG").clicked() {
                    action = Some(Action::Message(super::save_png(renderer, &c.world.name)));
                }
            });
        });
        floating(ui, rect, "world_help", egui::Align2::LEFT_BOTTOM, &mut |ui| {
            ui.label(theme::muted("Ziehen: bewegen  ·  Rechte Maustaste: drehen  ·  Mausrad: zoomen  ·  WASD, Q, E: fliegen"));
        });
        action
    }
}

/// Screen positions of place names without overlaps. Towns come first, then
/// large places and those close to the camera.
fn labels<'a>(places: &'a [Place], camera: &Camera, rect: Rect) -> Vec<(&'a Place, egui::Pos2)> {
    let eye = camera.eye();
    let mut list: Vec<_> = places
        .iter()
        .filter_map(|p| {
            let [x, y] = camera.project(p.position, rect.width() / rect.height().max(1.0))?;
            let at = rect.min + vec2(x * rect.width(), y * rect.height());
            rect.shrink(20.0).contains(at).then_some(((p.is_route(), -p.radius, p.position.distance(eye)), p, at))
        })
        .collect();
    list.sort_by(|a, b| a.0.0.cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)).then(a.0.2.total_cmp(&b.0.2)));
    let mut out: Vec<(&Place, egui::Pos2)> = Vec::new();
    for (_, p, at) in list {
        if out.iter().all(|(_, o)| (o.x - at.x).abs() > 96.0 || (o.y - at.y).abs() > 24.0) {
            out.push((p, at));
        }
    }
    out
}

fn name_tag(ui: &Ui, rect: Rect, at: egui::Pos2, name: &str) {
    let painter = ui.painter().with_clip_rect(rect);
    let text = painter.layout_no_wrap(name.to_owned(), egui::FontId::proportional(12.5), theme::TEXT);
    let frame = Rect::from_center_size(at, text.size() + vec2(14.0, 6.0));
    painter.rect_filled(frame, 6.0, egui::Color32::from_black_alpha(170));
    painter.galley(frame.min + vec2(7.0, 3.0), text, theme::TEXT);
}

fn places(ui: &mut Ui, c: &mut Current, search: &mut String) {
    let edit = egui::TextEdit::singleline(search)
        .hint_text("Ort suchen …")
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::symmetric(10, 6));
    ui.add(edit);
    let needle = search.to_lowercase();
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().id_salt("places").auto_shrink(false).show(ui, |ui| {
        for p in c.world.places.iter().filter(|p| p.name.to_lowercase().contains(&needle)) {
            if theme::row(ui, false, &p.name, "", 0.0).clicked() {
                c.flight.get_or_insert_with(|| Flight::new(&c.world, 1.5)).visit(p);
                ui.ctx().request_repaint();
            }
        }
    });
}

fn info(ui: &mut Ui, c: &Current) {
    let w = &c.world;
    let rows = [
        ("Kartenteile", format!("{} (sichtbar {})", w.cells.len(), c.in_view)),
        ("Platzierte Objekte", w.objects.to_string()),
        ("Dreiecke", w.triangles().to_string()),
        ("Materialien", w.materials.len().to_string()),
        ("Texturen", w.textures.len().to_string()),
        ("Animierte Materialien", w.motions.len().to_string()),
    ];
    theme::card().show(ui, |ui| {
        egui::Grid::new("world_info").num_columns(2).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
            for (k, v) in rows {
                ui.label(theme::muted(k));
                ui.label(v);
                ui.end_row();
            }
        });
    });
    ui.add_space(4.0);
    ui.label(theme::heading("PFAD"));
    ui.add(egui::Label::new(theme::muted(&c.path)).wrap().selectable(true));
    ui.add_space(6.0);
    ui.label(theme::heading("BEDIENUNG"));
    ui.label(theme::muted(
        "Ziehen: über die Karte bewegen\nRechte Maustaste oder Umschalt: drehen und neigen\nMausrad: zoomen\n\
         W A S D: fliegen, mit Umschalt schneller\nQ und E: tiefer und höher\nDoppelklick: Übersicht",
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flight() -> Flight {
        let camera = Camera { yaw: 0.0, pitch: 1.0, distance: 100.0, target: Vec3::ZERO, radius: 1000.0 };
        Flight { camera, goal: None, overview: camera }
    }
    fn place(name: &str, x: f32) -> Place {
        Place { name: name.into(), position: Vec3::X * x, radius: 50.0 }
    }

    #[test]
    fn keys_fly_along_the_view() {
        let mut f = flight();
        f.camera.yaw = std::f32::consts::FRAC_PI_2;
        f.steer(&Steering { fly: Vec3::Z, zoom: 1.0, ..Default::default() }, 0.1);
        // Looking along -X after a quarter turn
        assert!(f.camera.target.distance(Vec3::X * -10.0) < 1e-3, "{:?}", f.camera.target);
    }

    #[test]
    fn dragging_moves_the_ground_with_the_pointer() {
        let mut f = flight();
        let before = f.camera.project(Vec3::ZERO, 1.0).unwrap();
        f.steer(&Steering { shift: [0.1, 0.05], zoom: 1.0, ..Default::default() }, 0.01);
        let after = f.camera.project(Vec3::ZERO, 1.0).unwrap();
        assert!((after[0] - before[0] - 0.1).abs() < 0.01, "{before:?} {after:?}");
        assert!((after[1] - before[1] - 0.05).abs() < 0.01, "{before:?} {after:?}");
    }

    #[test]
    fn a_visit_arrives_and_input_cancels_it() {
        let mut f = flight();
        f.visit(&place("Ziel", 300.0));
        for _ in 0..200 {
            f.steer(&Steering { zoom: 1.0, ..Default::default() }, 0.02);
        }
        assert!(f.goal.is_none() && f.camera.target == Vec3::X * 300.0);
        f.visit(&place("Zurück", 0.0));
        f.steer(&Steering { fly: Vec3::X, zoom: 1.0, ..Default::default() }, 0.02);
        assert!(f.goal.is_none());
    }

    #[test]
    fn labels_do_not_overlap() {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0));
        let places = [place("A", 0.0), place("B", 0.5), place("C", 20.0), place("Weit weg", 5000.0)];
        let names: Vec<_> = labels(&places, &flight().camera, rect).iter().map(|l| l.0.name.as_str()).collect();
        assert_eq!(names, ["A", "C"]);
        let large = [place("Klein", 0.0), Place { radius: 90.0, ..place("Groß", 0.5) }];
        assert_eq!(labels(&large, &flight().camera, rect)[0].0.name, "Groß");
    }
}
