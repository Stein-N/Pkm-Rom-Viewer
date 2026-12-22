//! Terrain with a height map, drawn in patches that get coarser with distance.

use super::*;
use crate::world::Terrain;
use glam::Vec2;

/// Squares along the side of a patch, as in the shader
const PATCH: u32 = 32;

pub(super) struct GroundPipelines {
    ground: wgpu::RenderPipeline,
    sea: wgpu::RenderPipeline,
    tile_layout: wgpu::BindGroupLayout,
    layer_layout: wgpu::BindGroupLayout,
}

pub(super) struct GpuGround {
    tiles: Vec<GpuTile>,
    layers: wgpu::BindGroup,
    indices: wgpu::Buffer,
    count: u32,
    patches: wgpu::Buffer,
    /// Patches to draw in this frame, per tile
    ranges: Vec<(usize, std::ops::Range<u32>)>,
    sea: bool,
}

struct GpuTile {
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    low: f32,
    high: f32,
}

/// Patches of a frame fit in here; more would not be visible anyway.
const MOST: usize = 16384;

type Patch = [f32; 4];

impl Renderer {
    pub(super) fn ground_pipelines(&self) -> GroundPipelines {
        let d = &self.device;
        let shader = d.create_shader_module(wgpu::include_wgsl!("../shader.wgsl"));
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: both, ty, count: None };
        let buffer = |ty| wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None };
        let image = |sample_type, view_dimension| wgpu::BindingType::Texture { sample_type, view_dimension, multisampled: false };
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("ground"), entries })
        };
        let whole = wgpu::TextureSampleType::Uint;
        let tile_layout = layout(&[
            entry(0, buffer(wgpu::BufferBindingType::Uniform)),
            entry(1, image(whole, wgpu::TextureViewDimension::D2)),
            entry(2, image(whole, wgpu::TextureViewDimension::D2)),
        ]);
        let layer_layout = layout(&[
            entry(0, image(wgpu::TextureSampleType::Float { filterable: true }, wgpu::TextureViewDimension::D2Array)),
            entry(1, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
            entry(2, buffer(wgpu::BufferBindingType::Storage { read_only: true })),
        ]);
        let pipeline_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ground"),
            bind_group_layouts: &[Some(&self.scene_layout), Some(&tile_layout), Some(&layer_layout)],
            immediate_size: 0,
        });
        let sea_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sea"),
            bind_group_layouts: &[Some(&self.scene_layout)],
            immediate_size: 0,
        });
        let make = |sea: bool| {
            let (vs, fs) = if sea { ("vs_sea", "fs_sea") } else { ("vs_ground", "fs_ground") };
            let topology = if sea { wgpu::PrimitiveTopology::TriangleStrip } else { wgpu::PrimitiveTopology::TriangleList };
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(if sea { &sea_layout } else { &pipeline_layout }),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Patch>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x4],
                    })],
                },
                primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(!sea),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT_SRGB,
                        blend: sea.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        GroundPipelines { ground: make(false), sea: make(true), tile_layout, layer_layout }
    }

    pub(super) fn upload_ground(&self, p: &GroundPipelines, t: &Terrain, sea: bool) -> GpuGround {
        let d = &self.device;
        let init = |usage, contents: &[u8]| {
            d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("ground"), contents, usage })
        };
        let image = |size: u32, format, bytes: &[u8], pixel: u32| {
            let extent = wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 1 };
            let tex = d.create_texture(&wgpu::TextureDescriptor {
                label: Some("tile"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let layout =
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size * pixel), rows_per_image: None };
            self.queue.write_texture(tex.as_image_copy(), bytes, layout, extent);
            tex.create_view(&Default::default())
        };
        fn entry(binding: u32, resource: wgpu::BindingResource) -> wgpu::BindGroupEntry {
            wgpu::BindGroupEntry { binding, resource }
        }
        let tiles = t.tiles.iter().map(|i| {
            let heights = image(i.samples, wgpu::TextureFormat::R16Uint, bytemuck::cast_slice(&i.heights), 2);
            let blend = image(i.blend_size, wgpu::TextureFormat::Rgba8Uint, &i.blend, 4);
            let place = [i.corner.x, i.corner.y, t.size, t.height];
            let size = [i.samples as f32, i.blend_size as f32, 0.0, 0.0];
            let uniform = init(
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                bytemuck::cast_slice(&[place, size]),
            );
            let group = d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tile"),
                layout: &p.tile_layout,
                entries: &[
                    entry(0, uniform.as_entire_binding()),
                    entry(1, wgpu::BindingResource::TextureView(&heights)),
                    entry(2, wgpu::BindingResource::TextureView(&blend)),
                ],
            });
            let y = |h: Option<&u16>| h.map_or(0.0, |h| *h as f32 * t.height / 65535.0);
            GpuTile { group, uniform, low: y(i.heights.iter().min()), high: y(i.heights.iter().max()) }
        });
        let tiles = tiles.collect();

        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let repeats = init(wgpu::BufferUsages::STORAGE, bytemuck::cast_slice(&full(&t.repeat)));
        let layers = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("layers"),
            layout: &p.layer_layout,
            entries: &[
                entry(0, wgpu::BindingResource::TextureView(&self.layer_array(&t.layers))),
                entry(1, wgpu::BindingResource::Sampler(&sampler)),
                entry(2, repeats.as_entire_binding()),
            ],
        });
        let row = PATCH + 3;
        let indices: Vec<u32> = (0..(PATCH + 2) * (PATCH + 2))
            .flat_map(|i| {
                let a = i / (PATCH + 2) * row + i % (PATCH + 2);
                [a, a + row, a + 1, a + 1, a + row, a + row + 1]
            })
            .collect();
        let patches = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("patches"),
            size: ((MOST + 1) * size_of::<Patch>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        GpuGround {
            tiles,
            layers,
            count: indices.len() as u32,
            indices: init(wgpu::BufferUsages::INDEX, bytemuck::cast_slice(&indices)),
            patches,
            ranges: Vec::new(),
            sea,
        }
    }

    /// Ground textures with all their smaller levels.
    fn layer_array(&self, list: &[Texture]) -> wgpu::TextureView {
        let white = Texture { width: 1, height: 1, rgba: vec![255; 4], ..Default::default() };
        let list = if list.is_empty() { std::slice::from_ref(&white) } else { list };
        let (width, height) = (list[0].width, list[0].height);
        let levels = 32 - width.max(height).leading_zeros();
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("layers"),
            // A second layer makes sure that this stays an array.
            size: wgpu::Extent3d { width, height, depth_or_array_layers: list.len().max(2) as u32 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT_SRGB,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (z, t) in list.iter().enumerate().filter(|(_, t)| (t.width, t.height) == (width, height)) {
            let (mut data, mut w, mut h) = (t.rgba.clone(), width, height);
            for level in 0..levels {
                if level > 0 {
                    data = halve(&data, w, h);
                    (w, h) = ((w / 2).max(1), (h / 2).max(1));
                }
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        mip_level: level,
                        origin: wgpu::Origin3d { x: 0, y: 0, z: z as u32 },
                        ..tex.as_image_copy()
                    },
                    &data,
                    wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
            }
        }
        tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    }
}

/// Layer numbers in the blend map have one byte, so there has to be an entry
/// for each of them.
fn full(repeat: &[f32]) -> Vec<f32> {
    (0..256).map(|i| repeat.get(i).copied().filter(|r| *r > 0.0).unwrap_or(5.0)).collect()
}

impl GpuGround {
    /// Chooses the patches for this view. Returns the number of tiles in view.
    pub fn prepare(&mut self, queue: &wgpu::Queue, t: &Terrain, eye: Vec3, view: &Mat4, sea: Option<f32>, textured: bool) -> usize {
        let mut list: Vec<Patch> = Vec::new();
        self.ranges.clear();
        for (i, (tile, gpu)) in t.tiles.iter().zip(&self.tiles).enumerate() {
            let start = list.len() as u32;
            split(&View { eye, view, corner: tile.corner, step: t.size / (tile.samples - 1) as f32, low: gpu.low, high: gpu.high }, [0, 0], (tile.samples - 1) / PATCH, &mut list);
            if list.len() as u32 > start {
                self.ranges.push((i, start..list.len() as u32));
            }
            queue.write_buffer(&gpu.uniform, 24, bytemuck::bytes_of(&if textured { 0.0f32 } else { 1.0 }));
        }
        list.truncate(MOST);
        self.ranges.iter_mut().for_each(|(_, r)| r.end = r.end.min(MOST as u32));
        self.sea = sea.is_some();
        queue.write_buffer(&self.patches, 0, bytemuck::cast_slice(&list));
        let sheet: Patch = [eye.x, sea.unwrap_or(0.0), eye.z, 60000.0];
        queue.write_buffer(&self.patches, (MOST * size_of::<Patch>()) as u64, bytemuck::bytes_of(&sheet));
        self.ranges.len()
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass, p: &GroundPipelines) {
        pass.set_pipeline(&p.ground);
        pass.set_bind_group(2, &self.layers, &[]);
        pass.set_vertex_buffer(0, self.patches.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for (i, range) in self.ranges.iter().filter(|(_, r)| r.start < r.end) {
            pass.set_bind_group(1, &self.tiles[*i].group, &[]);
            pass.draw_indexed(0..self.count, 0, range.clone());
        }
    }

    pub fn draw_sea(&self, pass: &mut wgpu::RenderPass, p: &GroundPipelines) {
        if self.sea {
            pass.set_pipeline(&p.sea);
            pass.set_vertex_buffer(0, self.patches.slice((MOST * size_of::<Patch>()) as u64..));
            pass.draw(0..4, 0..1);
        }
    }
}

struct View<'a> {
    eye: Vec3,
    view: &'a Mat4,
    corner: Vec2,
    /// World units between two samples
    step: f32,
    low: f32,
    high: f32,
}

/// Divides the square at `at` until each patch is fine enough for its distance.
fn split(v: &View, at: [u32; 2], stride: u32, out: &mut Vec<Patch>) {
    let side = (PATCH * stride) as f32 * v.step;
    let lo = v.corner + Vec2::new(at[0] as f32, at[1] as f32) * v.step;
    let bounds = (Vec3::new(lo.x, v.low, lo.y), Vec3::new(lo.x + side, v.high, lo.y + side));
    if !world::visible(v.view, bounds) {
        return;
    }
    let near = v.eye.clamp(bounds.0, bounds.1).distance(v.eye);
    if stride > 1 && near < side * 2.0 {
        let half = PATCH * stride / 2;
        for (x, z) in [(0, 0), (half, 0), (0, half), (half, half)] {
            split(v, [at[0] + x, at[1] + z], stride / 2, out);
        }
    } else {
        out.push([at[0] as f32, at[1] as f32, stride as f32, 0.0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_cover_a_tile_once_and_get_finer_nearby() {
        let cam = Camera { yaw: 0.0, pitch: 1.5, distance: 900.0, target: Vec3::new(250.0, 0.0, 250.0), radius: 1000.0 };
        let view = cam.view_proj(1.0);
        let eye = Vec3::new(10.0, 5.0, 10.0);
        let v = View { eye, view: &view, corner: Vec2::ZERO, step: 500.0 / 512.0, low: 0.0, high: 1.0 };
        let mut list = Vec::new();
        split(&v, [0, 0], 16, &mut list);
        let area: f32 = list.iter().map(|p| (p[2] * PATCH as f32).powi(2)).sum();
        assert_eq!(area, 512.0 * 512.0);
        assert_eq!(list.iter().find(|p| p[0] == 0.0 && p[1] == 0.0).unwrap()[2], 1.0);
        assert!(list.iter().any(|p| p[2] > 1.0));
    }
}
