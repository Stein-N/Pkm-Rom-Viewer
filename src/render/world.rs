//! Drawing of [`World`]s: culled cells with shared materials.

use super::ground::GpuGround;
use super::*;
use crate::world::{Layer, Prop, World};
use glam::{Vec3Swizzles, Vec4, Vec4Swizzles};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq)]
pub struct WorldOptions {
    pub objects: bool,
    pub backdrop: bool,
    pub textures: bool,
    pub wireframe: bool,
    pub background: [f32; 3],
}
impl WorldOptions {
    fn shows(&self, layer: Layer) -> bool {
        match layer {
            Layer::Ground => true,
            Layer::Objects => self.objects,
            Layer::Backdrop => self.backdrop,
        }
    }
}
impl Default for WorldOptions {
    fn default() -> Self {
        Self { objects: true, backdrop: false, textures: true, wireframe: false, background: [0.16, 0.30, 0.46] }
    }
}

struct GpuCell {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Only filled once the wireframe is shown
    wire: Option<wgpu::Buffer>,
}

/// Rows of an instance's matrix
pub(super) type Spot = [[f32; 4]; 3];

/// Geometry of many models in one buffer
struct Pool {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}

struct GpuProp {
    /// Pool, first vertex and first index of each level
    levels: Vec<(usize, i32, u32)>,
    spots: Vec<(Vec3, f32, Spot)>,
}

/// Instances of one level of a prop in this frame
struct Draw {
    prop: usize,
    level: usize,
    spots: Range<u32>,
}

pub(super) struct GpuWorld {
    ground: Option<GpuGround>,
    pools: Vec<Pool>,
    props: Vec<GpuProp>,
    spots: Option<wgpu::Buffer>,
    cells: Vec<GpuCell>,
    materials: wgpu::Buffer,
    scene_group: wgpu::BindGroup,
    mat_group: wgpu::BindGroup,
    views: Vec<wgpu::TextureView>,
    groups: HashMap<(usize, Option<usize>), wgpu::BindGroup>,
    /// Untextured view the material buffer was filled for
    textured: Option<bool>,
}

/// Whether a box is at least partly in view.
pub(super) fn visible(view_proj: &Mat4, (lo, hi): (Vec3, Vec3)) -> bool {
    let corners: [Vec4; 8] = std::array::from_fn(|i| {
        let pick = |k: usize| if i >> k & 1 == 0 { lo[k] } else { hi[k] };
        *view_proj * Vec4::new(pick(0), pick(1), pick(2), 1.0)
    });
    let outside = |f: fn(Vec4) -> bool| corners.iter().all(|c| f(*c));
    !(outside(|c| c.x < -c.w)
        || outside(|c| c.x > c.w)
        || outside(|c| c.y < -c.w)
        || outside(|c| c.y > c.w)
        || outside(|c| c.z < 0.0))
}

/// Distance of a sphere to the edges of the view, as planes.
fn planes(m: &Mat4) -> [Vec4; 5] {
    let r = |i| m.row(i);
    let all = [r(3) + r(0), r(3) - r(0), r(3) + r(1), r(3) - r(1), r(2)];
    all.map(|p| p / p.xyz().length().max(1e-9))
}

impl GpuProp {
    fn new(p: &Prop) -> Self {
        let spots = p.spots.iter().map(|m| {
            let scale = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
            (m.transform_point3(p.middle), p.radius * scale, [0, 1, 2].map(|i| m.row(i).to_array()))
        });
        Self { levels: Vec::new(), spots: spots.collect() }
    }

    /// Sorts the visible instances by level of detail.
    fn choose(&self, eye: Vec3, planes: &[Vec4; 5], out: &mut [Vec<Spot>]) {
        // Share of the view a model has to cover for each level, and at all
        const LEVELS: [f32; 3] = [0.10, 0.035, 0.014];
        const LEAST: f32 = 0.0028;
        for (middle, radius, rows) in &self.spots {
            let size = radius / middle.distance(eye).max(1e-3);
            if size < LEAST || planes.iter().any(|p| p.dot(middle.extend(1.0)) < -radius) {
                continue;
            }
            let level = LEVELS.iter().position(|l| size > *l).unwrap_or(LEVELS.len());
            out[level.min(self.levels.len() - 1)].push(*rows);
        }
    }
}

impl Renderer {
    fn upload_props(&self, props: &[Prop]) -> (Vec<Pool>, Vec<GpuProp>) {
        // Well below the usual limit for one buffer
        const FULL: usize = 1_500_000;
        let (mut vertices, mut indices): (Vec<Vertex>, Vec<u32>) = (Vec::new(), Vec::new());
        let mut pools = Vec::new();
        let close = |v: &mut Vec<Vertex>, i: &mut Vec<u32>| {
            let init = |usage, contents: &[u8]| {
                self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("props"), contents, usage })
            };
            let pool = Pool {
                vertices: init(wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(v)),
                indices: init(wgpu::BufferUsages::INDEX, bytemuck::cast_slice(i)),
            };
            (v.clear(), i.clear());
            pool
        };
        let mut out = Vec::new();
        for p in props {
            let mut g = GpuProp::new(p);
            for l in &p.levels {
                if vertices.len() + l.vertices.len() > FULL && !vertices.is_empty() {
                    pools.push(close(&mut vertices, &mut indices));
                }
                g.levels.push((pools.len(), vertices.len() as i32, indices.len() as u32));
                vertices.extend_from_slice(&l.vertices);
                indices.extend_from_slice(&l.indices);
            }
            out.push(g);
        }
        if !vertices.is_empty() {
            pools.push(close(&mut vertices, &mut indices));
        }
        (pools, out)
    }

    /// Uploads a world; it stays current until the next call.
    pub fn set_world(&mut self, world: Option<&World>) {
        if self.ground.is_none() && world.is_some_and(|w| !w.terrain.tiles.is_empty()) {
            self.ground = Some(self.ground_pipelines());
        }
        self.world = world.map(|w| self.upload_world(w));
    }

    fn upload_world(&self, w: &World) -> GpuWorld {
        let init = |usage, contents: &[u8]| {
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("world"), contents, usage })
        };
        let palette = init(wgpu::BufferUsages::STORAGE, bytemuck::bytes_of(&Mat4::IDENTITY.to_cols_array_2d()));
        let materials = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("world materials"),
            size: w.materials.len().max(1) as u64 * MAT_STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cells = w.cells.iter().map(|c| {
            GpuCell {
                vertices: init(wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(&c.vertices)),
                indices: init(wgpu::BufferUsages::INDEX, bytemuck::cast_slice(&c.indices)),
                wire: None,
            }
        });
        let normals: std::collections::HashSet<usize> = w.materials.iter().filter_map(|m| m.normal_map).collect();
        let views = w
            .textures
            .iter()
            .enumerate()
            .map(|(i, t)| upload(&self.device, &self.queue, &t.rgba, t.width, t.height, !normals.contains(&i)))
            .collect();
        let ground = self.ground.as_ref().filter(|_| !w.terrain.tiles.is_empty());
        let (pools, props) = self.upload_props(&w.props);
        GpuWorld {
            ground: ground.map(|p| self.upload_ground(p, &w.terrain, w.sea.is_some())),
            pools,
            props,
            spots: None,
            cells: cells.collect(),
            scene_group: self.scene_group(&palette),
            mat_group: self.mat_group(&materials),
            materials,
            views,
            groups: HashMap::new(),
            textured: None,
        }
    }

    /// Draws the current world at a time in seconds. Returns the image,
    /// whether it was recreated and the number of cells in view.
    pub fn render_world(
        &mut self, w: &World, camera: &Camera, opts: &WorldOptions, time: f32, size: [u32; 2],
    ) -> (&wgpu::TextureView, bool, usize) {
        let size = size.map(|s| s.clamp(1, 8192));
        let recreated = self.ensure_target(size);
        let view_proj = camera.view_proj(size[0] as f32 / size[1] as f32);
        let eye = camera.eye();
        // Afternoon sun. A zero in `eye.w` turns off highlights.
        let sun = Vec3::new(-0.45, 0.8, 0.4).normalize();
        // Haze over large landscapes, never so thick that it hides the target
        let haze = if w.terrain.tiles.is_empty() { 0.0 } else { 1.0 / (camera.distance * 5.0).max(6000.0) };
        let [r, g, b] = opts.background;
        let scene = SceneUniform {
            view_proj: view_proj.to_cols_array_2d(),
            eye: eye.extend(0.0).to_array(),
            key: sun.extend(haze).to_array(),
            fog: [r, g, b, 0.0],
        };
        self.queue.write_buffer(&self.scene, 0, bytemuck::bytes_of(&scene));
        let Some(gpu) = self.world.as_mut().filter(|g| g.cells.len() == w.cells.len()) else {
            return (&self.target.as_ref().unwrap().output_view, recreated, 0);
        };

        // Only moving materials change from frame to frame.
        let still = w.materials.iter().enumerate().map(|(i, m)| (i, (m.uv, m.texture)));
        let moving: Vec<_> = w.motions.iter().map(|m| (m.material, m.at(time))).collect();
        let refill = gpu.textured != Some(opts.textures);
        gpu.textured = Some(opts.textures);
        let mut looks: Vec<Option<usize>> = w.materials.iter().map(|m| m.texture).collect();
        for (i, (uv, texture)) in still.filter(|_| refill).chain(moving) {
            let u = material_uniform(&w.materials[i], w.materials[i].color, &uv, gpu.views.len(), opts.textures);
            self.queue.write_buffer(&gpu.materials, i as u64 * MAT_STRIDE, bytemuck::bytes_of(&u));
            looks[i] = texture;
        }
        for (i, m) in w.materials.iter().enumerate() {
            looks[i] = looks[i].filter(|t| *t < gpu.views.len());
            gpu.groups.entry((i, looks[i])).or_insert_with(|| {
                let view = |t: Option<usize>| t.and_then(|t| gpu.views.get(t)).unwrap_or(&self.white);
                let sampler = &self.samplers[&(m.wrap, m.pixelated)];
                texture_group(&self.device, &self.tex_layout, view(looks[i]), view(m.second.map(|s| s.0).or(m.normal_map)), sampler)
            });
        }

        let mut order: Vec<(f32, usize)> = w
            .cells
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let b = c.bounds.filter(|b| visible(&view_proj, *b))?;
                Some((((b.0 + b.1) * 0.5 - eye).xz().length(), i))
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut in_view = order.len();
        if let Some(g) = &mut gpu.ground {
            in_view += g.prepare(&self.queue, &w.terrain, eye, &view_proj, w.sea, opts.textures);
        }
        let edges = planes(&view_proj);
        let (mut draws, mut spots): (Vec<Draw>, Vec<Spot>) = (Vec::new(), Vec::new());
        let mut levels: [Vec<Spot>; 4] = Default::default();
        for (i, p) in gpu.props.iter().enumerate().filter(|(i, _)| opts.shows(w.props[*i].layer)) {
            p.choose(eye, &edges, &mut levels);
            for (level, list) in levels.iter_mut().enumerate().filter(|(_, l)| !l.is_empty()) {
                let start = spots.len() as u32;
                spots.append(list);
                draws.push(Draw { prop: i, level, spots: start..spots.len() as u32 });
            }
        }
        if !spots.is_empty() {
            let bytes: &[u8] = bytemuck::cast_slice(&spots);
            if gpu.spots.as_ref().is_none_or(|b| b.size() < bytes.len() as u64) {
                gpu.spots = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("spots"),
                    size: (bytes.len() as u64 * 3 / 2).next_multiple_of(16),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            self.queue.write_buffer(gpu.spots.as_ref().unwrap(), 0, bytes);
        }

        if opts.wireframe {
            for &(_, i) in &order {
                gpu.cells[i].wire.get_or_insert_with(|| wire_buffer(&self.device, &w.cells[i].indices));
            }
        }

        let t = self.target.as_ref().unwrap();
        let resolve = t.output.create_view(&wgpu::TextureViewDescriptor { format: Some(FORMAT_SRGB), ..Default::default() });
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = begin_pass(&mut enc, t, &resolve, opts.background);
            pass.set_bind_group(0, &gpu.scene_group, &[]);
            let n = order.len();
            if let (Some(g), Some(p)) = (&gpu.ground, &self.ground) {
                g.draw(&mut pass, p);
            }
            for blend in [false, true] {
                if let (true, Some(g), Some(p)) = (blend, &gpu.ground, &self.ground) {
                    g.draw_sea(&mut pass, p);
                }
                if let Some(s) = &gpu.spots {
                    pass.set_vertex_buffer(1, s.slice(..));
                }
                for d in &draws {
                    let (pool, vertex, index) = gpu.props[d.prop].levels[d.level];
                    let mut bound = false;
                    for (material, range) in &w.props[d.prop].levels[d.level].batches {
                        let m = &w.materials[*material];
                        if (m.alpha == Alpha::Blend || m.color[3] < 0.99) != blend {
                            continue;
                        }
                        if !std::mem::replace(&mut bound, true) {
                            pass.set_vertex_buffer(0, gpu.pools[pool].vertices.slice(..));
                            pass.set_index_buffer(gpu.pools[pool].indices.slice(..), wgpu::IndexFormat::Uint32);
                        }
                        pass.set_pipeline(&self.prop_pipelines[&(blend, m.cull)]);
                        pass.set_bind_group(1, &gpu.mat_group, &[(*material as u64 * MAT_STRIDE) as u32]);
                        pass.set_bind_group(2, &gpu.groups[&(*material, looks[*material])], &[]);
                        pass.draw_indexed(index + range.start..index + range.end, vertex, d.spots.clone());
                    }
                }
                for k in 0..n {
                    // Solid parts front to back, translucent ones back to front.
                    let i = order[if blend { n - 1 - k } else { k }].1;
                    let (cell, buffers) = (&w.cells[i], &gpu.cells[i]);
                    pass.set_vertex_buffer(0, buffers.vertices.slice(..));
                    pass.set_index_buffer(buffers.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for b in &cell.batches {
                        let m = &w.materials[b.material];
                        let blended = m.alpha == Alpha::Blend || m.color[3] < 0.99;
                        if blended != blend || !opts.shows(b.layer) {
                            continue;
                        }
                        pass.set_pipeline(&self.pipelines[&(blend, m.cull)]);
                        pass.set_bind_group(1, &gpu.mat_group, &[(b.material as u64 * MAT_STRIDE) as u32]);
                        pass.set_bind_group(2, &gpu.groups[&(b.material, looks[b.material])], &[]);
                        pass.draw_indexed(b.indices.clone(), 0, 0..1);
                    }
                }
            }
            if opts.wireframe {
                pass.set_pipeline(&self.wire);
                for &(_, i) in &order {
                    let Some(wire) = &gpu.cells[i].wire else { continue };
                    pass.set_vertex_buffer(0, gpu.cells[i].vertices.slice(..));
                    pass.set_index_buffer(wire.slice(..), wgpu::IndexFormat::Uint32);
                    for b in w.cells[i].batches.iter().filter(|b| opts.shows(b.layer)) {
                        pass.draw_indexed(b.indices.start * 2..b.indices.end * 2, 0, 0..1);
                    }
                }
            }
        }
        self.queue.submit([enc.finish()]);
        (&self.target.as_ref().unwrap().output_view, recreated, in_view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_behind_and_beside_are_culled() {
        let cam = Camera { yaw: 0.0, pitch: 0.0, distance: 10.0, target: Vec3::ZERO, radius: 100.0 };
        let vp = cam.view_proj(1.0);
        let cube = |at: Vec3| (at - 1.0, at + 1.0);
        assert!(visible(&vp, cube(Vec3::ZERO)));
        assert!(!visible(&vp, cube(Vec3::Z * 50.0)));
        assert!(!visible(&vp, cube(Vec3::X * 50.0)));
        // A box around the camera reaches past every side.
        assert!(visible(&vp, (Vec3::splat(-500.0), Vec3::splat(500.0))));
    }
}
