//! Areas of Legends: Arceus: ground, trees and everything placed on it.

use super::data::hisui::{self, Area, Words};
use super::files::Files;
use super::tree::Tree;
use super::world::{self, Placement};
use super::{bntx, flat, havok, model};
use crate::scene::{Cull, Texture};
use crate::world::{Builder, Collision, Layer, Place, Terrain, Tile, World};
use anyhow::{Context, Result, bail};
use glam::{EulerRot, Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};

/// Model and collision of each kind of part
type Parts = HashMap<u64, (String, Option<String>)>;

fn parts(tree: &Tree) -> Parts {
    let d = hisui::table(tree, hisui::PARTS, "bin/field/model/bg_parts/gimmick/");
    let one = |t: flat::Table| Some((hisui::hash(&t, 0), (t.str(8)?.to_owned(), t.str(10).map(str::to_owned))));
    flat::root(&d).into_iter().flat_map(|r| r.vec(0).tables().filter_map(one).collect::<Vec<_>>()).collect()
}

/// Kinds of parts with their places, as they are without the conditions of the story
fn placed(tree: &Tree, area: &Area) -> Vec<(u64, Mat4)> {
    let words = Words::new();
    let data = area.file("bg_parts/bg_parts").map(|f| tree.data(f)).unwrap_or_default();
    let mut out = Vec::new();
    for t in hisui::rows(&data) {
        for p in t.vec(4).tables().filter(|p| words.condition(p).is_none()) {
            let v = |i: usize| p.table(i).map(|v| Vec3::from_array([0, 1, 2].map(|k| v.f32(k, 0.0))));
            let [x, y, z] = v(8).unwrap_or_default().to_array().map(f32::to_radians);
            let scale = v(9).filter(|s| *s != Vec3::ZERO).unwrap_or(Vec3::ONE);
            out.push((hisui::hash(&t, 2), Mat4::from_scale_rotation_translation(scale, Quat::from_euler(EulerRot::YXZ, y, x, z), v(7).unwrap_or_default())));
        }
    }
    out
}

/// Heights as whole numbers. The files have them as fractions of the highest.
fn heights(d: &[u8]) -> Result<(u32, Vec<u16>)> {
    let raw = bntx::raw(d)?;
    let samples = (raw.width * raw.height) as usize;
    if raw.width != raw.height || samples == 0 {
        bail!("height map");
    }
    let list = match raw.data.len() / samples {
        2 if raw.is_float => raw.data.as_chunks::<2>().0.iter().map(|b| (bntx::half(u16::from_le_bytes(*b)).clamp(0.0, 1.0) * 65535.0) as u16).collect(),
        2 => raw.data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect(),
        4 => raw.data.as_chunks::<4>().0.iter().map(|b| (f32::from_le_bytes(*b).clamp(0.0, 1.0) * 65535.0) as u16).collect(),
        n => bail!("{n} bytes for a height"),
    };
    Ok((raw.width, list))
}

/// The two strongest of all layers at each place
fn blend(maps: &[Texture]) -> Result<(u32, Vec<u8>)> {
    let first = maps.first().context("no layers")?;
    let mut out = Vec::with_capacity(first.rgba.len());
    for i in 0..(first.width * first.height) as usize {
        let mut shares: Vec<(u8, u8)> = maps.iter().enumerate().flat_map(|(m, t)| (0..4).map(move |c| (t.rgba.get(4 * i + c).copied().unwrap_or(0), (4 * m + c) as u8))).collect();
        shares.sort_by_key(|s| std::cmp::Reverse(s.0));
        let (a, b) = (shares[0], shares.get(1).copied().unwrap_or(shares[0]));
        let share = u32::from(b.0) * 255 / (u32::from(a.0) + u32::from(b.0)).max(1);
        out.extend([a.1, b.1, 0, share as u8]);
    }
    Ok((first.width, out))
}

/// Pictures of the layers in the size of the largest one
fn layers(tree: &Tree, dir: &str, material: &[u8]) -> Result<Vec<Texture>> {
    let m = flat::root(material)?.vec(1).table(0).context("material")?;
    let texture = |n: usize| {
        let name = format!("SplatColor{n}");
        let file = m.vec(2).tables().find(|t| t.str(0) == Some(&name)).and_then(|t| t.str(1).map(str::to_owned))?;
        bntx::load(&tree.read(&model::join(dir, &file)).ok()?).ok()?.into_iter().next()
    };
    let mut list: Vec<Texture> = (0..8).map_while(texture).collect();
    let size = list.iter().map(|t| t.width.max(t.height)).max().context("no layers")?;
    for t in &mut list {
        if (t.width, t.height) != (size, size) {
            let (w, h) = (t.width as usize, t.height as usize);
            let at = |x: usize, y: usize| 4 * ((y * h / size as usize) * w + x * w / size as usize);
            t.rgba = (0..(size * size) as usize).flat_map(|i| { let o = at(i % size as usize, i / size as usize); [t.rgba[o], t.rgba[o + 1], t.rgba[o + 2], t.rgba[o + 3]] }).collect();
            (t.width, t.height) = (size, size);
        }
    }
    Ok(list)
}

/// Ground with its trees
fn ground(tree: &Tree, area: &Area) -> Result<Option<(Terrain, Vec<Placement>)>> {
    let Some(table) = area.files.iter().find(|f| f.ends_with("_terrain_table.bin")) else { return Ok(None) };
    let data = tree.data(table);
    let path = flat::root(&data)?.vec(4).tables().find_map(|t| t.vec(0).strs().next().map(str::to_owned)).context("terrain")?;
    let info = tree.read(&format!("{path}.trtrr"))?;
    let t = flat::root(&info)?;
    let shape = t.table(1).context("size")?;
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    let (samples, heights) = heights(&tree.read(&format!("{path}_heightmap.bntx"))?)?;
    let alpha = tree.read(&format!("{path}_splat_alpha.bntx"))?;
    let (blend_size, blend) = blend(&bntx::load_layers(&alpha)?)?;
    let layers = layers(tree, dir, &tree.read(&format!("{path}.trmtr"))?)?;
    let tile = Tile { corner: glam::Vec2::ZERO, samples, heights, blend_size, blend };
    let trees = world::plants(tree, dir, &t);
    let repeat = vec![8.0; layers.len()];
    Ok(Some((Terrain { size: shape.f32(0, 1025.0), height: shape.f32(2, 100.0), tiles: vec![tile], layers, repeat }, trees)))
}

pub fn load(tree: &Tree, area: &Area) -> Result<World> {
    let kinds = parts(tree);
    let ground = ground(tree, area)?;
    let (terrain, trees) = ground.map_or((None, Vec::new()), |(t, p)| (Some(t), p));
    let mut spots: BTreeMap<String, Vec<Mat4>> = BTreeMap::new();
    for p in trees {
        spots.entry(p.model).or_default().push(p.at);
    }
    for (kind, at) in placed(tree, area) {
        // Walls only keep the player inside.
        if let Some((model, _)) = kinds.get(&kind).filter(|k| !k.0.contains("/wall_")) {
            spots.entry(model.clone()).or_default().push(at);
        }
    }
    let spots: Vec<(String, Vec<Mat4>)> = spots.into_iter().collect();
    let models: Vec<_> = spots.par_iter().map(|(m, _)| model::load_levels(tree, m).map_err(|e| eprintln!("{m}: {e:#}")).unwrap_or_default()).collect();
    let mut b = Builder::default();
    for ((name, spots), levels) in spots.into_iter().zip(models) {
        b.prop(levels, spots, if name.contains("/ground_") { Layer::Ground } else { Layer::Objects });
    }
    let mut world = b.finish();
    if let Some(t) = terrain {
        world.terrain = t;
    } else if world.objects == 0 {
        bail!("Zu diesem Gebiet gibt es keine Modelle.");
    } else {
        // One looks into rooms from outside, through walls and ceiling.
        world.materials.iter_mut().for_each(|m| m.cull = Cull::Back);
    }
    Ok(world)
}

/// Named places of an area
pub fn places(tree: &Tree, area: &Area, names: &HashMap<String, String>, terrain: &Terrain) -> Vec<Place> {
    let data = area.file("location/location").map(|f| tree.data(f)).unwrap_or_default();
    let mut found: BTreeMap<String, Place> = BTreeMap::new();
    for t in hisui::rows(&data) {
        let Some(name) = [8, 7].iter().find_map(|k| names.get(t.str(*k)?)).filter(|n| crate::cast::readable(n)) else { continue };
        for p in t.vec(2).tables().filter_map(|p| p.table(7)) {
            let (x, y, z) = (p.f32(0, 0.0), p.f32(1, 0.0), p.f32(2, 0.0));
            // The area as a whole has no place of its own.
            if (x, z) != (0.0, 0.0) {
                let position = Vec3::new(x, terrain.at(x, z).unwrap_or(y), z);
                found.entry(name.clone()).or_insert(Place { name: name.clone(), position, radius: 40.0 });
            }
        }
    }
    let mut out: Vec<Place> = found.into_values().collect();
    Place::sort(&mut out);
    out
}

pub fn collision(tree: &Tree, area: &Area) -> Collision {
    let kinds = parts(tree);
    let mut meshes: HashMap<String, havok::Mesh> = HashMap::new();
    let mut out = Collision::default();
    for (kind, at) in placed(tree, area) {
        let Some(path) = kinds.get(&kind).and_then(|k| k.1.clone()) else { continue };
        let mesh = meshes.entry(path).or_insert_with_key(|p| havok::mesh(&tree.data(p)).unwrap_or_default());
        let points: Vec<Vec3> = mesh.vertices.iter().map(|v| at.transform_point3(*v)).collect();
        mesh.triangles.iter().for_each(|t| out.add(t.map(|i| points[i as usize])));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_strongest_layers_are_kept() {
        let map = |rgba: Vec<u8>| Texture { name: String::new(), width: 1, height: 1, rgba, format: String::new() };
        let (size, b) = blend(&[map(vec![0, 60, 0, 0]), map(vec![180, 0, 10, 0])]).unwrap();
        assert_eq!((size, &b[..2], b[3]), (1, &[4u8, 1][..], 63));
        assert!(blend(&[]).is_err());
    }
}
