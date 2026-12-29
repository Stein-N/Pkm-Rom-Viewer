//! Picture of a map with everything that is on it: people, warps, signs, items,
//! triggers and where one can walk.

use super::data_view::{Go, spoken};
use super::pictures::Pictures;
use super::{Bubble, Pan, floating, theme};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use pkm_rom_viewer::gamedata::{Dataset, Record, field};
use pkm_rom_viewer::library::Source;
use serde_json::Value;
use std::sync::Arc;

/// Fields of a map that hold things with a position, their German names and
/// colors, from bottom to top
pub const LAYERS: [(&str, &str, Color32); 10] = [
    ("triggers", "Auslöser", Color32::from_rgb(0xB9, 0x7A, 0xF0)),
    ("warps", "Warps", Color32::from_rgb(0x4F, 0xA8, 0xFF)),
    ("signs", "Schilder", Color32::from_rgb(0xFF, 0xC4, 0x4D)),
    ("hidden_objects", "Verstecktes", Color32::from_rgb(0xFF, 0x8F, 0x4D)),
    ("hidden_items", "Versteckte Items", Color32::from_rgb(0x4D, 0xE0, 0xC8)),
    ("people", "Personen", Color32::from_rgb(0xF0, 0x52, 0x5C)),
    ("items", "Items", Color32::from_rgb(0x7D, 0xE0, 0x5A)),
    ("pokemon", "Wilde Pokémon", Color32::from_rgb(0xFF, 0x6F, 0xC4)),
    ("raid_dens", "Raids", Color32::from_rgb(0xC8, 0xD8, 0xFF)),
    ("fly_points", "Flugpunkte", Color32::from_rgb(0xFF, 0xF0, 0x70)),
];

/// Names for a single thing of each layer
const ONE: [&str; LAYERS.len()] =
    ["Auslöser", "Warp", "Schild", "Versteckt", "Verstecktes Item", "Person", "Item", "Pokémon", "Raid", "Flugpunkt"];

/// Whether the positions of a map are meters instead of fields
pub fn in_meters(map: &Value) -> bool {
    map["unit"] == "meters"
}

/// Position in meters: x, height and z
pub fn position(e: &Value) -> Option<[f32; 3]> {
    let p = &e["position"];
    Some([number(&p[0])?, number(&p[1])?, number(&p[2])?])
}

/// Corner and size of a map in meters, seen from above
pub fn extent(map: &Value) -> Option<Rect> {
    let end = |k: &str| Some(pos2(number(&map["bounds"][k][0])?, number(&map["bounds"][k][2])?));
    Some(Rect::from_min_max(end("min")?, end("max")?)).filter(|r| r.width() > 0.0 && r.height() > 0.0)
}

/// The picture for a map in meters and what it covers. Areas of an open
/// world are a part of its picture.
pub fn backing<'a>(d: &'a Dataset, map: &'a Value) -> Option<(&'a str, Rect)> {
    let own = |v: &'a Value| Some((v["picture"].as_str()?, extent(v)?));
    own(map).or_else(|| own(&d.get(map["part_of"].as_str()?)?.value))
}

/// Where a part of a picture is in it, and where on the screen it belongs. The
/// part may be larger than what the picture covers and is empty there.
fn placed(covers: Rect, part: Rect, area: Rect) -> Option<(Rect, Rect)> {
    let seen = part.intersect(covers);
    let to = |a: Pos2, from: Rect, to: Rect| to.min + (a - from.min) / from.size() * to.size();
    let within = |to_rect: Rect, from: Rect| Rect::from_min_max(to(seen.min, from, to_rect), to(seen.max, from, to_rect));
    seen.is_positive().then(|| (within(Rect::from_min_size(Pos2::ZERO, vec2(1.0, 1.0)), covers), within(area, part)))
}

fn section(p: &egui::Painter, picture: egui::TextureId, covers: Rect, part: Rect, area: Rect) {
    if let Some((uv, place)) = placed(covers, part, area) {
        p.image(picture, place, uv, Color32::WHITE);
    }
}

pub struct MapView {
    id: String,
    pan: Pan,
    layers: [bool; LAYERS.len()],
    collision: bool,
    /// Layer and number of what was clicked
    focus: Option<(usize, usize)>,
    /// The field one came to, or x and z in meters
    target: Option<(f32, f32)>,
    /// The same until the map is shown in the middle
    arriving: Option<Pos2>,
    /// Shows where the clicked warp leads
    bubble: Bubble,
}

impl Default for MapView {
    fn default() -> Self {
        Self { id: String::new(), pan: Pan::default(), layers: [true; LAYERS.len()], collision: false, focus: None, target: None, arriving: None, bubble: Bubble::default() }
    }
}

fn number(v: &Value) -> Option<f32> {
    v.as_f64().map(|v| v as f32)
}

impl MapView {
    pub fn show_map(&mut self, id: &str) {
        if self.id != id {
            *self = Self { id: id.to_owned(), layers: self.layers, collision: self.collision, ..Default::default() };
        }
    }

    /// Moves to a field, for example the end of a warp.
    pub fn visit(&mut self, x: f32, y: f32) {
        (self.target, self.arriving) = (Some((x, y)), Some(pos2(x, y)));
        self.focus = None;
        self.pan.center_on(pos2((x + 0.5) * 16.0, (y + 0.5) * 16.0), 3.0);
    }

    /// What was clicked, with its name
    pub fn focus<'a>(&self, r: &'a Record) -> Option<(String, &'a Value)> {
        let (layer, n) = self.focus?;
        let v = r.value[LAYERS[layer].0].get(n)?;
        Some((format!("{} {}", ONE[layer], v["number"].as_u64().unwrap_or(n as u64)), v))
    }

    /// Selects the thing with this number, e.g. `warps/0`, or
    /// shows where one can walk: `collision/1`.
    pub fn select(&mut self, what: &str) {
        let Some((key, n)) = what.split_once('/') else { return };
        if key == "collision" {
            self.collision = n != "0";
            return;
        }
        self.focus = LAYERS.iter().position(|l| l.0 == key).zip(n.parse().ok());
    }

    fn show_layers(&mut self, ui: &mut Ui, map: &Value) {
        let used = |key: &str| key != "hidden_objects" && (LAYERS.iter().take(6).any(|l| l.0 == key) || map[key].as_array().is_some_and(|l| !l.is_empty()));
        ui.horizontal_wrapped(|ui| {
            for (on, (_, name, color)) in self.layers.iter_mut().zip(LAYERS).filter(|(_, l)| used(l.0)).rev() {
                let button = theme::toggle(ui, on, name);
                // The color it has on the map
                let line = [button.rect.left_bottom() + vec2(8.0, -2.0), button.rect.right_bottom() + vec2(-8.0, -2.0)];
                ui.painter().line_segment(line, Stroke::new(2.0, color.gamma_multiply(if *on { 1.0 } else { 0.3 })));
            }
            // They are signs one cannot see.
            self.layers[3] = self.layers[2];
            if in_meters(map) {
                return;
            }
            let hint = "Rot: blockiert, blau: Wasser, grün: hohes Gras, gelb: Kante, orange: Theke oder Baum, violett: Tür";
            theme::toggle(ui, &mut self.collision, "Begehbarkeit").on_hover_text(hint);
        });
    }

    /// A map in meters: its picture with a mark for everything on it
    fn show_meters(&mut self, ui: &mut Ui, d: &Dataset, r: &Record, pictures: &mut Pictures, source: &Arc<dyn Source>) -> Option<Go> {
        let v = &r.value;
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, 0.0, theme::BG);
        let points = LAYERS.iter().flat_map(|l| v[l.0].as_array().into_iter().flatten()).filter_map(position);
        let around = points.fold(Rect::NOTHING, |r, [x, _, z]| r.union(Rect::from_center_size(pos2(x, z), vec2(4.0, 4.0))));
        let Some(whole) = extent(v).or_else(|| Some(around).filter(|r| r.is_positive())) else {
            p.text(rect.center(), Align2::CENTER_CENTER, "Zu diesem Gebiet ist keine Lage bekannt", FontId::proportional(14.0), theme::MUTED);
            floating(ui, rect, "layers", Align2::LEFT_TOP, &mut |ui| self.show_layers(ui, v));
            return None;
        };
        let free = Rect::from_min_max(rect.min + vec2(0.0, 76.0), rect.max);
        // As many points as a map with fields would have
        let k = 1000.0 / whole.width().max(whole.height());
        let area = self.pan.update(ui, &resp, free, whole.size() * k, 0.88);
        let size = self.pan.zoom * k;
        // The position one came to is given in meters.
        if let Some(at) = self.arriving.take() {
            self.pan.center_on(((at - whole.min) * k).to_pos2(), 1.5);
        }
        p.rect_filled(area, 0.0, theme::CARD);
        if let Some((t, covers)) = backing(d, v).and_then(|(path, covers)| Some((pictures.get(ui.ctx(), source, path)?, covers))) {
            section(&p, t.handle.id(), covers, whole, area);
        }
        let pointer = resp.hover_pos();
        let (mut hovered, mut nearest, mut tip) = (None, 9.0, None);
        for (layer, (key, _, color)) in LAYERS.iter().enumerate().filter(|(i, _)| self.layers[*i]) {
            for (n, e) in v[*key].as_array().into_iter().flatten().enumerate() {
                let Some([x, _, z]) = position(e) else { continue };
                let c = area.min + (pos2(x, z) - whole.min) * size;
                if self.focus == Some((layer, n)) {
                    tip = Some(c);
                }
                if !rect.contains(c) {
                    continue;
                }
                spot(&p, c, key, *color, self.focus == Some((layer, n)));
                if let Some(away) = pointer.map(|p| p.distance(c)).filter(|a| *a < nearest) {
                    (hovered, nearest) = (Some((layer, n)), away);
                }
            }
        }
        if let Some((x, z)) = self.target {
            let c = area.min + (pos2(x, z) - whole.min) * size;
            p.circle_stroke(c, 12.0, Stroke::new(5.0, Color32::BLACK));
            p.circle_stroke(c, 12.0, Stroke::new(3.0, theme::ACCENT));
        }
        if resp.clicked() {
            self.focus = hovered;
            self.bubble.close();
        }
        if let Some(m) = pointer.map(|p| whole.min + (p - area.min) / size) {
            let label = format!("x {:.0} m  z {:.0} m", m.x, m.y);
            p.text(rect.right_bottom() + vec2(-14.0, -12.0), Align2::RIGHT_BOTTOM, label, FontId::proportional(12.0), theme::MUTED);
        }
        if let Some((layer, n)) = hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            resp.on_hover_text_at_pointer(hint(d, LAYERS[layer].0, &v[LAYERS[layer].0][n]));
        }
        floating(ui, rect, "layers", Align2::LEFT_TOP, &mut |ui| self.show_layers(ui, v));
        self.show_destination(ui, d, r, rect, tip, pictures, source)
    }

    /// The target of the clicked warp, next to the warp at `tip`
    #[allow(clippy::too_many_arguments)]
    fn show_destination(&mut self, ui: &mut Ui, d: &Dataset, r: &Record, rect: Rect, tip: Option<Pos2>, pictures: &mut Pictures, source: &Arc<dyn Source>) -> Option<Go> {
        let (Some((1, n)), Some(tip)) = (self.focus, tip) else { return None };
        let mut go = None;
        self.bubble.show(ui, rect, (&r.id, n), tip, &mut |ui| go = go.take().or(destination(ui, d, &r.value["warps"][n], pictures, source)));
        go
    }

    pub fn show(&mut self, ui: &mut Ui, d: &Dataset, r: &Record, pictures: &mut Pictures, source: &Arc<dyn Source>) -> Option<Go> {
        let v = &r.value;
        if in_meters(v) {
            return self.show_meters(ui, d, r, pictures, source);
        }
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        let (w, h) = (number(&v["width"]).unwrap_or(1.0), number(&v["height"]).unwrap_or(1.0));
        // Room for the buttons and the name of the neighbor in the north
        let free = Rect::from_min_max(rect.min + vec2(0.0, 76.0), rect.max);
        let area = self.pan.update(ui, &resp, free, vec2(w * 16.0, h * 16.0), 0.88);
        let size = self.pan.zoom * 16.0;
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, 0.0, theme::BG);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        match v["picture"].as_str().and_then(|path| pictures.get(ui.ctx(), source, path)) {
            Some(t) => _ = p.image(t.handle.id(), area, whole, Color32::WHITE),
            None => _ = p.rect_filled(area, 0.0, theme::CARD),
        }
        let cell = |x: f32, y: f32| Rect::from_min_size(area.min + vec2(x, y) * size, vec2(size, size));
        if self.collision {
            collision(&p, rect, v, &cell);
        }
        let pointer = resp.hover_pos();
        let (mut hovered, mut tip) = (None, None);
        for (layer, (key, _, color)) in LAYERS.iter().enumerate() {
            if !self.layers[layer] {
                continue;
            }
            for (n, e) in v[*key].as_array().into_iter().flatten().enumerate() {
                let (Some(x), Some(y)) = (number(&e["x"]), number(&e["y"])) else { continue };
                let c = cell(x, y);
                if pointer.is_some_and(|p| c.contains(p)) {
                    hovered = Some((layer, n));
                }
                if self.focus == Some((layer, n)) {
                    tip = Some(c.center());
                }
                if !rect.expand(3.0 * size).intersects(c) {
                    continue;
                }
                let sprite = e["sprite"].as_str().filter(|_| *key == "people").and_then(|s| pictures.get(ui.ctx(), source, s));
                match sprite {
                    Some(t) => person(&p, c, t, e),
                    None => mark(&p, c, key, *color),
                }
                if self.focus == Some((layer, n)) {
                    p.rect_stroke(c.expand(2.0), 3.0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside);
                    sight(&p, e, size, &cell);
                }
            }
        }
        if let Some((x, y)) = self.target {
            p.rect_stroke(cell(x, y).expand(3.0), 4.0, Stroke::new(3.0, theme::ACCENT), StrokeKind::Outside);
        }
        let go = neighbors(ui, &p, d, v, area, size);
        if go.is_none() && resp.clicked() {
            self.focus = hovered;
            self.bubble.close();
        }
        let coordinates = pointer.map(|p| (p - area.min) / size).filter(|c| c.x >= 0.0 && c.y >= 0.0 && c.x < w && c.y < h);
        let place = coordinates.map_or(String::new(), |c| format!("   x {:.0}  y {:.0}", c.x.floor(), c.y.floor()));
        let label = format!("{:.0} %{place}", self.pan.zoom * 100.0);
        p.text(rect.right_bottom() + vec2(-14.0, -12.0), Align2::RIGHT_BOTTOM, label, FontId::proportional(12.0), theme::MUTED);
        if let Some((layer, n)) = hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            resp.on_hover_text_at_pointer(hint(d, LAYERS[layer].0, &v[LAYERS[layer].0][n]));
        }
        floating(ui, rect, "layers", Align2::LEFT_TOP, &mut |ui| self.show_layers(ui, v));
        self.show_destination(ui, d, r, rect, tip, pictures, source).or(go)
    }
}

/// Shows where a warp leads. Clicking the button goes there.
pub fn destination(ui: &mut Ui, d: &Dataset, warp: &Value, pictures: &mut Pictures, source: &Arc<dyn Source>) -> Option<Go> {
    ui.set_max_width(260.0);
    let Some(map) = warp["to_map"].as_str().and_then(|m| d.get(m)) else {
        // Doors of shops open a menu instead of leading somewhere.
        if let Some(shop) = warp["shop"].as_str().and_then(|s| d.get(s)) {
            ui.label(egui::RichText::new(&shop.name).font(theme::bold(14.0)).color(Color32::WHITE));
            ui.label("Diese Tür öffnet das Menü des Geschäfts.");
            return ui.button("Angebot zeigen").clicked().then(|| Go::Record(shop.id.clone()));
        }
        if warp["shop_name"].is_string() {
            ui.label("Diese Tür öffnet das Menü eines Geschäfts.");
            return None;
        }
        let maps: Vec<&str> = warp["possible_maps"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if maps.is_empty() {
            ui.label(if warp["set_by_program"] == true { "Das Ziel legt erst das laufende Spiel fest." } else { "Dieser Warp hat kein festes Ziel." });
            return None;
        }
        ui.label("Führt dorthin zurück, woher man kam:");
        let mut go = None;
        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
            for m in maps {
                if ui.link(d.label(m)).on_hover_text(m).clicked() {
                    go = Some(Go::Record(m.to_owned()));
                }
            }
        });
        return go;
    };
    ui.label(egui::RichText::new(&map.name).font(theme::bold(14.0)).color(Color32::WHITE));
    if in_meters(&map.value) {
        return destination_in_meters(ui, d, map, warp, pictures, source);
    }
    let (w, h) = (number(&map.value["width"]).unwrap_or(1.0), number(&map.value["height"]).unwrap_or(1.0));
    let to = number(&warp["to_x"]).zip(number(&warp["to_y"]));
    let picture = map.value["picture"].as_str().and_then(|path| pictures.get(ui.ctx(), source, path));
    // Many rooms of the DS games fill only a corner of their map.
    let whole = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
    let mut part = picture.map_or(whole, |t| Rect::from_min_max((t.filled.min / 16.0).floor(), (t.filled.max / 16.0).ceil())).intersect(whole);
    if let Some((x, y)) = to {
        part = part.union(Rect::from_min_size(pos2(x, y), vec2(1.0, 1.0)));
    }
    let k = (240.0 / part.width().max(1.0)).min(180.0 / part.height().max(1.0)).min(16.0);
    let (area, _) = ui.allocate_exact_size(part.size() * k, Sense::hover());
    match picture {
        Some(t) => {
            let uv = Rect::from_min_max(pos2(part.left() / w, part.top() / h), pos2(part.right() / w, part.bottom() / h));
            ui.painter().image(t.handle.id(), area, uv, Color32::WHITE);
        }
        None => _ = ui.painter().rect_filled(area, 0.0, theme::CARD),
    }
    if let Some((x, y)) = to {
        let c = area.min + (pos2(x + 0.5, y + 0.5) - part.min) * k;
        ui.painter().circle_stroke(c, k.max(5.0), Stroke::new(4.0, Color32::BLACK));
        ui.painter().circle_stroke(c, k.max(5.0), Stroke::new(2.0, theme::ACCENT));
    }
    let clicked = ui.add(theme::primary("Zur Karte").min_size(vec2(ui.available_width().min(240.0), 28.0))).clicked();
    clicked.then(|| match to {
        Some((x, y)) => Go::Place(map.id.clone(), x, y),
        None => Go::Record(map.id.clone()),
    })
}

fn destination_in_meters(ui: &mut Ui, d: &Dataset, map: &Record, warp: &Value, pictures: &mut Pictures, source: &Arc<dyn Source>) -> Option<Go> {
    let to = Some(&warp["to_position"]).and_then(|p| Some(pos2(number(&p[0])?, number(&p[2])?)));
    if let Some((path, covers)) = backing(d, &map.value) {
        // Rooms are shown as a whole, open worlds around the target.
        let part = match to {
            Some(at) if covers.width().max(covers.height()) > 400.0 => Rect::from_center_size(at, vec2(320.0, 240.0)),
            _ => covers,
        };
        let k = (240.0 / part.width()).min(180.0 / part.height());
        let (area, _) = ui.allocate_exact_size(part.size() * k, Sense::hover());
        ui.painter().rect_filled(area, 0.0, theme::CARD);
        if let Some(t) = pictures.get(ui.ctx(), source, path) {
            section(ui.painter(), t.handle.id(), covers, part, area);
        }
        if let Some(at) = to {
            let c = area.min + (at - part.min) * k;
            ui.painter().circle_stroke(c, 7.0, Stroke::new(4.0, Color32::BLACK));
            ui.painter().circle_stroke(c, 7.0, Stroke::new(2.0, theme::ACCENT));
        }
    }
    let clicked = ui.add(theme::primary("Zur Karte").min_size(vec2(ui.available_width().min(240.0), 28.0))).clicked();
    clicked.then(|| match to {
        Some(at) => Go::Place(map.id.clone(), at.x, at.y),
        None => Go::Record(map.id.clone()),
    })
}

/// A mark that keeps its size, for maps without fields
pub fn spot(p: &egui::Painter, c: Pos2, key: &str, color: Color32, focused: bool) {
    let r = match key {
        "hidden_items" | "triggers" => 2.5,
        "warps" | "fly_points" => 5.0,
        _ => 4.0,
    };
    if key == "warps" {
        p.rect_filled(Rect::from_center_size(c, vec2(2.0 * r, 2.0 * r)), 2.0, color);
    } else {
        p.circle_filled(c, r, color);
    }
    p.circle_stroke(c, r + 0.5, Stroke::new(1.0, Color32::from_black_alpha(160)));
    if focused {
        p.circle_stroke(c, r + 4.0, Stroke::new(2.0, Color32::WHITE));
    }
}

/// Names of the neighbors at the edges, to go there
fn neighbors(ui: &Ui, p: &egui::Painter, d: &Dataset, v: &Value, area: Rect, size: f32) -> Option<Go> {
    let mut go = None;
    for (n, c) in v["connections"].as_array().into_iter().flatten().enumerate() {
        let Some(map) = c["map"].as_str().and_then(|m| d.get(m)) else { continue };
        let offset = number(&c["offset"]).unwrap_or(0.0);
        // The middle of the part at which both maps touch
        let middle = |own: f32, other: &Value| {
            let end = offset + number(other).unwrap_or(own);
            (offset.max(0.0) + end.min(own)) / 2.0 * size
        };
        let (w, h) = (area.width() / size, area.height() / size);
        let (at, align) = match c["direction"].as_str() {
            Some("north") => (pos2(area.left() + middle(w, &map.value["width"]), area.top() - 8.0), Align2::CENTER_BOTTOM),
            Some("south") => (pos2(area.left() + middle(w, &map.value["width"]), area.bottom() + 8.0), Align2::CENTER_TOP),
            Some("west") => (pos2(area.left() - 8.0, area.top() + middle(h, &map.value["height"])), Align2::RIGHT_CENTER),
            _ => (pos2(area.right() + 8.0, area.top() + middle(h, &map.value["height"])), Align2::LEFT_CENTER),
        };
        // One dives to places below, they are at no edge.
        let (at, align, name) = match c["direction"].as_str() {
            Some("dive") => (area.right_bottom() + vec2(0.0, 28.0), Align2::RIGHT_TOP, format!("Tauchen: {}", map.name)),
            Some("emerge") => (area.right_bottom() + vec2(0.0, 28.0), Align2::RIGHT_TOP, format!("Auftauchen: {}", map.name)),
            _ => (at, align, map.name.clone()),
        };
        let text = p.layout_no_wrap(name, theme::bold(13.0), Color32::PLACEHOLDER);
        let r = align.anchor_size(at, text.size());
        let resp = ui.interact(r.expand(5.0).intersect(p.clip_rect()), ui.scope_id().with(("neighbor", n)), Sense::click());
        p.galley(r.min, text, if resp.hovered() { theme::ACCENT } else { theme::MUTED });
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Zur Nachbarkarte").clicked() {
            go = Some(Go::Record(map.id.clone()));
        }
    }
    go
}

/// What appears next to the pointer
pub fn hint(d: &Dataset, kind: &str, e: &Value) -> String {
    let name = |key: &str| e[key].as_str().map(|s| d.label(s));
    if kind == "warps" {
        let to = name("to_map").or_else(|| name("shop")).unwrap_or_else(|| if e["to_last_map"] == true { "letzte Karte".into() } else { "Ziel nicht festgelegt".into() });
        return format!("Warp {}: {to}", e["number"]);
    }
    let what = name("trainer").map(|t| format!("Trainer {t}")).or_else(|| Some(format!("Item {}", name("item")?))).or_else(|| Some(format!("{} Lv. {}", name("pokemon")?, e["level"]))).or_else(|| e["place"].as_str().map(str::to_owned));
    // One of several items lies there by chance.
    let what = what.or_else(|| {
        let mut names: Vec<String> = e["one_of"].as_array()?.iter().filter_map(|i| Some(d.label(i.as_str()?))).collect();
        names.dedup();
        Some(format!("Eines von: {}", names.join(", ")))
    });
    let text = spoken(d, e).first().and_then(|t| d.get(t)).map(|t| t.name.clone());
    let parts: Vec<String> = [what, text].into_iter().flatten().collect();
    if !parts.is_empty() {
        return parts.join("\n");
    }
    let (all, one) = LAYERS.iter().zip(ONE).find(|(l, _)| l.0 == kind).map_or(("", ""), |(l, one)| (l.1, one));
    e["inner_name"].as_str().map_or_else(|| format!("{all} {}", e["number"]), |name| format!("{one} {name}"))
}

pub fn mark(p: &egui::Painter, c: Rect, key: &str, color: Color32) {
    let r = c.shrink(c.width() * 0.08);
    let line = Stroke::new((c.width() / 14.0).clamp(1.0, 3.0), color);
    match key {
        "people" | "hidden_items" => {
            p.circle_filled(c.center(), c.width() * 0.32, color.gamma_multiply(0.75));
            p.circle_stroke(c.center(), c.width() * 0.32, Stroke::new(1.0, Color32::WHITE));
        }
        _ => {
            p.rect(r, 2.0, color.gamma_multiply(0.35), line, StrokeKind::Inside);
        }
    }
}

/// Draws the picture for the direction. The sheets hold down, up and left side
/// by side; right is left in the mirror.
pub fn person(p: &egui::Painter, c: Rect, t: &super::pictures::Picture, e: &Value) {
    let (w, h) = (t.width as f32, t.height as f32);
    let side = |key: &str, all: f32| number(&e["sprite_size"][key]).unwrap_or(16.0).clamp(1.0, all);
    let (fw, fh) = (side("width", w), side("height", h));
    let facing = e["facing"].as_str().unwrap_or_default();
    let n = match facing {
        "up" => 1.0,
        "left" | "right" => 2.0,
        _ => 0.0,
    };
    let n = if n < (w / fw).floor() { n } else { 0.0 };
    let (mut a, mut b) = (n * fw / w, (n + 1.0) * fw / w);
    if facing == "right" && n > 0.0 {
        std::mem::swap(&mut a, &mut b);
    }
    // People stand on their field, and tall ones reach into the next.
    let size = vec2(fw, fh) / 16.0 * c.width();
    let r = Rect::from_min_size(pos2(c.center().x - size.x / 2.0, c.bottom() - size.y), size);
    p.image(t.handle.id(), r, Rect::from_min_max(pos2(a, 0.0), pos2(b, fh / h)), Color32::WHITE);
}

/// The fields on which a trainer notices somebody
fn sight(p: &egui::Painter, e: &Value, size: f32, cell: &dyn Fn(f32, f32) -> Rect) {
    let (Some(x), Some(y), Some(n)) = (number(&e["x"]), number(&e["y"]), number(&e["sight"])) else { return };
    let (dx, dy) = match e["facing"].as_str() {
        Some("up") => (0.0, -1.0),
        Some("down") => (0.0, 1.0),
        Some("left") => (-1.0, 0.0),
        Some("right") => (1.0, 0.0),
        _ => return,
    };
    for i in 1..=(n as i32).min(15) {
        p.rect_filled(cell(x + dx * i as f32, y + dy * i as f32).shrink(size * 0.12), 2.0, theme::ACCENT.gamma_multiply(0.45));
    }
}

fn collision(p: &egui::Painter, view: Rect, v: &Value, cell: &dyn Fn(f32, f32) -> Rect) {
    for (y, row) in v["fields"]["rows"].as_array().into_iter().flatten().enumerate() {
        let (first, last) = (cell(0.0, y as f32), view);
        if first.bottom() < last.top() || first.top() > last.bottom() {
            continue;
        }
        for (x, sign) in row.as_str().unwrap_or_default().chars().enumerate() {
            let c = cell(x as f32, y as f32);
            let Some(color) = paint(sign) else { continue };
            if view.intersects(c) {
                p.rect_filled(c.shrink(c.width() * 0.03), 0.0, color.gamma_multiply(0.45));
                ledge(p, c, sign);
            }
        }
    }
    for b in v["barriers"].as_array().into_iter().flatten() {
        let (Some(x), Some(y)) = (number(&b["x"]), number(&b["y"])) else { continue };
        let c = cell(x, y);
        let (a, b) = match b["side"].as_str() {
            Some("up") => (c.left_top(), c.right_top()),
            Some("down") => (c.left_bottom(), c.right_bottom()),
            Some("left") => (c.left_top(), c.left_bottom()),
            _ => (c.right_top(), c.right_bottom()),
        };
        p.line_segment([a, b], Stroke::new((c.width() / 8.0).max(1.5), Color32::from_rgb(0xFF, 0x30, 0x30)));
    }
}

/// An arrow in the direction one can jump
/// Color for a sign in the grid, none for free fields
pub fn paint(sign: char) -> Option<Color32> {
    Some(match sign {
        field::FREE | field::OUTSIDE => return None,
        field::BLOCKED => Color32::from_rgb(0xE0, 0x30, 0x30),
        field::WATER | field::WATERFALL | field::WHIRLPOOL => Color32::from_rgb(0x30, 0x70, 0xF0),
        field::GRASS | field::DARK_GRASS => Color32::from_rgb(0x30, 0xC0, 0x40),
        field::DOOR => Color32::from_rgb(0xD0, 0x60, 0xF0),
        field::ICE => Color32::from_rgb(0x70, 0xE0, 0xF0),
        field::COUNTER | field::CUT_TREE => Color32::from_rgb(0xF0, 0x90, 0x30),
        _ => Color32::from_rgb(0xF0, 0xD0, 0x30),
    })
}

fn ledge(p: &egui::Painter, c: Rect, sign: char) {
    let d = match sign {
        field::LEDGE_DOWN => vec2(0.0, 1.0),
        field::LEDGE_UP => vec2(0.0, -1.0),
        field::LEDGE_LEFT => vec2(-1.0, 0.0),
        field::LEDGE_RIGHT => vec2(1.0, 0.0),
        _ => return,
    };
    let (m, k) = (c.center(), c.width() * 0.25);
    let points: Vec<Pos2> = vec![m + d * k, m + (d.rot90() - d) * k, m + (-d.rot90() - d) * k];
    p.add(egui::Shape::convex_polygon(points, Color32::BLACK.gamma_multiply(0.7), Stroke::NONE));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_map_may_be_larger_than_the_picture() {
        let r = |a: f32, b: f32, c: f32, d: f32| Rect::from_min_max(pos2(a, b), pos2(c, d));
        // The part begins 10 m left of the picture.
        let (uv, place) = placed(r(100.0, 0.0, 200.0, 100.0), r(90.0, 0.0, 130.0, 50.0), r(0.0, 0.0, 400.0, 500.0)).unwrap();
        assert_eq!((uv, place), (r(0.0, 0.0, 0.3, 0.5), r(100.0, 0.0, 400.0, 500.0)));
        assert_eq!(placed(r(0.0, 0.0, 1.0, 1.0), r(5.0, 5.0, 6.0, 6.0), r(0.0, 0.0, 1.0, 1.0)), None);
    }

    #[test]
    fn hints_name_what_is_there() {
        let mut d = Dataset::default();
        d.add("maps", "map/2", "Haus", json!({}));
        d.add("texts", "text/1", "Willkommen", json!({"text": "Willkommen\nhier"}));
        assert_eq!(hint(&d, "warps", &json!({"number": 1, "to_map": "map/2"})), "Warp 1: Haus");
        assert_eq!(hint(&d, "signs", &json!({"number": 0, "text": "text/1"})), "Willkommen");
        assert_eq!(hint(&d, "people", &json!({"number": 4})), "Personen 4");
        assert_eq!(hint(&d, "fly_points", &json!({"inner_name": "PC_14"})), "Flugpunkt PC_14");
    }

    #[test]
    fn areas_use_a_part_of_the_picture_of_their_world() {
        let bounds = |a: f32, b: f32| json!({"min": [a, 0, a], "max": [b, 0, b]});
        let mut d = Dataset::default();
        d.add("maps", "map/world", "Welt", json!({"unit": "meters", "picture": "map/world", "bounds": bounds(0.0, 1000.0)}));
        d.add("maps", "map/area", "Gebiet", json!({"unit": "meters", "part_of": "map/world", "bounds": bounds(100.0, 200.0)}));
        d.add("maps", "map/lost", "Nirgendwo", json!({"unit": "meters"}));
        let of = |id: &str| backing(&d, &d.get(id).unwrap().value);
        assert_eq!(of("map/area"), Some(("map/world", Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 1000.0)))));
        assert_eq!((of("map/lost"), extent(&d.get("map/area").unwrap().value).map(|r| r.width())), (None, Some(100.0)));
        assert_eq!((position(&json!({"position": [1, 2, 3]})), position(&json!({"x": 1}))), (Some([1.0, 2.0, 3.0]), None));
    }

    #[test]
    fn layers_stay_from_map_to_map() {
        let mut m = MapView { collision: true, focus: Some((1, 0)), ..Default::default() };
        m.show_map("map/1");
        assert!(m.collision && m.focus.is_none());
        m.visit(2.0, 3.0);
        assert_eq!(m.target, Some((2.0, 3.0)));
    }
}
