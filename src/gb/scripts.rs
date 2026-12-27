//! Scripts and texts, with the people and places they belong to.
//!
//! Gold, Silver and Crystal have a script language, which is translated.
//! Red, Blue and Yellow do the same in machine code. Only what can be told for
//! certain is read from it: texts, items, trainers and event flags.

use super::rom::{ANY, BANK, Rom};
use super::tables::{Index, item_id, pokemon_id};
use super::texts::{self, End};
use crate::bytes::Bytes;
use crate::gamedata::Dataset;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// "0B.4A3F", the usual way to write an address of these games
pub fn address(at: usize) -> String {
    format!("{:02X}.{:04X}", at / BANK, if at < BANK { at } else { at % BANK + BANK })
}

/// Where something is used: map, and person, sign or the like
type Users = Vec<(String, String)>;

pub struct Scripts {
    /// Places of the scripts to translate, with their users
    found: BTreeMap<usize, Users>,
    texts: BTreeMap<usize, (String, Users)>,
    /// Machine code of the first generation: finished records
    programs: BTreeMap<usize, (Value, Users)>,
    pub music_bank: usize,
    /// Number of the last ordinary figure
    pub sprites: usize,
    /// Routines of the first generation
    print_text: usize,
    give_item: usize,
    talk_to_trainer: HashSet<usize>,
    /// Address of the event flags
    events: usize,
    /// Crystal has one command more than Gold and Silver.
    crystal: bool,
    /// Goods of the shops of the second generation
    marts: Vec<Vec<u8>>,
    /// Maps that exist: "24.4"
    maps: HashSet<String>,
}

/// What an argument of a command is
#[derive(Clone, Copy, PartialEq)]
enum Arg {
    Byte(&'static str),
    Word(&'static str),
    /// Jump inside the script, and one into another script that returns
    Jump,
    Call,
    FarJump,
    FarCall,
    /// Pointers to text here and in any bank
    Text(&'static str),
    FarText,
    Movement,
    Item,
    Pokemon,
    Trainer,
    Map,
    Song,
    Event,
    Flag,
    Person(&'static str),
    Money,
    Coins,
    Standard,
    Mart,
    /// Pointer to other data or a routine in any bank
    Program(&'static str),
    /// More arguments follow if the last one is 1.
    TrainerOfGift,
}
use Arg::*;

/// All commands of Crystal: name, arguments, whether the script ends there
const COMMANDS: [(&str, &[Arg], bool); 170] = [
    ("scall", &[Call], false),
    ("farscall", &[FarCall], false),
    ("memcall", &[Word("memory")], false),
    ("sjump", &[Jump], true),
    ("farsjump", &[FarJump], true),
    ("memjump", &[Word("memory")], true),
    ("ifequal", &[Byte("value"), Jump], false),
    ("ifnotequal", &[Byte("value"), Jump], false),
    ("iffalse", &[Jump], false),
    ("iftrue", &[Jump], false),
    ("ifgreater", &[Byte("value"), Jump], false),
    ("ifless", &[Byte("value"), Jump], false),
    ("jumpstd", &[Standard], true),
    ("callstd", &[Standard], false),
    ("callasm", &[Program("program")], false),
    ("special", &[Word("special")], false),
    ("memcallasm", &[Word("memory")], false),
    ("checkmapscene", &[Map], false),
    ("setmapscene", &[Map, Byte("scene")], false),
    ("checkscene", &[], false),
    ("setscene", &[Byte("scene")], false),
    ("setval", &[Byte("value")], false),
    ("addval", &[Byte("value")], false),
    ("random", &[Byte("limit")], false),
    ("checkver", &[], false),
    ("readmem", &[Word("memory")], false),
    ("writemem", &[Word("memory")], false),
    ("loadmem", &[Word("memory"), Byte("value")], false),
    ("readvar", &[Byte("variable")], false),
    ("writevar", &[Byte("variable")], false),
    ("loadvar", &[Byte("variable"), Byte("value")], false),
    ("giveitem", &[Item, Byte("quantity")], false),
    ("takeitem", &[Item, Byte("quantity")], false),
    ("checkitem", &[Item], false),
    ("givemoney", &[Byte("account"), Money], false),
    ("takemoney", &[Byte("account"), Money], false),
    ("checkmoney", &[Byte("account"), Money], false),
    ("givecoins", &[Coins], false),
    ("takecoins", &[Coins], false),
    ("checkcoins", &[Coins], false),
    ("addcellnum", &[Byte("contact")], false),
    ("delcellnum", &[Byte("contact")], false),
    ("checkcellnum", &[Byte("contact")], false),
    ("checktime", &[Byte("times")], false),
    ("checkpoke", &[Pokemon], false),
    ("givepoke", &[Pokemon, Byte("level"), Item, TrainerOfGift], false),
    ("giveegg", &[Pokemon, Byte("level")], false),
    ("givepokemail", &[Word("mail")], false),
    ("checkpokemail", &[Word("mail")], false),
    ("checkevent", &[Event], false),
    ("clearevent", &[Event], false),
    ("setevent", &[Event], false),
    ("checkflag", &[Flag], false),
    ("clearflag", &[Flag], false),
    ("setflag", &[Flag], false),
    ("wildon", &[], false),
    ("wildoff", &[], false),
    ("xycompare", &[Word("table")], false),
    ("warpmod", &[Byte("warp"), Map], false),
    ("blackoutmod", &[Map], false),
    ("warp", &[Map, Byte("x"), Byte("y")], false),
    ("getmoney", &[Byte("buffer"), Byte("account")], false),
    ("getcoins", &[Byte("buffer")], false),
    ("getnum", &[Byte("buffer")], false),
    ("getmonname", &[Pokemon, Byte("buffer")], false),
    ("getitemname", &[Item, Byte("buffer")], false),
    ("getcurlandmarkname", &[Byte("buffer")], false),
    ("gettrainername", &[Trainer, Byte("buffer")], false),
    ("getstring", &[Text("text"), Byte("buffer")], false),
    ("itemnotify", &[], false),
    ("pocketisfull", &[], false),
    ("opentext", &[], false),
    ("refreshscreen", &[Byte("unused")], false),
    ("closetext", &[], false),
    ("writeunusedbyte", &[Byte("value")], false),
    ("farwritetext", &[FarText], false),
    ("writetext", &[Text("text")], false),
    ("repeattext", &[Byte("first"), Byte("second")], false),
    ("yesorno", &[], false),
    ("loadmenu", &[Word("menu")], false),
    ("closewindow", &[], false),
    ("jumptextfaceplayer", &[Text("text")], true),
    ("farjumptext", &[FarText], true),
    ("jumptext", &[Text("text")], true),
    ("waitbutton", &[], false),
    ("promptbutton", &[], false),
    ("pokepic", &[Pokemon], false),
    ("closepokepic", &[], false),
    ("_2dmenu", &[], false),
    ("verticalmenu", &[], false),
    ("loadpikachudata", &[], false),
    ("randomwildmon", &[], false),
    ("loadtemptrainer", &[], false),
    ("loadwildmon", &[Pokemon, Byte("level")], false),
    ("loadtrainer", &[Trainer], false),
    ("startbattle", &[], false),
    ("reloadmapafterbattle", &[], false),
    ("catchtutorial", &[Byte("kind")], false),
    ("trainertext", &[Byte("which")], false),
    ("trainerflagaction", &[Byte("action")], false),
    ("winlosstext", &[Text("win"), Text("loss")], false),
    ("scripttalkafter", &[], true),
    ("endifjustbattled", &[], false),
    ("checkjustbattled", &[], false),
    ("setlasttalked", &[Person("person")], false),
    ("applymovement", &[Person("person"), Movement], false),
    ("applymovementlasttalked", &[Movement], false),
    ("faceplayer", &[], false),
    ("faceobject", &[Person("person"), Person("towards")], false),
    ("variablesprite", &[Byte("variable"), Byte("sprite")], false),
    ("disappear", &[Person("person")], false),
    ("appear", &[Person("person")], false),
    ("follow", &[Person("leader"), Person("follower")], false),
    ("stopfollow", &[], false),
    ("moveobject", &[Person("person"), Byte("x"), Byte("y")], false),
    ("writeobjectxy", &[Person("person")], false),
    ("loademote", &[Byte("emote")], false),
    ("showemote", &[Byte("emote"), Person("person"), Byte("time")], false),
    ("turnobject", &[Person("person"), Byte("facing")], false),
    ("follownotexact", &[Person("leader"), Person("follower")], false),
    ("earthquake", &[Byte("strength")], false),
    ("changemapblocks", &[Program("blocks")], false),
    ("changeblock", &[Byte("x"), Byte("y"), Byte("block")], false),
    ("reloadmap", &[], false),
    ("reloadmappart", &[], false),
    ("writecmdqueue", &[Word("queue")], false),
    ("delcmdqueue", &[Byte("queue")], false),
    ("playmusic", &[Song], false),
    ("encountermusic", &[], false),
    ("musicfadeout", &[Song, Byte("time")], false),
    ("playmapmusic", &[], false),
    ("dontrestartmapmusic", &[], false),
    ("cry", &[Word("pokemon_number")], false),
    ("playsound", &[Word("sound")], false),
    ("waitsfx", &[], false),
    ("warpsound", &[], false),
    ("specialsound", &[], false),
    ("autoinput", &[Program("input")], false),
    ("newloadmap", &[Byte("method")], false),
    ("pause", &[Byte("time")], false),
    ("deactivatefacing", &[Byte("time")], false),
    ("sdefer", &[Call], false),
    ("warpcheck", &[], false),
    ("stopandsjump", &[Jump], true),
    ("endcallback", &[], true),
    ("end", &[], true),
    ("reloadend", &[Byte("method")], true),
    ("endall", &[], true),
    ("pokemart", &[Byte("kind"), Mart], false),
    ("elevator", &[Word("floors")], false),
    ("trade", &[Byte("trade")], false),
    ("askforphonenumber", &[Byte("contact")], false),
    ("phonecall", &[Text("caller")], false),
    ("hangup", &[], false),
    ("describedecoration", &[Byte("decoration")], true),
    ("fruittree", &[Byte("tree")], true),
    ("specialphonecall", &[Word("call")], false),
    ("checkphonecall", &[], false),
    ("verbosegiveitem", &[Item, Byte("quantity")], false),
    ("verbosegiveitemvar", &[Item, Byte("variable")], false),
    ("swarm", &[Byte("kind"), Map], false),
    ("halloffame", &[], true),
    ("credits", &[], true),
    ("warpfacing", &[Byte("facing"), Map, Byte("x"), Byte("y")], false),
    ("battletowertext", &[Byte("which")], false),
    ("getlandmarkname", &[Byte("landmark"), Byte("buffer")], false),
    ("gettrainerclassname", &[Byte("class"), Byte("buffer")], false),
    ("getname", &[Byte("kind"), Byte("number"), Byte("buffer")], false),
    ("wait", &[Byte("time")], false),
    ("checksave", &[], false),
];

/// Number of the command that Gold and Silver lack
const FAR_JUMP_TEXT: usize = 0x52;

/// Scripts all maps share, by number
const STANDARD: [&str; 52] = [
    "pokecenter_nurse", "difficult_bookshelf", "picture_bookshelf", "magazine_bookshelf", "team_rocket_oath", "incense_burner",
    "merchandise_shelf", "town_map", "window", "tv", "home_page", "radio_1", "radio_2", "trash_can", "strength_boulder", "smash_rock",
    "pokecenter_sign", "mart_sign", "goldenrod_rockets", "radio_tower_rockets", "elevator_button", "day_to_text",
    "bug_contest_results_warp", "bug_contest_results", "initialize_events", "ask_number_1_male", "ask_number_2_male",
    "registered_number_male", "number_accepted_male", "number_declined_male", "phone_full_male", "rematch_male", "gift_male",
    "pack_full_male", "rematch_gift_male", "ask_number_1_female", "ask_number_2_female", "registered_number_female",
    "number_accepted_female", "number_declined_female", "phone_full_female", "rematch_female", "gift_female", "pack_full_female",
    "rematch_gift_female", "gym_statue_1", "gym_statue_2", "receive_item", "receive_togepi_egg", "pc_script",
    "game_corner_coin_vendor", "happiness_check",
];

/// Steps of a movement with a direction each, by their first number
const STEPS: [(u8, &str); 14] = [
    (0x00, "turn_head"), (0x04, "turn_step"), (0x08, "slow_step"), (0x0C, "step"), (0x10, "big_step"), (0x14, "slow_slide_step"),
    (0x18, "slide_step"), (0x1C, "fast_slide_step"), (0x20, "turn_away"), (0x24, "turn_in"), (0x28, "turn_waterfall"),
    (0x2C, "slow_jump_step"), (0x30, "jump_step"), (0x34, "fast_jump_step"),
];

impl Scripts {
    pub fn new(rom: &Rom, maps: HashSet<String>) -> Self {
        let d = &rom.data;
        let mut out = Self {
            found: BTreeMap::new(), texts: BTreeMap::new(), programs: BTreeMap::new(), music_bank: 0x3A,
            sprites: 0, print_text: 0, give_item: 0, talk_to_trainer: HashSet::new(), events: 0,
            crystal: rom.title.starts_with("PM_CRYSTAL"), marts: Vec::new(), maps,
        };
        if rom.second {
            out.sprites = if out.crystal { 102 } else { 95 };
            out.marts = marts(rom);
            return out;
        }
        // The routine that is most often called with a text shows it.
        let most = |pattern: &[i16], target: usize, valid: &dyn Fn(usize) -> bool| -> usize {
            let mut votes: HashMap<usize, usize> = HashMap::new();
            for at in rom.find_all(pattern).into_iter().filter(|a| valid(*a)) {
                *votes.entry(d.u16_at(at + target).unwrap_or(0) as usize).or_default() += 1;
            }
            votes.into_iter().max_by_key(|v| (v.1, v.0)).map_or(0, |v| v.0)
        };
        let far_text = |at: usize| rom.pointer(at + 1).is_some_and(|p| rom.byte(rom.at(at / BANK, p)) == Some(0x17));
        out.print_text = most(&[0x21, ANY, ANY, 0xCD], 4, &far_text);
        // ld bc, item and quantity / call / jr nc: the bag is full
        out.give_item = most(&[0x01, ANY, ANY, 0xCD, ANY, ANY, 0x30], 4, &|_| true);
        // Text of a trainer: his data, and the routine for the talk
        out.talk_to_trainer.insert(most(&[0x08, 0x21, ANY, ANY, 0xCD, ANY, ANY, 0xC3], 5, &|_| true));
        // The flags have a fixed distance to the number of the map.
        let map = rom.find(0..d.len(), &[0x21, ANY, ANY, 0xFA, ANY, ANY, 0x4F, 6, 0, 9, 9, 0x2A, 0x66, 0x6F, 0x2A, 0xEA]);
        out.events = map.and_then(|m| d.u16_at(m + 4).ok()).map_or(0, |m| m as usize + 0x3E9);
        out
    }

    /// Notes a text and returns its id.
    pub fn text(&mut self, rom: &Rom, at: usize, place: &str, who: &str) -> Value {
        if !self.texts.contains_key(&at) {
            let (text, end) = texts::dialog(rom, at);
            if end == End::Broken || text.trim().is_empty() {
                return Value::Null;
            }
            self.texts.insert(at, (text, Vec::new()));
        }
        let user = (place.to_owned(), who.to_owned());
        if let Some(t) = self.texts.get_mut(&at).filter(|t| !place.is_empty() && !t.1.contains(&user)) {
            t.1.push(user);
        }
        json!(format!("text/{}", address(at)))
    }

    /// Notes a script of the second generation and returns its id.
    pub fn second(&mut self, _rom: &Rom, at: usize, place: &str, who: &str) -> Value {
        let users = self.found.entry(at).or_default();
        let user = (place.to_owned(), who.to_owned());
        if !users.contains(&user) {
            users.push(user);
        }
        json!(format!("script/{}", address(at)))
    }

    /// First generation: what happens when somebody or something is talked to
    pub fn first(&mut self, rom: &Rom, at: usize, place: &str, who: &str, index: &Index) -> Value {
        let mut out = json!({});
        let first = rom.byte(at).unwrap_or(0x50);
        let service = match first {
            0xF5 => "vending_machine",
            0xF6 => "cable_club",
            0xF7 => "prize_vendor",
            0xF9 => "pokecenter_pc",
            0xFC => "players_pc",
            0xFD => "bills_pc",
            0xFE => "mart",
            0xFF => "pokecenter_nurse",
            _ => "",
        };
        if !service.is_empty() {
            out["service"] = json!(service);
            if first == 0xFE {
                let count = rom.byte(at + 1).unwrap_or(0) as usize;
                out["sells"] = rom.data.get(at + 2..at + 2 + count).unwrap_or(&[]).iter().map(|i| item_id(*i)).collect();
            }
            return out;
        }
        let (text, end, behind) = texts::read(rom, at);
        if end != End::Broken && !text.trim().is_empty() {
            out["text"] = self.text(rom, at, place, who);
        }
        if end == End::Program {
            // ld hl, data / call: a trainer with texts of his own
            let trainer = rom.data.get(behind..behind + 6).filter(|c| c[0] == 0x21 && c[3] == 0xCD);
            let trainer = trainer.filter(|c| self.talk_to_trainer.contains(&(u16::from_le_bytes([c[4], c[5]]) as usize)));
            if let Some(data) = trainer.and_then(|_| rom.pointer(behind + 1)).map(|p| rom.at(at / BANK, p)) {
                out["sight"] = json!(rom.byte(data + 1).unwrap_or(0) >> 4);
                let flag = rom.data.u16_at(data + 2).unwrap_or(0) as usize;
                out["event_beaten"] = self.event(flag, rom.byte(data).unwrap_or(0)).into();
                for (k, name) in ["text_before", "text_after", "text_beaten"].iter().enumerate() {
                    if let Some(p) = rom.pointer(data + 4 + 2 * k).map(|p| rom.at(at / BANK, p)) {
                        out[*name] = self.text(rom, p, place, who);
                    }
                }
            } else {
                out["script"] = self.program(rom, behind, place, who, index);
            }
        }
        out
    }

    fn event(&self, address: usize, bit: u8) -> Option<usize> {
        (self.events != 0 && (self.events..self.events + 0x140).contains(&address)).then(|| (address - self.events) * 8 + bit as usize % 8)
    }

    /// Notes machine code with what can be read from it, and returns its id.
    pub fn program(&mut self, rom: &Rom, at: usize, place: &str, who: &str, index: &Index) -> Value {
        let id = json!(format!("script/{}", address(at)));
        let user = (place.to_owned(), who.to_owned());
        if let Some(p) = self.programs.get_mut(&at) {
            if !p.1.contains(&user) {
                p.1.push(user);
            }
            return id;
        }
        self.programs.insert(at, (Value::Null, vec![user]));
        let bank = at / BANK;
        let byte = |a: usize| rom.byte(a).unwrap_or(0);
        let word = |a: usize| rom.data.u16_at(a).unwrap_or(0) as usize;
        let (mut texts, mut items, mut trainers, mut pokemon) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut set, mut cleared, mut checked) = (Vec::new(), Vec::new(), Vec::new());
        let mut open = vec![at];
        let mut seen = HashSet::new();
        // Last values loaded into registers, as far as they are known
        while let Some(mut pc) = open.pop() {
            let (mut hl, mut bc, mut a, mut opponent) = (None, None, None, None);
            while seen.len() < 1500 && pc / BANK == bank && seen.insert(pc) {
                let op = byte(pc);
                let size = length(op);
                let target = |p: usize| if p >= BANK { rom.at(bank, p) } else { p };
                match op {
                    0x21 => {
                        hl = Some(word(pc + 1));
                        // Texts in another bank start with a mark that cannot be mistaken.
                        if let Some(p) = rom.pointer(pc + 1).map(|p| rom.at(bank, p)).filter(|p| byte(*p) == 0x17) {
                            let t = self.text(rom, p, place, who);
                            if !t.is_null() {
                                texts.push(t);
                            }
                        }
                    }
                    0x01 => bc = Some(word(pc + 1)),
                    0x3E => a = Some(byte(pc + 1)),
                    // The opponent, then the number of his team
                    0xEA => {
                        let to = word(pc + 1);
                        if let Some(v) = a.filter(|_| to == self.events.wrapping_sub(0x6EE)) {
                            opponent = Some(v);
                            if v < 200 && index.number(v) > 0 {
                                pokemon.push(pokemon_id(index.number(v)));
                            }
                        } else if let (Some(o), Some(n)) = (opponent.filter(|o| *o > 200), a.filter(|n| *n > 0 && to == self.events.wrapping_sub(0x6EA))) {
                            trainers.push(json!(format!("trainer/{}/{n}", o - 200)));
                        }
                    }
                    0xCB => {
                        let bit = byte(pc + 1) >> 3 & 7;
                        let list = match byte(pc + 1) {
                            0x46..=0x7F if byte(pc + 1) & 7 == 6 => Some(&mut checked),
                            0x86..=0xBF if byte(pc + 1) & 7 == 6 => Some(&mut cleared),
                            0xC6..=0xFF if byte(pc + 1) & 7 == 6 => Some(&mut set),
                            _ => None,
                        };
                        if let (Some(list), Some(e)) = (list, hl.and_then(|h| self.event(h, bit))) {
                            list.push(e);
                        }
                    }
                    // ld a, (flags) / bit
                    0xFA if byte(pc + 3) == 0xCB && (0x40..0x80).contains(&byte(pc + 4)) && byte(pc + 4) & 7 == 7 => {
                        checked.extend(self.event(word(pc + 1), byte(pc + 4) >> 3 & 7));
                    }
                    0xCD | 0xC3 => {
                        let to = word(pc + 1);
                        if to == self.print_text {
                            if let Some(p) = hl.filter(|h| (BANK..2 * BANK).contains(h)) {
                                let t = self.text(rom, rom.at(bank, p), place, who);
                                if !t.is_null() {
                                    texts.push(t);
                                }
                            }
                        } else if to == self.give_item
                            && let Some(v) = bc
                        {
                            items.push(json!({"item": item_id((v >> 8) as u8), "quantity": v & 255}));
                        }
                    }
                    // Everything else that changes the value
                    0x0A | 0x1A | 0x2A | 0x3A | 0x3C | 0x3D | 0x78..=0x7F | 0x80..=0xB7 | 0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF0 | 0xF1 | 0xF6 | 0xFA => a = None,
                    _ => {}
                }
                // Both ways of a branch
                match op {
                    0x18 | 0x20 | 0x28 | 0x30 | 0x38 => open.push((pc + 2).wrapping_add_signed(byte(pc + 1) as i8 as isize)),
                    0xC2 | 0xCA | 0xD2 | 0xDA | 0xC3 => open.push(target(word(pc + 1))),
                    _ => {}
                }
                if matches!(op, 0x18 | 0xC3 | 0xC9 | 0xD9 | 0xE9) {
                    break;
                }
                pc += size;
            }
        }
        let tidy = |mut l: Vec<usize>| {
            l.sort();
            l.dedup();
            l
        };
        for list in [&mut texts, &mut items, &mut trainers, &mut pokemon] {
            let mut known = HashSet::new();
            list.retain(|v| known.insert(v.to_string()));
        }
        let value = json!({
            "language": "machine_code", "translated": false,
            "texts": texts, "gives_items": items, "starts_battles": trainers, "wild_pokemon": pokemon,
            "sets_events": tidy(set), "clears_events": tidy(cleared), "checks_events": tidy(checked),
        });
        if let Some(p) = self.programs.get_mut(&at) {
            p.0 = value;
        }
        id
    }

    /// Adds all texts that lie in another bank than what shows them, also
    /// those of battles and menus, which belong to no map.
    fn other_texts(&mut self, rom: &Rom) {
        let mark = if rom.second { 0x16 } else { 0x17 };
        for at in rom.find_all(&[mark, ANY, ANY, ANY, 0x50]) {
            let far = rom.pointer(at + 1).map(|p| rom.at(rom.byte(at + 3).unwrap_or(0) as usize, p));
            // They all start with the same command and consist of letters.
            let good = far.is_some_and(|f| rom.byte(f) == Some(0) && matches!(texts::read(rom, f), (t, End::Done, _) if t.len() > 1 && !t.contains('{') || t.contains("{PLAYER}")));
            if good {
                self.text(rom, at, "", "");
            }
        }
    }

    /// Writes the records.
    pub fn finish(mut self, rom: &Rom, out: &mut Dataset) {
        self.other_texts(rom);
        let programs = std::mem::take(&mut self.programs);
        for (at, (mut value, users)) in programs {
            value["used_by"] = used_by(&users);
            out.add("scripts", format!("script/{}", address(at)), title(&users, at, out), value);
        }
        self.write_texts(out);
    }

    fn write_texts(&mut self, out: &mut Dataset) {
        for (at, (text, users)) in std::mem::take(&mut self.texts) {
            let line = text.split('\n').next().unwrap_or_default().to_owned();
            out.add("texts", format!("text/{}", address(at)), line, json!({"text": text, "used_by": used_by(&users)}));
        }
    }

    /// The scripts of the second generation. Translating one can lead to more.
    pub fn translate(mut self, rom: &Rom, out: &mut Dataset) {
        let mut done = HashSet::new();
        let mut unknown = 0;
        while let Some((at, users)) = self.found.iter().find(|f| !done.contains(f.0)).map(|f| (*f.0, f.1.clone())) {
            done.insert(at);
            let (commands, broken) = self.script(rom, at, &users);
            unknown += usize::from(broken);
            let value = json!({"language": "script", "translated": !broken, "commands": commands});
            self.programs.insert(at, (value, Vec::new()));
        }
        if unknown > 0 {
            out.notes.push(format!("{unknown} Skripte enthalten Befehle, die nicht übersetzt werden konnten."));
        }
        // Users may have been added after the translation.
        for (at, users) in &self.found {
            if let Some(p) = self.programs.get_mut(at) {
                p.1 = users.clone();
            }
        }
        self.finish(rom, out);
    }

    /// Commands of a script in the order of their addresses
    fn script(&mut self, rom: &Rom, start: usize, users: &Users) -> (Vec<Value>, bool) {
        let bank = start / BANK;
        let (place, who) = users.first().cloned().unwrap_or_default();
        let mut commands: BTreeMap<usize, Value> = BTreeMap::new();
        let mut labels: HashSet<usize> = HashSet::new();
        let mut open = vec![start];
        let mut broken = false;
        while let Some(mut at) = open.pop() {
            while !commands.contains_key(&at) {
                let Some(op) = rom.byte(at).filter(|_| at / BANK == bank && commands.len() < 2000) else {
                    broken = true;
                    break;
                };
                // Gold and Silver lack one command, so all later ones have a lower number.
                let number = op as usize + usize::from(!self.crystal && op as usize >= FAR_JUMP_TEXT);
                let Some((name, args, last)) = COMMANDS.get(number).copied() else {
                    commands.insert(at, json!({"command": "unknown", "byte": op}));
                    broken = true;
                    break;
                };
                let mut v = Map::new();
                v.insert("command".into(), json!(name));
                let mut p = at + 1;
                for arg in args {
                    p += self.argument(rom, *arg, p, bank, (&place, &who), &mut v, &mut |to| {
                        labels.insert(to);
                        open.push(to);
                    });
                }
                commands.insert(at, Value::Object(v));
                if last {
                    break;
                }
                at = p;
            }
        }
        // Users of a script also use the texts in it.
        let list = commands.into_iter().map(|(at, mut v)| {
            if labels.contains(&at) {
                v["label"] = json!(address(at));
            }
            v
        });
        let list: Vec<Value> = list.collect();
        for (place, who) in users.iter().skip(1) {
            for t in list.iter().flat_map(|c| ["text", "win", "loss", "caller"].map(|k| c[k].as_str())).flatten() {
                if let Some(at) = parse(t) && self.texts.contains_key(&at) {
                    self.text(rom, at, place, who);
                }
            }
        }
        (list, broken)
    }

    /// Reads an argument into the fields of a command and returns its size.
    #[allow(clippy::too_many_arguments)]
    fn argument(
        &mut self, rom: &Rom, arg: Arg, p: usize, bank: usize, (place, who): (&str, &str), v: &mut Map<String, Value>, jump: &mut dyn FnMut(usize),
    ) -> usize {
        let byte = |k: usize| rom.byte(p + k).unwrap_or(0);
        let word = rom.data.u16_at(p).unwrap_or(0);
        let near = rom.pointer(p).map(|a| rom.at(bank, a));
        let far = rom.pointer(p + 1).map(|a| rom.at(byte(0) as usize, a)).filter(|a| *a < rom.data.len());
        let mut put = |name: &str, value: Value| _ = v.insert(name.into(), value);
        match arg {
            Byte(name) => {
                put(name, json!(byte(0)));
                1
            }
            Word(name) => {
                put(name, json!(word));
                2
            }
            Jump => {
                put("to", near.map_or(Value::Null, |a| json!(address(a))));
                near.into_iter().for_each(jump);
                2
            }
            Call => {
                put("script", near.map_or(Value::Null, |a| self.second(rom, a, place, who)));
                2
            }
            FarJump | FarCall => {
                put("script", far.map_or(Value::Null, |a| self.second(rom, a, place, who)));
                3
            }
            Text(name) => {
                put(name, near.map_or(Value::Null, |a| self.text(rom, a, place, who)));
                2
            }
            FarText => {
                put("text", far.map_or(Value::Null, |a| self.text(rom, a, place, who)));
                3
            }
            Movement => {
                put("movement", near.map_or(Value::Null, |a| movement(rom, a)));
                2
            }
            Item => {
                // 255 stands for an item chosen before.
                put("item", if byte(0) == 0xFF { json!("chosen") } else { item_id(byte(0)) });
                1
            }
            Pokemon => {
                put("pokemon", if byte(0) == 0 { json!("chosen") } else { pokemon_id(byte(0) as usize) });
                1
            }
            Trainer => {
                put("trainer", if byte(1) == 0 { json!({"class_number": byte(0), "number": 0}) } else { json!(format!("trainer/{}/{}", byte(0), byte(1))) });
                2
            }
            Map => {
                // Unused scripts name maps that do not exist.
                let key = format!("{}.{}", byte(0), byte(1));
                if self.maps.contains(&key) {
                    put("map", json!(format!("map/{key}")));
                } else {
                    put("map", Value::Null);
                    put("map_number", json!(key));
                }
                2
            }
            Song => {
                put("music", if word == 0 { json!("none") } else { json!(format!("music/{:x}/{word:x}", self.music_bank)) });
                2
            }
            Event => {
                put("event", json!(word));
                2
            }
            Flag => {
                put("flag", json!(word));
                2
            }
            Person(name) => {
                put(name, match byte(0) {
                    0 => json!("player"),
                    0xFE => json!("last_talked"),
                    n => json!(n),
                });
                1
            }
            Money => {
                put("money", json!((byte(0) as u32) << 16 | (byte(1) as u32) << 8 | byte(2) as u32));
                3
            }
            Coins => {
                put("coins", json!((byte(0) as u32) << 8 | byte(1) as u32));
                2
            }
            Standard => {
                put("standard_script", STANDARD.get(word as usize).map_or(json!(word), |n| json!(n)));
                2
            }
            Mart => {
                put("mart", json!(word));
                if let Some(m) = self.marts.get(word as usize) {
                    put("sells", m.iter().map(|i| item_id(*i)).collect());
                }
                2
            }
            Program(name) => {
                put(name, far.map_or(Value::Null, |a| json!(address(a))));
                3
            }
            TrainerOfGift => {
                put("from_trainer", json!(byte(0) == 1));
                if byte(0) == 1 { 5 } else { 1 }
            }
        }
    }
}

/// Back from "text/0B.4A3F"
fn parse(id: &str) -> Option<usize> {
    let (bank, address) = id.split_once('/')?.1.split_once('.')?;
    let (bank, address) = (usize::from_str_radix(bank, 16).ok()?, usize::from_str_radix(address, 16).ok()?);
    Some(if address < BANK { address } else { bank * BANK + address - BANK })
}

/// Goods of the shops: number, items, end mark
fn marts(rom: &Rom) -> Vec<Vec<u8>> {
    let d = &rom.data;
    let goods = |table: usize, i: usize| {
        let at = rom.follow(table, i)?;
        let count = d[at] as usize;
        let list = d.get(at + 1..at + 1 + count)?;
        ((1..=16).contains(&count) && d.get(at + 1 + count) == Some(&0xFF) && list.iter().all(|i| (1..0xFA).contains(i))).then(|| list.to_vec())
    };
    // The first shop follows right behind the table.
    let table = (BANK..d.len() - 128).find(|&t| {
        rom.pointer(t).is_some_and(|p| {
            let count = (p - BANK).wrapping_sub(t % BANK) / 2;
            (25..45).contains(&count) && (0..count).all(|i| goods(t, i).is_some())
        })
    });
    let Some(t) = table else { return Vec::new() };
    (0..45).map_while(|i| goods(t, i)).collect()
}

/// "step down", "step_sleep 8"
fn movement(rom: &Rom, mut at: usize) -> Value {
    let mut out = Vec::new();
    while out.len() < 200 {
        let Some(b) = rom.byte(at) else { break };
        at += 1;
        match b {
            0x47 => break,
            0..0x38 => {
                let name = STEPS.iter().rev().find(|s| s.0 <= b).map_or("", |s| s.1);
                out.push(format!("{name} {}", ["down", "up", "left", "right"][b as usize & 3]));
            }
            0x38..=0x3D => out.push(["remove_sliding", "set_sliding", "remove_fixed_facing", "fix_facing", "show_object", "hide_object"][b as usize - 0x38].into()),
            0x3E..=0x45 => out.push(format!("step_sleep {}", b - 0x3D)),
            0x46 | 0x51 | 0x55 | 0x56 => {
                let name = match b {
                    0x46 => "step_sleep",
                    0x51 => "step_dig",
                    0x55 => "step_shake",
                    _ => "return_dig",
                };
                out.push(format!("{name} {}", rom.byte(at).unwrap_or(0)));
                at += 1;
            }
            b => out.push(format!("movement_{b:02x}")),
        }
    }
    out.into()
}

fn used_by(users: &Users) -> Value {
    users.iter().filter(|u| !u.0.is_empty()).map(|(map, who)| json!({"map": map, "by": who})).collect()
}

/// "Alabastia · person/2", or the address for one that nobody uses directly
fn title(users: &Users, at: usize, out: &Dataset) -> String {
    let Some((map, who)) = users.first().filter(|u| !u.0.is_empty()) else { return address(at) };
    format!("{} · {who}", out.get(map).map_or(map.as_str(), |m| m.name.as_str()))
}

/// Length of an instruction of the processor
fn length(op: u8) -> usize {
    match op {
        0x01 | 0x11 | 0x21 | 0x31 | 0x08 | 0xC2 | 0xC3 | 0xC4 | 0xCA | 0xCC | 0xCD | 0xD2 | 0xD4 | 0xDA | 0xDC | 0xEA | 0xFA => 3,
        0x06 | 0x0E | 0x16 | 0x1E | 0x26 | 0x2E | 0x36 | 0x3E | 0x18 | 0x20 | 0x28 | 0x30 | 0x38 | 0xCB => 2,
        0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE | 0xE0 | 0xF0 | 0xE8 | 0xF8 | 0x10 => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(code: &[(usize, &[u8])], second: bool) -> Rom {
        let mut d = vec![0x50; 4 * BANK];
        for (at, c) in code {
            d[*at..at + c.len()].copy_from_slice(c);
        }
        d[0x134..0x143].copy_from_slice(b"PM_CRYSTAL\0\0\0\0\0");
        let mut r = Rom::new(d).unwrap();
        r.second = second;
        r
    }

    #[test]
    fn scripts_are_translated_with_labels() {
        // checkevent 5 / iftrue 4010 / giveitem 1, 2 / end; 4010: jumptext 4020
        let r = rom(&[
            (0x4000, &[0x31, 5, 0, 0x09, 0x10, 0x40, 0x1F, 1, 2, 0x91]),
            (0x4010, &[0x53, 0x20, 0x40]),
            (0x4020, &[0, 0x87, 0xA8, 0x57]),
        ], true);
        let mut s = Scripts::new(&r, HashSet::new());
        s.second(&r, 0x4000, "map/1.1", "person/2");
        let mut out = Dataset::default();
        s.translate(&r, &mut out);
        let c = &out.get("script/01.4000").unwrap().value["commands"];
        assert_eq!(c[0], json!({"command": "checkevent", "event": 5}));
        assert_eq!(c[1], json!({"command": "iftrue", "to": "01.4010"}));
        assert_eq!(c[2], json!({"command": "giveitem", "item": "item/1", "quantity": 2}));
        assert_eq!(c[4], json!({"command": "jumptext", "text": "text/01.4020", "label": "01.4010"}));
        let t = out.get("text/01.4020").unwrap();
        assert_eq!((&t.value["text"], &t.value["used_by"][0]["by"]), (&json!("Hi"), &json!("person/2")));
        assert!(out.notes.is_empty());
    }

    #[test]
    fn unknown_commands_are_marked() {
        let r = rom(&[(0x4000, &[0x47, 0xF0])], true);
        let mut s = Scripts::new(&r, HashSet::new());
        s.second(&r, 0x4000, "map/1.1", "sign/0");
        let mut out = Dataset::default();
        s.translate(&r, &mut out);
        let v = &out.get("script/01.4000").unwrap().value;
        assert_eq!((&v["translated"], &v["commands"][1]["command"]), (&json!(false), &json!("unknown")));
        assert_eq!(out.notes.len(), 1);
    }

    #[test]
    fn movements_have_directions() {
        let r = rom(&[(0x4000, &[0x0D, 0x03, 0x3E, 0x47])], true);
        assert_eq!(movement(&r, 0x4000), json!(["step up", "turn_head right", "step_sleep 1"]));
    }
}
