//! Names and categories for Diamond, Pearl, Platinum, HeartGold and SoulSilver.

use super::g2d::Layout;
use super::gallery::{Colors, Entry, item_table};
use super::roles;
use super::rom::{Rom, narc};
use crate::bytes::Bytes;
use crate::cast::readable;
use anyhow::{Result, bail};
use std::collections::HashMap;

/// Files per Pokémon in the archive of battle sprites
const SPRITE_STRIDE: usize = 6;
const FIRST_ICON: usize = 7;
const FIRST_FOOTPRINT: usize = 4;

/// Categories by the end of an archive's path without its extension and the
/// "pl_" of Platinum, and what to call the graphics.
const SHELVES: [(&str, &str, &str); 105] = [
    ("pokegra", "Pokémon-Sprites", ""),
    ("otherpoke", "Pokémon-Sprites · Formen", "Form"),
    ("poke_icon", "Pokémon-Icons", ""),
    ("pokefoot", "Pokémon-Fußabdrücke", ""),
    ("trfgra", "Trainer", ""),
    ("trbgra", "Trainer (Rückseite)", ""),
    ("item_icon", "Items", ""),
    ("mmodel", "Overworld-Sprites", ""),
    ("fldeff", "Effekte · Feld", ""),
    ("hiden_effect", "Effekte · Feld", ""),
    ("field_cutin", "Effekte · Feld", "Einblendung"),
    ("bm_anime", "Gebäude & Objekte", ""),
    ("areabm_texset", "Gebäude-Texturen", ""),
    ("map_tex_set", "Karten-Texturen", "Karte"),
    ("fldtanime", "Karten-Texturen", "Bewegter Boden"),
    ("weather_sys", "Effekte · Wetter", "Wetter"),
    ("wechar", "Effekte · Attacken", "Effekt"),
    ("waza_oshie_gra", "Overlay · Menüs", "Attacken-Erinnerung"),
    ("cb_data", "Overlay · Ballkapseln", "Kapsel"),
    ("batt_bg", "Overlay · Kampf", "Kampf"),
    ("batt_obj", "Overlay · Kampf", "Anzeige"),
    ("b_bag_gra", "Overlay · Kampf", "Beutel"),
    ("b_plist_gra", "Overlay · Kampf", "Team"),
    ("battle_win", "Overlay · Kampf", "Fenster"),
    ("vs_demo_gra", "Kampfübergänge", "Einleitung"),
    ("field_encounteffect", "Kampfübergänge", "Übergang"),
    ("area_win_gra", "Overlay · Fenster & Schrift", "Ortsschild"),
    ("dp_areawindow", "Overlay · Fenster & Schrift", "Ortsschild"),
    ("field_board", "Overlay · Fenster & Schrift", "Schild"),
    ("winframe", "Overlay · Fenster & Schrift", "Rahmen"),
    ("font", "Overlay · Fenster & Schrift", "Schrift"),
    ("nfont", "Overlay · Fenster & Schrift", "Schrift"),
    ("touch_subwindow", "Overlay · Fenster & Schrift", "Fenster unten"),
    ("bag_gra", "Overlay · Menüs", "Beutel"),
    ("plist_gra", "Overlay · Menüs", "Team"),
    ("pst_gra", "Overlay · Menüs", "Bericht"),
    ("menu_gra", "Overlay · Menüs", "Menü"),
    ("config_gra", "Overlay · Menüs", "Optionen"),
    ("shop_gra", "Overlay · Menüs", "Laden"),
    ("namein", "Overlay · Menüs", "Namenseingabe"),
    ("trainer_case", "Overlay · Menüs", "Trainerpass"),
    ("f_note_gra", "Overlay · Menüs", "Reisebericht"),
    ("tmap_gra", "Overlay · Menüs", "Stadtkarte"),
    ("record", "Overlay · Menüs", "Statistik"),
    ("ranking", "Overlay · Menüs", "Rangliste"),
    ("batt_rec_gra", "Overlay · Menüs", "Kampfrekorder"),
    ("fld_comact", "Overlay · Menüs", "Begleiter"),
    ("library_tv", "Overlay · Menüs", "Fernseher"),
    ("pmsi", "Overlay · Menüs", "Kurznachricht"),
    ("poru_gra", "Overlay · Knurspe", "Knurspe"),
    ("poruact", "Overlay · Knurspe", "Füttern"),
    ("porudemo", "Overlay · Knurspe", "Szene"),
    ("nutmixer", "Overlay · Knurspe", "Mixer"),
    ("box", "Overlay · PC-Boxen", "Box"),
    ("poketch", "Overlay · Pokétch", "Pokétch"),
    ("zukan", "Overlay · Pokédex", "Pokédex"),
    ("mail_gra", "Overlay · Briefe", "Brief"),
    ("syoujyou", "Overlay · Urkunden", "Urkunde"),
    ("dendou_demo", "Overlay · Ruhmeshalle", "Szene"),
    ("dendou_pc", "Overlay · Ruhmeshalle", "PC"),
    ("contest_bg", "Overlay · Wettbewerb", "Bühne"),
    ("contest_obj", "Overlay · Wettbewerb", "Objekt"),
    ("imageclip", "Overlay · Wettbewerb", "Accessoire"),
    ("footprint_board", "Overlay · Menüs", "Fußspuren"),
    ("frontier_bg", "Overlay · Kampfzone", "Hintergrund"),
    ("frontier_obj", "Overlay · Kampfzone", "Objekt"),
    ("btower", "Overlay · Kampfzone", "Kampfturm"),
    ("codein_gra", "Overlay · Funk & WLAN", "Codeeingabe"),
    ("email_gra", "Overlay · Funk & WLAN", "E-Mail"),
    ("mystery", "Overlay · Funk & WLAN", "Geheimgeschehen"),
    ("mysign", "Overlay · Funk & WLAN", "Unterschrift"),
    ("oekaki", "Overlay · Funk & WLAN", "Zeichnen"),
    ("unionroom", "Overlay · Funk & WLAN", "Kontaktebene"),
    ("unionobj2d_onlyfront", "Overlay · Funk & WLAN", "Figur"),
    ("wifi2dchar", "Overlay · Funk & WLAN", "Figur"),
    ("wifi_unionobj", "Overlay · Funk & WLAN", "Figur"),
    ("wifinote", "Overlay · Funk & WLAN", "Freundesliste"),
    ("wifip2pmatch", "Overlay · Funk & WLAN", "Treffpunkt"),
    ("wifi_lobby", "Overlay · Funk & WLAN", "Plaza"),
    ("wifi_lobby_other", "Overlay · Funk & WLAN", "Plaza"),
    ("lobby_news", "Overlay · Funk & WLAN", "Neuigkeiten"),
    ("wlmngm_tool", "Overlay · Funk & WLAN", "Minispiel"),
    ("worldtimer", "Overlay · Funk & WLAN", "Weltuhr"),
    ("worldtrade", "Overlay · Funk & WLAN", "GTS"),
    ("tradelist", "Overlay · Funk & WLAN", "Tauschliste"),
    ("wifi_earth", "Overlay · Funk & WLAN", "Globus"),
    ("ntag_gra", "Overlay · Untergrund", "Flagge"),
    ("tw_arc_etc", "Zwischensequenzen", "Zerrwelt"),
    ("ug_anim", "Overlay · Untergrund", "Animation"),
    ("ug_fossil", "Overlay · Untergrund", "Ausgrabung"),
    ("ug_parts", "Overlay · Untergrund", "Fund"),
    ("ug_radar", "Overlay · Untergrund", "Radar"),
    ("underg_radar", "Overlay · Untergrund", "Radar"),
    ("ug_trap", "Overlay · Untergrund", "Falle"),
    ("ugeffect_obj_graphic", "Overlay · Untergrund", "Effekt"),
    ("balloon_gra", "Minispiele", "Ballons"),
    ("balance_ball_gra", "Minispiele", "Balancieren"),
    ("bucket", "Minispiele", "Kübel"),
    ("guru2", "Minispiele", "Karussell"),
    ("manene", "Minispiele", "Pantimimi"),
    ("scratch", "Minispiele", "Rubbellos"),
    ("slot", "Minispiele", "Einarmiger Bandit"),
    ("demo_trade", "Effekte · Tausch & Entwicklung", "Tausch"),
    ("egg_data", "Effekte · Tausch & Entwicklung", "Ei"),
    ("ev_pokeselect", "Zwischensequenzen", "Starter-Auswahl"),
];

/// Archives with scenes, for models as well
const SCENES: [(&str, &str, &str); 9] = [
    ("demo_tengan_gra", "Zwischensequenzen", "Kraterberg"),
    ("demo_climax", "Zwischensequenzen", "Finale"),
    ("ship_demo", "Zwischensequenzen", "Schiff"),
    ("intro", "Titelbild & Intro", "Vorgeschichte"),
    ("intro_tv", "Titelbild & Intro", "Fernseher"),
    ("op_demo", "Titelbild & Intro", "Vorspann"),
    ("opening", "Titelbild & Intro", "Vorspann"),
    ("titledemo", "Titelbild & Intro", "Titelbild"),
    ("ending", "Titelbild & Intro", "Abspann"),
];

/// Pokémon with several forms, in the order of their archive: number of the
/// species, forms, pictures per form, and whether the forms share one side
/// after the other instead of having both sides next to each other
const FORMS: [(usize, usize, usize, bool); 13] = [
    (386, 4, 2, false),
    (201, 28, 2, false),
    (351, 4, 2, true),
    (412, 3, 2, false),
    (413, 3, 2, false),
    (422, 2, 2, true),
    (423, 2, 2, true),
    (421, 2, 2, true),
    (493, 18, 2, false),
    // Egg and Manaphy's egg
    (0, 2, 1, false),
    (492, 2, 2, false),
    (479, 6, 2, false),
    (487, 2, 2, false),
];
/// HeartGold and SoulSilver add the Pichu with the notched ear.
const PICHU: (usize, usize, usize, bool) = (172, 2, 2, false);

#[derive(Default)]
pub struct Names {
    pub species: Vec<String>,
    pub moves: Vec<String>,
    /// Item graphic -> palette and name
    items: HashMap<usize, (usize, String)>,
    classes: Vec<String>,
    /// Color bank per icon
    icons: Vec<u8>,
    /// Archives with the sprites of several forms, their first palette and the
    /// first file behind the palettes
    forms: Vec<(String, usize, usize)>,
    /// Archives of Diamond and Pearl that the game carries along without use
    leftovers: Vec<String>,
    /// Files per trainer from the front and from behind; the last one or, in
    /// Diamond and Pearl, the first one is the still picture.
    trainer_stride: usize,
}

/// Name of an archive without folders, extension and "pl_"
fn stem(role: &str) -> &str {
    let file = role.rsplit('/').next().unwrap_or(role);
    let file = file.split('.').next().unwrap_or(file);
    file.strip_prefix("pl_").unwrap_or(file)
}

/// Category of an archive and what to call its graphics
pub fn shelf(role: &str) -> Option<(&'static str, &'static str)> {
    let stem = stem(role);
    if role.starts_with("?") {
        return Some(roles::new(role, true).unwrap_or(("Overlay · Weitere", "")));
    }
    let old = role.starts_with("pbr/");
    let found = SHELVES.iter().chain(&SCENES).find(|s| s.0 == stem).map(|s| (s.1, s.2));
    // Copies for the connection with the Wii game
    if old && stem == "pokegra" { Some(("Pokémon-Sprites (Battle Revolution)", "")) } else { found }
}

/// Category of the models in an archive. Those of the menus are few enough to
/// share one.
pub fn model_group(role: &str) -> Option<&'static str> {
    if role.starts_with("?") && roles::new(role, true).is_none() {
        return None;
    }
    match stem(role) {
        "land_data" => Some("Karten"),
        "build_model" => Some("Gebäude & Objekte"),
        "build_model_room" => Some("Gebäude & Objekte (innen)"),
        "mmodel" => Some("Overworld-Sprites"),
        s => match shelf(role)?.0 {
            g if g.starts_with("Overlay · ") => Some("Menü-Szenen"),
            "Effekte · Feld" => Some("Feld-Effekte"),
            _ if s == "bm_anime" => None,
            g => Some(g),
        },
    }
}

impl Names {
    pub fn read(rom: &Rom) -> Self {
        let archive = |role: &str| narc(rom.data(rom.find_role(role)?)).ok();
        let texts = archive("msgdata/pl_msg.narc").or_else(|| archive("msgdata/msg.narc")).unwrap_or_default();
        let texts: Vec<Vec<String>> = texts.iter().filter_map(|m| lines(m).ok()).collect();
        let find = |at: usize, least: usize, words: &[&str]| -> Vec<String> {
            let fits = |l: &&Vec<String>| l.len() >= least && l.get(at).is_some_and(|w| words.contains(&w.as_str()));
            texts.iter().find(fits).cloned().unwrap_or_default()
        };
        let front = archive("poketool/trgra/trfgra.narc").unwrap_or_default();
        let is = |d: &&[u8], magic: &[u8]| d.starts_with(magic);
        let forms = rom.files.iter().enumerate().filter(|(_, f)| stem(&f.role) == "otherpoke").filter_map(|(i, f)| {
            let list = narc(rom.data(i)).ok()?;
            let first = list.iter().position(|m| is(m, b"RLCN"))?;
            let end = first + list[first..].iter().position(|m| is(m, b"RGCN"))?;
            Some((f.role.clone(), first, end))
        });
        // Platinum has its own version of many files next to the old one.
        let newer = |role: &str| {
            let (dir, file) = role.rsplit_once('/')?;
            rom.find_role(&format!("{dir}/pl_{file}"))
        };
        let old = rom.files.iter().filter(|f| newer(&f.role).is_some()).map(|f| f.role.clone());
        let species = find(1, 490, &["BISASAM", "BULBASAUR", "BULBIZARRE", "Bisasam", "Bulbasaur", "Bulbizarre"]);
        let mut out = Self {
            species: species.iter().map(|n| capitalized(n)).collect(),
            moves: find(1, 460, &["Pfund", "Pound", "Écras’Face"]),
            classes: find(2, 60, &["Teenager", "Youngster", "Gamin"]),
            forms: forms.collect(),
            leftovers: if rom.code.starts_with("IPK") || rom.code.starts_with("IPG") { vec!["poketool/icongra/poke_icon.narc".into()] } else { old.collect() },
            trainer_stride: if front.get(2).is_some_and(|m| m.starts_with(b"RGCN")) { 2 } else { 5 },
            ..Self::default()
        };
        let Ok(program) = rom.program() else { return out };
        if let Some(at) = program.windows(ICON_BANKS.len()).position(|w| w == ICON_BANKS) {
            out.icons = program[at..].iter().copied().take(560).collect();
        }
        let names = find(1, 400, &["Meisterball", "Master Ball"]);
        let icons = archive("itemtool/itemdata/item_icon.narc").unwrap_or_default();
        let kind = |i: usize, magic: &[u8]| icons.get(i).is_some_and(|m| m.starts_with(magic) || m.get(5..9) == Some(magic));
        // Each item has four numbers: its data, graphic, palette and the one in older games.
        let table = item_table(&program, names.len(), 8, |g, p| kind(g, b"RGCN") && kind(p, b"RLCN"));
        for (i, (graphic, palette)) in table.into_iter().enumerate().skip(1) {
            let Some(name) = names.get(i).filter(|n| readable(n)) else { continue };
            let more = &mut out.items.entry(graphic).or_insert_with(|| (palette, format!("{i:03} {name}"))).1;
            // Items with the same picture, such as machines
            if !more.ends_with(name.as_str()) && !more.ends_with('…') {
                *more += " …";
            }
        }
        out
    }

    pub fn entry(&self, path: &str, role: &str, k: usize) -> Entry {
        let (mut group, label) = shelf(role).unwrap_or(("", ""));
        if self.leftovers.iter().any(|l| l == role) {
            group = if group == "Pokémon-Sprites" { "Pokémon-Sprites (Diamant & Perl)" } else { "Weitere Reste aus Diamant & Perl" };
        }
        let still = Some(Layout::Scrambled);
        let (name, look) = match stem(role) {
            "pokegra" => {
                let (id, slot) = (k / SPRITE_STRIDE, k % SPRITE_STRIDE);
                let side = if slot < 2 { "hinten" } else { "vorne" };
                let sex = if slot % 2 == 0 { " ♀" } else { "" };
                (Some(format!("{} – {side}{sex}", self.pokemon(id))), still.map(|l| (Colors::Pair(id * SPRITE_STRIDE + 4), l)))
            }
            "otherpoke" => match self.forms.iter().find(|f| f.0 == role).and_then(|f| form(&self.species, f.1, f.2, k)) {
                Some((name, palette, shiny)) => {
                    let colors = if shiny { Colors::Pair(palette) } else { Colors::Bank(palette, 0) };
                    (Some(name), still.map(|l| (colors, l)))
                }
                None => (None, None),
            },
            "trfgra" | "trbgra" => {
                let (id, slot) = (k / self.trainer_stride, k % self.trainer_stride);
                let class = self.classes.get(id).filter(|_| stem(role) == "trfgra");
                let name = format!("{id:03} {}", class.map_or("Trainer", String::as_str));
                let palette = Colors::Bank(id * self.trainer_stride + 1, 0);
                match slot {
                    0 if self.trainer_stride == 5 => (Some(name), None),
                    0 => (Some(name), still.map(|l| (palette, l))),
                    _ => (Some(format!("{name} (Standbild)")), still.map(|l| (palette, l))),
                }
            }
            "poke_icon" if k >= FIRST_ICON => {
                let id = k - FIRST_ICON;
                let bank = self.icons.get(id).copied().unwrap_or(0);
                (Some(self.pokemon(id)), Some((Colors::Bank(0, bank), Layout::Rows)))
            }
            "item_icon" => match self.items.get(&k) {
                Some((palette, name)) => (Some(name.clone()), Some((Colors::Bank(*palette, 0), Layout::Rows))),
                None => (Some(format!("Weitere Grafik {k:04}")), None),
            },
            "pokefoot" if k >= FIRST_FOOTPRINT => (Some(self.pokemon(k + 1 - FIRST_FOOTPRINT)), None),
            _ => (None, None),
        };
        let name = name.unwrap_or_else(|| match label {
            "" => format!("Grafik {} · {k:04}", path.trim_end_matches(".narc")),
            l => format!("{l} {k:04}"),
        });
        Entry { group: group.into(), name, look }
    }

    fn pokemon(&self, id: usize) -> String {
        pokemon(&self.species, id)
    }
}

fn pokemon(species: &[String], id: usize) -> String {
    match (id, species.get(id).filter(|n| readable(n))) {
        (0, _) => "000 Unbekannt".into(),
        (494, _) => "494 Ei".into(),
        (1..494, Some(n)) => format!("{id:03} {n}"),
        _ => format!("{id:03} Form"),
    }
}

/// Name and palette of a picture of a Pokémon with several forms, and whether
/// the next palette is the shiny one. `palettes` is the first of them, `end`
/// the first file behind them.
fn form(species: &[String], palettes: usize, end: usize, k: usize) -> Option<(String, usize, bool)> {
    match k.checked_sub(end) {
        Some(0) => return Some(("Delegator – hinten".into(), end + 2, false)),
        Some(1) => return Some(("Delegator – vorne".into(), end + 2, false)),
        Some(3) => return Some(("Schatten".into(), end + 4, false)),
        Some(_) => return None,
        None if k >= palettes => return None,
        None => {}
    }
    let (mut first, mut palette) = (0, palettes);
    // Diamond and Pearl lack the last three.
    let count: usize = FORMS.iter().map(|f| f.1 * f.2).sum();
    let last = if palettes >= count { FORMS.len() } else { FORMS.len() - 3 };
    for (id, forms, sides, apart) in FORMS[..last].iter().chain([&PICHU]).copied() {
        let pictures = forms * sides;
        if k >= first + pictures {
            first += pictures;
            // Deoxys and Unown have the same colors in every form.
            palette += match id {
                386 | 201 => 2,
                0 => forms,
                _ => 2 * forms,
            };
            continue;
        }
        let i = k - first;
        let (form, front) = if apart { (i % forms, i / forms == 1) } else { (i / sides, i % sides == 1) };
        if id == 0 {
            return Some((["Ei", "Ei von Manaphy"][form].into(), palette + form, false));
        }
        let side = if front { "vorne" } else { "hinten" };
        let name = format!("{} · Form {} – {side}", pokemon(species, id), form + 1);
        // Castform and Cherrim list all normal palettes before the shiny ones.
        return Some(match id {
            351 | 421 => (name, palette + form, false),
            386 | 201 => (name, palette, true),
            _ => (name, palette + 2 * form, true),
        });
    }
    None
}

/// "BISASAM" -> "Bisasam", "PORYGON-Z" -> "Porygon-Z"
fn capitalized(name: &str) -> String {
    let mut start = true;
    name.chars()
        .flat_map(|c| {
            let list: Vec<char> = if start { vec![c] } else { c.to_lowercase().collect() };
            start = !c.is_alphabetic() && c != '’' && c != '\'';
            list
        })
        .collect()
}

/// Start of the table with the banks of the Pokémon icons
const ICON_BANKS: [u8; 17] = [0, 1, 1, 1, 0, 0, 0, 0, 2, 2, 1, 1, 0, 1, 2, 2, 0];

/// Message files of the fourth generation: other encryption and characters
/// than later ones
pub fn lines(d: &[u8]) -> Result<Vec<String>> {
    let (count, seed) = (d.u16_at(0)? as usize, d.u16_at(2)? as u32);
    if count == 0 {
        bail!("no texts");
    }
    (0..count)
        .map(|i| {
            let n = i as u32 + 1;
            let key = seed.wrapping_mul(0x2FD).wrapping_mul(n) & 0xFFFF;
            let key = key | key << 16;
            let (at, len) = ((d.u32_at(4 + 8 * i)? ^ key) as usize, (d.u32_at(8 + 8 * i)? ^ key) as usize);
            let mut key = 0x91BD3u32.wrapping_mul(n) as u16;
            let mut out = String::new();
            for c in 0..len.min(d.len()) {
                let v = d.u16_at(at + 2 * c)? ^ key;
                key = key.wrapping_add(0x493D);
                match v {
                    0xFFFF => break,
                    // Variables with their arguments
                    0xFFFE => out.push('\u{FFFD}'),
                    0xE000 | 0x25BC | 0x25BD => out.push(' '),
                    // Signs for "Pokémon"
                    0x1E0 => out.push_str("PK"),
                    0x1E1 => out.push_str("MN"),
                    v => out.push(character(v)),
                }
            }
            Ok(out)
        })
        .collect()
}

fn character(v: u16) -> char {
    const SIGNS: &str = "¡¿!?,.…·/‘’“”„«»()♂♀+-*#=&~:;";
    let from = |start: char, i: u16| char::from_u32(start as u32 + i as u32).unwrap_or('\u{FFFD}');
    match v {
        0x121..=0x12A => from('0', v - 0x121),
        0x12B..=0x144 => from('A', v - 0x12B),
        0x145..=0x15E => from('a', v - 0x145),
        // Accents in the usual order
        0x15F..=0x19E => from('À', v - 0x15F),
        0x19F => 'Œ',
        0x1A0 => 'œ',
        0x1A9..=0x1C5 => SIGNS.chars().nth((v - 0x1A9) as usize).unwrap_or('\u{FFFD}'),
        0x1DE => ' ',
        0x1D2 => '%',
        _ => '\u{FFFD}',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encrypts like the game
    fn file(texts: &[&[u16]]) -> Vec<u8> {
        let (count, seed) = (texts.len() as u32, 0x1234u32);
        let mut out: Vec<u8> = [count as u16, seed as u16].iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut at = 4 + 8 * count;
        for (n, t) in (1..).zip(texts) {
            let key = seed.wrapping_mul(0x2FD).wrapping_mul(n) & 0xFFFF;
            [at, t.len() as u32].iter().for_each(|v| out.extend((v ^ (key | key << 16)).to_le_bytes()));
            at += 2 * t.len() as u32;
        }
        for (n, t) in (1u32..).zip(texts) {
            let mut key = 0x91BD3u32.wrapping_mul(n) as u16;
            for v in *t {
                out.extend((v ^ key).to_le_bytes());
                key = key.wrapping_add(0x493D);
            }
        }
        out
    }

    #[test]
    fn texts_are_decrypted() {
        let d = file(&[&[0x12B, 0x163, 0x1AB, 0xFFFF], &[0x121, 0x1DE, 0x145, 0x1BB, 0xFFFF, 9]]);
        assert_eq!(lines(&d).unwrap(), ["AÄ!", "0 a♂"]);
        assert!(lines(&d[..20]).is_err() && lines(&[]).is_err());
    }

    #[test]
    fn every_picture_of_a_form_has_its_palette() {
        let species: Vec<String> = (0..494).map(|i| format!("P{i}")).collect();
        let f = |k| form(&species, 154, 248, k);
        assert_eq!(f(0), Some(("386 P386 · Form 1 – hinten".into(), 154, true)));
        assert_eq!(f(9), Some(("201 P201 · Form 1 – vorne".into(), 154 + 2, true)));
        // Weather Pokémon: all from behind, then all from the front
        assert_eq!(f(69).map(|f| f.0), Some("351 P351 · Form 2 – vorne".into()));
        assert_eq!(f(132), Some(("Ei".into(), 154 + 2 + 2 + 8 + 12 + 8 + 4 + 36, false)));
        assert_eq!(f(153).map(|f| f.0), Some("487 P487 · Form 2 – vorne".into()));
        assert_eq!((f(154), f(249).map(|f| f.1)), (None, Some(250)));
        // Diamond and Pearl lack the last three.
        let f = |k| form(&species, 134, 208, k);
        assert!(f(133).is_some() && f(134).is_none());
        assert_eq!(["PORYGON-Z", "MR. MIME", "NIDORAN♀"].map(capitalized), ["Porygon-Z", "Mr. Mime", "Nidoran♀"]);
    }

    #[test]
    fn archives_are_known_by_name() {
        assert_eq!(shelf("resource/ger/bag/pl_bag_gra.narc"), Some(("Overlay · Menüs", "Beutel")));
        assert_eq!(shelf("resource/eng/bag/bag_gra.narc"), shelf("resource/ger/bag/pl_bag_gra.narc"));
        assert_eq!(model_group("fielddata/land_data/land_data.narc"), Some("Karten"));
        assert_eq!(model_group("graphic/worldtimer.narc"), Some("Menü-Szenen"));
        assert_eq!(shelf("?a/1/4/7"), Some(("Overlay · Pokécom", "Radio")));
        assert_eq!(model_group("?a/9/9/9"), None);
    }
}
