//! Free camera over a whole map.

use super::data_view::Go;
use super::map_view::{extent, in_meters, position};
use super::world_marks::{Known, Marks, matrix_of};
use super::{Viewport, floating, theme};
use eframe::egui::{self, Rect, Sense, Ui, vec2};
use eframe::egui_wgpu;
use glam::Vec3;
use pkm_rom_viewer::library::Kind;
use pkm_rom_viewer::render::{Camera, Renderer, WorldOptions};
use pkm_rom_viewer::world::{Place, Terrain, World};
use serde_json::Value;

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
    marks: Marks,
    /// Worlds one came from through warps, with the camera there
    back: Vec<(String, Camera)>,
    /// What to do in the world with this path once it is loaded
    pending: Option<(String, Arrival)>,
}

#[derive(Clone)]
enum Arrival {
    /// Map and field
    Field(String, f32, f32),
    Camera(Camera),
    /// Map and something on it, e.g. `warps/0`
    Thing(String, String),
}

struct Current {
    world: World,
    /// Number of the asset
    asset: usize,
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
    /// Target, distance and pitch
    goal: Option<(Vec3, f32, f32)>,
    overview: Camera,
    /// Smoothed height of the terrain below the target
    ground: Option<f32>,
}

pub enum Action {
    /// Show this asset in another variant
    Variant(usize, usize),
    /// Write the map, by the number of its asset, with all models in this variant
    Export(usize, usize),
    Save(super::Output),
    /// Show another world, by the number of its asset
    Load(usize),
    /// Show something in the tab for data
    Data(Go),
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
        if let Some(part) = world.focus {
            let near = Camera::frame(part, aspect);
            (camera.target, camera.distance) = (near.target, near.distance);
        }
        (camera.yaw, camera.pitch) = (0.0, 0.95);
        Self { camera, goal: None, overview: camera, ground: None }
    }

    fn visit(&mut self, p: &Place, terrain: &Terrain) {
        let mut c = self.camera;
        (c.target, c.distance) = (p.position, (p.radius * 2.6).max(c.radius * 0.02));
        // Look over the hills in front of the place.
        let hidden = |c: &Camera| {
            (0..36).map(|k| c.eye().lerp(c.target, k as f32 / 40.0)).any(|p| terrain.at(p.x, p.z).is_some_and(|h| h > p.y))
        };
        while c.pitch < 1.35 && hidden(&c) {
            c.pitch += 0.05;
        }
        self.goal = Some((c.target, c.distance, c.pitch));
    }

    /// Returns whether the camera is still moving on its own.
    fn steer(&mut self, s: &Steering, terrain: &Terrain, dt: f32) -> bool {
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
        if let Some(goal) = self.goal.as_mut().filter(|_| s.turn != [0.0; 2]) {
            goal.2 = c.pitch;
        }
        if let Some((to, distance, pitch)) = self.goal {
            let k = 1.0 - (-dt * 6.0).exp();
            c.target = c.target.lerp(to, k);
            c.distance += (distance - c.distance) * k;
            c.pitch += (pitch - c.pitch) * k;
            if c.target.distance(to) < distance * 0.002 && (c.distance / distance - 1.0).abs() < 0.002 {
                (c.target, c.distance, c.pitch) = (to, distance, pitch);
                self.goal = None;
            }
        }
        // Hills lift the camera, unless it is on its way to a place.
        let settling = match (terrain.at(c.target.x, c.target.z), self.ground) {
            (Some(now), Some(before)) if self.goal.is_none() => {
                let rise = (now - before) * (1.0 - (-dt * 8.0).exp());
                c.target.y += rise;
                self.ground = Some(before + rise);
                rise.abs() > 0.01
            }
            (now, _) => {
                self.ground = now;
                false
            }
        };
        settling || self.goal.is_some()
    }

    /// The camera, tilted so far that it does not look out of the ground.
    fn view(&self, terrain: &Terrain) -> Camera {
        let mut c = self.camera;
        let clear = (c.distance * 0.02).max(1.0);
        let buried = |c: &Camera| terrain.at(c.eye().x, c.eye().z).is_some_and(|h| c.eye().y < h + clear);
        while c.pitch < 1.5 && buried(&c) {
            c.pitch += 0.01;
        }
        c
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
    if resp.hovered() {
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
            marks: Marks::default(),
            back: Vec::new(),
            pending: None,
        }
    }

    pub fn clear(&mut self) {
        self.current = None;
        self.marks.leave();
        self.back.clear();
        self.pending = None;
        if let Some(r) = &mut self.renderer {
            r.set_world(None);
        }
    }

    pub fn set(&mut self, asset: usize, world: World, path: String, variant: usize) {
        // Another season keeps the camera.
        let before = self.current.take().filter(|c| c.path == path);
        if before.is_none() {
            self.marks.leave();
        }
        self.marks.enter(&world);
        let (flight, time) = before.map_or((None, 0.0), |c| (c.flight, c.time));
        self.tab = if world.places.is_empty() { Tab::Info } else { Tab::Places };
        self.current = Some(Current { world, asset, path, variant, fresh: true, flight, time, in_view: 0 });
    }

    /// Whether the data of the game are needed to show what is on the maps
    pub fn wants_data(&self) -> bool {
        self.current.as_ref().is_some_and(|c| c.world.matrix.is_some() || c.world.map.is_some()) && (self.marks.active() || self.pending.is_some())
    }

    /// The data cannot be read.
    pub fn no_data(&mut self) {
        self.marks.switch(false);
        self.pending = None;
    }

    /// Goes where a warp leads. That may be another world.
    fn go(&mut self, to: Go, k: &Known) -> Option<Action> {
        let Go::Place(map, x, y) = to else { return Some(Action::Data(to)) };
        let c = self.current.as_ref()?;
        if let Some(r) = k.data.get(&map).filter(|r| in_meters(&r.value)) {
            // Areas are shown in the world they are a part of.
            let own = |v: &Value| v["world_view"].as_str().map(str::to_owned);
            let whole = || own(&k.data.get(r.value["part_of"].as_str()?)?.value);
            let Some(path) = own(&r.value).or_else(whole).filter(|p| k.source.assets().iter().any(|a| a.path == *p)) else {
                return Some(Action::Data(Go::Place(map, x, y)));
            };
            if let Some(f) = &c.flight {
                self.back.push((c.path.clone(), f.camera));
            }
            return self.travel(path, Arrival::Field(map, x, y), k);
        }
        let matrix = matrix_of(k.data, &map)?;
        let assets = k.source.assets();
        let end = format!("#{matrix}");
        let here = c.world.matrix == Some(matrix) || c.world.grids.iter().any(|g| g.matrix == matrix);
        let path = if here { Some(c.path.clone()) } else { assets.iter().find(|a| a.kind == Kind::World && a.path.ends_with(&end)).map(|a| a.path.clone()) };
        let Some(path) = path else { return Some(Action::Data(Go::Place(map, x, y))) };
        if let Some(f) = &c.flight {
            self.back.push((c.path.clone(), f.camera));
        }
        self.travel(path, Arrival::Field(map, x, y), k)
    }

    fn travel(&mut self, path: String, to: Arrival, k: &Known) -> Option<Action> {
        let here = self.current.as_ref().is_some_and(|c| c.path == path);
        let load = k.source.assets().iter().position(|a| a.path == path).filter(|_| !here);
        self.pending = Some((path, to));
        load.map(Action::Load)
    }

    /// Moves the camera once the right world is there.
    fn arrive(&mut self, k: &Known, aspect: f32) {
        let Some(c) = &mut self.current else { return };
        let Some((_, to)) = self.pending.take_if(|p| p.0 == c.path) else { return };
        let jump = c.flight.is_none() || matches!(to, Arrival::Thing(..));
        let flight = c.flight.get_or_insert_with(|| Flight::new(&c.world, aspect));
        // Rooms are smaller than the surroundings of a place outside.
        let radius = match (c.world.map.is_some(), c.world.terrain.tiles.is_empty() && c.world.focus.is_none()) {
            (true, true) => 5.0,
            (true, false) => 25.0,
            _ => 150.0,
        };
        let near = |position| Place { name: String::new(), position, radius };
        let ground = |x: f32, z: f32| c.world.terrain.at(x, z);
        match to {
            Arrival::Camera(camera) => (flight.camera, flight.goal, flight.ground) = (camera, None, None),
            Arrival::Field(map, x, y) => {
                let Some(at) = self.marks.visit(k.data, &map, x, y, &ground) else { return };
                flight.visit(&near(at), &c.world.terrain);
            }
            Arrival::Thing(map, what) => {
                let e = what.split_once('/').and_then(|(key, n)| k.data.get(&map)?.value[key].get(n.parse::<usize>().ok()?));
                let field = |key: &str| e.and_then(|e| e[key].as_f64()).map_or(16.0, |v| v as f32);
                let place = e.and_then(position).map(|p| (p[0], p[2]));
                // Without anything special one of the first things, or the middle of the area
                let thing = || k.data.get(&map).and_then(|r| ["warps", "people"].iter().find_map(|l| position(&r.value[*l][0]))).map(|p| (p[0], p[2]));
                let middle = || k.data.get(&map).and_then(|r| extent(&r.value)).map(|r| (r.center().x, r.center().y));
                let (x, y) = place.or_else(thing).or_else(middle).unwrap_or((field("x"), field("y")));
                let Some(at) = self.marks.visit(k.data, &map, x, y, &ground) else { return };
                flight.visit(&near(at), &c.world.terrain);
                self.marks.select(&map, &what);
            }
        }
        // There is no way to fly along from another world.
        if let Some((target, distance, pitch)) = flight.goal.take_if(|_| jump) {
            (flight.camera.target, flight.camera.distance, flight.camera.pitch) = (target, distance, pitch);
            // The height of the ground at the place before says nothing here.
            flight.ground = None;
        }
    }

    pub fn is_loading(&self) -> bool {
        self.marks.is_loading()
    }

    /// Flies to the first place containing `name`, or shows a map with
    /// everything on it: `map/3` or `map/3:warps/0`.
    pub fn visit(&mut self, name: &str) {
        let Some(c) = &mut self.current else { return };
        if name.starts_with("map/") {
            let (map, what) = name.split_once(':').unwrap_or((name, ""));
            self.marks.switch(true);
            self.pending = Some((c.path.clone(), Arrival::Thing(map.to_owned(), what.to_owned())));
            return;
        }
        let mut f = Flight::new(&c.world, 1.5);
        if let Some(p) = c.world.places.iter().find(|p| p.name.contains(name)) {
            f.visit(p, &c.world.terrain);
        }
        c.flight = Some(f);
    }

    pub fn show_side(&mut self, ui: &mut Ui) -> Option<Action> {
        let c = self.current.as_mut()?;
        let mut action = None;
        ui.label(theme::title(c.world.name.clone()));
        if c.world.variants.len() > 1 {
            let mut v = c.variant;
            let list: Vec<_> = c.world.variants.iter().cloned().enumerate().collect();
            if theme::segmented(ui, &mut v, &list) {
                action = Some(Action::Variant(c.asset, v));
            }
        }
        if !c.world.places.is_empty() {
            let tabs = [(Tab::Places, format!("Orte {}", c.world.places.len())), (Tab::Info, "Info".into())];
            theme::segmented(ui, &mut self.tab, &tabs);
        }
        let button = theme::primary("Modelle als GLB exportieren (Godot)").min_size(vec2(ui.available_width(), 30.0));
        let hint = if c.world.terrain.tiles.is_empty() {
            "Schreibt die ganze Karte in eine GLB-Datei, jedes Gebäude als eigenes Objekt"
        } else {
            "Schreibt die Welt in einen Ordner mit einer GLB-Datei je Kachel, jedes Modell als eigenes Objekt"
        };
        if ui.add(button).on_hover_text(hint).clicked() {
            action = Some(Action::Export(c.asset, c.variant));
        }
        ui.add_space(2.0);
        match self.tab {
            Tab::Places => places(ui, c, &mut self.search),
            Tab::Info => info(ui, c),
        }
        action
    }

    pub fn show(&mut self, ui: &mut Ui, state: &egui_wgpu::RenderState, mut known: Option<Known>) -> Option<Action> {
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        if let Some(k) = &known {
            self.arrive(k, rect.width() / rect.height().max(1.0));
        }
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
        if flight.steer(&steering, &c.world.terrain, dt) || steering.fly != Vec3::ZERO || animated {
            ui.ctx().request_repaint();
        }
        if animated {
            c.time += dt;
        }

        let scale = ui.ctx().pixels_per_point();
        let size = [(rect.width() * scale) as u32, (rect.height() * scale) as u32];
        let camera = flight.view(&c.world.terrain);
        let (view, recreated, in_view) = renderer.render_world(&c.world, &camera, &self.options, c.time, size);
        c.in_view = in_view;
        self.viewport.paint(ui, rect, state, view, recreated);
        // Below the marks, whose bubble must stay readable
        if self.labels {
            for (p, at) in labels(&c.world.places, &camera, rect) {
                name_tag(ui, rect, at, &p.name);
            }
        }
        let mut go = None;
        if let (Some(matrix), Some(k)) = (c.world.matrix, &mut known) {
            go = self.marks.show(ui, &resp, &camera, matrix, k);
        } else if let (Some(map), Some(k)) = (&c.world.map, &mut known) {
            go = self.marks.show_meters(ui, &resp, &camera, map, k);
        }

        let mut action = None;
        floating(ui, rect, "world_options", egui::Align2::RIGHT_TOP, &mut |ui| {
            ui.horizontal_wrapped(|ui| {
                let o = &mut self.options;
                theme::toggle(ui, &mut o.objects, "Objekte").on_hover_text("Einzeln platzierte Gebäude, Türen und Gegenstände");
                if c.world.has_backdrop() {
                    theme::toggle(ui, &mut o.backdrop, "Kulisse").on_hover_text("Gemalter Himmel und Fernsicht");
                }
                if !c.world.places.is_empty() {
                    theme::toggle(ui, &mut self.labels, "Ortsnamen");
                }
                if !c.world.motions.is_empty() {
                    theme::toggle(ui, &mut self.moving, "Animation");
                }
                theme::toggle(ui, &mut o.textures, "Texturen");
                // Models that stand in many places are drawn without.
                if !c.world.cells.is_empty() {
                    theme::toggle(ui, &mut o.wireframe, "Drahtgitter");
                }
                ui.separator();
                if ui.button("Übersicht").on_hover_text("Auch per Doppelklick").clicked() {
                    c.flight = None;
                }
                if ui.button("Als PNG").clicked() {
                    action = Some(Action::Save(super::snapshot(renderer, &c.world.name)));
                }
            });
            if c.world.matrix.is_some() || c.world.map.is_some() {
                ui.horizontal_wrapped(|ui| self.marks.bar(ui, known.as_ref().map(|k| &**k.data), &camera, c.world.map.is_some()));
            }
        });
        floating(ui, rect, "world_help", egui::Align2::LEFT_BOTTOM, &mut |ui| {
            ui.label(theme::muted("Ziehen: bewegen  ·  Rechte Maustaste: drehen  ·  Mausrad: zoomen  ·  WASD, Q, E: fliegen"));
        });
        let Some(k) = &known else { return action };
        if !self.back.is_empty() {
            let mut clicked = false;
            floating(ui, rect, "world_back", egui::Align2::LEFT_TOP, &mut |ui| clicked |= ui.button("⏴ Zurück").clicked());
            if let Some((path, camera)) = self.back.pop_if(|_| clicked) {
                return self.travel(path, Arrival::Camera(camera), k);
            }
        }
        action.or_else(|| self.go(go?, k))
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
                c.flight.get_or_insert_with(|| Flight::new(&c.world, 1.5)).visit(p, &c.world.terrain);
                ui.ctx().request_repaint();
            }
        }
    });
}

fn info(ui: &mut Ui, c: &Current) {
    let w = &c.world;
    let rows = [
        ("Kartenteile", format!("{} (sichtbar {})", w.cells.len() + w.terrain.tiles.len(), c.in_view)),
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
    use glam::Vec2;
    use pkm_rom_viewer::world::Tile;

    fn flight() -> Flight {
        let camera = Camera { yaw: 0.0, pitch: 1.0, distance: 100.0, target: Vec3::ZERO, radius: 1000.0 };
        Flight { camera, goal: None, overview: camera, ground: None }
    }
    fn place(name: &str, x: f32) -> Place {
        Place { name: name.into(), position: Vec3::X * x, radius: 50.0 }
    }

    #[test]
    fn the_button_exports_the_shown_season() {
        let mut v = WorldView::new();
        let variants = ["Frühling", "Sommer", "Herbst", "Winter"].map(String::from).to_vec();
        v.set(5, World { name: "Karte".into(), variants, ..Default::default() }, String::new(), 3);
        let mut d = crate::ui::testing::Driver::new();
        let mut exported = Vec::new();
        // Below the name and the seasons
        d.click(egui::pos2(200.0, 82.0), &mut |ui: &mut Ui| {
            if let Some(Action::Export(asset, season)) = v.show_side(ui) {
                exported.push((asset, season));
            }
        });
        assert_eq!(exported, [(5, 3)]);
    }

    #[test]
    fn warps_lead_to_other_worlds_and_back() {
        use crate::ui::world_marks::tests::{Fake, data};
        let (data, source, mut pictures) = (std::sync::Arc::new(data()), Fake::new(), crate::ui::pictures::Pictures::default());
        let k = Known { data: &data, pictures: &mut pictures, source: &source };
        let world = |n| World { matrix: Some(n), ..Default::default() };
        let mut v = WorldView::new();
        v.set(0, world(0), "karten#0".into(), 0);
        let start = flight();
        v.current.as_mut().unwrap().flight = Some(flight());
        // Not the world 17, whose number ends the same way
        assert!(matches!(v.go(Go::Place("map/3".into(), 5.0, 6.0), &k), Some(Action::Load(1))));
        v.set(1, world(7), "karten#7".into(), 0);
        v.arrive(&k, 1.0);
        let at = |v: &WorldView| v.current.as_ref().unwrap().flight.as_ref().unwrap().camera.target;
        assert_eq!(at(&v), Vec3::new(5.5, 2.0, 32.0 + 6.5) * 16.0);
        let (path, camera) = v.back.pop().unwrap();
        assert!(matches!(v.travel(path, Arrival::Camera(camera), &k), Some(Action::Load(2))));
        v.set(0, world(0), "karten#0".into(), 0);
        v.arrive(&k, 1.0);
        assert_eq!(at(&v), start.camera.target);
        assert!(v.pending.is_none());
    }

    #[test]
    fn keys_fly_along_the_view() {
        let mut f = flight();
        f.camera.yaw = std::f32::consts::FRAC_PI_2;
        f.steer(&Steering { fly: Vec3::Z, zoom: 1.0, ..Default::default() }, &Terrain::default(), 0.1);
        // Looking along -X after a quarter turn
        assert!(f.camera.target.distance(Vec3::X * -10.0) < 1e-3, "{:?}", f.camera.target);
    }

    #[test]
    fn dragging_moves_the_ground_with_the_pointer() {
        let mut f = flight();
        let before = f.camera.project(Vec3::ZERO, 1.0).unwrap();
        f.steer(&Steering { shift: [0.1, 0.05], zoom: 1.0, ..Default::default() }, &Terrain::default(), 0.01);
        let after = f.camera.project(Vec3::ZERO, 1.0).unwrap();
        assert!((after[0] - before[0] - 0.1).abs() < 0.01, "{before:?} {after:?}");
        assert!((after[1] - before[1] - 0.05).abs() < 0.01, "{before:?} {after:?}");
    }

    #[test]
    fn a_visit_arrives_and_input_cancels_it() {
        let mut f = flight();
        f.visit(&place("Ziel", 300.0), &Terrain::default());
        for _ in 0..200 {
            f.steer(&Steering { zoom: 1.0, ..Default::default() }, &Terrain::default(), 0.02);
        }
        assert!(f.goal.is_none() && f.camera.target == Vec3::X * 300.0);
        f.visit(&place("Zurück", 0.0), &Terrain::default());
        f.steer(&Steering { fly: Vec3::X, zoom: 1.0, ..Default::default() }, &Terrain::default(), 0.02);
        assert!(f.goal.is_none());
    }

    /// A step from 0 to 100 meters at x = 50
    fn cliff() -> Terrain {
        let heights = (0..101 * 101).map(|i| if i % 101 < 50 { 0 } else { u16::MAX }).collect();
        let tile = Tile { corner: Vec2::ZERO, samples: 101, heights, blend_size: 0, blend: Vec::new() };
        Terrain { size: 100.0, height: 100.0, tiles: vec![tile], ..Default::default() }
    }

    #[test]
    fn hills_lift_the_camera() {
        let (mut f, t) = (flight(), cliff());
        f.camera.target = Vec3::new(10.0, 5.0, 50.0);
        f.steer(&Steering { zoom: 1.0, ..Default::default() }, &t, 0.02);
        assert_eq!(f.camera.target.y, 5.0);
        f.steer(&Steering { fly: Vec3::X * 60.0, zoom: 1.0, ..Default::default() }, &t, 0.01);
        while f.steer(&Steering { zoom: 1.0, ..Default::default() }, &t, 0.02) {}
        assert!((f.camera.target.y - 105.0).abs() < 0.2, "{:?}", f.camera.target);
    }

    #[test]
    fn a_visit_looks_over_hills() {
        let (mut f, t) = (flight(), cliff());
        f.camera = Camera { yaw: std::f32::consts::FRAC_PI_2, pitch: 0.2, ..f.camera };
        f.visit(&Place { name: "Tal".into(), position: Vec3::new(20.0, 0.0, 50.0), radius: 30.0 }, &t);
        // Only from in front of the cliff, 30 meters away, the place is in sight.
        assert!((1.17..1.25).contains(&f.goal.unwrap().2), "{:?}", f.goal);
        f.visit(&Place { name: "Berg".into(), position: Vec3::new(90.0, 100.0, 50.0), radius: 3.0 }, &t);
        assert_eq!(f.goal.unwrap().2, 0.2);
    }

    #[test]
    fn the_eye_stays_above_ground() {
        let (mut f, t) = (flight(), cliff());
        // Behind the camera is the cliff.
        f.camera = Camera { yaw: std::f32::consts::FRAC_PI_2, pitch: 0.1, distance: 60.0, target: Vec3::new(30.0, 0.0, 50.0), ..f.camera };
        let eye = f.view(&t).eye();
        assert!(eye.y > t.at(eye.x, eye.z).unwrap(), "{eye:?}");
        assert_eq!(f.view(&Terrain::default()).pitch, 0.1);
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
