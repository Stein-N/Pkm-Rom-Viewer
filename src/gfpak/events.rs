//! Names of sounds. Sound banks only hold hashes of the names of their events,
//! but the program, scripts and tables of the game contain the names.

use crate::bytes::Bytes;
use crate::lz4;
use anyhow::{Result, ensure};
use std::collections::HashMap;

/// FNV-1 of the name in lower case, which Wwise uses for its events
fn hash(name: &str) -> u32 {
    name.bytes().fold(0x811C_9DC5, |h: u32, b| h.wrapping_mul(0x0100_0193) ^ b.to_ascii_lowercase() as u32)
}

#[derive(Default)]
pub struct Names(HashMap<u32, String>);

impl Names {
    pub fn add(&mut self, name: &str) {
        self.0.entry(hash(name)).or_insert_with(|| name.to_owned());
    }

    /// Names in a file, such as "Play_BGM_field"
    pub fn search(&mut self, d: &[u8]) {
        for word in d.split(|b| !b.is_ascii_alphanumeric() && *b != b'_') {
            // A length in front of the name can look like a letter.
            let start = word.windows(5).take(3).position(|w| w == b"Play_");
            if let Some(name) = start.and_then(|s| std::str::from_utf8(&word[s..]).ok()).filter(|n| n.len() > 7 && n.len() < 64) {
                self.add(name);
            }
        }
    }

    /// Cries and steps of Pokémon, which the program puts together itself
    pub fn add_pokemon(&mut self, species: usize) {
        for s in 0..species {
            for n in 0..30 {
                self.add(&format!("Play_pv{s:04}_{n:02}"));
            }
            self.add(&format!("Play_pv{s:04}_park"));
            for kind in ["", "Btl_", "EV_"] {
                for (form, n) in (0..12).flat_map(|f| (0..6).map(move |n| (f, n))) {
                    self.add(&format!("Play_PV_{kind}{s:03}_{form:02}_{n:02}"));
                }
            }
            for step in ["Step", "Landing", "Down", "Walk", "Run", "Fly", "Float", "Other", "Other2", "Other3", "Wall"] {
                self.add(&format!("Play_{s:03}_{step}"));
            }
        }
    }
}

/// The parts of a program (NSO) in memory
pub fn program(d: &[u8]) -> Result<Vec<Vec<u8>>> {
    ensure!(d.magic(b"NSO0"), "no NSO file");
    let flags = d.u32_at(12)?;
    (0..3)
        .map(|i| {
            let at = 0x10 + 16 * i;
            let (start, size) = (d.u32_at(at)? as usize, d.u32_at(at + 8)? as usize);
            Ok(if flags >> i & 1 != 0 { lz4::block(d.sub(start, d.u32_at(0x60 + 4 * i)? as usize)?, size)? } else { d.sub(start, size)?.to_vec() })
        })
        .collect()
}

/// What a bank says about its sounds
#[derive(Default)]
struct Graph {
    /// Object -> object that contains it
    parents: HashMap<u32, u32>,
    /// Object -> streams it plays
    sources: Vec<(u32, u32)>,
    /// Action -> object it starts
    actions: HashMap<u32, u32>,
    /// Event -> its actions
    events: Vec<(u32, Vec<u32>)>,
    /// State, such as the place one is in, and the music for it
    choices: Vec<(u32, u32)>,
}

/// Position of the parent behind the effects of an object
fn parent(d: &[u8], at: usize) -> Result<u32> {
    let effects = d.u8_at(at + 1)? as usize;
    let skip = if effects > 0 { 1 + 7 * effects } else { 0 };
    // Flag for attachments and the bus
    d.u32_at(at + 2 + skip + 1 + 4)
}

fn track(d: &[u8], at: usize, id: u32, g: &mut Graph) -> Result<()> {
    let count = d.u32_at(at + 1)?.min(4096) as usize;
    let mut p = at + 5;
    for _ in 0..count {
        g.sources.push((id, d.u32_at(p + 5)?));
        p += 14;
    }
    let clips = d.u32_at(p)?.min(4096) as usize;
    p += 4 + 40 * clips + if clips > 0 { 4 } else { 0 };
    let curves = d.u32_at(p)?.min(4096);
    p += 4;
    for _ in 0..curves {
        p += 12 + 12 * d.u32_at(p + 8)?.min(65536) as usize;
    }
    g.parents.insert(id, parent(d, p)?);
    Ok(())
}

/// Ends of the tree by which music is chosen: a state, an object, the usual
/// weight and the usual chance
fn choices(d: &[u8]) -> Vec<(u32, u32)> {
    let is_end = |w: &&[u8]| w[8..] == [50, 0, 100, 0];
    d.windows(12).filter(is_end).map(|w| (u32::from_le_bytes([w[0], w[1], w[2], w[3]]), u32::from_le_bytes([w[4], w[5], w[6], w[7]]))).collect()
}

/// Streams of the music for each state
pub fn by_state<'a>(banks: impl Iterator<Item = &'a [u8]>) -> HashMap<u32, Vec<u32>> {
    let mut g = Graph::default();
    for d in banks.filter(|d| d.magic(b"BKHD")) {
        let _ = read(d, &mut g);
    }
    let within = |mut at: u32, object: u32| {
        for _ in 0..32 {
            if at == object {
                return true;
            }
            match g.parents.get(&at) {
                Some(&up) if up != 0 => at = up,
                _ => break,
            }
        }
        false
    };
    let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
    for (state, object) in g.choices.iter().filter(|c| g.parents.contains_key(&c.1)) {
        let list = out.entry(*state).or_default();
        for (o, stream) in g.sources.iter().filter(|s| within(s.0, *object)) {
            if *o != 0 && !list.contains(stream) {
                list.push(*stream);
            }
        }
    }
    out
}

fn read(d: &[u8], g: &mut Graph) -> Result<()> {
    let mut p = 0;
    while p + 8 <= d.len() {
        let (body, n) = (p + 8, d.u32_at(p + 4)? as usize);
        if &d[p..p + 4] == b"HIRC" {
            let mut q = body + 4;
            for _ in 0..d.u32_at(body)? {
                let (kind, len) = (d.u8_at(q)?, d.u32_at(q + 1)? as usize);
                let (id, at) = (d.u32_at(q + 5)?, q + 9);
                // Damaged objects only cost their names.
                let _ = (|| -> Result<()> {
                    match kind {
                        2 => {
                            g.sources.push((id, d.u32_at(at + 5)?));
                            // Synthesizers have settings of varying length instead.
                            g.parents.insert(id, parent(d, at + 14)?);
                        }
                        3 => {
                            g.actions.insert(id, d.u32_at(at + 2)?);
                        }
                        4 => {
                            let list = (0..d.u8_at(at)? as usize).map(|i| d.u32_at(at + 1 + 4 * i)).collect::<Result<_>>()?;
                            g.events.push((id, list));
                        }
                        5 | 6 | 7 | 9 => {
                            g.parents.insert(id, parent(d, at)?);
                        }
                        10 | 12 | 13 => {
                            g.parents.insert(id, parent(d, at + 1)?);
                            if kind == 12 {
                                g.choices.extend(choices(d.sub(at, len.saturating_sub(4))?));
                            }
                        }
                        11 => track(d, at, id, g)?,
                        _ => {}
                    }
                    Ok(())
                })();
                q += 5 + len;
            }
        }
        p = body + n;
    }
    Ok(())
}

/// Names of the first event that plays a stream, by the number of the stream
pub fn streams<'a>(banks: impl Iterator<Item = &'a [u8]>, names: &Names) -> HashMap<u32, String> {
    let mut g = Graph::default();
    for d in banks.filter(|d| d.magic(b"BKHD")) {
        let _ = read(d, &mut g);
    }
    let mut started: HashMap<u32, &str> = HashMap::new();
    for (event, actions) in &g.events {
        let Some(name) = names.0.get(event) else { continue };
        for target in actions.iter().filter_map(|a| g.actions.get(a)) {
            let known = started.entry(*target).or_insert(name);
            // Several events may play the same, the choice must not change.
            if name.as_str() < *known {
                *known = name;
            }
        }
    }
    let mut out: HashMap<u32, String> = HashMap::new();
    for &(object, stream) in &g.sources {
        let mut at = object;
        // Damaged data could contain a circle.
        for _ in 0..32 {
            if let Some(name) = started.get(&at) {
                let known = out.entry(stream).or_insert_with(|| (*name).to_owned());
                if *name < known.as_str() {
                    *known = (*name).to_owned();
                }
                break;
            }
            match g.parents.get(&at) {
                Some(&up) if up != 0 => at = up,
                _ => break,
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_gets_the_name_of_its_event() {
        let object = |kind: u8, id: u32, body: &[u8]| {
            let mut o = vec![kind];
            o.extend((body.len() as u32 + 4).to_le_bytes());
            o.extend(id.to_le_bytes());
            o.extend(body);
            o
        };
        let mut sound = vec![0, 0, 0, 0, 0];
        sound.extend(777u32.to_le_bytes());
        sound.extend([0; 5]);
        // No effects, bus 0, inside of object 20
        sound.extend([0, 0, 0, 0, 0, 0, 0, 20, 0, 0, 0]);
        let mut hirc = 4u32.to_le_bytes().to_vec();
        hirc.extend(object(2, 10, &sound));
        hirc.extend(object(5, 20, &[0; 11]));
        hirc.extend(object(3, 30, &[3, 4, 20, 0, 0, 0]));
        hirc.extend(object(4, hash("Play_PV_001_00_00"), &[1, 30, 0, 0, 0]));
        let mut bank = b"BKHD\0\0\0\0HIRC".to_vec();
        bank.extend((hirc.len() as u32).to_le_bytes());
        bank.extend(hirc);
        let mut names = Names::default();
        names.add_pokemon(2);
        assert_eq!(streams([&bank[..]].into_iter(), &names).get(&777).map(String::as_str), Some("Play_PV_001_00_00"));
        assert!(streams([&bank[..40]].into_iter(), &names).is_empty());
    }

    #[test]
    fn music_depends_on_a_state() {
        let words = |l: &[u32]| l.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let d = [vec![1, 2, 3], words(&[7, 20, 100 << 16 | 50]), vec![9], words(&[8, 21, 1])].concat();
        assert_eq!(choices(&d), [(7, 20)]);
        assert!(choices(&[]).is_empty() && by_state([&b"BKHD"[..]].into_iter()).is_empty());
    }

    #[test]
    fn names_are_found_in_files() {
        let mut n = Names::default();
        n.search(b"\x01\0Play_BGM_field\0xx Play_a \0zPlay_me_item\0");
        assert!(n.0.contains_key(&hash("play_bgm_FIELD")) && n.0.contains_key(&hash("Play_me_item")));
        assert_eq!(n.0.len(), 2);
    }
}
