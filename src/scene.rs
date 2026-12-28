//! Format-independent model representation shared by all ROM loaders.

use crate::nds::nitro::NitroRig;
use glam::{Affine3A, Mat3, Mat4, Quat, Vec3};
use std::sync::Arc;

#[derive(Clone, Default, PartialEq)]
pub struct Texture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// sRGB-encoded RGBA8, top row first.
    pub rgba: Vec<u8>,
    /// Human readable source format, e.g. "BC7" or "4x4".
    pub format: String,
}

impl Texture {
    /// Some textures keep data for the game in their alpha channel or nothing
    /// at all.
    pub fn is_invisible(&self) -> bool {
        self.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0)
    }

    pub fn make_opaque(&mut self) {
        self.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Wrap {
    #[default]
    Repeat,
    Mirror,
    Clamp,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Alpha {
    #[default]
    Opaque,
    Mask,
    Blend,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Cull {
    None,
    #[default]
    Back,
    Front,
}

#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub texture: Option<usize>,
    pub normal_map: Option<usize>,
    /// Second color texture and its scale, mixed in by the first channel of
    /// the vertex colors. Only the world view shows it.
    pub second: Option<(usize, [f32; 2])>,
    /// Geometry with this material is a helper, e.g. for shadows.
    pub hidden: bool,
    pub wrap: [Wrap; 2],
    pub color: [f32; 4],
    pub alpha: Alpha,
    pub cull: Cull,
    /// Vertex colors already contain the final shading.
    pub unlit: bool,
    pub uv: UvTransform,
    /// Nearest filtering, matching the DS hardware.
    pub pixelated: bool,
    /// Hardware texture unit `uv` belongs to, on systems with several.
    pub unit: usize,
    /// Placement of the texture in every unit, the base of animations.
    pub placements: [Placement; 3],
    /// One texture per facial expression, for irises covered by the eyelids.
    pub expressions: Option<Expressions>,
}

/// Texture coordinate transform as separate values.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    /// Convention of the authoring tool
    pub tool: u8,
    pub scale: [f32; 2],
    pub rotation: f32,
    pub translation: [f32; 2],
}

impl Default for Placement {
    fn default() -> Self {
        Self { tool: 0, scale: [1.0; 2], rotation: 0.0, translation: [0.0; 2] }
    }
}

#[derive(Clone, Debug)]
pub struct Expressions {
    /// Texture unit with the eyelids and its offset at rest
    pub unit: usize,
    pub rest: [f32; 2],
    /// Textures by row and column of the eyelid sheet
    pub textures: [usize; 8],
}

impl Expressions {
    pub const STEP: [f32; 2] = [0.5, 0.25];

    /// Texture for another offset of the eyelids.
    pub fn at(&self, offset: [f32; 2]) -> usize {
        let cell = |k: usize, n: i32| (((offset[k] - self.rest[k]) / Self::STEP[k]).round() as i32).rem_euclid(n);
        self.textures[(cell(1, 4) * 2 + cell(0, 2)) as usize]
    }
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: String::new(),
            texture: None,
            normal_map: None,
            second: None,
            hidden: false,
            wrap: [Wrap::Repeat; 2],
            color: [1.0; 4],
            alpha: Alpha::Opaque,
            cull: Cull::Back,
            unlit: false,
            uv: UvTransform::default(),
            pixelated: false,
            unit: 0,
            placements: Default::default(),
            expressions: None,
        }
    }
}

/// uv' = (dot(x, (u, v, 1)), dot(y, (u, v, 1)))
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvTransform {
    pub x: [f32; 3],
    pub y: [f32; 3],
}
impl Default for UvTransform {
    fn default() -> Self {
        Self { x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0] }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
    pub joints: [u32; 4],
    pub weights: [f32; 4],
}
impl Default for Vertex {
    fn default() -> Self {
        Self {
            pos: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0; 2],
            color: [1.0; 4],
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
        }
    }
}

#[derive(Clone, Debug)]
pub struct Mesh {
    pub name: String,
    pub material: usize,
    pub indices: std::ops::Range<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Joint {
    pub scale: Vec3,
    pub rot: Mat3,
    pub trans: Vec3,
}
impl Default for Joint {
    fn default() -> Self {
        Self { scale: Vec3::ONE, rot: Mat3::IDENTITY, trans: Vec3::ZERO }
    }
}
impl Joint {
    pub fn new(scale: Vec3, rot: Quat, trans: Vec3) -> Self {
        Self { scale, rot: Mat3::from_quat(rot), trans }
    }
    pub fn matrix(&self) -> Mat4 {
        let m = self.rot * Mat3::from_diagonal(self.scale);
        Mat4::from_mat3_translation(m, self.trans)
    }
}

#[derive(Clone)]
pub enum Rig {
    Tree(TreeRig),
    Nitro(NitroRig),
}

/// Ordinary joint hierarchy with inverse bind matrices.
#[derive(Default, Clone)]
pub struct TreeRig {
    pub parents: Vec<Option<usize>>,
    /// Joint ignores its parent's scale.
    pub scale_compensate: Vec<bool>,
    /// Palette slots: joint and inverse bind matrix.
    pub skin: Vec<(usize, Mat4)>,
}

impl TreeRig {
    pub fn world(&self, joints: &[Joint]) -> Vec<Mat4> {
        let mut world: Vec<Option<Mat4>> = vec![None; joints.len()];
        for i in 0..joints.len() {
            // Parents may be listed after their children.
            let mut chain = vec![i];
            while let Some(p) = self.parents[*chain.last().unwrap()] {
                if world[*chain.last().unwrap()].is_some() || chain.len() > joints.len() {
                    break;
                }
                chain.push(p);
            }
            for &j in chain.iter().rev() {
                if world[j].is_some() {
                    continue;
                }
                let mut local = joints[j].matrix();
                let parent = self.parents[j];
                if let (Some(p), true) = (parent, self.scale_compensate[j]) {
                    let s = joints[p].scale;
                    if s.min_element() > 1e-6 {
                        let inv = Mat4::from_scale(s.recip());
                        let m = Mat3::from_mat4(inv) * Mat3::from_mat4(local);
                        local = Mat4::from_mat3_translation(m, joints[j].trans);
                    }
                }
                let base = parent.and_then(|p| world[p]).unwrap_or(Mat4::IDENTITY);
                world[j] = Some(base * local);
            }
        }
        world.into_iter().map(|m| m.unwrap_or(Mat4::IDENTITY)).collect()
    }
}

#[derive(Clone)]
pub struct Model {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub joint_names: Vec<String>,
    pub rest: Vec<Joint>,
    pub rig: Rig,
}

/// Everything about a model that can change per frame.
#[derive(Clone)]
pub struct Pose {
    pub joints: Vec<Joint>,
    pub joint_visible: Vec<bool>,
    pub mesh_visible: Vec<bool>,
    pub uv: Vec<UvTransform>,
    pub texture: Vec<Option<usize>>,
    pub color: Vec<[f32; 4]>,
}

pub struct Resolved {
    pub palette: Vec<Mat4>,
    /// World-space bone segments for the skeleton overlay.
    pub bones: Vec<[Vec3; 2]>,
}

impl Model {
    pub fn rest_pose(&self) -> Pose {
        Pose {
            joints: self.rest.clone(),
            joint_visible: vec![true; self.rest.len()],
            mesh_visible: vec![true; self.meshes.len()],
            uv: self.materials.iter().map(|m| m.uv).collect(),
            texture: self.materials.iter().map(|m| m.texture).collect(),
            color: self.materials.iter().map(|m| m.color).collect(),
        }
    }

    pub fn resolve(&self, pose: &Pose) -> Resolved {
        match &self.rig {
            Rig::Tree(rig) => {
                let world = rig.world(&pose.joints);
                let mut palette: Vec<Mat4> = rig.skin.iter().map(|(j, inv)| world[*j] * *inv).collect();
                palette.push(Mat4::IDENTITY);
                let pos = |i: usize| Vec3::from(Affine3A::from_mat4(world[i]).translation);
                let bones = (0..world.len())
                    .filter_map(|i| rig.parents[i].map(|p| [pos(p), pos(i)]))
                    .collect();
                Resolved { palette, bones }
            }
            Rig::Nitro(rig) => rig.resolve(pose),
        }
    }

    /// Bounding box of the visible geometry in the given pose.
    pub fn bounds(&self, pose: &Pose) -> (Vec3, Vec3) {
        let r = self.resolve(pose);
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for m in self.meshes.iter().zip(&pose.mesh_visible).filter(|(_, v)| **v).map(|(m, _)| m) {
            for &i in self.indices.get(m.indices.start as usize..m.indices.end as usize).unwrap_or(&[]) {
                let v = &self.vertices[i as usize];
                let p = Vec3::from(v.pos);
                let mut q = Vec3::ZERO;
                for k in 0..4 {
                    if v.weights[k] > 0.0
                        && let Some(m) = r.palette.get(v.joints[k] as usize) {
                            q += m.transform_point3(p) * v.weights[k];
                        }
                }
                if q.is_finite() {
                    lo = lo.min(q);
                    hi = hi.max(q);
                }
            }
        }
        if lo.x > hi.x { (Vec3::splat(-1.0), Vec3::ONE) } else { (lo, hi) }
    }
}

/// An animation clip. Several clips can be layered on one model.
pub trait Clip: Send + Sync {
    fn frames(&self) -> f32;
    fn fps(&self) -> f32;
    fn apply(&self, model: &Model, frame: f32, pose: &mut Pose);
    /// How many of the clip's targets exist in the model (0 = incompatible).
    fn matches(&self, model: &Model) -> usize;
}

#[derive(Clone)]
pub struct NamedClip {
    pub name: String,
    pub kind: &'static str,
    pub clip: Arc<dyn Clip>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_ignores_parent_scale_when_compensating() {
        let joints = [
            Joint { scale: Vec3::splat(2.0), ..Default::default() },
            Joint { trans: Vec3::X, ..Default::default() },
        ];
        let rig = TreeRig { parents: vec![None, Some(0)], scale_compensate: vec![false, true], skin: Vec::new() };
        let world = rig.world(&joints);
        assert!(world[1].transform_point3(Vec3::ZERO).abs_diff_eq(Vec3::X * 2.0, 1e-5));
        assert!(world[1].transform_vector3(Vec3::X).abs_diff_eq(Vec3::X, 1e-5));
    }
}
