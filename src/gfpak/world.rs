//! Areas of Sword, Shield and the Let's Go games: ground and buildings, plants from lists, and the
//! objects of the zones. Everything is measured in centimeters.

use super::files::Files;
use super::gfbmdl;
use super::paint::WATER;
use crate::scene::{Alpha, Cull, Model, Texture};
use crate::switch::data::{galar, kanto_scripts};
use crate::switch::flat::{self, Table};
use crate::switch::trpfs::hash_path;
use crate::world::{Builder, Collision, Layer, Level, Place, Prop, World};
use anyhow::{Result, bail};
use glam::{EulerRot, Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const MODELS: &str = "bin/field/model/";
/// Where the things of a game are, and in which columns
struct Layout {
    places: &'static str,
    /// Tables of names outside the archive
    names: &'static [&'static str],
    label: usize,
    parent: usize,
    /// Objects with a model
    objects: usize,
    /// Flowers and grass
    flowers: Option<usize>,
    /// Lists that say how far a zone goes, and whether their objects are deep
    lists: &'static [(usize, bool)],
}

const GALAR: Layout = Layout {
    places: "bin/archive/field/resident/placement.gfpak",
    names: &[],
    label: 7,
    parent: 12,
    objects: 1,
    flowers: None,
    lists: &[(3, false), (6, false), (7, false), (8, true), (11, false), (13, false), (16, true), (19, false), (20, false)],
};
const KANTO: Layout = Layout {
    places: "bin/archive/field/placement.gfpak",
    names: &["bin/field/param/placement/table/AreaNameHashTable.tbl", "bin/field/param/placement/table/ZoneNameHashTable.tbl"],
    label: 9,
    parent: 13,
    objects: 2,
    flowers: Some(5),
    lists: &[(1, false), (4, false), (13, false), (14, false), (15, true), (17, false)],
};

impl Layout {
    fn of(files: &Files) -> &'static Self {
        if files.pak(KANTO.places).is_some() { &KANTO } else { &GALAR }
    }
}
const PLANTS: &str = "bin/archive/field/resident/instance_obj.gfpak";
/// Scripts of Let's Go, and the one that begins a new game
const SCRIPTS: &str = "bin/archive/script_amx.gfpak";
const START: &str = "bin/script/amx/init_scr.amx";
/// Larger pictures take much room and are only seen from afar.
const PICTURE: u32 = 1024;

/// A piece of ground that is loaded at once, with one or more zones on it
pub struct Area {
    pub name: String,
    models: Vec<String>,
    /// Files with what one stands on and what stops one
    shapes: Vec<String>,
    /// Names, labels and places of the zones
    pub zones: Vec<Zone>,
}

/// A part of an area with a name of its own
pub struct Zone {
    pub name: String,
    /// Checksum of the label of its name
    pub label: u64,
    /// Town a room belongs to
    pub parent: Option<String>,
    /// Where things are in it, in meters
    pub points: Vec<Vec3>,
}

impl Area {
    pub fn is_battle(&self) -> bool {
        self.name.starts_with("a_btl")
    }

    /// Rooms have a part for the building and one for the room in their name.
    pub fn is_room(&self) -> bool {
        // "t011r04" in Kanto, where "area04", "safari" and "r004d01" for caves are others
        let digits = self.name.get(1..4).is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
        let kanto = digits && self.name.len() > 4 && self.name.as_bytes()[4] != b'd';
        !self.is_battle() && (self.name.matches('_').count() >= 2 || kanto)
    }

    /// Record in the data: the only zone, or one for all of them together
    pub fn map(&self) -> Option<String> {
        match self.zones.as_slice() {
            [] => None,
            [one] => Some(format!("map/{}", one.name)),
            _ => Some(format!("map/{}", self.name)),
        }
    }
}

/// Files with placements, without the tables of names between them
fn placements(files: &Files) -> (Vec<Vec<u8>>, HashMap<u64, String>) {
    let layout = Layout::of(files);
    let Some(pak) = files.pak(layout.places).and_then(|p| p.get()) else { return Default::default() };
    let all: Vec<Vec<u8>> = (0..pak.entries.len()).into_par_iter().filter_map(|i| pak.read(i).ok()).collect();
    let (tables, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|d| d.starts_with(b"AHTB"));
    let more: Vec<Vec<u8>> = layout.names.iter().filter_map(|p| files.read(p).ok()).collect();
    (rest, tables.iter().chain(&more).flat_map(|d| galar::hashed(d)).collect())
}

fn zone(z: &Table, layout: &Layout, names: &HashMap<u64, String>) -> Option<Zone> {
    let head = z.table(0)?;
    let points = layout.lists.iter().flat_map(|(i, deep)| z.vec(*i).tables().filter_map(|t| galar::unwrapped(t, *deep)).map(|t| t.1).collect::<Vec<_>>());
    let points = points.map(|t| Vec3::new(t.f32(0, 0.0), t.f32(1, 0.0), t.f32(2, 0.0)) * METER).filter(|p| p.x != 0.0 || p.z != 0.0).collect();
    Some(Zone { name: names.get(&galar::hash(&head, 1))?.clone(), label: galar::hash(&head, layout.label), parent: names.get(&galar::hash(&head, layout.parent)).cloned(), points })
}

/// Areas with ground of their own
pub fn areas(files: &Files) -> Vec<Area> {
    let (data, names) = placements(files);
    let layout = Layout::of(files);
    // The archive of Galar also has settings, which name no area.
    let is_area = |n: &str| layout.objects == KANTO.objects || n.starts_with("a_");
    let mut zones: BTreeMap<&str, Vec<Zone>> = BTreeMap::new();
    for root in data.iter().filter_map(|d| flat::root(d).ok()) {
        if let Some(a) = names.get(&galar::hash(&root, 1)).filter(|n| is_area(n)) {
            zones.entry(a).or_default().extend(root.vec(0).tables().filter_map(|z| zone(&z, layout, &names)));
        }
    }
    let mut folders: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for p in files.loose() {
        if let Some((folder, _)) = p.strip_prefix(MODELS).and_then(|p| p.split_once('/')) {
            folders.entry(folder).or_default().push(p);
        }
    }
    let known: BTreeSet<&str> = names.values().map(String::as_str).filter(|n| n.starts_with("a_")).chain(zones.keys().copied()).chain(folders.keys().copied()).collect();
    let mut out = Vec::new();
    for name in known {
        // The settings list the parts of an area, which may be those of another folder.
        // Galar has a file for each, Kanto a folder.
        let (list, [model, wall, floor]) = match files.read(&format!("bin/field/param/terrain/{name}.bin")) {
            Ok(d) => (d, [0, 4, 5]),
            Err(_) => (files.read(&format!("bin/field/param/terrain/{name}/terrain_data.bin")).unwrap_or_default(), [6, 8, 9]),
        };
        let rows = flat::root(&list).map(|r| r.vec(0).tables().filter_map(|t| t.table(0)).collect::<Vec<Table>>()).unwrap_or_default();
        let text = |t: &Table, i: usize| t.str(i).filter(|p| !p.is_empty()).map(str::to_owned);
        let models = rows.iter().filter_map(|t| text(t, model)).chain(folders.get(name).into_iter().flatten().map(|p| (*p).to_owned()));
        let models: BTreeSet<String> = models.filter(|p| is_wanted(p) && files.contains(p)).collect();
        let shapes: BTreeSet<String> = rows.iter().flat_map(|t| [text(t, wall), text(t, floor)]).flatten().filter(|p| files.contains(p)).collect();
        if models.iter().any(|m| m.ends_with(".gfbmdl")) {
            out.push(Area { name: name.to_owned(), models: models.into_iter().collect(), shapes: shapes.into_iter().collect(), zones: zones.remove(name).unwrap_or_default() });
        }
    }
    out
}

/// What one stands on and what stops one, as far as one material goes
pub struct Shape {
    /// "col_tsuchi" for soil
    pub material: String,
    pub triangles: Vec<[Vec3; 3]>,
}

pub fn shapes(d: &[u8]) -> Vec<Shape> {
    let Ok(root) = flat::root(d) else { return Vec::new() };
    let names: Vec<&str> = root.vec(0).tables().map(|t| t.str(0).unwrap_or_default()).collect();
    let mut out = Vec::new();
    for piece in root.vec(2).tables() {
        let points = piece.vec(2);
        // Some files have an empty fourth number behind every point.
        let wide = points.len > 3 && points.f32(3).is_nan();
        let size = if wide { 4 } else { 3 };
        let point = |i: u16| (size * i as usize + 2 < points.len).then(|| Vec3::from([0, 1, 2].map(|k| points.f32(size * i as usize + k))) * METER);
        for part in piece.vec(0).tables() {
            let list = part.vec(1);
            let triangles = (0..list.len / 3).filter_map(|t| Some([point(list.u16(3 * t))?, point(list.u16(3 * t + 1))?, point(list.u16(3 * t + 2))?])).collect();
            out.push(Shape { material: names.get(part.u32(0, 0) as usize).copied().unwrap_or_default().to_owned(), triangles });
        }
    }
    out
}

/// Walls reach far above and below the ground, where they would hide all
/// else in the view. They end a little above the nearest ground.
fn cut(t: [Vec3; 3], floor: &[Vec3]) -> [Vec3; 3] {
    const TALL: f32 = 20.0;
    const SHOWN: f32 = 2.5;
    let (low, high) = t.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.y), a.1.max(p.y)));
    if high - low < TALL {
        return t;
    }
    let middle = (t[0] + t[1] + t[2]) / 3.0;
    let away = |p: &&Vec3| (p.x - middle.x).powi(2) + (p.z - middle.z).powi(2);
    let Some(ground) = floor.iter().min_by(|a, b| away(a).total_cmp(&away(b))).map(|p| p.y) else { return t };
    t.map(|p| Vec3::new(p.x, p.y.clamp(ground, ground + SHOWN), p.z))
}

impl Area {
    /// File names and shapes in them
    pub fn shapes(&self, files: &Files) -> Vec<(&str, Vec<Shape>)> {
        self.shapes.iter().map(|p| (p.rsplit('/').next().unwrap_or(p), shapes(&files.read(p).unwrap_or_default()))).collect()
    }

    pub fn collision(&self, files: &Files) -> Collision {
        let mut out = Collision::default();
        let files = self.shapes(files);
        let of = |wall: bool| files.iter().filter(move |f| f.0.ends_with("_wall.gfbcol") == wall).flat_map(|f| &f.1).flat_map(|s| &s.triangles);
        let floor: Vec<Vec3> = of(false).flatten().copied().collect();
        of(false).for_each(|t| out.add(*t));
        let walls: Vec<[Vec3; 3]> = of(true).copied().collect::<Vec<_>>().into_par_iter().map(|t| cut(t, &floor)).collect();
        walls.into_iter().for_each(|t| out.add(t));
        out
    }
}

/// Shapes and places are in centimeters. Both become meters, so that sizes
/// of shapes fit those of the world.
const METER: f32 = 0.01;

fn to_meters(mut at: Mat4) -> Mat4 {
    at.w_axis *= glam::Vec4::new(METER, METER, METER, 1.0);
    at
}

/// Half as large until it fits
fn smaller(mut t: Texture) -> Texture {
    while t.width.max(t.height) > PICTURE && t.width.min(t.height) > 1 {
        let (w, h) = (t.width as usize, t.height as usize);
        let (nw, nh) = (w / 2, h / 2);
        let at = |x: usize, y: usize, c: usize| u32::from(t.rgba[4 * (y * w + x) + c]);
        t.rgba = (0..nw * nh).flat_map(|i| {
            let (x, y) = (2 * (i % nw), 2 * (i / nw));
            std::array::from_fn::<u8, 4, _>(|c| ((at(x, y, c) + at(x + 1, y, c) + at(x, y + 1, c) + at(x + 1, y + 1, c)) / 4) as u8)
        }).collect();
        (t.width, t.height) = (nw as u32, nh as u32);
    }
    t
}

fn floats(t: &Table, i: usize) -> Vec3 {
    t.floats::<3>(i).map_or(Vec3::ZERO, Vec3::from)
}

/// Plants: name of the model and where it stands
fn plants(d: &[u8]) -> Vec<(String, Mat4)> {
    let mut out = Vec::new();
    for group in flat::root(d).into_iter().flat_map(|r| r.vec(2).tables()) {
        for kind in group.vec(2).tables() {
            let Some(model) = kind.str(1).and_then(|m| m.rsplit('/').next()) else { continue };
            for p in kind.vec(4).tables() {
                let turn = floats(&p, 1);
                out.push((model.to_owned(), Mat4::from_scale_rotation_translation(floats(&p, 0), Quat::from_euler(EulerRot::ZYX, turn.z, turn.y, turn.x), floats(&p, 2))));
            }
        }
    }
    out
}

/// Turn and scale of an object, and where it is, in centimeters
fn placed(at: &Table) -> Mat4 {
    let v = |i: usize, usual: f32| Vec3::new(at.f32(i, usual), at.f32(i + 1, usual), at.f32(i + 2, usual));
    let turn = v(3, 0.0) * (std::f32::consts::PI / 180.0);
    Mat4::from_scale_rotation_translation(v(6, 1.0), Quat::from_euler(EulerRot::YXZ, turn.y, turn.x, turn.z), v(0, 0.0))
}

/// Flowers of Kanto: one, or several around a place, one for each corner of
/// a shape
fn flowers(files: &Files, t: &Table, out: &mut Vec<(String, Mat4)>) -> Option<()> {
    let o = t.table(0)?;
    let at = placed(&o.table(0)?);
    let model = o.str(2).filter(|m| !m.is_empty() && !m.contains("enc_"))?;
    let shape = o.str(1).filter(|p| !p.is_empty());
    let Some(shape) = shape else {
        out.push((model.to_owned(), at));
        return Some(());
    };
    let mut corners: Vec<Vec3> = Vec::new();
    for p in shapes(&files.read(shape).ok()?).iter().flat_map(|s| s.triangles.iter().flatten()) {
        if !corners.iter().any(|c| c.distance(*p) < 0.01) {
            corners.push(*p);
        }
    }
    out.extend(corners.iter().map(|c| (model.to_owned(), at * Mat4::from_translation(*c / METER))));
    Some(())
}

/// Checksums of the flags with which objects are hidden from the start
fn hidden(files: &Files) -> HashSet<u64> {
    let read = || files.pak(SCRIPTS)?.get().and_then(|g| g.entries.iter().position(|e| e.path == hash_path(START)).and_then(|i| g.read(i).ok()));
    read().map(|d| kanto_scripts::set_at_start(&d)).unwrap_or_default()
}

/// Objects of the zones with a model of their own
fn objects(files: &Files, area: &str) -> Vec<(String, Mat4)> {
    let mut out = Vec::new();
    let layout = Layout::of(files);
    let column = layout.objects;
    let wanted = hash_path(area);
    let hidden = if layout.objects == KANTO.objects { hidden(files) } else { HashSet::new() };
    let data = placements(files).0;
    for root in data.iter().filter_map(|d| flat::root(d).ok()).filter(|r| galar::hash(r, 1) == wanted) {
        for t in root.vec(0).tables().flat_map(|z| z.vec(column).tables().collect::<Vec<_>>()) {
            let Some((o, at)) = t.table(0).and_then(|o| Some((o, o.table(0)?))) else { continue };
            let Some(model) = o.str(1).filter(|m| m.ends_with(".gfbmdl")) else { continue };
            if !hidden.contains(&galar::hash(&at, 10)) {
                out.push((model.to_owned(), placed(&at)));
            }
        }
        if let Some(c) = layout.flowers {
            for t in root.vec(0).tables().flat_map(|z| z.vec(c).tables().collect::<Vec<_>>()) {
                flowers(files, &t, &mut out);
            }
        }
    }
    out
}

/// Middle and size of what is in a zone, without the few things that are
/// parked far away until a scene needs them
pub fn extent(points: &[Vec3]) -> Option<(Vec3, Vec3)> {
    let few = points.len() / 12;
    let ends = |k: usize| {
        let mut l: Vec<f32> = points.iter().map(|p| p[k]).collect();
        l.sort_by(f32::total_cmp);
        Some((*l.get(few)?, *l.get(l.len().checked_sub(few + 1)?)?))
    };
    let [x, y, z] = [ends(0)?, ends(1)?, ends(2)?];
    Some((Vec3::new(x.0, y.0, z.0), Vec3::new(x.1, y.1, z.1)))
}

/// Path of a plant in its archive, by the name of the model
fn plant_path(files: &Files, model: &str) -> Option<String> {
    let g = files.pak(PLANTS)?.get()?;
    let e = &g.entries[g.find_name(&format!("{model}.gfbmdl"))?];
    Some(format!("{PLANTS}#{:016x}/{model}.gfbmdl", e.folder))
}

/// Takes the parts with some materials out of a shape.
fn split(l: &mut Level, wanted: &dyn Fn(usize) -> bool) -> Level {
    let (taken, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut l.batches).into_iter().partition(|b| wanted(b.0));
    l.batches = kept;
    let mut out = Level::default();
    let mut known: HashMap<u32, u32> = HashMap::new();
    for (material, range) in taken {
        let start = out.indices.len() as u32;
        for i in l.indices.get(range.start as usize..range.end as usize).unwrap_or_default() {
            let Some(v) = l.vertices.get(*i as usize) else { continue };
            let at = *known.entry(*i).or_insert_with(|| {
                out.vertices.push(*v);
                out.vertices.len() as u32 - 1
            });
            out.indices.push(at);
        }
        out.batches.push((material, start..out.indices.len() as u32));
    }
    out
}

/// `label` gives the name for the checksum of a label.
pub fn load(files: &Files, area: &Area, label: &dyn Fn(u64) -> Option<String>, model: &(dyn Fn(&str) -> Result<Model> + Sync)) -> Result<World> {
    let mut spots: BTreeMap<String, Vec<Mat4>> = BTreeMap::new();
    for p in area.models.iter().filter(|p| p.ends_with(".gfbmdl")) {
        spots.insert(p.clone(), vec![Mat4::IDENTITY]);
    }
    let mut paths: BTreeMap<String, Option<String>> = BTreeMap::new();
    for p in area.models.iter().filter(|p| p.ends_with(".gfbmdli")) {
        for (name, at) in plants(&files.read(p).unwrap_or_default()) {
            let path = paths.entry(name).or_insert_with_key(|n| plant_path(files, n));
            if let Some(p) = path {
                spots.entry(p.clone()).or_default().push(to_meters(at));
            }
        }
    }
    for (path, at) in objects(files, &area.name) {
        if is_wanted(&path) && files.contains(&path) {
            spots.entry(path).or_default().push(to_meters(at));
        }
    }
    let spots: Vec<(String, Vec<Mat4>)> = spots.into_iter().collect();
    let models: Vec<Option<Model>> = spots.par_iter().map(|(p, _)| {
        // The reach of lights is a model as well.
        if files.read(p).is_ok_and(|d| gfbmdl::is_helper(&d)) {
            return None;
        }
        let mut m = model(p).map_err(|e| eprintln!("{p}: {e:#}")).ok()?;
        m.textures = std::mem::take(&mut m.textures).into_iter().map(smaller).collect();
        Some(m)
    }).collect();
    let mut b = Builder::default();
    b.tinted = true;
    for ((name, spots), model) in spots.into_iter().zip(models) {
        let Some(model) = model else { continue };
        let ground = name.ends_with("_00.gfbmdl") && name.starts_with(MODELS);
        b.prop(vec![model], spots, if ground { Layer::Ground } else { Layer::Objects });
    }
    let mut world = b.finish();
    for p in &mut world.props {
        (p.middle, p.radius) = (p.middle * METER, p.radius * METER);
        p.levels.iter_mut().flat_map(|l| &mut l.vertices).for_each(|v| v.pos = v.pos.map(|x| x * METER));
    }
    let water: Vec<Prop> = world.props.iter_mut().filter_map(|p| {
        let is_water = |m: usize| world.materials.get(m).is_some_and(|m| m.alpha == Alpha::Blend && m.color == WATER);
        let levels: Vec<Level> = p.levels.iter_mut().map(|l| split(l, &is_water)).collect();
        levels.iter().any(|l| !l.indices.is_empty()).then(|| Prop { name: format!("{}_water", p.name), layer: p.layer, levels, spots: p.spots.clone(), middle: p.middle, radius: p.radius })
    }).collect();
    // The painted sky lies around the Indigo Plateau like a bowl and hides the view from above.
    if Layout::of(files).objects == KANTO.objects {
        let sky: Vec<bool> = world.materials.iter().map(|m| m.texture.and_then(|t| world.textures.get(t)).is_some_and(|t| t.name.starts_with("skydome"))).collect();
        for p in world.props.iter_mut().filter(|p| p.levels.iter().any(|l| l.batches.iter().any(|b| sky.get(b.0) == Some(&true)))) {
            p.levels.iter_mut().for_each(|l| _ = split(l, &|m| sky.get(m) == Some(&true)));
            let corners = p.levels.iter().flat_map(|l| l.batches.iter().flat_map(|b| &l.indices[b.1.start as usize..b.1.end as usize]).map(|i| Vec3::from(l.vertices[*i as usize].pos)));
            if let Some((lo, hi)) = corners.map(|c| (c, c)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) {
                (p.middle, p.radius) = ((lo + hi) * 0.5, (hi - lo).length() * 0.5);
            }
        }
    }
    // Transparent layers of the ground must not cover the water above them.
    world.props.extend(water);
    if world.objects == 0 {
        bail!("Zu diesem Gebiet gibt es keine Modelle.");
    }
    world.map = area.map();
    for z in &area.zones {
        let Some((lo, hi)) = extent(&z.points) else { continue };
        if let Some(name) = label(z.label) {
            world.places.push(Place { name, position: (lo + hi) * 0.5, radius: ((hi - lo).length() * 0.5).max(10.0) });
        }
    }
    // Scenery reaches far beyond the part one can walk in.
    if !area.is_room() {
        let margin = Vec3::new(20.0, 0.0, 20.0);
        world.focus = extent(&area.zones.iter().flat_map(|z| z.points.iter().copied()).collect::<Vec<_>>()).map(|(lo, hi)| (lo - margin, hi + margin));
    }
    if area.is_room() {
        world.materials.iter_mut().for_each(|m| m.cull = Cull::Back);
    }
    Ok(world)
}

/// Files with parts are a store for others and stand at no place of their own,
/// and a "reduction" is a picture of a town with sky for the view from afar.
fn is_wanted(path: &str) -> bool {
    !path.contains("_parts") && !path.contains("_reduction")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_pictures_are_halved() {
        let t = Texture { name: String::new(), width: 2 * PICTURE, height: 2, rgba: (0..2 * PICTURE * 2).flat_map(|i| [(i % 2 * 200) as u8, 0, 0, 255]).collect(), format: String::new() };
        let s = smaller(t);
        assert_eq!((s.width, s.height, &s.rgba[..4]), (PICTURE, 1, &[100u8, 0, 0, 255][..]));
    }

    #[test]
    fn rooms_are_told_by_their_names() {
        let area = |n: &str| Area { name: n.into(), models: Vec::new(), shapes: Vec::new(), zones: Vec::new() };
        assert!(area("a_t0101_i0101").is_room() && !area("a_0101").is_room() && !area("a_btl01_d0101").is_room());
    }

    #[test]
    fn things_parked_far_away_do_not_count() {
        let mut points: Vec<Vec3> = (0..24).map(|i| Vec3::splat(i as f32)).collect();
        points.push(Vec3::splat(9000.0));
        assert_eq!(extent(&points), Some((Vec3::splat(2.0), Vec3::splat(22.0))));
        assert_eq!((extent(&[Vec3::ONE]), extent(&[])), (Some((Vec3::ONE, Vec3::ONE)), None));
    }

    #[test]
    fn points_may_have_an_empty_number_behind_them() {
        use super::super::build::{Field::*, file};
        let read = |p: Vec<f32>| {
            let d = file(vec![Tables(vec![vec![Text("a")]]), None, Tables(vec![vec![Tables(vec![vec![Int(0), Shorts(vec![0, 1, 2])]]), None, List(p)]])]);
            shapes(&d)[0].triangles.clone()
        };
        let t = [Vec3::X, Vec3::Y, Vec3::Z];
        assert_eq!(read(t.iter().flat_map(|p| (*p * 100.0).to_array()).collect()), [t]);
        assert_eq!(read(t.iter().flat_map(|p| (*p * 100.0).extend(f32::NAN).to_array()).collect()), [t]);
    }

    #[test]
    fn a_shape_is_split_by_material() {
        let v = |x: f32| crate::scene::Vertex { pos: [x, 0.0, 0.0], ..bytemuck::Zeroable::zeroed() };
        let mut l = Level { vertices: (0..6).map(|i| v(i as f32)).collect(), indices: vec![0, 1, 2, 3, 4, 5], batches: vec![(7, 0..3), (8, 3..6)] };
        let water = split(&mut l, &|m| m == 8);
        assert_eq!((l.batches.len(), water.batches, water.indices), (1, vec![(8, 0..3)], vec![0, 1, 2]));
        assert_eq!(water.vertices[0].pos[0], 3.0);
    }

    #[test]
    fn tall_walls_end_above_the_ground() {
        let wall = [Vec3::new(0.0, -50.0, 0.0), Vec3::new(1.0, 50.0, 0.0), Vec3::new(1.0, -50.0, 0.0)];
        let floor = [Vec3::new(1.0, 4.0, 0.0), Vec3::new(90.0, 30.0, 0.0)];
        assert_eq!(cut(wall, &floor).map(|p| p.y), [4.0, 6.5, 4.0]);
        assert_eq!((cut(wall, &[]), cut(wall.map(|p| p / 10.0), &floor)), (wall, wall.map(|p| p / 10.0)));
    }

    #[test]
    fn shapes_have_a_material() {
        use super::super::build::{Field::*, file};
        // Points as numbers in a list of tables is all the writer knows, so they are left out here.
        let d = file(vec![Tables(vec![vec![Text("col_tsuchi")]]), None, Tables(vec![vec![Tables(vec![vec![Int(0), Shorts(vec![0, 1, 2])]])]])]);
        let s = shapes(&d);
        assert_eq!((s.len(), s[0].material.as_str(), s[0].triangles.len()), (1, "col_tsuchi", 0));
        assert!((0..d.len()).all(|n| shapes(&d[..n]).len() < 2));
    }
}
