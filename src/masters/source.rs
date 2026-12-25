//! Asset catalog of a folder with MMD models, one subfolder per model.

use super::pmx;
use crate::audio::Sound;
use crate::library::{Asset, Kind, LoadedModel, Source};
use crate::scene::Texture;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// One file of a model, e.g. in the colors of the EX version
struct Look {
    ex: bool,
    t_pose: bool,
    file: PathBuf,
}

/// A character in one outfit
struct Entry {
    title: Title,
    looks: Vec<Look>,
}

pub struct PackSource {
    title: String,
    /// Written by the download, other folders may have their own
    credits: Option<String>,
    assets: Vec<Asset>,
    /// Entry of an asset; pictures belong to a single look.
    locs: Vec<(usize, Option<usize>)>,
    entries: Vec<Entry>,
}

/// What the name of a folder says: "095 Caitlin (Halloween) EX"
#[derive(Clone, Debug, PartialEq)]
struct Title {
    number: Option<u32>,
    name: String,
    ex: bool,
}

impl Title {
    fn read(folder: &str) -> Self {
        let digits = folder.bytes().take_while(u8::is_ascii_digit).count();
        let (number, mut rest) = match folder[digits..].split_once(' ') {
            // "002_40 Summer Season Lyra": the outfit has a number as well.
            Some((outfit, rest)) if digits > 0 && (outfit.is_empty() || outfit.starts_with('_')) => (folder[..digits].parse().ok(), rest),
            _ => (None, folder),
        };
        rest = rest.trim_start_matches("(Bonus Model)").trim();
        let mut words: Vec<&str> = rest.split_whitespace().collect();
        let at = words.iter().position(|w| *w == "EX");
        if let Some(i) = at {
            words.remove(i);
            // "EX Outfit" is the same as "EX".
            if words[i..] == ["Outfit"] {
                words.pop();
            }
        }
        // A typo of the pack
        words.iter_mut().filter(|w| **w == "Catlin").for_each(|w| *w = "Caitlin");
        let name = match &words[..] {
            ["Summer", "Season", who @ ..] if !who.is_empty() => format!("{} (Summer Season)", who.join(" ")),
            all => all.join(" "),
        };
        Self { number, name, ex: at.is_some() }
    }

    /// The same for all looks of an outfit, however it is written
    fn key(&self) -> (Option<u32>, String) {
        (self.number, self.name.to_lowercase().replace(['(', ')'], ""))
    }

    fn label(&self) -> String {
        self.number.map_or_else(|| self.name.clone(), |n| format!("{n:03} {}", self.name))
    }

    fn group(&self) -> &'static str {
        let Some(number) = self.number else { return "Weitere Modelle" };
        // Classes of trainers and other people without a story
        if matches!(number, 69..=86 | 93 | 103 | 104 | 265 | 280 | 281 | 500..=699) {
            return "Nebenfiguren";
        }
        const OUTFITS: [(&str, &[&str]); 7] = [
            ("Kostüme · Sygna Suit", &["sygna suit"]),
            ("Kostüme · Arc Suit", &["arc suit"]),
            ("Kostüme · Champ", &["champion"]),
            ("Kostüme · Akademie", &["academy"]),
            ("Kostüme · Jubiläum", &["anniversary"]),
            ("Kostüme · Saison", &[
                "season", "summer", "fall 20", "halloween", "holidays", "christmas", "new year", "palentines", "swimsuit",
            ]),
            ("Kostüme · Spezial", &["special costume"]),
        ];
        let name = self.name.to_lowercase();
        OUTFITS.iter().find(|o| o.1.iter().any(|w| name.contains(w))).map_or(FIRST, |o| o.0)
    }
}

const FIRST: &str = "Charaktere";

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut list: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    list.sort();
    list
}

fn has_extension(p: &Path, wanted: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(wanted))
}

/// Whether a subfolder holds a model, also in a pack that is still incomplete
pub fn is_pack(dir: &Path) -> bool {
    // Asked for every frame of the start page, so stop at the first model.
    let list = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten();
    let folders = list(dir).filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
    folders.into_iter().any(|d| list(&d.path()).any(|e| has_extension(&e.path(), "pmx")))
}

impl PackSource {
    pub fn open(dir: &Path) -> Result<Self> {
        let mut entries: Vec<Entry> = Vec::new();
        for folder in files(dir).into_iter().filter(|p| p.is_dir()) {
            let title = Title::read(&folder.file_name().unwrap_or_default().to_string_lossy());
            for file in files(&folder).into_iter().filter(|p| has_extension(p, "pmx")) {
                let stem = file.file_stem().unwrap_or_default().to_string_lossy().to_uppercase();
                let look = Look { ex: title.ex, t_pose: stem.contains("T-POSE"), file };
                let same = |l: &Look| (l.ex, l.t_pose) == (look.ex, look.t_pose);
                // Some outfits are there twice; both are shown.
                match entries.iter_mut().find(|e| e.title.key() == title.key() && !e.looks.iter().any(same)) {
                    Some(e) => e.looks.push(look),
                    None => entries.push(Entry { title: title.clone(), looks: vec![look] }),
                }
            }
        }
        if entries.is_empty() {
            bail!("In diesem Ordner sind keine PMX-Modelle.");
        }
        entries.iter_mut().for_each(|e| e.looks.sort_by_key(|l| (l.ex, l.t_pose)));
        entries.sort_by_key(|e| (e.title.group() != FIRST, e.title.number.is_none(), e.title.number, e.title.name.clone()));

        let (mut assets, mut locs) = (Vec::new(), Vec::new());
        for kind in [Kind::Model, Kind::Texture] {
            let mut before = (String::new(), 1);
            for (i, e) in entries.iter().enumerate() {
                let mut name = e.title.label();
                if before.0 == name {
                    before.1 += 1;
                    name += &format!(" ({})", before.1);
                } else {
                    before = (name.clone(), 1);
                }
                let place = |l: &Look| l.file.strip_prefix(dir).unwrap_or(&l.file).to_string_lossy().replace('\\', "/");
                let group = e.title.group().to_owned();
                if kind == Kind::Model {
                    // All looks can be found by their path.
                    let path = e.looks.iter().map(place).collect::<Vec<_>>().join("\n");
                    let only = if e.looks.iter().all(|l| l.ex) { " · EX" } else { "" };
                    assets.push(Asset { kind, group, name: name + only, path });
                    locs.push((i, None));
                    continue;
                }
                for (k, l) in e.looks.iter().enumerate().filter(|(_, l)| !l.t_pose) {
                    let name = if l.ex { format!("{name} · EX") } else { name.clone() };
                    assets.push(Asset { kind, group: group.clone(), name, path: place(l) });
                    locs.push((i, Some(k)));
                }
            }
        }
        let title = dir.file_name().map_or_else(|| "Modelle".into(), |n| n.to_string_lossy().into_owned());
        let credits = std::fs::read_to_string(dir.join("CREDITS.txt")).ok();
        Ok(Self { title, credits, assets, locs, entries })
    }
}

impl Look {
    fn label(&self) -> String {
        let pose = if self.t_pose { " (T-Pose)" } else { "" };
        format!("{}{pose}", if self.ex { "EX" } else { "Normal" })
    }

    /// The pictures next to the model and in folders below
    fn pictures(&self) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for p in files(self.file.parent().unwrap_or(&self.file)) {
            let inside = if p.is_dir() { files(&p) } else { vec![p] };
            found.extend(inside.into_iter().filter(|p| has_extension(p, "png")));
        }
        found
    }
}

fn picture(path: &Path) -> Result<Texture> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let image = image::ImageReader::open(path)?.with_guessed_format()?.decode().with_context(|| name.clone())?;
    let image = image.into_rgba8();
    Ok(Texture { name, width: image.width(), height: image.height(), rgba: image.into_raw(), format: "PNG".into() })
}

impl Source for PackSource {
    fn unit(&self) -> f32 {
        // Judged by the size of the characters
        0.1
    }
    fn title(&self) -> String {
        self.title.clone()
    }
    fn platform(&self) -> &'static str {
        PLATFORM
    }
    fn assets(&self) -> &[Asset] {
        &self.assets
    }
    fn credits(&self) -> Option<String> {
        self.credits.clone()
    }

    fn load_model(&self, asset: usize, variant: usize) -> Result<LoadedModel> {
        let e = &self.entries[self.locs.get(asset).context("asset")?.0];
        let look = e.looks.get(variant).context("variant")?;
        let pictures = look.pictures();
        // The files only name pictures; none is opened outside of the folder.
        let mut find = |path: &str| {
            let wanted = path.rsplit(['/', '\\']).next()?.to_lowercase();
            let p = pictures.iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == wanted))?;
            picture(p).ok()
        };
        let mut model = pmx::load(&std::fs::read(&look.file)?, &mut find)?;
        if model.name.trim().is_empty() {
            model.name = e.title.name.clone();
        }
        let variants = if e.looks.len() > 1 { e.looks.iter().map(Look::label).collect() } else { Vec::new() };
        Ok(LoadedModel { model, clips: Vec::new(), variants })
    }

    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        let (entry, Some(look)) = *self.locs.get(asset).context("asset")? else { bail!("not a texture") };
        self.entries[entry].looks[look].pictures().iter().map(|p| picture(p)).collect()
    }

    fn load_sound(&self, _asset: usize) -> Result<Sound> {
        bail!("not a sound")
    }
}

pub const PLATFORM: &str = "Modellpaket";

#[cfg(test)]
mod tests {
    use super::*;

    fn title(folder: &str) -> (String, bool, &'static str) {
        let t = Title::read(folder);
        (t.label(), t.ex, t.group())
    }

    #[test]
    fn folders_tell_name_and_outfit() {
        assert_eq!(title("89 N"), ("089 N".into(), false, "Charaktere"));
        assert_eq!(title("091 Cynthia EX"), ("091 Cynthia".into(), true, "Charaktere"));
        assert_eq!(title("19 Brendan EX Outfit"), ("019 Brendan".into(), true, "Charaktere"));
        assert_eq!(title("08 Erika EX Season Outfit"), ("008 Erika Season Outfit".into(), true, "Kostüme · Saison"));
        assert_eq!(title("002_40 Summer Season Lyra EX"), ("002 Lyra (Summer Season)".into(), true, "Kostüme · Saison"));
        assert_eq!(title("14 Cheren (Neo Champion)"), ("014 Cheren (Neo Champion)".into(), false, "Kostüme · Champ"));
        assert_eq!(title("35 Lt. Surge"), ("035 Lt. Surge".into(), false, "Charaktere"));
        assert_eq!(title("538 Team Galactic Grunt (M)"), ("538 Team Galactic Grunt (M)".into(), false, "Nebenfiguren"));
        assert_eq!(title("(Bonus Model) Ash's Hat"), ("Ash's Hat".into(), false, "Weitere Modelle"));
        assert_eq!(title("150"), ("150".into(), false, "Weitere Modelle"));
        assert_eq!(title("EX"), ("".into(), true, "Weitere Modelle"));
    }

    #[test]
    fn looks_of_an_outfit_are_one_entry() {
        let dir = std::env::temp_dir().join(format!("pkm-pack-source-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let add = |folder: &str, file: &str| {
            std::fs::create_dir_all(dir.join(folder).join("Tex")).unwrap();
            std::fs::write(dir.join(folder).join(file), pmx::tests::sample()).unwrap();
            let color = if folder.contains("EX") { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
            image::RgbaImage::from_pixel(2, 2, image::Rgba(color)).save(dir.join(folder).join("Tex/body.png")).unwrap();
        };
        assert!(!is_pack(&dir));
        add("89 N", "N.pmx");
        add("089 N EX", "N EX.pmx");
        add("20 Hilbert Sygna Suit", "a.pmx");
        add("20 Hilbert (Sygna Suit)", "a.pmx");
        add("20 Hilbert (Sygna Suit) EX", "a.pmx");
        add("08 Erika", "Erika T-Pose.pmx");
        add("08 Erika", "Erika.pmx");
        assert!(is_pack(&dir));
        std::fs::write(dir.join("CREDITS.txt"), "Autoren").unwrap();
        let s = PackSource::open(&dir).unwrap();
        let names = |kind| s.assets.iter().filter(|a| a.kind == kind).map(|a| a.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(Kind::Model), ["008 Erika", "089 N", "020 Hilbert (Sygna Suit)", "020 Hilbert Sygna Suit"]);
        assert_eq!(names(Kind::Texture)[..3], ["008 Erika", "089 N", "089 N · EX"]);
        let load = |a, v| s.load_model(a, v).unwrap();
        assert_eq!(load(0, 0).variants, ["Normal", "Normal (T-Pose)"]);
        assert_eq!(load(1, 0).variants, ["Normal", "EX"]);
        assert_eq!((load(2, 0).variants.len(), load(3, 0).variants.len()), (2, 0));
        // Upper and lower case differ between model and file.
        assert_eq!(load(1, 0).model.textures[0].rgba[..4], [0, 0, 255, 255]);
        assert_eq!(load(1, 1).model.textures[0].rgba[..4], [255, 0, 0, 255]);
        assert_eq!(s.load_textures(6).unwrap()[0].rgba[..4], [255, 0, 0, 255]);
        assert!(s.load_model(0, 9).is_err() && s.load_textures(0).is_err());
        // The authors ask to be named, so exports tell who they are.
        let out = crate::batch::export(&s, &[0, 1], 0, &dir, &Default::default()).unwrap();
        assert_eq!((out.written, out.failed.len()), (2, 0));
        assert_eq!(std::fs::read_to_string(out.dir.join("CREDITS.txt")).unwrap(), "Autoren");
        let glb = gltf::Gltf::open(out.dir.join("089 N.glb")).unwrap();
        assert_eq!((glb.skins().count(), glb.images().count(), glb.materials().count()), (1, 1, 1));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
