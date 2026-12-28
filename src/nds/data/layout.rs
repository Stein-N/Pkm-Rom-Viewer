//! Zones of the world: their place in a grid of map pieces, and what the
//! ground of each piece is like.

use super::code::Code;
use super::files::{Files, Pair};
use crate::bytes::Bytes;

/// Fields along the edge of a map piece
pub const PIECE: usize = 32;

/// One map of the game
#[derive(Clone, Debug, Default)]
pub struct Zone {
    pub matrix: usize,
    pub scripts: usize,
    /// Scripts that run by themselves
    pub callbacks: usize,
    pub texts: usize,
    /// Songs by day and night, or for the four seasons
    pub music: Vec<u16>,
    pub wild: Option<usize>,
    pub events: usize,
    /// Number of the place name
    pub name: usize,
    /// Set of textures and buildings
    pub area: usize,
    pub weather: u8,
    /// Town, route, cave, building ...
    pub kind: Option<&'static str>,
    pub kanto: Option<bool>,
    /// Zone this one belongs to
    pub parent: Option<usize>,
}

/// Grid of map pieces
#[derive(Clone, Debug, Default)]
pub struct Matrix {
    pub width: usize,
    pub height: usize,
    pub pieces: Vec<Option<usize>>,
    /// Zone of each cell; empty if all belong to the same one
    pub zones: Vec<usize>,
    /// Half fields by which the pieces are raised
    pub heights: Vec<u8>,
}

fn kind(v: u32) -> Option<&'static str> {
    [None, Some("town"), Some("route"), Some("cave"), Some("indoor"), Some("pokemon_center"), Some("underground")].get(v as usize).copied().flatten()
}

/// All zones of a game by their number
pub fn zones(files: &Files, code: &Code, pair: Pair) -> Vec<Zone> {
    if pair.fifth() {
        return files.zones.chunks_exact(48).map(fifth_zone).collect();
    }
    let count = files.map_names.len() / 16;
    let word = |e: &[u8], k: usize| u16::from_le_bytes([e[k], e[k + 1]]) as usize;
    let known = |v: usize, m: &Vec<&[u8]>| v < m.len();
    let johto = pair == Pair::HeartGoldSoulSilver;
    let valid = |e: &[u8]| {
        // Matrix, scripts, scripts that run by themselves, texts and events
        let places = if johto { [4, 6, 8, 10, 16] } else { [2, 4, 6, 8, 16] };
        let lists = [&files.matrices, &files.scripts, &files.scripts, &files.texts[0], &files.events];
        let wild = if johto { e[0] == 255 || known(e[0] as usize, &files.wild) } else { word(e, 14) == 0xFFFF || known(word(e, 14), &files.wild) };
        wild && places.iter().zip(lists).all(|(p, l)| known(word(e, *p), l)) && (900..2200).contains(&word(e, 12))
    };
    let Some((d, n)) = code.table(24, valid).filter(|t| t.1 + 10 >= count && count > 0) else { return Vec::new() };
    d.chunks_exact(24).take(n.min(count)).map(|e| fourth_zone(e, pair)).collect()
}

fn fourth_zone(e: &[u8], pair: Pair) -> Zone {
    let word = |k: usize| u16::from_le_bytes([e[k], e[k + 1]]);
    let index = |k: usize| word(k) as usize;
    if pair == Pair::HeartGoldSoulSilver {
        let flags = u32::from_le_bytes([e[20], e[21], e[22], e[23]]);
        return Zone {
            area: e[1] as usize, matrix: index(4), scripts: index(6), callbacks: index(8), texts: index(10), music: vec![word(12), word(14)],
            events: index(16), name: e[18] as usize, weather: (flags >> 1 & 127) as u8, kind: kind(flags >> 8 & 15), kanto: Some(flags & 1 != 0),
            wild: Some(e[0] as usize).filter(|w| *w != 255), parent: None,
        };
    }
    // Diamond and Pearl use two bytes for the name; later games have another value in the second one.
    let name = if pair == Pair::DiamondPearl { index(18) } else { e[18] as usize };
    let place = word(22);
    Zone {
        area: e[0] as usize, matrix: index(2), scripts: index(4), callbacks: index(6), texts: index(8), music: vec![word(10), word(12)],
        wild: Some(index(14)).filter(|w| *w != 0xFFFF), events: index(16), name, weather: e[20],
        kind: kind(if pair == Pair::DiamondPearl { place as u32 & 15 } else { place as u32 & 127 }), kanto: None, parent: None,
    }
}

fn fifth_zone(e: &[u8]) -> Zone {
    let word = |i: usize| u16::from_le_bytes([e[2 * i], e[2 * i + 1]]);
    let index = |i: usize| word(i) as usize;
    Zone {
        area: index(1), matrix: index(2), scripts: index(3), callbacks: index(4), texts: index(5), music: (6..10).map(word).collect(),
        // The upper bits are flags in the sequels.
        wild: Some(index(10) & 0x1FFF).filter(|w| *w != 0x1FFF), events: index(11), parent: Some(index(12)), name: index(13) & 0xFF,
        weather: e[28], kind: None, kanto: None,
    }
}

impl Matrix {
    pub fn fourth(d: &[u8]) -> Option<Self> {
        let &[w, h, headers, heights, name] = <&[u8; 5]>::try_from(d.get(..5)?).ok()?;
        let (width, height) = (w as usize, h as usize);
        let cells = width * height;
        let mut at = 5 + name as usize;
        let mut words = |used: bool| -> Option<Vec<usize>> {
            let size = if used { 2 * cells } else { 0 };
            let list = d.get(at..at + size)?.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]]) as usize).collect();
            at += size;
            Some(list)
        };
        let zones = words(headers != 0)?;
        let raised = if heights != 0 { d.get(5 + name as usize + 2 * zones.len()..)?.get(..cells)?.to_vec() } else { Vec::new() };
        let from = 5 + name as usize + 2 * zones.len() + raised.len();
        let pieces = d.get(from..from + 2 * cells)?.chunks_exact(2).map(|w| u16::from_le_bytes([w[0], w[1]]) as usize);
        Some(Self { width, height, pieces: pieces.map(|p| (p != 0xFFFF).then_some(p)).collect(), zones, heights: raised })
    }

    pub fn fifth(d: &[u8]) -> Option<Self> {
        let (zoned, width, height) = (d.u32_at(0).ok()? != 0, d.u16_at(4).ok()? as usize, d.u16_at(6).ok()? as usize);
        let cells = width * height;
        let grid = |at: usize| (0..cells).map(|i| d.u32_at(at + 4 * i).ok()).collect::<Option<Vec<_>>>();
        let zones = if zoned { grid(8 + 4 * cells)?.into_iter().map(|z| z as usize).collect() } else { Vec::new() };
        let pieces = grid(8)?.into_iter().map(|p| (p != u32::MAX).then_some(p as usize)).collect();
        Some(Self { width, height, pieces, zones, heights: Vec::new() })
    }

    /// Cells of a zone: column, row and piece
    pub fn cells(&self, zone: usize) -> Vec<(usize, usize, usize)> {
        let all = |own: bool| -> Vec<(usize, usize, usize)> {
            let cell = |(i, p): (usize, &Option<usize>)| {
                let mine = !own || self.zones.get(i).is_some_and(|z| *z == zone);
                mine.then_some(())?;
                Some((i % self.width.max(1), i / self.width.max(1), (*p)?))
            };
            self.pieces.iter().enumerate().filter_map(cell).collect()
        };
        if self.zones.is_empty() { all(false) } else { all(true) }
    }
}

/// What one can do on a field
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tile {
    /// Kind of ground; the numbers differ by generation.
    pub kind: u16,
    pub blocked: bool,
    /// Fifth generation: water, wild Pokémon, grass ...
    pub flags: u16,
}

/// Ground of a map piece
pub struct Ground {
    pub tiles: Vec<Tile>,
    /// Heights of all levels of a field in fields, the highest one first
    pub heights: Vec<Vec<f32>>,
}

/// Rounds what the fixed-point numbers of the game miss.
fn tidy(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

/// Sizes of the sections of a map piece of the fourth generation: ground,
/// buildings, model and heights, and where the first one starts
pub fn fourth_sections(d: &[u8], pair: Pair) -> Option<[usize; 5]> {
    let size = |k: usize| d.u32_at(4 * k).ok().map(|v| v as usize);
    let (ground, buildings, model) = (size(0)?, size(1)?, size(2)?);
    // HeartGold and SoulSilver add a list of sounds.
    let start = if pair == Pair::HeartGoldSoulSilver { 20 + d.u16_at(18).ok()? as usize } else { 16 };
    let at = [start, start + ground, start + ground + buildings, start + ground + buildings + model];
    let end = at[3] + size(3)?;
    (end <= d.len()).then_some([at[0], at[1], at[2], at[3], end])
}

impl Ground {
    pub fn fourth(d: &[u8], pair: Pair) -> Option<Self> {
        let at = fourth_sections(d, pair)?;
        let tiles = d.get(at[0]..at[1])?.chunks_exact(2).take(PIECE * PIECE).map(|t| Tile { kind: t[0] as u16, blocked: t[1] & 0x80 != 0, flags: 0 }).collect();
        Some(Self { tiles, heights: plates(d.get(at[3]..at[4])?).unwrap_or_default() })
    }

    /// `slopes` are the planes the program knows.
    pub fn fifth(d: &[u8], slopes: &Slopes) -> Option<Self> {
        let layers = match d.get(..2)? {
            b"WB" => 1,
            b"GC" => 2,
            _ => return None,
        };
        let mut out: Option<Self> = None;
        for layer in 0..layers {
            let section = d.get(d.u32_at(8 + 4 * layer).ok()? as usize..)?;
            let (w, h) = (section.u16_at(0).ok()? as usize, section.u16_at(2).ok()? as usize);
            if (w, h) != (PIECE, PIECE) {
                return None;
            }
            let list = section.get(4..4 + 8 * w * h)?;
            let corners = section.get(4 + 8 * w * h..)?;
            let field = |(i, t): (usize, &[u8])| {
                let word = |k: usize| u16::from_le_bytes([t[2 * k], t[2 * k + 1]]);
                let tile = Tile { kind: word(2), flags: word(3), blocked: word(3) & 1 != 0 || word(2) == 0xFF };
                let height = slopes.height(word(0), word(1), corners, (i % w) as f32 + 0.5 - 16.0, 16.0 - (i / w) as f32 - 0.5);
                (tile, height)
            };
            let (tiles, heights): (Vec<Tile>, Vec<Option<f32>>) = list.chunks_exact(8).enumerate().map(field).unzip();
            match &mut out {
                None => out = Some(Self { tiles, heights: heights.into_iter().map(|h| h.into_iter().collect()).collect() }),
                // The second layer lies above or below the first one, such as on bridges.
                Some(g) => {
                    for (i, (t, h)) in tiles.iter().zip(heights).enumerate() {
                        let Some(h) = h.filter(|_| !t.blocked) else { continue };
                        if g.tiles[i].blocked {
                            (g.tiles[i], g.heights[i]) = (*t, vec![h]);
                        } else if !g.heights[i].contains(&h) {
                            g.heights[i].push(h);
                            g.heights[i].sort_by(|a, b| b.total_cmp(a));
                        }
                    }
                }
            }
        }
        out
    }
}

/// Heights from flat plates: points, normals, distances, then the plates
/// themselves. All lengths are in units, 16 of which make a field.
fn plates(d: &[u8]) -> Option<Vec<Vec<f32>>> {
    if !d.starts_with(b"BDHC") {
        return None;
    }
    if d.u32_at(4).is_ok_and(|v| v == 32) {
        return triangles(d);
    }
    let count = |k: usize| d.u16_at(4 + 2 * k).ok().map(usize::from);
    let (points, normals, distances, plates) = (count(0)?, count(1)?, count(2)?, count(3)?);
    let fixed = |at: usize| d.i32_at(at).ok().map(|v| v as f32 / 4096.0);
    let starts = [16, 16 + 8 * points, 16 + 8 * points + 12 * normals, 16 + 8 * points + 12 * normals + 4 * distances];
    let mut out = vec![Vec::new(); PIECE * PIECE];
    for i in 0..plates {
        let word = |k: usize| d.u16_at(starts[3] + 8 * i + 2 * k).ok().map(usize::from);
        let point = |n: usize| Some((fixed(starts[0] + 8 * n)?, fixed(starts[0] + 8 * n + 4)?));
        let ((x0, z0), (x1, z1)) = (point(word(0)?)?, point(word(1)?)?);
        let at = starts[1] + 12 * word(2)?;
        let normal = (fixed(at)?, fixed(at + 4)?, fixed(at + 8)?);
        let distance = fixed(starts[2] + 4 * word(3)?)?;
        if normal.1 == 0.0 {
            continue;
        }
        for (k, levels) in out.iter_mut().enumerate() {
            let (x, z) = ((k % PIECE) as f32 * 16.0 - 248.0, (k / PIECE) as f32 * 16.0 - 248.0);
            if x >= x0.min(x1) && x <= x0.max(x1) && z >= z0.min(z1) && z <= z0.max(z1) {
                let h = tidy(-(normal.0 * x + normal.2 * z + distance) / normal.1 / 16.0);
                if !levels.contains(&h) {
                    levels.push(h);
                }
            }
        }
    }
    out.iter_mut().for_each(|l| l.sort_by(|a, b| b.total_cmp(a)));
    Some(out)
}

/// Heights in Diamond and Pearl: points, directions, then triangles of three
/// points, a direction and a distance
fn triangles(d: &[u8]) -> Option<Vec<Vec<f32>>> {
    let count = |k: usize| d.u16_at(10 + 4 * k).ok().map(usize::from);
    let fixed = |at: usize| d.i32_at(at).ok().map(|v| v as f32 / 4096.0);
    let points = 0x44;
    let normals = points + 12 * count(0)?;
    let faces = normals + 12 * count(1)?;
    let mut out = vec![Vec::new(); PIECE * PIECE];
    for i in 0..count(2)? {
        let word = |k: usize| d.u16_at(faces + 12 * i + 2 * k).ok().map(usize::from);
        let point = |n: usize| Some((fixed(points + 12 * n)?, fixed(points + 12 * n + 8)?));
        let corners = [point(word(0)?)?, point(word(1)?)?, point(word(2)?)?];
        let at = normals + 12 * word(3)?;
        let normal = (fixed(at)?, fixed(at + 4)?, fixed(at + 8)?);
        let distance = fixed(faces + 12 * i + 8)?;
        if normal.1 == 0.0 {
            continue;
        }
        for (k, levels) in out.iter_mut().enumerate() {
            let (x, z) = ((k % PIECE) as f32 * 16.0 - 248.0, (k / PIECE) as f32 * 16.0 - 248.0);
            // On the same side of all three edges
            let side = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0) * (z - a.1) - (b.1 - a.1) * (x - a.0);
            let sides = [side(corners[0], corners[1]), side(corners[1], corners[2]), side(corners[2], corners[0])];
            if sides.iter().all(|s| *s >= -0.5) || sides.iter().all(|s| *s <= 0.5) {
                let h = tidy(-(normal.0 * x + normal.2 * z + distance) / normal.1 / 16.0);
                if !levels.contains(&h) {
                    levels.push(h);
                }
            }
        }
    }
    out.iter_mut().for_each(|l| l.sort_by(|a, b| b.total_cmp(a)));
    Some(out)
}

/// Planes of the fifth generation: directions and distances, which fields
/// refer to by number
#[derive(Default)]
pub struct Slopes {
    normals: Vec<[f32; 3]>,
    distances: Vec<f32>,
}

impl Slopes {
    pub fn read(code: &Code) -> Self {
        let part = |e: &[u8], k: usize| i16::from_le_bytes([e[k], e[k + 1]]) as f32 / 4096.0;
        // Vectors of length one, first the one that points up; distances follow.
        let valid = |e: &[u8]| ((part(e, 0).powi(2) + part(e, 2).powi(2) + part(e, 4).powi(2)).sqrt() - 1.0).abs() < 0.002;
        let Some((d, n)) = code.table(6, valid).filter(|t| t.1 > 200) else { return Self::default() };
        let normals = d.chunks_exact(6).take(n).map(|e| [part(e, 0), part(e, 2), part(e, 4)]).collect();
        // The distances start at the next multiple of four, counted from the end of the part.
        let from = 6 * n + (d.len() - 6 * n) % 4;
        let distances = (0..1400).map_while(|i| d.i32_at(from + 4 * i).ok()).map(|v| v as f32 / 65536.0).collect();
        Self { normals, distances }
    }

    fn plane(&self, normal: usize, distance: usize, x: f32, z: f32) -> Option<f32> {
        let (n, d) = (self.normals.get(normal)?, self.distances.get(distance)?);
        (n[1].abs() > 0.01).then(|| tidy(-(d + n[0] * x + n[2] * z) / n[1]))
    }

    /// Height of a point relative to the middle of the piece, north is positive.
    fn height(&self, slope: u16, distance: u16, corners: &[u8], x: f32, z: f32) -> Option<f32> {
        if slope & 2 == 0 {
            return self.plane((slope >> 2) as usize, distance as usize, x, z);
        }
        // Two halves with a plane each; the middle of the field belongs to both.
        let e = corners.get(8 * distance as usize..8 * distance as usize + 8)?;
        let word = |k: usize| u16::from_le_bytes([e[2 * k], e[2 * k + 1]]);
        self.plane((word(0) >> 2) as usize, word(2) as usize, x, z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matrix_knows_the_cells_of_its_zones() {
        let d = [2u8, 1, 1, 1, 1, b'm', 7, 0, 9, 0, 3, 4, 5, 0, 0xFF, 0xFF];
        let m = Matrix::fourth(&d).unwrap();
        assert_eq!((m.width, m.zones.clone(), m.heights.clone(), m.pieces.clone()), (2, vec![7, 9], vec![3, 4], vec![Some(5), None]));
        assert_eq!((m.cells(7), m.cells(9)), (vec![(0, 0, 5)], vec![]));
        assert!(Matrix::fourth(&d[..12]).is_none());
        let words = [0u32, 1 | 2 << 16, 8, u32::MAX];
        let m = Matrix::fifth(&words.map(u32::to_le_bytes).concat()).unwrap();
        assert_eq!(m.cells(3), [(0, 0, 8)]);
    }

    #[test]
    fn plates_have_heights() {
        // A flat plate two fields high over the left half
        let fixed = |v: f32| ((v * 4096.0) as i32).to_le_bytes();
        let mut d = b"BDHC".to_vec();
        [2u16, 1, 1, 1, 0, 0].iter().for_each(|v| d.extend(v.to_le_bytes()));
        [-256.0, -256.0, 0.0, 256.0, 0.0, 1.0, 0.0, -32.0].iter().for_each(|v| d.extend(fixed(*v)));
        [0u16, 1, 0, 0].iter().for_each(|v| d.extend(v.to_le_bytes()));
        let h = plates(&d).unwrap();
        assert_eq!((h[0].clone(), h[15].clone(), h[16].clone()), (vec![2.0], vec![2.0], vec![]));
        assert!(plates(&d[1..]).is_none());
    }

    #[test]
    fn triangles_have_heights() {
        // One triangle over the corner in the north west, one field high
        let mut d = b"BDHC".to_vec();
        d.extend(32u32.to_le_bytes());
        [12u16, 3, 12, 1, 12, 1].iter().for_each(|v| d.extend(v.to_le_bytes()));
        d.resize(0x44, 0);
        let fixed = |v: f32| ((v * 4096.0) as i32).to_le_bytes();
        [-256.0, 16.0, -256.0, 256.0, 16.0, -256.0, -256.0, 16.0, 256.0, 0.0, 1.0, 0.0].iter().for_each(|v| d.extend(fixed(*v)));
        [0u16, 1, 2, 0].iter().for_each(|v| d.extend(v.to_le_bytes()));
        d.extend(fixed(-16.0));
        let h = plates(&d).unwrap();
        assert_eq!((h[0].clone(), h[PIECE * PIECE - 1].clone()), (vec![1.0], vec![]));
    }

    #[test]
    fn slopes_rise_to_the_east() {
        let half = 0.5f32.sqrt();
        let s = Slopes { normals: vec![[0.0, 1.0, 0.0], [-half, half, 0.0]], distances: vec![0.0, -3.0] };
        assert_eq!([s.height(0, 1, &[], 5.0, 5.0), s.height(4, 0, &[], 2.5, 9.0)], [Some(3.0), Some(2.5)]);
        // A corner with its planes in a list of its own
        assert_eq!(s.height(2, 0, &[5, 0, 0, 0, 0, 0, 0, 0], 1.5, 0.0), Some(1.5));
        assert_eq!(s.height(400, 0, &[], 0.0, 0.0), None);
    }
}
