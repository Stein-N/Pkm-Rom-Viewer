//! Maps seen from straight above, drawn without a graphics card.
//!
//! The renderer has a perspective camera, which shifts everything that stands
//! high. Here every field covers the same number of pixels, so that people and
//! doors can be marked in the picture.

use crate::scene::{Alpha, Texture, Wrap};
use crate::world::{Layer, Terrain, World};
use rayon::prelude::*;

/// Part of a world to draw, in world units, and the pixels for each unit
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub corner: [f32; 2],
    pub size: [f32; 2],
    pub scale: f32,
    /// Leaves out what faces down, such as the ceiling of a room.
    pub open: bool,
}

struct Corner {
    x: f32,
    y: f32,
    height: f32,
    uv: [f32; 2],
    color: [f32; 4],
}

fn wrap(v: f32, size: u32, mode: Wrap) -> u32 {
    let n = size.max(1) as i64;
    let i = (v * n as f32).floor() as i64;
    let i = match mode {
        Wrap::Repeat => i.rem_euclid(n),
        Wrap::Clamp => i.clamp(0, n - 1),
        Wrap::Mirror => {
            let k = i.rem_euclid(2 * n);
            if k < n { k } else { 2 * n - 1 - k }
        }
    };
    i as u32
}

pub fn draw(world: &World, view: View) -> Texture {
    let (w, h) = ((view.size[0] * view.scale).round().max(1.0) as usize, (view.size[1] * view.scale).round().max(1.0) as usize);
    // The ground is there first, everything else stands on it.
    let ground = !world.terrain.tiles.is_empty();
    let mut rgba = if ground { terrain(&world.terrain, view, f32::MIN).rgba } else { vec![0u8; 4 * w * h] };
    let mut depth = vec![f32::MIN; w * h];
    if ground {
        depth.par_chunks_mut(w).enumerate().for_each(|(row, line)| {
            let z = view.corner[1] + (row as f32 + 0.5) / view.scale;
            line.iter_mut().enumerate().for_each(|(x, d)| *d = world.terrain.at(view.corner[0] + (x as f32 + 0.5) / view.scale, z).unwrap_or(f32::MIN));
        });
    }
    // Rows are independent of each other.
    const BAND: usize = 32;
    let bands = rgba.par_chunks_mut(4 * w * BAND).zip(depth.par_chunks_mut(w * BAND)).enumerate();
    bands.for_each(|(n, (pixels, depth))| {
        // What lets something shine through comes last.
        for blended in [false, true] {
            triangles(world, view, blended, &mut |t, material| band(world, t, material, w, n * BAND, pixels, depth, blended));
            let rows = (n * BAND) as f32..((n + 1) * BAND) as f32;
            props(world, view, blended, rows, &mut |t, material| band(world, t, material, w, n * BAND, pixels, depth, blended));
        }
    });
    Texture { name: world.name.clone(), width: w as u32, height: h as u32, rgba, format: "Draufsicht".into() }
}

fn triangles(world: &World, view: View, blended: bool, f: &mut dyn FnMut(&[Corner; 3], usize)) {
    for cell in &world.cells {
        for b in cell.batches.iter().filter(|b| b.layer != Layer::Backdrop) {
            let Some(m) = world.materials.get(b.material).filter(|m| !m.hidden && (m.alpha == Alpha::Blend) == blended) else { continue };
            let corner = |i: u32| {
                let v = cell.vertices.get(i as usize)?;
                let uv = [m.uv.x, m.uv.y].map(|r| r[0] * v.uv[0] + r[1] * v.uv[1] + r[2]);
                let color = std::array::from_fn(|k| v.color[k] * m.color[k]);
                Some(Corner { x: (v.pos[0] - view.corner[0]) * view.scale, y: (v.pos[2] - view.corner[1]) * view.scale, height: v.pos[1], uv, color })
            };
            let indices = cell.indices.get(b.indices.start as usize..b.indices.end as usize).unwrap_or(&[]);
            for t in indices.as_chunks::<3>().0 {
                if let [Some(a), Some(b2), Some(c)] = t.map(corner) {
                    // Counted the other way round, seen from above
                    if view.open && (b2.x - a.x) * (c.y - a.y) - (b2.y - a.y) * (c.x - a.x) > 0.0 {
                        continue;
                    }
                    f(&[a, b2, c], b.material);
                }
            }
        }
    }
}

/// Models that stand in many places, as far as they reach into some rows
fn props(world: &World, view: View, blended: bool, rows: std::ops::Range<f32>, f: &mut dyn FnMut(&[Corner; 3], usize)) {
    for p in &world.props {
        // Coarser models are good enough where few pixels are left for one.
        let small = p.radius * view.scale < 12.0;
        let Some(level) = (if small { p.levels.last() } else { p.levels.first() }) else { continue };
        for at in &p.spots {
            let size = at.x_axis.length().max(at.y_axis.length()).max(at.z_axis.length()) * p.radius * view.scale;
            let row = (at.transform_point3(p.middle).z - view.corner[1]) * view.scale;
            if row + size < rows.start || row - size > rows.end || size < 0.4 {
                continue;
            }
            for (material, indices) in &level.batches {
                let Some(m) = world.materials.get(*material).filter(|m| !m.hidden && (m.alpha == Alpha::Blend) == blended) else { continue };
                let corner = |i: u32| {
                    let v = level.vertices.get(i as usize)?;
                    let pos = at.transform_point3(v.pos.into());
                    let uv = [m.uv.x, m.uv.y].map(|r| r[0] * v.uv[0] + r[1] * v.uv[1] + r[2]);
                    let color = std::array::from_fn(|k| v.color[k] * m.color[k]);
                    Some(Corner { x: (pos.x - view.corner[0]) * view.scale, y: (pos.z - view.corner[1]) * view.scale, height: pos.y, uv, color })
                };
                for t in level.indices.get(indices.start as usize..indices.end as usize).unwrap_or(&[]).as_chunks::<3>().0 {
                    if let [Some(a), Some(b), Some(c)] = t.map(corner) {
                        f(&[a, b, c], *material);
                    }
                }
            }
        }
    }
}

/// The view of a part of a world between two corners, as x and z
fn between(corner: [f32; 2], end: [f32; 2]) -> View {
    /// Width of the picture in pixels, at most
    const SIZE: f32 = 2048.0;
    let size = [end[0] - corner[0], end[1] - corner[1]].map(|v| v.max(1.0));
    View { corner, size, scale: (SIZE / size[0].max(size[1])).min(64.0), open: true }
}

/// The view of a whole map, as large as the bounds of its record
pub fn of_bounds(bounds: &serde_json::Value) -> Option<View> {
    let side = |end: &str| Some([bounds[end][0].as_f64()? as f32, bounds[end][2].as_f64()? as f32]);
    Some(between(side("min")?, side("max")?))
}

/// A world with everything in it. The bounds of a few maps are not known, then
/// the picture is as large as the world.
pub fn of_world(world: &World, bounds: &serde_json::Value) -> Texture {
    let whole = || {
        let (lo, hi) = world.bounds();
        between([lo.x, lo.z], [hi.x, hi.z])
    };
    draw(world, of_bounds(bounds).unwrap_or_else(whole))
}

/// Draws the part of a triangle that lies in some rows of the picture.
#[allow(clippy::too_many_arguments)]
fn band(world: &World, t: &[Corner; 3], material: usize, width: usize, top: usize, pixels: &mut [u8], depth: &mut [f32], blended: bool) {
    let rows = depth.len() / width;
    let bound = |f: fn(&Corner) -> f32| t.iter().map(f).fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v), a.1.max(v)));
    let ((x0, x1), (y0, y1)) = (bound(|c| c.x), bound(|c| c.y));
    let area = (t[1].x - t[0].x) * (t[2].y - t[0].y) - (t[1].y - t[0].y) * (t[2].x - t[0].x);
    if !area.is_finite() || area.abs() < 1e-6 || y1 < top as f32 || y0 > (top + rows) as f32 {
        return;
    }
    let m = &world.materials[material];
    let texture = m.texture.and_then(|i| world.textures.get(i));
    let first = (y0.floor().max(top as f32) as usize).max(top);
    for y in first..((y1.ceil().max(0.0) as usize).min(top + rows)) {
        for x in x0.floor().max(0.0) as usize..(x1.ceil().max(0.0) as usize).min(width) {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let side = |a: &Corner, b: &Corner| ((b.x - a.x) * (py - a.y) - (b.y - a.y) * (px - a.x)) / area;
            let share = [side(&t[1], &t[2]), side(&t[2], &t[0]), side(&t[0], &t[1])];
            if share.iter().any(|s| *s < -1e-4) {
                continue;
            }
            let mix = |f: &dyn Fn(&Corner) -> f32| (0..3).map(|k| share[k] * f(&t[k])).sum::<f32>();
            let i = (y - top) * width + x;
            let height = mix(&|c| c.height);
            // Decals lie exactly on the ground.
            if height < depth[i] - if blended { 0.01 } else { 0.0 } {
                continue;
            }
            let mut color: [f32; 4] = std::array::from_fn(|k| mix(&|c| c.color[k]));
            if let Some(tex) = texture {
                let (u, v) = (wrap(mix(&|c| c.uv[0]), tex.width, m.wrap[0]), wrap(mix(&|c| c.uv[1]), tex.height, m.wrap[1]));
                let at = 4 * (v * tex.width + u) as usize;
                let Some(p) = tex.rgba.get(at..at + 4) else { continue };
                (0..4).for_each(|k| color[k] *= p[k] as f32 / 255.0);
            }
            let alpha = if blended { color[3].clamp(0.0, 1.0) } else { 1.0 };
            if !blended && m.alpha == Alpha::Mask && color[3] < 0.5 || alpha == 0.0 {
                continue;
            }
            let out = &mut pixels[4 * i..4 * i + 4];
            for k in 0..3 {
                out[k] = ((color[k].clamp(0.0, 1.0) * alpha + out[k] as f32 / 255.0 * (1.0 - alpha)) * 255.0) as u8;
            }
            out[3] = out[3].max((alpha * 255.0) as u8);
            if !blended {
                depth[i] = height;
            }
        }
    }
}

/// Ground of a large world in the colors of its layers with light from the
/// north-west. What lies below `sea` is water.
pub fn terrain(t: &Terrain, view: View, sea: f32) -> Texture {
    let mean = |l: &Texture| {
        let n = (l.rgba.len() / 4).max(1) as f32;
        let sum = l.rgba.as_chunks::<4>().0.iter().fold([0.0f32; 3], |a, p| std::array::from_fn(|k| a[k] + p[k] as f32));
        sum.map(|v| v / n / 255.0)
    };
    let colors: Vec<[f32; 3]> = t.layers.iter().map(mean).collect();
    let (w, h) = ((view.size[0] * view.scale).round().max(1.0) as usize, (view.size[1] * view.scale).round().max(1.0) as usize);
    let mut rgba = vec![0u8; 4 * w * h];
    let step = 1.0 / view.scale;
    rgba.par_chunks_mut(4 * w).enumerate().for_each(|(row, line)| {
        for (column, out) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, z) = (view.corner[0] + (column as f32 + 0.5) * step, view.corner[1] + (row as f32 + 0.5) * step);
            let Some(height) = t.at(x, z) else { continue };
            let color = if height <= sea { [0.16, 0.42, 0.58] } else {
                let slope = |dx: f32, dz: f32| height - t.at(x - dx, z - dz).unwrap_or(height);
                let light = (1.0 + 0.5 * (slope(step, 0.0) + slope(0.0, step)) / step).clamp(0.55, 1.35);
                let ground = t.blend(x, z).map_or([0.5; 3], |(a, b, mix)| {
                    let of = |i: u8| colors.get(i as usize).copied().unwrap_or([0.5; 3]);
                    let (a, b) = (of(a), of(b));
                    std::array::from_fn(|k| a[k] * (1.0 - mix) + b[k] * mix)
                });
                ground.map(|c: f32| c * light)
            };
            *out = [color[0], color[1], color[2], 1.0].map(|c: f32| (c.clamp(0.0, 1.0) * 255.0) as u8);
        }
    });
    Texture { name: String::new(), width: w as u32, height: h as u32, rgba, format: "Draufsicht".into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Material, Vertex};
    use crate::world::{Batch, Cell};

    #[test]
    fn the_highest_surface_is_visible() {
        // A red square of four units at the height 1 and a green one of two units above
        let square = |size: f32, height: f32| {
            let v = |x: f32, z: f32| Vertex { pos: [x, height, z], color: [1.0; 4], ..Default::default() };
            [v(0.0, 0.0), v(size, 0.0), v(0.0, size), v(size, size)]
        };
        let paint = |c: [f32; 4]| Material { color: c, ..Default::default() };
        let cell = Cell {
            vertices: [square(4.0, 1.0), square(2.0, 5.0)].concat(),
            indices: vec![4, 5, 6, 6, 5, 7, 0, 1, 2, 2, 1, 3],
            batches: vec![Batch { layer: Layer::Objects, material: 1, indices: 0..6 }, Batch { layer: Layer::Ground, material: 0, indices: 6..12 }],
            ..Default::default()
        };
        let world = World { materials: vec![paint([1.0, 0.0, 0.0, 1.0]), paint([0.0, 1.0, 0.0, 1.0])], cells: vec![cell], ..Default::default() };
        let t = draw(&world, View { corner: [0.0, 0.0], size: [5.0, 4.0], scale: 1.0, open: false });
        let at = |x: u32, y: u32| t.rgba[4 * (y * t.width + x) as usize..][..4].to_vec();
        assert_eq!((t.width, t.height), (5, 4));
        assert_eq!([at(0, 0), at(3, 3), at(4, 0)], [vec![0, 255, 0, 255], vec![255, 0, 0, 255], vec![0; 4]]);
    }

    #[test]
    fn textures_repeat_or_stop() {
        assert_eq!([wrap(1.25, 4, Wrap::Repeat), wrap(1.25, 4, Wrap::Clamp), wrap(1.25, 4, Wrap::Mirror), wrap(-0.25, 4, Wrap::Repeat)], [1, 3, 2, 3]);
    }

    #[test]
    fn a_terrain_shows_land_and_sea() {
        use crate::world::Tile;
        use glam::Vec2;
        let heights = (0..9).map(|i| if i % 3 < 2 { 0 } else { u16::MAX }).collect();
        let tile = Tile { corner: Vec2::ZERO, samples: 3, heights, blend_size: 1, blend: vec![0, 0, 0, 0] };
        let layer = Texture { width: 1, height: 1, rgba: vec![0, 200, 0, 255], ..Default::default() };
        let t = Terrain { size: 8.0, height: 4.0, tiles: vec![tile], layers: vec![layer], repeat: vec![1.0] };
        let p = terrain(&t, View { corner: [0.0, 0.0], size: [16.0, 8.0], scale: 1.0, open: false }, 0.1);
        let at = |x: usize, y: usize| &p.rgba[4 * (16 * y + x)..][..4];
        // Water, green land behind it, and nothing outside
        assert!(at(0, 0)[2] > at(0, 0)[1] && at(7, 4)[1] > 90 && at(7, 4)[0] == 0 && at(12, 0)[3] == 0);
    }

    #[test]
    fn ceilings_are_left_out() {
        let v = |x: f32, y: f32, z: f32, c: f32| Vertex { pos: [x, y, z], color: [c, c, c, 1.0], ..Default::default() };
        // The floor looks up, the ceiling above it down.
        let vertices = vec![v(0.0, 0.0, 0.0, 1.0), v(4.0, 0.0, 0.0, 1.0), v(0.0, 0.0, 4.0, 1.0), v(0.0, 3.0, 0.0, 0.0), v(4.0, 3.0, 0.0, 0.0), v(0.0, 3.0, 4.0, 0.0)];
        let cell = Cell { vertices, indices: vec![0, 2, 1, 3, 4, 5], batches: vec![Batch { layer: Layer::Ground, material: 0, indices: 0..6 }], ..Default::default() };
        let world = World { cells: vec![cell], materials: vec![Material { color: [1.0; 4], ..Default::default() }], ..Default::default() };
        let shot = |open| draw(&world, View { corner: [0.0, 0.0], size: [4.0, 4.0], scale: 1.0, open }).rgba[0];
        assert_eq!((shot(false), shot(true)), (0, 255));
    }
}
