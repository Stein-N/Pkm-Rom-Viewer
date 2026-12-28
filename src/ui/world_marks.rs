//! What is on the maps of a world: people, warps, signs, triggers and where one
//! can walk, drawn over the view of the camera.

use super::map_view::{LAYERS, destination, hint, in_meters, mark, paint, person, position, spot as dot};
use super::pictures::Pictures;
use super::{Bubble, data_view::Go, theme};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, Ui, vec2};
use glam::Vec3;
use pkm_rom_viewer::gamedata::Dataset;
use pkm_rom_viewer::library::Source;
use pkm_rom_viewer::render::Camera;
use pkm_rom_viewer::world::{Collision, FieldGrid, World};
use serde_json::Value;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// World units of a field, and fields along the side of a map piece
const FIELD: f32 = 16.0;
const PIECE: f32 = 32.0;

/// The data of the game with the pictures in them
pub struct Known<'a> {
    pub data: &'a Arc<Dataset>,
    pub pictures: &'a mut Pictures,
    pub source: &'a Arc<dyn Source>,
}

/// A map in the grid of the world
struct Spot {
    id: String,
    /// Which of the grids
    grid: usize,
    /// First field and number of fields
    corner: [f32; 2],
    size: [f32; 2],
}

/// Something on a map in meters
struct Point {
    /// Number in `maps`
    map: usize,
    layer: usize,
    n: usize,
    at: Vec3,
}

pub struct Marks {
    /// World in meters with the maps in it, and everything on them
    base: Option<String>,
    maps: Vec<String>,
    points: Vec<Point>,
    /// Collision of the world, read in the background once it is wanted
    shapes: Option<Collision>,
    reading: Option<Receiver<Collision>>,
    layers: [bool; LAYERS.len()],
    collision: bool,
    /// Matrix the spots belong to
    matrix: Option<usize>,
    /// Where the fields are in the world; several if it is made of parts
    grids: Vec<FieldGrid>,
    spots: Vec<Spot>,
    /// Of maps with the same place, such as all Pokémon Centers, the one to show
    chosen: Option<String>,
    /// Map, layer and number of what was clicked
    focus: Option<(String, usize, usize)>,
    /// The field one came to
    target: Option<Vec3>,
    /// Tells about what was clicked
    bubble: Bubble,
}

fn number(v: &Value) -> Option<f32> {
    v.as_f64().map(|v| v as f32)
}

/// Number of the matrix a map belongs to
pub fn matrix_of(d: &Dataset, map: &str) -> Option<usize> {
    d.get(map)?.value["matrix"]["number"].as_u64().map(|n| n as usize)
}

fn spot(id: &str, v: &Value) -> Option<Spot> {
    let m = &v["matrix"];
    // Other games than those of the DS say how large a part is.
    let piece = number(&m["fields"]).unwrap_or(PIECE);
    let corner = [number(&m["x"])? * piece, number(&m["y"])? * piece];
    Some(Spot { id: id.to_owned(), grid: 0, corner, size: [number(&v["width"])?, number(&v["height"])?] }).filter(|s| s.size[0] > 0.0)
}

/// Height of a field in fields. The heights are a grid or the same everywhere.
fn height(map: &Value, x: f32, y: f32) -> f32 {
    let h = &map["heights"];
    number(h).or_else(|| number(&h[y as usize][x as usize])).unwrap_or(0.0)
}

/// Height of the thing on a map in meters that is nearest to a place
fn height_near(map: &Value, x: f32, z: f32) -> Option<f32> {
    let things = LAYERS.iter().flat_map(|l| map[l.0].as_array().into_iter().flatten()).filter_map(position);
    let away = |p: &[f32; 3]| (p[0] - x).hypot(p[2] - z);
    things.min_by(|a, b| away(a).total_cmp(&away(b))).map(|p| p[1])
}

impl Default for Marks {
    fn default() -> Self {
        Self { base: None, maps: Vec::new(), points: Vec::new(), shapes: None, reading: None, layers: [false; LAYERS.len()], collision: false, matrix: None, grids: Vec::new(), spots: Vec::new(), chosen: None, focus: None, target: None, bubble: Bubble::default() }
    }
}

impl Marks {
    /// Whether something is to be shown that needs the data of the game
    pub fn active(&self) -> bool {
        self.collision || self.layers.contains(&true)
    }

    /// Whether the collision is still being read
    pub fn is_loading(&self) -> bool {
        self.collision && self.shapes.is_none() && self.reading.is_some()
    }

    pub fn switch(&mut self, on: bool) {
        self.layers = [on; LAYERS.len()];
        self.collision = false;
    }

    /// Forgets the world, but not what is to be shown.
    pub fn leave(&mut self) {
        *self = Self { layers: self.layers, collision: self.collision, ..Self::default() };
    }

    /// Learns where the fields of a world are.
    pub fn enter(&mut self, world: &World) {
        let usual = world.matrix.map(|matrix| FieldGrid::alone(matrix, FIELD));
        self.grids = if world.grids.is_empty() { usual.into_iter().collect() } else { world.grids.clone() };
    }

    fn prepare(&mut self, d: &Dataset, matrix: usize) {
        if self.matrix != Some(matrix) {
            self.matrix = Some(matrix);
            if self.grids.is_empty() {
                self.grids.push(FieldGrid::alone(matrix, FIELD));
            }
            let of = |v: &Value| self.grids.iter().position(|g| v["matrix"]["number"].as_u64() == Some(g.matrix as u64));
            self.spots = d.table("maps").iter().filter_map(|r| Some(Spot { grid: of(&r.value)?, ..spot(&r.id, &r.value)? })).collect();
        }
    }

    /// Position in the world of a place in fields from the corner of a grid
    fn place(&self, grid: usize, x: f32, y: f32, height: f32) -> Vec3 {
        match self.grids.get(grid) {
            Some(g) => (g.place)(Vec3::new(x, height, y) * g.unit),
            None => Vec3::new(x, height, y) * FIELD,
        }
    }

    /// World units of a field
    fn field(&self) -> f32 {
        self.grids.first().map_or(FIELD, |g| g.unit)
    }

    fn prepare_meters(&mut self, d: &Dataset, base: &str) {
        if self.base.as_deref() == Some(base) {
            return;
        }
        self.base = Some(base.to_owned());
        (self.maps, self.points) = (Vec::new(), Vec::new());
        for r in d.table("maps").iter().filter(|r| r.id == base || r.value["part_of"] == base) {
            let map = self.maps.len();
            self.maps.push(r.id.clone());
            for (layer, (key, ..)) in LAYERS.iter().enumerate() {
                let list = r.value[*key].as_array().into_iter().flatten().enumerate();
                self.points.extend(list.filter_map(|(n, e)| Some(Point { map, layer, n, at: position(e)?.into() })));
            }
        }
    }

    /// Position of a field of a map in the world, which becomes the target.
    /// Maps in meters have x and z, `ground` knows the height there.
    pub fn visit(&mut self, d: &Dataset, map: &str, x: f32, y: f32, ground: &dyn Fn(f32, f32) -> Option<f32>) -> Option<Vec3> {
        let v = &d.get(map)?.value;
        if in_meters(v) {
            let at = Vec3::new(x, ground(x, y).or_else(|| height_near(v, x, y)).unwrap_or(0.0), y);
            (self.chosen, self.target, self.focus) = (Some(map.to_owned()), Some(at), None);
            return Some(at);
        }
        let s = spot(map, v)?;
        let grid = matrix_of(d, map).and_then(|m| self.grids.iter().position(|g| g.matrix == m)).unwrap_or(0);
        let at = self.place(grid, s.corner[0] + x + 0.5, s.corner[1] + y + 0.5, height(v, x, y));
        (self.chosen, self.target, self.focus) = (Some(map.to_owned()), Some(at), None);
        Some(at)
    }

    /// Selects something by its name in the data, e.g. `warps/0`.
    pub fn select(&mut self, map: &str, what: &str) {
        let Some((key, n)) = what.split_once('/') else { return };
        if key == "collision" {
            self.collision = true;
        }
        (self.chosen, self.target) = (Some(map.to_owned()), None);
        self.focus = LAYERS.iter().position(|l| l.0 == key).zip(n.parse().ok()).map(|(layer, n)| (map.to_owned(), layer, n));
    }

    /// The maps to show: one of those with the same place
    fn visible(&self) -> impl Iterator<Item = &Spot> {
        let same = |a: &Spot, b: &Spot| a.grid == b.grid && a.corner == b.corner && a.size == b.size;
        self.spots.iter().enumerate().filter(move |(i, s)| {
            let chosen = self.spots.iter().find(|c| Some(&c.id) == self.chosen.as_ref()).filter(|c| same(c, s));
            chosen.map_or_else(|| !self.spots[..*i].iter().any(|o| same(o, s)), |c| c.id == s.id)
        }).map(|(_, s)| s)
    }

    /// Switches for the toolbar
    pub fn bar(&mut self, ui: &mut Ui, d: Option<&Dataset>, camera: &Camera, meters: bool) {
        // Items, Pokémon, raids and places to fly to only have positions in meters.
        for (i, (_, name, color)) in LAYERS.iter().enumerate().filter(|(i, l)| l.0 != "hidden_objects" && (meters || *i < 6)) {
            let text = egui::RichText::new(*name).color(if self.layers[i] { *color } else { theme::MUTED });
            ui.toggle_value(&mut self.layers[i], text);
        }
        if meters {
            theme::toggle(ui, &mut self.collision, "Kollision").on_hover_text("Woran man hängen bleibt und worauf man steht. Aus der Nähe sichtbar.");
            return;
        }
        theme::toggle(ui, &mut self.collision, "Begehbarkeit").on_hover_text("Rot: gesperrt, blau: Wasser, grün: Gras, gelb: Kanten und anderes. Aus der Nähe sichtbar.");
        let Some(d) = d.filter(|_| self.active()) else { return };
        // Several maps may share the rooms the camera looks at.
        let at = camera.target;
        let below = |s: &&Spot| {
            let (a, b) = (self.place(s.grid, s.corner[0], s.corner[1], 0.0), self.place(s.grid, s.corner[0] + s.size[0], s.corner[1] + s.size[1], 0.0));
            at.x >= a.x && at.x < b.x && at.z >= a.z && at.z < b.z
        };
        let Some(shown) = self.visible().find(below).map(|s| s.id.clone()) else { return };
        let Some(own) = self.spots.iter().find(|s| s.id == shown) else { return };
        let same: Vec<String> = self.spots.iter().filter(|s| s.grid == own.grid && s.corner == own.corner && s.size == own.size).map(|s| s.id.clone()).collect();
        if same.len() > 1 {
            let mut now = shown.clone();
            egui::ComboBox::from_id_salt("world_map").width(190.0).selected_text(d.label(&now)).show_ui(ui, |ui| {
                same.iter().for_each(|s| _ = ui.selectable_value(&mut now, s.clone(), d.label(s)));
            });
            if now != shown {
                (self.chosen, self.focus) = (Some(now), None);
            }
        }
    }

    fn read_shapes(&mut self, ui: &Ui, base: &str, k: &Known) {
        if self.shapes.is_some() {
            return;
        }
        if let Some(r) = &self.reading {
            self.shapes = r.try_recv().ok();
            return;
        }
        let path = k.data.get(base).and_then(|r| r.value["world_view"].as_str()).unwrap_or_default();
        let Some(asset) = k.source.assets().iter().position(|a| a.path == path) else { return };
        let (tx, rx) = channel();
        let (source, ctx) = (k.source.clone(), ui.ctx().clone());
        self.reading = Some(rx);
        rayon::spawn(move || {
            let read = || source.load_collision(asset).unwrap_or_default();
            let _ = tx.send(catch_unwind(AssertUnwindSafe(read)).unwrap_or_default());
            ctx.request_repaint();
        });
    }

    /// Draws what is on a world in meters.
    pub fn show_meters(&mut self, ui: &mut Ui, resp: &egui::Response, camera: &Camera, base: &str, k: &mut Known) -> Option<Go> {
        self.prepare_meters(k.data, base);
        let rect = resp.rect;
        let p = ui.painter().with_clip_rect(rect);
        let aspect = rect.width() / rect.height().max(1.0);
        let anywhere = |v: Vec3| camera.project(v, aspect).map(|[x, y]| rect.min + vec2(x, y) * rect.size());
        let project = |v: Vec3| anywhere(v).filter(|c| rect.contains(*c));
        if self.collision {
            self.read_shapes(ui, base, k);
            match &self.shapes {
                Some(c) => walls(&p, c, camera, &anywhere),
                None => _ = p.text(rect.center_bottom() - vec2(0.0, 84.0), Align2::CENTER_BOTTOM, "Kollision wird gelesen …", FontId::proportional(13.0), theme::TEXT),
            }
        }
        let pointer = resp.hover_pos();
        let (mut hovered, mut nearest, mut hidden, mut tip) = (None, 9.0, false, None);
        for t in self.points.iter().filter(|t| self.layers[t.layer]) {
            let (key, _, color) = LAYERS[t.layer];
            // Thousands of marks at once would only be a carpet.
            let reach = match key {
                "fly_points" => f32::MAX,
                "warps" => 2500.0,
                "hidden_items" | "triggers" => 500.0,
                _ => 1200.0,
            };
            if camera.distance > reach || t.at.distance(camera.target) > 2.5 * reach {
                hidden |= camera.distance > reach;
                continue;
            }
            let focused = self.focus.as_ref().is_some_and(|f| (f.1, f.2) == (t.layer, t.n) && f.0 == self.maps[t.map]);
            if focused {
                tip = anywhere(t.at);
            }
            let Some(c) = project(t.at) else { continue };
            dot(&p, c, key, color, focused);
            if let Some(away) = pointer.map(|p| p.distance(c)).filter(|a| *a < nearest) {
                (hovered, nearest) = (Some((self.maps[t.map].clone(), t.layer, t.n)), away);
            }
        }
        if let Some(c) = self.target.and_then(project) {
            p.circle_stroke(c, 14.0, Stroke::new(5.0, Color32::BLACK));
            p.circle_stroke(c, 14.0, Stroke::new(3.0, theme::ACCENT));
        }
        if hidden {
            let text = "Näher heranzoomen, um Personen, Items und mehr zu sehen";
            p.text(rect.center_bottom() - vec2(0.0, 60.0), Align2::CENTER_BOTTOM, text, FontId::proportional(13.0), theme::TEXT);
        }
        self.finish(ui, resp, hovered, tip, k)
    }

    /// Draws everything and returns where a click leads.
    pub fn show(&mut self, ui: &mut Ui, resp: &egui::Response, camera: &Camera, matrix: usize, k: &mut Known) -> Option<Go> {
        self.prepare(k.data, matrix);
        let rect = resp.rect;
        let p = ui.painter().with_clip_rect(rect);
        let project = |v: Vec3| {
            let [x, y] = camera.project(v, rect.width() / rect.height().max(1.0))?;
            Some(rect.min + vec2(x, y) * rect.size())
        };
        // Pixels for a field at the point the camera looks at
        let scale = self.field() * rect.height() / (2.0 * camera.distance * (Camera::FOV * 0.5).tan());
        let pointer = resp.hover_pos();
        let (mut hovered, mut tip) = (None, None);
        for s in self.visible() {
            let Some(map) = k.data.get(&s.id).map(|r| &r.value) else { continue };
            let at = |x: f32, y: f32, h: f32| project(self.place(s.grid, s.corner[0] + x, s.corner[1] + y, h));
            let quad = |x: f32, y: f32, w: f32, d: f32, h: f32| Some([at(x, y, h)?, at(x + w, y, h)?, at(x + w, y + d, h)?, at(x, y + d, h)?]);
            if self.collision && scale > 5.0 {
                let shown = |x: f32, y: f32| self.grids.get(s.grid).is_none_or(|g| (g.shown)(self.place(s.grid, s.corner[0] + x, s.corner[1] + y, 0.0)));
                ways(&p, rect, map, &shown, &quad);
            }
            for (layer, (key, _, color)) in LAYERS.iter().enumerate().filter(|(i, _)| self.layers[*i] && scale > 2.0) {
                for (n, e) in map[*key].as_array().into_iter().flatten().enumerate() {
                    let (Some(x), Some(y)) = (number(&e["x"]), number(&e["y"])) else { continue };
                    let h = number(&e["height"]).unwrap_or_else(|| height(map, x, y));
                    let side = |key: &str| number(&e[key]).unwrap_or(1.0).max(1.0);
                    let Some(q) = quad(x, y, side("width"), side("depth"), h) else { continue };
                    let mut area = Rect::from_points(&q);
                    let focused = self.focus.as_ref().is_some_and(|f| f.0 == s.id && (f.1, f.2) == (layer, n));
                    if focused {
                        tip = Some(area.center());
                    }
                    if !rect.expand(4.0 * scale).intersects(area) {
                        continue;
                    }
                    if *key == "people" {
                        // Upright, as wide as the field is there
                        let width = (q[1] - q[0]).length();
                        let c = Rect::from_min_size(area.center() - vec2(width, width) / 2.0, vec2(width, width));
                        match e["sprite"].as_str().and_then(|s| k.pictures.get(ui.ctx(), k.source, s)) {
                            Some(t) => person(&p, c, t, e),
                            None => mark(&p, c, key, *color),
                        }
                        area = c;
                    } else {
                        let line = Stroke::new(if focused { 3.0 } else { 1.5 }, *color);
                        p.add(egui::Shape::convex_polygon(q.to_vec(), color.gamma_multiply(0.4), line));
                    }
                    if focused {
                        p.rect_stroke(area.expand(3.0), 3.0, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Outside);
                    }
                    if pointer.is_some_and(|p| area.expand(2.0).contains(p)) {
                        hovered = Some((s.id.clone(), layer, n));
                    }
                }
            }
        }
        if let Some(c) = self.target.and_then(project) {
            p.circle_stroke(c, scale.max(6.0), Stroke::new(5.0, Color32::BLACK));
            p.circle_stroke(c, scale.max(6.0), Stroke::new(3.0, theme::ACCENT));
        }
        if self.active() && scale <= 2.0 {
            let text = "Näher heranzoomen, um Personen, Warps und mehr zu sehen";
            p.text(rect.center_bottom() - vec2(0.0, 60.0), Align2::CENTER_BOTTOM, text, FontId::proportional(13.0), theme::TEXT);
        }
        self.finish(ui, resp, hovered, tip, k)
    }

    fn finish(&mut self, ui: &mut Ui, resp: &egui::Response, hovered: Option<(String, usize, usize)>, tip: Option<Pos2>, k: &mut Known) -> Option<Go> {
        if resp.clicked() {
            (self.focus, self.target) = (hovered.clone(), None);
            self.bubble.close();
        }
        if let Some((map, layer, n)) = hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if let Some(r) = k.data.get(&map) {
                let key = LAYERS[layer].0;
                resp.clone().on_hover_text_at_pointer(hint(k.data, key, &r.value[key][n]));
            }
        }
        self.panel(ui, resp.rect, tip?, k)
    }

    /// What was clicked, with the target of a warp, next to it at `tip`
    fn panel(&mut self, ui: &mut Ui, rect: Rect, tip: Pos2, k: &mut Known) -> Option<Go> {
        let (map, layer, n) = self.focus.as_ref()?;
        let key = LAYERS[*layer].0;
        let e = k.data.get(map)?.value[key].get(*n)?;
        let mut go = None;
        self.bubble.show(ui, rect, (map, layer, n), tip, &mut |ui| {
            if key == "warps" {
                go = go.take().or(destination(ui, k.data, e, k.pictures, k.source));
                return;
            }
            ui.set_max_width(260.0);
            ui.label(theme::muted(k.data.label(map)));
            ui.label(hint(k.data, key, e));
            if ui.button("In den Daten zeigen").clicked() {
                go = Some(Go::Record(map.clone()));
            }
        });
        go
    }
}

/// Colors the fields by what they are.
fn ways(p: &egui::Painter, view: Rect, map: &Value, shown: &dyn Fn(f32, f32) -> bool, quad: &dyn Fn(f32, f32, f32, f32, f32) -> Option<[Pos2; 4]>) {
    let mut mesh = egui::Mesh::default();
    for (y, row) in map["fields"]["rows"].as_array().into_iter().flatten().enumerate() {
        for (x, sign) in row.as_str().unwrap_or_default().chars().enumerate() {
            let Some(color) = paint(sign) else { continue };
            let (x, y) = (x as f32, y as f32);
            let Some(q) = quad(x + 0.04, y + 0.04, 0.92, 0.92, height(map, x, y)).filter(|q| view.intersects(Rect::from_points(q)) && shown(x + 0.5, y + 0.5)) else { continue };
            let first = mesh.vertices.len() as u32;
            q.iter().for_each(|c| mesh.colored_vertex(*c, color.gamma_multiply(0.45)));
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first, first + 2, first + 3);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

/// Colors the triangles around the camera's target: green to stand on, red
/// what is too steep.
fn walls(p: &egui::Painter, c: &Collision, camera: &Camera, project: &dyn Fn(Vec3) -> Option<Pos2>) {
    if camera.distance > 400.0 {
        return;
    }
    let view = p.clip_rect().expand(50.0);
    let mut mesh = egui::Mesh::default();
    let mut lines = Vec::new();
    // More of them would slow the picture down without showing more.
    for t in c.near(camera.target, (camera.distance * 0.8).clamp(12.0, 120.0)).take(40_000) {
        let [Some(a), Some(b), Some(d)] = t.map(project) else { continue };
        if !view.intersects(Rect::from_points(&[a, b, d])) {
            continue;
        }
        let normal = (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero();
        let color = if normal.y.abs() > 0.7 { Color32::from_rgb(0x40, 0xD0, 0x60) } else { Color32::from_rgb(0xF0, 0x40, 0x40) };
        let first = mesh.vertices.len() as u32;
        [a, b, d].iter().for_each(|v| mesh.colored_vertex(*v, color.gamma_multiply(0.22)));
        mesh.add_triangle(first, first + 1, first + 2);
        lines.push(egui::Shape::closed_line(vec![a, b, d], Stroke::new(0.6, color.gamma_multiply(0.7))));
    }
    p.add(egui::Shape::mesh(mesh));
    p.extend(lines);
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use anyhow::{Result, bail};
    use pkm_rom_viewer::audio::Sound;
    use pkm_rom_viewer::library::{Asset, Kind, LoadedModel};
    use pkm_rom_viewer::scene::Texture;
    use serde_json::json;

    /// A game with a world for each of two matrices
    pub struct Fake(pub Vec<Asset>);
    impl Fake {
        pub fn new() -> Arc<dyn Source> {
            let world = |n: usize| Asset { kind: Kind::World, group: String::new(), name: format!("Welt {n}"), path: format!("karten#{n}") };
            Arc::new(Self(vec![world(17), world(7), world(0)]))
        }
    }
    impl Source for Fake {
        fn unit(&self) -> f32 {
            1.0
        }
        fn title(&self) -> String {
            String::new()
        }
        fn platform(&self) -> &'static str {
            "Test"
        }
        fn assets(&self) -> &[Asset] {
            &self.0
        }
        fn load_model(&self, _: usize, _: usize) -> Result<LoadedModel> {
            bail!("none")
        }
        fn load_textures(&self, _: usize) -> Result<Vec<Texture>> {
            bail!("none")
        }
        fn load_sound(&self, _: usize) -> Result<Sound> {
            bail!("none")
        }
    }

    pub fn data() -> Dataset {
        let mut d = Dataset::default();
        let map = |n: usize, x: usize| json!({"width": 32, "height": 32, "heights": 2.0, "matrix": {"number": n, "x": x, "y": 1, "width": 1, "height": 1}});
        [(0, 0, 0), (1, 0, 1), (2, 0, 1), (3, 7, 0)].iter().for_each(|(i, n, x)| d.add("maps", format!("map/{i}"), format!("Karte {i}"), map(*n, *x)));
        let warp = json!([{"number": 0, "x": 10, "y": 12, "to_map": "map/3", "to_x": 5, "to_y": 6}]);
        d.get_mut("map/0").unwrap().value["warps"] = warp;
        d
    }

    #[test]
    fn a_click_on_a_warp_leads_to_its_target() {
        let (data, source, mut pictures) = (Arc::new(data()), Fake::new(), Pictures::default());
        let mut m = Marks { layers: [true; LAYERS.len()], ..Default::default() };
        let field = Vec3::new(10.5, 2.0, 32.0 + 12.5) * FIELD;
        let camera = Camera { target: field, distance: 400.0, pitch: 1.0, yaw: 0.0, radius: 1000.0 };
        let mut d = crate::ui::testing::Driver::wide();
        let mut went = Vec::new();
        let mut show = |ui: &mut Ui| {
            let resp = ui.allocate_rect(ui.max_rect(), egui::Sense::click_and_drag());
            let mut k = Known { data: &data, pictures: &mut pictures, source: &source };
            if let Some(Go::Place(map, x, y)) = m.show(ui, &resp, &camera, 0, &mut k) {
                went.push((map, x, y));
            }
        };
        // The camera looks at the warp, and the bubble with the button is below it on the right.
        d.click(egui::pos2(620.0, 400.0), &mut show);
        // Clicking the bubble itself does not reach the map, which would close it.
        d.click(egui::pos2(900.0, 445.0), &mut show);
        d.click(egui::pos2(750.0, 670.0), &mut show);
        assert_eq!(went, [("map/3".to_owned(), 5.0, 6.0)]);
    }

    #[test]
    fn maps_with_the_same_place_take_turns() {
        let d = data();
        let mut m = Marks::default();
        m.prepare(&d, 0);
        let shown = |m: &Marks| m.visible().map(|s| s.id.clone()).collect::<Vec<_>>();
        assert_eq!(shown(&m), ["map/0", "map/1"]);
        m.visit(&d, "map/2", 0.0, 0.0, &|_, _| None);
        assert_eq!(shown(&m), ["map/0", "map/2"]);
        assert_eq!(matrix_of(&d, "map/3"), Some(7));
    }

    #[test]
    fn worlds_in_meters_show_all_their_areas() {
        let mut d = Dataset::default();
        let person = json!([{"position": [5.0, 1.0, -3.0]}]);
        d.add("maps", "map/world", "Welt", json!({"unit": "meters"}));
        d.add("maps", "map/a", "Gebiet", json!({"unit": "meters", "part_of": "map/world", "people": person}));
        d.add("maps", "map/b", "Raum", json!({"unit": "meters", "people": person}));
        let mut m = Marks::default();
        m.prepare_meters(&d, "map/world");
        assert_eq!((m.maps.as_slice(), m.points.len(), m.points[0].at), (&["map/world".to_owned(), "map/a".to_owned()][..], 1, Vec3::new(5.0, 1.0, -3.0)));
        assert_eq!(m.visit(&d, "map/a", 1.0, 2.0, &|_, _| Some(7.0)), Some(Vec3::new(1.0, 7.0, 2.0)));
    }

    #[test]
    fn fields_have_a_place_in_the_world() {
        let at = Marks::default().visit(&data(), "map/1", 3.0, 4.0, &|_, _| None).unwrap();
        assert_eq!(at, Vec3::new((32.0 + 3.5) * 16.0, 32.0, (32.0 + 4.5) * 16.0));
    }
}
