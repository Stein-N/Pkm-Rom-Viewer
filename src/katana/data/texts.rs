//! Texts of the game: blocks of nine files, one for each language, whose rows
//! belong together. Nothing names the blocks, so the ones that are needed are
//! found by some of their English texts.

use super::super::tables::{Tables, plain};
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use crate::gamedata::languages::{self, Language};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Where the rows of a table start
pub const ROWS: usize = 0x40;
/// Nothing larger is a table.
pub const LARGEST: usize = 1 << 22;
/// Languages in the order of the files of a block, as other games call them
const FOLDERS: [&str; 9] = ["JPN_KANJI", "English", "French", "Italian", "German", "Spanish", "Simp_Chinese", "Korean", "Trad_Chinese"];
const ENGLISH: usize = 1;
pub const GERMAN: usize = 4;
/// The same in the order of the viewer, without German
const OTHERS: [usize; 8] = [1, 2, 3, 5, 0, 7, 6, 8];

/// Blocks that other tables point into
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum List {
    Items,
    ItemTexts,
    Categories,
    /// "Beliebiger Tisch"
    Groups,
    /// Names of those who say something
    Characters,
    /// Names of the species of all Pokémon in the game
    Residents,
    DexTexts,
    DexForms,
    DexHeights,
    DexCategories,
    DexWeights,
    Types,
    Talents,
    Likes,
    Air,
    Light,
    Warmth,
    Habitats,
    HabitatTexts,
    Moves,
    MoveTexts,
    Areas,
    Kits,
    KitTexts,
    QuestTitles,
    QuestTexts,
    QuestGoals,
    ChallengeTitles,
    ChallengeGoals,
}

/// How some English rows of the lists begin
const MARKS: [(List, &[(usize, &str)]); 29] = [
    (List::Items, &[(1, "Bulbasaur’s gift"), (2, "Ivysaur’s gift")]),
    (List::ItemTexts, &[(155, "Just a normal stone"), (156, "Wood that’s been cut")]),
    (List::Categories, &[(4, "Furniture"), (8, "Blocks")]),
    (List::Groups, &[(1, "Seat (any)"), (3, "Bed (any)")]),
    (List::Characters, &[(10, "Raichu"), (12, "Charizard")]),
    (List::Residents, &[(1, "Pikachu"), (2, "Machop"), (3, "Charizard")]),
    (List::DexTexts, &[(1, "It carries a seed on its back"), (4, "If Charmander is healthy")]),
    (List::DexForms, &[(119, "Paldean Form"), (192, "West Sea")]),
    (List::DexHeights, &[(1, "2'4"), (2, "3'3")]),
    (List::DexCategories, &[(1, "Seed Pokémon"), (4, "Lizard Pokémon")]),
    (List::DexWeights, &[(1, "15.2 lbs"), (4, "18.7 lbs")]),
    (List::Types, &[(1, "Normal"), (2, "Fire"), (3, "Water")]),
    (List::Talents, &[(1, "build"), (4, "litter"), (5, "grow")]),
    (List::Likes, &[(2, "Soft stuff"), (4, "Pretty flowers")]),
    (List::Air, &[(2, "Humid"), (4, "Dry")]),
    (List::Light, &[(2, "Bright"), (5, "Dark")]),
    (List::Warmth, &[(4, "Warm"), (6, "Cool")]),
    (List::Habitats, &[(1, "tree-shaded tall grass"), (3, "tall grass")]),
    (List::HabitatTexts, &[(1, "Shaded tall grass"), (3, "Four tufts of tall grass")]),
    (List::Moves, &[(1, "Leafage"), (2, "Rototiller"), (3, "Water Gun")]),
    (List::MoveTexts, &[(1, "Plants tall grass"), (2, "Tills the ground")]),
    (List::Areas, &[(1, "Withered Wasteland"), (2, "Bleak Beach")]),
    (List::Kits, &[(2, "Wasteland Pokémon Center"), (4, "Beach Pokémon Center")]),
    (List::KitTexts, &[(2, "A Pokémon Center where"), (4, "Lights up when powered")]),
    (List::QuestTitles, &[(6, "Check what’s up there!"), (9, "Clear the path!")]),
    (List::QuestTexts, &[(6, "Seems like something’s up there."), (8, "What was on the other side")]),
    (List::QuestGoals, &[(6, "Check what’s on top"), (9, "Fix up the road")]),
    (List::ChallengeTitles, &[(1, "Find new Pokémon! #1"), (2, "Find new Pokémon! #2")]),
    (List::ChallengeGoals, &[(1, "Make new habitats to discover new"), (2, "Make new habitats to discover new")]),
];

/// Rows of a table whose cells are texts or numbers of four bytes
pub struct Sheet {
    data: Vec<u8>,
    pub rows: usize,
    pub cells: usize,
    /// Cells that hold texts
    columns: Vec<usize>,
}

impl Sheet {
    /// `None` for what does not look like a table with texts. The number of
    /// cells is written nowhere: the first text comes right after the rows.
    pub fn read(data: Vec<u8>) -> Option<Self> {
        let rows = data.u32_at(0).ok()? as usize;
        if rows == 0 || rows > 1 << 16 {
            return None;
        }
        // Cells hold the distance to their text, which follows a zero.
        let target = |cells: usize, column: usize, row: usize| {
            let at = ROWS + 4 * (row * cells + column);
            Some((data.u32_at(at).ok()? as usize, at))
        };
        let fits = |cells: usize, column: usize| -> Option<bool> {
            let end = ROWS + 4 * rows * cells;
            let mut first = false;
            for row in 0..rows {
                let (n, at) = target(cells, column, row)?;
                if n != 0 {
                    let to = at + n;
                    if to < end || to >= data.len() || (to > end && data[to - 1] != 0) {
                        return None;
                    }
                    first |= to == end;
                }
            }
            Some(first)
        };
        let cells = (1..=16).find(|c| fits(*c, 0) == Some(true))?;
        let used = |column: &usize| (0..rows).any(|r| target(cells, *column, r).is_some_and(|t| t.0 != 0));
        let columns = (0..cells).filter(|c| fits(cells, *c).is_some() && used(c)).collect();
        Some(Self { data, rows, cells, columns })
    }

    pub fn get(&self, row: usize, column: usize) -> &str {
        let at = ROWS + 4 * (row * self.cells + column);
        let Ok(n) = self.data.u32_at(at) else { return "" };
        let rest = if n == 0 { &[] } else { self.data.get(at + n as usize..).unwrap_or(&[]) };
        std::str::from_utf8(rest.split(|b| *b == 0).next().unwrap_or(&[])).unwrap_or("")
    }
}

struct Block {
    /// Number of the first file
    file: usize,
    sheet: Sheet,
}

pub struct Texts {
    tables: Arc<Tables>,
    blocks: Vec<Block>,
    lists: Vec<(List, usize)>,
}

fn id(file: usize, row: usize, column: usize) -> String {
    if column == 0 { format!("text/{file}/{row}") } else { format!("text/{file}/{row}.{column}") }
}

impl Texts {
    pub fn read(tables: Arc<Tables>) -> Self {
        let mut out = Self { tables, blocks: Vec::new(), lists: Vec::new() };
        let sheet = |file: usize| Sheet::read(out.tables.read(file).ok()?);
        // Any block that is known tells where all of them are.
        let (_, marks) = MARKS[0];
        let is_first = |file: &usize| {
            out.tables.size(*file).filter(|s| *s <= LARGEST)?;
            let (data, word) = (out.tables.read(*file).ok()?, marks[0].1.as_bytes());
            (data.windows(word.len()).any(|w| w == word) && begins(&Sheet::read(data)?, marks)).then_some(*file)
        };
        let Some(english) = (0..out.tables.count()).into_par_iter().find_map_first(|f| is_first(&f)) else { return out };
        let Some(known) = english.checked_sub(ENGLISH) else { return out };
        let rows = |file: usize| out.tables.start(file, 4).ok()?.u32_at(0).ok().filter(|r| (1..1 << 16).contains(r));
        // All blocks follow each other, and only their files agree on the rows.
        let is_block = |file: &usize| {
            let first = rows(*file);
            first.is_some() && (1..FOLDERS.len()).all(|k| rows(file + k) == first)
        };
        let before = (0..=known).rev().step_by(FOLDERS.len()).take_while(is_block);
        let after = (known + FOLDERS.len()..out.tables.count()).step_by(FOLDERS.len()).take_while(is_block);
        let mut files: Vec<usize> = before.chain(after).collect();
        files.sort_unstable();
        out.lists = files.par_iter().filter_map(|f| Some((*f, sheet(f + ENGLISH)?))).flat_map_iter(|(f, s)| {
            MARKS.iter().filter(move |m| begins(&s, m.1)).map(move |m| (m.0, f)).collect::<Vec<_>>()
        }).collect();
        out.blocks = files.par_iter().filter_map(|f| Some(Block { file: *f, sheet: sheet(f + GERMAN)? })).collect();
        out
    }

    /// First files of all blocks in their order
    pub fn files(&self) -> Vec<usize> {
        self.blocks.iter().map(|b| b.file).collect()
    }

    fn at(&self, file: usize) -> Option<&Sheet> {
        self.blocks.binary_search_by_key(&file, |b| b.file).ok().map(|i| &self.blocks[i].sheet)
    }

    pub fn length(&self, file: usize) -> usize {
        self.at(file).map_or(0, |s| s.rows)
    }

    pub fn has(&self, file: usize, row: usize) -> bool {
        self.at(file).is_some_and(|s| row < s.rows && !s.get(row, 0).is_empty())
    }

    /// The number of the first file of a list
    pub fn file(&self, list: List) -> Option<usize> {
        self.lists.iter().find(|l| l.0 == list).map(|l| l.1)
    }

    fn block(&self, list: List) -> Option<&Block> {
        let file = self.file(list)?;
        self.blocks.iter().find(|b| b.file == file)
    }

    pub fn rows(&self, list: List) -> usize {
        self.block(list).map_or(0, |b| b.sheet.rows)
    }

    /// A German text of a list, with line breaks but without anything else;
    /// `None` for empty ones
    pub fn name(&self, list: List, row: usize) -> Option<String> {
        let sheet = &self.block(list)?.sheet;
        (row < sheet.rows).then(|| simple(sheet.get(row, 0))).filter(|t| !t.is_empty())
    }

    /// The same with placeholders
    pub fn text(&self, list: List, row: usize) -> Option<String> {
        let sheet = &self.block(list)?.sheet;
        (row < sheet.rows).then(|| readable(sheet.get(row, 0))).filter(|t| !t.trim().is_empty())
    }

    pub fn id_of(&self, list: List, row: usize) -> Option<String> {
        let b = self.block(list)?;
        (row < b.sheet.rows && !b.sheet.get(row, 0).is_empty()).then(|| id(b.file, row, 0))
    }

    /// The one thing that a text names by its number
    pub fn mentioned(&self, list: List, row: usize) -> Option<String> {
        let sheet = &self.block(list)?.sheet;
        if row < sheet.rows { mentions(sheet.get(row, 0)).pop_first() } else { None }
    }

    /// `talk` tells who says a line, by the first file and the row.
    pub fn write(&self, talk: &dyn Fn(usize, usize) -> Option<Value>, out: &mut Dataset) {
        for b in &self.blocks {
            each(b, |id, row, raw| {
                let text = readable(raw);
                let title = simple(raw).lines().find(|l| !l.trim().is_empty()).unwrap_or(&text).trim().to_owned();
                let named: Vec<String> = mentions(raw).into_iter().filter(|m| out.get(m).is_some()).collect();
                let mut value = json!({"text": text, "used_by": []});
                if !named.is_empty() {
                    value["mentions"] = json!(named);
                }
                if let (Some(v), Some(t)) = (value.as_object_mut(), talk(b.file, row)) {
                    v.extend(t.as_object().cloned().unwrap_or_default());
                }
                out.add("texts", id, title, value);
            });
        }
        let files: Arc<Vec<usize>> = Arc::new(self.blocks.iter().map(|b| b.file).collect());
        for k in OTHERS {
            let Some(known) = languages::known(FOLDERS[k]).filter(|_| !files.is_empty()) else { continue };
            let (tables, files) = (self.tables.clone(), files.clone());
            out.languages.push(Language::new(known, move || {
                let read = |file: &usize| Some(Block { file: *file, sheet: Sheet::read(tables.read(file + k).ok()?)? });
                let blocks: Vec<Block> = files.par_iter().filter_map(read).collect();
                let mut texts = languages::Texts::new();
                blocks.iter().for_each(|b| each(b, |id, _, raw| _ = texts.insert(id, readable(raw))));
                texts
            }));
        }
    }
}

fn begins(sheet: &Sheet, marks: &[(usize, &str)]) -> bool {
    marks.iter().all(|(row, start)| *row < sheet.rows && plain(sheet.get(*row, 0)).starts_with(start))
}

fn each(b: &Block, mut f: impl FnMut(String, usize, &str)) {
    for row in 0..b.sheet.rows {
        for (k, c) in b.sheet.columns.iter().enumerate() {
            let text = b.sheet.get(row, *c);
            if !text.trim().is_empty() {
                f(id(b.file, row, k), row, text);
            }
        }
    }
}

/// A name in the way tables compare them
pub fn label(text: &str) -> String {
    plain(text).chars().filter(|c| !c.is_whitespace()).collect()
}

/// Only what one reads, with line breaks
fn simple(text: &str) -> String {
    let lines = convert(text, &mut |_| String::new());
    lines.trim().to_owned()
}

/// The names that a code with this name puts in
const NAMES: [(&str, &str); 24] = [
    ("pname", "NAME"), ("$iname", "ITEM"), ("$ifull", "ITEM"), ("$iicon", "ITEM_ICON"), ("$ifullwithnum", "ITEM"), ("$inamewithnum", "ITEM"), ("$cname", "CHARACTER"),
    ("$hatname", "HABITAT"), ("$sklname", "MOVE"), ("$sklfull", "MOVE"), ("$spwname", "TALENT"), ("$spwfull", "TALENT"), ("$spwicon", "TALENT_ICON"),
    ("$bname", "BUILDING"), ("$bfull", "BUILDING"), ("$stgname", "PLACE"), ("$stgmyname", "PLACE"), ("$pkname", "POKEMON"), ("$keyicon", "BUTTON"), ("$icon", "ICON"),
    ("moneyint", "NUMBER"), ("string", "WORD"), ("$pkcry", "CRY"), ("$stflevel", "LEVEL"),
];
/// Codes with words to choose from
const CHOICES: [(&str, &str); 4] = [("qty", "COUNT"), ("genqty", "GENDER_COUNT"), ("gen", "GENDER"), ("genruby", "GENDER")];
/// What the speaker does
const ACTS: [(&str, &str); 17] = [
    ("$voicel", "VOICE"), ("$voicev", "VOICE"), ("$voicetonevar", "VOICE_TONE"), ("$comeff", "EFFECT"), ("$motion", "MOTION"), ("$motionoff", "MOTION_END"), ("$emotion", "EMOTION"),
    ("$facial", "FACE"), ("$kfacial", "PLAYER_FACE"), ("$lookat", "LOOK"), ("turn", "TURN"), ("wait", "WAIT"), ("waitactor", "WAIT_FOR"), ("$cdef", "COLOR"), ("$textsize", "SIZE"),
    ("$se2d", "SOUND"), ("ko", "CASE"),
];
/// Hints for the grammar of the name that follows; they show nothing.
const HINTS: [&str; 11] = ["fqty", "class", "acc", "accclass", "fcap", "flow", "indirect", "ininameicon", "oneline", "$comcan", "slide"];
const ARTICLES: [&str; 4] = ["iart", "acciart", "dart", "accdart"];

/// "$ifull;1(lnum1)" -> name, index and what is in the brackets
fn split(code: &str) -> (&str, Option<&str>, Option<&str>) {
    let (head, inside) = match code.split_once('(') {
        Some((h, i)) => (h, Some(i.strip_suffix(')').unwrap_or(i)).filter(|i| !i.is_empty())),
        None => (code, None),
    };
    let (name, index) = head.split_once(';').map_or((head, None), |(n, i)| (n, Some(i)));
    (name, index, inside)
}

/// `{ITEM:2340}`, `{NAME:0}`, `{COUNT:0:ist|sind}`. Codes that nothing is known
/// about keep their name.
fn placeholder(code: &str) -> String {
    let (name, index, inside) = split(code);
    let find = |list: &[(&str, &'static str)]| list.iter().find(|l| l.0 == name).map(|l| l.1);
    let index = index.unwrap_or_default();
    if HINTS.contains(&name) {
        return String::new();
    }
    if let Some(what) = find(&CHOICES) {
        return format!("{{{what}:{index}:{}}}", inside.unwrap_or_default().replace(',', "|"));
    }
    if ARTICLES.contains(&name) {
        return format!("{{ARTICLE:{index}}}");
    }
    if name.starts_with("dgt") {
        return format!("{{NUMBER:{}}}", inside.unwrap_or(index));
    }
    if name.starts_with("nbs") {
        return "\u{a0}".into();
    }
    if let Some(what) = name.strip_prefix('/') {
        return format!("{{{}_END}}", if what == "textsize" { "SIZE".to_owned() } else { what.to_uppercase() });
    }
    let what = find(&NAMES).or_else(|| find(&ACTS)).map_or_else(|| name.trim_start_matches('$').to_uppercase(), str::to_owned);
    match inside.or(Some(index).filter(|i| !i.is_empty())) {
        Some(values) => format!("{{{what}:{}}}", values.replace(',', ":")),
        None => format!("{{{what}}}"),
    }
}

/// Goes through a text. Line breaks and readings are the same for everybody,
/// all other codes are up to `code`.
fn convert(text: &str, code: &mut dyn FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once('<') {
        out += before;
        let Some((inside, after)) = tail.split_once('>') else {
            out.push('<');
            rest = tail;
            continue;
        };
        match inside {
            // A new page is always followed by a line break.
            "br" | "clear" => out.push('\n'),
            _ => match inside.split_once(':') {
                // "<水力:すいりょく>"
                Some((word, _)) => out += word,
                None => out += &code(inside),
            },
        }
        rest = after;
    }
    out + rest
}

/// The text with placeholders
pub fn readable(text: &str) -> String {
    convert(text, &mut placeholder)
}

/// What a text calls by its number
fn mentions(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    convert(text, &mut |code| {
        let (name, _, inside) = split(code);
        let kind = match name {
            "$iname" | "$ifull" | "$iicon" => "item",
            "$cname" => "character",
            "$hatname" => "habitat",
            "$sklname" | "$sklfull" => "move",
            "$spwname" | "$spwfull" | "$spwicon" => "ability",
            "$bname" | "$bfull" => "kit",
            _ => return String::new(),
        };
        if let Some(n) = inside.and_then(|i| i.parse::<u32>().ok()) {
            out.insert(format!("{kind}/{n}"));
        }
        String::new()
    });
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A table with texts and numbers: rows of cells
    pub fn sheet(rows: &[&[Result<&str, u32>]]) -> Vec<u8> {
        let cells = rows[0].len();
        let mut d = (rows.len() as u32).to_le_bytes().to_vec();
        d.resize(ROWS + 4 * cells * rows.len(), 0);
        for (i, c) in rows.iter().flat_map(|r| r.iter()).enumerate() {
            let at = ROWS + 4 * i;
            let n = match c {
                Ok("") => 0,
                Ok(t) => {
                    let n = (d.len() - at) as u32;
                    d.extend(t.as_bytes());
                    d.push(0);
                    n
                }
                Err(n) => *n,
            };
            d[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
        d
    }

    #[test]
    fn sheets_tell_how_many_cells_they_have() {
        let s = Sheet::read(sheet(&[&[Ok(""), Err(3), Ok("")], &[Ok("ab"), Err(1), Ok("c")], &[Ok("d"), Err(9), Ok("")]])).unwrap();
        assert_eq!((s.rows, s.cells, s.columns.clone()), (3, 3, vec![0, 2]));
        assert_eq!((s.get(1, 0), s.get(1, 2), s.get(2, 0), s.get(0, 0), s.get(9, 0)), ("ab", "c", "d", "", ""));
        assert!(Sheet::read(vec![0; 80]).is_none() && Sheet::read(vec![2, 0, 0, 0]).is_none());
    }

    #[test]
    fn codes_become_placeholders() {
        let t = "<$voicel(2,7)>Hallo <$cdef(27)><pname;1></color>!<br>Nimm <fqty(1)><$ifull(1460)> <qty;0(ist,sind)><clear><br><新:あたら>しい<wait(0.8)><nbs4><sth;2>";
        assert_eq!(readable(t), "{VOICE:2:7}Hallo {COLOR:27}{NAME:1}{COLOR_END}!\nNimm {ITEM:1460} {COUNT:0:ist|sind}\n\n新しい{WAIT:0.8}\u{a0}{STH:2}");
        assert_eq!(readable("<$ifull;0(lnum1)> <$iname;0()> a<b"), "{ITEM:lnum1} {ITEM:0} a<b");
        assert_eq!(simple("<$cdef(1)>a<br>b</color> "), "a\nb");
        assert_eq!(mentions("<$ifull(7)><$cname(3)><$ifull;0(lnum1)>").into_iter().collect::<Vec<_>>(), ["character/3", "item/7"]);
    }
}
