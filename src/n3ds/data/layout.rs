//! Maps of the sixth generation: zones in a grid of map pieces with a square
//! of fields each.

use super::files::Members;
use crate::bytes::Bytes;
use crate::gamedata::field;
use crate::n3ds::rom::package;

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
    /// Where one arrives by flying, in world units
    pub spot: [f32; 3],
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
        let signed = |i: usize| head.i16_at(2 * i).map(f32::from).ok();
        Some(Self {
            area: word(1)?,
            grid: word(2)?,
            texts: word(3)?,
            song: word(4)?,
            parent: word(13)?,
            name: word(14)? & 0x1FF,
            settings: head.u16_at(30).ok()?,
            spot: [signed(22)?, signed(23)?, signed(24)?],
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
    triangles: Vec<[[f32; 3]; 3]>,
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
        let triangles = list.iter().map(|t| [corner(&t[..16]), corner(&t[16..32]), corner(&t[32..])]).filter(|t| t.iter().flatten().all(|v| v.is_finite())).collect();
        Some(Self { tiles, triangles })
    }

    /// Heights in the middle of a field from top to bottom. Positions are
    /// counted from the middle of the piece.
    pub fn heights(&self, x: usize, y: usize) -> Vec<f32> {
        let middle = |n: usize| (n as f32 + 0.5 - SIDE as f32 / 2.0) * UNIT;
        let (px, pz) = (middle(x), middle(y));
        let mut out: Vec<f32> = self.triangles.iter().filter_map(|t| height(t, px, pz)).map(|h| h / UNIT).collect();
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
