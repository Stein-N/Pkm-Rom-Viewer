//! The script language of the third generation, translated into commands with
//! names, labels and the things they refer to.

use super::dialog;
use super::names::{self, Edition};
use super::rom::Rom;
use super::tables::{Index, move_id};
use crate::bytes::Bytes;
use crate::gamedata::{Dataset, Users, title, used_by};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The address the console knows the place by, e.g. "08271B2C"
pub fn address(at: usize) -> String {
    format!("{:08X}", at + 0x0800_0000)
}

pub struct Scripts<'a> {
    rom: &'a Rom,
    index: &'a Index,
    edition: Option<Edition>,
    /// Places of the scripts to translate, with their users
    found: BTreeMap<usize, Users>,
    texts: BTreeMap<usize, (String, Users)>,
    /// Maps that exist: (group, number)
    pub maps: HashSet<(u8, u8)>,
    /// Songs the viewer can play
    songs: HashMap<String, String>,
}

/// What an argument of a command is
#[derive(Clone, Copy, PartialEq)]
enum Arg {
    B(&'static str),
    /// A number that may stand for a variable
    H(&'static str),
    W(&'static str),
    Var(&'static str),
    Flag,
    /// Jump inside the script, and one that comes back
    Goto,
    Call,
    Text(&'static str),
    /// A text, or a number of four bytes
    TextOrNumber,
    Movement,
    Item(&'static str),
    Pokemon,
    MoveId,
    Trainer,
    MapId,
    Song,
    Person,
    Mart,
    Decorations,
    Standard,
    Condition,
    /// Address of a routine or other data
    P(&'static str),
    /// Texts and scripts according to the kind of battle
    Battle,
}
use Arg::*;

type Command = (&'static str, &'static [Arg], bool);

const WARP: &[Arg] = &[MapId, B("warp"), H("x"), H("y")];

/// Commands all five games share: name, arguments, whether the script ends
const COMMANDS: [Command; 0xC6] = [
    ("nop", &[], false),
    ("nop1", &[], false),
    ("end", &[], true),
    ("return", &[], true),
    ("call", &[Call], false),
    ("goto", &[Goto], true),
    ("goto_if", &[Condition, Goto], false),
    ("call_if", &[Condition, Call], false),
    ("gotostd", &[Standard], true),
    ("callstd", &[Standard], false),
    ("gotostd_if", &[Condition, Standard], false),
    ("callstd_if", &[Condition, Standard], false),
    ("returnram", &[], true),
    ("endram", &[], true),
    ("setmysteryeventstatus", &[B("status")], false),
    ("loadword", &[B("register"), TextOrNumber], false),
    ("loadbyte", &[B("register"), B("value")], false),
    ("setptr", &[B("value"), P("memory")], false),
    ("loadbytefromptr", &[B("register"), P("memory")], false),
    ("setptrbyte", &[B("register"), P("memory")], false),
    ("copylocal", &[B("register"), B("from")], false),
    ("copybyte", &[P("memory"), P("from")], false),
    ("setvar", &[Var("variable"), H("value")], false),
    ("addvar", &[Var("variable"), H("value")], false),
    ("subvar", &[Var("variable"), H("value")], false),
    ("copyvar", &[Var("variable"), Var("from")], false),
    ("setorcopyvar", &[Var("variable"), H("value")], false),
    ("compare_local_to_local", &[B("register"), B("with")], false),
    ("compare_local_to_value", &[B("register"), B("value")], false),
    ("compare_local_to_ptr", &[B("register"), P("memory")], false),
    ("compare_ptr_to_local", &[P("memory"), B("register")], false),
    ("compare_ptr_to_value", &[P("memory"), B("value")], false),
    ("compare_ptr_to_ptr", &[P("memory"), P("with")], false),
    ("compare_var_to_value", &[Var("variable"), H("value")], false),
    ("compare_var_to_var", &[Var("variable"), Var("with")], false),
    ("callnative", &[P("program")], false),
    ("gotonative", &[P("program")], true),
    ("special", &[H("special")], false),
    ("specialvar", &[Var("variable"), H("special")], false),
    ("waitstate", &[], false),
    ("delay", &[H("frames")], false),
    ("setflag", &[Flag], false),
    ("clearflag", &[Flag], false),
    ("checkflag", &[Flag], false),
    ("initclock", &[H("hour"), H("minute")], false),
    ("dotimebasedevents", &[], false),
    ("gettime", &[], false),
    ("playse", &[Song], false),
    ("waitse", &[], false),
    ("playfanfare", &[Song], false),
    ("waitfanfare", &[], false),
    ("playbgm", &[Song, B("save")], false),
    ("savebgm", &[Song], false),
    ("fadedefaultbgm", &[], false),
    ("fadenewbgm", &[Song], false),
    ("fadeoutbgm", &[B("speed")], false),
    ("fadeinbgm", &[B("speed")], false),
    ("warp", WARP, false),
    ("warpsilent", WARP, false),
    ("warpdoor", WARP, false),
    ("warphole", &[MapId], false),
    ("warpteleport", WARP, false),
    ("setwarp", WARP, false),
    ("setdynamicwarp", WARP, false),
    ("setdivewarp", WARP, false),
    ("setholewarp", WARP, false),
    ("getplayerxy", &[Var("x"), Var("y")], false),
    ("getpartysize", &[], false),
    ("additem", &[Item("item"), H("quantity")], false),
    ("removeitem", &[Item("item"), H("quantity")], false),
    ("checkitemspace", &[Item("item"), H("quantity")], false),
    ("checkitem", &[Item("item"), H("quantity")], false),
    ("checkitemtype", &[Item("item")], false),
    ("addpcitem", &[Item("item"), H("quantity")], false),
    ("checkpcitem", &[Item("item"), H("quantity")], false),
    ("adddecoration", &[H("decoration")], false),
    ("removedecoration", &[H("decoration")], false),
    ("checkdecor", &[H("decoration")], false),
    ("checkdecorspace", &[H("decoration")], false),
    ("applymovement", &[Person, Movement], false),
    ("applymovementat", &[Person, Movement, MapId], false),
    ("waitmovement", &[Person], false),
    ("waitmovementat", &[Person, MapId], false),
    ("removeobject", &[Person], false),
    ("removeobjectat", &[Person, MapId], false),
    ("addobject", &[Person], false),
    ("addobjectat", &[Person, MapId], false),
    ("setobjectxy", &[Person, H("x"), H("y")], false),
    ("showobjectat", &[Person, MapId], false),
    ("hideobjectat", &[Person, MapId], false),
    ("faceplayer", &[], false),
    ("turnobject", &[Person, B("direction")], false),
    ("trainerbattle", &[Battle], false),
    ("dotrainerbattle", &[], false),
    ("gotopostbattlescript", &[], true),
    ("gotobeatenscript", &[], true),
    ("checktrainerflag", &[Trainer], false),
    ("settrainerflag", &[Trainer], false),
    ("cleartrainerflag", &[Trainer], false),
    ("setobjectxyperm", &[Person, H("x"), H("y")], false),
    ("copyobjectxytoperm", &[Person], false),
    ("setobjectmovementtype", &[Person, B("movement")], false),
    ("waitmessage", &[], false),
    ("message", &[Text("text")], false),
    ("closemessage", &[], false),
    ("lockall", &[], false),
    ("lock", &[], false),
    ("releaseall", &[], false),
    ("release", &[], false),
    ("waitbuttonpress", &[], false),
    ("yesnobox", &[B("x"), B("y")], false),
    ("multichoice", &[B("x"), B("y"), B("list"), B("ignore_b_button")], false),
    ("multichoicedefault", &[B("x"), B("y"), B("list"), B("default"), B("ignore_b_button")], false),
    ("multichoicegrid", &[B("x"), B("y"), B("list"), B("columns"), B("ignore_b_button")], false),
    ("drawbox", &[], false),
    ("erasebox", &[B("left"), B("top"), B("right"), B("bottom")], false),
    ("drawboxtext", &[B("left"), B("top"), B("list"), B("ignore_b_button")], false),
    ("showmonpic", &[Pokemon, B("x"), B("y")], false),
    ("hidemonpic", &[], false),
    ("showcontestpainting", &[B("painting")], false),
    ("braillemessage", &[P("braille")], false),
    ("givemon", &[Pokemon, B("level"), Item("item"), W("unused_1"), W("unused_2"), B("unused_3")], false),
    ("giveegg", &[Pokemon], false),
    ("setmonmove", &[B("party_place"), B("move_place"), MoveId], false),
    ("checkpartymove", &[MoveId], false),
    ("bufferspeciesname", &[B("buffer"), Pokemon], false),
    ("bufferleadmonspeciesname", &[B("buffer")], false),
    ("bufferpartymonnick", &[B("buffer"), H("party_place")], false),
    ("bufferitemname", &[B("buffer"), Item("item")], false),
    ("bufferdecorationname", &[B("buffer"), H("decoration")], false),
    ("buffermovename", &[B("buffer"), MoveId], false),
    ("buffernumberstring", &[B("buffer"), H("value")], false),
    ("bufferstdstring", &[B("buffer"), H("string")], false),
    ("bufferstring", &[B("buffer"), Text("text")], false),
    ("pokemart", &[Mart], false),
    ("pokemartdecoration", &[Decorations], false),
    ("pokemartdecoration2", &[Decorations], false),
    ("playslotmachine", &[H("machine")], false),
    ("setberrytree", &[B("tree"), B("berry"), B("stage")], false),
    ("choosecontestmon", &[], false),
    ("startcontest", &[], false),
    ("showcontestresults", &[], false),
    ("contestlinktransfer", &[], false),
    ("random", &[H("limit")], false),
    ("addmoney", &[W("money"), B("disable")], false),
    ("removemoney", &[W("money"), B("disable")], false),
    ("checkmoney", &[W("money"), B("disable")], false),
    ("showmoneybox", &[B("x"), B("y"), B("disable")], false),
    ("hidemoneybox", &[B("x"), B("y")], false),
    ("updatemoneybox", &[B("x"), B("y"), B("disable")], false),
    ("getpokenewsactive", &[H("news")], false),
    ("fadescreen", &[B("effect")], false),
    ("fadescreenspeed", &[B("effect"), B("speed")], false),
    ("setflashlevel", &[H("level")], false),
    ("animateflash", &[B("level")], false),
    ("messageautoscroll", &[Text("text")], false),
    ("dofieldeffect", &[H("effect")], false),
    ("setfieldeffectargument", &[B("argument"), H("value")], false),
    ("waitfieldeffect", &[H("effect")], false),
    ("setrespawn", &[H("place")], false),
    ("checkplayergender", &[], false),
    ("playmoncry", &[Pokemon, H("mode")], false),
    ("setmetatile", &[H("x"), H("y"), H("block"), H("impassable")], false),
    ("resetweather", &[], false),
    ("setweather", &[H("weather")], false),
    ("doweather", &[], false),
    ("setstepcallback", &[B("callback")], false),
    ("setmaplayoutindex", &[H("layout")], false),
    ("setobjectsubpriority", &[Person, MapId, B("priority")], false),
    ("resetobjectsubpriority", &[Person, MapId], false),
    ("createvobject", &[B("sprite"), B("number"), H("x"), H("y"), B("elevation"), B("direction")], false),
    ("turnvobject", &[B("number"), B("direction")], false),
    ("opendoor", &[H("x"), H("y")], false),
    ("closedoor", &[H("x"), H("y")], false),
    ("waitdooranim", &[], false),
    ("setdooropen", &[H("x"), H("y")], false),
    ("setdoorclosed", &[H("x"), H("y")], false),
    ("addelevmenuitem", &[B("a"), H("b"), H("c"), H("d")], false),
    ("showelevmenu", &[], false),
    ("checkcoins", &[Var("variable")], false),
    ("addcoins", &[H("coins")], false),
    ("removecoins", &[H("coins")], false),
    ("setwildbattle", &[Pokemon, B("level"), Item("item")], false),
    ("dowildbattle", &[], false),
    ("setvaddress", &[P("address")], false),
    ("vgoto", &[P("address")], true),
    ("vcall", &[P("address")], false),
    ("vgoto_if", &[Condition, P("address")], false),
    ("vcall_if", &[Condition, P("address")], false),
    ("vmessage", &[P("address")], false),
    ("vbuffermessage", &[P("address")], false),
    ("vbufferstring", &[B("buffer"), P("address")], false),
    ("showcoinsbox", &[B("x"), B("y")], false),
    ("hidecoinsbox", &[B("x"), B("y")], false),
    ("updatecoinsbox", &[B("x"), B("y")], false),
    ("incrementgamestat", &[B("statistic")], false),
    ("setescapewarp", WARP, false),
    ("waitmoncry", &[], false),
];

/// Further commands of Emerald, FireRed and LeafGreen
const LATER: [Command; 13] = [
    ("bufferboxname", &[B("buffer"), H("box")], false),
    ("textcolor", &[B("color")], false),
    ("loadhelp", &[Text("text")], false),
    ("unloadhelp", &[], false),
    ("signmsg", &[], false),
    ("normalmsg", &[], false),
    ("comparestat", &[B("statistic"), W("value")], false),
    ("setmonmodernfatefulencounter", &[H("party_place")], false),
    ("checkmonmodernfatefulencounter", &[H("party_place")], false),
    ("trywondercardscript", &[], false),
    ("setworldmapflag", &[Flag], false),
    ("warpspinenter", WARP, false),
    ("setmonmetlocation", &[H("party_place"), B("place")], false),
];
const KANTO: [Command; 2] = [
    ("getbraillestringwidth", &[P("braille")], false),
    ("bufferitemnameplural", &[B("buffer"), Item("item"), H("quantity")], false),
];
const EMERALD: [Command; 16] = [
    ("moverotatingtileobjects", &[H("puzzle")], false),
    ("turnrotatingtileobjects", &[], false),
    ("initrotatingtilepuzzle", &[H("puzzle")], false),
    ("freerotatingtilepuzzle", &[], false),
    ("warpmossdeepgym", WARP, false),
    ("selectapproachingtrainer", &[], false),
    ("lockfortrainer", &[], false),
    ("closebraillemessage", &[], false),
    ("messageinstant", &[Text("text")], false),
    ("fadescreenswapbuffers", &[B("effect")], false),
    ("buffertrainerclassname", &[B("buffer"), H("class")], false),
    ("buffertrainername", &[B("buffer"), Trainer], false),
    ("pokenavcall", &[Text("text")], false),
    ("warpwhitefade", WARP, false),
    ("buffercontestname", &[B("buffer"), H("contest")], false),
    ("bufferitemnameplural", &[B("buffer"), Item("item"), H("quantity")], false),
];

fn command(edition: Option<Edition>, op: u8) -> Option<Command> {
    let k = op as usize;
    let later = |list: &[Command]| LATER.iter().chain(list).nth(k - COMMANDS.len()).copied();
    COMMANDS.get(k).copied().or_else(|| match edition {
        Some(Edition::Emerald) => later(&EMERALD),
        Some(Edition::FireRedLeafGreen) => later(&KANTO),
        _ => None,
    })
}

/// Scripts that all games keep in a list
const STANDARD: [&str; 8] = [
    "obtain_item", "find_item", "msgbox_npc", "msgbox_sign", "msgbox_default", "msgbox_yesno", "msgbox_autoclose", "obtain_decoration",
];

/// What follows the number of the trainer for each kind of battle
fn battle(edition: Option<Edition>, kind: u8) -> Option<(&'static str, &'static [&'static str])> {
    Some(match kind {
        0 => ("single", &["text_before", "text_beaten"]),
        1 => ("continue_script_no_music", &["text_before", "text_beaten", "script"]),
        2 => ("continue_script", &["text_before", "text_beaten", "script"]),
        3 => ("single_no_intro_text", &["text_beaten"]),
        4 => ("double", &["text_before", "text_beaten", "text_one_pokemon"]),
        5 => ("rematch", &["text_before", "text_beaten"]),
        6 => ("continue_script_double", &["text_before", "text_beaten", "text_one_pokemon", "script"]),
        7 => ("rematch_double", &["text_before", "text_beaten", "text_one_pokemon"]),
        8 => ("continue_script_double_no_music", &["text_before", "text_beaten", "text_one_pokemon", "script"]),
        9 if edition == Some(Edition::FireRedLeafGreen) => ("early_rival", &["text_beaten", "text_player_lost"]),
        9 => ("pyramid", &["text_before", "text_beaten"]),
        10 => ("set_trainer_a", &["text_before", "text_beaten"]),
        11 => ("set_trainer_b", &["text_before", "text_beaten"]),
        12 => ("hill", &["text_before", "text_beaten"]),
        _ => return None,
    })
}

const DIRECTIONS: [&str; 4] = ["down", "up", "left", "right"];

/// Steps by their first number; those with `true` come in four directions.
type Steps = &'static [(u8, &'static str, bool)];
const STEPS_HOENN: Steps = &[
    (0x00, "face", true), (0x04, "walk_slow", true), (0x08, "walk", true), (0x0C, "jump_2", true), (0x10, "delay_1", false), (0x11, "delay_2", false),
    (0x12, "delay_4", false), (0x13, "delay_8", false), (0x14, "delay_16", false), (0x15, "walk_fast", true), (0x19, "walk_in_place_slow", true),
    (0x1D, "walk_in_place", true), (0x21, "walk_in_place_fast", true), (0x25, "walk_in_place_faster", true), (0x29, "ride_water_current", true),
    (0x2D, "walk_faster", true), (0x31, "slide", true), (0x35, "run", true), (0x39, "start_animation", false), (0x3A, "jump_special", true),
    (0x3E, "face_player", false), (0x3F, "face_away_from_player", false), (0x40, "lock_facing", false), (0x41, "unlock_facing", false),
    (0x42, "jump", true), (0x46, "jump_in_place", true), (0x4A, "jump_in_place_down_up", false), (0x4B, "jump_in_place_up_down", false),
    (0x4C, "jump_in_place_left_right", false), (0x4D, "jump_in_place_right_left", false), (0x4E, "face_original_direction", false),
    (0x4F, "nurse_joy_bow", false), (0x50, "enable_jump_landing", false), (0x51, "disable_jump_landing", false), (0x52, "disable_animation", false),
    (0x53, "restore_animation", false), (0x54, "set_invisible", false), (0x55, "set_visible", false), (0x56, "emote_exclamation_mark", false),
    (0x57, "emote_question_mark", false), (0x58, "emote_heart", false), (0x59, "reveal_trainer", false), (0x5A, "rock_smash_break", false),
    (0x5B, "cut_tree", false), (0x5C, "", false),
];
const STEPS_KANTO: Steps = &[
    (0x00, "face", true), (0x04, "face_fast", true), (0x08, "walk_slower", true), (0x0C, "walk_slow", true), (0x10, "walk", true), (0x14, "jump_2", true),
    (0x18, "delay_1", false), (0x19, "delay_2", false), (0x1A, "delay_4", false), (0x1B, "delay_8", false), (0x1C, "delay_16", false),
    (0x1D, "walk_fast", true), (0x21, "walk_in_place_slow", true), (0x25, "walk_in_place", true), (0x29, "walk_in_place_fast", true),
    (0x2D, "walk_in_place_faster", true), (0x31, "ride_water_current", true), (0x35, "walk_faster", true), (0x39, "slide", true), (0x3D, "run", true),
    (0x41, "run_slow", true), (0x45, "start_animation", false), (0x46, "jump_special", true), (0x4A, "face_player", false),
    (0x4B, "face_away_from_player", false), (0x4C, "lock_facing", false), (0x4D, "unlock_facing", false), (0x4E, "jump", true),
    (0x52, "jump_in_place", true), (0x56, "jump_in_place_down_up", false), (0x57, "jump_in_place_up_down", false),
    (0x58, "jump_in_place_left_right", false), (0x59, "jump_in_place_right_left", false), (0x5A, "face_original_direction", false),
    (0x5B, "nurse_joy_bow", false), (0x5C, "enable_jump_landing", false), (0x5D, "disable_jump_landing", false), (0x5E, "disable_animation", false),
    (0x5F, "restore_animation", false), (0x60, "set_invisible", false), (0x61, "set_visible", false), (0x62, "emote_exclamation_mark", false),
    (0x63, "emote_question_mark", false), (0x64, "emote_x", false), (0x65, "emote_double_exclamation_mark", false), (0x66, "emote_smile", false),
    (0x67, "reveal_trainer", false), (0x68, "rock_smash_break", false), (0x69, "cut_tree", false), (0x6A, "", false),
];

fn movement(rom: &Rom, edition: Option<Edition>, at: usize) -> Value {
    let steps = if edition == Some(Edition::FireRedLeafGreen) { STEPS_KANTO } else { STEPS_HOENN };
    let mut out = Vec::new();
    for b in rom.from(at).iter().take(300) {
        if *b == 0xFE {
            break;
        }
        let known = steps.iter().rev().find(|s| s.0 <= *b).filter(|s| !s.1.is_empty());
        out.push(match known {
            Some((first, name, true)) => format!("{name} {}", DIRECTIONS[(b - first) as usize & 3]),
            Some((_, name, _)) => (*name).to_owned(),
            None => format!("movement_{b:02x}"),
        });
    }
    out.into()
}

/// Numbers from 0x4000 on stand for variables where a value is expected.
fn value(v: u16) -> Value {
    if (0x4000..0x4100).contains(&v) || (0x8000..0x8020).contains(&v) { variable(v) } else { json!(v) }
}

fn variable(v: u16) -> Value {
    json!(format!("VAR_0x{v:04X}"))
}

pub fn map_id(group: u8, number: u8) -> String {
    format!("map/{group}.{number}")
}

impl<'a> Scripts<'a> {
    pub fn new(rom: &'a Rom, index: &'a Index, songs: HashMap<String, String>) -> Self {
        Self { rom, index, edition: names::edition(rom), found: BTreeMap::new(), texts: BTreeMap::new(), maps: HashSet::new(), songs }
    }

    /// The song with this number, or the one it shares its notes with
    pub fn song(&self, n: u16) -> Value {
        self.songs.get(&format!("song/{n}")).map_or(Value::Null, |p| json!(p))
    }

    /// Notes a text and returns its id.
    pub fn text(&mut self, at: usize, place: &str, who: &str) -> Value {
        if !self.texts.contains_key(&at) {
            let Some(text) = dialog::read(self.rom, at).filter(|t| !t.trim().is_empty()) else { return Value::Null };
            self.texts.insert(at, (text, Vec::new()));
        }
        let user = (place.to_owned(), who.to_owned());
        if let Some(t) = self.texts.get_mut(&at).filter(|t| !place.is_empty() && !t.1.contains(&user)) {
            t.1.push(user);
        }
        json!(format!("text/{}", address(at)))
    }

    /// Notes a script and returns its id.
    pub fn script(&mut self, at: usize, place: &str, who: &str) -> Value {
        let users = self.found.entry(at).or_default();
        let user = (place.to_owned(), who.to_owned());
        if !place.is_empty() && !users.contains(&user) {
            users.push(user);
        }
        json!(format!("script/{}", address(at)))
    }

    /// Translates everything that was found and what it leads to. Returns the
    /// commands by the place of the script.
    pub fn finish(mut self, out: &mut Dataset) {
        let mut done: BTreeMap<usize, (Vec<Value>, bool)> = BTreeMap::new();
        while let Some((at, users)) = self.found.iter().find(|f| !done.contains_key(f.0)).map(|f| (*f.0, f.1.clone())) {
            done.insert(at, self.translate(at, &users));
        }
        let broken = done.values().filter(|d| d.1).count();
        if broken > 0 {
            out.notes.push(format!("{broken} Skripte enthalten Befehle, die nicht übersetzt werden konnten."));
        }
        self.other_texts();
        for (at, (commands, broken)) in done {
            let users = self.found.remove(&at).unwrap_or_default();
            let value = json!({"language": "script", "translated": !broken, "commands": commands, "used_by": used_by(&users)});
            out.add("scripts", format!("script/{}", address(at)), title(&users, address(at), out), value);
        }
        for (at, (text, users)) in self.texts {
            let line = text.split('\n').next().unwrap_or_default().to_owned();
            out.add("texts", format!("text/{}", address(at)), line, json!({"text": text, "used_by": used_by(&users)}));
        }
    }

    /// Texts of battles and menus, which belong to no script. They stand
    /// behind another text, and something points to them.
    fn other_texts(&mut self) {
        let rom = self.rom;
        let mut found: Vec<usize> = (0x40..rom.words()).filter_map(|i| rom.place(rom.word(i))).filter(|a| *a > 0x200).collect();
        found.sort();
        found.dedup();
        for at in found {
            let behind = matches!(rom.data[at - 1], 0xFF | 0) && at % 4 == 0 || rom.data[at - 1] == 0xFF;
            if behind && !self.texts.contains_key(&at) && dialog::read(rom, at).is_some_and(|t| dialog::likely(&t)) {
                self.text(at, "", "");
            }
        }
    }

    /// Commands of a script in the order of their addresses, and whether one
    /// was unknown
    fn translate(&mut self, start: usize, users: &Users) -> (Vec<Value>, bool) {
        let (place, who) = users.first().cloned().unwrap_or_default();
        let mut commands: BTreeMap<usize, Value> = BTreeMap::new();
        let mut labels: HashSet<usize> = HashSet::new();
        let mut open = vec![start];
        let mut broken = false;
        while let Some(mut at) = open.pop() {
            // Where the script gives way to another map. It goes on there only if
            // it says so.
            let (mut run, mut leaves) = (Vec::new(), None);
            while !commands.contains_key(&at) {
                let Some(&op) = self.rom.data.get(at).filter(|_| commands.len() < 3000) else {
                    broken = true;
                    break;
                };
                let Some((name, args, last)) = command(self.edition, op) else {
                    if let Some(end) = leaves {
                        run.iter().skip(end).for_each(|p| _ = commands.remove(p));
                        break;
                    }
                    commands.insert(at, json!({"command": "unknown", "byte": op}));
                    broken = true;
                    break;
                };
                let mut v = Map::new();
                v.insert("command".into(), json!(name));
                let mut p = at + 1;
                let mut good = true;
                for arg in args {
                    match self.argument(*arg, p, (&place, &who), &mut v) {
                        Some((size, to)) => {
                            p += size;
                            if let Some(to) = to {
                                labels.insert(to);
                                open.push(to);
                            }
                        }
                        None => good = false,
                    }
                }
                if !good {
                    v.insert("damaged".into(), json!(true));
                    commands.insert(at, Value::Object(v));
                    broken = true;
                    break;
                }
                commands.insert(at, Value::Object(v));
                run.push(at);
                let before = run.len().checked_sub(2).and_then(|i| commands[&run[i]]["command"].as_str().map(|c| c.starts_with("warp")));
                if name == "waitstate" && before == Some(true) {
                    leaves = Some(run.len());
                }
                if last {
                    break;
                }
                at = p;
            }
        }
        let mut list: Vec<Value> = commands
            .into_iter()
            .map(|(at, mut v)| {
                if labels.contains(&at) {
                    v["label"] = json!(address(at));
                }
                v
            })
            .collect();
        self.name_items(&mut list);
        // Everybody who uses the script says its texts.
        let texts = list.iter().filter_map(Value::as_object).flat_map(|c| c.values()).filter_map(|v| v.as_str()?.strip_prefix("text/"));
        let texts: Vec<usize> = texts.filter_map(|t| usize::from_str_radix(t, 16).ok()?.checked_sub(0x0800_0000)).collect();
        for (place, who) in users.iter().skip(1) {
            texts.iter().for_each(|t| _ = self.text(*t, place, who));
        }
        (list, broken)
    }

    /// The scripts that hand out items get them in two variables.
    fn name_items(&self, list: &mut [Value]) {
        let (mut item, mut quantity) = (Value::Null, Value::Null);
        for c in list {
            match (c["variable"].as_str(), c["standard_script"].as_str()) {
                (Some("VAR_0x8000"), _) => item = c["value"].clone(),
                (Some("VAR_0x8001"), _) => quantity = c["value"].clone(),
                (_, Some("obtain_item" | "find_item")) => {
                    if let Some(n) = item.as_u64().filter(|n| !self.index.item(*n as usize).is_null()) {
                        (c["item"], c["quantity"]) = (self.index.item(n as usize), quantity.clone());
                    }
                }
                _ => {}
            }
        }
    }

    /// Reads an argument into the fields of a command. Returns its size and
    /// where it jumps to, or nothing if it cannot be right.
    fn argument(&mut self, arg: Arg, p: usize, (place, who): (&str, &str), v: &mut Map<String, Value>) -> Option<(usize, Option<usize>)> {
        let rom = self.rom;
        let d = &rom.data;
        let byte = |k: usize| d.get(p + k).copied();
        let half = |k: usize| d.u16_at(p + k).ok();
        let word = || d.u32_at(p).ok();
        let target = || rom.place(word()?);
        let mut put = |name: &str, value: Value| _ = v.insert(name.into(), value);
        let size = match arg {
            B(name) => {
                put(name, json!(byte(0)?));
                1
            }
            H(name) => {
                put(name, value(half(0)?));
                2
            }
            W(name) => {
                put(name, json!(word()?));
                4
            }
            Var(name) => {
                put(name, variable(half(0)?));
                2
            }
            Flag => {
                let f = half(0)?;
                put("flag", value(f));
                2
            }
            Goto => {
                let to = target()?;
                put("to", json!(address(to)));
                return Some((4, Some(to)));
            }
            Call => {
                let to = target()?;
                put("script", self.script(to, place, who));
                4
            }
            Text(name) => {
                let text = match word()? {
                    // Empty ones exist, as does "no text".
                    0 => Value::Null,
                    // The program puts it together in the working memory.
                    a @ 0x0200_0000..0x0204_0000 => {
                        put("memory", json!(format!("{a:08X}")));
                        Value::Null
                    }
                    _ => self.text(target()?, place, who),
                };
                put(name, text);
                4
            }
            TextOrNumber => {
                let text = target().map_or(Value::Null, |t| self.text(t, place, who));
                if text.is_null() { put("value", json!(word()?)) } else { put("text", text) }
                4
            }
            Movement => {
                let to = target()?;
                put("movement", movement(rom, self.edition, to));
                4
            }
            Item(name) => {
                let n = half(0)?;
                let item = self.index.item(n as usize);
                put(name, if item.is_null() && n != 0 { value(n) } else { item });
                2
            }
            Pokemon => {
                let n = half(0)?;
                let who = self.index.pokemon(n as usize);
                put("pokemon", if who.is_null() { value(n) } else { who });
                2
            }
            MoveId => {
                let n = half(0)?;
                let m = move_id(n as usize);
                put("move", if m.is_null() { value(n) } else { m });
                2
            }
            Trainer => {
                let n = half(0)?;
                put("trainer", self.trainer(n));
                2
            }
            MapId => {
                let (group, number) = (byte(0)?, byte(1)?);
                if self.maps.contains(&(group, number)) {
                    put("map", json!(map_id(group, number)));
                } else {
                    // Where one came from, or a map that does not exist
                    put("map", Value::Null);
                    put("map_number", json!(if (group, number) == (0x7F, 0x7F) { "dynamic".into() } else { format!("{group}.{number}") }));
                }
                2
            }
            Song => {
                let n = half(0)?;
                let song = self.song(n);
                put("sound", if song.is_null() { value(n) } else { song });
                2
            }
            Person => {
                let n = half(0)?;
                put("person", match n {
                    0xFF => json!("player"),
                    0x7F => json!("camera"),
                    n => value(n),
                });
                2
            }
            Mart | Decorations => {
                let at = target()?;
                let list = (0..100).map_while(|k| d.u16_at(at + 2 * k).ok().filter(|i| *i != 0));
                let list: Vec<Value> = if arg == Mart { list.map(|i| self.index.item(i as usize)).collect() } else { list.map(|i| json!(i)).collect() };
                put(if arg == Mart { "sells" } else { "sells_decorations" }, list.into());
                4
            }
            Standard => {
                let n = byte(0)?;
                put("standard_script", STANDARD.get(n as usize).map_or(json!(n), |s| json!(s)));
                1
            }
            Condition => {
                let n = byte(0)? as usize;
                put("condition", ["less", "equal", "greater", "less_or_equal", "greater_or_equal", "not_equal"].get(n).map_or(json!(n), |s| json!(s)));
                1
            }
            P(name) => {
                put(name, json!(format!("{:08X}", word()?)));
                4
            }
            Battle => {
                let (kind, args) = battle(self.edition, byte(0)?)?;
                put("battle", json!(kind));
                put("trainer", self.trainer(half(1)?));
                put(if kind == "early_rival" { "options" } else { "person" }, json!(half(3)?));
                for (k, name) in args.iter().enumerate() {
                    let address = d.u32_at(p + 5 + 4 * k).ok()?;
                    let value = match rom.place(address) {
                        Some(to) if *name == "script" => self.script(to, place, who),
                        Some(to) => self.text(to, place, who),
                        None if address == 0 => Value::Null,
                        None => return None,
                    };
                    put(name, value);
                }
                5 + 4 * args.len()
            }
        };
        Some((size, None))
    }

    pub fn item(&self, n: u16) -> Value {
        self.index.item(n as usize)
    }

    fn trainer(&self, n: u16) -> Value {
        match self.index.trainers.get(n as usize).filter(|_| n > 0) {
            Some(id) => json!(id),
            None => value(n),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::rom::tests::cartridge;
    use super::super::text::tests::encode;
    use super::*;

    fn game(code: &[u8]) -> Rom {
        let mut r = cartridge(&[]);
        r.data[0x200..0x200 + code.len()].copy_from_slice(code);
        let t = encode("HELLO");
        r.data[0x300..0x300 + t.len()].copy_from_slice(&t);
        r
    }

    fn run(r: &Rom) -> Dataset {
        let index = Index::empty();
        let mut s = Scripts::new(r, &index, HashMap::from([("song/5".to_owned(), "song/5".to_owned())]));
        s.script(0x200, "map/0.1", "person/1");
        let mut out = Dataset::default();
        s.finish(&mut out);
        out
    }

    #[test]
    fn scripts_are_translated_with_labels() {
        // checkflag 2 / goto_if equal 0x210 / playse 5 / setvar / end
        let mut code = vec![0x2B, 2, 0, 0x06, 1, 0x10, 2, 0, 8, 0x2F, 5, 0, 0x02];
        code.resize(0x10, 0);
        // loadword 0, text / callstd msgbox_npc / setvar 0x4001, 0x8004 / end
        code.extend([0x0F, 0, 0, 3, 0, 8, 0x09, 2, 0x16, 1, 0x40, 4, 0x80, 2]);
        let out = run(&game(&code));
        let c = &out.get("script/08000200").unwrap().value["commands"];
        assert_eq!(c[1], json!({"command": "goto_if", "condition": "equal", "to": "08000210"}));
        assert_eq!(c[2], json!({"command": "playse", "sound": "song/5"}));
        assert_eq!(c[4], json!({"command": "loadword", "register": 0, "text": "text/08000300", "label": "08000210"}));
        assert_eq!(c[5], json!({"command": "callstd", "standard_script": "msgbox_npc"}));
        assert_eq!(c[6], json!({"command": "setvar", "variable": "VAR_0x4001", "value": "VAR_0x8004"}));
        assert_eq!(out.get("text/08000300").unwrap().value["used_by"][0]["by"], "person/1");
        assert!(out.notes.is_empty());
    }

    #[test]
    fn unknown_commands_are_marked() {
        let out = run(&game(&[0x5A, 0xF0]));
        let v = &out.get("script/08000200").unwrap().value;
        assert_eq!((&v["translated"], &v["commands"][1]["command"]), (&json!(false), &json!("unknown")));
    }

    #[test]
    fn later_games_have_more_commands() {
        let name = |e, op| command(Some(e), op).map(|c| c.0);
        assert_eq!((name(Edition::Emerald, 0xE2), name(Edition::Emerald, 0xE3)), (Some("bufferitemnameplural"), None));
        assert_eq!((name(Edition::FireRedLeafGreen, 0xD4), name(Edition::FireRedLeafGreen, 0xD5)), (Some("bufferitemnameplural"), None));
        assert_eq!((name(Edition::RubySapphire, 0xC5), name(Edition::RubySapphire, 0xC6)), (Some("waitmoncry"), None));
        assert_eq!((command(None, 0x5C).unwrap().0, command(None, 0x9A).unwrap().0, command(None, 0xB6).unwrap().0), ("trainerbattle", "animateflash", "setwildbattle"));
    }

    #[test]
    fn steps_have_directions() {
        let mut r = cartridge(&[]);
        r.data[0x200..0x205].copy_from_slice(&[0x09, 0x14, 0x56, 0x03, 0xFE]);
        assert_eq!(movement(&r, Some(Edition::Emerald), 0x200), json!(["walk up", "delay_16", "emote_exclamation_mark", "face right"]));
        assert_eq!(movement(&r, Some(Edition::FireRedLeafGreen), 0x200)[2], json!("jump_in_place_down_up"));
    }
}
