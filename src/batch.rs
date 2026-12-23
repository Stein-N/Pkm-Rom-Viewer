//! Exports many models or textures of a game at once.

use crate::export;
use crate::library::{Kind, Source};
use crate::scene::Texture;
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// Shared with the window while an export runs.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Default, Debug)]
pub struct Summary {
    /// The new folder holding the files
    pub dir: PathBuf,
    /// Models or textures
    pub written: usize,
    /// More than `written` if textures consist of several pictures
    pub files: usize,
    /// Models or textures that could not be exported, with the reason
    pub failed: Vec<(String, String)>,
    /// Hints of the exporter and the number of models they apply to
    pub notes: BTreeMap<String, usize>,
    pub cancelled: bool,
}

/// Files of one asset: what follows its own path, and the content. An empty
/// string stands for the path itself.
type Files = Vec<(String, Vec<u8>)>;

/// Writes models as GLB and textures as PNG files into a new folder below
/// `parent`. The assets are of one kind; those from several groups get a
/// folder per group.
pub fn export(source: &dyn Source, list: &[usize], parent: &Path, progress: &Progress) -> Result<Summary> {
    let assets = source.assets();
    let Some(&first) = list.first() else { bail!("Nichts ausgewählt") };
    let textures = assets[first].kind == Kind::Texture;
    let groups: HashSet<&str> = list.iter().map(|&i| assets[i].group.as_str()).collect();
    let name = match groups.len() {
        1 => file_name(&assets[first].group),
        _ if textures => "Texturen".into(),
        _ => "Modelle".into(),
    };
    let dir = new_folder(parent, &name)?;

    let mut used = HashSet::new();
    let mut jobs = Vec::new();
    for &i in list {
        let folder = if groups.len() > 1 { dir.join(file_name(&assets[i].group)) } else { dir.clone() };
        jobs.push((i, unique(&mut used, folder, &file_name(&assets[i].name))));
    }

    let summary = Mutex::new(Summary { dir: dir.clone(), ..Default::default() });
    let fatal = Mutex::new(None);
    // Switch models take hundreds of megabytes each, so only a few at a time.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, if textures { 8 } else { 4 });
    rayon::ThreadPoolBuilder::new().num_threads(threads).build()?.install(|| {
        jobs.par_iter().for_each(|(i, path)| {
            if progress.cancel.load(Relaxed) {
                return;
            }
            let convert = || -> Result<(Files, Vec<String>)> {
                if textures {
                    return Ok((pictures(source.load_textures(*i)?)?, Vec::new()));
                }
                let node = path.file_name().unwrap_or_default().to_string_lossy();
                let out = export::glb(&source.load_model(*i, 0)?, &node, source.unit())?;
                Ok((vec![(".glb".into(), out.glb)], out.notes))
            };
            // One damaged asset must not end the whole export.
            let result = catch_unwind(AssertUnwindSafe(convert))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("beschädigt oder nicht unterstützt")));
            match result {
                Ok((files, notes)) => {
                    for (end, data) in &files {
                        let mut full = path.clone().into_os_string();
                        full.push(end);
                        // A full disk or a missing folder would fail every time.
                        if let Err(e) = write(Path::new(&full), data) {
                            progress.cancel.store(true, Relaxed);
                            fatal.lock().unwrap().get_or_insert(e);
                            return;
                        }
                        progress.bytes.fetch_add(data.len() as u64, Relaxed);
                    }
                    let mut s = summary.lock().unwrap();
                    s.written += 1;
                    s.files += files.len();
                    for n in notes {
                        *s.notes.entry(n).or_default() += 1;
                    }
                }
                Err(e) => summary.lock().unwrap().failed.push((assets[*i].name.clone(), format!("{e:#}"))),
            }
            progress.done.fetch_add(1, Relaxed);
        });
    });

    let mut summary = summary.into_inner().unwrap();
    if summary.written == 0 {
        // Only removes empty folders.
        for folder in jobs.iter().filter_map(|j| j.1.parent()).chain([dir.as_path()]) {
            let _ = std::fs::remove_dir(folder);
        }
    }
    if let Some(e) = fatal.into_inner().unwrap() {
        return Err(e.context(format!("Export nach {} {} abgebrochen", summary.written, if textures { "Texturen" } else { "Modellen" })));
    }
    summary.failed.sort();
    summary.cancelled = summary.written + summary.failed.len() < list.len();
    Ok(summary)
}

/// PNG files of a texture. A variant or two stand beside each other, larger
/// sets get a folder.
fn pictures(mut list: Vec<Texture>) -> Result<Files> {
    if list.is_empty() {
        bail!("enthält keine Bilder");
    }
    let count = list.len();
    let mut used = HashSet::new();
    let png = |t: &mut Texture| {
        if t.is_invisible() {
            t.make_opaque();
        }
        let end = match count {
            1 => String::new(),
            2 => format!(" – {}", file_name(&t.name)),
            _ => format!("{}{}", std::path::MAIN_SEPARATOR, file_name(&t.name)),
        };
        let end = unique(&mut used, PathBuf::new(), &end.replace(std::path::MAIN_SEPARATOR, "/"));
        let mut data = std::io::Cursor::new(Vec::new());
        image::write_buffer_with_format(&mut data, &t.rgba, t.width, t.height, image::ExtendedColorType::Rgba8, image::ImageFormat::Png)?;
        Ok((format!("{}.png", end.to_string_lossy()), data.into_inner()))
    };
    list.iter_mut().map(png).collect()
}

/// Leaves no half-written file under the final name.
fn write(path: &Path, data: &[u8]) -> Result<()> {
    let part = path.with_added_extension("part");
    let result = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&part, data))
        .and_then(|()| std::fs::rename(&part, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result.with_context(|| format!("{} lässt sich nicht schreiben", path.display()))
}

/// Creates a folder that did not exist before, so nothing gets overwritten.
fn new_folder(parent: &Path, name: &str) -> Result<PathBuf> {
    for n in 1.. {
        let dir = parent.join(if n == 1 { name.to_owned() } else { format!("{name} ({n})") });
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e).with_context(|| format!("{} lässt sich nicht anlegen", dir.display())),
        }
    }
    unreachable!()
}

/// Path without an extension that no other asset has. Windows does not tell
/// upper and lower case apart.
fn unique(used: &mut HashSet<String>, folder: PathBuf, name: &str) -> PathBuf {
    (1..)
        .map(|n| folder.join(if n == 1 { name.to_owned() } else { format!("{name} ({n})") }))
        .find(|p| used.insert(p.to_string_lossy().to_lowercase()))
        .unwrap()
}

/// Turns the name of an asset into one that Windows accepts for files.
pub fn file_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let clean = clean.trim_end_matches(['.', ' ']);
    let stem = clean.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit());
    if clean.is_empty() || numbered || ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) {
        return format!("_{clean}");
    }
    clean.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Sound;
    use crate::library::{Asset, Kind, LoadedModel};
    use crate::scene::{Model, Rig, Texture};

    struct Fake(Vec<Asset>);

    impl Source for Fake {
        fn unit(&self) -> f32 {
            1.0
        }
        fn title(&self) -> String {
            String::new()
        }
        fn platform(&self) -> &'static str {
            ""
        }
        fn assets(&self) -> &[Asset] {
            &self.0
        }
        fn load_model(&self, i: usize, _: usize) -> Result<LoadedModel> {
            match self.0[i].name.as_str() {
                "kaputt" => bail!("kaputt"),
                "panik" => panic!("panik"),
                _ => {
                    let model = Model {
                        name: String::new(), vertices: Vec::new(), indices: Vec::new(), meshes: Vec::new(),
                        materials: Vec::new(), textures: Vec::new(), joint_names: Vec::new(), rest: Vec::new(),
                        rig: Rig::Tree(Default::default()),
                    };
                    Ok(LoadedModel { model, clips: Vec::new(), variants: Vec::new() })
                }
            }
        }
        fn load_textures(&self, i: usize) -> Result<Vec<Texture>> {
            // The name lists the pictures.
            let picture = |n: &str| Texture { name: n.into(), width: 1, height: 1, rgba: vec![1, 2, 3, 0], format: String::new() };
            Ok(self.0[i].name.split_whitespace().skip(1).map(picture).collect())
        }
        fn load_sound(&self, _: usize) -> Result<Sound> {
            bail!("")
        }
    }

    fn fake(list: &[(&str, &str)]) -> Fake {
        let asset = |(g, n): &(&str, &str)| Asset { kind: Kind::Model, group: (*g).into(), name: (*n).into(), path: String::new() };
        Fake(list.iter().map(asset).collect())
    }

    fn folder(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pkm-rom-viewer-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        out.sort();
        out
    }

    #[test]
    fn damaged_models_do_not_stop_the_rest() {
        let dir = folder("damaged");
        let source = fake(&[("a", "tv"), ("a", "kaputt"), ("a", "panik"), ("a", "TV")]);
        let progress = Progress::default();
        let s = export(&source, &[0, 1, 2, 3], &dir, &progress).unwrap();
        assert_eq!((s.written, s.failed.len(), s.cancelled), (2, 2, false));
        assert_eq!(progress.done.load(Relaxed), 4);
        assert_eq!(files(&dir.join("a")), ["TV (2).glb", "tv.glb"]);
        // A second run leaves the first one alone.
        assert_eq!(export(&source, &[0], &dir, &progress).unwrap().dir, dir.join("a (2)"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn groups_get_their_own_folders() {
        let dir = folder("groups");
        let source = fake(&[("a", "x"), ("b/c", "x")]);
        let s = export(&source, &[0, 1], &dir, &Progress::default()).unwrap();
        assert_eq!(s.dir, dir.join("Modelle"));
        assert_eq!(files(&s.dir), ["a", "b_c"]);
        assert_eq!(files(&s.dir.join("b_c")), ["x.glb"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn textures_become_pictures() {
        let dir = folder("textures");
        let mut source = fake(&[("Items", "Ball a"), ("Items", "Paar a b"), ("Items", "Menü a A c/d"), ("Items", "leer")]);
        source.0.iter_mut().for_each(|a| a.kind = Kind::Texture);
        let s = export(&source, &[0, 1, 2, 3], &dir, &Progress::default()).unwrap();
        assert_eq!((s.written, s.files, s.failed.len()), (3, 6, 1));
        assert_eq!(files(&s.dir), ["Ball a.png", "Menü a A c_d", "Paar a b – a.png", "Paar a b – b.png"]);
        assert_eq!(files(&s.dir.join("Menü a A c_d")), ["A (2).png", "a.png", "c_d.png"]);
        // Pictures without any opaque pixel would look empty.
        assert_eq!(image::open(s.dir.join("Ball a.png")).unwrap().to_rgba8().into_raw(), [1, 2, 3, 255]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cancelling_leaves_no_empty_folder() {
        let dir = folder("cancel");
        let progress = Progress { cancel: true.into(), ..Default::default() };
        let s = export(&fake(&[("a", "x")]), &[0], &dir, &progress).unwrap();
        assert!(s.cancelled && s.written == 0);
        assert!(files(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_fit_windows() {
        assert_eq!(["a:b?", "Ende. ", "con", "COM1.x", "Gebäude (außen)", ""].map(file_name), ["a_b_", "Ende", "_con", "_COM1.x", "Gebäude (außen)", "_"]);
    }
}
