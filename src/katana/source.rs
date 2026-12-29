//! Asset catalog of Pokémon Pokopia.

use super::archive::{Archive, OBJECTS};
use super::g1m::{self, Group, Look};
use super::tables::{Tables, plain};
use super::g2a::G2aClip;
use super::sounds::{self, Bank};
use super::plans::{Plan, Plans};
use super::world::{self, Skin};
use super::{data, g1t, hash, ktsr, motions, objects};
use crate::audio::Sound;
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::*;
use crate::switch::bntx;
use crate::topview;
use crate::world::{Collision, World};
use crate::once::once;
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, OnceLock};

/// Types of objects and the names of their properties
const DISPLAYSET: u32 = 0xD40B_3C8F;
const GEOMETRY: u32 = 0x8AB6_8B3F;
const PARTS: u32 = 0x3BBF_D9A5;
const TEXTURE_SET: u32 = 0xF92C_5190;
const TEXTURE_LIST: u32 = 0x3059_B9C3;
const LIST_FILE: u32 = 0x7A1E_1EF8;
const STATIC_TEXTURE: u32 = 0xFF7D_BFD4;
const TEXTURE_FILE: u32 = 0x6C73_21D2;
const MOTION: u32 = 0x34F2_EC8B;
const MOTION_FILE: u32 = 0x1927_F731;
const SOUND_BANK: u32 = 0x5A22_481C;
const BANK_FILE: u32 = 0x609F_2AE3;
const STREAM_FILE: u32 = 0xD0B0_8A03;
const PICTURE: u32 = 0x7999_1E79;
const PICTURE_FILE: u32 = 0xC8BB_66DA;
const PICTURE_INFO: u32 = 0x2276_FC56;

/// Files with texts, the number of cells per row and the column
const SPECIES: (usize, usize, usize) = (1622, 10, 4);
const ITEMS: (usize, usize, usize) = (4918, 8, 0);
const ITEMS_JAPANESE: (usize, usize, usize) = (4914, 8, 0);
/// Label and name of models, and two more files that mention names
const PROPS: (usize, usize) = (1331, 3);
const NAME_FILES: [usize; 3] = [1331, 521, 1722];
/// Files with names of the parts of models, and names no file contains
const PART_NAMES: [usize; 4] = [100, 101, 107, 1146];
const MORE_PARTS: [&str; 15] = [
    "default", "P_Wing_Open", "P_Wing_Close", "P_L_Wing_Open", "P_L_Wing_Close", "P_R_Wing_Open", "P_R_Wing_Close", "P_L_Vine", "P_R_Vine",
    "P_Hair_A", "P_Hair_B", "P_Body_A", "P_Body_B", "P_Tongue_A", "P_Tongue_B",
];
const EFFECT_NAMES: std::ops::RangeInclusive<usize> = 1230..=1297;
/// Everything before is not worth searching for pictures.
const FIRST_PICTURES: usize = 5000;

/// Species from number 917 on are in the order of their development.
const LATE: usize = 917;
const LATE_ROWS: [u16; 109] = [
    918, 919, 920, 921, 954, 955, 956, 945, 946, 970, 971, 935, 936, 937, 960, 963, 964, 965, 1003, 1004, 1005, 940, 941, 957,
    958, 972, 973, 968, 969, 974, 975, 1006, 1007, 962, 938, 939, 922, 923, 926, 927, 1000, 1001, 1002, 929, 930, 959, 933, 934,
    942, 943, 953, 944, 966, 967, 924, 925, 961, 947, 948, 932, 931, 952, 1010, 1009, 928, 917, 1008, 978, 982, 979, 983, 984,
    981, 986, 992, 989, 990, 988, 991, 949, 950, 951, 976, 977, 996, 995, 994, 997, 985, 993, 998, 999, 980, 987, 1012, 1024,
    1025, 1014, 1015, 1016, 1011, 1023, 1013, 1017, 1018, 1020, 1019, 1021, 1022,
];

/// Pictures of later species have numbers of their own: number of the picture
/// and in the Pokédex.
const ICONS: [(u16, u16); 93] = [
    (716, 714), (717, 653), (718, 654), (719, 655), (723, 656), (724, 657), (725, 658), (726, 686), (727, 687), (735, 710), (736, 711),
    (737, 696), (738, 697), (739, 698), (740, 699), (741, 702), (742, 684), (743, 685), (762, 715), (763, 704), (764, 705), (765, 706),
    (767, 700), (773, 721), (801, 747), (802, 748), (819, 778), (836, 736), (837, 737), (838, 738), (841, 722), (842, 723), (843, 724),
    (847, 728), (848, 729), (849, 730), (855, 779), (857, 781), (866, 767), (867, 768), (903, 833), (904, 834), (909, 819), (910, 820),
    (917, 845), (918, 821), (919, 822), (920, 823), (921, 848), (922, 849), (924, 868), (925, 869), (933, 837), (934, 838), (935, 839),
    (944, 871), (954, 813), (955, 814), (956, 815), (966, 840), (967, 841), (968, 842), (976, 885), (977, 886), (978, 887), (1010, 906),
    (1011, 907), (1012, 908), (1032, 981), (1033, 960), (1034, 961), (1036, 976), (1056, 978), (1058, 921), (1059, 922), (1060, 923), (1061, 940),
    (1062, 941), (1070, 969), (1071, 970), (1074, 926), (1075, 927), (1080, 999), (1081, 1000), (1104, 957), (1105, 958), (1106, 959), (1107, 935),
    (1108, 936), (1109, 937), (1113, 980), (1121, 1011), (1122, 1019),
];

fn species_of_icon(number: usize) -> usize {
    ICONS.iter().find(|i| i.0 as usize == number).map_or(number, |i| i.1 as usize)
}

const NAMELESS: &str = "Ohne Namen";

/// Groups of models in the order of the list
const GROUPS: [&str; 8] = [POKEMON, "Spielfigur", "Frisuren & Kleidung", "Natur", "Einrichtung & Bauteile", "Gebäude", "Gegenstände", NAMELESS];
const POKEMON: &str = "Pokémon";

/// Beginnings of picture names and their groups in the order of the list
const PICTURE_GROUPS: [(&str, &str); 14] = [
    ("item_", "Items"),
    ("icon_poke_uni_", "Pokémon · Umrisse"),
    ("icon_poke_", "Pokémon · Porträts"),
    ("icon_mask_", "Pokémon · Masken"),
    ("seal_", "Sticker"),
    ("still_habitat_", "Habitate"),
    ("still_tutorial_", "Anleitungen"),
    ("still_photo", "Fotos"),
    ("still_", "Bilder"),
    ("shop_", "Laden"),
    ("food_", "Speisen"),
    ("icon_challenge_", "Herausforderungen"),
    ("icon_", "Symbole"),
    ("", "Oberfläche"),
];

struct Set {
    geometry: u32,
    parts: Option<u32>,
    /// Files by the numbers the materials use
    textures: Vec<Option<u32>>,
}

enum Place {
    Model(usize),
    /// All textures of a model
    Set(usize),
    Picture(u32),
    Table(usize),
    /// Bank and place in it
    Sound(Bank, usize),
    /// Pieces of a map by their files with the corner of each one
    World(Vec<(usize, [i32; 2])>),
    /// The picture of a piece
    TopView(usize),
}

pub struct KatanaSource {
    title: String,
    archive: Archive,
    tables: Option<Arc<Tables>>,
    data: OnceLock<Option<Arc<Dataset>>>,
    basics: OnceLock<Option<data::Basics>>,
    plans: Plans,
    /// Pieces of maps whose edges continue each other
    seams: Vec<data::Seam>,
    /// German names of all species by number
    species: Vec<String>,
    sets: Vec<Set>,
    places: Vec<Place>,
    assets: Vec<Asset>,
    /// Names of the parts of models by hash
    parts: HashMap<u32, String>,
    /// Files of the animations by object
    motions: HashMap<u32, u32>,
}

impl KatanaSource {
    pub fn open(dir: &Path) -> Result<Self> {
        let path = Archive::find(dir).context("Kein Archiv der Katana-Engine gefunden (motor_asset_re fehlt)")?;
        let romfs = path.parent().and_then(Path::parent).unwrap_or(&path).to_path_buf();
        let archive = Archive::open(&path)?;
        let tables = Tables::open(&romfs).ok().map(Arc::new);
        let links = Links::read(&archive);
        let names = Names::read(tables.as_deref(), &links);
        let folder = || dir.file_name().map_or("Switch-Spiel".into(), |n| n.to_string_lossy().into_owned());
        let title = std::fs::read_to_string(dir.join("game.ini")).ok().and_then(|t| title(&t)).unwrap_or_else(folder);
        let mut out = Self { title, archive, tables, data: OnceLock::new(), basics: OnceLock::new(), plans: Plans::default(), seams: Vec::new(), species: names.species.clone(), sets: Vec::new(), places: Vec::new(), assets: Vec::new(), parts: names.parts.clone(), motions: links.motions.clone() };

        let present = links.models.par_iter().filter(|(_, m)| out.archive.contains(m.geometry));
        let present: Vec<_> = present.map(|(id, m)| (*id, m, links.textures(&out.archive, m.list))).collect();
        let owners = owners(&present, &names);
        let mut models: Vec<_> = present
            .into_iter()
            .map(|(id, m, textures)| {
                let (group, name, path) = match names.models.get(&id) {
                    Some(path) => {
                        let (group, name) = names.model(path);
                        (group, name, path.clone())
                    }
                    None => (NAMELESS, format!("{id:08x}{}", relative(&textures, &owners).map_or(String::new(), |r| format!(" · wie {r}"))), format!("{id:08x}")),
                };
                (GROUPS.iter().position(|g| *g == group), name, path, group, m, textures)
            })
            .collect();
        models.sort_by(|a, b| (a.0, &a.1, &a.2).cmp(&(b.0, &b.1, &b.2)));
        let mut textured = Vec::new();
        for (_, name, path, group, m, textures) in models {
            if textures.iter().any(Option::is_some) {
                let asset = Asset { kind: Kind::Texture, group: format!("Modell · {group}"), name: name.clone(), path: path.clone() };
                textured.push((asset, Place::Set(out.sets.len())));
            }
            let place = Place::Model(out.sets.len());
            out.add(Asset { kind: Kind::Model, group: group.into(), name, path }, place);
            out.sets.push(Set { geometry: m.geometry, parts: m.parts, textures });
        }
        let mut pictures: Vec<_> = links
            .pictures
            .par_iter()
            .filter(|(file, _)| out.archive.contains(*file))
            .filter_map(|&(file, info)| {
                let path = picture_name(&out.archive.read(info).ok()?)?;
                let (group, name) = names.picture(&path);
                Some((PICTURE_GROUPS.iter().position(|g| g.1 == group), name, path, group, file))
            })
            .collect();
        pictures.sort();
        pictures.dedup();
        // Every language has its own picture with the same name.
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (_, mut name, mut path, group, file) in pictures {
            let count = seen.entry(path.clone()).or_default();
            *count += 1;
            if *count > 1 {
                name += &format!(" · {count}");
                path += &format!("#{file:08x}");
            }
            out.add(Asset { kind: Kind::Texture, group: group.into(), name, path }, Place::Picture(file));
        }
        textured.into_iter().for_each(|(asset, place)| out.add(asset, place));
        if let Some(t) = &out.tables {
            let is_texture = |i: &usize| t.start(*i, 4096).is_ok_and(|d| g1t::is_picture(&d));
            let found: Vec<usize> = (FIRST_PICTURES..t.count()).into_par_iter().filter(is_texture).collect();
            for i in found {
                let path = format!("LD_C0_R.BIN#{i}");
                out.add(Asset { kind: Kind::Texture, group: "Weitere Texturen".into(), name: format!("{i:05}"), path }, Place::Table(i));
            }
        }
        if let Some(t) = out.tables.clone() {
            out.plans = Plans::find(&t);
            for file in out.plans.files().to_vec() {
                let Some(size) = out.plans.size(&t, file) else { continue };
                let name = data::title(file, size);
                // The picture has the name that the data have for the piece.
                out.add(Asset { kind: Kind::Texture, group: "Karten · Draufsicht".into(), name: name.clone(), path: format!("map/{file}") }, Place::TopView(file));
                out.add(Asset { kind: Kind::World, group: "Kartenstücke".into(), name, path: format!("maps/{file}") }, Place::World(vec![(file, [0; 2])]));
            }
            out.seams = data::seams(&data::Pieces::read(&t, &out.plans));
            for group in data::groups(&out.seams, |f| out.plans.size(&t, f)) {
                let (name, path) = (data::group_title(&group), format!("maps/{}", group.iter().map(|g| g.0.to_string()).collect::<Vec<_>>().join("+")));
                out.add(Asset { kind: Kind::World, group: "Zusammenhängende Kartenstücke".into(), name, path }, Place::World(group));
            }
        }
        // Only some tables have names of effects.
        let tables = out.tables.iter().flat_map(|t| EFFECT_NAMES.filter_map(|i| t.read(i).ok()));
        let effects = tables.flat_map(|d| words(&d).filter(|w| w.starts_with("SE_")).collect::<Vec<_>>());
        let species = |n: usize| match names.species.get(n).filter(|s| !s.is_empty()) {
            Some(name) => format!("{n:04} {name}"),
            None => format!("{n:04}"),
        };
        for s in sounds::list(&out.archive, &links.sounds, effects, species) {
            out.add(Asset { kind: Kind::Sound, group: s.group.into(), name: s.name, path: s.path }, Place::Sound(s.bank, s.at));
        }
        Ok(out)
    }

    fn add(&mut self, asset: Asset, place: Place) {
        self.assets.push(asset);
        self.places.push(place);
    }

    fn place(&self, asset: usize) -> Result<&Place> {
        self.places.get(asset).context("Unbekannter Eintrag")
    }

    fn read_texture(&self, file: u32) -> Result<Texture> {
        let mut t = g1t::first(&self.archive.read(file)?, &format!("{file:08x}"))?;
        if t.is_invisible() {
            t.make_opaque();
        }
        Ok(t)
    }

    fn basics(&self) -> Option<&data::Basics> {
        once(&self.basics, || self.tables.as_ref().map(data::Basics::read)).as_ref()
    }

    /// A model with its textures and what else there is to choose
    fn shape(&self, asset: usize, variant: usize) -> Result<(g1m::Loaded, Choice)> {
        let Place::Model(set) = self.place(asset)? else { bail!("Kein Modell") };
        let set = &self.sets[*set];
        let parts = set.parts.and_then(|p| self.archive.read(p).ok());
        let mut l = g1m::load(&self.archive.read(set.geometry)?, parts.as_deref(), &self.assets[asset].name)?;
        let choice = Choice::of(&l.groups, &self.parts);
        if let Some(meshes) = choice.meshes(&l.groups, variant) {
            g1m::keep(&mut l.model, &meshes);
        }
        self.add_textures(&mut l.model, &l.looks, set);
        Ok((l, choice))
    }

    /// Pieces of maps with everything in them, by their files and corners
    fn pieces(&self, list: &[(usize, [i32; 2])], name: &str) -> Result<World> {
        let tables = self.tables.as_ref().context("Tabellen fehlen")?;
        let plans: Vec<(Plan, [i32; 2])> = list.iter().map(|(f, at)| Ok((self.plans.load(tables, *f)?, *at))).collect::<Result<_>>()?;
        let (mut blocks, mut objects) = (BTreeSet::new(), BTreeSet::new());
        for (b, o) in plans.iter().map(|p| world::needs(&p.0)) {
            blocks.extend(b);
            objects.extend(o);
        }
        let by_path: HashMap<&str, usize> = self.assets.iter().enumerate().filter(|a| a.1.kind == Kind::Model).map(|(i, a)| (a.path.as_str(), i)).collect();
        // Reading them inside of the loop would wait for itself.
        let basics = self.basics().context("Tabellen fehlen")?;
        let model = |n: u16| {
            let asset = *by_path.get(basics.model(n as usize))?;
            Some((n, self.shape(asset, 0).ok()?.0.model))
        };
        let models = objects.into_par_iter().filter_map(model).collect();
        Ok(world::load(&plans, name, &self.skins(&blocks), models))
    }

    /// Looks of blocks: nothing says which of the textures for the ground belongs
    /// to a block, but the picture of its item shows it.
    fn skins(&self, blocks: &BTreeSet<u16>) -> HashMap<u16, Skin> {
        let Some(basics) = self.basics() else { return HashMap::new() };
        let cubes = basics.cubes(&self.assets);
        let by_path: HashMap<&str, usize> = self.assets.iter().enumerate().filter(|a| a.1.kind == Kind::Texture).map(|(i, a)| (a.path.as_str(), i)).collect();
        let skin = |b: &u16| {
            let label = basics.block(*b as usize);
            if let Some(l) = basics.liquid(*b as usize) {
                return Some((*b, Skin::liquid(l, label)));
            }
            let picture = cubes.get(&(*b as usize)).and_then(|p| self.load_textures(*by_path.get(p)?).ok()?.into_iter().next());
            picture.map(|p| Skin::of_cube(&p)).or_else(|| Skin::of_label(label)).map(|s| (*b, s))
        };
        blocks.par_iter().filter_map(skin).collect()
    }

    /// Animations of a model by its internal name
    fn clips(&self, path: &str, l: &g1m::Loaded) -> Vec<NamedClip> {
        let object = ["BP", "BI", "AP"].iter().any(|k| path.starts_with(k));
        let list = if object { motions::of_objects() } else { motions::of_model(path) };
        let (mut ids, mut names) = (HashSet::new(), HashSet::new());
        let list: Vec<_> = list.into_iter().filter(|m| self.motions.contains_key(&m.id) && ids.insert(m.id)).collect();
        let load = |m: motions::Motion| {
            let clip = G2aClip::load(&self.archive.read(self.motions[&m.id]).ok()?, &l.bones).ok()?;
            let fits = if object { clip.fits_exactly(&l.model.rest) } else { clip.fits(&l.model.rest) };
            fits.then(|| NamedClip { name: m.name, kind: m.kind, clip: Arc::new(clip) })
        };
        let clips: Vec<_> = list.into_par_iter().filter_map(load).collect();
        // The form of a species comes first, what all of them share later.
        clips.into_iter().filter(|c| names.insert((c.kind, c.name.clone()))).collect()
    }

    /// Adds the textures the visible materials need.
    fn add_textures(&self, model: &mut Model, looks: &[Look], set: &Set) {
        let used: BTreeSet<usize> = model.meshes.iter().map(|m| m.material).collect();
        let wanted: Vec<_> = used.into_iter().filter_map(|m| Some((m, looks.get(m)?.map(|n| *set.textures.get(n?)?)))).collect();
        let files: BTreeSet<u32> = wanted.iter().flat_map(|w| w.1).flatten().collect();
        // A texture that cannot be read only leaves its material plain.
        let loaded: HashMap<_, _> = files.into_par_iter().filter_map(|f| Some((f, self.read_texture(f).ok()?))).collect();
        let mut index = HashMap::new();
        for (m, [color, lit, normal]) in wanted {
            let get = |f: Option<u32>| f.and_then(|f| loaded.get(&f));
            let mut add = |key, make: &dyn Fn() -> Option<Texture>| {
                *index.entry(key).or_insert_with(|| {
                    model.textures.push(make()?);
                    Some(model.textures.len() - 1)
                })
            };
            let material = &mut model.materials[m];
            material.texture = add((color, lit), &|| merge(get(color), get(lit)));
            material.normal_map = add((normal, normal), &|| {
                let mut t = get(normal)?.clone();
                bntx::complete_normals(&mut t);
                Some(t)
            });
            let texture = material.texture.map(|t| &model.textures[t]);
            if material.alpha == Alpha::Opaque && texture.is_some_and(|t| t.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 128)) {
                material.alpha = Alpha::Mask;
            }
        }
    }
}

/// Characters have one texture for the shaded and one for the lit side; only
/// the first one has the transparency.
fn merge(color: Option<&Texture>, lit: Option<&Texture>) -> Option<Texture> {
    let (Some(color), Some(lit)) = (color, lit) else { return color.or(lit).cloned() };
    let mut out = lit.clone();
    if (color.width, color.height) == (lit.width, lit.height) {
        out.rgba.as_chunks_mut::<4>().0.iter_mut().zip(color.rgba.as_chunks::<4>().0).for_each(|(o, c)| o[3] = c[3]);
    }
    Some(out)
}

impl Source for KatanaSource {
    fn unit(&self) -> f32 {
        0.01
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn platform(&self) -> &'static str {
        "Switch"
    }
    fn assets(&self) -> &[Asset] {
        &self.assets
    }

    fn has_data(&self) -> bool {
        self.tables.is_some()
    }

    fn data(&self) -> Option<Arc<Dataset>> {
        let read = || Some(data::read(self.basics()?, self.tables.as_ref()?, &self.plans, &self.seams, &self.assets, &self.species, species_of_icon)).filter(|d| !d.is_empty()).map(Arc::new);
        once(&self.data, read).clone()
    }

    fn world_unit(&self) -> f32 {
        1.0
    }

    fn load_world(&self, asset: usize, _variant: usize) -> Result<World> {
        let Place::World(list) = self.place(asset)? else { bail!("Keine Karte") };
        let mut out = self.pieces(list, &self.assets[asset].name)?;
        // The data know the pieces one by one.
        out.map = <[_; 1]>::try_from(list.as_slice()).ok().map(|[(file, _)]| format!("map/{file}"));
        Ok(out)
    }
    fn load_collision(&self, asset: usize) -> Result<Collision> {
        let Place::World(list) = self.place(asset)? else { bail!("Keine Karte") };
        let tables = self.tables.as_ref().context("Tabellen fehlen")?;
        let mut out = Collision::default();
        for (file, corner) in list {
            let plan = self.plans.load(tables, *file)?;
            world::collision(&plan, *corner, &self.skins(&world::needs(&plan).0), &mut out);
        }
        Ok(out)
    }

    fn load_model(&self, asset: usize, variant: usize) -> Result<LoadedModel> {
        let (l, choice) = self.shape(asset, variant)?;
        let clips = self.clips(&self.assets[asset].path, &l);
        Ok(LoadedModel { model: l.model, clips, variants: choice.labels() })
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let mut list = match self.place(asset)? {
            Place::Set(i) => {
                let files: BTreeSet<u32> = self.sets[*i].textures.iter().flatten().copied().collect();
                let list: Vec<Texture> = files.into_iter().filter_map(|f| self.read_texture(f).ok()).collect();
                // Single pixels are values for the shading, nothing to look at.
                list.into_iter().filter(|t| t.width * t.height > 1).collect()
            }
            Place::Picture(f) => g1t::load(&self.archive.read(*f)?, &self.assets[asset].path)?,
            Place::Table(i) => g1t::load(&self.tables.as_ref().context("Tabellen fehlen")?.read(*i)?, &self.assets[asset].name)?,
            Place::TopView(file) => {
                let world = self.pieces(&[(*file, [0; 2])], &self.assets[asset].name)?;
                let [w, _, d] = self.plans.size(self.tables.as_ref().context("Tabellen fehlen")?, *file).context("Kopf fehlt")?;
                // Small pieces get larger fields.
                let scale = (512 / w.max(d).max(1)).clamp(8, 32) as f32;
                vec![topview::draw(&world, topview::View { corner: [0.0; 2], size: [w as f32, d as f32], scale, open: true })]
            }
            Place::Model(_) | Place::Sound(..) | Place::World(_) => bail!("Keine Textur"),
        };
        list.iter_mut().filter(|t: &&mut Texture| t.format == "BC5").for_each(bntx::complete_normals);
        Ok(list)
    }

    fn load_sound(&self, asset: usize) -> Result<Sound> {
        let Place::Sound(bank, at) = self.place(asset)? else { bail!("Kein Ton") };
        let stream = bank.stream.map(|s| self.archive.view(s)).transpose()?;
        ktsr::load(&self.archive.read(bank.file)?, stream, *at)
    }
}

/// The value of "name = Pokopia"
fn title(ini: &str) -> Option<String> {
    let value = |l: &str| l.split_once('=').filter(|(k, _)| k.trim() == "name").map(|(_, v)| v.trim().to_owned());
    ini.lines().find_map(value).filter(|n| !n.is_empty())
}

struct ModelLink {
    geometry: u32,
    parts: Option<u32>,
    list: Option<u32>,
}

/// Labels of the named models that use a texture
fn owners(models: &[(u32, &ModelLink, Vec<Option<u32>>)], names: &Names) -> HashMap<u32, BTreeSet<String>> {
    let mut out: HashMap<u32, BTreeSet<String>> = HashMap::new();
    for (id, _, textures) in models {
        let Some(path) = names.models.get(id) else { continue };
        for t in textures.iter().flatten() {
            out.entry(*t).or_default().insert(names.model(path).1);
        }
    }
    out
}

/// The named model that shares most textures with a nameless one. Textures of
/// many models say nothing.
fn relative(textures: &[Option<u32>], owners: &HashMap<u32, BTreeSet<String>>) -> Option<String> {
    let mut count: BTreeMap<&String, usize> = BTreeMap::new();
    let own: BTreeSet<u32> = textures.iter().flatten().copied().collect();
    own.iter().filter_map(|t| owners.get(t)).filter(|o| o.len() < 4).flatten().for_each(|o| *count.entry(o).or_default() += 1);
    let best = count.values().max()?;
    Some(count.iter().find(|c| c.1 == best)?.0.to_string())
}

/// What the object databases connect
#[derive(Default)]
struct Links {
    models: HashMap<u32, ModelLink>,
    /// File with the texture numbers of a texture set
    lists: HashMap<u32, u32>,
    /// File of a texture
    textures: HashMap<u32, u32>,
    /// File of a picture and the one with its name
    pictures: HashSet<(u32, u32)>,
    /// File of an animation
    motions: HashMap<u32, u32>,
    sounds: HashMap<u32, Bank>,
}

impl Links {
    fn read(archive: &Archive) -> Self {
        let read = |id: u32| {
            let mut out = Self::default();
            // Damaged databases keep what was read before the damage.
            let _ = objects::each(&archive.read(id).unwrap_or_default(), |o| match o.kind {
                DISPLAYSET => {
                    if let Some(geometry) = o.link(GEOMETRY) {
                        out.models.insert(o.id, ModelLink { geometry, parts: o.link(PARTS), list: o.link(TEXTURE_SET) });
                    }
                }
                TEXTURE_LIST => out.lists.extend(o.link(LIST_FILE).map(|f| (o.id, f))),
                STATIC_TEXTURE => out.textures.extend(o.link(TEXTURE_FILE).map(|f| (o.id, f))),
                PICTURE => out.pictures.extend(o.link(PICTURE_FILE).zip(o.link(PICTURE_INFO))),
                SOUND_BANK => {
                    if let Some(file) = o.link(BANK_FILE) {
                        out.sounds.insert(o.id, Bank { file, stream: o.link(STREAM_FILE) });
                    }
                }
                MOTION => out.motions.extend(o.link(MOTION_FILE).map(|f| (o.id, f))),
                _ => {}
            });
            out
        };
        let join = |mut a: Self, b: Self| {
            a.models.extend(b.models);
            a.lists.extend(b.lists);
            a.textures.extend(b.textures);
            a.pictures.extend(b.pictures);
            a.motions.extend(b.motions);
            a.sounds.extend(b.sounds);
            a
        };
        archive.of_kind(OBJECTS).into_par_iter().map(read).reduce(Self::default, join)
    }

    /// Texture files of a texture set in the order the materials count them.
    fn textures(&self, archive: &Archive, set: Option<u32>) -> Vec<Option<u32>> {
        let list = set.and_then(|s| self.lists.get(&s)).and_then(|f| archive.read(*f).ok()).unwrap_or_default();
        let mut out = Vec::new();
        for (i, id) in list.as_chunks::<8>().0.iter().filter_map(|e| Some((e.u32_at(0).ok()? as usize, e.u32_at(4).ok()?))) {
            if i < 4096 {
                out.resize(out.len().max(i + 1), None);
                out[i] = self.textures.get(&id).copied().filter(|f| archive.contains(*f));
            }
        }
        out
    }
}

/// Name of a picture; sheets with many small ones have no name of their own.
fn picture_name(d: &[u8]) -> Option<String> {
    let name = d.get(4..68)?.split(|b| *b == 0).next()?;
    Some(String::from_utf8_lossy(name).into_owned()).filter(|n| !n.is_empty())
}

/// Texts of the game
#[derive(Default)]
struct Names {
    /// Internal names of models by object
    models: HashMap<u32, String>,
    parts: HashMap<u32, String>,
    species: Vec<String>,
    /// German names by internal names, for models named like an item
    props: HashMap<String, String>,
}

impl Names {
    fn read(tables: Option<&Tables>, links: &Links) -> Self {
        let Some(t) = tables else { return Self::default() };
        let column = |(file, cells, column): (usize, usize, usize)| -> Vec<String> {
            t.texts(file, cells, column).unwrap_or_default().iter().map(|n| plain(n)).collect()
        };
        let (rows, japanese) = (column(SPECIES), column(ITEMS_JAPANESE));
        let (mut out, items) = (Self::default(), column(ITEMS));
        // The first two rows are placeholders.
        let row = |number: usize| if number < LATE { number + 1 } else { LATE_ROWS.get(number - LATE).map_or(0, |r| *r as usize + 1) };
        out.species = (0..LATE + LATE_ROWS.len()).map(|n| rows.get(row(n)).filter(|_| n > 0).cloned().unwrap_or_default()).collect();

        for file in NAME_FILES {
            for name in words(&t.read(file).unwrap_or_default()) {
                // Some versions of a model are not mentioned anywhere.
                for name in siblings(&name) {
                    let id = hash(&format!("CE1ResourceModel［{name}］"));
                    if links.models.contains_key(&id) {
                        out.models.insert(id, name);
                    }
                }
            }
        }
        let parts = PART_NAMES.iter().flat_map(|f| words(&t.read(*f).unwrap_or_default()).collect::<Vec<_>>());
        out.parts = parts.chain(MORE_PARTS.map(String::from)).map(|w| (hash(&w), w)).collect();

        let german: HashMap<&String, &String> = japanese.iter().zip(&items).filter(|(j, g)| !j.is_empty() && !g.is_empty()).collect();
        let (labels, names) = (column((PROPS.0, PROPS.1, 0)), column((PROPS.0, PROPS.1, 1)));
        out.props = names.into_iter().zip(&labels).filter_map(|(n, l)| Some((n, (*german.get(l)?).clone()))).collect();
        out
    }

    /// Group and label of a model by its internal name
    fn model(&self, path: &str) -> (&'static str, String) {
        let digits = path.get(2..7).filter(|d| d.bytes().all(|b| b.is_ascii_digit()));
        let (Some(digits), Some(kind)) = (digits, path.get(..2)) else {
            return (if path.starts_with("PC_") { GROUPS[2] } else { GROUPS[6] }, path.to_owned());
        };
        let number: usize = digits.parse().unwrap_or(0);
        let rest = path[7..].trim_start_matches('_');
        if kind == "PM" {
            // "FUSHIGIBANA_01_00": the numbers are the form and its version.
            let look = rest.trim_start_matches(|c: char| !c.is_ascii_digit());
            let look = if look == "00_00" { String::new() } else { format!(" · {look}") };
            let name = self.species.get(number).filter(|n| !n.is_empty());
            return (POKEMON, format!("{number:04} {}{look}", name.map_or(rest, |n| n)));
        }
        let group = match (kind, number) {
            ("PC", ..20000) => GROUPS[1],
            ("PC" | "AP", _) => GROUPS[2],
            ("BP", ..1000) => GROUPS[3],
            ("BP", ..10000) => GROUPS[4],
            ("BP", _) => GROUPS[5],
            _ => GROUPS[6],
        };
        let german = self.props.get(path).map_or(String::new(), |g| format!("{g} · "));
        (group, format!("{digits} {german}{rest}"))
    }

    /// "0725_11_00_00" -> "0658 Quajutsu · 11_00_00"
    fn icon(&self, name: &str) -> Option<String> {
        let (number, look) = name.split_once('_')?;
        let number = species_of_icon(number.parse().ok()?);
        let species = self.species.get(number).filter(|n| !n.is_empty())?;
        let look = if look == "00_00_00" { String::new() } else { format!(" · {look}") };
        Some(format!("{number:04} {species}{look}"))
    }

    /// Group and label of a picture by its name
    fn picture(&self, path: &str) -> (&'static str, String) {
        let (start, group) = PICTURE_GROUPS.iter().find(|(start, _)| path.starts_with(start)).unwrap_or(&PICTURE_GROUPS[13]);
        let rest = &path[start.len()..];
        if group.starts_with(POKEMON) {
            return (group, self.icon(rest).unwrap_or_else(|| rest.to_owned()));
        }
        // The numbers of item pictures are not the ones of the item names.
        let rest = if *start == "item_" { rest.trim_end_matches("_m") } else { rest };
        (group, if rest.is_empty() { path } else { rest }.to_owned())
    }
}

/// Readable texts in a file
fn words(d: &[u8]) -> impl Iterator<Item = String> {
    d.split(|b| *b == 0).filter(|w| w.len() > 4 && w.len() < 80 && w.is_ascii()).map(|w| String::from_utf8_lossy(w).into_owned())
}

/// The name itself and the ones that differ in the last number.
fn siblings(name: &str) -> Vec<String> {
    let mut out = vec![name.to_owned()];
    if let Some((start, end)) = name.rsplit_once('_').filter(|(_, e)| e.len() == 2 && e.bytes().all(|b| b.is_ascii_digit())) {
        out.extend((0..3).map(|i| format!("{start}_{i:02}")).filter(|n| n[start.len() + 1..] != *end));
    }
    out
}

/// Which parts of a model are shown. Expressions, open and closed wings and
/// the like are different parts of which the game shows one.
#[derive(Default)]
struct Choice {
    /// Groups that belong to the normal look
    normal: Vec<usize>,
    /// The other ones: label, group and the group it replaces
    others: Vec<(String, usize, Option<usize>)>,
}

/// Endings of names that stand for a state, the usual one first.
const STATES: [&str; 18] = [
    "Open", "On", "A", "Close", "Off", "Half", "Happy", "Anger", "Sad", "Surprised", "Unique", "B", "C", "D", "E", "F", "G", "H",
];
/// Parts for special moments that are not named as a state
const RARE: [&str; 8] = ["Tears", "Vine", "Kairiki", "Nabe", "Fire", "Smoke", "FireBall", "Tongue"];

impl Choice {
    fn of(groups: &[Group], names: &HashMap<u32, String>) -> Self {
        let mut out = Self::default();
        let mut families: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        let label = |i: usize| names.get(&groups[i].name).map_or_else(|| format!("Teil {}", i + 1), |n| n.trim_start_matches("P_").replace('_', " "));
        let whole = names.get(&groups.first().map_or(0, |g| g.name)).is_some_and(|n| n == "default");
        for i in 0..groups.len() {
            let name = label(i);
            // "L Wing Close" is a state of "L Wing", "Eye Sad01" one of "Eye".
            let (family, last) = name.rsplit_once(' ').unwrap_or(("", &name));
            let state = STATES.iter().position(|s| *s == last.trim_end_matches(|c: char| c.is_ascii_digit()));
            match state {
                Some(state) => families.entry(family.to_owned()).or_default().push((state, i)),
                // Clothing is there once for every kind of hair, only moved a bit.
                None if !whole && i > 0 && (groups.len() > 5 || label(0) == "Hat") => {}
                None if RARE.contains(&last) => out.others.push((name, i, None)),
                None => out.normal.push(i),
            }
        }
        for list in families.values() {
            // Without an usual state the base already contains it.
            let usual = list.iter().min().filter(|(state, _)| *state < 3).map(|(_, i)| *i);
            out.normal.extend(usual);
            out.others.extend(list.iter().filter(|(_, i)| Some(*i) != usual).map(|(_, i)| (label(*i), *i, usual)));
        }
        out.others.sort_by_key(|o| o.1);
        out
    }

    fn labels(&self) -> Vec<String> {
        if self.others.is_empty() {
            return Vec::new();
        }
        std::iter::once("Normal".to_owned()).chain(self.others.iter().map(|o| o.0.clone())).collect()
    }

    /// Numbers of the visible meshes; `None` for all.
    fn meshes(&self, groups: &[Group], variant: usize) -> Option<HashSet<usize>> {
        let other = variant.checked_sub(1).and_then(|v| self.others.get(v));
        let shown = self.normal.iter().copied().filter(|i| other.is_none_or(|o| o.2 != Some(*i))).chain(other.map(|o| o.1));
        (!groups.is_empty()).then(|| shown.flat_map(|i| groups[i].meshes.iter().copied()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{archive, objects::tests::database};
    use super::*;

    fn groups(names: &[&str]) -> (Vec<Group>, HashMap<u32, String>) {
        let list = names.iter().enumerate().map(|(i, n)| Group { name: hash(n), meshes: vec![i] }).collect();
        (list, names.iter().filter(|n| !n.starts_with('?')).map(|n| (hash(n), n.to_string())).collect())
    }

    #[test]
    fn one_state_of_every_part_is_shown() {
        let look = |names: &[&str]| {
            let (list, names) = groups(names);
            let c = Choice::of(&list, &names);
            let shown = |v| c.meshes(&list, v).map(|m| m.into_iter().collect::<BTreeSet<_>>());
            (shown(0), c.labels(), (1..c.labels().len()).map(|v| shown(v).unwrap()).collect::<Vec<_>>())
        };
        let set = |l: &[usize]| l.iter().copied().collect::<BTreeSet<_>>();
        let eyes = look(&["default", "P_Eye_Close", "P_Eye_Open", "P_Eye_Sad01"]);
        assert_eq!((eyes.0, eyes.1), (Some(set(&[0, 2])), ["Normal", "Eye Close", "Eye Sad01"].map(String::from).to_vec()));
        assert_eq!(eyes.2, [set(&[0, 1]), set(&[0, 3])]);
        // Open eyes that are part of the base, a part without a name
        assert_eq!(look(&["default", "P_Eye_Close", "?"]).0, Some(set(&[0, 2])));
        // Hats have a version for every kind of hair.
        assert_eq!((look(&["P_Hat", "?1", "?2"]).0, look(&["P_Hat", "?1"]).1), (Some(set(&[0])), Vec::new()));
        assert_eq!(look(&[]).0, None);
    }

    #[test]
    fn names_tell_group_and_label() {
        let mut n = Names { species: vec![String::new(); 700], ..Default::default() };
        n.species[25] = "Pikachu".into();
        n.species[658] = "Quajutsu".into();
        n.props.insert("BP02001_A01_BED00_00".into(), "Holzbett".into());
        assert_eq!(n.model("PM00025_PIKACHU_00_00"), (POKEMON, "0025 Pikachu".into()));
        assert_eq!(n.model("PM00025_PIKACHU_00_01"), (POKEMON, "0025 Pikachu · 00_01".into()));
        assert_eq!(n.model("PM00026_RAICHU_00_00"), (POKEMON, "0026 RAICHU_00_00".into()));
        assert_eq!(n.model("BP02001_A01_BED00_00"), ("Einrichtung & Bauteile", "02001 Holzbett · A01_BED00_00".into()));
        assert_eq!(n.model("PC_HAIR_0001"), ("Frisuren & Kleidung", "PC_HAIR_0001".into()));
        assert_eq!(n.model("ä"), ("Gegenstände", "ä".into()));
        assert_eq!(n.picture("item_0001_m"), ("Items", "0001".into()));
        assert_eq!(n.picture("icon_poke_0725_11_00_00"), ("Pokémon · Porträts", "0658 Quajutsu · 11_00_00".into()));
        assert_eq!(n.picture("icon_poke_blank"), ("Pokémon · Porträts", "blank".into()));
        assert_eq!(n.picture("8000_title_logo"), ("Oberfläche", "8000_title_logo".into()));
    }

    #[test]
    fn lit_colors_keep_the_transparency() {
        let t = |rgba: [u8; 4], width| Texture { name: String::new(), width, height: 1, rgba: rgba.repeat(width as usize), format: String::new() };
        let (dark, lit) = (t([1, 1, 1, 9], 1), t([5, 5, 5, 255], 1));
        assert_eq!(merge(Some(&dark), Some(&lit)).unwrap().rgba, [5, 5, 5, 9]);
        assert_eq!(merge(Some(&t([1; 4], 2)), Some(&lit)).unwrap().rgba, lit.rgba);
        assert_eq!((merge(Some(&dark), None).unwrap().rgba, merge(None, None).is_none()), (dark.rgba, true));
    }

    #[test]
    fn a_game_is_read_from_its_archive() {
        let dir = std::env::temp_dir().join(format!("pkm-pokopia-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut info = 1u32.to_le_bytes().to_vec();
        info.extend(b"seal_0250");
        info.resize(108, 0);
        let pairs: Vec<u8> = [0u32, 20, 1, 99].iter().flat_map(|n| n.to_le_bytes()).collect();
        let links = database(&[
            (10, DISPLAYSET, &[(GEOMETRY, 1), (TEXTURE_SET, 11)]),
            (12, DISPLAYSET, &[(GEOMETRY, 77)]),
            (11, TEXTURE_LIST, &[(LIST_FILE, 2)]),
            (20, STATIC_TEXTURE, &[(TEXTURE_FILE, 3)]),
            (30, PICTURE, &[(PICTURE_FILE, 3), (PICTURE_INFO, 4)]),
            (40, SOUND_BANK, &[(BANK_FILE, 6)]),
        ]);
        let picture = g1t::tests::plain([9, 8, 7, 0]);
        let bank = ktsr::tests::bank(5, b"SE_SYS_OK");
        let files: [(u32, u32, &[u8]); 6] = [(1, archive::MODEL, &g1m::tests::triangle()), (2, 0, &pairs), (3, archive::TEXTURE, &picture), (4, 0, &info), (5, OBJECTS, &links), (6, archive::SOUNDS, &bank)];
        archive::tests::write(&dir.join("base/romfs/motor_asset_re/KIDS"), &files);
        std::fs::write(dir.join("game.ini"), "# x\nname = Pokopia\n").unwrap();
        let s = KatanaSource::open(&dir).unwrap();
        // The model without geometry is left out.
        let list: Vec<_> = s.assets().iter().map(|a| (a.kind, a.group.as_str(), a.name.as_str())).collect();
        assert_eq!(list, [(Kind::Model, NAMELESS, "0000000a"), (Kind::Texture, "Sticker", "0250"), (Kind::Texture, "Modell · Ohne Namen", "0000000a"), (Kind::Sound, "Effekte · Menü", "SE_SYS_OK")]);
        assert_eq!(s.title(), "Pokopia");
        let m = s.load_model(0, 0).unwrap().model;
        assert_eq!((m.vertices.len(), m.indices.len(), m.materials[0].texture, m.materials[0].alpha), (3, 3, Some(0), Alpha::Opaque));
        // Alpha of zero everywhere is no transparency.
        assert_eq!(&m.textures[0].rgba[..4], [9, 8, 7, 255]);
        assert_eq!((s.load_sound(3).unwrap().samples.len(), s.load_sound(0).is_err(), s.load_textures(3).is_err()), (4, true, true));
        assert_eq!((s.load_textures(1).unwrap().len(), s.load_textures(2).unwrap().len(), s.load_textures(0).is_err()), (1, 1, true));
        drop(s);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
