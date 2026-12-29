//! Maps of the seventh generation. A world is a grid of large cells, made of one
//! or more areas that are loaded at once, each with one or more zones. Everything
//! is measured in centimeters from the corner of the world.

use super::files::{Members, members};
use super::super::rom::{Garc, Rom, package};
use crate::bytes::Bytes;
use crate::cast::readable;
use crate::text;
use glam::{Vec2, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

/// Files of an area
pub const PER_AREA: usize = 11;
/// What the files of an area hold, by their place
pub const THINGS: usize = 0;
pub const GROUND: usize = 1;
pub const CELLS: usize = 2;
pub const OBJECTS: usize = 4;
pub const SCRIPTS: usize = 7;
pub const SETUPS: usize = 8;
pub const WILD: usize = 9;
const NONE: u16 = u16::MAX;
const ZONE: usize = 0x54;

/// A place with a name
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zone {
    pub world: usize,
    pub area: usize,
    /// Its place among the zones of the area
    pub part: usize,
    /// Numbers of the songs at day and at night
    pub songs: [u32; 2],
    /// File with its texts
    pub texts: usize,
    /// Where one arrives by flying
    pub spot: Vec3,
    /// Line with its name; the next line may have a part of it
    pub name: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    /// Cells from west to east and from north to south
    pub size: [usize; 2],
    /// Length of the side of a cell
    pub cell: f32,
    pub areas: Vec<usize>,
    /// Zones with their area and the triangles that cover them, seen from above
    pub zones: Vec<(usize, usize, Vec<[Vec2; 3]>)>,
}

/// Archives with the maps
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Archives {
    pub zones: usize,
    pub worlds: usize,
    pub areas: usize,
    pub cells: usize,
}

pub struct Islands {
    pub at: Archives,
    pub zones: Vec<Zone>,
    pub worlds: Vec<World>,
    /// Names of places in German
    pub places: Vec<String>,
    /// Names of the maps as in their records
    pub names: Vec<String>,
    /// Maps without anything in them, which the game keeps for tests
    pub empty: Vec<bool>,
}

impl Archives {
    /// The archives are told by what is in them.
    pub fn find(rom: &Rom) -> Option<Self> {
        let all: Vec<(usize, Garc)> = (0..rom.files.len()).filter_map(|i| Some((i, Garc::parse(rom.data(i)).ok()?))).collect();
        let named = |d: &[u8], n: &str| package(d).is_some_and(|p| p.0 == n);
        let find = |fits: &dyn Fn(&Garc) -> bool| all.iter().find(|a| fits(&a.1)).map(|a| a.0);
        // Rows of all zones, then the number of the world for each
        let zones = find(&|g| {
            let sizes = || [0, 1].map(|i| g.get(i).len());
            g.members.len() == 2 && g.members[0].1 < 0x8000 && sizes()[1] > 400 && sizes()[0] == sizes()[1] / 2 * ZONE
        })?;
        let worlds = find(&|g| g.members.len() > 100 && named(&g.get(0), "WD") && named(&g.get(1), "WD"))?;
        let areas = find(&|g| g.members.len() > 500 && g.members.len().is_multiple_of(PER_AREA) && named(&g.get(0), "ED"))?;
        // Many cells are empty. The others have a model without any pictures.
        let cells = find(&|g| {
            let used = || (0..g.members.len()).filter(|i| g.members[*i].1 > 0);
            g.members.len() > 500 && g.members[0].1 == 0 && used().next().is_some_and(|i| named(&g.get(i), "BG"))
        })?;
        Some(Self { zones, worlds, areas, cells })
    }
}

impl World {
    pub fn parse(d: &[u8]) -> Option<Self> {
        let (_, parts) = package(d)?;
        let head = *parts.first()?;
        let word = |at: usize| head.u32_at(at).ok().map(|v| v as usize);
        let (sizes, areas, zones, end) = (word(0)?, word(4)?, word(8)?, word(12)?);
        let half = |p: usize| head.u16_at(p).ok().map(usize::from);
        // The upper half of a number is something else.
        let areas = (areas..zones).step_by(4).filter_map(half).collect();
        let zones: Vec<(usize, usize)> = (zones..end.min(head.len())).step_by(4).filter_map(|p| Some((half(p)?, half(p + 2)?))).collect();
        let shapes = parts.get(1).map(|d| shapes(d)).unwrap_or_default();
        let zones = zones.into_iter().enumerate().map(|(i, (z, a))| (z, a, shapes.get(i).cloned().unwrap_or_default())).collect();
        Some(Self { size: [half(sizes)?, half(sizes + 2)?], cell: head.u32_at(sizes + 4).ok()? as f32, areas, zones })
    }

    /// The areas by how far they are from a place, the one that it belongs to first
    pub fn areas_near(&self, p: Vec2) -> Vec<(f32, usize)> {
        let away = |t: &[Vec2; 3]| {
            let side = |a: Vec2, b: Vec2| (b - a).perp_dot(p - a);
            let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
            // One without any area has nothing inside.
            if s.iter().any(|v| *v != 0.0) && (s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0)) {
                return 0.0;
            }
            let edge = |a: Vec2, b: Vec2| {
                let along = (p - a).dot(b - a) / (b - a).length_squared().max(1e-6);
                (a + (b - a) * along.clamp(0.0, 1.0)).distance(p)
            };
            edge(t[0], t[1]).min(edge(t[1], t[2])).min(edge(t[2], t[0]))
        };
        let mut list: Vec<(f32, usize)> = self.zones.iter().filter_map(|z| Some((z.2.iter().map(away).min_by(f32::total_cmp)?, z.1))).collect();
        list.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut seen = std::collections::HashSet::new();
        list.retain(|a| seen.insert(a.1));
        list
    }
}

/// Shapes of all zones: how many there are, then points and triangles
fn shapes(d: &[u8]) -> Vec<Vec<[Vec2; 3]>> {
    let word = |at: usize| d.u32_at(at).unwrap_or(0) as usize;
    let (count, points, end) = (word(0).min(4096), word(8), word(12));
    let point = |i: usize| Some(Vec2::new(d.f32_at(points + 12 * i).ok()?, d.f32_at(points + 12 * i + 8).ok()?));
    let from = |i: usize| if i < count { word(16 + 4 * i) } else { end };
    (0..count).map(|i| (from(i)..from(i + 1).min(d.len())).step_by(12).filter_map(|t| Some([point(word(t))?, point(word(t + 4))?, point(word(t + 8))?])).collect()).collect()
}

/// Cells of a world as an area sees them, row by row: the file with the ground, and
/// the model of the area with what stands there
pub fn cells(d: &[u8]) -> Vec<[Option<usize>; 2]> {
    let Some(d) = package(d).and_then(|p| p.1.first().copied()) else { return Vec::new() };
    let count = d.u32_at(0).unwrap_or(0) as usize * d.u32_at(4).unwrap_or(0) as usize;
    let number = |at: usize| d.u16_at(at).ok().filter(|n| *n != NONE).map(usize::from);
    (0..count.min(4096)).map(|i| [number(20 + 12 * i), number(22 + 12 * i)]).collect()
}

/// The lists of things of an area. Each has a part for every zone.
pub fn things(d: &[u8]) -> Vec<Vec<&[u8]>> {
    package(d).map(|p| p.1.into_iter().map(|l| package(l).map(|p| p.1).unwrap_or_default()).collect()).unwrap_or_default()
}

/// Entries of a fixed size behind their number
pub fn entries(d: &[u8], size: usize) -> impl Iterator<Item = &[u8]> {
    let count = d.u32_at(0).unwrap_or(0) as usize;
    d.get(4..).unwrap_or(&[]).chunks_exact(size).take(count)
}

/// Where something is, in centimeters, and its turn around the vertical axis in radians
pub fn place(e: &[u8]) -> Option<(Vec3, f32)> {
    let v = |k: usize| e.f32_at(4 * k).ok().filter(|v| v.is_finite());
    Some((Vec3::new(v(1)?, v(2)?, v(3)?), 2.0 * v(5)?.atan2(v(7)?)))
}

/// Triangles one stands on
pub fn triangles(d: &[u8]) -> Vec<[Vec3; 3]> {
    const MAGIC: u32 = 0x1412_0500;
    /// Three corners, the normal and what kind of ground it is
    const SIZE: usize = 72;
    if d.u32_at(0).ok() != Some(MAGIC) {
        return Vec::new();
    }
    let corner = |t: &[u8], k: usize| Vec3::from(std::array::from_fn(|i| t.f32_at(16 * k + 4 * i).unwrap_or(f32::NAN)));
    let list = entries(&d[4..], SIZE).map(|t| [0, 1, 2].map(|k| corner(t, k)));
    list.filter(|t| t.iter().all(|c| c.is_finite())).collect()
}

impl Islands {
    pub fn read(rom: &Rom, texts: Option<&str>) -> Option<Self> {
        let at = Archives::find(rom)?;
        let files = members(rom, at.worlds);
        let worlds: Vec<World> = files.iter().map(|d| World::parse(d).unwrap_or_default()).collect();
        let tables = members(rom, at.zones);
        let zones = zones(&tables, &worlds);
        let is_places = |l: &Vec<String>| l.iter().filter(|n| n.starts_with("Route ")).count() > 10 && l.iter().all(|n| n.chars().count() < 40);
        let places = texts.and_then(|p| rom.find(p)).and_then(|f| {
            let g = Garc::parse(rom.data(f)).ok()?;
            (0..g.members.len()).into_par_iter().filter_map(|i| text::lines(&g.get(i)).ok()).find_first(is_places)
        });
        let places = places.unwrap_or_default();
        let names = names(&zones, &places);
        let areas = Garc::parse(rom.data(at.areas)).ok()?;
        let ground = |z: &Zone| Some(z.area * PER_AREA + GROUND).filter(|n| z.area != usize::MAX && *n < areas.members.len());
        let empty = zones.iter().map(|z| ground(z).is_none_or(|n| areas.get(n).len() <= 8)).collect();
        Some(Self { at, zones, worlds, places, names, empty })
    }

    /// Worlds with something in them
    pub fn used(&self) -> impl Iterator<Item = usize> {
        (0..self.worlds.len()).filter(|w| self.zones.iter().zip(&self.empty).any(|(z, empty)| z.world == *w && !empty))
    }

    /// Record of the data with everything in a world: its only zone, or one for all of them
    pub fn map(&self, world: usize) -> String {
        let mut own = self.zones.iter().enumerate().filter(|z| z.1.world == world).map(|z| z.0);
        match (own.next(), own.next()) {
            (Some(z), None) => format!("map/{z}"),
            _ => format!("map/world.{world}"),
        }
    }

    /// Name of a world, from the places in it
    pub fn title(&self, world: usize) -> String {
        /// The islands, told by a place on them
        const ISLANDS: [(&str, &str); 4] = [("Route 1", "Mele-Mele"), ("Route 8", "Akala"), ("Route 13", "Ula-Ula"), ("Wildnis von Poni", "Poni")];
        let mut list: Vec<&str> = Vec::new();
        for z in self.zones.iter().filter(|z| z.world == world) {
            list.extend(self.places.get(z.name).map(String::as_str).filter(|n| readable(n) && !list.contains(n)));
        }
        if let Some(i) = ISLANDS.iter().find(|i| list.len() > 4 && list.contains(&i.0)) {
            return i.1.into();
        }
        list.truncate(4);
        list.join(", ")
    }
}

fn zones(tables: &Members, worlds: &[World]) -> Vec<Zone> {
    let [rows, numbers] = tables.as_slice() else { return Vec::new() };
    let mut area: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    for (w, world) in worlds.iter().enumerate() {
        // The parts of an area are in the order of this list.
        let mut count: HashMap<usize, usize> = HashMap::new();
        for (z, a, _) in &world.zones {
            let n = count.entry(*a).or_default();
            area.insert((w, *z), (*a, *n));
            *n += 1;
        }
    }
    rows.chunks_exact(ZONE).enumerate().map(|(i, d)| {
        let word = |at: usize| d.u32_at(at).unwrap_or(0);
        let world = numbers.u16_at(2 * i).unwrap_or(0) as usize;
        let (area, part) = area.get(&(world, i)).copied().unwrap_or((usize::MAX, 0));
        Zone {
            world, area, part, songs: [word(0), word(4)], texts: word(0x0C) as usize, name: word(0x1C) as usize,
            spot: Vec3::from([0x10, 0x14, 0x18].map(|at| word(at) as i32 as f32)),
        }
    }).collect()
}

/// "Route 1 · Hauholi-Stadtrand", with a number if several maps have the same name
fn names(zones: &[Zone], places: &[String]) -> Vec<String> {
    let get = |i: usize| places.get(i).filter(|n| readable(n));
    let full = |z: &Zone| Some(match (get(z.name)?, get(z.name + 1).filter(|_| z.name.is_multiple_of(2))) {
        (a, Some(b)) => format!("{a} · {b}"),
        (a, None) => a.clone(),
    });
    let mut seen: HashMap<String, usize> = HashMap::new();
    for n in zones.iter().filter_map(full) {
        *seen.entry(n).or_default() += 1;
    }
    let mut first: HashMap<String, usize> = HashMap::new();
    zones.iter().enumerate().map(|(i, z)| match full(z) {
        Some(n) if seen[&n] == 1 || *first.entry(n.clone()).or_insert(i) == i => n,
        Some(n) => format!("{n} · {i:03}"),
        None => format!("Karte {i:03}"),
    }).collect()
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

    fn words(l: &[u32]) -> Vec<u8> {
        l.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn worlds_have_areas_and_zones() {
        // Three by two cells, areas 4 and 5, zones 1 and 0 in area 4, zone 2 in area 5
        let f = |v: f32| v.to_bits();
        let mut shape = vec![3, 4, 28, 112, 76, 88, 100];
        for p in [[0.0, 0.0], [10.0, 0.0], [0.0, 10.0], [50.0, 50.0]] {
            shape.extend([f(p[0]), 0, f(p[1])]);
        }
        shape.extend([0, 1, 2, 0, 1, 2, 3, 3, 3]);
        let d = pack("WD", &[words(&[16, 28, 36, 48, 3 | 2 << 16, 4200, 0, 4, 5 | 7 << 16, 1 | 4 << 16, 4 << 16, 2 | 5 << 16]), words(&shape)]);
        let w = World::parse(&d).unwrap();
        assert_eq!([[1.0, 1.0], [40.0, 45.0], [-3.0, 2.0]].map(|p| w.areas_near(Vec2::from(p))[0].1), [4, 5, 4]);
        assert_eq!((w.size, w.cell, w.areas.as_slice()), ([3, 2], 4200.0, &[4, 5][..]));
        let mut rows = vec![0u8; 3 * ZONE];
        rows[ZONE + 0x1C] = 2;
        rows[2 * ZONE + 0x1C] = 2;
        rows[2 * ZONE + 0x10..2 * ZONE + 0x14].copy_from_slice(&(-5i32).to_le_bytes());
        let z = zones(&vec![rows, vec![0; 6]], &[w]);
        assert_eq!(z.iter().map(|z| (z.area, z.part)).collect::<Vec<_>>(), [(4, 1), (4, 0), (5, 0)]);
        assert_eq!(z[2].spot.x, -5.0);
        let places = ["Dorf", "", "Weg", "Rand"].map(str::to_owned);
        assert_eq!(names(&z, &places), ["Dorf", "Weg · Rand", "Weg · Rand · 002"]);
    }

    #[test]
    fn cells_and_things_have_places() {
        let mut d = words(&[2, 1, 4200, 0, 0]);
        for c in [[7, NONE], [NONE, 3]] {
            d.extend([c[0], c[1], NONE, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        }
        assert_eq!(cells(&pack("TR", &[d])), [[Some(7), None], [None, Some(3)]]);
        let f = |v: f32| v.to_bits();
        let list = words(&[1, 4, f(100.0), f(5.0), f(-3.0), 0, f(1.0), 0, f(0.0)]);
        let e: Vec<&[u8]> = entries(&list, 32).collect();
        let (at, turn) = place(e[0]).unwrap();
        assert_eq!((e.len(), at), (1, Vec3::new(100.0, 5.0, -3.0)));
        assert!((turn - std::f32::consts::PI).abs() < 1e-5);
    }

    #[test]
    fn ground_is_made_of_triangles() {
        let f = |v: f32| v.to_bits();
        let mut l = vec![0x1412_0500, 1];
        for c in [[0.0, 1.0, 0.0], [2.0, 1.0, 0.0], [0.0, 1.0, 2.0]] {
            l.extend(c.map(f));
            l.push(f(1.0));
        }
        l.extend([0, f(1.0), 0, 0, 1, 0]);
        assert_eq!(triangles(&words(&l)), [[Vec3::Y, Vec3::new(2.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 2.0)]]);
        assert!(triangles(&words(&[5, 1])).is_empty());
    }
}
