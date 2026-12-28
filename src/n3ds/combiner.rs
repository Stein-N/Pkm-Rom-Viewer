//! Software version of the PICA200 texture combiners. It flattens the up to
//! three textures and six stages of a material into one image, assuming even
//! white light. The games' toon shading passes the amount of light in the red
//! channel of the "secondary" light color and highlights in the others. Single
//! channels of the vertex color carry rim light, which depends on the view.

use crate::scene::{Texture, UvTransform, Wrap};

#[derive(Clone, Copy)]
struct Stage {
    source: u32,
    operand: u32,
    mode: u32,
    color: [f32; 4],
    scale: u32,
}
/// Passes the previous stage through.
const PASS: Stage = Stage { source: 0x0F_000F, operand: 0, mode: 0, color: [1.0; 4], scale: 0 };

#[derive(Clone)]
pub struct Combiner {
    stages: [Stage; 6],
    buffer: [f32; 4],
    update: u32,
    /// Mean color of the surroundings that a unit reflects
    pub around: [Option<[f32; 4]>; 3],
    /// Whether rim light is followed through several stages. Only checked with the models of
    /// the seventh generation.
    pub follows_rim: bool,
}
impl Default for Combiner {
    fn default() -> Self {
        Self { stages: [PASS; 6], buffer: [0.0; 4], update: 0, around: [None; 3], follows_rim: false }
    }
}

pub struct Unit<'a> {
    pub image: &'a Texture,
    pub wrap: [Wrap; 2],
    pub uv: UvTransform,
}

pub fn rgba(v: u32) -> [f32; 4] {
    v.to_le_bytes().map(|b| b as f32 / 255.0)
}

/// How much of one picture there is over another, and what says so: a texture unit,
/// or the opacity of the vertices
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Share {
    pub unit: Option<usize>,
    pub value: f32,
}

impl Stage {
    /// Whether this fades from one picture to another, by a texture or by the vertices
    fn fades(&self) -> Option<Option<usize>> {
        let picture = |k: u32| matches!(self.source >> (4 * k) & 15, 3..=5 | 13 | 15);
        let by = self.source >> 8 & 15;
        if self.mode & 15 != 4 || !picture(0) || !picture(1) {
            return None;
        }
        match by {
            0 if self.operand >> 9 & 7 == 1 && self.source >> 4 & 15 != 13 && self.source & 15 != 13 => Some(None),
            3..=5 if self.operand >> 9 & 7 != 0 => Some(Some(by as usize - 3)),
            _ => None,
        }
    }
}

impl Combiner {
    /// Whether the opacity of the vertices fades from one picture to another, so that it
    /// takes two layers to show the material
    pub fn has_layers(&self) -> bool {
        self.stages.iter().any(|s| s.fades() == Some(None))
    }

    /// A texture that says how much there is of two others: its unit, the channel that
    /// counts, and whether its color shades the result
    pub fn mask(&self) -> Option<(usize, u32, bool)> {
        let (unit, channel) = self.stages.iter().find_map(|s| Some((s.fades()??, s.operand >> 8 & 15)))?;
        let mut shades = false;
        for s in &self.stages {
            if (0..2).any(|k| s.source >> (4 * k) & 15 == 3 + unit as u32) {
                // Otherwise it is one of the pictures itself.
                if s.mode & 15 != 1 || s.operand & 0xFF != 0 {
                    return None;
                }
                shades = true;
            }
        }
        Some((unit, channel, shades))
    }

    /// Whether the opacity that a stage makes is added to the color later, or fades to the
    /// color of the edge
    fn is_added(&self, stage: usize) -> bool {
        for s in &self.stages[stage + 1..] {
            let mode = s.mode & 15;
            let opacity = |k: usize| s.source >> (4 * k) & 15 == 15 && s.operand >> (4 * k) & 15 == 2;
            if (0..3).any(|k| opacity(k) && matches!((mode, k), (2, 0 | 1) | (8, _) | (9, 0 | 1) | (4, 2))) {
                return true;
            }
            let inputs = match s.mode >> 16 & 15 {
                0 => 1,
                4 | 8 | 9 => 3,
                _ => 2,
            };
            if !(0..inputs).any(|k| s.source >> (16 + 4 * k) & 15 == 15) {
                return false;
            }
        }
        false
    }

    /// Whether what a unit shows can be seen
    pub fn shows_unit(&self, unit: usize, has: [bool; 3], share: Option<Share>) -> bool {
        // Two different surroundings, as one of them may hide it.
        [0.3, 0.7].iter().any(|other| {
            let with = |v: f32| self.eval_at(std::array::from_fn(|i| has[i].then_some([if i == unit { v } else { *other }; 4])), share);
            let (a, b) = (with(0.1), with(0.9));
            (0..4).any(|k| (a[k] - b[k]).abs() > 1e-3)
        })
    }

    /// Takes over a GPU register if it belongs to the combiners.
    pub fn register(&mut self, reg: u32, v: u32) {
        match reg {
            0xE0 => self.update = v >> 8 & 0xFF,
            0xFD => self.buffer = rgba(v),
            0xC0..=0xDC | 0xF0..=0xFC => {
                let i = (reg - 0xC0) as usize / 8;
                let s = &mut self.stages[if i >= 6 { i - 2 } else { i }];
                match reg & 7 {
                    0 => s.source = v,
                    1 => s.operand = v,
                    2 => s.mode = v,
                    3 => s.color = rgba(v),
                    4 => s.scale = v,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub fn set_constant(&mut self, stage: usize, color: [f32; 4]) {
        self.stages[stage].color = color;
    }

    fn uses(&self, source: u32) -> bool {
        self.stages.iter().any(|s| {
            // Only complete vertex colors count, not light in one channel.
            let whole = |k: u32| source != 0 || s.operand >> (4 * k) & 15 < 2;
            let inputs = match s.mode & 15 {
                0 => 1,
                4 | 8 | 9 => 3,
                _ => 2,
            };
            (0..inputs).any(|k| s.source >> (4 * k) & 15 == source && whole(k))
        })
    }
    /// Whether light falls on the material
    pub fn uses_light(&self) -> bool {
        self.uses(1)
    }
    pub fn uses_vertex_color(&self) -> bool {
        self.uses(0)
    }
    /// Whether the opacity of the vertices counts
    pub fn uses_vertex_alpha(&self) -> bool {
        self.stages.iter().any(|s| {
            let inputs = match s.mode >> 16 & 15 {
                0 => 1,
                4 | 8 | 9 => 3,
                _ => 2,
            };
            (0..inputs).any(|k| s.source >> (16 + 4 * k) & 15 == 0 && s.operand >> (12 + 4 * k) & 7 < 2)
        })
    }
    pub fn uses_unit(&self, unit: usize) -> bool {
        self.uses(3 + unit as u32)
    }

    /// Reflections and projections depend on the view. They have no effect where
    /// they add light, and their mean color where they are what one sees or shade it.
    fn eval(&self, textures: [Option<[f32; 4]>; 3]) -> [f32; 4] {
        self.eval_at(textures, None)
    }

    /// `share` is how much there is of two pictures that fade into each other.
    fn eval_at(&self, textures: [Option<[f32; 4]>; 3], share: Option<Share>) -> [f32; 4] {
        let (mut previous, mut buffer, mut next) = ([0.0; 4], self.buffer, self.buffer);
        // Nothing but reflections
        let crystal = textures.iter().all(Option::is_none);
        for (i, s) in self.stages.iter().enumerate() {
            // Value that leaves the result of input `k` unchanged.
            let neutral = |mode: u32, k: usize| match mode {
                1 => 1.0,
                3 => 0.5,
                9 if k == 2 => 1.0,
                0 => 1.0,
                _ => 0.0,
            };
            // Light in a channel of the vertex color: full where it scales
            // something, none where it is added or fades to the color of the edge.
            let vertex = |mode: u32, k: usize| if matches!((mode, k), (2 | 8, _) | (9, 0 | 1) | (4, 2)) { 0.0 } else { 1.0 };
            let input = |shift: usize, mode: u32, k: usize| -> [f32; 4] {
                match s.source >> shift & 15 {
                    0 | 1 => [1.0; 4],
                    2 => [1.0, 0.0, 0.0, 0.0],
                    // The vertices have its color.
                    t @ 3..=5 if share.is_some_and(|x| x.unit == Some(t as usize - 3)) => [1.0; 4],
                    t @ 3..=5 => {
                        let t = t as usize - 3;
                        let seen = matches!((mode, k), (4 | 9, 0 | 1) | (1, _));
                        textures[t].or(self.around[t].filter(|_| seen)).unwrap_or([neutral(mode, k); 4])
                    }
                    13 => buffer,
                    14 => s.color,
                    15 => previous,
                    _ => [1.0; 4],
                }
            };
            let rgb: [[f32; 3]; 3] = std::array::from_fn(|k| {
                let c = input(4 * k, s.mode & 15, k);
                let op = s.operand >> (4 * k) & 15;
                if let Some(share) = share.filter(|x| k == 2 && s.fades() == Some(x.unit)) {
                    return [share.value; 3];
                }
                let v = match op >> 1 {
                    1..=7 if s.source >> (4 * k) & 15 == 0 => [vertex(s.mode & 15, k); 3],
                    // As a color, the secondary light is a highlight.
                    0 if s.source >> (4 * k) & 15 == 2 => [0.0; 3],
                    0 => [c[0], c[1], c[2]],
                    1 => [c[3]; 3],
                    2 => [c[0]; 3],
                    4 => [c[1]; 3],
                    _ => [c[2]; 3],
                };
                if op & 1 != 0 { v.map(|v| 1.0 - v) } else { v }
            });
            let a: [f32; 3] = std::array::from_fn(|k| {
                let c = input(16 + 4 * k, s.mode >> 16 & 15, k);
                let op = s.operand >> (12 + 4 * k) & 7;
                let v = match s.source >> (16 + 4 * k) & 15 {
                    0 if self.follows_rim && self.is_added(i) => 0.0,
                    0 => vertex(s.mode >> 16 & 15, k),
                    _ => c[[3, 0, 1, 2][op as usize >> 1]],
                };
                // A crystal is as solid as the part without rim light.
                let solid = crystal && s.source >> (16 + 4 * k) & 15 == 0;
                if op & 1 != 0 && !solid { 1.0 - v } else { v }
            });
            let mix = |mode: u32, x: f32, y: f32, z: f32| match mode {
                0 => x,
                1 => x * y,
                2 => x + y,
                3 => x + y - 0.5,
                4 => x * z + y * (1.0 - z),
                5 => x - y,
                8 => x * y + z,
                9 => (x + y).min(1.0) * z,
                _ => x,
            };
            let (mode, alpha_mode) = (s.mode & 15, s.mode >> 16 & 15);
            let mut out = [0.0; 4];
            if mode == 6 || mode == 7 {
                let dot: f32 = (0..3).map(|c| (rgb[0][c] - 0.5) * (rgb[1][c] - 0.5) * 4.0).sum();
                out[..3].fill(dot);
            } else {
                for c in 0..3 {
                    out[c] = mix(mode, rgb[0][c], rgb[1][c], rgb[2][c]);
                }
            }
            out[3] = if mode == 7 { out[0] } else { mix(alpha_mode, a[0], a[1], a[2]) };
            let gain = [1.0, 2.0, 4.0, 1.0];
            let (g, ga) = (gain[(s.scale & 3) as usize], gain[(s.scale >> 16 & 3) as usize]);
            for c in 0..3 {
                out[c] = (out[c] * g).clamp(0.0, 1.0);
            }
            out[3] = (out[3] * ga).clamp(0.0, 1.0);
            previous = out;
            buffer = next;
            if self.update >> i & 1 != 0 && i < 4 {
                next[..3].copy_from_slice(&out[..3]);
            }
            if self.update >> (4 + i) & 1 != 0 && i < 4 {
                next[3] = out[3];
            }
        }
        previous
    }

    /// Color of a material without a picture of its own
    pub fn flat(&self) -> [f32; 4] {
        self.eval([None; 3])
    }

    /// Bakes the material in the texture space of unit `main`. Units without
    /// ordinary texture coordinates are given as `None` and have no effect.
    /// `tile` is the repetition of the main image that the model shows.
    pub fn bake(&self, units: &[Option<Unit>; 3], main: usize, tile: [i32; 2]) -> Option<Texture> {
        self.bake_layer(units, main, tile, None, [1; 2])
    }

    /// `share` is how much there is of pictures that fade into each other. The result holds
    /// the main picture `repeat` times.
    pub fn bake_layer(&self, units: &[Option<Unit>; 3], main: usize, tile: [i32; 2], share: Option<Share>, repeat: [u32; 2]) -> Option<Texture> {
        let base = units[main].as_ref()?;
        let (w, h) = (base.image.width, base.image.height);
        // Maps coordinates of the main unit to those of another one.
        let relative = |u: &Unit| -> [[f32; 3]; 2] {
            let (m, t) = (&base.uv, &u.uv);
            let det = m.x[0] * m.y[1] - m.x[1] * m.y[0];
            if det.abs() < 1e-9 || m == t {
                return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
            }
            let inv = [[m.y[1] / det, -m.x[1] / det], [-m.y[0] / det, m.x[0] / det]];
            [t.x, t.y].map(|r| {
                let (a, b) = (r[0] * inv[0][0] + r[1] * inv[1][0], r[0] * inv[0][1] + r[1] * inv[1][1]);
                [a, b, r[2] - a * m.x[2] - b * m.y[2]]
            })
        };
        let maps: [Option<(&Unit, [[f32; 3]; 2])>; 3] =
            std::array::from_fn(|i| units[i].as_ref().map(|u| (u, relative(u))));
        let (wide, high) = (w * repeat[0], h * repeat[1]);
        let mut rgba = Vec::with_capacity((wide * high * 4) as usize);
        for y in 0..high {
            for x in 0..wide {
                // Pictures count from their lower edge.
                let at = [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32 - (repeat[1] - 1) as f32];
                let [u, v] = std::array::from_fn(|k| {
                    let mirrored = base.wrap[k] == Wrap::Mirror && tile[k] & 1 != 0;
                    tile[k] as f32 + if mirrored { 1.0 - at[k] } else { at[k] }
                });
                let texels = std::array::from_fn(|i| match &maps[i] {
                    Some((unit, m)) => Some(fetch(unit, [0, 1].map(|r| m[r][0] * u + m[r][1] * v + m[r][2]))),
                    None => None,
                });
                rgba.extend(self.eval_at(texels, share).map(|v| (v * 255.0 + 0.5) as u8));
            }
        }
        Some(Texture { name: base.image.name.clone(), width: wide, height: high, rgba, format: base.image.format.clone() })
    }
}

/// How often a picture has to be repeated until others fit in a whole number of times.
/// `ratios` tells how many of them there are for each one of it.
pub fn repeats(ratios: &[f32], size: u32) -> u32 {
    const LONGEST: u32 = 512;
    let fits = |n: &u32| ratios.iter().all(|r| (r * *n as f32 - (r * *n as f32).round()).abs() < 0.02 * *n as f32 * r.abs().max(0.1));
    (1..=(LONGEST / size.max(1)).clamp(1, 16)).find(fits).unwrap_or(1)
}

fn fetch(u: &Unit, uv: [f32; 2]) -> [f32; 4] {
    let size = [u.image.width as i32, u.image.height as i32];
    let p: [i32; 2] = std::array::from_fn(|i| {
        let (n, v) = (size[i], (uv[i] * size[i] as f32).floor() as i32);
        match u.wrap[i] {
            Wrap::Clamp => v.clamp(0, n - 1),
            Wrap::Repeat => v.rem_euclid(n),
            Wrap::Mirror => {
                let v = v.rem_euclid(2 * n);
                if v < n { v } else { 2 * n - 1 - v }
            }
        }
    });
    let at = 4 * (p[1] * size[0] + p[0]) as usize;
    std::array::from_fn(|c| u.image.rgba[at + c] as f32 / 255.0)
}

/// Mean color of a picture of the surroundings. It shows them in a circle.
pub fn mean(t: &Texture) -> [f32; 4] {
    let (mut sum, mut count) = ([0.0f32; 4], 0.0f32);
    for (i, p) in t.rgba.as_chunks::<4>().0.iter().enumerate() {
        let part = |v: u32, size: u32| (v as f32 + 0.5) / size as f32 - 0.5;
        let (x, y) = (part(i as u32 % t.width, t.width), part(i as u32 / t.width, t.height));
        if x * x + y * y < 0.25 {
            (0..4).for_each(|k| sum[k] += p[k] as f32 / 255.0);
            count += 1.0;
        }
    }
    sum.map(|s| s / count.max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflections_show_their_mean_color() {
        // Stage 0: a reflection fully in place of the constant color
        let mut c = Combiner::default();
        c.register(0xC0, 0x0E3E_0EE3);
        c.register(0xC1, 0x200);
        c.register(0xC2, 0x0000_0004);
        c.register(0xC3, 0xFF00_00FF);
        let color = |c: &Combiner| c.eval([None; 3])[..3].to_vec();
        assert_eq!(color(&c), [0.0; 3]);
        c.around[0] = Some([0.5, 0.25, 0.75, 1.0]);
        assert_eq!(color(&c), [0.5, 0.25, 0.75]);
        // Where it only adds light, it is left out.
        c.register(0xC2, 0x0000_0002);
        assert_eq!(color(&c), [1.0, 0.0, 0.0]);
        let image = Texture { width: 2, height: 1, rgba: vec![0, 100, 0, 255, 0, 200, 0, 255], ..Default::default() };
        assert!((mean(&image)[1] - 150.0 / 255.0).abs() < 1e-3);
    }

    #[test]
    fn texture_times_constant() {
        let mut c = Combiner::default();
        // Stage 0: texture 0 modulated by the constant color.
        c.register(0xC0, 0x00E3_00E3);
        c.register(0xC2, 0x0001_0001);
        c.register(0xC3, 0xFF00_80FF);
        let image = Texture { width: 1, height: 1, rgba: vec![255, 255, 255, 128], ..Default::default() };
        let unit = Unit { image: &image, wrap: [Wrap::Repeat; 2], uv: UvTransform::default() };
        let out = c.bake(&[Some(unit), None, None], 0, [0; 2]).unwrap();
        assert_eq!(out.rgba, [255, 128, 0, 128]);
        assert!(c.uses_unit(0) && !c.uses_unit(1) && !c.uses_vertex_color() && !c.uses_vertex_alpha());
        // Opacity of the texture times the one of the vertices
        c.register(0xC0, 0x0303_0F03);
        c.register(0xC2, 0x0001_0000);
        assert!(c.uses_vertex_alpha());
    }

    #[test]
    fn vertices_fade_between_pictures() {
        // Stage 0: texture 1 where vertices are opaque, texture 0 elsewhere
        let mut c = Combiner::default();
        c.register(0xC0, 0x0000_0034);
        c.register(0xC1, 0x200);
        c.register(0xC2, 4);
        assert!(c.has_layers());
        let has = [true, true, false];
        let share = |unit, value| Some(Share { unit, value });
        assert_eq!([0, 1].map(|u| c.shows_unit(u, has, share(None, 1.0))), [false, true]);
        assert_eq!([0, 1].map(|u| c.shows_unit(u, has, share(None, 0.0))), [true, false]);
        // The same, but texture 2 decides
        c.register(0xC0, 0x0000_0534);
        assert_eq!((c.has_layers(), c.mask()), (false, Some((2, 2, false))));
        c.register(0xC8, 0x0000_005F);
        c.register(0xCA, 1);
        assert_eq!(c.mask(), Some((2, 2, true)));
        assert_eq!([0, 1, 2].map(|u| c.shows_unit(u, [true; 3], share(Some(2), 0.0))), [true, false, false]);
        // With the constant color it would be light at the edge.
        c.register(0xC0, 0x0000_00E4);
        assert!(!c.has_layers());
        assert_eq!((repeats(&[0.6], 64), repeats(&[1.0, 2.0], 64), repeats(&[0.6], 512)), (5, 1, 1));
    }

    #[test]
    fn rim_light_is_followed_until_it_is_added() {
        // Opacity of the vertices times a constant, then the picture, then both together
        let mut c = Combiner::default();
        let stage = |c: &mut Combiner, i: usize, source: u32, operand: u32, mode: u32, color: u32| [source, operand, mode, color].iter().enumerate().for_each(|(k, v)| c.register(0xC0 + 8 * i as u32 + k as u32, *v));
        stage(&mut c, 0, 0x0E0_003, 0, 0x1_0000, 0xFFFF_FFFF);
        stage(&mut c, 1, 0xF_0FEF, 0x002, 0x0_0008, 0xFF00_00FF);
        let picture = [Some([0.2, 0.4, 0.6, 1.0]), None, None];
        assert_eq!(c.eval(picture)[..3], [1.0, 0.4, 0.6]);
        c.follows_rim = true;
        assert_eq!(c.eval(picture)[..3], [0.2, 0.4, 0.6]);
        // Where nothing adds it, it is the opacity.
        let mut c = Combiner { follows_rim: true, ..Default::default() };
        stage(&mut c, 0, 0x0E0_003, 0, 0x1_0000, 0xFFFF_FFFF);
        assert_eq!(c.eval(picture)[3], 1.0);
    }

    #[test]
    fn rim_light_is_left_out() {
        let mut c = Combiner::default();
        c.register(0xC0, 0x0003_0003);
        // Stage 1: alpha of the vertex color times constant plus previous.
        c.register(0xC8, 0x0FFF_0FE0);
        c.register(0xC9, 2);
        c.register(0xCA, 8);
        c.register(0xCB, 0x00FF_FFFF);
        assert_eq!(c.eval([Some([0.25; 4]), None, None]), [0.25; 4]);
        assert!(!c.uses_vertex_color());
    }

    #[test]
    fn missing_reflection_adds_nothing() {
        let mut c = Combiner::default();
        c.register(0xC0, 0x0003_0003);
        // Stage 1: previous plus texture 1.
        c.register(0xC8, 0x000F_004F);
        c.register(0xCA, 2);
        assert_eq!(c.eval([Some([0.25; 4]), None, None]), [0.25; 4]);
    }
}
