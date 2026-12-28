//! Exports many models, textures, sounds or maps of a game at once.

use crate::export;
use crate::library::{Kind, Source};
use crate::scene::Texture;
use anyhow::{Context, Result, bail};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// Shared with the window while an export runs.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub files: AtomicUsize,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Default, Debug)]
pub struct Summary {
    /// The folder holding the files, also those of earlier exports
    pub dir: PathBuf,
    /// Models, textures or maps
    pub written: usize,
    /// More than `written` if textures consist of several pictures or maps of
    /// several tiles
    pub files: usize,
    pub paths: Vec<PathBuf>,
    /// What could not be exported, with the reason
    pub failed: Vec<(String, String)>,
    /// Hints of the exporter and the number of models they apply to
    pub notes: BTreeMap<String, usize>,
    pub cancelled: bool,
}

/// Files of one asset: what follows its own path, and the content. An empty
/// string stands for the path itself.
type Files = Vec<(String, Vec<u8>)>;

/// Writes models and maps as GLB, textures as PNG and sounds as WAV files into a folder below
/// `parent`. Files of an earlier export are replaced, all others stay. The
/// assets are of one kind; those from several groups get a folder per group.
/// Models and maps are exported in the given `variant`.
pub fn export(source: &dyn Source, list: &[usize], variant: usize, parent: &Path, progress: &Progress) -> Result<Summary> {
    let assets = source.assets();
    let Some(&first) = list.first() else { bail!("Nichts ausgewählt") };
    let kind = assets[first].kind;
    let groups: HashSet<&str> = list.iter().map(|&i| assets[i].group.as_str()).collect();
    let name = match groups.len() {
        1 => file_name(&assets[first].group),
        _ => match kind {
            Kind::Texture => "Texturen".into(),
            Kind::World => "Karten".into(),
            Kind::Sound => "Sounds".into(),
            Kind::Model => "Modelle".into(),
        },
    };
    let dir = parent.join(name);
    std::fs::create_dir_all(&dir).with_context(|| format!("{} lässt sich nicht anlegen", dir.display()))?;
    if let Some(text) = source.credits() {
        write(&dir.join("CREDITS.txt"), text.as_bytes())?;
    }

    // Namesakes that are not selected count as well. Otherwise the number of an
    // asset would depend on the selection and it could replace another one.
    let mut used = HashSet::new();
    let mut paths = HashMap::new();
    for (i, a) in assets.iter().enumerate().filter(|(_, a)| a.kind == kind && groups.contains(a.group.as_str())) {
        let folder = if groups.len() > 1 { dir.join(file_name(&a.group)) } else { dir.clone() };
        paths.insert(i, unique(&mut used, folder, &file_name(&a.name)));
    }
    let jobs: Vec<(usize, PathBuf)> = list.iter().filter_map(|&i| Some((i, paths.remove(&i)?))).collect();

    let summary = Mutex::new(Summary { dir: dir.clone(), ..Default::default() });
    let fatal = Mutex::new(None);
    // Switch models take hundreds of megabytes each, so only a few at a time.
    // Maps use all threads on their own and come one after the other.
    let half = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    let threads = match kind {
        Kind::World => half.max(1),
        Kind::Texture | Kind::Sound => half.clamp(1, 8),
        _ => half.clamp(1, 4),
    };
    let save = |path: &Path, end: &str, data: &[u8]| -> Result<()> {
        if progress.cancel.load(Relaxed) {
            bail!("abgebrochen");
        }
        let mut full = path.to_path_buf().into_os_string();
        full.push(end);
        if let Err(e) = write(Path::new(&full), data) {
            // Another program may keep the earlier file open. That concerns
            // only this one; a full disk or a missing folder would fail every time.
            let full_disk = e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::StorageFull);
            if Path::new(&full).exists() && !full_disk {
                return Err(e);
            }
            progress.cancel.store(true, Relaxed);
            fatal.lock().unwrap().get_or_insert(e);
            bail!("abgebrochen");
        }
        summary.lock().unwrap().paths.push(full.into());
        progress.files.fetch_add(1, Relaxed);
        progress.bytes.fetch_add(data.len() as u64, Relaxed);
        Ok(())
    };
    rayon::ThreadPoolBuilder::new().num_threads(threads).build()?.install(|| {
        let job = |(i, path): &(usize, PathBuf)| {
            if progress.cancel.load(Relaxed) {
                return;
            }
            // Number of files and hints
            let convert = || -> Result<(usize, Vec<String>)> {
                let node = path.file_name().unwrap_or_default().to_string_lossy();
                match kind {
                    Kind::Texture => {
                        let files = pictures(source.load_textures(*i)?)?;
                        files.iter().try_for_each(|(end, data)| save(path, end, data))?;
                        Ok((files.len(), Vec::new()))
                    }
                    Kind::World => {
                        let world = source.load_world(*i, variant)?;
                        // Seasons other than the first one are part of the name.
                        let look = world.variants.get(variant).filter(|_| variant > 0);
                        let look = look.map_or(String::new(), |v| format!(" – {}", file_name(v)));
                        let found = Mutex::new((0, Vec::new()));
                        export::world::world(&world, &format!("{node}{look}"), source.world_unit(), &|end, out| {
                            save(path, &format!("{look}{end}"), &out.glb)?;
                            let mut f = found.lock().unwrap();
                            f.0 += 1;
                            f.1.extend(out.notes);
                            Ok(())
                        })?;
                        let (files, mut notes) = found.into_inner().unwrap();
                        notes.sort();
                        notes.dedup();
                        Ok((files, notes))
                    }
                    Kind::Sound => {
                        save(path, ".wav", &source.load_sound(*i)?.to_wav())?;
                        Ok((1, Vec::new()))
                    }
                    Kind::Model => {
                        let model = source.load_model(*i, variant)?;
                        // Looks other than the first one are part of the name.
                        let look = model.variants.get(variant).filter(|_| variant > 0);
                        let look = look.map_or(String::new(), |v| format!(" – {}", file_name(v)));
                        let out = export::glb(&model, &format!("{node}{look}"), source.unit())?;
                        save(path, &format!("{look}.glb"), &out.glb)?;
                        Ok((1, out.notes))
                    }
                }
            };
            // One damaged asset must not end the whole export.
            let result = catch_unwind(AssertUnwindSafe(convert))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("beschädigt oder nicht unterstützt")));
            match result {
                Ok((files, notes)) => {
                    let mut s = summary.lock().unwrap();
                    s.written += 1;
                    s.files += files;
                    for n in notes {
                        *s.notes.entry(n).or_default() += 1;
                    }
                }
                // Interrupted, not damaged
                Err(_) if progress.cancel.load(Relaxed) => return,
                Err(e) => summary.lock().unwrap().failed.push((assets[*i].name.clone(), format!("{e:#}"))),
            }
            progress.done.fetch_add(1, Relaxed);
        };
        if kind == Kind::World { jobs.iter().for_each(job) } else { jobs.par_iter().for_each(job) }
    });

    let mut summary = summary.into_inner().unwrap();
    if summary.written == 0 {
        // Only removes empty folders.
        for folder in jobs.iter().filter_map(|j| j.1.parent()).chain([dir.as_path()]) {
            let _ = std::fs::remove_dir(folder);
        }
    }
    if let Some(e) = fatal.into_inner().unwrap() {
        return Err(e.context(format!("Export nach {} {} abgebrochen", summary.written, match kind {
            Kind::Texture => "Texturen",
            Kind::World => "Karten",
            Kind::Sound => "Sounds",
            Kind::Model => "Modellen",
        })));
    }
    summary.failed.sort();
    summary.paths.sort();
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
pub(crate) fn write(path: &Path, data: &[u8]) -> Result<()> {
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
    use crate::scene::*;
    use crate::world::{Builder, Layer, Motion, Piece, World};
    use glam::{Mat4, Vec3};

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
            Ok(Sound { rate: 8000, channels: 1, samples: vec![0.0; 4], format: String::new() })
        }
        fn load_world(&self, _: usize, _: usize) -> Result<World> {
            let look = |x: f32| (UvTransform { x: [1.0, 0.0, x], ..Default::default() }, Some(0));
            let piece = |layer, x: f32| Piece {
                backdrop: Vec::new(),
                model: Model {
                    name: "haus".into(),
                    vertices: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]].map(|pos| Vertex { pos, ..Default::default() }).to_vec(),
                    indices: vec![0, 1, 2],
                    meshes: vec![Mesh { name: String::new(), material: 0, indices: 0..3 }],
                    materials: vec![Material { texture: Some(0), ..Default::default() }],
                    textures: vec![Texture { name: "t".into(), width: 1, height: 1, rgba: vec![9; 4], format: String::new() }],
                    joint_names: Vec::new(), rest: vec![Joint::default()],
                    rig: Rig::Tree(TreeRig { parents: vec![None], scale_compensate: vec![false], skin: vec![(0, Mat4::IDENTITY)] }),
                },
                motions: vec![Motion { material: 0, fps: 30.0, frames: vec![look(0.0), look(0.1)] }],
                transform: Mat4::from_translation(Vec3::X * x),
                layer,
            };
            let mut b = Builder::default();
            b.cell(vec![piece(Layer::Ground, 1.0), piece(Layer::Objects, 5.0), piece(Layer::Objects, 9.0)]);
            Ok(World { variants: ["Frühling", "Winter"].map(String::from).to_vec(), ..b.finish() })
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
        let s = export(&source, &[0, 1, 2, 3], 0, &dir, &progress).unwrap();
        assert_eq!((s.written, s.failed.len(), s.cancelled), (2, 2, false));
        assert_eq!(progress.done.load(Relaxed), 4);
        assert_eq!(files(&dir.join("a")), ["TV (2).glb", "tv.glb"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_second_export_replaces_only_its_own_files() {
        let dir = folder("again");
        let source = fake(&[("a", "tv"), ("a", "TV"), ("a", "neu")]);
        let run = |list: &[usize]| export(&source, list, 0, &dir, &Progress::default()).unwrap();
        run(&[0, 1]);
        for f in ["tv.glb", "TV (2).glb", "eigenes.txt"] {
            std::fs::write(dir.join("a").join(f), "alt").unwrap();
        }
        // The second TV keeps its number although it is exported alone.
        let s = run(&[1, 2]);
        assert_eq!((s.written, &s.dir), (2, &dir.join("a")));
        assert_eq!(files(&dir), ["a"]);
        assert_eq!(files(&s.dir), ["TV (2).glb", "eigenes.txt", "neu.glb", "tv.glb"]);
        let old = |f: &str| std::fs::read(s.dir.join(f)).unwrap() == b"alt";
        assert_eq!(["tv.glb", "TV (2).glb", "eigenes.txt"].map(old), [true, false, true]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_replaced_does_not_stop_the_rest() {
        let dir = folder("blocked");
        std::fs::create_dir_all(dir.join("a/x.glb")).unwrap();
        let s = export(&fake(&[("a", "x"), ("a", "y")]), &[0, 1], 0, &dir, &Progress::default()).unwrap();
        assert_eq!((s.written, s.failed.len(), s.cancelled), (1, 1, false));
        assert_eq!(files(&s.dir), ["x.glb", "y.glb"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn groups_get_their_own_folders() {
        let dir = folder("groups");
        let source = fake(&[("a", "x"), ("b/c", "x")]);
        let s = export(&source, &[0, 1], 0, &dir, &Progress::default()).unwrap();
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
        let s = export(&source, &[0, 1, 2, 3], 0, &dir, &Progress::default()).unwrap();
        assert_eq!((s.written, s.files, s.failed.len()), (3, 6, 1));
        assert_eq!(files(&s.dir), ["Ball a.png", "Menü a A c_d", "Paar a b – a.png", "Paar a b – b.png"]);
        assert_eq!(files(&s.dir.join("Menü a A c_d")), ["A (2).png", "a.png", "c_d.png"]);
        // Pictures without any opaque pixel would look empty.
        assert_eq!(image::open(s.dir.join("Ball a.png")).unwrap().to_rgba8().into_raw(), [1, 2, 3, 255]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sounds_become_wav_files() {
        let dir = folder("sounds");
        let mut source = fake(&[("Musik", "Titel"), ("Rufe", "Pikachu")]);
        source.0.iter_mut().for_each(|a| a.kind = Kind::Sound);
        let s = export(&source, &[0, 1], 0, &dir, &Progress::default()).unwrap();
        assert_eq!((s.written, &s.dir), (2, &dir.join("Sounds")));
        assert_eq!(s.paths, ["Musik/Titel.wav", "Rufe/Pikachu.wav"].map(|p| s.dir.join(p)));
        assert!(std::fs::read(s.dir.join("Musik/Titel.wav")).unwrap().starts_with(b"RIFF"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn maps_keep_their_models_apart() {
        let dir = folder("maps");
        let mut source = fake(&[("Overworld", "Einall")]);
        source.0[0].kind = Kind::World;
        let progress = Progress::default();
        let s = export(&source, &[0], 1, &dir, &progress).unwrap();
        assert_eq!((s.written, s.files, progress.files.into_inner(), s.failed.len()), (1, 1, 1, 0));
        // The season is part of the name, except for the first one.
        assert_eq!(files(&s.dir), ["Einall – Winter.glb"]);
        let glb = std::fs::read(s.dir.join("Einall – Winter.glb")).unwrap();
        let length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + length]).unwrap();
        let nodes: Vec<(&str, f64)> =
            json["nodes"].as_array().unwrap().iter().map(|n| (n["name"].as_str().unwrap(), n["translation"][0].as_f64().unwrap_or(-1.0))).collect();
        assert_eq!(nodes, [
            ("Einall – Winter", -1.0), ("Material_Animation", -1.0),
            ("Boden", -1.0), ("haus", 1.0), ("Objekte", -1.0), ("haus_2", 5.0), ("haus_3", 9.0),
        ]);
        // All three share one mesh; the other one drives the animation.
        assert_eq!(json["meshes"].as_array().unwrap().len(), 2);
        assert_eq!(json["animations"][0]["name"], "Umgebung_loop");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cancelling_leaves_no_empty_folder() {
        let dir = folder("cancel");
        let progress = Progress { cancel: true.into(), ..Default::default() };
        let s = export(&fake(&[("a", "x")]), &[0], 0, &dir, &progress).unwrap();
        assert!(s.cancelled && s.written == 0);
        assert!(files(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_fit_windows() {
        assert_eq!(["a:b?", "Ende. ", "con", "COM1.x", "Gebäude (außen)", ""].map(file_name), ["a_b_", "Ende", "_con", "_COM1.x", "Gebäude (außen)", "_"]);
    }
}
