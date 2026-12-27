//! All files of a game under their path: loose ones and those in archives.

use super::archive::Gfpak;
use crate::switch::flat;
use crate::switch::trpfs::hash_path;
use anyhow::{Context, Result};
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Archive listing of Sword and Shield. It saves opening thousands of files.
const CONTENTS: &str = "bin/archive/archive_contents.bin";

pub struct Pak {
    /// Path inside the game: "bin/archive/pokemon/pm0025_00.gfpak"
    pub path: String,
    file: PathBuf,
    open: OnceLock<Option<Gfpak>>,
}

pub struct Files {
    loose: HashMap<String, PathBuf>,
    paks: Vec<Pak>,
    /// Hash of a path -> archive with the file
    packed: HashMap<u64, u32>,
}

/// Every file below `dir` with its path from there.
fn walk(root: &Path, dir: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = Vec::new();
    for e in std::fs::read_dir(root.join(dir)).into_iter().flatten().flatten() {
        let Ok(name) = e.file_name().into_string() else { continue };
        let path = format!("{dir}/{name}");
        match e.file_type() {
            Ok(t) if t.is_dir() => folders.push(path),
            Ok(_) => found.push(path),
            Err(_) => {}
        }
    }
    found.par_extend(folders.into_par_iter().flat_map(|d| walk(root, &d)));
    found
}

impl Files {
    /// Files of later folders, such as extensions, replace those of earlier ones.
    pub fn open(roots: &[PathBuf]) -> Result<Self> {
        let mut loose = HashMap::new();
        for root in roots {
            loose.extend(walk(root, "bin").into_iter().map(|p| (p.clone(), root.join(p))));
        }
        let mut names: Vec<String> = loose.keys().filter(|p| p.ends_with(".gfpak")).cloned().collect();
        names.sort();
        let mut paks = Vec::with_capacity(names.len());
        for path in names {
            let file = loose.remove(&path).context("archive")?;
            paks.push(Pak { path, file, open: OnceLock::new() });
        }
        let mut files = Self { loose, paks, packed: HashMap::new() };
        let listed = files.read(CONTENTS).ok().and_then(|d| contents(&d).ok()).unwrap_or_default();
        let lists: Vec<Vec<u64>> = files
            .paks
            .par_iter()
            .map(|p| match listed.get(&hash_path(&p.path)) {
                Some(l) => l.clone(),
                None => p.get().map(|g| g.entries.iter().map(|e| e.path).collect()).unwrap_or_default(),
            })
            .collect();
        for (i, list) in lists.into_iter().enumerate() {
            for hash in list {
                files.packed.entry(hash).or_insert(i as u32);
            }
        }
        Ok(files)
    }

    pub fn contains(&self, path: &str) -> bool {
        self.loose.contains_key(path) || self.packed.contains_key(&hash_path(path))
    }

    /// Besides ordinary paths there are those of files in folders without a
    /// known name: "bin/archive/x.gfpak#<hash of the folder>/<name>".
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        if let Some(file) = self.loose.get(path) {
            return std::fs::read(file).with_context(|| path.to_owned());
        }
        if let Some((pak, rest)) = path.split_once('#') {
            let (folder, name) = rest.split_once('/').context("folder")?;
            let folder = u64::from_str_radix(folder, 16)?;
            // Files without a known name are given by their hash.
            let name = name.strip_prefix('#').and_then(|h| u64::from_str_radix(h, 16).ok()).unwrap_or_else(|| hash_path(name));
            let pak = self.pak(pak).and_then(Pak::get).with_context(|| format!("{pak} fehlt"))?;
            let i = pak.entries.iter().position(|e| e.folder == folder && e.name == name).with_context(|| format!("{path} fehlt"))?;
            return pak.read(i).with_context(|| path.to_owned());
        }
        let hash = hash_path(path);
        let pak = self.packed.get(&hash).with_context(|| format!("{path} fehlt"))?;
        self.paks[*pak as usize].read_hash(hash).with_context(|| path.to_owned())
    }

    /// Archive with the file
    pub fn pak_of(&self, path: &str) -> Option<&Pak> {
        self.paks.get(*self.packed.get(&hash_path(path))? as usize)
    }

    pub fn loose(&self) -> impl Iterator<Item = &str> {
        self.loose.keys().map(String::as_str)
    }

    pub fn on_disk(&self, path: &str) -> Option<&Path> {
        self.loose.get(path).map(PathBuf::as_path)
    }

    pub fn paks(&self) -> &[Pak] {
        &self.paks
    }

    pub fn pak(&self, path: &str) -> Option<&Pak> {
        let i = self.paks.binary_search_by(|p| p.path.as_str().cmp(path)).ok()?;
        self.paks.get(i)
    }
}

impl Pak {
    /// `None` if the archive is damaged
    pub fn get(&self) -> Option<&Gfpak> {
        self.open.get_or_init(|| Gfpak::open(&self.file).ok()).as_ref()
    }

    pub fn read_hash(&self, path: u64) -> Result<Vec<u8>> {
        let pak = self.get().with_context(|| format!("{} ist beschädigt", self.path))?;
        pak.read(pak.find_hash(path).context("file is not in its archive")?)
    }

    /// Name of the archive without folder and ending
    pub fn stem(&self) -> &str {
        let name = self.path.rsplit('/').next().unwrap_or_default();
        name.strip_suffix(".gfpak").unwrap_or(name)
    }
}

/// Hashes of the files in every archive, by the hash of its path
fn contents(d: &[u8]) -> Result<HashMap<u64, Vec<u64>>> {
    let row = |t: flat::Table| {
        let list = t.vec(1);
        (t.u64(0, 0), (0..list.len).map(|i| list.u64(i)).collect())
    };
    Ok(flat::root(d)?.vec(0).tables().map(row).collect())
}
