//! Game Freak's TRPFS archive (`data.trpfd` index + `data.trpfs` blob).
//!
//! Files are only addressed by a path hash. Pack names are stored in clear
//! text, but with the directory separators removed, so real paths are
//! recovered by re-inserting separators until the hash matches.

use super::flat;
use crate::bytes::Bytes;
use anyhow::{Context, Result, anyhow, bail};
use memmap2::Mmap;
use crate::hashing::Mixed;
use crate::sha256::sha256;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasherDefault;
use std::fs::File;
use rayon::prelude::*;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// FNV-1a with the (non-standard) offset basis used by the engine.
const BASIS: u64 = 0xCBF2_9CE4_8422_2645;
const PRIME: u64 = 0x0000_0100_0000_01B3;
/// `PRIME * INVERSE == 1`
const INVERSE: u64 = 0xCE96_5057_AFF6_957B;

fn fnv_step(h: u64, b: u8) -> u64 {
    (h ^ b as u64).wrapping_mul(PRIME)
}
/// The state before a byte was added. Multiplying with an odd number can be
/// undone, so hashes can also be followed from their end.
fn fnv_back(h: u64, b: u8) -> u64 {
    h.wrapping_mul(INVERSE) ^ b as u64
}
pub fn hash_path(s: &str) -> u64 {
    extend_hash(BASIS, s)
}
/// Hash of a longer path from the hash of its beginning
pub fn extend_hash(hash: u64, s: &str) -> u64 {
    s.bytes().fold(hash, fnv_step)
}

/// Hash of the same path with another ending
pub fn other_ending(hash: u64, old: &str, new: &str) -> u64 {
    extend_hash(old.bytes().rev().fold(hash, fnv_back), new)
}

/// Legends: Z-A puts this in front of the names of most top folders. Paths go
/// without it everywhere else.
const MARK: &str = "ik_";

fn plain(path: String) -> String {
    match path.strip_prefix(MARK) {
        Some(p) => p.to_owned(),
        None if path.starts_with("world/ik_") => path.replacen(MARK, "", 1),
        None => path,
    }
}

pub struct Pack {
    pub name: String,
    /// Offset and size inside `data.trpfs`.
    span: Option<(u64, u64)>,
}

pub struct Trpfs {
    blob: Mmap,
    pub packs: Vec<Pack>,
    /// path hash -> pack index
    files: HashMap<u64, u32>,
    /// pack index -> path hashes
    pub pack_files: Vec<Vec<u64>>,
    /// Recently opened packs; neighbouring files usually share one.
    cache: Mutex<Vec<(u32, Arc<UnpackedPack>)>>,
    /// Folders carry the mark of Legends: Z-A.
    marked: bool,
    /// Tells games and their updates apart
    print: String,
}

/// First line of a file with paths. A better search needs another number.
const KNOWN: &str = "paths 1";

/// Packs with the paths of their files, as they are kept for the next time
fn write_paths(list: &[(u32, String)]) -> String {
    let lines: Vec<String> = list.iter().map(|(i, p)| format!("{i} {p}\n")).collect();
    format!("{KNOWN}\n{}end\n", lines.concat())
}

/// `None` for other versions and for files that are not whole
fn read_paths(text: &str) -> Option<Vec<(u32, String)>> {
    let list = text.strip_prefix(KNOWN)?.strip_prefix('\n')?.strip_suffix("end\n")?;
    list.lines().map(|l| l.split_once(' ').and_then(|(i, p)| Some((i.parse().ok()?, p.to_owned())))).collect()
}

type UnpackedPack = HashMap<u64, Arc<Vec<u8>>>;

impl Trpfs {
    pub fn open(arc_dir: &Path) -> Result<Self> {
        let index = std::fs::read(arc_dir.join("data.trpfd")).context("data.trpfd")?;
        let file = File::open(arc_dir.join("data.trpfs")).context("data.trpfs")?;
        // SAFETY: read-only mapping of a game dump the viewer never writes to.
        let blob = unsafe { Mmap::map(&file)? };
        if !blob.magic(b"ONEPACK") {
            bail!("data.trpfs: missing ONEPACK header");
        }
        let fs_off = blob.u64_at(8)? as usize;
        let fs_buf = blob.get(fs_off..).context("file system table out of range")?;
        let fs = flat::root(fs_buf)?;
        let (hashes, offsets) = (fs.vec(0), fs.vec(1));
        let spans: HashMap<u64, u64> =
            (0..hashes.len.min(offsets.len)).map(|i| (hashes.u64(i), offsets.u64(i))).collect();

        let fd = flat::root(&index)?;
        let (names, infos) = (fd.vec(1), fd.vec(3));
        let packs: Vec<Pack> = (0..names.len)
            .map(|i| {
                let name = names.str(i).unwrap_or_default().to_owned();
                let size = infos.table(i).map(|t| t.u64(0, 0)).unwrap_or(0);
                let span = spans.get(&hash_path(&name)).map(|&o| (o, size));
                Pack { name, span }
            })
            .collect();
        let (file_hashes, file_infos) = (fd.vec(0), fd.vec(2));
        let mut files = HashMap::with_capacity(file_hashes.len);
        let mut pack_files = vec![Vec::new(); packs.len()];
        for i in 0..file_hashes.len {
            let h = file_hashes.u64(i);
            let p = file_infos.table(i).map(|t| t.u64(0, 0)).unwrap_or(0) as usize;
            if p < packs.len() {
                files.insert(h, p as u32);
                pack_files[p].push(h);
            }
        }
        let marked = packs.iter().any(|p| p.name.starts_with("arc/ik_"));
        let print = sha256(&index)[..8].iter().map(|b| format!("{b:02x}")).collect();
        Ok(Self { blob, packs, files, pack_files, cache: Mutex::default(), marked, print })
    }

    pub fn missing_packs(&self) -> usize {
        self.packs.iter().filter(|p| p.span.is_none()).count()
    }
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
    pub fn contains(&self, path: &str) -> bool {
        self.files.contains_key(&self.hash_of(path))
    }
    pub fn pack_of_hash(&self, hash: u64) -> Option<u32> {
        self.files.get(&hash).copied()
    }
    pub fn pack_of(&self, path: &str) -> Option<u32> {
        self.files.get(&self.hash_of(path)).copied()
    }

    /// Hash of a file by its plain path, whatever its folder is called here.
    pub fn hash_of(&self, path: &str) -> u64 {
        let hash = hash_path(path);
        if !self.marked || self.files.contains_key(&hash) {
            return hash;
        }
        let marked = match path.strip_prefix("world/") {
            Some(rest) => extend_hash(extend_hash(hash_path("world/"), MARK), rest),
            None => extend_hash(hash_path(MARK), path),
        };
        if self.files.contains_key(&marked) { marked } else { hash }
    }

    pub fn read(&self, path: &str) -> Result<Arc<Vec<u8>>> {
        self.read_hash(self.hash_of(path)).with_context(|| path.to_owned())
    }

    pub fn read_hash(&self, hash: u64) -> Result<Arc<Vec<u8>>> {
        let pack = *self.files.get(&hash).ok_or_else(|| anyhow!("file not in archive"))?;
        let data = self.unpack(pack)?;
        data.get(&hash).cloned().ok_or_else(|| anyhow!("file missing from its pack"))
    }

    /// Whether this is Legends: Z-A or a game built like it.
    pub fn is_legends(&self) -> bool {
        self.marked
    }

    /// Unpacks only the files of a pack that `wanted` accepts by hash and size.
    fn unpack_some(&self, idx: u32, wanted: impl Fn(u64, usize) -> bool) -> Result<Vec<(u64, Vec<u8>)>> {
        let pack = self.packs.get(idx as usize).context("pack index")?;
        let (off, size) = pack.span.ok_or_else(|| anyhow!("{} has no data", pack.name))?;
        let t = flat::root(self.blob.sub(off as usize, size as usize)?)?;
        let (hashes, entries) = (t.vec(0), t.vec(1));
        let mut out = Vec::new();
        for i in 0..hashes.len {
            let e = entries.table(i).context("pack entry")?;
            let (hash, size) = (hashes.u64(i), e.u64(3, 0) as usize);
            if wanted(hash, size) {
                out.push((hash, decompress(e.u8(1, 0), e.vec(4).bytes(), size)?));
            }
        }
        Ok(out)
    }

    pub fn small_files(&self, pack: u32, limit: usize) -> Result<Vec<(u64, Vec<u8>)>> {
        self.unpack_some(pack, |_, size| size <= limit)
    }

    /// One file without its neighbors, for looking into many packs.
    pub fn read_alone(&self, path: &str) -> Result<Vec<u8>> {
        let hash = self.hash_of(path);
        let pack = *self.files.get(&hash).ok_or_else(|| anyhow!("file not in archive"))?;
        self.unpack_some(pack, |h, _| h == hash)?.pop().map(|f| f.1).context("file missing from its pack")
    }

    pub fn unpack(&self, idx: u32) -> Result<Arc<UnpackedPack>> {
        {
            let mut cache = self.cache.lock().unwrap();
            if let Some(i) = cache.iter().position(|(k, _)| *k == idx) {
                let hit = cache.remove(i);
                let data = hit.1.clone();
                cache.push(hit);
                return Ok(data);
            }
        }
        let pack = self.packs.get(idx as usize).context("pack index")?;
        let (off, size) = pack.span.ok_or_else(|| anyhow!("{} has no data", pack.name))?;
        let raw = self.blob.sub(off as usize, size as usize)?;
        let t = flat::root(raw)?;
        let (hashes, entries) = (t.vec(0), t.vec(1));
        let mut out = HashMap::new();
        for i in 0..hashes.len {
            let e = entries.table(i).context("pack entry")?;
            let data = decompress(e.u8(1, 0), e.vec(4).bytes(), e.u64(3, 0) as usize)
                .with_context(|| format!("{} #{i}", pack.name))?;
            out.insert(hashes.u64(i), Arc::new(data));
        }
        let out = Arc::new(out);
        let mut cache = self.cache.lock().unwrap();
        cache.push((idx, out.clone()));
        if cache.len() > 24 {
            cache.remove(0);
        }
        Ok(out)
    }

    /// The paths of [`Self::solve_paths`]. Finding them takes a while, so they are
    /// kept in `folder` for the next time.
    pub fn paths(&self, folder: Option<&Path>) -> Vec<(u32, String)> {
        let Some(file) = folder.map(|f| f.join(format!("{}.txt", self.print))) else { return self.solve_paths() };
        // Whatever is in the file, only paths that exist in this game count.
        let is_right = |(i, path): &(u32, String)| self.pack_of(path) == Some(*i);
        let known = std::fs::read_to_string(&file).ok().and_then(|t| read_paths(&t));
        known.filter(|l| l.par_iter().all(is_right)).unwrap_or_else(|| {
            let found = self.solve_paths();
            if !found.is_empty() && found.iter().all(is_right) {
                // Without the file it only takes longer again.
                let _ = crate::batch::write(&file, write_paths(&found).as_bytes());
            }
            found
        })
    }

    /// Recovers the real path of every pack's namesake file. Text packs are
    /// skipped because the viewer has no use for them.
    pub fn solve_paths(&self) -> Vec<(u32, String)> {
        let mut solver = Solver { deep: self.marked, ..Solver::default() };
        let mut open: Vec<(u32, &str)> = (self.packs.iter().enumerate())
            .filter_map(|(i, p)| Some((i as u32, p.name.strip_prefix("arc/")?.strip_suffix(".trpak")?)))
            .filter(|(_, n)| USEFUL.iter().any(|e| n.ends_with(e)) || self.marked && [".trslp", ".trmbf", ".arc"].iter().any(|e| n.ends_with(e)))
            .collect();
        let mut found: Vec<(u32, String)> = Vec::new();
        // Directories learned from easy names unlock the harder ones.
        for depth in [2, 3, 4] {
            loop {
                let solved: Vec<(u32, String)> = open
                    .par_iter()
                    .filter_map(|&(i, flat)| Some((i, solver.solve(flat, &self.pack_files[i as usize], depth)?)))
                    .collect();
                if solved.is_empty() {
                    break;
                }
                let done: HashSet<u32> = solved.iter().map(|s| s.0).collect();
                open.retain(|(i, _)| !done.contains(i));
                solved.iter().for_each(|(_, p)| solver.learn(p));
                found.extend(solved);
            }
        }
        found.into_iter().map(|(i, p)| (i, plain(p))).collect()
    }
}

/// Pack name endings that can lead to models, textures or animations.
const USEFUL: [&str; 13] = [
    ".trmdl", ".bntx", ".trskl", ".trmtr", ".trmmt", ".trmdt", ".traef", ".trspb", ".tranm", ".tracm", ".tracn",
    ".tracp", ".tracr",
];

fn decompress(kind: u8, data: &[u8], size: usize) -> Result<Vec<u8>> {
    match kind {
        // Oodle
        3 => {
            let mut out = vec![0; size];
            let n = oozextract::Extractor::new()
                .read_from_slice(data, &mut out)
                .map_err(|e| anyhow!("oodle: {e}"))?;
            if n != size {
                bail!("oodle: got {n} of {size} bytes");
            }
            Ok(out)
        }
        0 | 255 => Ok(data.to_vec()),
        k => bail!("unsupported compression {k}"),
    }
}

#[derive(Default)]
struct Solver {
    /// Folders are nested deeper than in Scarlet, so guess more separators.
    deep: bool,
    /// Separator-free prefix -> real directories (ending in '/').
    dirs: HashMap<String, HashSet<String>>,
}

impl Solver {
    fn learn(&mut self, path: &str) {
        for (i, _) in path.match_indices('/') {
            let dir = &path[..=i];
            self.dirs.entry(dir.replace('/', "")).or_default().insert(dir.to_owned());
        }
    }

    fn solve(&self, flat: &str, targets: &[u64], depth: usize) -> Option<String> {
        if !flat.is_ascii() {
            return None;
        }
        let ends = Ends::new(flat.as_bytes(), targets);
        for len in (0..flat.len()).rev() {
            let known = self.dirs.get(&flat[..len]);
            let root = (len == 0).then(String::new);
            for dir in known.into_iter().flatten().chain(root.iter()) {
                // Unknown roots need more separators than known directories.
                let d = if len == 0 { depth } else { (depth - 1).min(if self.deep { 3 } else { 2 }) };
                let mut cuts = Vec::new();
                if ends.search(flat.as_bytes(), len, hash_path(dir), d, if self.deep { 2 } else { 0 }, &mut cuts) {
                    let mut out = dir.clone();
                    let mut at = len;
                    for &c in &cuts {
                        out.push_str(&flat[at..c]);
                        out.push('/');
                        at = c;
                    }
                    out.push_str(&flat[at..]);
                    return Some(out);
                }
            }
        }
        None
    }
}

/// Hash states from which the rest of a name leads to one of the files, by
/// position and state. The value holds the separators that are still missing.
struct Ends(HashMap<(usize, u64), [usize; 2], BuildHasherDefault<Mixed>>);

impl Ends {
    fn new(s: &[u8], targets: &[u64]) -> Self {
        // Most files lie in a folder with the name of the file or its start.
        let twins: Vec<(usize, usize)> = (1..s.len())
            .flat_map(|c| (3..=c.min(s.len() - c)).filter(move |n| s[c - n..c] == s[c..c + n]).map(move |n| (c - n, c)))
            .collect();
        let mut out = HashMap::with_capacity_and_hasher(targets.len() * s.len(), Default::default());
        for &target in targets {
            let mut h = target;
            let mut after = vec![target; s.len() + 1];
            for i in (0..s.len()).rev() {
                h = fnv_back(h, s[i]);
                after[i] = h;
                out.insert((i, h), [0; 2]);
            }
            for &(folder, file) in &twins {
                let mut h = fnv_back(after[file], b'/');
                for i in (folder..file).rev() {
                    h = fnv_back(h, s[i]);
                }
                out.insert((folder, h), [file, 0]);
                h = fnv_back(h, b'/');
                for i in (0..folder).rev() {
                    h = fnv_back(h, s[i]);
                    out.insert((i, h), [folder, file]);
                }
            }
        }
        Self(out)
    }

    /// Tries every placement of up to `depth` more separators after `start`.
    /// Those of known rests count only from `free` on.
    fn search(&self, s: &[u8], start: usize, h: u64, depth: usize, free: usize, cuts: &mut Vec<usize>) -> bool {
        if let Some(rest) = self.0.get(&(start, h)) {
            let rest = rest.iter().filter(|c| **c > 0);
            if rest.clone().count() <= depth + free {
                cuts.extend(rest);
                return true;
            }
        }
        if depth == 0 {
            return false;
        }
        let mut h = h;
        for i in start..s.len().saturating_sub(1) {
            h = fnv_step(h, s[i]);
            cuts.push(i + 1);
            if self.search(s, i + 1, fnv_step(h, b'/'), depth - 1, free, cuts) {
                return true;
            }
            cuts.pop();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_kept_whole_or_not_at_all() {
        let list = vec![(7, "a/b c.trmdl".to_owned()), (12, "d.bntx".to_owned())];
        let text = write_paths(&list);
        assert_eq!(read_paths(&text), Some(list));
        assert_eq!(read_paths(&write_paths(&[])), Some(Vec::new()));
        assert_eq!([read_paths(&text[..text.len() - 6]), read_paths(&text.replace(KNOWN, "paths 0")), read_paths("")], [None, None, None]);
    }

    #[test]
    fn separators_are_found_again() {
        assert_eq!(fnv_back(fnv_step(BASIS, b'x'), b'x'), BASIS);
        let mut solver = Solver { deep: true, ..Solver::default() };
        let solve = |s: &Solver, path: &str| s.solve(&path.replace('/', ""), &[1, hash_path(path), 2], 2);
        // The folder of the file is found by its name, two others by trying.
        let deep = "field/model/t1/t1_ar/t1_ar024/t1_ar024.trmdl";
        assert_eq!(solve(&solver, deep), None);
        let file = "field/model/t1_ar024/t1_ar024.trmdl";
        assert_eq!(solve(&solver, file).as_deref(), Some(file));
        solver.learn(file);
        assert_eq!(solve(&solver, deep).as_deref(), Some(deep));
    }

    #[test]
    fn marks_are_left_out() {
        assert_eq!(plain("ik_chara/a.trmdl".into()), "chara/a.trmdl");
        assert_eq!(plain("world/ik_scene/a.trscn".into()), "world/scene/a.trscn");
        assert_eq!(plain("field/ik_a.trmdl".into()), "field/ik_a.trmdl");
    }
}
