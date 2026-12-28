//! Files of Legends: Arceus, which lie in many GFPAK archives and next to them.

use super::files::Files;
use super::model::dir_of;
use super::trpfs::{extend_hash, hash_path};
use crate::gfpak::archive::Gfpak;
use anyhow::{Context, Result, anyhow, bail};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Loose files that are of use here, by extension
const LOOSE: [&str; 9] = ["trmdl", "trmsh", "trmbf", "trmtr", "trskl", "tranm", "tracm", "bntx", "arc"];

/// The archives and loose files as one tree of paths
pub struct Tree {
    pub root: PathBuf,
    /// Archives by path
    pub archives: BTreeMap<String, Gfpak>,
    /// Path hash -> archive and file
    packed: HashMap<u64, (u32, u32)>,
    /// Folder hash -> its files
    folders: HashMap<u64, Vec<(u32, u32)>>,
    pub loose: BTreeSet<String>,
    /// Animations of folders that were asked for
    known_motions: Mutex<HashMap<String, Arc<Vec<String>>>>,
}

/// All files below a folder, as paths from the root
pub fn walk(root: &Path, dir: &str, out: &mut Vec<String>) {
    for e in std::fs::read_dir(root.join(dir)).into_iter().flatten().flatten() {
        let Ok(name) = e.file_name().into_string() else { continue };
        let path = format!("{dir}/{name}");
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            walk(root, &path, out);
        } else {
            out.push(path);
        }
    }
}

/// Words that may be paths or file names
pub fn words(d: &[u8]) -> impl Iterator<Item = &str> {
    d.split(|b| !(b'!'..=b'~').contains(b)).filter(|s| s.len() > 6).filter_map(|s| std::str::from_utf8(s).ok())
}

impl Tree {
    pub fn open(root: PathBuf) -> Result<Self> {
        let mut files = Vec::new();
        walk(&root, "bin/archive", &mut files);
        files.retain(|f| f.ends_with(".gfpak"));
        files.sort();
        let opened: Vec<Option<Gfpak>> = files.par_iter().map(|f| Gfpak::open(&root.join(f)).ok()).collect();
        let archives: BTreeMap<String, Gfpak> = files.into_iter().zip(opened).filter_map(|(f, g)| Some((f, g?))).collect();
        if archives.is_empty() {
            bail!("Keine lesbaren Archive in romfs/bin/archive gefunden.");
        }
        let (mut packed, mut folders) = (HashMap::new(), HashMap::<u64, Vec<(u32, u32)>>::new());
        for (a, archive) in archives.values().enumerate() {
            for (i, e) in archive.entries.iter().enumerate() {
                packed.entry(e.path).or_insert((a as u32, i as u32));
                folders.entry(e.folder).or_default().push((a as u32, i as u32));
            }
        }
        let mut loose = Vec::new();
        ["appli", "chara", "demo", "field"].iter().for_each(|d| walk(&root, &format!("bin/{d}"), &mut loose));
        loose.retain(|f| f.rsplit_once('.').is_some_and(|(_, e)| LOOSE.contains(&e)));
        Ok(Self { root, archives, packed, folders, loose: loose.into_iter().collect(), known_motions: Mutex::default() })
    }

    fn unpack(&self, (archive, file): (u32, u32)) -> Result<Vec<u8>> {
        self.archives.values().nth(archive as usize).context("archive")?.read(file as usize)
    }

    /// All files next to the archives below a folder, also those that are no assets
    pub fn files(&self, dir: &str) -> Vec<String> {
        let mut out = Vec::new();
        walk(&self.root, dir, &mut out);
        out.sort();
        out
    }

    /// Contents of any file, in an archive or next to them
    pub fn data(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.root.join(path)).ok().or_else(|| self.read(path).ok().map(|d| d.to_vec())).unwrap_or_default()
    }

    /// All files of an archive
    pub fn all(&self, archive: &str) -> Vec<Vec<u8>> {
        let Some(g) = self.archives.get(archive) else { return Vec::new() };
        (0..g.entries.len()).into_par_iter().filter_map(|i| g.read(i).ok()).collect()
    }

    /// A file whose name is not known
    pub fn read_hash(&self, hash: u64) -> Option<Vec<u8>> {
        self.unpack(*self.packed.get(&hash)?).ok()
    }

    /// Names without extension of the animations in a folder, in archives or not.
    pub fn motions(&self, dir: &str) -> Arc<Vec<String>> {
        if let Some(known) = self.known_motions.lock().ok().and_then(|k| k.get(dir).cloned()) {
            return known;
        }
        let found = Arc::new(self.find_motions(dir));
        if let Ok(mut known) = self.known_motions.lock() {
            known.insert(dir.to_owned(), found.clone());
        }
        found
    }

    fn find_motions(&self, dir: &str) -> Vec<String> {
        /// Everything of the field lies in one folder, its animations in one archive.
        const ANIMATIONS: &str = "bin/archive/field/model/pack/animation.gfpak";
        let mut found = BTreeSet::new();
        let own = self.archives.keys().position(|p| p == ANIMATIONS).filter(|_| dir == "bin/field/model/pack/");
        let packed = self.folders.get(&folder_hash(dir)).into_iter().flatten();
        let packed = packed.filter(|f| own.is_none_or(|a| f.0 == a as u32));
        for d in packed.filter_map(|f| self.unpack(*f).ok()).filter(|d| !d.starts_with(b"BNTX")) {
            for w in words(&d) {
                let Some((stem, "tranm" | "tracm")) = w.rsplit_once('.') else { continue };
                let stem = &stem[dir_of(stem).len()..];
                if !found.contains(stem) && ["tranm", "tracm"].iter().any(|e| self.contains(&format!("{dir}{stem}.{e}"))) {
                    found.insert(stem.to_owned());
                }
            }
        }
        let loose = self.loose.range(dir.to_owned()..).take_while(|p| p.starts_with(dir));
        for path in loose.filter(|p| !p[dir.len()..].contains('/')) {
            if let Some((stem, "tranm" | "tracm")) = path[dir.len()..].rsplit_once('.') {
                found.insert(stem.to_owned());
            }
        }
        found.into_iter().collect()
    }
}

/// Folders whose name is unknown go by their hash: "#0123456789abcdef/".
fn folder_hash(dir: &str) -> u64 {
    match dir.strip_prefix('#').and_then(|d| u64::from_str_radix(d.get(..16)?, 16).ok()) {
        Some(hash) => hash,
        None => hash_path(dir),
    }
}

fn file_hash(path: &str) -> u64 {
    let dir = dir_of(path);
    extend_hash(folder_hash(dir), &path[dir.len()..])
}

impl Files for Tree {
    fn contains(&self, path: &str) -> bool {
        self.loose.contains(path) || self.packed.contains_key(&file_hash(path))
    }

    fn read(&self, path: &str) -> Result<Arc<Vec<u8>>> {
        if self.loose.contains(path) {
            return Ok(Arc::new(std::fs::read(self.root.join(path)).with_context(|| path.to_owned())?));
        }
        let at = *self.packed.get(&file_hash(path)).ok_or_else(|| anyhow!("{path} fehlt"))?;
        Ok(Arc::new(self.unpack(at).with_context(|| path.to_owned())?))
    }

    fn body_of(&self, path: &str) -> Vec<String> {
        const PLAYER: &str = "bin/chara/data/pc/p2/model/base/p2_base0001_00_default/p2_base0001_00_default.trskl";
        const OTHERS: &str = "bin/chara/data/cc/model/base/cc_base0001_00_young_m/cc_base0001_00_young_m.trskl";
        if let Some(part) = path.strip_prefix("bin/chara/data/pc/") {
            // Eyebrows sit on the bones of the face.
            let face = part.contains("/eyebrow/").then(|| part.get(..2)).flatten();
            let face = face.map(|p| format!("bin/chara/data/pc/{p}/model/face/{p}_face0001_00_default/{p}_face0001_00_default.trskl"));
            return [PLAYER.to_owned()].into_iter().chain(face).collect();
        }
        if path.starts_with("bin/chara/data/cc/") { vec![OTHERS.to_owned()] } else { Vec::new() }
    }
}
