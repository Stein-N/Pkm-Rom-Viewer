//! Maps of the sixth generation: zones in a grid of map pieces with a square
//! of fields each.

use super::files::Members;
use crate::bytes::Bytes;
use crate::gamedata::field;
use crate::n3ds::rom::package;
use std::collections::HashMap;

/// Fields along the side of a map piece
pub const SIDE: usize = 40;
/// Fields along the side of the blocks that belong to a zone
pub const BLOCK: usize = 10;
/// World units of a field
pub const UNIT: f32 = 18.0;
const EMPTY: u16 = u16::MAX;

/// A map: its head, what is on it, its two scripts and its wild Pokémon
#[derive(Default)]
pub struct Zone {
    pub area: usize,
    pub grid: usize,
    /// File with its texts
    pub texts: usize,
    /// Number in the list of songs
    pub song: usize,
    /// Town or place it belongs to
    pub parent: usize,
    /// Number of its name
    pub name: usize,

    /// Several settings, the lowest five bits are the weather
    pub settings: u16,
    pub objects: Vec<u8>,
    pub script: Vec<u8>,
    pub wild: Vec<u8>,
}

impl Zone {
    pub fn parse(d: &[u8]) -> Option<Self> {
        let (_, parts) = package(d).filter(|p| p.0 == "ZO")?;
        let head = parts.first()?;
        let word = |i: usize| head.u16_at(2 * i).map(usize::from).ok();

        Some(Self {
            area: word(1)?,
            grid: word(2)?,
            texts: word(3)?,
            song: word(4)?,
            parent: word(13)?,
            name: word(14)? & 0x1FF,
            settings: head.u16_at(30).ok()?,

            objects: parts.get(1)?.to_vec(),
            script: parts.get(2)?.to_vec(),
            wild: parts.get(3).map(|p| p.to_vec()).unwrap_or_default(),
        })
    }

    pub fn all(files: &Members) -> Vec<Self> {
        // The last file is a table, not a zone.
        files.iter().map_while(|d| Self::parse(d)).collect()
    }

    /// Length of the lists of objects; the first script follows them.
    fn objects_end(&self) -> usize {
        4 + self.objects.u32_at(0).unwrap_or(0) as usize
    }

    /// The script that sets the map up, which lies behind the objects
    pub fn start(&self) -> &[u8] {
        self.objects.get(self.objects_end()..).unwrap_or(&[])
    }

    /// Signs, people, ways to other maps and two kinds of triggers
    pub fn lists(&self) -> [Vec<&[u8]>; 5] {
        let mut at = 12;
        std::array::from_fn(|k| {
            let (count, size) = (self.objects.get(4 + k).copied().unwrap_or(0) as usize, [0x14, 0x30, 0x18, 0x18, 0x18][k]);
            let from = at;
            at += count * size;
            (0..count).filter_map(|i| self.objects.get(from + i * size..from + (i + 1) * size)).collect()
        })
    }
}

/// Pieces of a map and the zones that share them
#[derive(Default)]
pub struct Grid {
    /// In pieces
    pub width: usize,
    pub height: usize,
    pub pieces: Vec<Option<usize>>,
    /// Zone of each block, if there are several
    zones: Vec<u16>,
}

/// Part of a grid that belongs to a zone, in blocks
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Grid {
    pub fn parse(d: &[u8]) -> Option<Self> {
        let (_, parts) = package(d)?;
        let d = *parts.first()?;
        let (width, height) = (d.u16_at(4).ok()? as usize, d.u16_at(6).ok()? as usize);
        let count = width * height;
        let words: Vec<u16> = d.get(8..)?.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        let pieces = words.get(..count)?.iter().map(|p| Some(*p as usize).filter(|_| *p != EMPTY)).collect();
        Some(Self { width, height, pieces, zones: words.get(count..17 * count).map(<[u16]>::to_vec).unwrap_or_default() })
    }

    /// Zone of a block
    fn zone(&self, x: usize, y: usize) -> Option<usize> {
        let per = SIDE / BLOCK;
        self.zones.get(y * self.width * per + x).filter(|z| **z != EMPTY).map(|z| *z as usize)
    }

    /// Whether the blocks say which zone they belong to
    pub fn is_shared(&self) -> bool {
        self.zones.iter().any(|z| *z != EMPTY)
    }

    pub fn frame(&self, zone: usize) -> Frame {
        let per = SIDE / BLOCK;
        let blocks = || (0..self.height * per).flat_map(|y| (0..self.width * per).map(move |x| (x, y)));
        let has_piece = |(x, y): &(usize, usize)| self.pieces.get(y / per * self.width + x / per).is_some_and(Option::is_some);
        let own: Vec<(usize, usize)> = blocks().filter(|b| self.zone(b.0, b.1) == Some(zone)).collect();
        // A grid of one map only, or a variant of a map that has no blocks of its own
        let own = if own.is_empty() { blocks().filter(has_piece).collect() } else { own };
        let (Some(x), Some(y)) = (own.iter().map(|b| b.0).min(), own.iter().map(|b| b.1).min()) else { return Frame::default() };
        let (right, bottom) = own.iter().fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
        Frame { x, y, width: right + 1 - x, height: bottom + 1 - y }
    }

    /// Whether a block belongs to a zone. Those without any belong to all.
    pub fn is_of(&self, zone: usize, x: usize, y: usize) -> bool {
        self.zone(x, y).is_none_or(|z| z == zone || self.zones.iter().all(|o| *o as usize != zone))
    }

    pub fn neighbor(&self, x: i64, y: i64) -> Option<usize> {
        let per = (SIDE / BLOCK) as i64;
        let inside = x >= 0 && y >= 0 && x < self.width as i64 * per && y < self.height as i64 * per;
        inside.then(|| self.zone(x as usize, y as usize)).flatten()
    }
}

/// Kind and flags of a field
#[derive(Clone, Copy)]
pub struct Tile(pub u32);

impl Tile {
    /// Its sign and the sides one cannot cross
    pub fn sign(self) -> (char, &'static [&'static str]) {
        let (kind, flags) = (self.0 >> 24, self.0 & 0xFF);
        let sides: &[&str] = match kind {
            0x51 => &["right"],
            0x52 => &["left"],
            0x53 => &["up"],
            0x54 => &["down"],
            _ => &[],
        };
        let sign = match kind {
            0x72 => field::LEDGE_RIGHT,
            0x73 => field::LEDGE_LEFT,
            0x74 => field::LEDGE_UP,
            0x75 => field::LEDGE_DOWN,
            0x40 => field::WATERFALL,
            0xD4 | 0xD5 => field::COUNTER,
            _ if flags & 2 != 0 => field::WATER,
            _ if flags & 1 != 0 => field::BLOCKED,
            0x91 => field::ICE,
            0x27 => field::DARK_GRASS,
            // Yellow, purple and red flowers of X and Y, and the swamps of two routes
            0x21..=0x23 if flags & 4 != 0 => field::GRASS,
            0x28 | 0x29 if flags & 4 != 0 => field::MARSH,
            // Wild Pokémon in grass, as opposed to those in caves
            0x1F | 0x20 if flags & 4 != 0 => field::GRASS,
            _ => field::FREE,
        };
        (sign, sides)
    }
}

/// Fields of a map piece, and heights of the ground in fields
pub struct Ground {
    pub tiles: Vec<Tile>,
    /// Triangles by the rows of fields that they reach
    rows: Vec<Vec<[[f32; 3]; 3]>>,
}

/// Position of the middle of a field, counted from the middle of its piece
fn middle(n: usize) -> f32 {
    (n as f32 + 0.5 - SIDE as f32 / 2.0) * UNIT
}

impl Ground {
    pub fn parse(d: &[u8]) -> Option<Self> {
        let (_, parts) = package(d)?;
        let tiles = parts.first()?.get(4..4 + 4 * SIDE * SIDE)?.as_chunks::<4>().0.iter().map(|b| Tile(u32::from_le_bytes(*b))).collect();
        // Boxes to find triangles faster take up a fixed amount of room.
        const BOXES: usize = 0x5F0;
        let coll = parts.iter().find(|p| p.starts_with(b"coll")).copied().unwrap_or(&[]);
        let end = coll.u32_at(4).unwrap_or(0) as usize + 16;
        let corner = |c: &[u8]| -> [f32; 3] { std::array::from_fn(|k| c.f32_at(4 * k).unwrap_or(0.0)) };
        let list = coll.get(BOXES..end).unwrap_or(&[]).as_chunks::<48>().0;
        let mut rows = vec![Vec::new(); SIDE];
        for t in list.iter().map(|t| [corner(&t[..16]), corner(&t[16..32]), corner(&t[32..])]).filter(|t| t.iter().flatten().all(|v| v.is_finite())) {
            let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |a, c| (a.0.min(c[2]), a.1.max(c[2])));
            // Edges count a little beyond their ends.
            rows.iter_mut().enumerate().filter(|(y, _)| (lo - 1.0..=hi + 1.0).contains(&middle(*y))).for_each(|(_, r)| r.push(t));
        }
        Some(Self { tiles, rows })
    }

    /// Heights in the middle of a field from top to bottom. Positions are
    /// counted from the middle of the piece.
    pub fn heights(&self, x: usize, y: usize) -> Vec<f32> {
        let (px, pz) = (middle(x), middle(y));
        let mut out: Vec<f32> = self.rows.get(y).into_iter().flatten().filter_map(|t| height(t, px, pz)).map(|h| h / UNIT).collect();
        out.sort_by(|a, b| b.total_cmp(a));
        out.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        out
    }
}

/// Height of a triangle at a place, if it is above or below it
fn height([a, b, c]: &[[f32; 3]; 3], x: f32, z: f32) -> Option<f32> {
    let area = (b[0] - a[0]) * (c[2] - a[2]) - (b[2] - a[2]) * (c[0] - a[0]);
    if area.abs() < 1e-3 {
        return None;
    }
    let part = |p: &[f32; 3], q: &[f32; 3]| ((q[0] - p[0]) * (z - p[2]) - (q[2] - p[2]) * (x - p[0])) / area;
    let share = [part(b, c), part(c, a), part(a, b)];
    share.iter().all(|s| *s >= -1e-4).then(|| share[0] * a[1] + share[1] * b[1] + share[2] * c[1])
}

/// Curves that people walk along in Lumiose City and a few other places of X and
/// Y. Positions there are fields along a line and to its side.
#[derive(Default)]
pub struct Rails {
    points: HashMap<u32, Point>,
    lines: HashMap<u32, Line>,
}

/// End of lines, in world units from the corner of the grid
#[derive(Clone, Copy)]
struct Point {
    at: [f32; 3],
    /// Direction in which lines pass it, as long as the curve is fast there
    speed: [f32; 3],
}

struct Line {
    ends: [u32; 2],
    /// Where it leads on the screen: left, right, up or down
    toward: u32,
    /// How far along the curve each unit of length is, from 0 to 1
    lengths: Vec<f32>,
    /// Fields from side to side, and whether one can walk on them, row by row
    width: usize,
    free: Vec<bool>,
}

/// Where something is on a line, as it is stored
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnRail {
    pub line: u32,
    pub x: i16,
    pub y: i16,
}

impl OnRail {
    /// Reads the position at `at` if the word at `flag` says that there is a line.
    /// People have a single byte for the second number.
    pub fn parse(e: &[u8], flag: usize, at: usize, short: bool) -> Option<Self> {
        let y = if short { *e.get(at + 6)? as i8 as i16 } else { e.i16_at(at + 6).ok()? };
        e.u16_at(flag).is_ok_and(|v| v == 1).then_some(Self { line: e.u32_at(at).ok()?, x: e.i16_at(at + 4).ok()?, y })
    }
}

/// A place on a line in world units
pub struct Spot {
    pub at: [f32; 3],
    /// What is right and down on the screen there, seen from above
    pub right: [f32; 2],
    pub down: [f32; 2],
}

impl Rails {
    /// Whether the ways of a whole grid are lines, not only a few of them
    pub fn covers(&self, g: &Grid) -> bool {
        let fields = self.fields(g).iter().flatten().count();
        fields * 20 > g.pieces.iter().flatten().count() * SIDE * SIDE
    }

    /// Fields of a grid that lines lie on, and whether one can walk there
    pub fn fields(&self, g: &Grid) -> Vec<Option<bool>> {
        let (width, height) = (g.width * SIDE, g.height * SIDE);
        let mut out = vec![None; width * height];
        for l in self.lines.values() {
            for (i, free) in l.free.iter().enumerate() {
                let (along, beside) = ((i / l.width.max(1)) as f32, (i % l.width.max(1)) as f32 - (l.width / 2) as f32);
                // Fields of a curve are bent, so look at several points of each.
                for k in 0..9 {
                    let [a, b] = [k / 3, k % 3].map(|n| (n as f32 + 0.5) / 3.0);
                    let Some(s) = self.at(l, along + a, beside + b - 0.5) else { continue };
                    let (x, y) = ((s.at[0] / UNIT).floor(), (s.at[2] / UNIT).floor());
                    if x < 0.0 || y < 0.0 || x as usize >= width || y as usize >= height {
                        continue;
                    }
                    // Lines overlap where they meet. A way that goes on there is free.
                    let field = &mut out[y as usize * width + x as usize];
                    *field = Some(*free || *field == Some(true));
                }
            }
        }
        // Lines are wider than their streets. What is blocked counts only beside a free field.
        let near = |i: usize| {
            let (x, y) = (i % width, i / width);
            (y.saturating_sub(2)..(y + 3).min(height)).any(|b| (x.saturating_sub(2)..(x + 3).min(width)).any(|a| out[b * width + a] == Some(true)))
        };
        (0..out.len()).map(|i| out[i].filter(|free| *free || near(i))).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
    /// Adds the lines of a map piece whose middle lies at `x` and `z`.
    pub fn add(&mut self, piece: &[u8], x: f32, z: f32) {
        _ = self.read(piece, x, z);
    }

    fn read(&mut self, piece: &[u8], x: f32, z: f32) -> Option<()> {
        let parts = package(piece)?.1;
        let d = *parts.get(4)?;
        // The first number is the size of a field.
        if d.f32_at(4).ok()? != UNIT {
            return None;
        }
        let (lines, points) = (d.u16_at(8).ok()? as usize, d.u16_at(10).ok()? as usize);
        let entry = |list: usize, i: usize| Some(d.u32_at(d.u32_at(list).ok()? as usize + 4 * i).ok()? as usize);
        for o in (0..points).filter_map(|i| entry(0x18, i)) {
            let v = |at: usize| d.f32_at(o + at).ok();
            let at = [v(16)? + x, v(20)?, v(24)? + z];
            self.points.insert(d.u32_at(o).ok()?, Point { at, speed: [v(40)?, v(44)?, v(48)?] });
        }
        for o in (0..lines).filter_map(|i| entry(0x14, i)) {
            let count = d.u16_at(o + 0x3C).ok()? as usize * UNIT as usize;
            let from = d.u32_at(o + 0x48).ok()? as usize;
            let lengths = (0..count).map(|i| d.f32_at(from + 4 * i).ok()).collect::<Option<_>>()?;
            let word = |at: usize| d.u32_at(o + at).ok();
            let width = d.u16_at(o + 0x3E).ok()? as usize;
            let rows = d.get(word(0x54)? as usize..).unwrap_or(&[]).as_chunks::<4>().0;
            let free = rows.iter().take(width * (count / UNIT as usize + 1)).map(|f| f[0] & 1 == 0).collect();
            self.lines.insert(word(0)?, Line { ends: [word(8)?, word(12)?], toward: word(16)?, lengths, width, free });
        }
        Some(())
    }

    /// The middle of a field on a line, or a point, by the two numbers of a position
    pub fn spot(&self, OnRail { line: id, x, y }: OnRail) -> Option<Spot> {
        let Some(l) = self.lines.get(&id) else {
            return self.points.get(&id).map(|p| Spot { at: p.at, right: [1.0, 0.0], down: [0.0, 1.0] });
        };
        let (along, beside) = match l.toward {
            0 => (-x, -y),
            1 => (x, y),
            2 => (-y, x),
            _ => (y, -x),
        };
        self.at(l, along as f32 + 0.5, beside as f32)
    }

    /// The place on a line by fields from its start and from its middle
    fn at(&self, l: &Line, along: f32, beside: f32) -> Option<Spot> {
        let [a, b] = [self.points.get(&l.ends[0])?, self.points.get(&l.ends[1])?];
        let unit = (along * UNIT).max(0.0) as usize;
        let t = l.lengths.get(unit).or(l.lengths.last()).copied()?;
        let mix = |p: [f32; 4]| -> [f32; 3] { std::array::from_fn(|k| p[0] * a.at[k] + p[1] * a.speed[k] + p[2] * b.at[k] + p[3] * b.speed[k]) };
        let (t2, t3) = (t * t, t * t * t);
        let at = mix([2.0 * t3 - 3.0 * t2 + 1.0, t3 - 2.0 * t2 + t, 3.0 * t2 - 2.0 * t3, t3 - t2]);
        let ahead = mix([6.0 * t2 - 6.0 * t, 3.0 * t2 - 4.0 * t + 1.0, 6.0 * t - 6.0 * t2, 3.0 * t2 - 2.0 * t]);
        let length = ahead[0].hypot(ahead[2]).max(1e-6);
        let ahead = [ahead[0] / length, ahead[2] / length];
        let side = [-ahead[1], ahead[0]];
        let far = beside * UNIT;
        let minus = |v: [f32; 2]| [-v[0], -v[1]];
        let (right, down) = match l.toward {
            0 => (minus(ahead), minus(side)),
            1 => (ahead, side),
            2 => (side, minus(ahead)),
            _ => (minus(side), ahead),
        };
        Some(Spot { at: [at[0] + side[0] * far, at[1], at[2] + side[1] * far], right, down })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(name: &str, parts: &[Vec<u8>]) -> Vec<u8> {
        let mut d = name.as_bytes().to_vec();
        d.extend((parts.len() as u16).to_le_bytes());
        let mut at = 8 + 4 * parts.len() as u32;
        for n in parts.iter().map(Vec::len).chain([0]) {
            d.extend(at.to_le_bytes());
            at += n as u32;
        }
        d.extend(parts.concat());
        d
    }

    fn words(l: &[u16]) -> Vec<u8> {
        l.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn curves_have_places_beside_them() {
        // One line of 10 fields to the east between two points, and an entry of a sign on it
        let mut d = vec![0u8; 0x140 + 4 * 180];
        let mut put = |at: usize, v: [u8; 4]| d[at..at + 4].copy_from_slice(&v);
        let word = |v: u32| v.to_le_bytes();
        put(4, UNIT.to_le_bytes());
        put(8, [1, 0, 2, 0]);
        for (at, v) in [(0x14, 0x28), (0x18, 0x2C), (0x28, 0xB0), (0x2C, 0x34), (0x30, 0x70)] {
            put(at, word(v));
        }
        for (at, id, x) in [(0x34, 7, -90.0f32), (0x70, 8, 90.0)] {
            put(at, word(id));
            put(at + 16, x.to_le_bytes());
            put(at + 40, 180f32.to_le_bytes());
        }
        for (at, v) in [(0, 9), (8, 7), (12, 8), (16, 1), (0x3C, 10 | 3 << 16), (0x48, 0x140), (0x54, 0x140 + 4 * 180)] {
            put(0xB0 + at, word(v));
        }
        (0..180).for_each(|i| put(0x140 + 4 * i, (i as f32 / 180.0).to_le_bytes()));
        // Three fields from side to side, one cannot walk on the first ones.
        (0..33).for_each(|i| d.extend([u8::from(i % 3 == 0), 0, 0, 0]));
        let mut r = Rails::default();
        r.add(&pack("GR", &[vec![0; 4], vec![0; 4], vec![0; 4], vec![0; 4], d]), 360.0, 360.0);
        let sign = [&[0u8; 6][..], &[1, 0, 9, 0, 0, 0, 3, 0, 0xFE, 0xFF]].concat();
        let on = OnRail::parse(&sign, 6, 8, false).unwrap();
        assert_eq!(on, OnRail { line: 9, x: 3, y: -2 });
        let s = r.spot(on).unwrap();
        // The fourth field, two fields to the left of who walks east
        let near = |a: f32, b: f32| (a - b).abs() < 0.5;
        assert!(near(s.at[0], 360.0 - 90.0 + 3.5 * UNIT) && near(s.at[2], 360.0 - 2.0 * UNIT), "{:?}", s.at);
        assert!(near(s.right[0], 1.0) && near(s.down[1], 1.0));
        assert!(near(r.spot(OnRail { line: 8, x: 0, y: 0 }).unwrap().at[0], 450.0) && r.spot(OnRail { line: 3, x: 0, y: 0 }).is_none());
        assert!(OnRail::parse(&[0; 16], 6, 8, false).is_none());
        let g = Grid { width: 1, height: 1, pieces: vec![Some(0)], zones: Vec::new() };
        let fields = r.fields(&g);
        let at = |x: usize, y: usize| fields[y * SIDE + x];
        assert_eq!((at(20, 18), at(20, 20), at(20, 25), at(5, 20)), (Some(false), Some(true), None, None));
    }

    #[test]
    fn zones_share_a_grid() {
        // Two pieces next to each other: the left one and half of the right one are zone 3.
        let zone = |i: usize| if i % 8 < 6 { 3 } else { 4 };
        let head = words(&[&[1, 0, 2, 1, 7, 8][..], &(0..32).map(zone).collect::<Vec<u16>>(), &[0, 0]].concat());
        let g = Grid::parse(&pack("MM", &[head, vec![0; 4]])).unwrap();
        assert_eq!((g.frame(3), g.frame(4)), (Frame { x: 0, y: 0, width: 6, height: 4 }, Frame { x: 6, y: 0, width: 2, height: 4 }));
        assert_eq!((g.is_of(3, 5, 0), g.is_of(3, 6, 0), g.is_of(9, 6, 0), g.neighbor(6, 1), g.neighbor(-1, 0)), (true, false, true, Some(4), None));
        // Without a list of zones the whole grid belongs to one.
        let g = Grid::parse(&pack("MM", &[words(&[0, 0, 2, 1, 7, 0xFFFF]), vec![0; 4]])).unwrap();
        assert_eq!((g.frame(9), g.is_shared()), (Frame { x: 0, y: 0, width: 4, height: 4 }, false));
    }

    #[test]
    fn ground_has_signs_and_heights() {
        let signs: String = [0x20, 0x0100_0021, 0x3D1A_0006, 0x2000_4004, 0x2400_0024, 0x7502_0021, 0xD40E_0001].map(|v| Tile(v).sign().0).iter().collect();
        assert_eq!(signs, ".#wg.vc");
        assert_eq!(Tile(0x5100_0020).sign().1, ["right"]);
        let mut tiles = words(&[40, 40]);
        tiles.extend(vec![0; 4 * SIDE * SIDE]);
        let mut coll = b"coll".to_vec();
        coll.extend((0x5F0u32 - 16 + 96).to_le_bytes());
        coll.resize(0x5F0, 0);
        // A slope over the whole piece and a bridge over a corner of it
        for t in [[[-360.0, 0.0, -360.0], [1080.0, 0.0, -360.0], [-360.0, 720.0, 1080.0]], [[-360.0, 90.0, -360.0], [-300.0, 90.0, -360.0], [-360.0, 90.0, -300.0f32]]] {
            for c in t {
                c.iter().chain(&[1.0]).for_each(|v| coll.extend(v.to_le_bytes()));
            }
        }
        let g = Ground::parse(&pack("GR", &[tiles, vec![1; 4], coll])).unwrap();
        assert_eq!((g.heights(0, 0), g.heights(39, 0).len()), (vec![5.0, 0.25], 1));
    }
}
