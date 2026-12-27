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
}

/// A material and what to load for it
pub struct Planned {
    pub material: Material,
    pub color: Option<Recipe>,
    pub normals: Option<At>,
    /// Repetition and movement of the texture at rest
    pub uv: ([f32; 2], [f32; 2]),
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

    /// The looks a material needs, one on top of the other. `dyes` replaces
    /// colors of a character: channel and color.
    pub fn plan(&self, dyes: &[(usize, [f32; 3])]) -> Vec<Planned> {
        if self.slots.contains_key("_Col0Tex") { self.pokemon() } else { vec![self.standard(dyes)] }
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
        Planned { material, color, normals, uv }
    }

    /// Pokémon have a picture for the color and a second one that lies on top,
    /// such as the light in the eyes.
    fn pokemon(&self) -> Vec<Planned> {
        let mut m = self.base();
        let tint = self.color("_ConstantColor0");
        m.color = [tint[0], tint[1], tint[2], self.number("_ConstantAlpha", 1.0)];
        let base = [self.number("_ColorBaseU", 0.0), self.number("_ColorBaseV", 0.0)];
        let mut out = vec![self.planned(m, "_Col0Tex", self.texture("_Col0Tex").map(Recipe::Plain), self.texture("_NormalMapTex"), base)];
        if let Some(t) = self.texture("_L1Col0Tex").filter(|_| self.has("USE_LAYER1")) {
            let mut m = self.base();
            m.name += "_layer";
            m.alpha = Alpha::Blend;
            m.color[3] = self.number("_Layer1OverLerpValue", 1.0);
            let base = [self.number("_Layer1BaseU", 0.0), self.number("_Layer1BaseV", 0.0)];
            out.push(self.planned(m, "_L1Col0Tex", Some(Recipe::Plain(t)), None, base));
        }
        out
    }

    fn standard(&self, dyes: &[(usize, [f32; 3])]) -> Planned {
        let mut m = self.base();
        let tint = self.color("_Color");
        let bright = self.number("_ColorIntensity", 1.0);
        // The factor counts light, colors are stored as people see them.
        let part = |c: f32| (c * bright.max(0.0).powf(1.0 / 2.2)).clamp(0.0, 1.0);
        m.color = [part(tint[0]), part(tint[1]), part(tint[2]), if m.alpha == Alpha::Opaque { 1.0 } else { tint[3] }];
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
            (main, _) => main.map(Recipe::Plain),
        };
        self.planned(m, "_MainTex", color, self.texture("_BumpTex"), [0.0; 2])
    }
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

/// Loads the textures of all planned materials, each only once.
pub fn finish(files: &Files, plans: Vec<Planned>) -> (Vec<Material>, Vec<Texture>) {
    let mut recipes: Vec<Recipe> = Vec::new();
    let mut place = |r: Recipe| {
        recipes.iter().position(|k| *k == r).unwrap_or_else(|| {
            recipes.push(r);
            recipes.len() - 1
        })
    };
    let mut wanted: Vec<_> = Vec::new();
    for p in &plans {
        wanted.push((p.color.clone().map(&mut place), p.normals.map(|n| place(Recipe::Plain(n)))));
    }
    // A texture that cannot be read only leaves its material plain.
    let make = |r: &Recipe| -> Option<(Texture, [Wrap; 2])> {
        let (first, dyes) = match r {
            Recipe::Plain(at) => (*at, None),
            Recipe::Dyed(at, mask, colors) => (*at, Some((*mask, colors))),
        };
        let mut t = texture::load(files, first).ok()?;
        if let Some((mask, colors)) = dyes && let Ok(mask) = texture::load(files, mask) {
            dye(&mut t, &mask, colors);
        }
        Some((t, texture::wrap(files.read(first).ok()?.get("m_TextureSettings"))))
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
