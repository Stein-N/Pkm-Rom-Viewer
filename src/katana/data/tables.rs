//! Tables with numbers. They have no names either; each one is found by its
//! width and by what its cells have to point to.

use super::super::tables::Tables;
use super::texts::{LARGEST, List, ROWS, Sheet, Texts, label};
use crate::bytes::Bytes;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Table {
    data: Vec<u8>,
    width: usize,
    pub rows: usize,
}

impl Table {
    pub fn new(data: Vec<u8>, width: usize) -> Self {
        let rows = data.u32_at(0).unwrap_or(0) as usize;
        let rows = rows.min(data.len().saturating_sub(ROWS) / width.max(1));
        Self { data, width, rows }
    }

    /// Zero for rows that do not exist
    pub fn byte(&self, row: usize, at: usize) -> usize {
        if row < self.rows && at < self.width { self.data[ROWS + row * self.width + at] as usize } else { 0 }
    }

    pub fn short(&self, row: usize, at: usize) -> usize {
        self.byte(row, at) | self.byte(row, at + 1) << 8
    }
}

/// All files that can be tables by their width
pub struct Shapes<'a> {
    tables: &'a Tables,
    /// File, size and rows
    list: Vec<(usize, usize, usize)>,
}

impl<'a> Shapes<'a> {
    pub fn read(tables: &'a Tables) -> Self {
        let shape = |file: usize| {
            let size = tables.size(file)?;
            let rows = (ROWS < size && size <= LARGEST).then(|| tables.start(file, 4).ok()?.u32_at(0).ok())?? as usize;
            (rows > 1).then_some((file, size, rows))
        };
        Self { tables, list: (0..tables.count()).into_par_iter().filter_map(shape).collect() }
    }

    fn of_width(&self, width: usize) -> Vec<Table> {
        let fits = |s: &&(usize, usize, usize)| s.2.checked_mul(width).is_some_and(|n| n + ROWS == s.1);
        self.list.par_iter().filter(fits).filter_map(|s| Some(Table::new(self.tables.read(s.0).ok()?, width))).collect()
    }

    /// The table with the most points, if they are at least `least`
    pub fn find(&self, width: usize, least: usize, points: impl Fn(&Table) -> usize + Sync) -> Option<Table> {
        let mut list: Vec<(usize, Table)> = self.of_width(width).into_par_iter().map(|t| (points(&t), t)).filter(|t| t.0 >= least.max(1)).collect();
        list.sort_by_key(|t| std::cmp::Reverse(t.0));
        list.into_iter().next().map(|t| t.1)
    }

    /// Labels in Japanese, and the text of the second cell where rows have more
    /// than one, from the table with texts that has all of `words`
    fn labels(&self, cells: usize, words: &[&str]) -> Vec<(String, String)> {
        let has = |s: &&(usize, usize, usize)| s.1 > ROWS + s.2 * cells * 4;
        let read = |s: &(usize, usize, usize)| {
            let d = self.tables.read(s.0).ok()?;
            let all = words.iter().all(|w| d.windows(w.len()).any(|x| x == w.as_bytes()));
            Sheet::read(d).filter(|s| all && s.cells == cells)
        };
        let sheet = self.list.par_iter().filter(has).find_map_first(read);
        sheet.map_or(Vec::new(), |s| (0..s.rows).map(|r| (label(s.get(r, 0)), if cells > 1 { s.get(r, 1).to_owned() } else { String::new() })).collect())
    }
}

/// The blocks of texts are in the order of the scenes; the tables have as many
/// rows as their texts and say which of them are empty.
fn talks(shapes: &Shapes, texts: &Texts) -> HashMap<usize, Table> {
    let scene = |t: &Table| Some(t.short(0, talk::SCENE)).filter(|n| *n > 0 && (0..t.rows).all(|r| t.short(r, talk::SCENE) == *n && t.byte(r, talk::SPEAKER + 14) == 0));
    let list: Vec<(usize, Table)> = shapes.of_width(16).into_iter().filter_map(|t| Some((scene(&t)?, t))).collect();
    let files = texts.files();
    let says = |t: &Table, r: usize| t.short(r, talk::CONVERSATION) != talk::NOTHING;
    let fits = |t: &Table, file: usize| texts.length(file) == t.rows && {
        let same = (0..t.rows).filter(|r| says(t, *r) == texts.has(file, *r)).count();
        same * 10 >= t.rows * 9
    };
    let mut votes: HashMap<usize, usize> = HashMap::new();
    for (n, t) in list.iter().filter(|(_, t)| (0..t.rows).any(|r| says(t, r))) {
        for i in (0..files.len()).filter(|i| i + 1 >= *n && fits(t, files[*i])) {
            *votes.entry(i + 1 - n).or_default() += 1;
        }
    }
    let Some((first, _)) = votes.into_iter().max_by_key(|v| (v.1, std::cmp::Reverse(v.0))) else { return HashMap::new() };
    list.into_iter().filter_map(|(n, t)| Some((*files.get(first + n - 1)?, t))).filter(|(f, t)| fits(t, *f)).collect()
}

/// What the map pieces and items place in the world
#[derive(Default)]
pub struct Objects {
    /// Japanese labels
    pub labels: Vec<String>,
    /// Japanese labels of the blocks
    pub blocks: Vec<String>,
    /// Label and internal name of models
    models: Vec<(String, String)>,
    first: Table,
    second: Table,
    third: Table,
}

/// Bytes in the rows that lead from an object to its model
const REPLACEMENT: usize = 74;
const MODEL: usize = 2;

impl Objects {
    fn read(shapes: &Shapes) -> Self {
        // A label for grass is in both lists; only one of them knows bushes.
        let names = |words: &[&str]| shapes.labels(1, words).into_iter().map(|l| l.0).collect();
        let mut out = Self { models: shapes.labels(3, &["BP00001_A01_SMALL_KUSA00_00"]), labels: names(&["桟橋の板", "丸太・横"]), blocks: names(&["草原の土", "淡水源"]), ..Self::default() };
        let mut by_label: HashMap<&str, Option<usize>> = HashMap::new();
        for (i, (l, _)) in out.models.iter().enumerate().filter(|m| !m.1.0.is_empty()) {
            by_label.entry(l).and_modify(|n| *n = None).or_insert(Some(i));
        }
        let pairs: Vec<(usize, usize)> = out.labels.iter().enumerate().filter_map(|(i, l)| Some((i, (*by_label.get(l.as_str())?)?))).collect();
        let rows = out.labels.len();
        let list = |width| shapes.of_width(width).into_iter().filter(|t| t.rows == rows).collect::<Vec<_>>();
        let (first, second, third) = (list(16), list(100), list(8));
        let hits = |a: &Table, b: &Table, c: &Table| pairs.iter().filter(|p| follow(a, b, c, p.0) == p.1).count();
        let all = (0..first.len()).flat_map(|a| (0..second.len()).flat_map({
            let third = &third;
            move |b| (0..third.len()).map(move |c| (a, b, c))
        }));
        let best = all.map(|(a, b, c)| (hits(&first[a], &second[b], &third[c]), (a, b, c))).max().filter(|b| b.0 * 2 > pairs.len());
        if let Some((_, (a, b, c))) = best {
            let take = |list: Vec<Table>, i: usize| list.into_iter().nth(i).unwrap_or_default();
            (out.first, out.second, out.third) = (take(first, a), take(second, b), take(third, c));
        }
        out
    }

    /// The internal name of the model of an object, "" without one
    pub fn model(&self, object: usize) -> &str {
        match follow(&self.first, &self.second, &self.third, object) {
            0 => "",
            m => self.models.get(m).map_or("", |m| m.1.as_str()),
        }
    }
}

fn follow(first: &Table, second: &Table, third: &Table, object: usize) -> usize {
    let part = first.short(object, 0);
    let other = second.short(part, REPLACEMENT);
    if part == 0 { 0 } else { third.short(if other == 0 { part } else { other }, MODEL) }
}

pub mod item {
    pub const VALUE: usize = 8;
    pub const PLACES: usize = 12;
    pub const PICTURE: usize = 26;
    pub const NAME: usize = 34;
    pub const CATEGORY: usize = 38;
    pub const KIND: usize = 46;
}
pub mod recipe {
    pub const INGREDIENTS: std::ops::Range<usize> = 2..7;
    pub const RESULT: usize = 18;
    pub const COUNTS: usize = 26;
    pub const QUANTITY: usize = 33;
}
pub mod resident {
    pub const DEX: usize = 40;
    pub const PORTRAIT: usize = 34;
    pub const AIR: usize = 48;
    pub const LIKES: std::ops::Range<usize> = 70..75;
    pub const FLAVOR: usize = 75;
    pub const TALENTS: std::ops::Range<usize> = 95..97;
    pub const TYPES: std::ops::Range<usize> = 99..101;
}
pub mod character {
    pub const RESIDENT: usize = 18;
}
pub mod part {
    pub const OBJECT: usize = 0;
    pub const HABITAT: usize = 4;
    pub const IS_GROUP: usize = 9;
    pub const VIEW: usize = 14;
}
pub mod visitor {
    pub const CHARACTER: usize = 4;
    pub const HABITAT: usize = 10;
    /// Mostly what it evolves from, for some their counterpart
    pub const NEEDS: usize = 12;
    pub const WEIGHT: usize = 28;
    pub const TIME: usize = 34;
    pub const WEATHER: usize = 36;
}

/// What blocks are made of that one can swim in
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Liquid {
    Water,
    Sea,
    Lava,
}
/// Their labels begin so.
const LIQUIDS: [(&str, Liquid); 3] = [("淡水", Liquid::Water), ("海水", Liquid::Sea), ("溶岩", Liquid::Lava)];
const LIQUID: usize = 8;

pub mod offer {
    pub const WEIGHT: usize = 0;
    pub const ITEM: usize = 4;
    pub const PRICE: usize = 12;
    pub const LIST: usize = 14;
    /// Kind of the list; every list has only one
    pub const KIND: usize = 15;
    pub const QUANTITY: usize = 16;
}

/// Who says which line of a conversation, with a table for each scene
pub mod talk {
    pub const SPEAKER: usize = 0;
    pub const CONVERSATION: usize = 2;
    pub const SCENE: usize = 4;
    pub const LINE: usize = 6;
    /// Rows without a text
    pub const NOTHING: usize = 65535;
}

/// All tables that are read
#[derive(Default)]
pub struct Game {
    /// Properties of the blocks
    blocks: Table,
    /// Numbers there that stand for a liquid
    liquids: HashMap<usize, Liquid>,
    pub items: Table,
    pub recipes: Table,
    pub residents: Table,
    pub characters: Table,
    pub parts: Table,
    pub visitors: Table,
    pub offers: Table,
    /// Conversations by the number of their first text file
    pub talks: HashMap<usize, Table>,
    pub objects: Objects,
    /// Items that place an object and a block
    pub item_of_object: HashMap<usize, usize>,
    pub item_of_block: HashMap<usize, usize>,
}

impl Game {
    pub fn liquid(&self, block: usize) -> Option<Liquid> {
        self.liquids.get(&self.blocks.short(block, LIQUID)).copied()
    }

    /// All blocks with the label of a liquid share a number.
    fn find_liquids(&mut self, shapes: &Shapes) {
        let labels = &self.objects.blocks;
        let of = |t: &Table, start: &str| {
            let numbers: Vec<usize> = labels.iter().enumerate().filter(|(_, l)| l.starts_with(start)).map(|(b, _)| t.short(b, LIQUID)).collect();
            let first = numbers.first().copied().filter(|n| *n > 0)?;
            Some((first, numbers.iter().filter(|n| **n == first).count(), numbers.len()))
        };
        let points = |t: &Table| {
            let list: Vec<_> = LIQUIDS.iter().filter_map(|l| of(t, l.0)).filter(|(_, same, all)| same * 2 > *all).collect();
            let kinds: HashSet<usize> = list.iter().map(|l| l.0).collect();
            if t.rows == labels.len() && kinds.len() == LIQUIDS.len() { list.iter().map(|l| l.1).sum() } else { 0 }
        };
        if let Some(t) = shapes.find(16, 1, points) {
            self.liquids = LIQUIDS.iter().filter_map(|l| Some((of(&t, l.0)?.0, l.1))).collect();
            self.blocks = t;
        }
    }

    pub fn read(tables: &Tables, texts: &Texts) -> Self {
        let shapes = Shapes::read(tables);
        let mut out = Self { objects: Objects::read(&shapes), ..Self::default() };
        out.find_liquids(&shapes);
        let named = |list: List| -> HashSet<usize> { (0..texts.rows(list)).filter(|r| texts.id_of(list, *r).is_some()).collect() };
        let (items, categories, residents, characters, habitats, dex) =
            (named(List::Items), named(List::Categories), named(List::Residents), named(List::Characters), named(List::Habitats), named(List::DexTexts));
        let both = |row: bool, right: bool| usize::from(row && right);
        out.items = shapes.find(56, items.len().div_ceil(3), |t| (0..t.rows).map(|r| both(items.contains(&t.short(r, item::NAME)), categories.contains(&t.byte(r, item::CATEGORY)))).sum()).unwrap_or_default();
        let known: HashSet<usize> = (0..out.items.rows).filter(|r| items.contains(&out.items.short(*r, item::NAME))).collect();
        let is_recipe = |t: &Table, r: usize| {
            let parts: Vec<usize> = recipe::INGREDIENTS.map(|k| t.short(r, 2 * k)).filter(|n| *n > 0).collect();
            !parts.is_empty() && parts.iter().all(|p| known.contains(p)) && (0..parts.len()).all(|k| (1..100).contains(&t.byte(r, recipe::COUNTS + k)))
        };
        out.recipes = shapes.find(44, known.len().div_ceil(10), |t| (0..t.rows).map(|r| both(known.contains(&t.short(r, recipe::RESULT)), is_recipe(t, r))).sum()).unwrap_or_default();
        // Prices are round.
        let is_offer = |t: &Table, r: usize| t.short(r, offer::WEIGHT) > 0 && t.byte(r, offer::QUANTITY) > 0 && t.short(r, offer::PRICE) > 0 && t.short(r, offer::PRICE).is_multiple_of(10);
        out.offers = shapes.find(20, known.len().div_ceil(20), |t| (0..t.rows).map(|r| both(known.contains(&t.short(r, offer::ITEM)), is_offer(t, r))).sum()).unwrap_or_default();
        out.residents = shapes.find(104, residents.len().div_ceil(2), |t| residents.iter().filter(|r| dex.contains(&t.short(**r, resident::DEX))).count()).unwrap_or_default();
        let same = |c: usize, r: usize| texts.name(List::Characters, c) == texts.name(List::Residents, r);
        out.characters = shapes.find(48, characters.len().div_ceil(2), |t| characters.iter().filter(|c| same(**c, t.short(**c, character::RESIDENT))).count()).unwrap_or_default();
        let both_known = |t: &Table, r: usize, a: usize, b: usize| both(characters.contains(&t.short(r, a)), habitats.contains(&t.short(r, b)));
        out.visitors = shapes.find(40, habitats.len().div_ceil(2), |t| (0..t.rows).map(|r| both_known(t, r, visitor::CHARACTER, visitor::HABITAT)).sum()).unwrap_or_default();
        for r in 0..out.items.rows {
            let (what, kind) = (out.items.short(r, item::PLACES), out.items.byte(r, item::KIND));
            let list = match kind {
                1 => &mut out.item_of_block,
                2 => &mut out.item_of_object,
                _ => continue,
            };
            if what > 0 && known.contains(&r) {
                list.entry(what).or_insert(r);
            }
        }
        out.talks = talks(&shapes, texts);
        let groups = named(List::Groups);
        let is_part = |t: &Table, r: usize| match t.byte(r, part::IS_GROUP) {
            3 => groups.contains(&t.short(r, part::OBJECT)),
            1 => out.item_of_object.contains_key(&t.short(r, part::OBJECT)),
            _ => false,
        };
        out.parts = shapes.find(16, habitats.len(), |t| (0..t.rows).map(|r| both(habitats.contains(&t.short(r, part::HABITAT)), is_part(t, r))).sum()).unwrap_or_default();
        out
    }
}
