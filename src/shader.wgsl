struct Scene {
    view_proj: mat4x4<f32>,
    // w: strength of highlights
    eye: vec4<f32>,
    key: vec4<f32>,
}
struct Mat {
    color: vec4<f32>,
    uv_x: vec4<f32>,
    uv_y: vec4<f32>,
    // x: unlit, y: alpha cutoff, z: has normal map, w: untextured view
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
    return out;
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
    let ntexel = textureSample(normal_tex, samp, v.uv).xy;

    let alpha = texel.a * mat.color.a * v.color.a;
    if (alpha < mat.flags.y) { discard; }
    var base = texel.rgb * to_linear(mat.color.rgb) * to_linear(v.color.rgb);
    if (mat.flags.w > 0.5) { base = vec3<f32>(0.55); }
    if (mat.flags.x > 0.5) { return vec4<f32>(base, alpha); }

    let to_eye = normalize(scene.eye.xyz - v.world);
    var n = normalize(v.normal + vec3<f32>(0.0, 1e-6, 0.0));
    if (dot(n, to_eye) < 0.0 && !front) { n = -n; }
    if (mat.flags.z > 0.5) {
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
    return vec4<f32>(lit, alpha);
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
