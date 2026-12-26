//! Looks for newer releases on GitHub and replaces the program with them.

use crate::net;
use crate::sha256::sha256;
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::thread::sleep;
use std::time::Duration;
use ureq::Body;
use ureq::http::Response;

/// The version of this program
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// For downloading it by hand
pub const PAGE: &str = "https://github.com/Stein-N/Pkm-Rom-Viewer/releases/latest";
/// Name of the program in every release, see `.github/workflows/release.yml`
const ASSET: &str = "Pkm-Rom-Viewer.exe";
/// The program has about 20 MB.
const LARGEST: u64 = 256 << 20;

/// Where releases come from. Tests bring their own server.
struct Server {
    latest: &'static str,
    /// Folder of the files, followed by tag and name
    files: &'static str,
    /// Also applies to redirects
    https_only: bool,
}

const GITHUB: Server = Server {
    latest: "https://api.github.com/repos/Stein-N/Pkm-Rom-Viewer/releases/latest",
    files: "https://github.com/Stein-N/Pkm-Rom-Viewer/releases/download",
    https_only: true,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub size: u64,
    sha256: [u8; 32],
    address: String,
}

/// Shared with the thread that loads and installs
#[derive(Default)]
pub struct Progress {
    pub bytes: AtomicU64,
    /// Set by whoever comes first: the user who cancels or the installation,
    /// which must not be interrupted
    decided: AtomicBool,
}

impl Progress {
    /// Returns false if it is too late.
    pub fn cancel(&self) -> bool {
        self.decide()
    }

    fn decide(&self) -> bool {
        !self.decided.swap(true, Relaxed)
    }
}

/// The latest release if it is newer than this program
pub fn check() -> Result<Option<Release>> {
    GITHUB.newer_than(VERSION)
}

/// Loads a release and puts it in the place of `exe`. Returns false if the
/// user cancelled. `exe` is only touched once everything has arrived.
pub fn run(release: &Release, exe: &Path, progress: &Progress) -> Result<bool> {
    GITHUB.update(release, exe, progress)
}

impl Server {
    fn get(&self, address: &str, limit: Duration) -> Result<Response<Body>> {
        let request = net::agent(limit).get(address).config().https_only(self.https_only).user_agent("Pkm-Rom-Viewer");
        request.build().call().map_err(|e| match e {
            ureq::Error::StatusCode(n) => anyhow!("GitHub antwortet mit Fehler {n}."),
            e => anyhow!("Keine Verbindung zu GitHub: {e}"),
        })
    }

    fn newer_than(&self, version: &str) -> Result<Option<Release>> {
        let mut reply = self.get(self.latest, Duration::from_secs(20))?;
        let reply = reply.body_mut().with_config().limit(4 << 20).read_to_vec()?;
        Ok(Some(self.release(&reply)?).filter(|r| is_newer(&r.version, version)))
    }

    /// Reads GitHub's description of a release.
    fn release(&self, reply: &[u8]) -> Result<Release> {
        let v: Value = serde_json::from_slice(reply)?;
        let tag = v["tag_name"].as_str().context("no tag")?;
        // Becomes part of the address.
        ensure!(numbers(tag).is_some(), "{tag} is not a version");
        let assets = v["assets"].as_array().context("no files")?;
        let asset = assets.iter().find(|a| a["name"] == ASSET).context("no program")?;
        let size = asset["size"].as_u64().filter(|s| (1..=LARGEST).contains(s)).context("no usable size")?;
        let digest = asset["digest"].as_str().and_then(|d| hash(d.strip_prefix("sha256:")?));
        Ok(Release {
            version: tag.trim_start_matches('v').to_owned(),
            notes: v["body"].as_str().unwrap_or_default().trim().to_owned(),
            size,
            sha256: digest.context("no checksum")?,
            address: format!("{}/{tag}/{ASSET}", self.files),
        })
    }

    /// The verified program, or nothing if the user cancelled
    fn download(&self, release: &Release, progress: &Progress) -> Result<Option<Vec<u8>>> {
        let reply = self.get(&release.address, Duration::from_secs(1800))?;
        let mut body = reply.into_body().into_with_config().limit(release.size + 1).reader();
        let mut data = Vec::with_capacity(release.size as usize);
        let mut part = vec![0; 64 << 10];
        loop {
            if progress.decided.load(Relaxed) {
                return Ok(None);
            }
            match body.read(&mut part).context("Der Download ist abgebrochen")? {
                0 => break,
                n => data.extend(&part[..n]),
            }
            progress.bytes.store(data.len() as u64, Relaxed);
        }
        let intact = data.len() as u64 == release.size && sha256(&data) == release.sha256;
        ensure!(intact, "Die neue Version kam beschädigt an und wurde verworfen.");
        Ok(Some(data))
    }

    fn update(&self, release: &Release, exe: &Path, progress: &Progress) -> Result<bool> {
        // Better to know before the download than after it
        let new = exe.with_added_extension("new");
        File::create(&new).and_then(|_| fs::remove_file(&new)).map_err(|e| refused(exe, e))?;
        let Some(data) = self.download(release, progress)? else { return Ok(false) };
        if !progress.decide() {
            return Ok(false);
        }
        install(exe, &data)?;
        Ok(true)
    }
}

/// The numbers of "0.10.0" or "v0.10.0", without zeros at the end. Preliminary
/// versions such as "1.0.0-beta" have none.
fn numbers(version: &str) -> Option<Vec<u32>> {
    let parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let number = |p: &str| p.bytes().all(|b| b.is_ascii_digit()).then(|| p.parse().ok())?;
    let mut all = parts.map(number).collect::<Option<Vec<u32>>>()?;
    while all.last() == Some(&0) {
        all.pop();
    }
    Some(all)
}

fn is_newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(a), Some(b)) if a > b)
}

fn hash(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// The file of this program, if it is one that updates may replace
pub fn own_exe() -> Option<PathBuf> {
    std::env::current_exe().ok().filter(|e| cfg!(windows) && !is_build(e))
}

/// Whether Cargo has just built the program
fn is_build(exe: &Path) -> bool {
    let cargo = |d: &Path| d.file_name().is_some_and(|n| n == "target") || d.join("CACHEDIR.TAG").is_file();
    exe.ancestors().skip(1).any(cargo)
}

/// Windows does not allow overwriting a running program, but renaming it.
/// Whatever goes wrong, the old one is back in its place afterwards.
fn install(exe: &Path, data: &[u8]) -> Result<()> {
    let new = exe.with_added_extension("new");
    let write = || {
        let mut file = File::create(&new)?;
        file.write_all(data)?;
        file.sync_all()
    };
    let result = write().map_err(|e| refused(exe, e)).and_then(|()| swap(exe, &new));
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

fn swap(exe: &Path, new: &Path) -> Result<()> {
    let old = exe.with_added_extension("old");
    if !remove(&old) {
        bail!("Die vorige Version läuft noch. Bitte alle Fenster des Viewers schließen und ihn neu starten.");
    }
    fs::rename(exe, &old).map_err(|e| refused(exe, e))?;
    if let Err(e) = rename(new, exe) {
        rename(&old, exe).with_context(|| format!("Die bisherige Version liegt jetzt unter {}", old.display()))?;
        return Err(refused(exe, e));
    }
    Ok(())
}

/// Virus scanners like to hold on to new programs for a moment.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..10 {
        match fs::rename(from, to) {
            Err(e) if e.kind() == ErrorKind::PermissionDenied || e.raw_os_error() == Some(32) => {}
            other => return other,
        }
        sleep(Duration::from_millis(100));
    }
    fs::rename(from, to)
}

/// Whether the file is gone
fn remove(file: &Path) -> bool {
    fs::remove_file(file).map_or_else(|e| e.kind() == ErrorKind::NotFound, |()| true)
}

fn refused(exe: &Path, e: io::Error) -> anyhow::Error {
    let dir = exe.parent().unwrap_or(exe).display();
    match e.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => anyhow!(
            "Der Ordner {dir} ist nicht beschreibbar. Verschiebe den Viewer in einen anderen Ordner oder lade die neue Version selbst herunter."
        ),
        _ => anyhow!("Die neue Version lässt sich nicht in {dir} ablegen: {e}"),
    }
}

/// Starts the new version. If that fails, the old one returns to its place.
pub fn restart(exe: &Path, args: &[String]) -> Result<()> {
    let Err(e) = Command::new(exe).args(args).spawn() else { return Ok(()) };
    rename(&exe.with_added_extension("old"), exe)?;
    bail!("Die neue Version ließ sich nicht starten, die bisherige bleibt installiert: {e}")
}

/// Removes what an update left behind. The old version may still be closing.
pub fn clean(exe: &Path) {
    remove(&exe.with_added_extension("new"));
    let old = exe.with_added_extension("old");
    for _ in 0..20 {
        if remove(&old) {
            return;
        }
        sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pkm-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut all: Vec<_> =
            fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        all.sort();
        all
    }

    fn reply(tag: &str, program: &[u8]) -> Value {
        let digest: String = sha256(program).iter().map(|b| format!("{b:02x}")).collect();
        json!({"tag_name": tag, "body": "Neu:\r\n- mehr\r\n", "assets": [
            {"name": "notes.txt", "size": 3, "digest": null},
            {"name": ASSET, "size": program.len(), "digest": format!("sha256:{digest}")},
        ]})
    }

    /// Answers every request with what `answer` returns for its path. The
    /// announced length can be larger than what is sent.
    fn serve(answer: impl Fn(&str) -> (usize, Vec<u8>) + Send + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(io::Result::ok);
                let Some(first) = lines.next() else { continue };
                let rest: Vec<String> = lines.take_while(|l| !l.is_empty()).collect();
                assert!(rest.iter().any(|l| l.eq_ignore_ascii_case("user-agent: Pkm-Rom-Viewer")));
                let (length, data) = answer(first.split(' ').nth(1).unwrap());
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(&data);
            }
        });
        let leak = |s: String| &*Box::leak(s.into_boxed_str());
        Server { latest: leak(format!("{root}/latest")), files: leak(format!("{root}/files")), https_only: false }
    }

    #[test]
    fn versions_are_compared_by_number() {
        for (new, old) in [("0.10.0", "0.9.0"), ("v0.6.0", "0.5.9"), ("1.0", "0.99.99"), ("0.5.0.1", "0.5.0")] {
            assert!(is_newer(new, old) && !is_newer(old, new), "{new} {old}");
        }
        assert!(!is_newer("0.5.0", "0.5.0") && !is_newer("0.5", "0.5.0"));
        for odd in ["", "nightly", "1.0.0-beta", "1..2", "+1.0", "../1", "99999999999.0"] {
            assert!(!is_newer(odd, "0.5.0"), "{odd}");
        }
        assert!(numbers(VERSION).is_some());
    }

    #[test]
    fn reads_the_reply_of_github() {
        let read = |v: &Value| GITHUB.release(v.to_string().as_bytes());
        let good = reply("v0.6.0", b"abc");
        let r = read(&good).unwrap();
        assert_eq!((r.version.as_str(), r.notes.as_str(), r.size), ("0.6.0", "Neu:\r\n- mehr", 3));
        assert_eq!(r.sha256, sha256(b"abc"));
        assert_eq!(r.address, "https://github.com/Stein-N/Pkm-Rom-Viewer/releases/download/v0.6.0/Pkm-Rom-Viewer.exe");
        // Without a way to verify the file there is no update.
        for (key, value) in [
            ("digest", Value::Null),
            ("digest", "sha256:12".into()),
            ("digest", format!("md5:{}", "0".repeat(64)).into()),
            ("digest", format!("sha256:{}", "ä".repeat(32)).into()),
            ("size", 0.into()),
            ("size", (LARGEST + 1).into()),
            ("name", "Other.exe".into()),
        ] {
            let mut v = good.clone();
            v["assets"][1][key] = value;
            assert!(read(&v).is_err(), "{key}");
        }
        assert!(read(&reply("../../other", b"abc")).is_err());
        assert!(read(&json!({"message": "API rate limit exceeded"})).is_err());
        assert!(GITHUB.release(b"<html>").is_err());
    }

    #[test]
    fn only_https_reaches_github() {
        let e = GITHUB.get("http://127.0.0.1:9/x", Duration::from_secs(1)).unwrap_err();
        assert!(e.to_string().contains("https only"), "{e}");
    }

    #[test]
    fn a_newer_release_replaces_the_program() {
        let dir = temp("run");
        let exe = dir.join("Viewer.exe");
        fs::write(&exe, "old").unwrap();
        let program: Vec<u8> = (0..300_000u32).map(|i| (i * 7) as u8).collect();
        let (info, body) = (reply("0.10.0", &program).to_string().into_bytes(), program.clone());
        let server = serve(move |path| match path {
            "/latest" => (info.len(), info.clone()),
            "/files/0.10.0/Pkm-Rom-Viewer.exe" => (body.len(), body.clone()),
            other => panic!("{other}"),
        });
        assert_eq!(server.newer_than("0.10.0").unwrap(), None);
        assert_eq!(server.newer_than("0.11.0").unwrap(), None);
        let release = server.newer_than("0.9.0").unwrap().unwrap();

        // Cancelled before anything was installed
        let progress = Progress::default();
        assert!(progress.cancel());
        assert!(!server.update(&release, &exe, &progress).unwrap());
        assert_eq!((fs::read(&exe).unwrap(), files(&dir)), (b"old".to_vec(), vec!["Viewer.exe".to_owned()]));

        let progress = Progress::default();
        assert!(server.update(&release, &exe, &progress).unwrap());
        assert_eq!(progress.bytes.load(Relaxed), 300_000);
        assert!(!progress.cancel());
        assert!(fs::read(&exe).unwrap() == program);
        assert_eq!(fs::read(dir.join("Viewer.exe.old")).unwrap(), b"old");
        clean(&exe);
        assert_eq!(files(&dir), ["Viewer.exe"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn damaged_downloads_are_not_installed() {
        let dir = temp("damaged");
        let exe = dir.join("Viewer.exe");
        fs::write(&exe, "old").unwrap();
        for (length, sent) in [(8, "newer"), (5, "newer"), (9, "new files"), (8, "nEw file")] {
            let server = serve(move |_| (length, sent.into()));
            let release = server.release(reply("9.0.0", b"new file").to_string().as_bytes()).unwrap();
            assert!(server.update(&release, &exe, &Progress::default()).is_err(), "{sent}");
            assert_eq!((fs::read(&exe).unwrap(), files(&dir)), (b"old".to_vec(), vec!["Viewer.exe".to_owned()]));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_installations_keep_the_old_version() {
        let dir = temp("install");
        let exe = dir.join("Viewer.exe");
        fs::write(&exe, "old").unwrap();
        // Nothing to put into place, so the second step fails.
        assert!(swap(&exe, &dir.join("missing")).is_err());
        assert_eq!((fs::read(&exe).unwrap(), files(&dir)), (b"old".to_vec(), vec!["Viewer.exe".to_owned()]));
        // An even older version that cannot be removed
        fs::create_dir(dir.join("Viewer.exe.old")).unwrap();
        assert!(install(&exe, b"new").unwrap_err().to_string().contains("läuft noch"));
        assert_eq!((fs::read(&exe).unwrap(), files(&dir).len()), (b"old".to_vec(), 2));
        fs::remove_dir(dir.join("Viewer.exe.old")).unwrap();
        // Not a program, so it does not start.
        install(&exe, b"new").unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert!(restart(&exe, &[]).unwrap_err().to_string().contains("bisherige bleibt"));
        assert_eq!((fs::read(&exe).unwrap(), files(&dir)), (b"old".to_vec(), vec!["Viewer.exe".to_owned()]));
        fs::remove_dir_all(&dir).unwrap();
        // Without a folder to write to
        assert!(install(&exe, b"new").is_err());
        // Noticed before anything is loaded
        let e = GITHUB.update(&Release::default(), &exe, &Progress::default()).unwrap_err().to_string();
        assert!(e.contains("nicht in"), "{e}");
        let e = refused(&exe, ErrorKind::PermissionDenied.into()).to_string();
        assert!(e.contains("nicht beschreibbar") && e.contains(&dir.display().to_string()));
    }

    #[test]
    fn builds_of_cargo_are_left_alone() {
        assert!(is_build(&std::env::current_exe().unwrap()) && own_exe().is_none());
        assert!(is_build(Path::new("D:/Project/target/release/pkm-rom-viewer.exe")));
        assert!(!is_build(Path::new("E:/Tools/Pkm-Rom-Viewer.exe")));
        let dir = temp("build");
        assert!(!is_build(&dir.join("debug/viewer.exe")));
        fs::write(dir.join("CACHEDIR.TAG"), "").unwrap();
        assert!(is_build(&dir.join("debug/viewer.exe")));
        fs::remove_dir_all(dir).unwrap();
    }
}
