//! Downloads the model pack and knows where it is stored.

use super::mega::{Busy, Exhausted, File, Folder};
use anyhow::{Context, Error, Result, anyhow, bail};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

/// Page of the authors with the link to the folder
pub const PAGE: &str = "https://www.deviantart.com/pikapika-2000/art/874909161";
const FOLDER: (&str, &str) = ("r4pniJaJ", "iUgaKFuor6JU11uCxwvKvA");
/// Size in December 2026, shown before the download starts
pub const SIZE: &str = "etwa 1.000 Modelle, 1,1 GB";

pub const CREDITS: &str = "\
Modelle aus Pokémon Masters EX (The Pokémon Company, Nintendo, DeNA).
Portiert von Pikapika-2000 und New3DsSuchti (Modelle bis 2021), Import-Skript von Turk645 und Jugolm.
Quelle: https://www.deviantart.com/pikapika-2000/art/874909161
Verwenden und Bearbeiten ist laut den Autoren erlaubt, wenn sie genannt werden.
";

/// Exists as soon as no file is missing.
const COMPLETE: &str = "vollstaendig.txt";
/// More are not faster.
const THREADS: usize = 8;
/// Addresses expire, so ask only for a few at a time.
const BATCH: usize = 16;
const MAX_FAILED: usize = 5;

/// Shared with the window while the download runs
#[derive(Default)]
pub struct Progress {
    pub done: AtomicUsize,
    pub bytes: AtomicU64,
    /// Zero until the list of files is known
    pub total: AtomicUsize,
    pub total_bytes: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    /// Files that were not there before
    pub new: usize,
    pub cancelled: bool,
}

/// Where the pack is or will be: below the first folder that has one, else
/// next to the first `roms` folder, else next to the program.
pub fn place(bases: &[PathBuf], program: &Path) -> PathBuf {
    let at = |b: &Path| b.join("downloads").join("Pokémon Masters EX");
    let near = bases.iter().find(|b| at(b).is_dir()).or_else(|| bases.iter().find(|b| b.join("roms").is_dir()));
    at(near.map_or(program, |b| b))
}

pub fn is_complete(dir: &Path) -> bool {
    dir.join(COMPLETE).is_file()
}

/// Downloads everything that is missing in `dir`.
pub fn download(dir: &Path, progress: &Progress) -> Result<Summary> {
    let folder = Folder::new(FOLDER.0, FOLDER.1)?;
    let files = patient(progress, || folder.files())?;
    let source = Remote { folder };
    fetch_all(dir, wanted(files), &source, progress)
}

/// Where files come from; replaced in tests.
trait Origin: Sync {
    fn addresses(&self, files: &[File]) -> Result<Vec<Result<String>>>;
    fn fetch(&self, file: &File, address: &str, attempt: u32) -> Result<Vec<u8>>;
}

struct Remote {
    folder: Folder,
}

impl Origin for Remote {
    fn addresses(&self, files: &[File]) -> Result<Vec<Result<String>>> {
        self.folder.addresses(files)
    }
    fn fetch(&self, file: &File, address: &str, attempt: u32) -> Result<Vec<u8>> {
        self.folder.fetch(file, address, attempt)
    }
}

/// Models and textures with their place below the pack's folder. The names come
/// from outside and must not lead anywhere else.
fn wanted(files: Vec<File>) -> Vec<(File, PathBuf)> {
    let mut seen = HashSet::new();
    let known = |f: &File| {
        let name = f.path.last().map(|n| n.to_lowercase()).unwrap_or_default();
        name.ends_with(".pmx") || name.ends_with(".png")
    };
    files
        .into_iter()
        .filter(known)
        .filter_map(|f| {
            let path: PathBuf = f.path.iter().map(|n| safe(n)).collect();
            seen.insert(path.to_string_lossy().to_lowercase()).then_some((f, path))
        })
        .collect()
}

fn safe(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    let s = s.trim().trim_end_matches(['.', ' ']);
    let stem = s.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.chars().count() == 1);
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT");
    if s.is_empty() || device { format!("_{s}") } else { s.to_owned() }
}

fn fetch_all(dir: &Path, files: Vec<(File, PathBuf)>, origin: &dyn Origin, progress: &Progress) -> Result<Summary> {
    if files.is_empty() {
        bail!("Der Ordner bei MEGA enthält keine Modelle mehr. Vielleicht haben die Autoren das Paket verschoben.");
    }
    std::fs::create_dir_all(dir).with_context(|| format!("Der Ordner {} lässt sich nicht anlegen", dir.display()))?;
    // Leftovers of the last attempt stay, the rest is loaded again.
    let _ = std::fs::remove_file(dir.join(COMPLETE));
    std::fs::write(dir.join("CREDITS.txt"), CREDITS)?;
    progress.total_bytes.store(files.iter().map(|f| f.0.size).sum(), Relaxed);
    progress.total.store(files.len(), Relaxed);
    let count = files.len();
    let present = |f: &(File, PathBuf)| std::fs::metadata(dir.join(&f.1)).is_ok_and(|m| m.is_file() && m.len() == f.0.size);
    let (have, missing): (Vec<_>, Vec<_>) = files.into_iter().partition(present);
    progress.done.store(have.len(), Relaxed);
    progress.bytes.store(have.iter().map(|f| f.0.size).sum(), Relaxed);

    let jobs = Mutex::new(missing.chunks(BATCH));
    // What stopped the download, and single files that could not be loaded
    let error: Mutex<Option<Error>> = Mutex::new(None);
    let failed: Mutex<Vec<Error>> = Mutex::new(Vec::new());
    let stopped = || progress.cancel.load(Relaxed) || error.lock().unwrap().is_some();
    let work = || -> Result<()> {
        loop {
            let Some(batch) = jobs.lock().unwrap().next().filter(|_| !stopped()) else { return Ok(()) };
            let list: Vec<File> = batch.iter().map(|f| f.0.clone()).collect();
            let addresses = patient(progress, || origin.addresses(&list))?;
            for ((file, path), address) in batch.iter().zip(addresses) {
                if stopped() {
                    return Ok(());
                }
                let (mut address, mut attempt) = (Some(address), 0);
                let data = patient(progress, || {
                    // A new address for every further try
                    let url = match address.take() {
                        Some(a) => a?,
                        None => origin.addresses(std::slice::from_ref(file))?.pop().context("address")??,
                    };
                    attempt += 1;
                    origin.fetch(file, &url, attempt - 1)
                });
                let data = match data.with_context(|| path.display().to_string()) {
                    Ok(d) => d,
                    // Without a connection every file would fail.
                    Err(e) => {
                        let mut list = failed.lock().unwrap();
                        if e.is::<Exhausted>() || list.len() >= MAX_FAILED {
                            return Err(e);
                        }
                        list.push(e);
                        continue;
                    }
                };
                save(&dir.join(path), &data)?;
                progress.done.fetch_add(1, Relaxed);
                progress.bytes.fetch_add(file.size, Relaxed);
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(|| {
                if let Err(e) = work() {
                    // Cancelling is no error, and the first one tells the most.
                    error.lock().unwrap().get_or_insert(e);
                }
            });
        }
    });
    let new = progress.done.load(Relaxed) - have.len();
    if progress.cancel.load(Relaxed) {
        return Ok(Summary { new, cancelled: true });
    }
    if let Some(e) = error.into_inner().unwrap() {
        // The limit has nothing to do with the file it happened at.
        return Err(if e.is::<Exhausted>() { Exhausted.into() } else { e });
    }
    let failed = failed.into_inner().unwrap();
    if let Some(e) = failed.first() {
        bail!("{} von {count} Dateien fehlen noch, bitte später fortsetzen. {e:#}", failed.len());
    }
    std::fs::write(dir.join(COMPLETE), format!("{count} Dateien\n"))?;
    Ok(Summary { new, cancelled: false })
}

/// A file with its final name is always complete.
fn save(path: &Path, data: &[u8]) -> Result<()> {
    let part = path.with_added_extension("part");
    let write = || {
        std::fs::create_dir_all(path.parent().unwrap_or(path))?;
        std::fs::write(&part, data)?;
        std::fs::rename(&part, path)
    };
    write().with_context(|| format!("{} lässt sich nicht speichern", path.display()))
}

/// Repeats what fails for passing reasons, with growing pauses.
fn patient<T>(progress: &Progress, mut work: impl FnMut() -> Result<T>) -> Result<T> {
    let mut pause = if cfg!(test) { 1 } else { 1000 };
    for _ in 0..5 {
        match work() {
            Err(e) if e.is::<Busy>() => {}
            other => return other,
        }
        for _ in 0..10 {
            if progress.cancel.load(Relaxed) {
                return Err(anyhow!("abgebrochen"));
            }
            std::thread::sleep(Duration::from_millis(pause / 10));
        }
        pause *= 2;
    }
    work()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hands out the address as content; `bad` files always fail.
    struct Fake {
        bad: &'static str,
        tries: AtomicUsize,
        exhausted: bool,
    }

    impl Origin for Fake {
        fn addresses(&self, files: &[File]) -> Result<Vec<Result<String>>> {
            Ok(files.iter().map(|f| Ok(f.path.join("/"))).collect())
        }
        fn fetch(&self, file: &File, address: &str, _: u32) -> Result<Vec<u8>> {
            if self.exhausted {
                return Err(Exhausted.into());
            }
            // The first try fails for a passing reason.
            if self.tries.fetch_add(1, Relaxed) == 0 || file.path.last().unwrap() == self.bad {
                return Err(Busy::new("besetzt").into());
            }
            Ok(address.as_bytes().to_vec())
        }
    }

    fn fake() -> Fake {
        Fake { bad: "", tries: AtomicUsize::new(0), exhausted: false }
    }

    fn file(path: &[&str]) -> File {
        File::new(path, path.join("/").len() as u64)
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pkm-pack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn list() -> Vec<(File, PathBuf)> {
        wanted(vec![file(&["89 N", "N.pmx"]), file(&["89 N", "tex", "Body.png"]), file(&["89 N", "readme.exe"])])
    }

    #[test]
    fn names_cannot_leave_the_folder() {
        let files = wanted(vec![file(&["..", "a/../b", "C:x.PMX"]), file(&["35 Lt. Surge", "nul.png"]), file(&["35 LT. SURGE", "NUL.png"])]);
        let paths: Vec<_> = files.iter().map(|f| f.1.clone()).collect();
        assert_eq!(paths, [["_", "a_.._b", "C_x.PMX"].iter().collect::<PathBuf>(), ["35 Lt. Surge", "_nul.png"].iter().collect()]);
    }

    #[test]
    fn downloads_and_continues() {
        let dir = folder("resume");
        let first = fetch_all(&dir, list(), &Fake { bad: "Body.png", ..fake() }, &Progress::default());
        assert!(first.unwrap_err().to_string().starts_with("1 von 2 Dateien fehlen"));
        assert!(!is_complete(&dir));
        let progress = Progress::default();
        let second = fetch_all(&dir, list(), &fake(), &progress).unwrap();
        assert_eq!((second, progress.done.into_inner()), (Summary { new: 1, cancelled: false }, 2));
        assert!(is_complete(&dir));
        assert_eq!(std::fs::read(dir.join("89 N/tex/Body.png")).unwrap(), b"89 N/tex/Body.png");
        assert!(dir.join("CREDITS.txt").is_file() && !dir.join("89 N/readme.exe").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stops_when_asked_or_at_the_limit() {
        let dir = folder("stop");
        let progress = Progress::default();
        progress.cancel.store(true, Relaxed);
        assert_eq!(fetch_all(&dir, list(), &fake(), &progress).unwrap(), Summary { new: 0, cancelled: true });
        let e = fetch_all(&dir, list(), &Fake { exhausted: true, ..fake() }, &Progress::default()).unwrap_err();
        assert!(e.is::<Exhausted>() && !is_complete(&dir));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stored_next_to_the_games() {
        let dir = folder("place");
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::create_dir_all(b.join("roms")).unwrap();
        let bases = [a.clone(), b.clone()];
        assert!(place(&bases, &a).starts_with(&b));
        assert!(place(&bases[..1], &a).starts_with(&a));
        std::fs::create_dir_all(place(&bases[..1], &a)).unwrap();
        assert!(place(&bases, &b).starts_with(&a));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
