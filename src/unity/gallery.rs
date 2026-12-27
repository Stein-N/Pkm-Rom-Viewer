//! Pictures of the game: textures of their own and parts of large sheets.

use super::files::{At, Files, Library};
use super::names::Names;
use super::serialized::class;
use super::texture;
use super::value::Value;
use crate::scene::Texture;
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// A picture and where to find it
pub struct Picture {
    pub bundle: String,
    pub id: i64,
    /// Its place in the project of the developers, or the bundle and its name
    pub path: String,
    pub name: String,
    /// Width and height, to recognize copies
    pub size: [i64; 2],
}

/// Sheets hold many pictures, so the last ones stay in memory.
#[derive(Default)]
pub struct Sheets(Mutex<Vec<(String, i64, Arc<Texture>)>>);

const KEPT: usize = 4;

/// All pictures in a bundle. Sheets are left out when their parts are listed.
pub fn list(library: &Library, bundle: &str) -> Result<Vec<Picture>> {
    let mut files = Files::new(library);
    let file = files.open(bundle)?;
    let places: HashMap<i64, String> = files.contained(file)?.into_iter().map(|(name, at)| (at.id, name)).collect();
    let content = files.content(file)?;
    let mut out: Vec<Picture> = Vec::new();
    let mut seen = HashSet::new();
    for class in [class::SPRITE, class::TEXTURE] {
        for o in content.of_class(class) {
            let v = content.read(o)?;
            let name = v.get("m_Name").text();
            let empty = class == class::TEXTURE && v.get("m_Width").int() * v.get("m_Height").int() < 2;
            // Names of packed sheets, and fonts that are drawn while playing
            if empty || name.starts_with("sactx-") || name.is_empty() || !seen.insert(name.to_owned()) {
                continue;
            }
            let size = [["m_Width", "m_Rect.width"], ["m_Height", "m_Rect.height"]].map(|k| k.map(|k| v.get(k).int()).into_iter().max().unwrap_or(0));
            let path = places.get(&o.id).cloned().unwrap_or_else(|| format!("{bundle}#{name}"));
            out.push(Picture { bundle: bundle.to_owned(), id: o.id, path, name: name.to_owned(), size });
        }
    }
    Ok(out)
}

pub fn load(library: &Library, sheets: &Sheets, bundle: &str, id: i64) -> Result<Texture> {
    let mut files = Files::new(library);
    let at = At { file: files.open(bundle)?, id };
    if files.class(at) == class::SPRITE { sprite(&mut files, sheets, bundle, at) } else { texture::load(&files, at) }
}

fn sprite(files: &mut Files, sheets: &Sheets, bundle: &str, at: At) -> Result<Texture> {
    let v = files.read(at)?;
    let atlas = files.follow(at.file, v.get("m_SpriteAtlas"));
    let near: Vec<At> = files.content(at.file)?.of_class(class::ATLAS).map(|o| At { file: at.file, id: o.id }).collect();
    let mut place = None;
    for a in atlas.into_iter().chain(near) {
        let sheet = files.read(a)?;
        let entry = sheet.get("m_RenderDataMap").pairs().find(|(key, _)| *key == v.get("m_RenderDataKey")).map(|e| e.1.clone());
        if let Some(e) = entry {
            place = Some((a.file, e));
            break;
        }
    }
    let (file, data) = place.unwrap_or_else(|| (at.file, v.get("m_RD").clone()));
    let source = files.follow(file, data.get("texture")).context("Bild ohne Textur")?;
    let known = |l: &Vec<(String, i64, Arc<Texture>)>| l.iter().find(|s| s.0 == bundle && s.1 == source.id).map(|s| s.2.clone());
    let found = known(&sheets.0.lock().unwrap_or_else(|e| e.into_inner()));
    let sheet = match found {
        Some(s) => s,
        None => {
            let t = Arc::new(texture::load(files, source)?);
            let mut list = sheets.0.lock().unwrap_or_else(|e| e.into_inner());
            if known(&list).is_none() {
                list.insert(0, (bundle.to_owned(), source.id, t.clone()));
                list.truncate(KEPT);
            }
            t
        }
    };
    cut(&v, &data, &sheet)
}

/// Cuts a picture out of its sheet and restores the empty margin around it.
fn cut(v: &Value, data: &Value, sheet: &Texture) -> Result<Texture> {
    let number = |v: &Value, k: &str| v.get(k).float().round().max(0.0) as usize;
    let (part, margin) = (data.get("textureRect"), data.get("textureRectOffset"));
    let (x, y) = (part.get("x").float().floor().max(0.0) as usize, part.get("y").float().floor().max(0.0) as usize);
    let end = |a: &str, b: &str| (part.get(a).float() + part.get(b).float()).ceil().max(0.0) as usize;
    let (w, h) = (end("x", "width").saturating_sub(x), end("y", "height").saturating_sub(y));
    let (left, below) = (margin.get("x").float().floor().max(0.0) as usize, margin.get("y").float().floor().max(0.0) as usize);
    let (width, height) = (number(v.get("m_Rect"), "width").max(1), number(v.get("m_Rect"), "height").max(1));
    ensure!(width <= 8192 && height <= 8192, "implausible size of a picture");
    let (sw, sh) = (sheet.width as usize, sheet.height as usize);
    let turn = data.get("settingsRaw").int() >> 2 & 15;
    let mut rgba = vec![0; width * height * 4];
    // Rows count from the bottom here.
    for row in 0..h {
        for column in 0..w {
            let (tx, ty) = match turn {
                1 => (w - 1 - column, row),
                2 => (column, h - 1 - row),
                3 => (w - 1 - column, h - 1 - row),
                _ => (column, row),
            };
            let (tx, ty) = (tx + left, ty + below);
            let (px, py) = (x + column, y + row);
            if tx < width && ty < height && px < sw && py < sh {
                let from = ((sh - 1 - py) * sw + px) * 4;
                let to = ((height - 1 - ty) * width + tx) * 4;
                rgba[to..to + 4].copy_from_slice(&sheet.rgba[from..from + 4]);
            }
        }
    }
    Ok(Texture { name: v.get("m_Name").text().to_owned(), width: width as u32, height: height as u32, rgba, format: sheet.format.clone() })
}

/// Folders of interface pictures by a part of their path
const FOLDERS: [(&str, &str); 32] = [
    ("textures_mass/pokemon_l/", "Pokémon · Porträts"),
    ("textures_mass/pokemon_dp/", "Pokémon-Sprites"),
    ("textures_mass/pokemon/", "Pokémon-Icons"),
    ("textures_mass/footprint/", "Pokémon · Fußabdrücke"),
    ("textures_mass/item", "Items"),
    ("textures_mass/berry/", "Items"),
    ("textures_mass/ribbon/", "Overlay · Bänder"),
    ("textures_mass/seal", "Overlay · Sticker"),
    ("textures_mass/box_bg/", "Overlay · Boxen"),
    ("textures_mass/adventurenote/", "Overlay · Abenteuerbuch"),
    ("textures_mass/playericon_zukan/", "Overlay · Pokédex"),
    ("textures_mass/playericon_map/", "Overlay · Karte"),
    ("texture/trainer/", "Trainer-Porträts"),
    ("texture/player/", "Trainer-Porträts"),
    ("effect/", "Attacken & Effekte"),
    ("textures/box/", "Overlay · Boxen"),
    ("textures/map/", "Overlay · Karte"),
    ("textures/zukan/", "Overlay · Pokédex"),
    ("textures/trainercard/", "Overlay · Trainerpass"),
    ("textures/pokemon/", "Overlay · Pokémon-Status"),
    ("contest", "Overlay · Wettbewerb"),
    ("gms", "Overlay · Globale Wunderstation"),
    ("digfossil", "Overlay · Untergrund"),
    ("underground", "Overlay · Untergrund"),
    ("ugassets", "Overlay · Untergrund"),
    ("shareduiassets/textures/battle", "Overlay · Kampf"),
    ("statueplacement", "Overlay · Untergrund"),
    ("petrify", "Oberflächen"),
    ("movie", "Titelbild & Intro"),
    ("halloffame", "Overlay · Ruhmeshalle"),
    ("tips", "Overlay · Tipps"),
    ("encseq", "Kampfübergänge"),
];

/// Kinds of interface pictures by the start of their name
const STARTS: [(&str, &str); 24] = [
    ("pkc_", "Overlay · Pokétch"),
    ("bag_", "Overlay · Beutel"),
    ("cup_", "Overlay · Sticker"),
    ("btl_", "Overlay · Kampf"),
    ("dex_", "Overlay · Pokédex"),
    ("zkn_", "Overlay · Pokédex"),
    ("prf_", "Overlay · Trainerpass"),
    ("sum_", "Overlay · Pokémon-Status"),
    ("box_", "Overlay · Boxen"),
    ("map_", "Overlay · Karte"),
    ("gft_", "Overlay · Geheimgeschehen"),
    ("cnt_", "Overlay · Wettbewerb"),
    ("gms_", "Overlay · Globale Wunderstation"),
    ("ugmap_", "Overlay · Untergrund"),
    ("ug", "Overlay · Untergrund"),
    ("dig_", "Overlay · Untergrund"),
    ("fld_", "Overlay · Feld"),
    ("fame_", "Overlay · Ruhmeshalle"),
    ("fxpt_", "Attacken & Effekte"),
    ("ef_", "Attacken & Effekte"),
    ("cmn_", "Overlay · Menüs"),
    ("menu_", "Overlay · Menüs"),
    ("LUT_", "Farbtabellen"),
    ("tr", "Trainer-Porträts"),
];

/// Languages other than German at the end of a bundle's name or in a path
const FOREIGN: [&str; 13] = ["en", "fr", "it", "jp", "ja", "ko", "kr", "sc", "tc", "es", "sp", "si", "tr"];

fn is_foreign(p: &Picture) -> bool {
    let end = p.bundle.rsplit('/').next().and_then(|n| n.split_once('.')).map_or("", |n| n.1);
    let path = p.path.to_lowercase();
    let named = || path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".png").split('_').any(|w| w.len() == 2 && FOREIGN.contains(&w));
    if !end.is_empty() {
        return end != "ge" && end.len() <= 4;
    }
    path.contains("movie/") && named()
}

/// Category and name of a picture
pub fn describe(names: &Names, p: &Picture) -> (String, String) {
    let path = format!("{}/{}", p.bundle.to_lowercase(), p.path.to_lowercase());
    let folder = FOLDERS.iter().find(|f| path.contains(f.0)).map(|f| f.1);
    let start = STARTS.iter().find(|s| p.name.starts_with(s.0)).map(|s| s.1);
    let numbers: Vec<usize> = p.name.split('_').filter_map(|w| w.parse().ok()).collect();
    let first = numbers.first().copied();
    let german = match p.name.split('_').next().unwrap_or_default() {
        n if n.starts_with("pm") => names.icon(&p.name),
        "pf" => first.and_then(|n| Some(format!("{n:04} {}", names.species(n)?))),
        "item" => first.and_then(|n| names.item(n)),
        "ugitem" => first.and_then(|n| Some(format!("Untergrund {n:03} {}", names.text(&format!("UNDERGROUND_NAME_{n:03}"))?))),
        "img" if path.contains("/berry/") => first.and_then(|n| names.berry(n)),
        n if n.starts_with("tr") || n.starts_with("pc") => names.character(p.name.get(..9).unwrap_or(&p.name)).map(|c| format!("{c} · {}", p.name)),
        _ => None,
    };
    let name = match german {
        Some(g) if numbers.len() > 1 && !["pm", "tr", "pc"].iter().any(|s| p.name.starts_with(s)) || p.name.ends_with("_L") => format!("{g} · {}", p.name),
        Some(g) => g,
        None => p.name.clone(),
    };
    if is_foreign(p) {
        return ("Overlay · Andere Sprachen".into(), name);
    }
    // Pictures of the large interface bundle only differ by their name.
    let own = path.contains("uis/ui/") || path.contains("uis/textures/") || path.contains("shareduiassets");
    let group = if own { start.or(folder) } else { folder.or(start) };
    let rest = if path.starts_with("uis/") { "Overlay · Menüs" } else { "Weitere Texturen" };
    (group.unwrap_or(rest).into(), name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(list: &[(&str, f32)]) -> Value {
        Value::Struct(list.iter().map(|(k, v)| ((*k).into(), Value::Float(*v))).collect())
    }

    #[test]
    fn pictures_are_cut_with_their_margin() {
        // Numbers count the pixels from the top row on.
        let rgba = (0..16u8).flat_map(|i| [i, 0, 0, 255]).collect();
        let sheet = Texture { width: 4, height: 4, rgba, ..Default::default() };
        let v = Value::Struct(vec![("m_Rect".into(), fields(&[("width", 3.0), ("height", 3.0)]))]);
        let data = |turn: i64| {
            Value::Struct(vec![
                ("textureRect".into(), fields(&[("x", 1.0), ("y", 0.0), ("width", 2.0), ("height", 2.0)])),
                ("textureRectOffset".into(), fields(&[("x", 1.0), ("y", 1.0)])),
                ("settingsRaw".into(), Value::Int(turn << 2)),
            ])
        };
        let red = |t: Texture| t.rgba.as_chunks::<4>().0.iter().map(|p| if p[3] == 0 { 99 } else { p[0] }).collect::<Vec<_>>();
        assert_eq!(red(cut(&v, &data(0), &sheet).unwrap()), [99, 9, 10, 99, 13, 14, 99, 99, 99]);
        assert_eq!(red(cut(&v, &data(3), &sheet).unwrap()), [99, 14, 13, 99, 10, 9, 99, 99, 99]);
    }

    #[test]
    fn pictures_are_sorted_by_folder_and_name() {
        let group = |bundle: &str, path: &str, name: &str| {
            describe(&Names::default(), &Picture { bundle: bundle.into(), id: 0, path: path.into(), name: name.into(), size: [0; 2] }).0
        };
        assert_eq!(group("UIs/textures_mass/texturemass", "assets/textures_mass/item/item_0001.png", "item_0001"), "Items");
        assert_eq!(group("UIs/ui/uiresidentwindow", "UIs/ui/uiresidentwindow#pkc_a", "pkc_a"), "Overlay · Pokétch");
        assert_eq!(group("UIs/ui/uiresidentwindow", "UIs/ui/uiresidentwindow#abc", "abc"), "Overlay · Menüs");
        assert_eq!(group("UIs/shareduiassets/battle_lang.fr", "a", "btl_a"), "Overlay · Andere Sprachen");
        assert_eq!(group("UIs/shareduiassets/battle_lang.ge", "a", "btl_a"), "Overlay · Kampf");
        assert_eq!(group("X/y", "z", "z"), "Weitere Texturen");
    }
}
