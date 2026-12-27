//! Sounds of the game. The audio engine only knows numbers, but the game
//! brings the list its programmers used, so the way from the name of an event
//! to a recording can be followed.

use crate::audio::Sound;
use crate::bytes::Bytes;
use crate::switch::wwise;
use anyhow::{Context, Result, ensure};
use memmap2::Mmap;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};

/// Where a recording lies
pub enum Place {
    File(PathBuf),
    Bank { bank: usize, start: usize, len: usize },
}

pub struct Recording {
    pub id: u32,
    /// Name of the shortest event or of the state of the music that plays it
    pub name: Option<String>,
    pub music: bool,
    place: Place,
}

#[derive(Default)]
pub struct Sounds {
    banks: Vec<Mmap>,
    pub list: Vec<Recording>,
}

/// Kinds of objects in a bank
const SOUND: u8 = 2;
const ACTION: u8 = 3;
const EVENT: u8 = 4;
const SEGMENT: u8 = 10;
const TRACK: u8 = 11;
const SWITCH: u8 = 12;
const PLAYLIST: u8 = 13;

struct Object<'a> {
    kind: u8,
    id: u32,
    body: &'a [u8],
}

fn objects(d: &[u8]) -> Vec<Object<'_>> {
    let read = || -> Result<Vec<Object<'_>>> {
        let mut out = Vec::new();
        let mut p = 0;
        while p + 8 <= d.len() {
            let n = d.u32_at(p + 4)? as usize;
            if &d[p..p + 4] == b"HIRC" {
                let mut at = p + 12;
                for _ in 0..d.u32_at(p + 8)? {
                    let len = d.u32_at(at + 1)? as usize;
                    ensure!(len >= 4, "object without a number");
                    out.push(Object { kind: d.u8_at(at)?, id: d.u32_at(at + 5)?, body: d.sub(at + 9, len - 4)? });
                    at += 5 + len;
                }
            }
            p += 8 + n;
        }
        Ok(out)
    };
    read().unwrap_or_default()
}

/// The object above, which stands behind the list of effects
fn parent(d: &[u8], at: usize) -> Result<u32> {
    let effects = d.u8_at(at + 1)? as usize;
    let list = if effects > 0 { 1 + 7 * effects } else { 0 };
    d.u32_at(at + 2 + list + 5)
}

/// Links from the objects of a bank to the ones they play
#[derive(Default)]
struct Links {
    /// Objects by the one above them
    below: HashMap<u32, Vec<u32>>,
    events: Vec<(u32, Vec<u32>)>,
    /// Target of actions that play something
    actions: HashMap<u32, u32>,
    /// Recordings of an object
    sources: HashMap<u32, Vec<u32>>,
    music: HashSet<u32>,
    /// Objects a state of the music leads to
    states: Vec<(u32, u32)>,
}

impl Links {
    fn read(d: &[u8], names: &HashMap<u32, String>) -> Self {
        let mut out = Self::default();
        let list = objects(d);
        let known: HashSet<u32> = list.iter().filter(|o| (SEGMENT..=PLAYLIST).contains(&o.kind)).map(|o| o.id).collect();
        for o in &list {
            // Damaged objects only lose their own links.
            let _ = out.add(o, &known, names);
        }
        out
    }

    fn add(&mut self, o: &Object, known: &HashSet<u32>, names: &HashMap<u32, String>) -> Result<()> {
        let d = o.body;
        match o.kind {
            EVENT => {
                let n = d.u8_at(0)? as usize;
                self.events.push((o.id, (0..n).map(|i| d.u32_at(1 + 4 * i)).collect::<Result<_>>()?));
            }
            ACTION => {
                // Others stop or change something.
                if d.u8_at(1)? == 4 {
                    self.actions.insert(o.id, d.u32_at(2)?);
                }
            }
            SOUND => {
                self.sources.entry(o.id).or_default().push(d.u32_at(5)?);
                // Sources that compute their sound have parameters.
                let base = if d.u8_at(0)? & 15 == 2 { 18 + d.u32_at(14)? as usize } else { 14 };
                self.below.entry(parent(d, base)?).or_default().push(o.id);
            }
            5..=7 | 9 => self.below.entry(parent(d, 0)?).or_default().push(o.id),
            TRACK => {
                let n = d.u32_at(1)?.min(256) as usize;
                let list = (0..n).map(|i| d.u32_at(5 + 14 * i + 5)).collect::<Result<Vec<_>>>()?;
                self.sources.entry(o.id).or_default().extend(list);
                self.music.insert(o.id);
            }
            SEGMENT | SWITCH | PLAYLIST => {
                self.music.insert(o.id);
                let above = parent(d, 1)?;
                self.below.entry(above).or_default().push(o.id);
                // The lists of tracks and states stand somewhere behind.
                for (i, w) in d.windows(4).enumerate() {
                    let id = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                    if id == above || id == o.id || !known.contains(&id) {
                        continue;
                    }
                    if o.kind == SEGMENT {
                        self.below.entry(o.id).or_default().push(id);
                    } else if o.kind == SWITCH && i >= 4 {
                        let state = d.u32_at(i - 4)?;
                        if names.contains_key(&state) {
                            self.states.push((state, id));
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn join(mut self, other: Self) -> Self {
        other.below.into_iter().for_each(|(k, v)| self.below.entry(k).or_default().extend(v));
        other.sources.into_iter().for_each(|(k, v)| self.sources.entry(k).or_default().extend(v));
        self.events.extend(other.events);
        self.actions.extend(other.actions);
        self.music.extend(other.music);
        self.states.extend(other.states);
        self
    }

    /// All recordings below an object, and whether they belong to music
    fn reach(&self, from: u32) -> (BTreeSet<u32>, bool) {
        let (mut out, mut music) = (BTreeSet::new(), false);
        let mut seen = HashSet::new();
        let mut stack = vec![from];
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            music |= self.music.contains(&id);
            out.extend(self.sources.get(&id).into_iter().flatten());
            stack.extend(self.below.get(&id).into_iter().flatten());
        }
        (out, music)
    }

    /// Shortest name for every recording
    fn names(&self, names: &HashMap<u32, String>) -> HashMap<u32, (String, bool)> {
        let mut found: HashMap<u32, (String, bool)> = HashMap::new();
        let mut note = |id: u32, name: &str, music: bool| {
            let better = |old: &(String, bool)| (!old.1, old.0.len(), old.0.as_str()) > (!music, name.len(), name);
            if found.get(&id).is_none_or(better) {
                found.insert(id, (name.to_owned(), music));
            }
        };
        // A piece of music that several states play belongs to the first one.
        let mut places: BTreeMap<u32, &str> = BTreeMap::new();
        for (state, id) in &self.states {
            let name = names[state].as_str();
            let best = places.entry(*id).or_insert(name);
            if (name.len(), name) < (best.len(), best) {
                *best = name;
            }
        }
        for (id, name) in places {
            self.reach(id).0.into_iter().for_each(|r| note(r, name, true));
        }
        let mut open: Vec<(u32, &str)> = Vec::new();
        for (event, actions) in &self.events {
            let Some(name) = names.get(event) else { continue };
            open.extend(actions.iter().filter_map(|a| self.actions.get(a)).map(|target| (*target, name.as_str())));
        }
        open.sort_by_key(|(id, name)| (*id, name.len(), *name));
        // The shortest name of a target is enough for everything below it.
        open.dedup_by_key(|o| o.0);
        for (target, name) in open {
            let (list, music) = self.reach(target);
            // An event for all music says nothing about a piece.
            if !(music && list.len() > 40) {
                list.into_iter().for_each(|r| note(r, name, music));
            }
        }
        found
    }
}

/// Names by number from a header for programmers
fn header(text: &str) -> HashMap<u32, String> {
    let line = |l: &str| {
        let (name, id) = l.trim().strip_prefix("static const AkUniqueID ")?.split_once(" = ")?;
        let id = id.trim_end_matches(';').trim_end_matches('U').parse().ok()?;
        (!["GROUP", "NONE"].contains(&name)).then(|| (id, name.to_owned()))
    };
    text.lines().filter_map(line).collect()
}

impl Sounds {
    /// Missing or damaged files are skipped; a game without audio is fine.
    pub fn open(dir: &Path) -> Self {
        let names = std::fs::read_to_string(dir.join("Wwise_IDs.h")).map(|t| header(&t)).unwrap_or_default();
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        files.sort();
        let with = |end: &'static str| files.iter().filter(move |p| p.extension().is_some_and(|e| e == end)).cloned();
        let map = |p: PathBuf| {
            let file = File::open(p).ok()?;
            // SAFETY: read-only mapping of a game dump the viewer never writes to.
            unsafe { Mmap::map(&file).ok() }
        };
        let banks: Vec<Mmap> = with("bnk").collect::<Vec<_>>().into_par_iter().filter_map(map).collect();
        let links = banks.par_iter().map(|b| Links::read(b, &names)).reduce(Links::default, Links::join);
        let mut found = links.names(&names);

        let mut places: BTreeMap<u32, Place> = BTreeMap::new();
        for (bank, d) in banks.iter().enumerate() {
            for (id, start, len) in wwise::bank(d).unwrap_or_default().0 {
                places.insert(id, Place::Bank { bank, start, len });
            }
        }
        // Banks only hold the beginning of recordings with a file.
        for p in with("wem") {
            if let Some(id) = p.file_stem().and_then(|s| s.to_str()?.parse().ok()) {
                places.insert(id, Place::File(p));
            }
        }
        let list = places.into_iter().map(|(id, place)| {
            let (name, music) = found.remove(&id).map_or((None, false), |(n, m)| (Some(n), m));
            Recording { id, name, music, place }
        });
        Self { list: list.collect(), banks }
    }

    pub fn load(&self, index: usize) -> Result<Sound> {
        match &self.list.get(index).context("sound index")?.place {
            Place::File(path) => wwise::decode(&std::fs::read(path)?),
            Place::Bank { bank, start, len } => wwise::decode(self.banks[*bank].sub(*start, *len)?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(kind: u8, id: u32, body: &[u8]) -> Vec<u8> {
        let mut out = vec![kind];
        out.extend((body.len() as u32 + 4).to_le_bytes());
        out.extend(id.to_le_bytes());
        out.extend(body);
        out
    }

    /// Start of the values all playing objects share
    fn base(parent: u32) -> Vec<u8> {
        let mut out = vec![0, 0, 0, 0, 0, 0, 0];
        out.extend(parent.to_le_bytes());
        out
    }

    fn sound(source: u32, parent: u32) -> Vec<u8> {
        let mut out = vec![1, 0, 4, 0, 0];
        out.extend(source.to_le_bytes());
        out.extend([0; 5]);
        out.extend(base(parent));
        out
    }

    #[test]
    fn events_name_the_recordings_below_them() {
        let text = "x\n static const AkUniqueID PLAY_CRY = 1U;\nstatic const AkUniqueID PLAY_CRY_LOUD = 2U;\nstatic const AkUniqueID C01 = 3U;\nstatic const AkUniqueID GROUP = 4U;";
        let names = header(text);
        assert_eq!(names.len(), 3);
        let play = |target: u32| [vec![3, 4], target.to_le_bytes().to_vec(), vec![0; 8]].concat();
        let event = |action: u32| [vec![1], action.to_le_bytes().to_vec()].concat();
        let track = [vec![0, 1, 0, 0, 0, 1, 0, 4, 0, 0], 700u32.to_le_bytes().to_vec(), vec![0; 5]].concat();
        let segment = [vec![0], base(40), 41u32.to_le_bytes().to_vec()].concat();
        let switch = [vec![0], base(0), 3u32.to_le_bytes().to_vec(), 42u32.to_le_bytes().to_vec()].concat();
        let list = [
            object(SOUND, 10, &sound(500, 20)),
            object(SOUND, 11, &sound(501, 20)),
            object(5, 20, &base(0)),
            object(ACTION, 30, &play(20)),
            object(ACTION, 31, &play(10)),
            object(EVENT, 2, &event(30)),
            object(EVENT, 1, &event(31)),
            object(TRACK, 41, &track),
            object(SEGMENT, 42, &segment),
            object(SWITCH, 40, &switch),
        ]
        .concat();
        let mut bank = b"HIRC".to_vec();
        bank.extend((list.len() as u32 + 4).to_le_bytes());
        bank.extend(10u32.to_le_bytes());
        bank.extend(list);
        let found = Links::read(&bank, &names).names(&names);
        assert_eq!(found[&500], ("PLAY_CRY".to_owned(), false));
        assert_eq!(found[&501], ("PLAY_CRY_LOUD".to_owned(), false));
        assert_eq!(found[&700], ("C01".to_owned(), true));
        // Damaged banks have no names.
        assert!(Links::read(&bank[..40], &names).names(&names).is_empty());
    }
}
