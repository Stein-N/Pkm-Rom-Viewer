//! The open worlds of Pokémon Scarlet and Violet.
//!
//! The ground consists of square terrain tiles with a height map. Everything
//! else is placed by scene files, split by place and by viewing distance.

use super::files::Files;
use super::flat::{self, Table};
use super::trpfs::Trpfs;
use super::{bntx, havok, model};
use crate::bytes::Bytes;
use crate::scene::Cull;
use crate::world::{Builder, Collision, Layer, Piece, Place, Terrain, Tile, World};
use anyhow::{Context, Result, bail};
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

const FIELD: &str = "world/scene/parts/field/";
/// Shares a pack with nearly all scenes of the open world
const SAMPLE: &str = "world/scene/parts/field/unity_output/ter_06_04_streaming_l_/ter_06_04_streaming_l_0.trscn";

/// An area with its own terrain.
pub struct Region {
    pub name: &'static str,
    /// Directory of its scenes
    scenes: &'static str,
    /// First number of its terrain tiles
    tiles: std::ops::Range<u32>,
    layers: &'static str,
    /// Models without a scene in that directory, placed at the origin
    extra: &'static [&'static str],
    /// Shape of an area that only exists here
    area: &'static [u8],
}

pub const REGIONS: [Region; 3] = [
    Region { name: "Paldea", scenes: "unity_output/", tiles: 0..10, layers: "terrain_splat_tex", extra: &["objects_un_water01", "objects_un_sea01"], area: b"/world_area_01_col" },
    Region { name: "Kitakami", scenes: "unity_output_1/", tiles: 10..14, layers: "terrain_splat_tex_1", extra: &[], area: b"/sub_area_su01center_col" },
    Region { name: "Blaubeer-Terrarium", scenes: "unity_output_2/", tiles: 20..24, layers: "terrain_splat_tex_2", extra: &[], area: b"/subarea_su0201_01_col" },
];

fn terrain_path(x: u32, y: u32) -> String {
    format!("field_graphic/terrain/terrain_{x:02}_{y:02}/ter_{x:02}_{y:02}")
}

impl Region {
    pub fn exists(&self, fs: &Trpfs) -> bool {
        self.tile_names().any(|(x, y)| fs.contains(&format!("{}.trtrr", terrain_path(x, y))))
    }

    fn tile_names(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.tiles.clone().flat_map(|x| (0..10).map(move |y| (x, y)))
    }

    pub fn load(&self, fs: &Trpfs) -> Result<World> {
        let names: Vec<(u32, u32)> =
            self.tile_names().filter(|(x, y)| fs.contains(&format!("{}.trtrr", terrain_path(*x, *y)))).collect();
        let found: Vec<(Tile, Vec<Placement>)> =
            names.par_iter().map(|&(x, y)| tile(fs, &terrain_path(x, y))).collect::<Result<_>>()?;
        let (tiles, trees): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        let layers = fs.read(&format!("field_graphic/{}/global_color_layer_array/global_color_layer_array.bntx", self.layers))?;

        // Combined models of whole areas only serve the game's far view.
        let list: Vec<String> =
            scenes(fs)?.into_iter().filter(|s| s.starts_with(self.scenes) && !s.contains("clod")).collect();
        let placed: Vec<Vec<Placement>> =
            list.par_iter().map(|s| placements(fs, &path_of(s)).unwrap_or_default()).collect();
        let mut spots: BTreeMap<String, Vec<Mat4>> = BTreeMap::new();
        for name in self.extra {
            spots.insert(format!("field_graphic/terrain_model/{name}/{name}.trmdl"), vec![Mat4::IDENTITY]);
        }
        for p in trees.into_iter().chain(placed).flatten().filter(|p| wanted(&p.model)) {
            spots.entry(p.model).or_default().push(p.at);
        }
        let spots: Vec<(String, Vec<Mat4>)> = spots.into_iter().collect();
        let models: Vec<_> = spots
            .par_iter()
            .map(|(m, _)| model::load_levels(fs, m).map_err(|e| eprintln!("{m}: {e:#}")).unwrap_or_default())
            .collect();
        let mut b = Builder::default();
        for ((name, spots), levels) in spots.into_iter().zip(models) {
            let ground = name.contains("/ground_");
            b.prop(levels, spots, if ground { Layer::Ground } else { Layer::Objects });
        }
        let mut world = b.finish();
        world.terrain = Terrain { size: TILE, height: 1000.0, tiles, layers: bntx::load_layers(&layers)?, repeat: vec![5.0; 256] };
        world.places = self.places(fs, &world.terrain).unwrap_or_default();
        Ok(world)
    }

    /// Paths of all scenes of the region
    pub fn scenes(&self, fs: &Trpfs) -> Result<Vec<String>> {
        Ok(scenes(fs)?.into_iter().filter(|s| s.starts_with(self.scenes) && !s.contains("clod")).map(|s| path_of(&s)).collect())
    }

    /// Only the ground, for pictures from above
    pub fn ground(&self, fs: &Trpfs) -> Result<Terrain> {
        let names: Vec<(u32, u32)> = self.tile_names().filter(|(x, y)| fs.contains(&format!("{}.trtrr", terrain_path(*x, *y)))).collect();
        let tiles = names.par_iter().map(|&(x, y)| Ok(tile(fs, &terrain_path(x, y))?.0)).collect::<Result<Vec<_>>>()?;
        let layers = fs.read(&format!("field_graphic/{}/global_color_layer_array/global_color_layer_array.bntx", self.layers))?;
        Ok(Terrain { size: TILE, height: 1000.0, tiles, layers: bntx::load_layers(&layers)?, repeat: vec![5.0; 256] })
    }

    /// Corners of the ground: smallest and largest x and z
    pub fn extent(&self, fs: &Trpfs) -> Option<([f32; 2], [f32; 2])> {
        let corner = |(x, y): (u32, u32)| {
            // The height map next to it takes long to unpack.
            let field = fs.read_alone(&format!("{}.trhf", terrain_path(x, y))).ok()?;
            let p = flat::root(&field).ok()?.table(0)?;
            Some([p.f32(0, 0.0), p.f32(2, 0.0)])
        };
        let all: Vec<[f32; 2]> = self.tile_names().filter(|(x, y)| fs.contains(&format!("{}.trtrr", terrain_path(*x, *y)))).filter_map(corner).collect();
        let first = *all.first()?;
        let (lo, hi) = all.iter().fold((first, first), |(a, b), p| ([a[0].min(p[0]), a[1].min(p[1])], [b[0].max(p[0]), b[1].max(p[1])]));
        Some((lo, hi.map(|v| v + TILE)))
    }

    /// Named areas. A name may cover several shapes; the largest one counts.
    fn places(&self, fs: &Trpfs, terrain: &Terrain) -> Result<Vec<Place>> {
        let names = super::source::messages(fs, "place_name")?;
        let pack = fs.unpack(fs.pack_of(SAMPLE).context("no open world")?)?;
        let holds = |d: &[u8]| d.windows(self.area.len()).any(|w| w == self.area);
        let scene = pack.par_iter().map(|(_, d)| d).find_any(|d| {
            flat::root(d).is_ok_and(|r| r.str(0) == Some("resident_area_collision")) && holds(d)
        });
        let mut found: BTreeMap<String, Place> = BTreeMap::new();
        for object in flat::root(scene.context("no areas")?)?.vec(4).tables() {
            let Some((name, (lo, hi))) = area(fs, &object) else { continue };
            // The seas wrap around the land, so their middle is not in the water.
            if ["a_w24", "a_w25", "a_w26", "a_w27"].contains(&&*name) {
                continue;
            }
            let Some(name) = label_keys(&name).iter().find_map(|k| names.get(k)) else { continue };
            let (middle, size) = ((lo + hi) * 0.5, hi - lo);
            let Some(height) = terrain.at(middle.x, middle.z) else { continue };
            let place = Place {
                name: name.clone(),
                position: middle.with_y(height),
                radius: size.x.max(size.z) * 0.5,
            };
            if found.get(name).is_none_or(|p| p.radius < place.radius) {
                found.insert(name.clone(), place);
            }
        }
        let mut places: Vec<Place> = found.into_values().collect();
        Place::sort(&mut places);
        Ok(places)
    }
}

/// Labels under which the name of an area may be stored.
fn label_keys(area: &str) -> [String; 4] {
    [
        format!("PLACENAME_{area}_01"),
        format!("PLACENAME_{}_01", area.replacen("a_su01", "a_su1", 1)),
        format!("PLACENAME_{}_01", area.replacen("a_", "subarea_", 1)),
        format!("PLACENAME_dungeon_{area}_01"),
    ]
}

/// Internal name of an area and the box around its shape.
fn area(fs: &Trpfs, object: &Table) -> Option<(String, (Vec3, Vec3))> {
    let (_, data) = content(object)?;
    let shape = object.vec(2).tables().find_map(|c| match content(&c)? {
        ("trinity_CollisionComponent", d) => Some(d.table(1)?.table(1)?.str(0)?.to_owned()),
        _ => None,
    })?;
    Some((data.str(0)?.to_owned(), shape_box(&fs.read(&shape).ok()?)?))
}

/// The box around a collision shape: the first pair of opposite corners.
fn shape_box(d: &[u8]) -> Option<(Vec3, Vec3)> {
    let corner = |at: usize| -> Option<(Vec3, u32)> {
        let v = |i: usize| d.f32_at(at + 4 * i).ok();
        Some((Vec3::new(v(0)?, v(1)?, v(2)?), d.u32_at(at + 12).ok()?))
    };
    (0x80..d.len().saturating_sub(32)).step_by(16).find_map(|at| {
        let ((lo, a), (hi, b)) = (corner(at)?, corner(at + 16)?);
        let size = hi - lo;
        // Large areas are flat outlines.
        let real = lo != Vec3::ZERO && size.x > 1.0 && size.z > 1.0 && size.y >= 0.0 && size.max_element() < 1e5;
        (a == 0 && b == 0 && real).then_some((lo, hi))
    })
}

/// Endings of the scenes that make up a room
pub const PARTS: [&str; 18] = [
    "", "_event", "_npc", "_obj", "_bg", "_bg_event", "_camera", "_area_col", "_sound", "_effect", "_item", "_speaker", "_hole", "_scenario", "_env",
    "_light", "_scenario_common", "_npc_scenario",
];

/// "a_t01_i01_npc" -> "a_t01_i01"
pub fn room(name: &str) -> &str {
    let name = name.trim_end_matches("_daytime").trim_end_matches("_nighttime").trim_end_matches("_studytime");
    let end = PARTS.iter().filter(|p| !p.is_empty()).filter_map(|p| name.strip_suffix(p)).min_by_key(|n| n.len());
    end.unwrap_or(name)
}

/// Folder and name of the scene that a pack of a room is named after:
/// "arc/worldscenepartsfieldrooma_t01a_t01_i01_a_t01_i01_0.trscn.trpak"
pub fn room_scene(pack: &str) -> Option<(String, &str)> {
    let stem = pack.strip_prefix("arc/worldscenepartsfieldroom")?.split("_0.tr").next()?;
    // The name comes twice, the first time with a line behind it.
    let len = (1..stem.len()).rev().find(|n| stem.len() > 2 * n && stem.is_char_boundary(stem.len() - n) && {
        let (front, name) = stem.split_at(stem.len() - n);
        front.strip_suffix('_').is_some_and(|f| f.ends_with(name))
    })?;
    let folder = &stem[..stem.len() - 2 * len - 1];
    let folder = if folder.is_empty() { String::new() } else { format!("{folder}/") };
    Some((format!("world/scene/parts/field/room/{folder}"), &stem[stem.len() - len..]))
}

/// Rooms with models: name and paths of their scenes
pub fn rooms(fs: &Trpfs) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for (folder, scene) in fs.packs.iter().filter_map(|p| room_scene(&p.name)) {
        let name = room(scene);
        // The parts lie next to the room or in a folder with its name.
        let path = |part: &&str| {
            let file = format!("{name}{part}_/{name}{part}_0.trscn");
            [format!("{folder}{file}"), format!("{folder}{name}/{file}")].into_iter().find(|p| fs.contains(p))
        };
        let scenes: Vec<String> = PARTS.iter().filter_map(path).collect();
        // What a room looks like is in the scene with its objects.
        if scenes.iter().any(|s| s.contains(&format!("/{name}_obj_/")) || s.contains(&format!("/{name}_/"))) {
            out.entry(name.to_owned()).or_insert(scenes);
        }
    }
    out
}

/// Puts a room together from its scenes.
pub fn load_room(fs: &Trpfs, scenes: &[String]) -> Result<World> {
    let mut spots: BTreeMap<String, Vec<Mat4>> = BTreeMap::new();
    let scenes: BTreeSet<String> = scenes.iter().flat_map(|s| [s.clone()].into_iter().chain(included(fs, s))).collect();
    for p in scenes.iter().flat_map(|s| placements(fs, s).unwrap_or_default()).filter(|p| wanted(&p.model)) {
        spots.entry(p.model).or_default().push(p.at);
    }
    let found: Vec<(String, Vec<Mat4>)> = spots.into_iter().collect();
    let models: Vec<_> = found.par_iter().map(|(m, _)| model::load(fs, m, None).map_err(|e| eprintln!("{m}: {e:#}")).ok()).collect();
    let mut pieces = Vec::new();
    for ((_, spots), model) in found.into_iter().zip(models) {
        let Some(model) = model else { continue };
        pieces.extend(spots.into_iter().map(|at| Piece { backdrop: Vec::new(), model: model.clone(), motions: Vec::new(), transform: at, layer: Layer::Objects }));
    }
    if pieces.is_empty() {
        bail!("Zu diesem Raum gibt es keine Modelle.");
    }
    let mut b = Builder::default();
    b.cell(pieces);
    let mut world = b.finish();
    for m in &mut world.materials {
        // Black covers around the room, and shadows along their edges
        let texture = m.texture.and_then(|t| world.textures.get(t));
        m.hidden |= texture.is_some_and(|t| t.name.contains("_outside") || t.name.starts_with("texture_edge") || is_black(t)) || m.color[..3] == [0.0; 3];
        // One looks in from outside through walls and ceiling.
        m.cull = Cull::Back;
    }
    for c in &mut world.cells {
        c.batches.retain(|b| !world.materials[b.material].hidden);
    }
    Ok(world)
}

/// Shape files with their place in the scenes
pub fn shapes(fs: &Trpfs, scene: &str) -> Vec<(String, Mat4)> {
    let Ok(data) = fs.read(scene) else { return Vec::new() };
    let mut out = Vec::new();
    super::scene::walk(super::scene::entries(&data), Mat4::IDENTITY, &mut Vec::new(), &mut |e, at, _| {
        let parts = e.children().filter(|c| c.kind == "trinity_CollisionComponent");
        out.extend(parts.filter_map(|c| c.data.table(1)?.table(1)?.str(0)).filter(|p| p.ends_with(".trcol")).map(|p| (p.to_owned(), at)));
    });
    out
}

/// Collision of several scenes. Outlines of areas, which lie far below
/// everything, are none.
pub fn collision(fs: &Trpfs, scenes: &[String]) -> Collision {
    let mut spots: BTreeMap<String, Vec<Mat4>> = BTreeMap::new();
    let found: Vec<Vec<(String, Mat4)>> = scenes.par_iter().filter(|s| !s.contains("area_col")).map(|s| shapes(fs, s)).collect();
    found.into_iter().flatten().for_each(|(p, at)| spots.entry(p).or_default().push(at));
    let spots: Vec<_> = spots.into_iter().collect();
    let meshes: Vec<_> = spots.par_iter().map(|(p, _)| fs.read(p).and_then(|d| havok::mesh(&d)).unwrap_or_default()).collect();
    let mut out = Collision::default();
    for ((_, spots), mesh) in spots.iter().zip(&meshes) {
        for at in spots {
            let points: Vec<Vec3> = mesh.vertices.iter().map(|v| at.transform_point3(*v)).collect();
            mesh.triangles.iter().for_each(|t| out.add(t.map(|i| points[i as usize])));
        }
    }
    out
}

/// Whether a texture has no color but black
fn is_black(t: &crate::scene::Texture) -> bool {
    t.rgba.as_chunks::<4>().0.iter().all(|p| p[..3].iter().all(|c| *c < 8))
}

/// Paths of the scenes that a scene includes, as far as they exist
pub fn included(fs: &Trpfs, scene: &str) -> Vec<String> {
    fn walk<'a>(t: &Table<'a>, out: &mut Vec<&'a str>) {
        if t.str(0) == Some("SubScene") {
            out.extend(flat::root(t.vec(1).bytes()).ok().and_then(|d| d.str(0)));
        }
        t.vec(2).tables().for_each(|c| walk(&c, out));
    }
    let Ok(data) = fs.read(scene) else { return Vec::new() };
    let mut found = Vec::new();
    if let Ok(r) = flat::root(&data) {
        r.vec(4).tables().for_each(|t| walk(&t, &mut found));
    }
    let path = |p: &str| Some(format!("{}_0.trscn", model::join(model::dir_of(scene), p).strip_suffix(".trscn")?)).filter(|p| fs.contains(p));
    found.into_iter().filter_map(path).collect()
}

/// Edge length of a terrain tile in meters
const TILE: f32 = 500.0;

/// Leaves out helpers that are not part of the scenery, moving lights and a
/// copy of the sea that belongs to the inner city.
pub fn wanted(model: &str) -> bool {
    !["skybox", "fade_outside", "collision", "searchlight", "laserbeam", "bridgelight", "c01water01"].iter().any(|w| model.contains(w))
}

/// Plants that a tile of the ground lists
pub fn plants(fs: &dyn Files, dir: &str, t: &Table) -> Vec<Placement> {
    let mut out = Vec::new();
    for kind in t.vec(4).tables() {
        let Some(m) = kind.str(0) else { continue };
        for file in kind.vec(1).strs() {
            let at = matrices(fs, &format!("{dir}{file}")).unwrap_or_default();
            out.extend(at.into_iter().map(|at| Placement { model: model::join(dir, m), at }));
        }
    }
    out
}

/// Ground of a tile and the trees that belong to it.
fn tile(fs: &Trpfs, path: &str) -> Result<(Tile, Vec<Placement>)> {
    let data = fs.read(&format!("{path}.trtrr"))?;
    let t = flat::root(&data)?;
    let field = fs.read(&format!("{path}.trhf"))?;
    let [x, z] = flat::root(&field)?.table(0).map_or([0.0; 2], |p| [p.f32(0, 0.0), p.f32(2, 0.0)]);
    let height = bntx::raw(&*fs.read(&format!("{path}_heightmap.bntx"))?)?;
    let blend = bntx::raw(&*fs.read(&format!("{path}_splat_alpha.bntx"))?)?;
    if height.width != height.height || height.data.len() < (height.width * height.height * 2) as usize {
        bail!("{path}: height map");
    }
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    let trees = plants(fs, dir, &t);
    let tile = Tile {
        corner: Vec2::new(x, z),
        samples: height.width,
        heights: height.data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect(),
        blend_size: blend.width,
        blend: blend.data,
    };
    Ok((tile, trees))
}

/// A model and where it stands.
#[derive(Clone, Debug)]
pub struct Placement {
    pub model: String,
    pub at: Mat4,
}

/// Scenes of the open world as "unity_output/ter_06_04_streaming_l".
pub fn scenes(fs: &Trpfs) -> Result<BTreeSet<String>> {
    let pack = fs.unpack(fs.pack_of(SAMPLE).context("no open world")?)?;
    // Parent scenes name their parts: "../unity_output/<name>_/<name>.trscn".
    let found: Vec<BTreeSet<String>> = pack.par_iter().map(|(_, d)| names(d)).collect();
    Ok(found.into_iter().flatten().filter(|n| fs.contains(&path_of(n))).collect())
}

fn names(d: &[u8]) -> BTreeSet<String> {
    const KEY: &[u8] = b"unity_output";
    let mut out = BTreeSet::new();
    let mut at = 0;
    while let Some(i) = d[at..].iter().position(|b| *b == KEY[0]) {
        at += i;
        if d[at..].starts_with(KEY) {
            let end = d[at..].iter().position(|b| !(b.is_ascii_alphanumeric() || b"_/.".contains(b))).unwrap_or(0);
            let text = std::str::from_utf8(&d[at..at + end]).unwrap_or_default();
            let mut parts = text.split('/');
            if let (Some(dir), Some(name), Some(file), None) = (parts.next(), parts.next(), parts.next(), parts.next())
                && file.strip_suffix(".trscn").is_some_and(|f| name.strip_suffix('_') == Some(f))
            {
                out.insert(format!("{dir}/{}", name.trim_end_matches('_')));
            }
            at += KEY.len();
        } else {
            at += 1;
        }
    }
    out
}

pub fn path_of(scene: &str) -> String {
    let name = scene.rsplit('/').next().unwrap_or(scene);
    format!("{FIELD}{scene}_/{name}_0.trscn")
}

/// All models of a scene with their positions.
pub fn placements(fs: &Trpfs, path: &str) -> Result<Vec<Placement>> {
    let data = fs.read(path)?;
    let mut out = Vec::new();
    for object in flat::root(&data)?.vec(4).tables() {
        walk(fs, &object, Mat4::IDENTITY, &mut out);
    }
    Ok(out)
}

/// Type and data of an entry. Copies of a template keep both one level deeper.
fn content<'a>(t: &Table<'a>) -> Option<(&'a str, Table<'a>)> {
    let (kind, data) = (t.str(0)?, flat::root(t.vec(1).bytes()).ok()?);
    if kind == "trinity_ObjectTemplate" {
        return Some((data.str(4)?, flat::root(data.vec(5).bytes()).ok()?));
    }
    Some((kind, data))
}

/// Entries hold a type name, their data as a nested buffer and children.
fn walk(fs: &Trpfs, t: &Table, parent: Mat4, out: &mut Vec<Placement>) {
    let mut here = parent;
    if let Some(("trinity_SceneObject", d)) = content(t)
        && let Some(s) = d.table(1)
    {
        // Without the mark the place is final and no offset from the parent.
        here = if d.u8(3, 0) != 0 { parent * transform(&s) } else { transform(&s) };
    }
    // An object may consist of several models.
    let mut models = Vec::new();
    let mut instances = None;
    for c in t.vec(2).tables() {
        match content(&c) {
            Some(("trinity_ModelComponent", d)) => models.extend(d.str(0).map(str::to_owned)),
            Some(("trinity_ModelInstancerComponent", d)) => {
                instances = d.str(0).and_then(|p| matrices(fs, p).ok());
            }
            _ => walk(fs, &c, here, out),
        }
    }
    // Lists hold final positions; the object itself is only their middle.
    let spots = instances.unwrap_or_else(|| vec![here]);
    for model in models {
        out.extend(spots.iter().map(|at| Placement { model: model.clone(), at: *at }));
    }
}

/// Scale, turns around the three axes in radians, and position
fn transform(t: &Table) -> Mat4 {
    placed(t.floats(0).unwrap_or([1.0; 3]), t.floats(1).unwrap_or_default(), t.floats(2).unwrap_or_default())
}

/// The scenes come from Unity, which turns around z first, then x, then y.
fn placed(scale: [f32; 3], [x, y, z]: [f32; 3], at: [f32; 3]) -> Mat4 {
    Mat4::from_scale_rotation_translation(scale.into(), Quat::from_euler(EulerRot::YXZ, y, x, z), at.into())
}

/// A list of instances: 4 × 4 matrices.
pub fn matrices(fs: &dyn Files, path: &str) -> Result<Vec<Mat4>> {
    let data = fs.read(path)?;
    let list = flat::root(&data)?.table(4).context("instances")?.vec(0);
    let floats: Vec<f32> = (0..list.len / 4).map(|i| list.f32(i)).collect();
    Ok(floats.as_chunks::<16>().0.iter().map(Mat4::from_cols_array).collect())
}

/// Summary for the probe tool.
pub fn survey(fs: &Trpfs) -> Result<String> {
    use std::fmt::Write;
    let list: Vec<String> = scenes(fs)?.into_iter().collect();
    let mut out = format!("{} scenes\n", list.len());
    let all: Vec<(String, Vec<Placement>)> =
        list.into_par_iter().map(|s| (s.clone(), placements(fs, &path_of(&s)).unwrap_or_default())).collect();
    let mut groups: HashMap<String, (usize, HashMap<String, usize>)> = HashMap::new();
    for (scene, list) in &all {
        let kind: String = scene.chars().filter(|c| !c.is_ascii_digit()).collect();
        let g = groups.entry(kind).or_default();
        g.0 += 1;
        for p in list {
            *g.1.entry(p.model.rsplit('/').next().unwrap_or_default().to_owned()).or_default() += 1;
        }
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.1.1.values().sum::<usize>()));
    for (kind, (n, models)) in groups.iter().take(60) {
        let mut top: Vec<_> = models.iter().collect();
        top.sort_by_key(|m| std::cmp::Reverse(*m.1));
        let total: usize = models.values().sum();
        let _ = writeln!(out, "{kind}: {n} scenes, {} models, {total} placed {:?}", models.len(), &top[..top.len().min(5)]);
    }
    let sample = all.iter().find(|a| a.0.ends_with("ter_04_06_streaming_s"));
    for p in sample.into_iter().flat_map(|a| a.1.iter().step_by(40)) {
        let _ = writeln!(out, "  {} {:?}", p.model.rsplit('/').next().unwrap_or_default(), p.at.transform_point3(Vec3::ZERO));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_box_of_a_shape() {
        let mut d = vec![0u8; 0x80];
        // Flags and denormal numbers in front are no box.
        d.extend([1u32, 2, 3, 0, 4, 5, 6, 0].iter().flat_map(|v| v.to_le_bytes()));
        d.extend([-5.0f32, 1.0, 20.0, 0.0, 30.0, 9.0, 40.0, 0.0].iter().flat_map(|v| v.to_le_bytes()));
        d.extend([0; 32]);
        assert_eq!(shape_box(&d), Some((Vec3::new(-5.0, 1.0, 20.0), Vec3::new(30.0, 9.0, 40.0))));
        assert_eq!(shape_box(&d[..0x90]), None);
    }

    #[test]
    fn turns_are_angles() {
        use std::f32::consts::PI;
        // The mountains around Kitakami surround the origin after half a turn.
        let half = placed([1.0; 3], [0.0, -PI, 0.0], [0.0; 3]).transform_point3(Vec3::new(-1000.0, 5.0, 1000.0));
        assert!(half.distance(Vec3::new(1000.0, 5.0, -1000.0)) < 0.01, "{half}");
        // Around z, then x: east goes up, then north
        let two = placed([2.0; 3], [-PI / 2.0, 0.0, PI / 2.0], [1.0, 0.0, 0.0]).transform_point3(Vec3::X);
        assert!(two.distance(Vec3::new(1.0, 0.0, -2.0)) < 1e-5, "{two}");
    }

    #[test]
    fn packs_tell_the_folder_of_a_room() {
        let folder = |p: &str| room_scene(&format!("arc/worldscenepartsfieldroom{p}.trscn.trpak")).map(|r| (r.0, r.1.to_owned()));
        let found = |d: &str, n: &str| Some((format!("world/scene/parts/field/room/{d}/"), n.to_owned()));
        assert_eq!(folder("a_t01_i01a_t01_i01_npc_a_t01_i01_npc_0"), found("a_t01_i01", "a_t01_i01_npc"));
        assert_eq!(folder("a_sch_2_clubrooma_sch_2_clubroom01_a_sch_2_clubroom01_0"), found("a_sch_2_clubroom", "a_sch_2_clubroom01"));
        assert_eq!(folder("a_t01_i01_a_t01_i01_0").map(|f| f.0).as_deref(), Some("world/scene/parts/field/room/"));
        assert_eq!((folder("x"), room_scene("arc/other")), (None, None));
        assert_eq!(["a_t01_i01_npc", "a_sch_2_clubroom07_bg", "a_t01_i02_bg_event", "a_sch_office01_npc_daytime", "a_w23_d11"].map(room), [
            "a_t01_i01", "a_sch_2_clubroom07", "a_t01_i02", "a_sch_office01", "a_w23_d11",
        ]);
    }

    #[test]
    fn collects_scene_names_once() {
        let text = b"\0../unity_output/a_/a.trscn\0x/unity_output_1/b_/b.trscn\0unity_output/a_/a.trscn\0unity_output/c/d.trscn\0";
        assert_eq!(names(text).into_iter().collect::<Vec<_>>(), ["unity_output/a", "unity_output_1/b"]);
    }
}
