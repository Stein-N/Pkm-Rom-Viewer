//! Tables of Scarlet and Violet that have a schema: items, recipes, trainers,
//! wild Pokémon, raids, shops, gifts and trades.

use super::tables::{Index, item_id, move_id, stats, type_id};
use super::texts::Texts;
use crate::cast::readable;
use crate::gamedata::Dataset;
use crate::gamedata::effects;
use crate::switch::schema::{Row, Sheet, Sheets};
use crate::switch::trpfs::Trpfs;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};

pub struct Paldea<'a> {
    pub fs: &'a Trpfs,
    pub sheets: &'a Sheets,
    pub index: &'a Index,
    /// 0 for Scarlet, 1 for Violet
    pub edition: usize,
}

pub const EDITIONS: [&str; 2] = ["scarlet", "violet"];

/// Turns "FPOCKET_BALL" or "RecvPoison" into "ball" and "recv_poison".
fn snake(s: &str) -> String {
    let mut out = String::new();
    let mut before = '_';
    for c in s.chars() {
        if c.is_ascii_uppercase() && (before.is_ascii_lowercase() || before.is_ascii_digit()) {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
        before = c;
    }
    out
}

fn list(row: &Row, name: &str, count: usize) -> Vec<Value> {
    (0..count).filter_map(|i| row.row(&format!("{name}{i:02}"))).filter(|r| r.int("itemID") > 0 && r.int("num") > 0 || r.word("category").is_some_and(|c| c != "ITEM")).map(|r| {
        let mut v = json!({"item": item_id(r.int("itemID")), "quantity": r.int("num")});
        if let Some(kind) = r.word("category").filter(|c| *c != "ITEM") {
            // Material of the Pokémon, or a shard of its Tera Type
            v["kind"] = json!(match kind { "POKE" => "material_of_the_pokemon", "GEM" => "tera_shard", _ => "other" });
        }
        if r.has("rate") {
            v["weight"] = json!(r.int("rate"));
        }
        if let Some(who) = r.word("subject_type").filter(|w| *w != "ALL") {
            v["for"] = json!(snake(who));
        }
        v
    }).collect()
}

/// "stellar" is no type of its own.
fn tera(kind: i64) -> Value {
    match kind {
        0 => Value::Null,
        1 => json!("random"),
        101 => json!("stellar"),
        n => type_id((n - 2) as u8),
    }
}

impl Paldea<'_> {
    fn sheet(&self, name: &str) -> Option<Sheet> {
        self.sheets.one(self.fs, name)
    }

    /// A Pokémon as trainers, raids, gifts and trades have it
    pub fn member(&self, p: &Row) -> Option<Value> {
        let species = p.int("devId");
        let id = self.index.pokemon(species);
        if id.is_null() {
            return None;
        }
        let (form, level) = (p.int("formId").max(0) as usize, p.int("level"));
        let own: Vec<Value> = (1..=4).filter_map(|i| p.row(&format!("waza{i}"))).map(|w| w.int("wazaId")).filter(|m| *m > 0).map(move_id).collect();
        // Without the word the game goes by whether there are any.
        let chosen = p.word("wazaType").map_or(!own.is_empty(), |w| w == "MANUAL");
        let species = species as usize;
        let key = if p.has("tokuseiIndex") { "tokuseiIndex" } else { "tokusei" };
        let (ability, choice) = match p.int(key) {
            2..=4 => (self.index.ability(species, form, p.int(key) as usize - 2), None),
            0 if self.index.single_ability(species, form) => (self.index.ability(species, form, 0), None),
            0 => (Value::Null, Some("first_or_second")),
            _ => (Value::Null, Some("any")),
        };
        let mut v = json!({
            "pokemon": id, "level": level, "moves": if chosen { own } else { self.index.moves_at(species, form, level) },
            "item": item_id(p.int("item")), "ability": ability,
        });
        if let Some(c) = choice {
            v["ability_choice"] = json!(c);
        }
        if form > 0 {
            v["form"] = json!(form);
        }
        if p.int("seikaku") > 0 {
            v["nature"] = json!(format!("nature/{}", p.int("seikaku") - 1));
        }
        if let Some(sex @ ("MALE" | "FEMALE")) = p.word("sex") {
            v["gender"] = json!(sex.to_lowercase());
        }
        let six = |r: Row| ["hp", "atk", "def", "spAtk", "spDef", "agi"].map(|k| r.int(k));
        match p.word("talentType") {
            Some("VALUE") => v["iv"] = p.row("talentValue").map_or(Value::Null, |r| stats(six(r), true)),
            Some("V_NUM") => v["perfect_ivs"] = json!(p.int(if p.has("talentVnum") { "talentVnum" } else { "talentVNum" })),
            None => v["iv"] = p.row("talentValue").map_or(Value::Null, |r| stats(six(r), true)),
            _ => {}
        }
        if p.flag("isOybn") {
            v["alpha"] = json!(true);
        }
        let plus: Vec<Value> = (1..=4).filter_map(|i| p.row(&format!("waza{i}"))).filter(|w| w.flag("isPlusWaza")).map(|w| move_id(w.int("wazaId"))).collect();
        if !plus.is_empty() {
            v["plus_moves"] = json!(plus);
        }
        if let Some(ev) = p.row("effortValue").map(six).filter(|e| e.iter().any(|n| *n > 0)) {
            v["ev"] = stats(ev, false);
        }
        if p.int("gemType") > 0 {
            v["tera_type"] = tera(p.int("gemType"));
        }
        if p.word("rareType") == Some("RARE") {
            v["shiny"] = json!(true);
        }
        Some(v)
    }

    /// Fills in what the values of Pokémon refer to.
    pub fn links(fs: &Trpfs, sheets: &Sheets, index: &mut Index) {
        if let Some(s) = sheets.one(fs, "ItemTableArray") {
            index.stones = s.rows().iter().map(|r| (r.int("plibID"), r.int("itemID"))).collect();
        }
        if let Some(s) = sheets.one(fs, "ItemDataArray") {
            let machine = |r: &Row| (r.int("MachineWaza") > 0).then(|| (r.int("MachineWaza") as u16, r.int("Id")));
            index.machines = s.rows().iter().filter_map(machine).collect();
        }
    }

    pub fn items(&self, texts: &Texts, icon: &dyn Fn(usize) -> Option<String>, out: &mut Dataset) {
        let (names, described) = (texts.lines("common/itemname"), texts.lines("common/iteminfo"));
        let Some(sheet) = self.sheet("ItemDataArray") else { return };
        for r in sheet.rows() {
            let id = r.int("Id") as usize;
            let Some(name) = names.get(id).filter(|n| id > 0 && readable(n)) else { continue };
            // What the item does, as far as it is not zero
            let mut effect = Map::new();
            for field in r.names().filter(|n| n.starts_with("Work")) {
                let n = r.int(field);
                if n != 0 && !matches!(field, "WorkCommon" | "WorkType") {
                    effect.insert(snake(&field[4..]), r.word(field).map_or(json!(n), |w| json!(snake(w))));
                }
            }
            let word = |f: &str| r.word(f).and_then(|w| w.split_once('_')).map(|w| snake(w.1));
            let mut v = json!({
                "number": id, "price": r.int("Price"), "pocket": word("FieldPocket").map(|p| pocket(&p).to_owned()), "held_effect": r.int("EquipEffect"),
                "parameter": r.int("EquipPower"), "fling_power": r.int("ThrowPower"), "use_in_field": r.int("FieldFunctionType") != 0,
                "use_in_battle": r.int("BattleFunctionType") != 0, "description": described.get(id), "battle_points": r.int("BP"), "consumed": !r.flag("NoSpend"),
            });
            effects::usual(&mut effect, &mut v);
            v["effect"] = effect.into();
            if r.int("MachineWaza") > 0 {
                v["teaches"] = move_id(r.int("MachineWaza"));
            }
            if let Some(p) = icon(id) {
                v["picture"] = json!(p);
            }
            out.add("items", format!("item/{id}"), *name, v);
        }
        self.machines(texts, out);
        self.sandwiches(texts, out);
    }

    /// What a machine costs to make
    fn machines(&self, texts: &Texts, out: &mut Dataset) {
        let names = texts.lines("common/itemname");
        for r in self.sheet("ShopWazamachineDataArray").iter().flat_map(Sheet::rows) {
            let item = r.int("WazaItemID");
            let used: Vec<Value> = (1..=3).filter(|i| r.int(&format!("Item0{i}")) > 0)
                .map(|i| json!({"item": item_id(r.int(&format!("Item0{i}"))), "quantity": r.int(&format!("ItemNum0{i}"))})).collect();
            let name = names.get(item as usize).copied().unwrap_or_default();
            let v = json!({
                "kind": "machine", "result": item_id(item), "quantity": 1, "ingredients": used, "cost": r.int("LP"), "currency": "league_points",
                "condition": condition(r.word("Cond"), r.text("CondValue")), "region": r.word("AddRegion").and_then(region),
            });
            out.add("recipes", format!("recipe/machine.{item}"), name, v);
        }
    }

    fn sandwiches(&self, texts: &Texts, out: &mut Dataset) {
        for (i, r) in self.sheet("RecipeDataArray").iter().flat_map(Sheet::rows).enumerate() {
            let name = texts.name(&format!("pokepicnic_cookname_01_{:02}", i + 1)).unwrap_or_default();
            let part = |kind: &str, count: usize| -> Vec<Value> {
                (0..count).filter_map(|k| r.word(&format!("{kind}{k}"))).filter(|w| *w != "NONE").map(|w| json!({"inner_name": snake(w)})).collect()
            };
            let v = json!({
                "kind": "sandwich", "number": i + 1, "ingredients": part("Ingredient", 6), "seasonings": part("Seasoning", 4),
                "description": texts.place(&format!("pokepicnic_cookinfo_01_{:02}", i + 1)).map(|p| texts.get(p)),
            });
            out.add("recipes", format!("recipe/sandwich.{}", i + 1), name, v);
        }
    }

    pub fn trainers(&self, texts: &mut Texts, out: &mut Dataset) {
        let types = self.sheet("TrainerTypeArray").or_else(|| self.sheet("trainer.TrainerTypeArray"));
        let types: HashMap<String, (String, String)> = types.iter().flat_map(Sheet::rows)
            .filter_map(|t| Some((t.text("nameLabel")?.to_owned(), (t.text("msgLabel")?.to_owned(), t.word("sex").unwrap_or_default().to_lowercase())))).collect();
        for (i, t) in self.sheet("trainer.TrdataMainArray").iter().flat_map(Sheet::rows).enumerate() {
            let Some(id) = t.text("trid") else { continue };
            let party: Vec<Value> = (1..=6).filter_map(|k| t.row(&format!("poke{k}"))).filter_map(|p| self.member(&p)).collect();
            if party.is_empty() {
                continue;
            }
            let kind = t.text("trainerType").unwrap_or_default();
            let class = types.get(kind).and_then(|c| texts.name(&c.0)).unwrap_or_default().to_owned();
            let label = t.text("trNameLabel").unwrap_or_default();
            let name = texts.name(label).map_or_else(|| id.to_owned(), str::to_owned);
            let behavior: Vec<String> = t.names().filter(|n| n.starts_with("ai") && t.flag(n)).map(|n| snake(&n[2..])).collect();
            let record = format!("trainer/{id}");
            let mut lines = Vec::new();
            for (end, when) in [("POPUP", "seen"), ("START", "before"), ("LOSE", "beaten"), ("AFTER", "after")] {
                if let Some(p) = texts.place(&format!("TRID_{}_TRMSG_FIGHT_{end}", id.to_uppercase())) {
                    let text = texts.used(p, &record, when);
                    if !text.is_null() {
                        lines.push(json!({"when": when, "text": text}));
                    }
                }
            }
            let v = json!({
                "class": class, "number": i, "inner_name": id, "battle": if t.word("battleType") == Some("_2vs2") { "double" } else { "single" },
                "party": party, "items": [], "terastallizes": t.flag("changeGem"), "strong": t.flag("isStrong"), "money_rate": t.int("moneyRate"),
                "behavior": behavior, "lines": lines,
            });
            out.add("trainers", record, name, v);
        }
    }

    /// Wild Pokémon by area. The game chooses among those whose conditions
    /// fit, so there are weights instead of chances.
    pub fn wild(&self, areas: &Areas, out: &mut Dataset) {
        for (table, region) in [("EncountPokeDataArray", 0), ("EncountPokeData_su1Array", 1), ("EncountPokeData_su2Array", 2), ("EncountPokeData_lcArray", 0)] {
            let mut found: BTreeMap<String, BTreeMap<(String, String), Vec<Value>>> = BTreeMap::new();
            for r in self.sheet(table).iter().flat_map(Sheet::rows) {
                let Some(slot) = self.slot(&r) else { continue };
                let numbers = r.text("area").unwrap_or_default().split(',').filter_map(|a| Some(area_name(region, a.trim().parse().ok()?)));
                let places = r.text("locationName").unwrap_or_default().split(',').map(|a| a.trim().to_owned()).filter(|a| !a.is_empty());
                let names: Vec<String> = numbers.chain(places).collect();
                let can = r.row("enabletable");
                let on = |k: &str| can.is_some_and(|c| c.flag(k));
                let methods = [("overworld", on("land")), ("water", on("up_water")), ("underwater", on("underwater")), ("air", on("air1") || on("air2"))];
                for (method, _) in methods.iter().filter(|m| m.1) {
                    for k in 1..=4 {
                        let biome = r.word(&format!("biome{k}")).unwrap_or_default();
                        let weight = r.int(&format!("lotvalue{k}"));
                        // Places without biomes only have the general weight.
                        let (biome, weight) = match biome {
                            "NONE" if k == 1 && !names.is_empty() => (Value::Null, r.int("lotvalue")),
                            "NONE" => continue,
                            b => (json!(terrain(b)), weight),
                        };
                        let mut slot = slot.clone();
                        slot["weight"] = json!(weight);
                        for name in &names {
                            found.entry(name.clone()).or_default().entry(((*method).to_owned(), biome.as_str().unwrap_or_default().to_owned())).or_default().push(slot.clone());
                        }
                    }
                }
            }
            for (area, lists) in found {
                let info = areas.get(&area);
                let list: Vec<Value> = lists.into_iter().map(|((method, terrain), slots)| {
                    json!({"method": method, "terrain": if terrain.is_empty() { Value::Null } else { json!(terrain) }, "time": null, "rate": null, "slots": slots})
                }).collect();
                let mut v = json!({"map": info.map(|_| format!("map/{area}")), "areas": list});
                if let Some(i) = info.filter(|i| i.levels[1] > 0) {
                    v["area_levels"] = json!({"min": i.levels[0], "max": i.levels[1]});
                }
                out.add("encounters", format!("encounters/{area}"), info.map_or(area.as_str(), |i| i.name.as_str()), v);
            }
        }
    }

    fn slot(&self, r: &Row) -> Option<Value> {
        let id = self.index.pokemon(r.int("devid"));
        if id.is_null() {
            return None;
        }
        let mut v = json!({"pokemon": id, "min_level": r.int("minlevel"), "max_level": r.int("maxlevel"), "chance": null});
        if r.int("formno") > 0 {
            v["form"] = json!(r.int("formno"));
        }
        if let Some(sex @ ("MALE" | "FEMALE")) = r.word("sex") {
            v["gender"] = json!(sex.to_lowercase());
        }
        if let Some(t) = r.row("timetable") {
            let times: Vec<&str> = [("morning", "morning"), ("noon", "day"), ("evening", "evening"), ("night", "night")].iter().filter(|(k, _)| t.flag(k)).map(|t| t.1).collect();
            if times.len() < 4 {
                v["times"] = json!(times);
            }
        }
        if let Some(e) = r.row("versiontable") {
            match (e.flag("A"), e.flag("B")) {
                (true, false) => v["edition"] = json!(EDITIONS[0]),
                (false, true) => v["edition"] = json!(EDITIONS[1]),
                _ => {}
            }
        }
        if r.int("minheight") != 0 || r.int("maxheight") != 0 {
            v["heights"] = json!([r.int("minheight"), r.int("maxheight")]);
        }
        if let Some(b) = r.row("bringItem").filter(|b| b.int("itemID") > 0) {
            v["held_items"] = json!([{"item": item_id(b.int("itemID")), "chance": b.int("bringRate")}]);
        }
        if r.int("bandtype") > 0 {
            v["group"] = json!({
                "kind": r.word("bandtype").map(snake), "chance": r.int("bandrate"), "pokemon": self.index.pokemon(r.int("bandpoke")),
            });
        }
        if r.int("outbreakLotvalue") > 0 {
            v["outbreak_weight"] = json!(r.int("outbreakLotvalue"));
        }
        if let Some(f) = r.text("flagName") {
            v["needs_flag"] = json!(f);
        }
        Some(v)
    }

    /// Raids by region and stars, with their rewards
    pub fn raids(&self, out: &mut Dataset) {
        let mut used = HashMap::new();
        for (prefix, region, name) in [("", "paldea", "Paldea"), ("Su1", "kitakami", "Kitakami"), ("Su2", "blueberry", "Blaubeer-Terrarium"), ("Delivery", "events", "Event")] {
            for stars in 1..=6 {
                let table = if prefix == "Delivery" { "DeliveryRaidEnemyTableArray".to_owned() } else { format!("{prefix}RaidEnemyTable{stars:02}Array") };
                if prefix == "Delivery" && stars > 1 {
                    continue;
                }
                let mut slots = Vec::new();
                for r in self.sheet(&table).iter().flat_map(Sheet::rows).filter_map(|r| r.row("raidEnemyInfo")) {
                    let Some(mut v) = r.row("bossPokePara").and_then(|p| self.member(&p)) else { continue };
                    let level = v["level"].clone();
                    (v["min_level"], v["max_level"], v["chance"], v["weight"]) = (level.clone(), level, Value::Null, json!(r.int("rate")));
                    match r.word("romVer") {
                        Some("TYPE_A") => v["edition"] = json!(EDITIONS[0]),
                        Some("TYPE_B") => v["edition"] = json!(EDITIONS[1]),
                        Some(w) if w != "BOTH" => v["edition"] = json!(snake(w)),
                        _ => {}
                    }
                    if r.int("captureLv") > 0 {
                        v["caught_level"] = json!(r.int("captureLv"));
                    }
                    if let Some(b) = r.row("bossDesc") {
                        v["hp_percent"] = json!(b.int("hpCoef"));
                        let actions: Vec<Value> = (1..=6).filter_map(|i| b.row(&format!("extraAction{i}"))).filter(|a| a.int("action") > 0)
                            .map(|a| json!({"action": a.word("action").map(snake), "when": a.word("timming").map(snake), "value": a.int("value"), "move": move_id(a.int("wazano"))})).collect();
                        if !actions.is_empty() {
                            v["extra_actions"] = json!(actions);
                        }
                    }
                    let mut rewards = Vec::new();
                    for (field, kind) in [("dropTableFix", "fixed"), ("dropTableRandom", "random")] {
                        let key = r.int(field) as u64;
                        if key != 0 {
                            let id = format!("reward/raid_{kind}.{key:016x}");
                            used.entry(id.clone()).or_insert_with(|| format!("{name} ★{stars}"));
                            rewards.push(json!(id));
                        }
                    }
                    v["rewards"] = json!(rewards);
                    slots.push(v);
                }
                if slots.is_empty() {
                    continue;
                }
                let v = json!({"map": null, "stars": stars, "areas": [{"method": "raid", "time": null, "rate": null, "slots": slots}]});
                let (id, title) = if region == "events" { ("encounters/raid.events".to_owned(), "Raids · Event".to_owned()) } else { (format!("encounters/raid.{region}.{stars}"), format!("Raids · {name} ★{stars}")) };
                out.add("encounters", id, title, v);
            }
        }
        for (table, kind, most) in [("RaidFixedRewardItemArray", "fixed", 15), ("RaidLotteryRewardItemArray", "random", 30), ("DeliveryRaidFixedRewardItemArray", "fixed", 15), ("DeliveryRaidLotteryRewardItemArray", "random", 30)] {
            for r in self.sheet(table).iter().flat_map(Sheet::rows) {
                let id = format!("reward/raid_{kind}.{:016x}", r.int("table_name") as u64);
                let name = used.remove(&id).unwrap_or_else(|| format!("{:016x}", r.int("table_name") as u64));
                out.add("rewards", id, name, json!({"kind": format!("raid_{kind}"), "items": list(&r, "reward_item_", most)}));
            }
        }
        // Tables that do not exist would lead nowhere.
        for id in used.into_keys().collect::<std::collections::BTreeSet<_>>() {
            out.add("rewards", id.clone(), id, json!({"kind": "missing", "items": []}));
        }
    }

    /// What Pokémon leave behind, and items for a full Pokédex
    pub fn rewards(&self, out: &mut Dataset) {
        for r in self.sheet("DropItemDataArray").iter().flat_map(Sheet::rows) {
            let id = self.index.pokemon(r.int("devid"));
            let Some(p) = id.as_str().and_then(|i| out.get_mut(i)) else { continue };
            if let Some(i) = r.row("item1").filter(|i| i.int("itemid") > 0) {
                p.value["drops"] = json!([{"item": item_id(i.int("itemid")), "quantity": i.int("num"), "chance": i.int("rate")}]);
            }
        }
        for (table, region) in [("RewardDataArray", "paldea"), ("RewardDataDlc1Array", "kitakami"), ("RewardDataDlc2Array", "blueberry")] {
            let items: Vec<Value> = self.sheet(table).iter().flat_map(Sheet::rows)
                .map(|r| json!({"item": item_id(r.int("itemid")), "quantity": r.int("itemnum"), "caught": r.int("capturenum")})).collect();
            if !items.is_empty() {
                out.add("rewards", format!("reward/pokedex.{region}"), format!("Pokédex · {region}"), json!({"kind": "pokedex", "items": items}));
            }
        }
        for (table, part) in [("HiddenItemDataTableArray", ""), ("HiddenItemDataTable_su1Array", "su1."), ("HiddenItemDataTable_su2Array", "su2."), ("HiddenItemDataTable_lcArray", "lc.")] {
            for r in self.sheet(table).iter().flat_map(Sheet::rows) {
                let Some(key) = r.text("table_Id") else { continue };
                // The chances add up to a thousand.
                let items: Vec<Value> = (1..=10).filter_map(|i| r.row(&format!("item_{i}"))).filter(|i| i.int("itemId") > 0)
                    .map(|i| json!({"item": item_id(i.int("itemId")), "quantity": i.int("dropCount"), "chance": i.int("emergePercent") as f64 / 10.0})).collect();
                out.add("rewards", format!("reward/hidden.{part}{key}"), format!("Fundstelle {key}"), json!({"kind": "hidden_items", "items": items}));
            }
        }
    }

    pub fn shops(&self, texts: &Texts, out: &mut Dataset) {
        let mut offers: HashMap<String, Vec<(i64, Value)>> = HashMap::new();
        for r in self.sheet("LineupDataArray").iter().flat_map(Sheet::rows).filter(|r| r.int("item") > 0) {
            let item = item_id(r.int("item"));
            let price = item.as_str().and_then(|i| out.get(i)).map(|i| i.value["price"].clone());
            let mut v = json!({"item": item, "price": price});
            if let Some(c) = condition(r.word("item_condkind"), r.text("item_condvalue")).as_str() {
                v["condition"] = json!(c);
            }
            offers.entry(r.text("lineupid").unwrap_or_default().to_owned()).or_default().push((r.int("sortnum"), v));
        }
        for r in self.sheet("ShopDataArray").iter().flat_map(Sheet::rows) {
            let (Some(id), Some(lineup)) = (r.text("id"), r.text("lineup")) else { continue };
            let mut list = offers.get(lineup).cloned().unwrap_or_default();
            list.sort_by_key(|o| o.0);
            let points = r.word("payKind") != Some("OKOZUKAI");
            if points {
                for (_, o) in &mut list {
                    o["price"] = o["item"].as_str().and_then(|i| out.get(i)).map_or(Value::Null, |i| i.value["battle_points"].clone());
                }
            }
            let name = r.text("shopName").and_then(|l| texts.name(l)).unwrap_or(id);
            let v = json!({
                "inner_name": id, "currency": if points { json!(r.word("payKind").map(snake)) } else { json!("money") },
                "sells_and_buys": r.word("sellType") == Some("SELL_BUY"), "offers": list.into_iter().map(|o| o.1).collect::<Vec<_>>(),
            });
            out.add("shops", format!("shop/{id}"), name, v);
        }
        let mut menus: BTreeMap<String, Vec<(i64, Value)>> = BTreeMap::new();
        for r in self.sheet("RestaurantMenuDataArray").iter().flat_map(Sheet::rows) {
            let name = r.text("menuname").and_then(|l| texts.name(l)).unwrap_or_default();
            menus.entry(r.text("menuid").unwrap_or_default().to_owned()).or_default().push((r.int("sortnum"), json!({"dish": name, "price": r.int("price")})));
        }
        for r in self.sheet("RestaurantShopDataArray").iter().flat_map(Sheet::rows) {
            let (Some(id), Some(menu)) = (r.text("shopid"), r.text("menuid")) else { continue };
            let mut list = menus.get(menu).cloned().unwrap_or_default();
            list.sort_by_key(|o| o.0);
            let name = r.text("shopname").and_then(|l| texts.name(l)).unwrap_or(id);
            let v = json!({"inner_name": id, "currency": "money", "kind": "restaurant", "dishes": list.into_iter().map(|o| o.1).collect::<Vec<_>>()});
            out.add("shops", format!("shop/{id}"), name, v);
        }
    }

    /// Pokémon one gets, trades, and Pokémon for battles that scripts start
    pub fn gifts(&self, texts: &Texts, out: &mut Dataset) {
        let named = |r: &Row, field: &str| texts.by_hash(r.int(field) as u64).map(|p| texts.get(p)).filter(|n| readable(n)).map(str::to_owned);
        for (table, kind) in [("EventAddPokemonArray", "gift"), ("EventTradePokemonArray", "trade"), ("EventBattlePokemonArray", "battle")] {
            let trades = self.sheet("EventTradeListArray");
            for r in self.sheet(table).iter().flat_map(Sheet::rows) {
                let (Some(label), Some(p)) = (r.text("label"), r.row("pokeData")) else { continue };
                let Some(mut v) = self.member(&p) else { continue };
                v["kind"] = json!(kind);
                v["inner_name"] = json!(label);
                for (field, name) in [("nicknameLabel", "nickname"), ("parentNameLabel", "original_trainer")] {
                    if let Some(n) = named(&p, field) {
                        v[name] = json!(n);
                    }
                }
                if p.int("trainerId") > 0 {
                    v["trainer_id"] = json!(p.int("trainerId"));
                }
                if p.int("dropItem") > 0 {
                    v["drops"] = json!([{"item": item_id(p.int("dropItem")), "quantity": p.int("dropItemNum")}]);
                }
                for t in trades.iter().flat_map(Sheet::rows).filter(|t| kind == "trade" && t.text("receivePoke") == Some(label)) {
                    v["wants"] = self.index.pokemon(t.int("sendPoke_devId"));
                    if t.int("sendPoke_formId") >= 0 {
                        v["wants_form"] = json!(t.int("sendPoke_formId"));
                    }
                }
                let name = v["pokemon"].as_str().and_then(|i| out.get(i)).map_or(label.to_owned(), |p| p.name.clone());
                out.add("gifts", format!("gift/{label}"), name, v);
            }
        }
    }

    /// Places on the map to fly to
    pub fn fly_points(&self, texts: &Texts) -> Vec<FlyPoint> {
        let mut out = Vec::new();
        for (table, region) in [("EventSkyFlyArray", 0), ("EventSudachiOneSkyFlyArray", 1), ("EventSudachi2SkyFlyArray", 2)] {
            for r in self.sheet(table).iter().flat_map(Sheet::rows) {
                let Some(p) = r.row("iconPosition") else { continue };
                let vector = |r: Row| glam::Vec3::new(r.float("x") as f32, r.float("y") as f32, r.float("z") as f32);
                let at = icon_place(vector(p));
                let object = r.text("followSceneName").zip(r.text("followObjectName")).map(|(s, o)| (s.to_owned(), o.to_owned()));
                let offset = r.row("followPositionOffset").map(vector).unwrap_or_default();
                let name = r.text("pointName").and_then(|l| texts.name(l));
                let mut v = Map::new();
                v.insert("inner_name".into(), json!(r.text("ID")));
                v.insert("place".into(), json!(name));
                v.insert("kind".into(), json!(r.word("mapIconKind").map(snake)));
                v.insert("can_fly".into(), json!(r.flag("isIncludeSkyFly")));
                v.insert("shown_by_flag".into(), json!(r.text("releasePointFlagStr")));
                out.push(FlyPoint { region, value: v, at, object, offset });
            }
        }
        out
    }

    /// Pokémon that always stand at the same place, by the key of their point
    pub fn fixed(&self) -> HashMap<String, Value> {
        let sheet = self.sheet("FixedSymbolTableArray");
        let one = |r: Row| {
            let mut v = self.member(&r.row("pokeDataSymbol")?)?;
            if let Some(g) = r.row("pokeGeneration") {
                v["appears_again"] = json!(g.int("repopProbability"));
                if let Some(s) = g.text("requireScenarioId") {
                    v["needs_scenario"] = json!(s);
                }
            }
            if let Some(a) = r.row("pokeAI").and_then(|a| a.text("actionId")) {
                v["movement"] = json!(a.to_lowercase());
            }
            Some((r.text("tableKey")?.to_owned(), v))
        };
        sheet.iter().flat_map(Sheet::rows).filter_map(one).collect()
    }
}

/// The names of the format for the pockets of the bag
fn pocket(word: &str) -> &str {
    match word {
        "drug" => "medicine",
        "ball" => "balls",
        "battle" => "battle_items",
        "nuts" => "berries",
        "other" => "items",
        "waza" => "machines",
        "event" => "key_items",
        "treasure" => "treasures",
        "material" => "materials",
        w => w,
    }
}

fn terrain(biome: &str) -> &str {
    match biome {
        "GRASS" => "grass",
        "FOREST" => "forest",
        "TOWN" => "town",
        "DESERT" => "desert",
        "MOUNTAIN" => "mountain",
        "SNOW" => "snow",
        "SWAMP" => "swamp",
        "LAKE" => "lake",
        "RIVER" => "river",
        "OSEAN" => "ocean",
        "UNDERGROUND" => "underground",
        "ROCKY" => "rocks",
        "CAVE" => "cave",
        "BEACH" => "beach",
        "FLOWER" => "flowers",
        "BAMBOO" => "bamboo",
        "WASTELAND" => "wasteland",
        "VOLCANO" => "volcano",
        "MINE" => "mine",
        "OLIVE" => "olive_grove",
        "RUINS" => "ruins",
        "CAVE_WATER" => "cave_water",
        _ => "crystals",
    }
}

fn region(word: &str) -> Option<&'static str> {
    match word {
        "SUDACHI1" => Some("kitakami"),
        "SUDACHI2" => Some("blueberry"),
        _ => None,
    }
}

/// "gymbadgenum: BADGE1", or nothing
fn condition(kind: Option<&str>, value: Option<&str>) -> Value {
    match (kind.filter(|k| *k != "NONE"), value) {
        (Some(k), Some(v)) => json!(format!("{}: {v}", snake(k))),
        _ => Value::Null,
    }
}

/// Area of a region by its number in the lists of wild Pokémon
pub fn area_name(region: usize, number: u32) -> String {
    match region {
        0 => format!("a_w{number:02}"),
        1 => format!("a_su01{number:02}"),
        _ => format!("a_su02{number:02}"),
    }
}

pub struct Area {
    pub name: String,
    pub inner: String,
    /// "main", "sub", "inside", "dungeon", "location"
    pub kind: &'static str,
    pub region: usize,
    pub levels: [i64; 2],
    pub value: Value,
}

pub struct FlyPoint {
    pub region: usize,
    pub value: Map<String, Value>,
    /// Place of the icon, if the table has one
    pub at: Option<glam::Vec3>,
    /// Scene and object that the icon is at instead
    pub object: Option<(String, String)>,
    pub offset: glam::Vec3,
}

/// The table of the map counts z to the south, the scenes to the north. Icons
/// without a place are at zero.
fn icon_place(v: glam::Vec3) -> Option<glam::Vec3> {
    (v != glam::Vec3::ZERO).then(|| glam::Vec3::new(v.x, v.y, -v.z))
}

/// Areas by their inner names
pub type Areas = BTreeMap<String, Area>;

/// Reads the areas of all regions with their names, music and rules.
pub fn areas(p: &Paldea, texts: &Texts) -> Areas {
    let mut out = Areas::new();
    for (kind, word) in [("Main", "main"), ("Sub", "sub"), ("Inside", "inside"), ("Dungeon", "dungeon")].into_iter().map(|(a, b)| (format!("Field{a}Area"), b)).chain([("FieldLocation".to_owned(), "location")]) {
        for (end, region) in [("", 0), ("_su1", 1), ("_su2", 2)] {
            for r in p.sheet(&format!("{kind}{end}Array")).iter().flat_map(Sheet::rows) {
                let (Some(inner), Some(i)) = (r.text("name"), r.row("areaInfo")) else { continue };
                let label = |f: &str| i.text(f).and_then(|l| texts.name(l));
                let (main, sub) = (label("locationNameMain"), label("locationNameSub"));
                let rules: Vec<String> = i.names().filter(|n| n.starts_with("no") && i.flag(n)).map(snake).collect();
                let value = json!({
                    "inner_name": inner, "place": main, "part": sub, "area_kind": word, "environment": i.word("type").map(|t| if t == "Field" { "world".to_owned() } else { snake(t) }), "music_name": i.text("bgm"),
                    "weather": i.text("weatherTable"), "rules": rules, "terrain": i.word("baseBiome").filter(|b| *b != "none").map(snake),
                });
                let levels = [i.int("minEncLv") + i.int("adjustEncLv"), i.int("maxEncLv") + i.int("adjustEncLv")];
                let name = main.or(sub).unwrap_or(inner).to_owned();
                out.entry(inner.to_owned()).or_insert(Area { name, inner: inner.to_owned(), kind: word, region, levels, value });
            }
        }
    }
    out
}

/// Id of the shop that a door leads to: "boot_shop_pan_00" -> "shop/shop_pan_00"
pub fn shop_of(door: &str, out: &Dataset) -> Option<String> {
    let id = door.strip_prefix("boot_")?;
    let tries = [id.to_owned(), id.replacen("shop_shop_", "", 1), id.replacen("shop_shop_", "shop_", 1), format!("{id}_lineup1")];
    tries.iter().map(|t| format!("shop/{t}")).find(|t| out.get(t).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_the_schema_become_words_of_the_format() {
        assert_eq!((snake("RecvPoison"), snake("SELL_BUY"), snake("noFly"), snake("PpSelTgt")), ("recv_poison".into(), "sell_buy".into(), "no_fly".into(), "pp_sel_tgt".into()));
        assert_eq!((tera(0), tera(1), tera(101), tera(2)), (Value::Null, json!("random"), json!("stellar"), json!("type/0")));
        assert_eq!((area_name(0, 4), area_name(1, 10), area_name(2, 3)), ("a_w04".into(), "a_su0110".into(), "a_su0203".into()));
        assert_eq!((condition(Some("NONE"), Some("x")), condition(Some("BADGE"), Some("1"))), (Value::Null, json!("badge: 1")));
    }

    #[test]
    fn icons_of_the_map_are_mirrored() {
        use glam::Vec3;
        assert_eq!(icon_place(Vec3::new(1484.5, 208.0, 2541.0)), Some(Vec3::new(1484.5, 208.0, -2541.0)));
        assert_eq!(icon_place(Vec3::ZERO), None);
    }

    #[test]
    fn doors_lead_to_shops() {
        let mut d = Dataset::default();
        for id in ["shop/shop_pan_00", "shop/restaurant02", "shop/shop_delibird_00_lineup1"] {
            d.add("shops", id, "", json!({}));
        }
        assert_eq!(shop_of("boot_shop_pan_00", &d).as_deref(), Some("shop/shop_pan_00"));
        assert_eq!(shop_of("boot_shop_shop_restaurant02", &d).as_deref(), Some("shop/restaurant02"));
        assert_eq!(shop_of("boot_shop_delibird_00", &d).as_deref(), Some("shop/shop_delibird_00_lineup1"));
        assert_eq!(shop_of("boot_shop_shop_bag_01", &d), None);
    }
}
