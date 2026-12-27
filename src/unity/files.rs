//! Finds bundles by name and follows the references between them.

use super::bundle::Bundle;
use super::serialized::{Object, Serialized, class};
use super::value::Value;
use anyhow::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// All bundles of a game by the name others refer to them with, which leaves
/// out the topmost folder and has no capitals.
pub struct Library {
    root: PathBuf,
    names: BTreeMap<String, Vec<String>>,
}

impl Library {
    pub fn open(root: &Path) -> Result<Self> {
        let mut names: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut stack = vec![String::new()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(root.join(&dir))?.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let path = if dir.is_empty() { name } else { format!("{dir}/{name}") };
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(path);
                } else if let Some((_, short)) = path.split_once('/') {
                    names.entry(short.to_lowercase()).or_default().push(path);
                }
            }
        }
        names.values_mut().for_each(|v| v.sort());
        Ok(Self { root: root.to_path_buf(), names })
    }

    /// Bundles in a folder like "pokemons/battle", without the ones in folders
    /// below it: end of the name and path
    pub fn folder<'a>(&'a self, dir: &str) -> impl Iterator<Item = (&'a str, &'a str)> + use<'a> {
        let start = format!("{dir}/");
        let n = start.len();
        let within = self.names.range(start.clone()..).take_while(move |(k, _)| k.starts_with(&start));
        within.filter(move |(k, _)| !k[n..].contains('/')).flat_map(move |(k, v)| v.iter().map(move |p| (&k[n..], p.as_str())))
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.names.values().flatten().map(String::as_str)
    }

    /// The file of a bundle on disk
    pub fn path(&self, bundle: &str) -> PathBuf {
        self.root.join(bundle)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }
}

/// An object in one of the opened files
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct At {
    pub file: usize,
    pub id: i64,
}

struct Entry {
    path: String,
    bundle: Bundle,
    main: OnceLock<Option<Serialized>>,
    /// Files the bundle refers to; `None` until somebody asks
    others: Option<Vec<Option<usize>>>,
}

/// Files opened to load one asset
pub struct Files<'a> {
    library: &'a Library,
    entries: Vec<Entry>,
}

impl<'a> Files<'a> {
    pub fn new(library: &'a Library) -> Self {
        Self { library, entries: Vec::new() }
    }

    /// Opens a bundle by its path below the folder of all bundles.
    pub fn open(&mut self, path: &str) -> Result<usize> {
        if let Some(i) = self.entries.iter().position(|e| e.path == path) {
            return Ok(i);
        }
        let bundle = Bundle::open(&self.library.path(path)).with_context(|| path.to_owned())?;
        self.entries.push(Entry { path: path.to_owned(), bundle, main: OnceLock::new(), others: None });
        Ok(self.entries.len() - 1)
    }

    /// Objects of a file
    pub fn content(&self, file: usize) -> Result<&Serialized> {
        let e = self.entries.get(file).context("file number")?;
        let read = || {
            // Scenes keep the assets they share in a second file.
            let named = |n: &&super::bundle::Node| !n.name.contains(".res");
            let node = e.bundle.nodes.iter().find(|n| n.name.ends_with(".sharedAssets")).or(e.bundle.nodes.iter().find(named))?;
            Serialized::parse(e.bundle.read_all(node).ok()?).ok()
        };
        e.main.get_or_init(read).as_ref().with_context(|| format!("{}: Datei nicht lesbar", e.path))
    }

    /// The object that describes the content of a bundle
    pub fn listing(&self, file: usize) -> Result<Value> {
        let c = self.content(file)?;
        c.read(c.of_class(class::BUNDLE).next().context("bundle without a listing")?)
    }

    /// Names and objects in the listing of a bundle
    pub fn contained(&self, file: usize) -> Result<Vec<(String, At)>> {
        let list = self.listing(file)?;
        let entry = |(name, v): (&Value, &Value)| (name.text().to_owned(), At { file, id: v.get("asset.m_PathID").int() });
        Ok(list.get("m_Container").pairs().map(entry).collect())
    }

    /// The object a reference inside of a file points to. Files that are
    /// missing and empty references give nothing.
    pub fn follow(&mut self, file: usize, pointer: &Value) -> Option<At> {
        let (number, id) = (pointer.get("m_FileID").size(), pointer.get("m_PathID").int());
        if id == 0 {
            return None;
        }
        if number == 0 {
            return Some(At { file, id });
        }
        if self.entries.get(file)?.others.is_none() {
            let others = self.others(file).unwrap_or_default();
            self.entries[file].others = Some(others);
        }
        let other = (*self.entries[file].others.as_ref()?.get(number - 1)?)?;
        Some(At { file: other, id })
    }

    fn others(&mut self, file: usize) -> Result<Vec<Option<usize>>> {
        let wanted = self.content(file)?.externals.clone();
        let names: Vec<String> = self.listing(file)?.get("m_Dependencies").list().iter().map(|n| n.text().to_owned()).collect();
        let library = self.library;
        let mut found: HashMap<String, usize> = HashMap::new();
        for path in names.iter().filter_map(|n| library.names.get(n)).flatten() {
            let Ok(i) = self.open(path) else { continue };
            for n in &self.entries[i].bundle.nodes {
                found.insert(n.name.to_lowercase(), i);
            }
        }
        Ok(wanted.iter().map(|w| found.get(w).copied()).collect())
    }

    pub fn object(&self, at: At) -> Result<&Object> {
        self.content(at.file)?.object(at.id).with_context(|| format!("object {} is missing", at.id))
    }

    pub fn class(&self, at: At) -> i32 {
        self.object(at).map_or(0, |o| o.class)
    }

    pub fn read(&self, at: At) -> Result<Value> {
        self.content(at.file)?.read(self.object(at)?)
    }

    /// Data next to an object, if it has none itself
    pub fn data(&self, at: At, own: &Value, stream: &Value) -> Result<Vec<u8>> {
        if !own.bytes().is_empty() {
            return Ok(own.bytes().to_vec());
        }
        let path = stream.get("path").text();
        let name = path.rsplit('/').next().unwrap_or(path);
        if name.is_empty() {
            bail!("object {} without data", at.id);
        }
        let e = self.entries.get(at.file).context("file number")?;
        let node = e.bundle.node(name).with_context(|| format!("{name} fehlt"))?;
        let size = stream.get("size").size();
        ensure!(size < 1 << 30, "implausible size of data");
        e.bundle.read(node, stream.get("offset").size(), size)
    }
}
