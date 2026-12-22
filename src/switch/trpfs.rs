//! Game Freak's TRPFS archive (`data.trpfd` index + `data.trpfs` blob).
//!
//! Files are only addressed by a path hash. Pack names are stored in clear
//! text, but with the directory separators removed, so real paths are
//! recovered by re-inserting separators until the hash matches.

use super::flat;
use crate::bytes::Bytes;
use anyhow::{Context, Result, anyhow, bail};
use memmap2::Mmap;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use rayon::prelude::*;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// FNV-1a with the (non-standard) offset basis used by the engine.
const BASIS: u64 = 0xCBF2_9CE4_8422_2645;
const PRIME: u64 = 0x0000_0100_0000_01B3;

fn fnv_step(h: u64, b: u8) -> u64 {
    (h ^ b as u64).wrapping_mul(PRIME)
}
pub fn hash_path(s: &str) -> u64 {
    s.bytes().fold(BASIS, fnv_step)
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
        Ok(Self { blob, packs, files, pack_files, cache: Mutex::default() })
    }

    pub fn missing_packs(&self) -> usize {
        self.packs.iter().filter(|p| p.span.is_none()).count()
    }
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
    pub fn contains(&self, path: &str) -> bool {
        self.files.contains_key(&hash_path(path))
    }
    pub fn pack_of(&self, path: &str) -> Option<u32> {
        self.files.get(&hash_path(path)).copied()
    }

    pub fn read(&self, path: &str) -> Result<Arc<Vec<u8>>> {
        self.read_hash(hash_path(path)).with_context(|| path.to_owned())
    }

    pub fn read_hash(&self, hash: u64) -> Result<Arc<Vec<u8>>> {
        let pack = *self.files.get(&hash).ok_or_else(|| anyhow!("file not in archive"))?;
        let data = self.unpack(pack)?;
        data.get(&hash).cloned().ok_or_else(|| anyhow!("file missing from its pack"))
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

    /// Recovers the real path of every pack's namesake file. Text packs are
    /// skipped because the viewer has no use for them.
    pub fn solve_paths(&self) -> Vec<(u32, String)> {
        let mut solver = Solver::default();
        let mut open: Vec<(u32, &str)> = (self.packs.iter().enumerate())
            .filter_map(|(i, p)| Some((i as u32, p.name.strip_prefix("arc/")?.strip_suffix(".trpak")?)))
            .filter(|(_, n)| USEFUL.iter().any(|e| n.ends_with(e)))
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
        found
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
        for len in (0..flat.len()).rev() {
            let known = self.dirs.get(&flat[..len]);
            let root = (len == 0).then(String::new);
            for dir in known.into_iter().flatten().chain(root.iter()) {
                // Unknown roots need more separators than known directories.
                let d = if len == 0 { depth } else { (depth - 1).min(2) };
                let mut cuts = Vec::new();
                if search(flat.as_bytes(), len, hash_path(dir), d, targets, &mut cuts) {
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

/// Tries every placement of up to `depth` separators after `start`.
fn search(s: &[u8], start: usize, h: u64, depth: usize, targets: &[u64], cuts: &mut Vec<usize>) -> bool {
    if targets.contains(&s[start..].iter().fold(h, |h, &b| fnv_step(h, b))) {
        return true;
    }
    if depth == 0 {
        return false;
    }
    let mut h = h;
    for i in start..s.len().saturating_sub(1) {
        h = fnv_step(h, s[i]);
        cuts.push(i + 1);
        if search(s, i + 1, fnv_step(h, b'/'), depth - 1, targets, cuts) {
            return true;
        }
        cuts.pop();
    }
    false
}
