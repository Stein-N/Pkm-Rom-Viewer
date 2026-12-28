//! Turns the many shaders of these games into plain materials. What the game
//! mixes from several textures is baked into one.

use crate::scene::*;
use crate::switch::bntx::{decode_srgb, encode_srgb};
use std::collections::HashMap;

/// Longest side of a baked texture
const LIMIT: u32 = 2048;

pub struct Slot<'a> {
    pub slot: &'a str,
    pub texture: &'a str,
    pub wrap: [Wrap; 2],
}

/// `Placement::tool` of pictures that are baked for their place at rest
pub const BAKED: u8 = 1;
/// The same in Sword and Shield, where the base offset comes after the scale
pub const BAKED_LATE: u8 = 2;

/// A material as the file describes it
#[derive(Default)]
pub struct Surface<'a> {
    /// From Sword and Shield
    pub late: bool,
    pub name: &'a str,
    pub shader: &'a str,
    pub slots: Vec<Slot<'a>>,
    pub values: HashMap<&'a str, f32>,
    pub colors: HashMap<&'a str, [f32; 3]>,
}

impl<'a> Surface<'a> {
    fn value(&self, name: &str, default: f32) -> f32 {
        self.values.get(name).copied().unwrap_or(default)
    }
    fn on(&self, name: &str) -> bool {
        self.value(name, 0.0) != 0.0
    }
    fn color(&self, name: &str) -> [f32; 3] {
        self.colors.get(name).copied().unwrap_or([1.0; 3])
    }
    fn slot(&self, names: &[&str]) -> Option<&Slot<'a>> {
        names.iter().find_map(|n| self.slots.iter().find(|s| s.slot == *n))
    }
}

/// A texture that is so smooth that its values at the vertices are enough
struct Smooth {
    image: Texture,
    wrap: [Wrap; 2],
    uv: usize,
}

/// Colors of the vertices of a layer. A material of the viewer has only one
/// set of texture coordinates, so textures with others end up here.
#[derive(Default)]
pub struct Tint {
    /// Vertex colors hold shading. Otherwise they only control effects.
    shade: bool,
    /// The layer fades where the vertices are opaque.
    fade: bool,
    color: Option<Smooth>,
    /// Alpha of this texture hides the layer
    mask: Option<Smooth>,
    /// Average of a texture whose details do not matter
    mean: Option<[f32; 3]>,
}

impl Tint {
    /// `uv` returns a set of texture coordinates.
    pub fn apply(&self, c: [f32; 4], uv: impl Fn(usize) -> [f32; 2]) -> [f32; 4] {
        let look = |s: &Smooth| Unit { image: &s.image, wrap: s.wrap, uv: UvTransform::default() }.color(uv(s.uv));
        // Without the light of the game, the darkest corners would be black.
        let lit = |v: f32| encode_srgb(0.25 + 0.75 * v) as f32 / 255.0;
        let mut out = if self.shade { [lit(c[0]), lit(c[1]), lit(c[2]), 1.0] } else { [1.0; 4] };
        let color = self.color.as_ref().map(|s| look(s)).map(|c| [c[0], c[1], c[2]]).or(self.mean);
        if let Some(c) = color {
            (0..3).for_each(|k| out[k] *= encode_srgb(c[k]) as f32 / 255.0);
        }
        if self.fade {
            out[3] = 1.0 - c[3];
        }
        if let Some(m) = &self.mask {
            out[3] *= look(m)[3];
        }
        out
    }
}

/// Average color in linear light, of the opaque part
fn mean(t: &Texture) -> [f32; 3] {
    let step = (t.rgba.len() / 4 / 1024).max(1);
    let mut sum = [0.0; 4];
    for p in t.rgba.as_chunks::<4>().0.iter().step_by(step) {
        (0..3).for_each(|k| sum[k] += decode_srgb(p[k]));
        sum[3] += 1.0;
    }
    std::array::from_fn(|k| sum[k] / f32::max(sum[3], 1.0))
}

pub struct Layer {
    pub material: Material,
    pub textures: Vec<Texture>,
    /// Set of texture coordinates
    pub uv: usize,
    pub tint: Tint,
}

/// Slots with the main color in the order of preference
const COLOR: [&str; 20] = [
    "Col0Tex", "L0ColTex", "BaseColor0", "Texture01", "TextureMap01", "GroundTex01", "GrassTex01", "CliffTex01", "Rock_tex",
    "Ground00Tex01", "Tex01WRAP", "Tex01CLAMP", "Tex01MIRROR", "ColorMap", "WaterNetTex01", "BaseColor1", "Tex02WRAP", "SkyMap",
    "AddTexWRAP", "MaskTexWRAP",
];
/// Other slots that take part in fields
const FIELD: [&str; 14] = [
    "green_hikari", "alpha01", "Texture02", "BlendTex", "BorderTex", "GrassTex01", "GroundTex01", "TextureMap01", "BaseColor1",
    "LayerMaskMap", "EmissionMap", "Texture01", "Mask0Texture", "Col0ColChangeTex",
];
/// The game computes water from waves and depth, not from a picture.
pub const WATER: [f32; 4] = [0.13, 0.45, 0.62, 0.85];
const OVER: [&str; 2] = ["LyCol0Tex", "L1ColTex"];
const NORMAL: [&str; 3] = ["NormalMapTex", "NormalMap", "NormalMap0"];

/// Textures that `layers` wants to have
pub fn needed<'a>(s: &Surface<'a>) -> Vec<&'a str> {
    let extra = s.slots.iter().filter(|s| FIELD.contains(&s.slot));
    [s.slot(&COLOR), s.slot(&OVER), s.slot(&NORMAL)].into_iter().flatten().chain(extra).map(|s| s.texture).collect()
}

/// Scale and offset of a texture. Every family of shaders has its own names.
pub fn placement(value: &dyn Fn(&str) -> Option<f32>, layer: usize, late: bool) -> Placement {
    let names: &[[&str; 7]] = match layer {
        0 => &[
            ["ColorUVScaleU", "ColorUVScaleV", "ColorUVRotate", "ColorUVTranslateU", "ColorUVTranslateV", "ColorBaseU", "ColorBaseV"],
            ["L0ScaleU", "L0ScaleV", "L0UVRotate", "L0UVTranslateU", "L0UVTranslateV", "L0UVBaseU", "L0UVBaseV"],
            ["ScaleU0", "ScaleV0", "RotateUV0", "TranslateU0", "TranslateV0", "", ""],
            ["Tex01_Scale_U", "Tex01_Scale_V", "Tex01_Rotate", "Tex01_Translate_U", "Tex01_Translate_V", "tex01_U", "tex01_V"],
            ["Tex01ScaleU", "Tex01ScaleV", "Tex01Rotate", "Tex01TranslateU", "Tex01TranslateV", "", ""],
            ["ColorMapScaleU", "ColorMapScaleV", "ColorMapRotate", "ColorMapTranslateU", "ColorMapTranslateV", "", ""],
        ],
        _ => &[
            ["Layer1UVScaleU", "Layer1UVScaleV", "Layer1UVRotate", "Layer1UVTranslateU", "Layer1UVTranslateV", "Layer1BaseU", "Layer1BaseV"],
            ["L1ScaleU", "L1ScaleV", "L1UVRotate", "L1UVTranslateU", "L1UVTranslateV", "L1UVBaseU", "L1UVBaseV"],
            ["ScaleU1", "ScaleV1", "RotateUV1", "TranslateU1", "TranslateV1", "", ""],
        ],
    };
    let known = names.iter().find(|n| n.iter().any(|n| !n.is_empty() && value(n).is_some()));
    let Some(n) = known else { return Placement::default() };
    let of = |i: usize, d: f32| if n[i].is_empty() { d } else { value(n[i]).unwrap_or(d) };
    let scale = [of(0, 1.0), of(1, 1.0)];
    let base = |i: usize| if late && scale[i].abs() > 1e-3 { of(5 + i, 0.0) / scale[i] } else { of(5 + i, 0.0) };
    // Like in Maya, the offset moves the picture, not the coordinates.
    Placement { tool: 0, scale, rotation: of(2, 0.0), translation: [base(0) - of(3, 0.0), base(1) - of(4, 0.0)] }
}

/// The engine counts V from the bottom of a picture, the viewer from its top.
/// Offsets come before the scale.
pub fn transform(p: &Placement) -> UvTransform {
    let (s, c) = p.rotation.sin_cos();
    let (a, b) = ([c * p.scale[0], -s * p.scale[1]], [s * p.scale[0], c * p.scale[1]]);
    let [u, v] = [p.translation[0], 1.0 + p.translation[1]];
    UvTransform { x: [a[0], -a[1], a[0] * u + a[1] * v], y: [-b[0], b[1], 1.0 - b[0] * u - b[1] * v] }
}

fn apply(t: &UvTransform, [u, v]: [f32; 2]) -> [f32; 2] {
    [t.x, t.y].map(|r| r[0] * u + r[1] * v + r[2])
}

struct Unit<'a> {
    image: &'a Texture,
    wrap: [Wrap; 2],
    uv: UvTransform,
}

impl Unit<'_> {
    /// Blend of the four nearest pixels, colors in linear light
    fn color(&self, uv: [f32; 2]) -> [f32; 4] {
        let p = apply(&self.uv, uv);
        let at = [p[0] * self.image.width as f32 - 0.5, p[1] * self.image.height as f32 - 0.5];
        let part = at.map(|v| v - v.floor());
        let mut sum = [0.0; 4];
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let w = (if dx == 1 { part[0] } else { 1.0 - part[0] }) * (if dy == 1 { part[1] } else { 1.0 - part[1] });
            if w > 1e-3 {
                let c = self.pixel([at[0].floor() as i32 + dx, at[1].floor() as i32 + dy]);
                (0..4).for_each(|k| sum[k] += c[k] * w);
            }
        }
        sum
    }

    fn pixel(&self, at: [i32; 2]) -> [f32; 4] {
        let size = [self.image.width.max(1) as i32, self.image.height.max(1) as i32];
        let [x, y] = std::array::from_fn(|i| {
            let (n, v) = (size[i], at[i]);
            match self.wrap[i] {
                Wrap::Clamp => v.clamp(0, n - 1),
                Wrap::Repeat => v.rem_euclid(n),
                Wrap::Mirror => {
                    let v = v.rem_euclid(2 * n);
                    if v < n { v } else { 2 * n - 1 - v }
                }
            }
        });
        let at = 4 * (y * size[0] + x) as usize;
        let c = |k: usize| self.image.rgba.get(at + k).copied().unwrap_or(0);
        [decode_srgb(c(0)), decode_srgb(c(1)), decode_srgb(c(2)), c(3) as f32 / 255.0]
    }
}

pub fn layers(s: &Surface, all: &[Surface], found: &HashMap<&str, Texture>) -> Vec<Layer> {
    if let Some(slot) = s.slot(&["Mask0Texture"]) {
        return vec![flame(s, slot, all, found)];
    }
    if let Some(l) = hidden(s, all) {
        return vec![l];
    }
    if s.slot(&["Col0Tex", "L0ColTex"]).is_some() { vec![figure(s, found)] } else { plain(s, found) }
}

/// Geometry that is not meant to be seen, such as casters of shadows
pub fn is_hidden(s: &Surface, all: &[Surface]) -> bool {
    // The inside of a flame is a surface that only shows through its mask.
    let helper = ["ShadowOnly", "ForestShadow", "LocalLight", "FireCore"].iter().any(|n| s.shader.contains(n)) || s.on("SkipMainRendering");
    // Plants have a flat picture for the distance beside their real shape.
    let far = |s: &Surface| s.shader.contains("Billboard");
    helper || far(s) && !all.iter().all(far)
}

fn hidden(s: &Surface, all: &[Surface]) -> Option<Layer> {
    is_hidden(s, all).then(|| Layer {
        material: Material { name: s.name.to_owned(), hidden: true, ..Default::default() },
        textures: Vec::new(),
        uv: 0,
        tint: Tint::default(),
    })
}

/// Fire and smoke: a moving mask whose colors are those of another material.
fn flame(s: &Surface, slot: &Slot, all: &[Surface], found: &HashMap<&str, Texture>) -> Layer {
    let link = s.value("MatLinkID", 0.0);
    let core = all.iter().find(|c| c.shader.contains("FireCore") && c.value("MatLinkID", 0.0) == link);
    let (low, high) = core.map_or(([1.0; 3], [1.0; 3]), |c| (c.color("BaseColor0"), c.color("LayerColor0")));
    let mut material = Material { name: s.name.to_owned(), alpha: Alpha::Mask, cull: Cull::None, wrap: slot.wrap, unlit: true, ..Default::default() };
    let mut textures = Vec::new();
    if slot.texture.starts_with("dummy") {
        // Without a mask it is an aura, a shell that shows its inner side.
        material.cull = Cull::Back;
    }
    if s.shader.contains("Smoke") {
        // The body has to show through the cloud around it.
        (material.alpha, material.color[3]) = (Alpha::Blend, 0.45);
    }
    if let Some(mask) = found.get(slot.texture) {
        let mut t = mask.clone();
        let rows = t.height.max(1) as usize;
        for (y, row) in t.rgba.chunks_mut(4 * t.width.max(1) as usize).enumerate() {
            let k = (y as f32 + 0.5) / rows as f32;
            let c: [u8; 3] = std::array::from_fn(|i| encode_srgb(low[i] + (high[i] - low[i]) * k));
            row.as_chunks_mut::<4>().0.iter_mut().for_each(|p| *p = [c[0], c[1], c[2], p[0]]);
        }
        textures.push(t);
        material.texture = Some(0);
    }
    Layer { material, textures, uv: 0, tint: Tint::default() }
}

fn base(s: &Surface) -> Material {
    let blend = s.value("BlendMode", 0.0) as i32;
    let tested = s.on("DiscardEnable") || s.on("TextureAlphaTestEnable") || s.on("Discard_Enable");
    Material {
        name: s.name.to_owned(),
        alpha: match blend {
            0 if tested => Alpha::Mask,
            0 => Alpha::Opaque,
            _ => Alpha::Blend,
        },
        // Multiplying darkens what is below; the viewer has no such blending.
        hidden: blend == 4,
        cull: match s.value("CullMode", 0.0) as i32 {
            0 => Cull::Back,
            1 => Cull::Front,
            _ => Cull::None,
        },
        ..Default::default()
    }
}

/// Pokémon, people and their things: a color, a second one above it (the
/// iris), shading and colors chosen by the player.
fn figure(s: &Surface, found: &HashMap<&str, Texture>) -> Layer {
    let get = |v: &str| s.values.get(v).copied();
    let rest = placement(&get, 0, s.late);
    let mut material = base(s);
    // Animations move the baked texture relative to this placement.
    material.placements[0] = Placement { tool: if s.late { BAKED_LATE } else { BAKED }, ..rest };
    let unit = |slot: Option<&Slot>, place: &Placement| {
        slot.and_then(|t| Some(Unit { image: found.get(t.texture)?, wrap: t.wrap, uv: transform(place) }))
    };
    let color = unit(s.slot(&["Col0Tex", "L0ColTex"]), &rest);
    // Eyes of people always have holes with the iris behind them.
    let eye = s.shader == "CharaEyeShader";
    let over = unit(s.slot(&OVER).filter(|_| eye || s.on("Layer1Enable") || s.on("L1UseColTex")), &placement(&get, 1, s.late));
    let bumps = Placement { scale: [s.value("NormalMapUVScaleU", 1.0), s.value("NormalMapUVScaleV", 1.0)], ..Default::default() };
    let normal = unit(s.slot(&NORMAL).filter(|_| s.on("NormalMapEnable")), &bumps);
    let choice = unit(s.slot(&["Col0ColChangeTex"]).filter(|_| s.on("UseCol0ColorChange")), &rest);

    let Some(color) = color else {
        return Layer { material, textures: Vec::new(), uv: 0, tint: Tint::default() };
    };
    let slot = s.slot(&["Col0Tex", "L0ColTex"]);
    // The baked picture repeats as a whole, unless it ends in the middle of a
    // pair of mirrored pictures.
    material.wrap = std::array::from_fn(|k| match slot.map_or(Wrap::Repeat, |s| s.wrap[k]) {
        Wrap::Mirror if (rest.scale[k] * 0.5).fract().abs() > 0.01 => Wrap::Mirror,
        Wrap::Clamp => Wrap::Clamp,
        _ => Wrap::Repeat,
    });
    // One picture for the whole range of coordinates from 0 to 1
    let side = |n: u32, k: usize| ((n as f32 * rest.scale[k].abs().max(1.0)) as u32).clamp(1, LIMIT);
    let (w, h) = (side(color.image.width, 0), side(color.image.height, 1));
    let constant = s.color("ConstantColor0").map(|c| c * s.value("ConstantColor0Val", 1.0));
    let (over_mul, over_add) = (
        s.color("L1ConstantColor0").map(|c| c * s.value("L1ConstantColor0Val", 1.0)),
        s.color("L1AddColor0").map(|c| c * s.value("L1AddColor0Val", 0.0)),
    );
    let strength = s.value("Layer1OverLerpValue", 1.0);
    // Colors and how much of them the game mixes in
    let chosen = [
        (s.color("Col0SkinColor"), 1.0),
        (s.color("Col0PrimaryColor"), s.value("PrimaryColorVal", 1.0)),
        (s.color("Col0SecondaryColor"), s.value("SecondaryColorVal", 1.0)),
    ];
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let uv = [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32];
            let c = color.color(uv);
            let mut alpha = c[3];
            let mut rgb = [c[0], c[1], c[2]];
            if let Some(m) = &choice {
                let m = m.color(uv);
                for (m, (color, part)) in m.iter().zip(&chosen) {
                    (0..3).for_each(|k| rgb[k] *= 1.0 + (color[k] - 1.0) * m * part);
                }
            }
            (0..3).for_each(|k| rgb[k] *= constant[k]);
            if let Some(o) = &over {
                let o = o.color(uv);
                // Holes in the first picture show the iris behind the eyelids.
                let behind = eye || s.on("SwitchPriority");
                let t = strength * if behind { 1.0 - c[3] } else { o[3] };
                alpha = if behind { 1.0 } else { alpha };
                let multiply = s.on("LayerCalcMulti");
                for k in 0..3 {
                    let v = o[k] * over_mul[k] + over_add[k];
                    rgb[k] += (if multiply { v * rgb[k] } else { v } - rgb[k]) * t;
                }
            }
            rgba.extend(rgb.map(encode_srgb));
            rgba.push(if material.alpha == Alpha::Opaque { 255 } else { (alpha * 255.0 + 0.5) as u8 });
        }
    }
    if rgba.as_chunks::<4>().0.iter().all(|p| p[3] > 250) {
        material.alpha = Alpha::Opaque;
    }
    let mut textures = vec![Texture { name: color.image.name.clone(), width: w, height: h, rgba, format: color.image.format.clone() }];
    material.texture = Some(0);
    // Pokémon have maps of another kind, which only draw their outlines.
    if let Some(n) = normal.filter(|n| n.image.format == "BC5" && n.image.width > 8) {
        material.normal_map = Some(1);
        textures.push(relief(&n));
    }
    Layer { material, textures, uv: s.value("ColorMapUvIndex", 0.0) as usize, tint: Tint::default() }
}

/// A normal map for coordinates from 0 to 1. Where the game mirrors it, the
/// slopes turn around as well.
fn relief(n: &Unit) -> Texture {
    let scale = [n.uv.x[0], n.uv.y[1]];
    if scale == [1.0; 2] && n.wrap == [Wrap::Repeat; 2] {
        return n.image.clone();
    }
    let side = |n: u32, k: f32| ((n as f32 * k.abs().max(1.0)) as u32).clamp(1, LIMIT);
    let (w, h) = (side(n.image.width, scale[0]), side(n.image.height, scale[1]));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let uv = apply(&n.uv, [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32]);
            let mut p = n.pixel([(uv[0] * n.image.width as f32).floor() as i32, (uv[1] * n.image.height as f32).floor() as i32]);
            (0..3).for_each(|k| p[k] = encode_srgb(p[k]) as f32);
            for k in 0..2 {
                if n.wrap[k] == Wrap::Mirror && (uv[k].floor() as i32) & 1 != 0 {
                    p[k] = 255.0 - p[k];
                }
            }
            rgba.extend([p[0] as u8, p[1] as u8, p[2] as u8, 255]);
        }
    }
    Texture { width: w, height: h, rgba, ..n.image.clone() }
}

/// Everything else shows its main texture, and maybe a second one above it.
fn plain(s: &Surface, found: &HashMap<&str, Texture>) -> Vec<Layer> {
    if s.shader.starts_with("WaterShader") || s.shader == "FieldWaterShader01" {
        let material = Material { alpha: Alpha::Blend, color: WATER, ..base(s) };
        return vec![Layer { material, textures: Vec::new(), uv: 0, tint: Tint::default() }];
    }
    let get = |v: &str| s.values.get(v).copied();
    let index = |names: &[&str], default: usize| names.iter().find_map(|n| get(n)).map_or(default, |v| v as usize);
    let smooth = |slot: &str, uv: usize| {
        let slot = s.slot(&[slot])?;
        Some(Smooth { image: found.get(slot.texture)?.clone(), wrap: slot.wrap, uv })
    };
    let average = |slot: &str| Some(mean(found.get(s.slot(&[slot])?.texture)?));
    let tree = s.shader.starts_with("FieldTreeShader");
    let field = s.shader.starts_with("Field");
    let mut tint = Tint { shade: field && !tree, ..Default::default() };
    // Main texture and its coordinates, then the texture above it with its own
    let (mut main, mut uv) = (s.slot(&COLOR), index(&["Layer0UvIndex", "Tex01_UV", "UV_tex01"], 0));
    let mut above: Option<(&Slot, usize, Tint)> = None;
    let mut leaves = false;
    match s.shader {
        // Plants cut out of the ground's texture
        "FieldGrassShader01" | "FieldGrassShader02" => {
            (main, uv) = (s.slot(&["green_hikari"]), index(&["UVSet01"], 1));
            tint.mean = average("TextureMap01");
        }
        "FieldGrassShader05" => {
            (main, uv) = (s.slot(&["alpha01"]), index(&["Tex01_UV"], 1));
            tint.mean = average("TextureMap01");
            leaves = true;
        }
        "FieldGrassShader04" => {
            (main, uv) = (s.slot(&["Texture02"]), index(&["Tex02_UV"], 1));
            tint.mean = average("Texture01");
            leaves = true;
        }
        // Leaves with a gradient over the whole tree
        "FieldTreeShader04" | "FieldTreeShader05" => {
            tint.color = smooth("Texture02", index(&["UVSet01"], 1));
            leaves = true;
        }
        "FieldGroundShader01" => {
            let mask = smooth("BlendTex", index(&["UV_tex02"], 2));
            above = s.slot(&["GrassTex01"]).map(|g| (g, 0, Tint { shade: true, mask, ..Default::default() }));
        }
        n if n.starts_with("FieldCliffShader") || n.starts_with("FieldRockShader") => {
            uv = index(&["Tex01_UV"], 1);
            let mask = smooth("BorderTex", 2);
            above = s.slot(&["GroundTex01"]).map(|g| (g, 0, Tint { shade: true, mask, ..Default::default() }));
        }
        _ if s.on("BlendBaseColorEnable") => {
            // Either the vertices or the picture itself say where it shows.
            let fade = matches!(index(&["LayerMaskSource"], 0), 2 | 4);
            above = s.slot(&["BaseColor1"]).map(|g| (g, index(&["Layer1UvIndex"], 0), Tint { shade: true, fade, ..Default::default() }));
        }
        _ => {}
    }

    let mut material = base(s);
    let glow = s.value("PreMultiplieMode", 0.0) != 0.0 && matches!(s.value("BlendMode", 0.0) as i32, 2 | 5);
    if (glow || !s.on("BaseColorMap0Enable") && get("BaseColorMap0Enable").is_some()) && s.on("EmissionMapEnable") {
        main = s.slot(&["EmissionMap"]).or(main);
    }
    let mut list = vec![single(s, found, main, uv, 0, material.clone(), tint)];
    if leaves && let Some(t) = list[0].textures.first_mut() {
        t.rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| (0..3).for_each(|k| p[k] = p[k].saturating_add(200)));
    }
    if glow {
        list[0].material.unlit = true;
        list[0].textures.iter_mut().take(1).for_each(|t| light(t, s.colors.get("EmissionConstant").copied()));
    }
    if s.shader.starts_with("Fx") {
        // Pictures of effects are gray, their colors are constants.
        let names: &[&str] = if s.on("Tex01Enable") { &["Tex01_Multiply_Color"] } else { &["ConstantColor01", "ConstantColor02", "ConstantColor03"] };
        let color = names.iter().find_map(|n| s.colors.get(n)).copied().unwrap_or([1.0; 3]);
        match list[0].textures.first_mut().filter(|_| s.on("BlendMode")) {
            Some(t) => light(t, Some(color)),
            None => (0..3).for_each(|k| list[0].material.color[k] = encode_srgb(color[k]) as f32 / 255.0),
        }
    }
    if let Some((slot, uv, tint)) = above {
        material.alpha = Alpha::Blend;
        material.name += "+";
        let mut layer = single(s, found, Some(slot), uv, 1, material, tint);
        // A mask with the same coordinates fits into the texture.
        if s.value("LayerMaskSource", 0.0) as i32 == 1
            && let (Some(m), Some(t)) = (s.slot(&["LayerMaskMap"]).and_then(|m| found.get(m.texture)), layer.textures.first_mut())
        {
            hide(t, m);
        }
        if !layer.textures.is_empty() {
            list.push(layer);
        }
    }
    list
}

/// One texture on one set of coordinates
fn single(s: &Surface, found: &HashMap<&str, Texture>, slot: Option<&Slot>, uv: usize, layer: usize, mut material: Material, tint: Tint) -> Layer {
    let rest = placement(&|v| s.values.get(v).copied(), layer, s.late);
    let mut textures = Vec::new();
    if let Some(slot) = slot {
        material.wrap = slot.wrap;
        if let Some(t) = found.get(slot.texture) {
            material.texture = Some(0);
            textures.push(t.clone());
        }
    }
    material.uv = transform(&rest);
    material.placements[0] = rest;
    let normal = s.slot(&NORMAL).filter(|_| layer == 0).and_then(|n| found.get(n.texture));
    if let Some(n) = normal.filter(|n| n.format == "BC5" && !textures.is_empty()) {
        material.normal_map = Some(textures.len());
        textures.push(n.clone());
    }
    Layer { material, textures, uv, tint }
}

/// The game adds light to the picture below. Shown over it, dark means clear.
fn light(t: &mut Texture, color: Option<[f32; 3]>) {
    let color = color.unwrap_or([1.0; 3]).map(|c| c.clamp(0.0, 1.0));
    for p in t.rgba.as_chunks_mut::<4>().0 {
        let c: [f32; 3] = std::array::from_fn(|k| decode_srgb(p[k]) * color[k]);
        let top = c[0].max(c[1]).max(c[2]);
        (0..3).for_each(|k| p[k] = encode_srgb(c[k] / top.max(1e-4)));
        p[3] = (encode_srgb(top) as u32 * p[3] as u32 / 255) as u8;
    }
}

/// Multiplies the transparency by the red channel of a mask.
fn hide(t: &mut Texture, mask: &Texture) {
    if mask.width == 0 || mask.height == 0 {
        return;
    }
    let width = t.width.max(1);
    for (i, p) in t.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i as u32 % width, i as u32 / width);
        let at = 4 * ((y * mask.height / t.height.max(1)) * mask.width + x * mask.width / width) as usize;
        p[3] = (p[3] as u32 * mask.rgba.get(at).copied().unwrap_or(0) as u32 / 255) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, rgba: &[u8]) -> Texture {
        Texture { name: "x".into(), width, height: rgba.len() as u32 / 4 / width, rgba: rgba.to_vec(), format: String::new() }
    }

    fn surface<'a>(shader: &'a str, slots: &[(&'a str, &'a str)], values: &[(&'a str, f32)]) -> Surface<'a> {
        Surface {
            shader,
            slots: slots.iter().map(|(slot, texture)| Slot { slot, texture, wrap: [Wrap::Mirror, Wrap::Repeat] }).collect(),
            values: values.iter().copied().collect(),
            ..Default::default()
        }
    }

    #[test]
    fn the_iris_shows_through_the_eyelids() {
        // The left half of the eye is a hole.
        let found = [("eye", picture(2, &[9, 9, 9, 0, 255, 0, 0, 255])), ("iris", picture(1, &[0, 0, 255, 255]))].into();
        let slots = [("Col0Tex", "eye"), ("LyCol0Tex", "iris")];
        let s = surface("PokeDefaultShader", &slots, &[("Layer1Enable", 1.0), ("SwitchPriority", 1.0), ("ColorUVScaleU", 2.0), ("BlendMode", 5.0)]);
        let l = &layers(&s, &[], &found)[0];
        // Twice the width, the second half mirrored
        assert_eq!((l.textures[0].width, l.material.alpha), (4, Alpha::Opaque));
        assert_eq!(l.textures[0].rgba[..4], [0, 0, 255, 255]);
        assert_eq!(l.textures[0].rgba[4..8], [255, 0, 0, 255]);
        assert_eq!(l.textures[0].rgba[12..], [0, 0, 255, 255]);
    }

    #[test]
    fn the_player_chooses_colors() {
        let found = [("a", picture(1, &[255; 4])), ("m", picture(1, &[0, 255, 0, 255]))].into();
        let mut s = surface("CharaDefaultShader", &[("Col0Tex", "a"), ("Col0ColChangeTex", "m")], &[("UseCol0ColorChange", 1.0)]);
        s.colors = [("Col0SkinColor", [0.0; 3]), ("Col0PrimaryColor", [1.0, 0.0, 0.0])].into();
        assert_eq!(layers(&s, &[], &found)[0].textures[0].rgba, [255, 0, 0, 255]);
    }

    #[test]
    fn ground_has_a_second_layer() {
        let found = [("a", picture(1, &[255; 4])), ("b", picture(1, &[255; 4]))].into();
        let s = surface("FieldDefaultShader", &[("BaseColor0", "a"), ("BaseColor1", "b")], &[("BlendBaseColorEnable", 1.0), ("LayerMaskSource", 2.0), ("Layer1UvIndex", 1.0)]);
        let list = layers(&s, &[], &found);
        assert_eq!((list.len(), list[1].uv, list[1].material.alpha), (2, 1, Alpha::Blend));
        let alpha = |a| list[1].tint.apply([1.0, 1.0, 1.0, a], |_| [0.0; 2])[3];
        assert_eq!((alpha(1.0), alpha(0.25)), (0.0, 0.75));
    }

    #[test]
    fn light_becomes_transparency() {
        let mut t = picture(2, &[0, 0, 0, 255, 0, 188, 0, 255]);
        light(&mut t, None);
        assert_eq!(t.rgba, [0, 0, 0, 0, 0, 255, 0, 188]);
    }

    #[test]
    fn placements_count_from_the_bottom() {
        let values = [("ScaleU0", 2.0), ("TranslateU0", 0.25), ("ScaleV0", 2.0), ("TranslateV0", 0.25)];
        let value = |n: &str| values.iter().find(|v| v.0 == n).map(|v| v.1);
        let t = transform(&placement(&value, 0, false));
        // The picture moves a quarter to the right and up, so the middle shows
        // what was a quarter to the left and below, then twice as far.
        assert_eq!(apply(&t, [0.5, 0.5]), [0.5, 1.0 - 2.0 * 0.25]);
        // The two games disagree about the base offset.
        let value = |n: &str| match n { "ColorUVScaleU" => Some(2.0), "ColorBaseU" => Some(-0.5), _ => None };
        assert_eq!([false, true].map(|late| placement(&value, 0, late).translation[0]), [-0.5, -0.25]);
    }

    #[test]
    fn shadows_and_the_inside_of_flames_are_hidden() {
        let none = HashMap::new();
        for shader in ["FieldShadowOnlyShader", "PokeFireCoreShader1", "LocalLightShader"] {
            assert!(layers(&surface(shader, &[], &[]), &[], &none)[0].material.hidden);
        }
        let mask = surface("PokeFireMaskShader1", &[("Mask0Texture", "m")], &[("SkipMainRendering", 1.0)]);
        assert!(!layers(&mask, &[], &none)[0].material.hidden);
    }
}
