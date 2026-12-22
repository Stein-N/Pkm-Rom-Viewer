struct Scene {
    view_proj: mat4x4<f32>,
    // w: strength of highlights
    eye: vec4<f32>,
    // w: density of the fog
    key: vec4<f32>,
    fog: vec4<f32>,
}
struct Mat {
    color: vec4<f32>,
    uv_x: vec4<f32>,
    uv_y: vec4<f32>,
    // x: unlit, y: alpha cutoff, z: 1 with a normal map or 2 with a second
    // color texture scaled by the last numbers of `uv_x` and `uv_y`,
    // w: untextured view
    flags: vec4<f32>,
}
@group(0) @binding(0) var<uniform> scene: Scene;
@group(0) @binding(1) var<storage, read> palette: array<mat4x4<f32>>;
@group(1) @binding(0) var<uniform> mat: Mat;
@group(2) @binding(0) var tex: texture_2d<f32>;
@group(2) @binding(1) var normal_tex: texture_2d<f32>;
@group(2) @binding(2) var samp: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) joints: vec4<u32>,
    @location(5) weights: vec4<f32>,
}
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    // Share of the second texture
    @location(4) share: f32,
}

@vertex
fn vs(v: VsIn) -> VsOut {
    let m = palette[v.joints.x] * v.weights.x + palette[v.joints.y] * v.weights.y
          + palette[v.joints.z] * v.weights.z + palette[v.joints.w] * v.weights.w;
    let world = m * vec4<f32>(v.pos, 1.0);
    var out: VsOut;
    out.clip = scene.view_proj * vec4<f32>(world.xyz, 1.0);
    out.world = world.xyz;
    out.normal = (m * vec4<f32>(v.normal, 0.0)).xyz;
    let uv = vec3<f32>(v.uv, 1.0);
    out.uv = vec2<f32>(dot(mat.uv_x.xyz, uv), dot(mat.uv_y.xyz, uv));
    out.color = v.color;
    out.share = 0.0;
    return out;
}

// Models that stand in many places; the rows of their matrix are instance data.
@vertex
fn vs_prop(v: VsIn, @location(6) r0: vec4<f32>, @location(7) r1: vec4<f32>, @location(8) r2: vec4<f32>) -> VsOut {
    let pos = vec4<f32>(v.pos, 1.0);
    let nor = vec4<f32>(v.normal, 0.0);
    var out: VsOut;
    out.world = vec3<f32>(dot(r0, pos), dot(r1, pos), dot(r2, pos));
    out.clip = scene.view_proj * vec4<f32>(out.world, 1.0);
    out.normal = vec3<f32>(dot(r0, nor), dot(r1, nor), dot(r2, nor));
    let uv = vec3<f32>(v.uv, 1.0);
    out.uv = vec2<f32>(dot(mat.uv_x.xyz, uv), dot(mat.uv_y.xyz, uv));
    out.color = v.color;
    out.share = f32(v.joints.x) / 255.0;
    return out;
}

fn foggy(c: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let d = distance(scene.eye.xyz, world) * scene.key.w;
    return mix(scene.fog.rgb, c, exp(-d * d));
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

@fragment
fn fs(v: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Derivatives must be taken before any discard.
    let dpx = dpdx(v.world);
    let dpy = dpdy(v.world);
    let duv1 = dpdx(v.uv);
    let duv2 = dpdy(v.uv);
    let texel = textureSample(tex, samp, v.uv);
    let other = textureSample(normal_tex, samp, v.uv * vec2<f32>(mat.uv_x.w, mat.uv_y.w));
    let ntexel = other.xy;

    let alpha = texel.a * mat.color.a * v.color.a;
    if (alpha < mat.flags.y) { discard; }
    let color = select(texel.rgb, mix(texel.rgb, other.rgb, v.share), mat.flags.z > 1.5);
    var base = color * to_linear(mat.color.rgb) * to_linear(v.color.rgb);
    if (mat.flags.w > 0.5) { base = vec3<f32>(0.55); }
    if (mat.flags.x > 0.5) { return vec4<f32>(foggy(base, v.world), alpha); }

    let to_eye = normalize(scene.eye.xyz - v.world);
    var n = normalize(v.normal + vec3<f32>(0.0, 1e-6, 0.0));
    if (dot(n, to_eye) < 0.0 && !front) { n = -n; }
    if (mat.flags.z > 0.5 && mat.flags.z < 1.5) {
        let p1 = cross(dpy, n);
        let p2 = cross(n, dpx);
        let t = p1 * duv1.x + p2 * duv2.x;
        let b = p1 * duv1.y + p2 * duv2.y;
        let scale = max(dot(t, t), dot(b, b));
        if (scale > 1e-20) {
            let k = inverseSqrt(scale);
            let xy = ntexel * 2.0 - 1.0;
            let z = sqrt(max(0.0, 1.0 - dot(xy, xy)));
            // Green points up in the engine, V points down here.
            n = normalize(t * k * xy.x - b * k * xy.y + n * z);
        }
    }
    let wrap = clamp((dot(n, scene.key.xyz) + 0.35) / 1.35, 0.0, 1.0);
    let sky = mix(vec3<f32>(0.30, 0.29, 0.31), vec3<f32>(0.50, 0.53, 0.58), n.y * 0.5 + 0.5);
    let h = normalize(scene.key.xyz + to_eye);
    let spec = pow(max(dot(n, h), 0.0), 40.0) * 0.06;
    let rim = pow(1.0 - max(dot(n, to_eye), 0.0), 4.0) * 0.10;
    let lit = base * (sky + wrap * vec3<f32>(0.78, 0.76, 0.72)) + (spec + rim * sky) * scene.eye.w;
    return vec4<f32>(foggy(lit, v.world), alpha);
}

@fragment
fn fs_wire() -> @location(0) vec4<f32> {
    return vec4<f32>(0.02, 0.02, 0.03, 0.55);
}

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
}
@vertex
fn vs_line(@location(0) pos: vec3<f32>, @location(1) color: vec4<f32>) -> LineOut {
    var out: LineOut;
    out.clip = scene.view_proj * vec4<f32>(pos, 1.0);
    out.color = color;
    return out;
}
@fragment
fn fs_line(v: LineOut) -> @location(0) vec4<f32> {
    return v.color;
}

// ---- Terrain ---------------------------------------------------------------

struct Tile {
    // corner x and z, edge length, height of the largest value
    place: vec4<f32>,
    // samples per side, blend pixels per side, untextured view, unused
    size: vec4<f32>,
}
@group(1) @binding(0) var<uniform> tile: Tile;
@group(1) @binding(1) var heights: texture_2d<u32>;
@group(1) @binding(2) var blend: texture_2d<u32>;
@group(2) @binding(0) var layers: texture_2d_array<f32>;
@group(2) @binding(1) var layer_samp: sampler;
@group(2) @binding(2) var<storage, read> repeats: array<f32>;

fn height_at(p: vec2<i32>) -> f32 {
    let n = i32(tile.size.x) - 1;
    let q = clamp(p, vec2<i32>(0), vec2<i32>(n));
    return f32(textureLoad(heights, q, 0).x) / 65535.0 * tile.place.w;
}

struct GroundOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) texel: vec2<f32>,
}

const PATCH = 32u;

// A patch of 32 x 32 squares with a skirt that hides gaps between levels.
@vertex
fn vs_ground(@builtin(vertex_index) index: u32, @location(0) spot: vec4<f32>) -> GroundOut {
    let row = PATCH + 3u;
    let raw = vec2<i32>(i32(index % row), i32(index / row)) - 1;
    let cell = clamp(raw, vec2<i32>(0), vec2<i32>(i32(PATCH)));
    let stride = i32(spot.z);
    let p = vec2<i32>(spot.xy) + cell * stride;
    let step = tile.place.z / (tile.size.x - 1.0);
    let dx = height_at(p + vec2<i32>(stride, 0)) - height_at(p - vec2<i32>(stride, 0));
    let dz = height_at(p + vec2<i32>(0, stride)) - height_at(p - vec2<i32>(0, stride));
    var y = height_at(p);
    if (any(raw != cell)) { y -= f32(stride) * step * 1.5; }
    var out: GroundOut;
    out.world = vec3<f32>(tile.place.x + f32(p.x) * step, y, tile.place.y + f32(p.y) * step);
    out.clip = scene.view_proj * vec4<f32>(out.world, 1.0);
    out.normal = normalize(vec3<f32>(-dx, 2.0 * f32(stride) * step, -dz));
    out.texel = vec2<f32>(p) / (tile.size.x - 1.0) * tile.size.y;
    return out;
}

@fragment
fn fs_ground(v: GroundOut) -> @location(0) vec4<f32> {
    let dx = dpdx(v.world.xz);
    let dy = dpdy(v.world.xz);
    var base = vec3<f32>(0.0);
    let p = v.texel - 0.5;
    let f = fract(p);
    let last = vec2<i32>(i32(tile.size.y) - 1);
    // Layer numbers cannot be filtered, so blend the colors of four pixels.
    for (var i = 0; i < 4; i++) {
        let o = vec2<i32>(i & 1, i >> 1);
        let w = select(1.0 - f.x, f.x, o.x == 1) * select(1.0 - f.y, f.y, o.y == 1);
        if (w < 0.02) { continue; }
        let b = textureLoad(blend, clamp(vec2<i32>(floor(p)) + o, vec2<i32>(0), last), 0);
        // Two layer numbers, then the share of each
        let k = f32(b.w) / 255.0;
        if (k > 0.01) {
            let r = 1.0 / repeats[b.y];
            base += w * k * textureSampleGrad(layers, layer_samp, v.world.xz * r, b.y, dx * r, dy * r).rgb;
        }
        if (k < 0.99) {
            let r = 1.0 / repeats[b.x];
            base += w * (1.0 - k) * textureSampleGrad(layers, layer_samp, v.world.xz * r, b.x, dx * r, dy * r).rgb;
        }
    }
    if (tile.size.z > 0.5) { base = vec3<f32>(0.55); }
    let n = normalize(v.normal);
    let wrap = clamp((dot(n, scene.key.xyz) + 0.35) / 1.35, 0.0, 1.0);
    let sky = mix(vec3<f32>(0.30, 0.29, 0.31), vec3<f32>(0.50, 0.53, 0.58), n.y * 0.5 + 0.5);
    return vec4<f32>(foggy(base * (sky + wrap * vec3<f32>(0.78, 0.76, 0.72)), v.world), 1.0);
}

// The sea: a large sheet around the point below the camera.
@vertex
fn vs_sea(@builtin(vertex_index) i: u32, @location(0) spot: vec4<f32>) -> LineOut {
    let corner = vec2<f32>(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
    let world = vec3<f32>(spot.x + corner.x * spot.w, spot.y, spot.z + corner.y * spot.w);
    var out: LineOut;
    out.clip = scene.view_proj * vec4<f32>(world, 1.0);
    out.color = vec4<f32>(world, 1.0);
    return out;
}
@fragment
fn fs_sea(v: LineOut) -> @location(0) vec4<f32> {
    let to_eye = normalize(scene.eye.xyz - v.color.xyz);
    let glance = pow(1.0 - max(to_eye.y, 0.0), 3.0);
    let c = mix(vec3<f32>(0.012, 0.11, 0.22), vec3<f32>(0.22, 0.42, 0.58), glance);
    return vec4<f32>(foggy(c, v.color.xyz), 0.88);
}
