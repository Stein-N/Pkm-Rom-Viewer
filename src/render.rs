//! Offscreen wgpu renderer for [`Model`]s. It draws into its own texture,
//! which the UI shows as an image and the probe tool saves as a PNG.

use crate::scene::*;
use anyhow::{Context, Result};
use eframe::wgpu::{self, util::DeviceExt};
use glam::{Mat4, Vec3, camera};
use std::collections::HashMap;

mod ground;
mod world;
pub use world::WorldOptions;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const FORMAT_SRGB: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const MAT_STRIDE: u64 = 256;

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
    /// Radius of the framed object, used to choose clip planes.
    pub radius: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { yaw: 0.45, pitch: 0.2, distance: 4.0, target: Vec3::ZERO, radius: 1.0 }
    }
}

impl Camera {
    pub const FOV: f32 = 0.6;

    pub fn frame((lo, hi): (Vec3, Vec3), aspect: f32) -> Self {
        let radius = ((hi - lo).length() * 0.5).max(1e-3);
        let fit = if aspect < 1.0 { aspect } else { 1.0 };
        let distance = radius / (Self::FOV * 0.5).sin() / fit * 0.92;
        // Look down on flat scenes such as maps.
        let flat = (hi.y - lo.y) < 0.35 * (hi.x - lo.x).max(hi.z - lo.z);
        let pitch = if flat { 0.7 } else { 0.2 };
        Self { distance, target: (lo + hi) * 0.5, radius, pitch, ..Default::default() }
    }
    fn forward(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        -Vec3::new(sy * cp, sp, cy * cp)
    }
    pub fn eye(&self) -> Vec3 {
        self.target - self.forward() * self.distance
    }
    fn view_proj(&self, aspect: f32) -> Mat4 {
        let far = self.distance + self.radius * 20.0;
        let near = (self.distance * 0.01).max(far * 1e-5);
        camera::rh::proj::directx::perspective(Self::FOV, aspect, near, far)
            * camera::rh::view::look_at_mat4(self.eye(), self.target, Vec3::Y)
    }
    /// Position in the image, from 0 to 1, of a point in front of the camera.
    pub fn project(&self, p: Vec3, aspect: f32) -> Option<[f32; 2]> {
        let c = self.view_proj(aspect) * p.extend(1.0);
        (c.w > 0.0).then(|| [c.x / c.w * 0.5 + 0.5, 0.5 - c.y / c.w * 0.5])
    }
    /// Moves the target along the view plane; `delta` is in viewport heights.
    pub fn pan(&mut self, delta: [f32; 2]) {
        let f = self.forward();
        let right = f.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(f);
        let k = 2.0 * self.distance * (Self::FOV * 0.5).tan();
        self.target += (up * delta[1] - right * delta[0]) * k;
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct ViewOptions {
    pub textures: bool,
    pub wireframe: bool,
    pub skeleton: bool,
    pub grid: bool,
    pub background: [f32; 3],
}
impl Default for ViewOptions {
    fn default() -> Self {
        Self { textures: true, wireframe: false, skeleton: false, grid: true, background: [0.012, 0.013, 0.018] }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SceneUniform {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    key: [f32; 4],
    fog: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MatUniform {
    color: [f32; 4],
    uv_x: [f32; 4],
    uv_y: [f32; 4],
    flags: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LineVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

struct Target {
    size: [u32; 2],
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
    msaa: wgpu::TextureView,
    depth: wgpu::TextureView,
}

struct GpuModel {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    wire_indices: wgpu::Buffer,
    materials: wgpu::Buffer,
    palette: wgpu::Buffer,
    palette_len: usize,
    scene_group: wgpu::BindGroup,
    mat_group: wgpu::BindGroup,
    views: Vec<wgpu::TextureView>,
    /// (material, texture) -> bind group
    groups: HashMap<(usize, Option<usize>), wgpu::BindGroup>,
}

pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene_layout: wgpu::BindGroupLayout,
    mat_layout: wgpu::BindGroupLayout,
    tex_layout: wgpu::BindGroupLayout,
    pipelines: HashMap<(bool, Cull), wgpu::RenderPipeline>,
    /// The same for models in many places
    prop_pipelines: HashMap<(bool, Cull), wgpu::RenderPipeline>,
    ground: Option<ground::GroundPipelines>,
    wire: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    overlay: wgpu::RenderPipeline,
    scene: wgpu::Buffer,
    samplers: HashMap<([Wrap; 2], bool), wgpu::Sampler>,
    white: wgpu::TextureView,
    target: Option<Target>,
    model: Option<GpuModel>,
    world: Option<world::GpuWorld>,
}

const VERTEX_ATTRS: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4, 4 => Uint32x4, 5 => Float32x4
];
const SPOT_ATTRS: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![6 => Float32x4, 7 => Float32x4, 8 => Float32x4];
const LINE_ATTRS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4];

impl Renderer {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let buffer = |binding, ty, visibility, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: dynamic, min_binding_size: None },
            count: None,
        };
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries })
        };
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let uniform = wgpu::BufferBindingType::Uniform;
        let storage = wgpu::BufferBindingType::Storage { read_only: true };
        let scene_layout = layout(&[
            buffer(0, uniform, both, false),
            buffer(1, storage, wgpu::ShaderStages::VERTEX, false),
        ]);
        let mat_layout = layout(&[buffer(0, uniform, both, true)]);
        let image = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let tex_layout = layout(&[
            image(0),
            image(1),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ]);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&scene_layout), Some(&mat_layout), Some(&tex_layout)],
            immediate_size: 0,
        });

        struct Spec<'a> {
            vs: &'a str,
            fs: &'a str,
            topology: wgpu::PrimitiveTopology,
            blend: bool,
            write: bool,
            compare: wgpu::CompareFunction,
            cull: Cull,
            bias: i32,
        }
        let make = |s: Spec| {
            let line = s.vs == "vs_line";
            let buffers = [
                Some(wgpu::VertexBufferLayout {
                    array_stride: if line { size_of::<LineVertex>() } else { size_of::<Vertex>() } as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: if line { &LINE_ATTRS } else { &VERTEX_ATTRS },
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<world::Spot>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &SPOT_ATTRS,
                }),
            ];
            let buffers = if s.vs == "vs_prop" { &buffers[..] } else { &buffers[..1] };
            // Destination alpha stays 1 so the UI never shows through.
            let blend = wgpu::BlendState {
                color: wgpu::BlendState::ALPHA_BLENDING.color,
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(s.fs),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(s.vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology: s.topology,
                    cull_mode: match s.cull {
                        Cull::None => None,
                        Cull::Back => Some(wgpu::Face::Back),
                        Cull::Front => Some(wgpu::Face::Front),
                    },
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(s.write),
                    depth_compare: Some(s.compare),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: s.bias, ..Default::default() },
                }),
                multisample: wgpu::MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(s.fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT_SRGB,
                        blend: s.blend.then_some(blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        use wgpu::{CompareFunction as Cmp, PrimitiveTopology as Topo};
        let (mut pipelines, mut prop_pipelines) = (HashMap::new(), HashMap::new());
        for blend in [false, true] {
            for cull in [Cull::None, Cull::Back, Cull::Front] {
                for (vs, list) in [("vs", &mut pipelines), ("vs_prop", &mut prop_pipelines)] {
                    let spec = Spec {
                        vs, fs: "fs", topology: Topo::TriangleList,
                        blend, write: !blend, compare: Cmp::LessEqual, cull, bias: 0,
                    };
                    list.insert((blend, cull), make(spec));
                }
            }
        }
        let line = |vs, fs, compare| Spec {
            vs, fs, topology: Topo::LineList,
            blend: true, write: false, compare, cull: Cull::None, bias: 0,
        };
        let wire = make(line("vs", "fs_wire", Cmp::LessEqual));
        let lines = make(line("vs_line", "fs_line", Cmp::Less));
        let overlay = make(line("vs_line", "fs_line", Cmp::Always));

        let mut samplers = HashMap::new();
        for u in [Wrap::Repeat, Wrap::Mirror, Wrap::Clamp] {
            for v in [Wrap::Repeat, Wrap::Mirror, Wrap::Clamp] {
                for nearest in [false, true] {
                    let mode = |w| match w {
                        Wrap::Repeat => wgpu::AddressMode::Repeat,
                        Wrap::Mirror => wgpu::AddressMode::MirrorRepeat,
                        Wrap::Clamp => wgpu::AddressMode::ClampToEdge,
                    };
                    let s = device.create_sampler(&wgpu::SamplerDescriptor {
                        address_mode_u: mode(u),
                        address_mode_v: mode(v),
                        mag_filter: if nearest { wgpu::FilterMode::Nearest } else { wgpu::FilterMode::Linear },
                        min_filter: wgpu::FilterMode::Linear,
                        mipmap_filter: wgpu::MipmapFilterMode::Linear,
                        anisotropy_clamp: if nearest { 1 } else { 8 },
                        ..Default::default()
                    });
                    samplers.insert(([u, v], nearest), s);
                }
            }
        }
        let scene = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene"),
            size: size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let white = upload(&device, &queue, &[255; 4], 1, 1, true);
        Self {
            device, queue, scene_layout, mat_layout, tex_layout, pipelines, prop_pipelines, ground: None, wire, lines, overlay,
            scene, samplers, white, target: None, model: None, world: None,
        }
    }

    /// Uploads a model; it stays current until the next call.
    pub fn set_model(&mut self, model: Option<&Model>) {
        self.model = model.map(|m| self.upload_model(m));
    }

    fn upload_model(&self, m: &Model) -> GpuModel {
        let init = |usage, contents: &[u8]| {
            // Zero-sized buffers are invalid.
            let contents = if contents.is_empty() { &[0u8; 128][..] } else { contents };
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents, usage })
        };
        let palette_len = m.resolve(&m.rest_pose()).palette.len().max(1);
        let palette = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("palette"),
            size: palette_len as u64 * 64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let materials = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("materials"),
            size: m.materials.len().max(1) as u64 * MAT_STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (scene_group, mat_group) = (self.scene_group(&palette), self.mat_group(&materials));
        let normals: Vec<usize> = m.materials.iter().filter_map(|m| m.normal_map).collect();
        let views = m
            .textures
            .iter()
            .enumerate()
            .map(|(i, t)| upload(&self.device, &self.queue, &t.rgba, t.width, t.height, !normals.contains(&i)))
            .collect();
        GpuModel {
            vertices: init(wgpu::BufferUsages::VERTEX, bytemuck::cast_slice(&m.vertices)),
            indices: init(wgpu::BufferUsages::INDEX, bytemuck::cast_slice(&m.indices)),
            wire_indices: wire_buffer(&self.device, &m.indices),
            materials,
            palette,
            palette_len,
            scene_group,
            mat_group,
            views,
            groups: HashMap::new(),
        }
    }

    fn scene_group(&self, palette: &wgpu::Buffer) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.scene_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.scene.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: palette.as_entire_binding() },
            ],
        })
    }

    fn mat_group(&self, materials: &wgpu::Buffer) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.mat_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: materials,
                    offset: 0,
                    size: wgpu::BufferSize::new(size_of::<MatUniform>() as u64),
                }),
            }],
        })
    }

    fn ensure_target(&mut self, size: [u32; 2]) -> bool {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return false;
        }
        let make = |format, samples, usage| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("viewport"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: if format == FORMAT { &[FORMAT_SRGB] } else { &[] },
            })
        };
        let rt = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let output = make(FORMAT, 1, rt | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC);
        self.target = Some(Target {
            size,
            output_view: output.create_view(&Default::default()),
            output,
            msaa: make(FORMAT_SRGB, SAMPLES, rt).create_view(&Default::default()),
            depth: make(DEPTH, SAMPLES, rt).create_view(&Default::default()),
        });
        true
    }

    /// Draws the current model. Returns the image and whether it was recreated.
    pub fn render(
        &mut self, model: &Model, pose: &Pose, camera: &Camera, opts: &ViewOptions, size: [u32; 2],
    ) -> (&wgpu::TextureView, bool) {
        let size = size.map(|s| s.clamp(1, 8192));
        let recreated = self.ensure_target(size);
        let resolved = model.resolve(pose);
        let aspect = size[0] as f32 / size[1] as f32;
        let eye = camera.eye();
        // Key light follows the camera, slightly above and to the left.
        let f = camera.forward();
        let right = f.cross(Vec3::Y).normalize_or(Vec3::X);
        let key = (-f * 0.9 - right * 0.45 + Vec3::Y * 0.8).normalize();
        let scene = SceneUniform {
            view_proj: camera.view_proj(aspect).to_cols_array_2d(),
            eye: eye.extend(1.0).to_array(),
            key: key.extend(0.0).to_array(),
            fog: [0.0; 4],
        };
        self.queue.write_buffer(&self.scene, 0, bytemuck::bytes_of(&scene));

        let Some(gpu) = self.model.as_mut() else {
            return (&self.target.as_ref().unwrap().output_view, recreated);
        };
        let palette: Vec<[[f32; 4]; 4]> =
            resolved.palette.iter().take(gpu.palette_len).map(|m| m.to_cols_array_2d()).collect();
        if !palette.is_empty() {
            self.queue.write_buffer(&gpu.palette, 0, bytemuck::cast_slice(&palette));
        }
        let mut mats = vec![0u8; model.materials.len() * MAT_STRIDE as usize];
        for (i, m) in model.materials.iter().enumerate() {
            let u = material_uniform(m, pose.color[i], &pose.uv[i], gpu.views.len(), opts.textures);
            let at = i * MAT_STRIDE as usize;
            mats[at..at + size_of::<MatUniform>()].copy_from_slice(bytemuck::bytes_of(&u));
        }
        self.queue.write_buffer(&gpu.materials, 0, &mats);

        // Texture animations switch bind groups, so create them on demand.
        for (i, m) in model.materials.iter().enumerate() {
            let tex = pose.texture[i].filter(|t| *t < gpu.views.len());
            gpu.groups.entry((i, tex)).or_insert_with(|| {
                let view = |t: Option<usize>| t.and_then(|t| gpu.views.get(t)).unwrap_or(&self.white);
                let sampler = &self.samplers[&(m.wrap, m.pixelated)];
                texture_group(&self.device, &self.tex_layout, view(tex), view(m.normal_map), sampler)
            });
        }

        let (mut grid, mut bones) = (Vec::new(), Vec::new());
        if opts.grid {
            grid_lines(camera.radius, &mut grid);
        }
        if opts.skeleton {
            for [a, b] in &resolved.bones {
                bones.push(LineVertex { pos: a.to_array(), color: [1.0, 0.45, 0.05, 1.0] });
                bones.push(LineVertex { pos: b.to_array(), color: [1.0, 0.85, 0.3, 1.0] });
            }
        }
        let line_buffer = |v: &[LineVertex]| {
            (!v.is_empty()).then(|| {
                self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::cast_slice(v),
                    usage: wgpu::BufferUsages::VERTEX,
                })
            })
        };
        let (grid_buf, bone_buf) = (line_buffer(&grid), line_buffer(&bones));

        let t = self.target.as_ref().unwrap();
        let resolve = t.output.create_view(&wgpu::TextureViewDescriptor { format: Some(FORMAT_SRGB), ..Default::default() });
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = begin_pass(&mut enc, t, &resolve, opts.background);
            let default_group = gpu.groups.values().next();
            pass.set_bind_group(0, &gpu.scene_group, &[]);
            pass.set_bind_group(1, &gpu.mat_group, &[0]);
            if let Some(g) = default_group {
                pass.set_bind_group(2, g, &[]);
            }
            pass.set_vertex_buffer(0, gpu.vertices.slice(..));
            pass.set_index_buffer(gpu.indices.slice(..), wgpu::IndexFormat::Uint32);
            for blend in [false, true] {
                for (i, mesh) in model.meshes.iter().enumerate() {
                    let m = &model.materials[mesh.material];
                    // Fading materials need blending even if normally opaque.
                    let blended = m.alpha == Alpha::Blend || pose.color[mesh.material][3] < 0.99;
                    if blended != blend || !pose.mesh_visible[i] || mesh.indices.is_empty() {
                        continue;
                    }
                    let tex = pose.texture[mesh.material].filter(|t| *t < gpu.views.len());
                    pass.set_pipeline(&self.pipelines[&(blend, m.cull)]);
                    pass.set_bind_group(1, &gpu.mat_group, &[(mesh.material as u64 * MAT_STRIDE) as u32]);
                    pass.set_bind_group(2, &gpu.groups[&(mesh.material, tex)], &[]);
                    pass.draw_indexed(mesh.indices.clone(), 0, 0..1);
                }
                if let (false, Some(b)) = (blend, &grid_buf) {
                    pass.set_pipeline(&self.lines);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..grid.len() as u32, 0..1);
                    pass.set_vertex_buffer(0, gpu.vertices.slice(..));
                }
            }
            if opts.wireframe {
                pass.set_pipeline(&self.wire);
                pass.set_index_buffer(gpu.wire_indices.slice(..), wgpu::IndexFormat::Uint32);
                for (i, mesh) in model.meshes.iter().enumerate() {
                    if pose.mesh_visible[i] && !mesh.indices.is_empty() {
                        pass.draw_indexed(mesh.indices.start * 2..mesh.indices.end * 2, 0, 0..1);
                    }
                }
            }
            if let Some(b) = &bone_buf {
                pass.set_pipeline(&self.overlay);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.draw(0..bones.len() as u32, 0..1);
            }
        }
        self.queue.submit([enc.finish()]);
        (&self.target.as_ref().unwrap().output_view, recreated)
    }

    /// Reads the last rendered image back to the CPU.
    pub fn read_back(&self) -> Result<image::RgbaImage> {
        let t = self.target.as_ref().context("nothing rendered yet")?;
        let [w, h] = t.size;
        let stride = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (stride * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            t.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
            },
            t.output.size(),
        );
        self.queue.submit([enc.finish()]);
        buf.map_async(wgpu::MapMode::Read, .., |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely())?;
        let data = buf.get_mapped_range(..)?;
        let px = data.chunks_exact(stride as usize).flat_map(|r| &r[..w as usize * 4]).copied().collect();
        image::RgbaImage::from_raw(w, h, px).context("image size mismatch")
    }
}

fn material_uniform(m: &Material, color: [f32; 4], uv: &UvTransform, textures: usize, textured: bool) -> MatUniform {
    let cutoff = match m.alpha {
        Alpha::Opaque => -1.0,
        Alpha::Mask => 0.5,
        Alpha::Blend => 0.004,
    };
    let on = |b: bool| if b { 1.0 } else { 0.0 };
    let second = m.second.filter(|(t, _)| *t < textures);
    let scale = second.map_or([1.0; 2], |s| s.1);
    let extra = if second.is_some() { 2.0 } else { on(m.normal_map.is_some_and(|n| n < textures)) };
    MatUniform {
        color,
        uv_x: [uv.x[0], uv.x[1], uv.x[2], scale[0]],
        uv_y: [uv.y[0], uv.y[1], uv.y[2], scale[1]],
        flags: [on(m.unlit && textured), cutoff, extra, on(!textured)],
    }
}

fn texture_group(
    device: &wgpu::Device, layout: &wgpu::BindGroupLayout, color: &wgpu::TextureView, normal: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            entry(0, wgpu::BindingResource::TextureView(color)),
            entry(1, wgpu::BindingResource::TextureView(normal)),
            entry(2, wgpu::BindingResource::Sampler(sampler)),
        ],
    })
}

fn begin_pass<'e>(
    enc: &'e mut wgpu::CommandEncoder, t: &Target, resolve: &wgpu::TextureView, background: [f32; 3],
) -> wgpu::RenderPass<'e> {
    let [r, g, b] = background.map(f64::from);
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("viewport"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &t.msaa,
            depth_slice: None,
            resolve_target: Some(resolve),
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                store: wgpu::StoreOp::Discard,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &t.depth,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

fn grid_lines(radius: f32, out: &mut Vec<LineVertex>) {
    // Snap the cell size to 1, 2 or 5 times a power of ten.
    let raw = radius / 2.5;
    let mag = 10f32.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * mag).find(|s| *s >= raw).unwrap_or(mag);
    let n = 10;
    let ext = step * n as f32;
    for i in -n..=n {
        let p = i as f32 * step;
        let a = if i == 0 { 0.35 } else { 0.13 };
        let color = [0.55, 0.60, 0.72, a];
        for (s, e) in [([p, 0.0, -ext], [p, 0.0, ext]), ([-ext, 0.0, p], [ext, 0.0, p])] {
            out.push(LineVertex { pos: s, color });
            out.push(LineVertex { pos: e, color });
        }
    }
}

/// The three edges of every triangle as lines
fn wire_buffer(device: &wgpu::Device, indices: &[u32]) -> wgpu::Buffer {
    let mut lines: Vec<u32> = indices.as_chunks::<3>().0.iter().flat_map(|t| [t[0], t[1], t[1], t[2], t[2], t[0]]).collect();
    if lines.is_empty() {
        // Zero-sized buffers are invalid.
        lines.push(0);
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("wire"), contents: bytemuck::cast_slice(&lines), usage: wgpu::BufferUsages::INDEX })
}

fn upload(device: &wgpu::Device, queue: &wgpu::Queue, rgba: &[u8], w: u32, h: u32, srgb: bool) -> wgpu::TextureView {
    let levels = 32 - w.max(h).max(1).leading_zeros();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if srgb { FORMAT_SRGB } else { FORMAT },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let (mut data, mut w, mut h) = (std::borrow::Cow::Borrowed(rgba), w, h);
    for level in 0..levels {
        if level > 0 {
            data = halve(&data, w, h).into();
            (w, h) = ((w / 2).max(1), (h / 2).max(1));
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { mip_level: level, ..tex.as_image_copy() },
            &data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
    }
    tex.create_view(&Default::default())
}

/// Half-size box filter; colors are weighted by alpha to avoid dark fringes.
fn halve(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            let mut plain = [0u32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = ((2 * x + dx).min(w - 1), (2 * y + dy).min(h - 1));
                let p = &src[((sy * w + sx) * 4) as usize..][..4];
                for c in 0..3 {
                    sum[c] += p[c] as u32 * p[3] as u32;
                    plain[c] += p[c] as u32;
                }
                sum[3] += p[3] as u32;
            }
            for c in 0..3 {
                out.push(if sum[3] > 0 { sum[c] / sum[3] } else { plain[c] / 4 } as u8);
            }
            out.push((sum[3] / 4) as u8);
        }
    }
    out
}

/// Creates a GPU device without a window, for the probe tool and tests.
pub fn headless() -> Result<Renderer> {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance.request_adapter(&Default::default()).await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor { required_limits: adapter.limits(), ..Default::default() })
            .await?;
        Ok(Renderer::new(device, queue))
    })
}
