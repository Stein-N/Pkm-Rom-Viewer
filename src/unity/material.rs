//! Materials of the game's own shaders, reduced to what the viewer can show.

use super::anim::uv_transform;
use super::files::{At, Files};
use super::texture;
use super::value::Value;
use crate::scene::*;
use crate::switch::bntx::{decode_srgb, encode_srgb};
use anyhow::Result;
use rayon::prelude::*;
use std::collections::HashMap;

/// Channels of the mask of a character and the colors they stand for
pub const DYES: [&str; 3] = ["_SkinColor", "_PrimaryColor", "_SecondaryColor"];

#[derive(Clone, Default)]
struct Slot {
    texture: Option<At>,
    scale: [f32; 2],
    offset: [f32; 2],
}

/// Values of a material by their names in the shader
pub struct Paint {
    name: String,
    keywords: String,
    slots: HashMap<String, Slot>,
    numbers: HashMap<String, f32>,
    colors: HashMap<String, [f32; 4]>,
}

/// How a texture of the model comes from the ones in the files
#[derive(Clone, PartialEq, Debug)]
pub enum Recipe {
    Plain(At),
    /// A picture in gray, a mask with one channel per color, and the colors
    Dyed(At, At, [[f32; 3]; 3]),
    /// A picture repeated along both axes
    Repeated(At, [u32; 2]),
    /// A picture in gray that leads from one color to the other
    Shades(At, [[f32; 3]; 2]),
    /// Light added to what lies behind
    Light(At),
    /// Shapes of flames or smoke with the color at their tip and their bottom.
    /// A second shape widens the first one or cuts it.
    Flame { shape: At, second: Option<(At, bool)>, colors: Flame },
}

/// Where the second texture of the ground covers the first one
#[derive(Clone, Debug)]
pub enum Cover {
    /// The last number of the vertex colors says it.
    Corners,
    /// The brightness of a picture on one of the sheets of coordinates
    Picture { picture: At, sheet: usize, scale: [f32; 2], offset: [f32; 2] },
}

/// Colors of fire or smoke, at the tip and at the bottom
pub type Flame = [[f32; 3]; 2];

/// A material and what to load for it
pub struct Planned {
    pub material: Material,
    pub color: Option<Recipe>,
    pub normals: Option<At>,
    /// Repetition and movement of the texture at rest
    pub uv: ([f32; 2], [f32; 2]),
    /// A second look below the one before
    pub below: bool,
    /// The texture lies on the ground like a carpet instead of on the mesh
    pub carpet: bool,
    /// Normals have the same place as the color.
    together: bool,
}

impl Paint {
    pub fn read(files: &mut Files, at: At) -> Result<Self> {
        let v = files.read(at)?;
        let props = v.get("m_SavedProperties");
        let mut slots = HashMap::new();
        for (name, slot) in props.get("m_TexEnvs").pairs() {
            let texture = files.follow(at.file, slot.get("m_Texture"));
            slots.insert(name.text().to_owned(), Slot { texture, scale: slot.get("m_Scale").vector(), offset: slot.get("m_Offset").vector() });
        }
        let named = |(name, v): (&Value, &Value)| (name.text().to_owned(), v.float());
        let colored = |(name, v): (&Value, &Value)| (name.text().to_owned(), v.vector());
        Ok(Self {
            name: v.get("m_Name").text().to_owned(),
            keywords: v.get("m_ShaderKeywords").text().to_owned(),
            slots,
            numbers: props.get("m_Floats").pairs().map(named).collect(),
            colors: props.get("m_Colors").pairs().map(colored).collect(),
        })
    }

    fn number(&self, name: &str, other: f32) -> f32 {
        self.numbers.get(name).copied().unwrap_or(other)
    }
    fn color(&self, name: &str) -> [f32; 4] {
        self.colors.get(name).copied().unwrap_or([1.0; 4])
    }
    fn texture(&self, name: &str) -> Option<At> {
        self.slots.get(name)?.texture
    }
    fn has(&self, keyword: &str) -> bool {
        self.keywords.split(' ').any(|k| k == keyword)
    }

    /// Light of lamps and windows that only shines at night
    fn is_glow(&self) -> bool {
        // Multiplied with what lies behind
        if self.number("_SrcBlend", 1.0) == 2.0 {
            return true;
        }
        let dark = self.color("_Color")[..3].iter().all(|c| *c < 0.02);
        let empty = self.texture("_MainTex").is_none();
        empty && self.number("_DstBlend", 0.0) != 0.0 && (dark || self.texture("_EmissionTex").is_some())
    }

    /// Colors of the fire this material fills a flame with
    pub fn flame(&self) -> Option<Flame> {
        let part = |name| self.colors.get(name).map(|c| [c[0], c[1], c[2]]);
        self.slots.contains_key("_Blend0Tex").then(|| Some([part("_BaseColor")?, part("_LayerColor")?])).flatten()
    }

    /// The looks a material needs, one below the other. `dyes` replaces
    /// colors of a character: channel and color. Helpers have no look.
    pub fn plan(&self, dyes: &[(usize, [f32; 3])], flame: Option<Flame>) -> Vec<Planned> {
        match flame {
            _ if self.name.contains("DepthOnly") => Vec::new(),
            Some(colors) if self.slots.contains_key("_Mask0Tex") => self.burning(colors).into_iter().collect(),
            _ if self.slots.contains_key("_Blend0Tex") => Vec::new(),
            _ if self.slots.contains_key("_Col0Tex") => self.pokemon(),
            _ if self.is_glow() => Vec::new(),
            _ => vec![self.special().unwrap_or_else(|| self.standard(dyes))],
        }
    }

    /// The game draws flames in two steps: where they are and how they look
    /// there. One material has to do both.
    fn burning(&self, colors: Flame) -> Option<Planned> {
        let shape = self.texture("_Mask0Tex")?;
        let second = self.texture("_Mask1Tex").map(|t| (t, self.has("MASK_CALC_MODE_MULTIPLY")));
        // Smoke surrounds the body, so its near side would hide it.
        let cull = if self.slots.contains_key("_Mask1Tex") { Cull::None } else { Cull::Front };
        let m = Material { alpha: Alpha::Mask, cull, unlit: true, ..self.base() };
        let mut out = self.planned(m, "_Mask0Tex", Some(Recipe::Flame { shape, second, colors }), None, [0.0; 2]);
        let scale = [self.number("_Mask0UVScaleU", 1.0), self.number("_Mask0UVScaleV", 1.0)];
        out.uv = (scale.map(|s| if s == 0.0 { 1.0 } else { s }), [0.0; 2]);
        out.material.uv = uv_transform(out.uv.0, out.uv.1);
        Some(out)
    }

    fn base(&self) -> Material {
        let cull = match self.number("_Cull", self.number("_CullMode", 2.0)) as i32 {
            0 => Cull::None,
            1 => Cull::Front,
            _ => Cull::Back,
        };
        let alpha = match self.number("_DstBlend", 0.0) as i32 {
            _ if self.number("_AlphaClip", 0.0) > 0.5 => Alpha::Mask,
            0 => Alpha::Opaque,
            _ => Alpha::Blend,
        };
        Material { name: self.name.clone(), cull, alpha, ..Default::default() }
    }

    fn planned(&self, mut material: Material, slot: &str, color: Option<Recipe>, normals: Option<At>, base: [f32; 2]) -> Planned {
        let s = self.slots.get(slot).cloned().unwrap_or(Slot { scale: [1.0; 2], ..Default::default() });
        let uv = (s.scale, [s.offset[0] + base[0], s.offset[1] + base[1]]);
        material.uv = uv_transform(uv.0, uv.1);
        let place = |name: &str| self.slots.get(name).map(|s| (s.scale, s.offset));
        // Some only lay the colors on the ground, the holes stay on the mesh.
        // One picture cannot do both, and wrong holes are seen more easily.
        let carpet = self.number(&format!("{slot}_ProjS"), 0.0) > 0.5 && !(material.alpha == Alpha::Mask && self.has("_PROJECTION_RGB_ONLY"));
        // Projected normals have no switch of their own.
        let together = !carpet && place(slot) == place("_BumpTex");
        Planned { material, color, normals, uv, below: false, carpet, together }
    }

    /// Pokémon have a picture for the color and often a second one that shows
    /// through where the first one is transparent, such as the iris of an eye.
    fn pokemon(&self) -> Vec<Planned> {
        let mut m = self.base();
        let tint = self.color("_ConstantColor0");
        m.color = [tint[0], tint[1], tint[2], self.number("_ConstantAlpha", 1.0)];
        let base = [self.number("_ColorBaseU", 0.0), self.number("_ColorBaseV", 0.0)];
        let mut out = vec![self.planned(m, "_Col0Tex", self.texture("_Col0Tex").map(Recipe::Plain), self.texture("_NormalMapTex"), base)];
        if self.number("_DstBlend", 0.0) == 1.0 {
            out[0].color = self.texture("_Col0Tex").map(Recipe::Light);
        }
        let solid = out[0].material.alpha == Alpha::Opaque;
        let through = solid && self.number("_Layer1OverLerpValue", 1.0) > 0.0 && self.has("USE_LAYER1");
        if let Some(t) = self.texture("_L1Col0Tex").filter(|_| through) {
            out[0].material.alpha = Alpha::Blend;
            let mut m = Material { alpha: Alpha::Opaque, ..self.base() };
            m.name += "_layer";
            let tint = self.color("_L1ConstantColor0");
            m.color = [tint[0], tint[1], tint[2], 1.0];
            let base = [self.number("_Layer1BaseU", 0.0), self.number("_Layer1BaseV", 0.0)];
            out.push(Planned { below: true, ..self.planned(m, "_L1Col0Tex", Some(Recipe::Plain(t)), None, base) });
        }
        out
    }

    /// Vertex colors of maps contain shadows.
    pub fn is_shaded(&self) -> bool {
        self.numbers.contains_key("_Cascade")
    }

    /// Second texture of the ground or a wall and where it covers the first one
    pub fn cover(&self) -> Option<(Planned, Cover)> {
        if self.base().alpha != Alpha::Opaque {
            return None;
        }
        let picture = |sheet| {
            let s = self.slots.get("_BlendTex")?;
            Some(Cover::Picture { picture: s.texture?, sheet, scale: s.scale, offset: s.offset })
        };
        let cover = match self.number("_Cascade", 0.0) as i32 {
            2 => Cover::Corners,
            3 => picture(0).unwrap_or(Cover::Corners),
            4 => picture(1).unwrap_or(Cover::Corners),
            _ => return None,
        };
        let mut m = Material { alpha: Alpha::Blend, ..self.base() };
        m.name += "_layer";
        m.color = self.tint("_LayerColor", "_LayerColorIntensity");
        let normals = self.texture("_LayerBumpTex");
        let mut out = self.planned(m, "_LayerTex", self.texture("_LayerTex").map(Recipe::Plain), normals, [0.0; 2]);
        out.together = false;
        Some((out, cover))
    }

    fn tint(&self, color: &str, brightness: &str) -> [f32; 4] {
        let c = self.color(color);
        // The factor counts light, colors are stored as people see them.
        let bright = self.number(brightness, 1.0).max(0.0).powf(1.0 / 2.2);
        [c[0], c[1], c[2], 1.0].map(|v| (v * bright).clamp(0.0, 1.0))
    }

    /// Haze and shadows that depend on the depth behind them, and planes that
    /// only throw a shadow from above the camera. Both lie on Unity's meshes.
    pub fn is_helper(&self) -> bool {
        self.has("_DEPTHDENSITY_ON") || !self.is_water() && self.texture("_MainTex").is_none()
    }

    pub fn is_water(&self) -> bool {
        self.colors.contains_key("_WaterColor") && self.texture("_MainTex").is_none()
    }

    /// Looks of water and the sky, which the game computes
    fn special(&self) -> Option<Planned> {
        let mut m = self.base();
        let mix = |a: [f32; 4], b: [f32; 4], t: f32| std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * t).clamp(0.0, 1.0));
        if let (Some(water), None) = (self.colors.get("_WaterColor"), self.texture("_MainTex")) {
            m.color = mix(*water, self.color("_SkyColor"), 0.4);
            (m.color[3], m.alpha) = (0.85, Alpha::Blend);
            return Some(self.planned(m, "_MainTex", None, None, [0.0; 2]));
        }
        if self.slots.contains_key("_SceneryTex") {
            let [upper, lower] = ["_UpperColor", "_LowerColor"].map(|n| self.color(n)).map(|c| [c[0], c[1], c[2]]);
            m.unlit = true;
            m.cull = Cull::None;
            return Some(self.planned(m, "_MainTex", self.texture("_MainTex").map(|t| Recipe::Shades(t, [upper, lower])), None, [0.0; 2]));
        }
        None
    }

    fn standard(&self, dyes: &[(usize, [f32; 3])]) -> Planned {
        let mut m = self.base();
        m.color = self.tint("_Color", "_ColorIntensity");
        m.color[3] = if m.alpha == Alpha::Opaque { 1.0 } else { self.color("_Color")[3] };
        let main = self.texture("_MainTex");
        let glow = self.texture("_EmissionTex");
        if m.color[..3].iter().all(|c| *c < 0.02) && let Some(glow) = glow {
            let light = self.color("_EmissionColor");
            m.color = [light[0].min(1.0), light[1].min(1.0), light[2].min(1.0), m.color[3]];
            m.unlit = true;
            return self.planned(m, "_EmissionTex", Some(Recipe::Plain(glow)), None, [0.0; 2]);
        }
        let color = match (main, self.texture("_MaskTex")) {
            (Some(main), Some(mask)) if self.colors.contains_key(DYES[0]) => {
                let mut colors = DYES.map(|d| self.color(d)).map(|c| [c[0], c[1], c[2]]);
                dyes.iter().for_each(|(i, c)| colors[(*i).min(2)] = *c);
                Some(Recipe::Dyed(main, mask, colors))
            }
            (Some(main), _) if self.number("_DstBlend", 0.0) == 1.0 => Some(Recipe::Light(main)),
            (main, _) => main.map(Recipe::Plain),
        };
        self.planned(m, "_MainTex", color, self.texture("_BumpTex"), [0.0; 2])
    }
}

impl Planned {
    /// For parts without a material
    pub fn plain() -> Self {
        let uv = ([1.0; 2], [0.0; 2]);
        Self { material: Material::default(), color: None, normals: None, uv, below: false, carpet: false, together: false }
    }

    /// The game places normals apart from colors. Colors repeated in a picture
    /// of their own can share the place of the normals, unless they move.
    pub fn align(&mut self, moves: bool) {
        let (scale, at) = self.uv;
        if self.normals.is_none() || (self.together || (scale, at) == ([1.0; 2], [0.0; 2])) && !moves {
            return;
        }
        let count = scale.map(|s| s as u32);
        let whole = at == [0.0; 2] && (0..2).all(|i| count[i] as f32 == scale[i] && (1..=4).contains(&count[i]));
        match self.color {
            Some(Recipe::Plain(color)) if whole && !moves => {
                self.color = Some(Recipe::Repeated(color, count));
                self.uv = ([1.0; 2], [0.0; 2]);
                self.material.uv = UvTransform::default();
            }
            _ => self.normals = None,
        }
    }
}

fn repeat(t: &Texture, wrap: [Wrap; 2], count: [u32; 2]) -> Texture {
    let place = |i: u32, size: u32, wrap: Wrap| match wrap {
        Wrap::Repeat => i % size,
        Wrap::Clamp => i.min(size - 1),
        Wrap::Mirror if i / size % 2 == 1 => size - 1 - i % size,
        Wrap::Mirror => i % size,
    };
    let (width, height) = (t.width * count[0], t.height * count[1]);
    let pixels = t.rgba.as_chunks::<4>().0;
    let mut rgba = Vec::with_capacity(t.rgba.len() * (count[0] * count[1]) as usize);
    for y in 0..height {
        // Mirrored pictures count from the bottom.
        let y = t.height - 1 - place(height - 1 - y, t.height, wrap[1]);
        rgba.extend((0..width).flat_map(|x| pixels[(y * t.width + place(x, t.width, wrap[0])) as usize]));
    }
    Texture { width, height, rgba, ..t.clone() }
}

/// Colors every pixel by the strongest of the three parts of the mask.
fn dye(color: &mut Texture, mask: &Texture, colors: &[[f32; 3]; 3]) {
    if color.width == 0 || mask.width == 0 {
        return;
    }
    let dyes = colors.map(|c| c.map(|v| decode_srgb((v.clamp(0.0, 1.0) * 255.0).round() as u8)));
    let (w, h) = (color.width as usize, color.height as usize);
    let (mw, mh) = (mask.width as usize, mask.height as usize);
    let (pixels, parts) = (color.rgba.as_chunks_mut::<4>().0, mask.rgba.as_chunks::<4>().0);
    pixels.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, p) in row.iter_mut().enumerate() {
            let part = parts[y * mh / h * mw + x * mw / w];
            if part[..3] == [0; 3] {
                continue;
            }
            for (i, v) in p[..3].iter_mut().enumerate() {
                let factor = (0..3).fold(1.0, |f, k| f * (1.0 + (dyes[k][i] - 1.0) * part[k] as f32 / 255.0));
                *v = encode_srgb(decode_srgb(*v) * factor);
            }
        }
    });
}

/// Turns added light into a color that covers as much as it is bright.
fn light(t: &mut Texture) {
    for p in t.rgba.as_chunks_mut::<4>().0 {
        let bright = p[0].max(p[1]).max(p[2]) as u32;
        if bright > 0 {
            (0..3).for_each(|i| p[i] = (p[i] as u32 * 255 / bright) as u8);
        }
        p[3] = (bright * p[3] as u32 / 255) as u8;
    }
}

fn burn(t: &mut Texture, second: Option<(&Texture, bool)>, [tip, bottom]: &Flame) {
    let (w, h) = (t.width as usize, t.height as usize);
    for (i, p) in t.rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        let mut there = p[0];
        if let Some((s, cuts)) = second {
            let (sw, sh) = (s.width as usize, s.height as usize);
            let other = s.rgba.get((y * sh / h * sw + x * sw / w) * 4).copied().unwrap_or(0);
            there = if cuts { (there as u32 * other as u32 / 255) as u8 } else { there.saturating_add(other) };
        }
        let share = y as f32 / h.max(2) as f32;
        (0..3).for_each(|k| p[k] = ((tip[k] + (bottom[k] - tip[k]) * share).clamp(0.0, 1.0) * 255.0) as u8);
        p[3] = there;
    }
}

/// Loads the textures of all planned materials, each only once.
pub fn finish(files: &Files, plans: Vec<Planned>) -> (Vec<Material>, Vec<Texture>) {
    // Solid materials keep other values in the alpha channel.
    let mut recipes: Vec<(Recipe, bool)> = Vec::new();
    let mut place = |r: (Recipe, bool)| {
        recipes.iter().position(|k| *k == r).unwrap_or_else(|| {
            recipes.push(r);
            recipes.len() - 1
        })
    };
    let mut wanted: Vec<_> = Vec::new();
    for p in &plans {
        let solid = p.material.alpha == Alpha::Opaque;
        wanted.push((p.color.clone().map(|c| place((c, solid))), p.normals.map(|n| place((Recipe::Plain(n), false)))));
    }
    // A texture that cannot be read only leaves its material plain.
    let make = |(r, solid): &(Recipe, bool)| -> Option<(Texture, [Wrap; 2])> {
        let (Recipe::Plain(first) | Recipe::Dyed(first, ..) | Recipe::Repeated(first, _) | Recipe::Light(first) | Recipe::Shades(first, _) | Recipe::Flame { shape: first, .. }) = r;
        let mut t = texture::load(files, *first).ok()?;
        let wrap = texture::wrap(files.read(*first).ok()?.get("m_TextureSettings"));
        match r {
            Recipe::Dyed(_, mask, colors) => {
                if let Ok(mask) = texture::load(files, *mask) {
                    dye(&mut t, &mask, colors);
                }
            }
            Recipe::Repeated(_, count) if t.width * count[0] <= 8192 && t.height * count[1] <= 8192 => t = repeat(&t, wrap, *count),
            Recipe::Light(_) => light(&mut t),
            Recipe::Shades(_, [dark, bright]) => {
                for p in t.rgba.as_chunks_mut::<4>().0 {
                    let share = p[0] as f32 / 255.0;
                    (0..3).for_each(|k| p[k] = ((dark[k] + (bright[k] - dark[k]) * share).clamp(0.0, 1.0) * 255.0) as u8);
                }
            }
            Recipe::Flame { second, colors, .. } => {
                let second = second.and_then(|(at, cuts)| Some((texture::load(files, at).ok()?, cuts)));
                burn(&mut t, second.as_ref().map(|(t, cuts)| (t, *cuts)), colors);
            }
            _ => {}
        }
        if *solid {
            t.make_opaque();
        }
        Some((t, wrap))
    };
    let made: Vec<_> = recipes.par_iter().map(make).collect();
    let mut index = vec![None; made.len()];
    let (mut textures, mut wraps) = (Vec::new(), vec![[Wrap::Repeat; 2]; made.len()]);
    for (i, made) in made.into_iter().enumerate() {
        if let Some((t, wrap)) = made {
            (index[i], wraps[i]) = (Some(textures.len()), wrap);
            textures.push(t);
        }
    }
    let materials = plans.into_iter().zip(wanted).map(|(p, (color, normals))| {
        let mut m = p.material;
        m.texture = color.and_then(|c| index[c]);
        m.normal_map = normals.and_then(|n| index[n]);
        m.wrap = color.map_or(m.wrap, |c| wraps[c]);
        m
    });
    (materials.collect(), textures)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, pixels: &[[u8; 4]]) -> Texture {
        Texture { width, height: pixels.len() as u32 / width, rgba: pixels.concat(), ..Default::default() }
    }

    #[test]
    fn masks_color_parts_of_characters() {
        let mut t = picture(2, &[[255; 4], [200, 200, 200, 7]]);
        let mask = picture(2, &[[255, 0, 0, 255], [0, 0, 0, 255]]);
        dye(&mut t, &mask, &[[1.0, 0.5, 0.0], [0.0; 3], [0.0; 3]]);
        assert_eq!(t.rgba, [255, 128, 0, 255, 200, 200, 200, 7]);
    }

    #[test]
    fn pictures_are_repeated_like_the_game_does() {
        let t = picture(2, &[[1; 4], [2; 4], [3; 4], [4; 4]]);
        let first = |t: &Texture| t.rgba.iter().step_by(4).copied().collect::<Vec<_>>();
        let twice = repeat(&t, [Wrap::Mirror, Wrap::Mirror], [2, 2]);
        assert_eq!((twice.width, twice.height), (4, 4));
        // The original lies at the lower left.
        assert_eq!(first(&twice), [3, 4, 4, 3, 1, 2, 2, 1, 1, 2, 2, 1, 3, 4, 4, 3]);
        assert_eq!(first(&repeat(&t, [Wrap::Repeat, Wrap::Clamp], [2, 1])), [1, 2, 1, 2, 3, 4, 3, 4]);
    }

    #[test]
    fn light_covers_as_much_as_it_shines() {
        let mut t = picture(2, &[[0, 0, 0, 255], [100, 50, 0, 255]]);
        light(&mut t);
        assert_eq!(t.rgba, [0, 0, 0, 0, 255, 127, 0, 100]);
        let mut t = picture(1, &[[200; 4], [0; 4]]);
        burn(&mut t, None, &[[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]);
        assert_eq!(t.rgba, [255, 0, 0, 200, 255, 127, 0, 0]);
    }

    #[test]
    fn normals_only_stay_where_they_fit() {
        let at = At { file: 0, id: 1 };
        let plan = |uv| Planned { color: Some(Recipe::Plain(at)), normals: Some(at), uv, ..Planned::plain() };
        let mut p = plan(([2.0, 1.0], [0.0; 2]));
        p.align(false);
        assert_eq!((p.color, p.uv, p.normals), (Some(Recipe::Repeated(at, [2, 1])), ([1.0; 2], [0.0; 2]), Some(at)));
        for (uv, moves) in [(([2.0, 1.0], [-0.5, 0.0]), false), (([1.0; 2], [0.0; 2]), true)] {
            let mut p = plan(uv);
            p.align(moves);
            assert_eq!((p.color, p.normals), (Some(Recipe::Plain(at)), None));
        }
    }
}
