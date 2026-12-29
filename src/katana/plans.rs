//! Pieces of maps: columns of blocks with objects in them. Nothing in the game
//! says where the pieces are in the world, as far as is known.

use super::tables::Tables;
use crate::bytes::Bytes;
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use std::collections::HashMap;

/// A field without a block, and one that leaves what is there
pub const AIR: u16 = 0;
pub const KEEP: u16 = 2047;

/// Something that stands on a field
pub struct Object {
    pub at: [u8; 3],
    /// In quarters
    pub turn: u8,
    pub number: u16,
}

/// Equal blocks on top of each other
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub height: u16,
    pub block: u16,
}

/// A spot that has a number within its piece
pub struct Spot {
    pub at: [u8; 3],
    pub turn: u8,
    pub number: u32,
}

pub struct Plan {
    /// Width, height and depth in blocks
    pub size: [usize; 3],
    pub objects: Vec<Object>,
    pub spots: Vec<Spot>,
    /// First run of each column and the end of the last one
    starts: Vec<u32>,
    runs: Vec<Run>,
}

impl Plan {
    /// Blocks of a column from bottom to top
    pub fn column(&self, x: usize, z: usize) -> &[Run] {
        let i = z * self.size[0] + x;
        let end = |k: usize| self.starts.get(k).map_or(0, |n| *n as usize);
        if x < self.size[0] { self.runs.get(end(i)..end(i + 1)).unwrap_or(&[]) } else { &[] }
    }
}

struct Body {
    objects: Vec<Object>,
    starts: Vec<u32>,
    runs: Vec<Run>,
}

/// The columns end where the runs begin, which is where the count of runs fits
/// the rest of the file.
fn body(d: &[u8]) -> Result<Body> {
    let count = d.u16_at(0)? as usize;
    let first = 4 + 10 * count;
    let mut starts = Vec::new();
    let mut at = first;
    loop {
        let n = d.u32_at(at)?;
        ensure!(starts.last().map_or(n == 0, |l| n >= *l), "keine Spalten");
        starts.push(n);
        at += 4;
        // Files are filled up to four bytes.
        if n > 0 && (n as usize * 6..n as usize * 6 + 4).contains(&(d.len() - at)) {
            break;
        }
    }
    let objects = (0..count).map(|i| {
        let e = d.sub(4 + 10 * i, 10)?;
        Ok(Object { at: [e[0], e[1], e[2]], turn: e[3] & 3, number: e.u16_at(4)? })
    }).collect::<Result<_>>()?;
    let runs = d[at..].as_chunks::<6>().0.iter().map(|r| Run { height: u16::from_le_bytes([r[0], r[1]]), block: u16::from_le_bytes([r[2], r[3]]) }).collect();
    Ok(Body { objects, starts, runs })
}

/// Size, middle and spots of a piece
struct Head {
    size: [usize; 3],
    spots: Vec<Spot>,
}

fn head(d: &[u8]) -> Result<Head> {
    let size = [d.u8_at(0)?, d.u8_at(1)?, d.u8_at(2)?].map(usize::from);
    let count = d.u16_at(7)? as usize;
    ensure!(d.len() == 9 + 8 * count && size.iter().all(|s| *s > 0), "kein Kopf");
    let spots = d[9..].as_chunks::<8>().0.iter().map(|s| Spot { at: [s[0], s[1], s[2]], turn: s[3] & 3, number: u32::from_le_bytes([s[4], s[5], s[6], s[7]]) }).collect();
    Ok(Head { size, spots })
}

impl Body {
    fn fits(&self, size: [usize; 3]) -> bool {
        let full = |c: &[u32; 2]| self.runs.get(c[0] as usize..c[1] as usize).is_some_and(|r| r.iter().map(|r| r.height as usize).sum::<usize>() == size[1]);
        self.starts.len() == size[0] * size[2] + 1 && self.starts.array_windows().all(full)
    }
}

/// All pieces and how far in front of them their headers are
#[derive(Default)]
pub struct Plans {
    files: Vec<usize>,
    before: usize,
}

impl Plans {
    pub fn find(tables: &Tables) -> Self {
        let size = |i: usize| tables.size(i).unwrap_or(0);
        let could_be = |i: &usize| {
            let s = size(*i);
            // The count of objects leads to the start of the first column.
            let count = || tables.start(*i, 4).ok()?.u16_at(0).ok();
            (18..1 << 22).contains(&s) && count().is_some_and(|c| {
                let at = 4 + 10 * c as usize;
                at + 14 <= s && tables.start(*i, at + 8).is_ok_and(|d| d.u32_at(at).is_ok_and(|n| n == 0) && d.u32_at(at + 4).is_ok_and(|n| (1..1 << 12).contains(&n)))
            })
        };
        let bodies: Vec<(usize, Body)> = (0..tables.count()).into_par_iter().filter(could_be).filter_map(|i| Some((i, body(&tables.read(i).ok()?).ok()?))).collect();
        let is_head = |i: &usize| size(*i) >= 9 && (size(*i) - 9).is_multiple_of(8) && size(*i) < 1 << 14;
        let heads: Vec<(usize, [usize; 3])> = (0..tables.count()).into_par_iter().filter(is_head).filter_map(|i| Some((i, head(&tables.read(i).ok()?).ok()?.size))).collect();
        let mut by_columns: HashMap<usize, Vec<(usize, [usize; 3])>> = HashMap::new();
        heads.iter().for_each(|h| by_columns.entry(h.1[0] * h.1[2]).or_default().push(*h));
        let mut votes: HashMap<usize, Vec<usize>> = HashMap::new();
        for (file, b) in &bodies {
            for (h, size) in by_columns.get(&(b.starts.len() - 1)).into_iter().flatten() {
                if *h < *file && b.fits(*size) {
                    votes.entry(file - h).or_default().push(*file);
                }
            }
        }
        votes.into_iter().max_by_key(|v| (v.1.len(), std::cmp::Reverse(v.0))).map_or(Self::default(), |(before, files)| Self { files, before })
    }

    pub fn files(&self) -> &[usize] {
        &self.files
    }

    pub fn size(&self, tables: &Tables, file: usize) -> Option<[usize; 3]> {
        Some(head(&tables.read(file.checked_sub(self.before)?).ok()?).ok()?.size)
    }

    pub fn load(&self, tables: &Tables, file: usize) -> Result<Plan> {
        Plan::of_files(&tables.read(file.checked_sub(self.before).context("Kopf fehlt")?)?, &tables.read(file)?)
    }
}

impl Plan {
    pub fn of_files(of_head: &[u8], of_body: &[u8]) -> Result<Self> {
        let (head, body) = (head(of_head)?, body(of_body)?);
        ensure!(body.fits(head.size), "Kopf und Spalten passen nicht zusammen");
        Ok(Self { size: head.size, spots: head.spots, objects: body.objects, starts: body.starts, runs: body.runs })
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::tables::tests::write;
    use super::*;

    /// Columns are runs of (height, block).
    pub fn files(size: [u8; 3], columns: &[&[(u16, u16)]], objects: &[([u8; 4], u16)], spots: &[([u8; 4], u32)]) -> [Vec<u8>; 2] {
        let mut head = size.to_vec();
        [u16::from(size[0] / 2), u16::from(size[2] / 2), spots.len() as u16].iter().for_each(|n| head.extend(n.to_le_bytes()));
        for (at, n) in spots {
            head.extend(at);
            head.extend(n.to_le_bytes());
        }
        let mut body = (objects.len() as u32).to_le_bytes().to_vec();
        for (at, n) in objects {
            body.extend(at);
            body.extend(n.to_le_bytes());
            body.extend([0; 4]);
        }
        let mut n = 0u32;
        body.extend(n.to_le_bytes());
        for c in columns {
            n += c.len() as u32;
            body.extend(n.to_le_bytes());
        }
        columns.iter().flat_map(|c| c.iter()).for_each(|(h, b)| [*h, *b, 0].iter().for_each(|v| body.extend(v.to_le_bytes())));
        body.resize(body.len().next_multiple_of(4), 0);
        [head, body]
    }

    #[test]
    fn pieces_are_found_with_their_headers() {
        let dir = std::env::temp_dir().join(format!("pkm-pokopia-plans-{}", std::process::id()));
        let [h, b] = files([2, 3, 1], &[&[(1, 5), (2, 0)], &[(3, 6)]], &[([1, 2, 0, 3], 9)], &[([0, 1, 0, 2], 70)]);
        let [h2, b2] = files([1, 4, 1], &[&[(4, 7)]], &[], &[]);
        write(&dir, &[(0, vec![1; 90]), (3, h), (4, h2), (8, b), (9, b2), (10, vec![0; 40])]);
        let t = Tables::open(&dir).unwrap();
        let plans = Plans::find(&t);
        assert_eq!((plans.files(), plans.before, plans.size(&t, 9)), ([8, 9].as_slice(), 5, Some([1, 4, 1])));
        let p = plans.load(&t, 8).unwrap();
        assert_eq!((p.column(0, 0), p.column(1, 0), p.column(2, 0).len(), p.column(0, 1).len()), ([Run { height: 1, block: 5 }, Run { height: 2, block: 0 }].as_slice(), [Run { height: 3, block: 6 }].as_slice(), 0, 0));
        assert_eq!((p.objects[0].at, p.objects[0].turn, p.objects[0].number, p.spots[0].at, p.spots[0].number), ([1, 2, 0], 3, 9, [0, 1, 0], 70));
        assert!(plans.load(&t, 10).is_err());
        drop(t);
        let _ = std::fs::remove_dir_all(dir);
    }
}
