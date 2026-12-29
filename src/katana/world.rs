//! Pieces of maps as worlds: their blocks as one model, and the objects.

use super::data::Liquid;
use super::plans::{AIR, KEEP, Object, Plan, Run};
use crate::scene::{Alpha, Joint, Material, Mesh, Model, Rig, Texture, TreeRig, Vertex};
use crate::world::{Builder, Collision, Layer, Piece, World};
use glam::{Mat4, Vec3};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f32::consts::FRAC_PI_2;

/// Models measure in centimeters, and a block is one meter.
const SCALE: f32 = 0.01;
/// Pixels of a side of a block
const SIDE: u32 = 64;

/// Corners of the side and the top of a cube in the pictures of items, in
/// parts of the picture: all cubes are seen from the same place.
const FRONT: [[f32; 2]; 4] = [[0.256, 0.285], [0.674, 0.242], [0.674, 0.654], [0.26, 0.695]];
const TOP: [[f32; 2]; 4] = [[0.156, 0.135], [0.504, 0.104], [0.674, 0.242], [0.256, 0.285]];
/// How much of the edges is left out, which have an outline
const EDGE: f32 = 0.06;

/// What a block looks like
#[derive(Clone)]
pub struct Skin {
    pub top: Option<Texture>,
    pub side: Option<Texture>,
    pub color: [f32; 4],
    pub is_liquid: bool,
    /// How much of a block is filled
    pub height: f32,
}

impl Skin {
    pub fn plain(color: [f32; 4]) -> Self {
        Self { top: None, side: None, color, is_liquid: false, height: 1.0 }
    }

    /// Water and lava, as high as the label says: "淡水３／８"
    pub fn liquid(kind: Liquid, label: &str) -> Self {
        let color = match kind {
            Liquid::Water => [0.25, 0.62, 0.85, 0.6],
            Liquid::Sea => [0.12, 0.45, 0.72, 0.65],
            Liquid::Lava => [0.95, 0.35, 0.08, 0.95],
        };
        Self { is_liquid: true, height: share(label).unwrap_or(1.0), ..Self::plain(color) }
    }

    /// Blocks without an item that are called after their color
    pub fn of_label(label: &str) -> Option<Self> {
        let name = label.strip_prefix("カラバリ・")?;
        COLORS.iter().find(|c| c.0 == name).map(|c| Self::plain([c.1[0], c.1[1], c.1[2], 1.0]))
    }

    /// Two sides of the cube in the picture of an item
    pub fn of_cube(picture: &Texture) -> Self {
        Self { top: Some(flatten(picture, TOP)), side: Some(flatten(picture, FRONT)), ..Self::plain([1.0; 4]) }
    }
}

/// Colors as labels call them
const COLORS: [(&str, [f32; 3]); 12] = [
    ("黒", [0.08, 0.08, 0.09]), ("灰", [0.5, 0.5, 0.52]), ("白", [0.92, 0.92, 0.9]), ("クリーム", [0.95, 0.9, 0.75]), ("赤", [0.8, 0.15, 0.13]), ("水", [0.5, 0.8, 0.92]),
    ("青", [0.15, 0.3, 0.75]), ("緑", [0.2, 0.55, 0.25]), ("黄", [0.95, 0.82, 0.2]), ("オレンジ", [0.93, 0.52, 0.12]), ("紫", [0.5, 0.25, 0.65]), ("茶", [0.45, 0.28, 0.16]),
];

/// "３／８" or "０．７５" at the end of a label
fn share(label: &str) -> Option<f32> {
    let text: String = label.chars().map(|c| if ('！'..='～').contains(&c) { char::from_u32(c as u32 - 0xFEE0).unwrap_or(c) } else { c }).collect();
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let value = match text[start..].split_once('/') {
        Some((a, b)) => a.parse::<f32>().ok()? / b.parse::<f32>().ok()?,
        None => text[start..].parse().ok()?,
    };
    (value > 0.0 && value <= 1.0).then_some(value)
}

/// A part of a picture that shows a square in perspective, seen from the front
fn flatten(picture: &Texture, corners: [[f32; 2]; 4]) -> Texture {
    let [a, b, c, d] = corners;
    let (e, f, s) = ([b[0] - c[0], b[1] - c[1]], [d[0] - c[0], d[1] - c[1]], [a[0] - b[0] + c[0] - d[0], a[1] - b[1] + c[1] - d[1]]);
    let det = e[0] * f[1] - f[0] * e[1];
    let (g, h) = ((s[0] * f[1] - f[0] * s[1]) / det, (e[0] * s[1] - s[0] * e[1]) / det);
    let at = |u: f32, v: f32| {
        let w = g * u + h * v + 1.0;
        [0, 1].map(|k| ((b[k] - a[k] + g * b[k]) * u + (d[k] - a[k] + h * d[k]) * v + a[k]) / w)
    };
    let pixel = |x: i64, y: i64| -> [f32; 4] {
        let (x, y) = (x.clamp(0, i64::from(picture.width) - 1) as usize, y.clamp(0, i64::from(picture.height) - 1) as usize);
        let p = 4 * (y * picture.width as usize + x);
        picture.rgba.get(p..p + 4).map_or([0.0; 4], |p| [p[0], p[1], p[2], p[3]].map(f32::from))
    };
    let inner = |i: u32| EDGE + (1.0 - 2.0 * EDGE) * (i as f32 + 0.5) / SIDE as f32;
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let p = at(inner(x), inner(y));
            let (px, py) = (p[0] * picture.width as f32 - 0.5, p[1] * picture.height as f32 - 0.5);
            let (fx, fy) = (px - px.floor(), py - py.floor());
            let (x0, y0) = (px.floor() as i64, py.floor() as i64);
            let parts = [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)];
            let sum = parts.iter().fold([0.0; 4], |s, (dx, dy, w)| {
                let q = pixel(x0 + dx, y0 + dy);
                std::array::from_fn(|k| s[k] + q[k] * w)
            });
            rgba.extend([sum[0] as u8, sum[1] as u8, sum[2] as u8, 255]);
        }
    }
    Texture { name: picture.name.clone(), width: SIDE, height: SIDE, rgba, format: picture.format.clone() }
}

fn is_block(block: u16) -> bool {
    block != AIR && block != KEEP
}

/// Bottom, top and block of what fills a column
fn solids(column: &[Run]) -> impl Iterator<Item = (u32, u32, u16)> {
    let mut y = 0;
    column.iter().filter_map(move |r| {
        let from = y;
        y += u32::from(r.height);
        (is_block(r.block) && r.height > 0).then_some((from, y, r.block))
    })
}

/// Collects sides with the same look.
#[derive(Default)]
struct Mold {
    vertices: Vec<Vertex>,
    /// Corners by block and whether it is a side
    lists: BTreeMap<(u16, bool), Vec<u32>>,
}

impl Mold {
    fn quad(&mut self, key: (u16, bool), corners: [Vec3; 4], normal: Vec3, uv: [[f32; 2]; 4]) {
        let first = self.vertices.len() as u32;
        self.vertices.extend(corners.iter().zip(uv).map(|(p, uv)| Vertex { pos: p.to_array(), normal: normal.to_array(), uv, ..Vertex::default() }));
        self.lists.entry(key).or_default().extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }
}

/// The four directions, with the corners of the side as seen from outside
const SIDES: [([i32; 2], [[f32; 2]; 2]); 4] = [
    ([0, 1], [[0.0, 1.0], [1.0, 1.0]]),
    ([0, -1], [[1.0, 0.0], [0.0, 0.0]]),
    ([1, 0], [[1.0, 1.0], [1.0, 0.0]]),
    ([-1, 0], [[0.0, 0.0], [0.0, 1.0]]),
];

/// Every side of a block that nothing hides, with corners from the upper left
/// one on
fn faces(plan: &Plan, skin: &dyn Fn(u16) -> (bool, f32), mut each: impl FnMut((u16, bool), [Vec3; 4], Vec3)) {
    let column = |x: i32, z: i32| if x < 0 || z < 0 { [].as_slice() } else { plan.column(x as usize, z as usize) };
    for z in 0..plan.size[2] as i32 {
        for x in 0..plan.size[0] as i32 {
            let own: Vec<_> = solids(column(x, z)).collect();
            let (fx, fz) = (x as f32, z as f32);
            for (i, (from, to, block)) in own.iter().enumerate() {
                let (liquid, height) = skin(*block);
                let top = *to as f32 - (1.0 - height);
                let above = own.get(i + 1).filter(|a| a.0 == *to).map(|a| skin(a.2).0);
                // Water hides nothing but water.
                if above.is_none_or(|a| a && !liquid) {
                    each((*block, false), [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|c| Vec3::new(fx + c[0], top, fz + c[1])), Vec3::Y);
                }
                let below = i.checked_sub(1).and_then(|b| own.get(b)).filter(|b| b.1 == *from).map(|b| skin(b.2).0);
                if *from > 0 && below.is_none_or(|b| b && !liquid) {
                    each((*block, false), [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]].map(|c| Vec3::new(fx + c[0], *from as f32, fz + c[1])), Vec3::NEG_Y);
                }
                for (step, corners) in SIDES {
                    // What is left of the height when the neighbors are taken away
                    let mut open = vec![(*from as f32, top)];
                    for (a, b, other) in solids(column(x + step[0], z + step[1])) {
                        let (wet, full) = skin(other);
                        if wet && !liquid {
                            continue;
                        }
                        let (a, b) = (a as f32, b as f32 - (1.0 - full));
                        open = open.into_iter().flat_map(|(f, t)| [(f, t.min(a)), (f.max(b), t)]).filter(|(f, t)| t - f > 1e-3).collect();
                    }
                    let [l, r] = corners.map(|c| [fx + c[0], fz + c[1]]);
                    let normal = Vec3::new(step[0] as f32, 0.0, step[1] as f32);
                    for (f, t) in open {
                        each((*block, true), [Vec3::new(l[0], t, l[1]), Vec3::new(r[0], t, r[1]), Vec3::new(r[0], f, r[1]), Vec3::new(l[0], f, l[1])], normal);
                    }
                }
            }
        }
    }
}

/// The blocks of a piece as a model
fn ground(plan: &Plan, name: &str, skins: &HashMap<u16, Skin>) -> Model {
    let mut mold = Mold::default();
    let of = |b: u16| skins.get(&b).map_or((false, 1.0), |s| (s.is_liquid, s.height));
    faces(plan, &of, |key, corners, normal| {
        let uv = if key.1 {
            // Sides begin at the top of a block.
            corners.map(|c| [if normal.x == 0.0 { c.x * normal.z.signum() } else { -c.z * normal.x.signum() }, -c.y])
        } else {
            corners.map(|c| [c.x, c.z])
        };
        // Triangles run against the clock.
        mold.quad(key, [corners[0], corners[3], corners[2], corners[1]], normal, [uv[0], uv[3], uv[2], uv[1]]);
    });
    let mut model = Model {
        name: name.to_owned(),
        vertices: mold.vertices,
        indices: Vec::new(),
        meshes: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        joint_names: vec![String::new()],
        rest: vec![Joint::default()],
        rig: Rig::Tree(TreeRig { parents: vec![None], scale_compensate: vec![false], skin: vec![(0, Mat4::IDENTITY)] }),
    };
    let gray = Skin::plain([0.55, 0.55, 0.55, 1.0]);
    let mut lists: Vec<_> = mold.lists.into_iter().map(|(k, l)| (k, skins.get(&k.0).unwrap_or(&gray), l)).collect();
    // Water comes after what is seen through it.
    lists.sort_by_key(|(k, s, _)| (s.is_liquid, *k));
    for ((block, is_side), skin, list) in lists {
        let texture = if is_side { &skin.side } else { &skin.top };
        let texture = texture.as_ref().map(|t| {
            model.textures.push(t.clone());
            model.textures.len() - 1
        });
        let start = model.indices.len() as u32;
        model.indices.extend(list);
        model.meshes.push(Mesh { name: format!("block {block}"), material: model.materials.len(), indices: start..model.indices.len() as u32 });
        model.materials.push(Material { name: format!("block {block}"), texture, color: skin.color, alpha: if skin.is_liquid { Alpha::Blend } else { Alpha::Opaque }, ..Material::default() });
    }
    model
}

/// Moves a model from its middle to the field of an object. The upper end of
/// stairs shows how they turn: it is where the ground is higher. `even` are
/// width and depth that are an even number of blocks, whose middle is between
/// two of them; with these places the least objects stand in walls.
fn spot(at: [u8; 3], turn: u8, even: [bool; 2]) -> Mat4 {
    let [x, y, z] = at.map(f32::from);
    let even = if turn & 1 == 1 { [even[1], even[0]] } else { even };
    let step = if matches!(turn, 0 | 3) { 0.5 } else { -0.5 };
    let middle = even.map(|e| 0.5 + if e { step } else { 0.0 });
    Mat4::from_translation(Vec3::new(x + middle[0], y, z + middle[1])) * Mat4::from_rotation_y(FRAC_PI_2 * f32::from(turn))
}

/// Whether a model of this extent takes up an even number of blocks around its
/// middle
fn is_even(lo: f32, hi: f32) -> bool {
    let blocks = (hi - lo).round();
    (hi - lo - blocks).abs() < 0.12 && (lo + hi).abs() < 0.1 && blocks as i32 % 2 == 0 && blocks > 0.0
}

/// Numbers of the blocks and objects that a piece needs
pub fn needs(plan: &Plan) -> (BTreeSet<u16>, BTreeSet<u16>) {
    let columns = (0..plan.size[2]).flat_map(|z| (0..plan.size[0]).map(move |x| (x, z)));
    let blocks = columns.flat_map(|(x, z)| plan.column(x, z)).map(|r| r.block).filter(|b| is_block(*b)).collect();
    (blocks, plan.objects.iter().map(|o| o.number).collect())
}

/// Pieces with the corner of each one
pub fn load(pieces: &[(Plan, [i32; 2])], name: &str, skins: &HashMap<u16, Skin>, mut models: HashMap<u16, Model>) -> World {
    let mut b = Builder::default();
    b.tinted = true;
    let mut lists: BTreeMap<u16, Vec<(Mat4, &Object)>> = BTreeMap::new();
    for (plan, corner) in pieces {
        let transform = Mat4::from_translation(Vec3::new(corner[0] as f32, 0.0, corner[1] as f32));
        b.cell(vec![Piece { backdrop: Vec::new(), model: ground(plan, name, skins), motions: Vec::new(), transform, layer: Layer::Ground }]);
        plan.objects.iter().for_each(|o| lists.entry(o.number).or_default().push((transform, o)));
    }
    for (number, list) in lists {
        if let Some(model) = models.remove(&number) {
            let mut piece = Piece { backdrop: Vec::new(), model, motions: Vec::new(), transform: Mat4::from_scale(Vec3::splat(SCALE)), layer: Layer::Objects };
            piece.bake();
            let (lo, hi) = piece.model.vertices.iter().map(|v| Vec3::from(v.pos)).fold((Vec3::MAX, Vec3::MIN), |a, p| (a.0.min(p), a.1.max(p)));
            let even = [is_even(lo.x, hi.x), is_even(lo.z, hi.z)];
            let spots = list.iter().map(|(t, o)| *t * spot(o.at, o.turn, even)).collect();
            b.prop(vec![piece.model], spots, Layer::Objects);
        }
    }
    let mut world = b.finish();
    world.name = name.to_owned();
    world
}

/// Blocks are as solid as they look; nothing is known about the objects.
pub fn collision(plan: &Plan, corner: [i32; 2], skins: &HashMap<u16, Skin>, out: &mut Collision) {
    let corner = Vec3::new(corner[0] as f32, 0.0, corner[1] as f32);
    let of = |b: u16| skins.get(&b).map_or((false, 1.0), |s| (s.is_liquid, s.height));
    faces(plan, &of, |key, c, _| {
        if !of(key.0).0 {
            let c = c.map(|p| p + corner);
            out.add([c[0], c[3], c[2]]);
            out.add([c[0], c[2], c[1]]);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::plans::tests::files;
    use super::*;

    #[test]
    fn hidden_sides_are_left_out() {
        let [h, b] = files([2, 3, 1], &[&[(1, 5), (2, 0)], &[(2, 5), (1, 9)]], &[([1, 2, 0, 1], 9)], &[]);
        let plan = Plan::of_files(&h, &b).unwrap();
        let skins: HashMap<u16, Skin> = [(9, Skin { is_liquid: true, height: 0.5, ..Skin::plain([0.0, 0.0, 1.0, 0.5]) })].into();
        let m = ground(&plan, "x", &skins);
        // Column 0: top and 3 sides. Column 1: 3 whole sides, half of one and the top below the
        // water. Water: top and 4 sides.
        assert_eq!((m.indices.len() / 6, m.meshes.len()), (4 + 5 + 5, 4));
        assert_eq!(m.meshes.iter().map(|x| m.materials[x.material].alpha).collect::<Vec<_>>(), [Alpha::Opaque, Alpha::Opaque, Alpha::Blend, Alpha::Blend]);
        for t in m.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| Vec3::from(m.vertices[i as usize].pos));
            assert!((b - a).cross(c - a).dot(Vec3::from(m.vertices[t[0] as usize].normal)) > 0.0);
        }
        let mut solid = Collision::default();
        collision(&plan, [0; 2], &skins, &mut solid);
        assert_eq!((solid.len(), needs(&plan)), (18, ([5, 9].into(), [9].into())));
        let w = load(&[(plan, [10, 0])], "x", &skins, HashMap::from([(9, m.clone())]));
        assert_eq!((w.props[0].spots[0].transform_point3(Vec3::ZERO), w.objects), (Vec3::new(11.5, 2.0, 0.5), 1));
    }

    #[test]
    fn wide_objects_stand_between_two_blocks() {
        assert_eq!((is_even(-1.01, 1.0), is_even(-0.5, 0.5), is_even(-0.97, 0.97), is_even(-1.0, 1.4), is_even(-0.2, 0.2)), (true, false, true, false, false));
        let at = |turn, even| spot([4, 2, 6], turn, even).transform_point3(Vec3::ZERO).to_array();
        assert_eq!((at(0, [true, false]), at(1, [true, false]), at(2, [true, false]), at(3, [true, false])), ([5.0, 2.0, 6.5], [4.5, 2.0, 6.0], [4.0, 2.0, 6.5], [4.5, 2.0, 7.0]));
        // The upper end of stairs is at the back.
        let up = spot([0; 3], 1, [false; 2]).transform_vector3(Vec3::NEG_Z);
        assert!((up - Vec3::NEG_X).length() < 1e-5);
    }

    #[test]
    fn labels_tell_height_and_color() {
        assert_eq!((share("淡水３／８"), share("淡水０．７５"), share("海水源"), share("淡水１")), (Some(0.375), Some(0.75), None, Some(1.0)));
        assert_eq!((Skin::of_label("カラバリ・黒").is_some(), Skin::of_label("黒").is_none(), Skin::liquid(Liquid::Lava, "溶岩５／８").height), (true, true, 0.625));
    }

    #[test]
    fn a_side_is_cut_out_of_a_picture() {
        let rgba = (0..64 * 64).flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 0, 255]).collect();
        let picture = Texture { width: 64, height: 64, rgba, ..Texture::default() };
        let t = flatten(&picture, [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]]);
        let at = |x: usize, y: usize| [t.rgba[4 * (y * 64 + x)], t.rgba[4 * (y * 64 + x) + 1]];
        assert!((at(32, 32)[0] as i32 - 62).abs() < 4 && (at(0, 32)[0] as i32) < 12 && (at(32, 63)[1] as i32) > 112);
    }
}
