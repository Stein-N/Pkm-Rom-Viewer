//! The tools themselves: finding, looking at and exporting assets.

use super::Output;
use crate::audio::Sound;
use crate::batch::{self, Progress};
use crate::folders::{self, Folders, Stored};
use crate::gamedata::{self, Dataset};
use crate::games::{self, Info, State};
use crate::library::{self, Asset, Kind, LoadedModel, Source};
use crate::naming;
use crate::render::{self, Camera, Renderer, ViewOptions};
use crate::scene::Texture;
use crate::world::World;
use anyhow::{Context, Result, bail, ensure};
use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Games kept open, since opening takes seconds and agents ask many times
const OPEN: usize = 2;
const KINDS: [(&str, Kind); 4] = [("model", Kind::Model), ("texture", Kind::Texture), ("sound", Kind::Sound), ("map", Kind::World)];

#[derive(Default)]
pub struct Tools {
    folders: Option<Folders>,
    open: Vec<(PathBuf, Arc<dyn Source>)>,
    renderer: Option<Renderer>,
}

pub fn list() -> Value {
    let game = json!({"type": "string", "description": "Title of the game or a unique part of it (German title or file name), or the path of a ROM or extracted game folder"});
    let kind = json!({"type": "string", "enum": ["model", "texture", "sound", "map"]});
    let ids = json!({"type": "array", "items": {"type": "integer"}, "description": "Ids from search_assets"});
    let group = json!({"type": "string", "description": "Exact name of a group from list_groups"});
    let query = json!({"type": "string", "description": "Words that all have to occur in name, internal path or group, ignoring case"});
    let variant = json!({"type": "integer", "minimum": 0, "description": "Look of a model (e.g. 1 = shiny) or map (e.g. season), see asset_info. Default 0"});
    let read = json!({"readOnlyHint": true, "openWorldHint": false});
    let table = json!({"type": "string", "enum": gamedata::TABLES.map(|t| t.0)});
    json!([
        {
            "name": "list_games", "title": "List games", "annotations": read,
            "description": "Lists the user's games with their console and whether they can be read.",
            "inputSchema": {"type": "object", "additionalProperties": false}
        },
        {
            "name": "list_groups", "title": "List groups", "annotations": read,
            "description": "Lists the groups (categories) of a game with the number of assets, to get an overview before searching. Opening a game takes a few seconds the first time.",
            "inputSchema": {"type": "object", "properties": {"game": game, "kind": kind}, "required": ["game"], "additionalProperties": false}
        },
        {
            "name": "search_assets", "title": "Search assets", "annotations": read,
            "description": "Finds models, textures, sounds and maps of a game by name, internal path and group. Names of Pokémon, items, moves and places are mostly German. The ids stay the same as long as the game file and the version of this program do.",
            "inputSchema": {"type": "object", "properties": {
                "game": game, "query": query, "kind": kind, "group": group,
                "limit": {"type": "integer", "minimum": 1, "maximum": 500, "description": "Default 50"},
                "offset": {"type": "integer", "minimum": 0}
            }, "required": ["game"], "additionalProperties": false}
        },
        {
            "name": "asset_info", "title": "Describe an asset", "annotations": read,
            "description": "Details of one asset. Models: size in meters, bones, variants, textures and all animations with length. Textures: size and format of each picture. Sounds: length and format. Maps: variants.",
            "inputSchema": {"type": "object", "properties": {"game": game, "id": {"type": "integer"}, "variant": variant}, "required": ["game", "id"], "additionalProperties": false}
        },
        {
            "name": "preview_assets", "title": "Preview assets", "annotations": read,
            "description": "Shows models and textures as a picture. Several ids give one sheet, row by row, to pick the right asset. Not for sounds and maps.",
            "inputSchema": {"type": "object", "properties": {
                "game": game, "ids": {"type": "array", "items": {"type": "integer"}, "minItems": 1, "maxItems": 25},
                "variant": variant,
                "animation": {"type": "string", "description": "Part of the name of an animation to pose models with"},
                "time": {"type": "number", "minimum": 0, "maximum": 1, "description": "Point in the animation, 0 is the start and 1 the end. Default 0.5"},
                "yaw": {"type": "number", "description": "Turns the camera around the model, in degrees"},
                "pitch": {"type": "number", "description": "Height of the camera, in degrees; 90 is from above"}
            }, "required": ["game", "ids"], "additionalProperties": false}
        },
        {
            "name": "export_assets", "title": "Export assets",
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false},
            "description": "Writes assets to disk and returns the paths of the files: models as GLB with skeleton, textures and animations (made for Godot, opens in Blender as well), textures as PNG, sounds as WAV, maps as GLB. Choose them by `ids`, or by `kind` together with `group` and/or `query`. Files of the same name are replaced.",
            "inputSchema": {"type": "object", "properties": {
                "game": game, "ids": ids, "kind": kind, "group": group, "query": query, "variant": variant,
                "animations": {"type": "array", "items": {"type": "string"}, "description": "Only animations whose name contains one of these; an empty list exports none. Default: all"},
                "folder": {"type": "string", "description": "Absolute path of the target folder. Default: the user's export folder for this game. Every file has a fixed place in it: `models`, `textures`, `sounds` or `maps`, then a folder per group. File and group names are English, in lower case ASCII with underscores"},
                "max": {"type": "integer", "minimum": 1, "description": "Refuses to export more assets than this. Default 200"}
            }, "required": ["game"], "additionalProperties": false}
        },
        {
            "name": "list_tables", "title": "List data tables", "annotations": read,
            "description": "Lists the tables of game data (Pokémon values, moves, items, trainers, encounters, maps, texts, scripts, ...) with the number of records and the fields of each. Only for games whose data can be read.",
            "inputSchema": {"type": "object", "properties": {"game": game}, "required": ["game"], "additionalProperties": false}
        },
        {
            "name": "search_data", "title": "Search game data", "annotations": read,
            "description": "Finds records by name, id, text and the names of everything they refer to: `pikachu` in `encounters` gives the places where it lives, `giveitem potion` in `scripts` the scripts that hand one out. Matches in the name come first. Texts are in the language of the game file; Pokémon and most places are also found by their German name.",
            "inputSchema": {"type": "object", "properties": {
                "game": game, "query": {"type": "string", "description": "Words that all have to occur, ignoring case. Empty lists everything"}, "table": table,
                "fields": {"type": "array", "items": {"type": "string"}, "description": "Fields to include in the results, e.g. [\"types\", \"stats\"]"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 500, "description": "Default 50"},
                "offset": {"type": "integer", "minimum": 0}
            }, "required": ["game"], "additionalProperties": false}
        },
        {
            "name": "read_data", "title": "Read game data", "annotations": read,
            "description": "Returns whole records by id, e.g. `pokemon/25`, `map/24.4`, `script/15.4037`. Records refer to each other by these ids; `names` tells what the ids in the records stand for. Maps have a grid of walkable fields, people, warps, signs and triggers.",
            "inputSchema": {"type": "object", "properties": {
                "game": game, "ids": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 50},
                "used_by": {"type": "boolean", "description": "Also lists the records that refer to these. Default false"},
                "language": {"type": "string", "description": "Code from list_tables such as `en`: adds `texts` with the texts of these records, and those they show, in that language. Only games for the Switch have several"}
            }, "required": ["game", "ids"], "additionalProperties": false}
        },
        {
            "name": "export_data", "title": "Export game data",
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false},
            "description": "Writes the game data as JSON files (UTF-8), one per table and one per map, with an index.json that lists them. Made to be loaded by an engine such as Godot. Files of an earlier export are replaced.",
            "inputSchema": {"type": "object", "properties": {
                "game": game, "tables": {"type": "array", "items": table, "description": "Default: all"},
                "folder": {"type": "string", "description": "Absolute path of the target folder. Default: `data` in the user's export folder for this game"}
            }, "required": ["game"], "additionalProperties": false}
        }
    ])
}

impl Tools {
    pub fn new(folders: Option<Folders>) -> Self {
        Self { folders, ..Default::default() }
    }

    pub fn call(&mut self, name: &str, args: &Value, progress: &Progress) -> Result<Output> {
        match name {
            "list_games" => self.games(),
            "list_groups" => self.groups(args),
            "search_assets" => self.search(args),
            "asset_info" => self.info(args),
            "preview_assets" => self.preview(args),
            "export_assets" => self.export(args, progress),
            "list_tables" => self.tables(args),
            "search_data" => self.search_data(args),
            "read_data" => self.read_data(args),
            "export_data" => self.export_data(args),
            _ => bail!("unknown tool"),
        }
    }

    fn folders(&self) -> Result<Folders> {
        if let Some(f) = &self.folders {
            return Ok(f.clone());
        }
        match Folders::load(&folders::settings()) {
            Stored::Found(f) => Ok(f),
            Stored::Missing(p) => bail!("The folder {} is not available. Is the drive connected?", p.display()),
            Stored::Nothing => bail!("The user has not chosen a folder for games yet. They have to start the program once, or give the path of a ROM as `game`."),
        }
    }

    fn all_games(&self) -> Result<Vec<Info>> {
        Ok(library::discover(&self.folders()?.games()).iter().map(|p| games::identify(p)).collect())
    }

    fn games(&self) -> Result<Output> {
        let list = self.all_games()?.into_iter().map(|g| {
            json!({"title": g.title, "console": g.system.label(), "year": g.year, "readable": g.state == State::Ready, "path": g.path})
        });
        Ok(Output::data(json!({"games": list.collect::<Vec<_>>()})))
    }

    /// Opens the game the arguments ask for, or takes it from the last calls.
    fn open(&mut self, args: &Value) -> Result<(PathBuf, Arc<dyn Source>)> {
        let wanted = args["game"].as_str().filter(|g| !g.trim().is_empty()).context("`game` is missing")?;
        let path = if Path::new(wanted).is_absolute() { PathBuf::from(wanted) } else { self.find(wanted)? };
        if let Some(i) = self.open.iter().position(|o| o.0 == path) {
            let found = self.open.remove(i);
            self.open.push(found.clone());
            return Ok(found);
        }
        ensure!(path.exists(), "{} does not exist", path.display());
        if self.open.len() >= OPEN {
            self.open.remove(0);
        }
        let source: Arc<dyn Source> = library::open(&path)?.into();
        self.open.push((path.clone(), source.clone()));
        Ok((path, source))
    }

    fn find(&self, wanted: &str) -> Result<PathBuf> {
        let games = self.all_games()?;
        let titles = |list: &[&Info]| list.iter().map(|g| g.title.as_str()).collect::<Vec<_>>().join(", ");
        let game = pick(&games, wanted).map_err(|found| match found.len() {
            0 => anyhow::anyhow!("No game matches „{wanted}“. There are: {}", titles(&games.iter().collect::<Vec<_>>())),
            _ => anyhow::anyhow!("„{wanted}“ matches several games: {}", titles(&found)),
        })?;
        ensure!(game.state == State::Ready, "{} is encrypted and cannot be read.", game.title);
        Ok(game.path.clone())
    }

    fn groups(&mut self, args: &Value) -> Result<Output> {
        let kind = kind(args)?;
        let (_, source) = self.open(args)?;
        let mut groups: BTreeMap<(Kind, &str), usize> = BTreeMap::new();
        source.assets().iter().filter(|a| kind.is_none_or(|k| k == a.kind)).for_each(|a| *groups.entry((a.kind, &a.group)).or_default() += 1);
        let list = groups.into_iter().map(|((k, g), n)| json!({"kind": label(k), "group": g, "count": n}));
        Ok(Output::data(json!({"game": source.title(), "groups": list.collect::<Vec<_>>()})))
    }

    fn search(&mut self, args: &Value) -> Result<Output> {
        let filter = Filter::new(args)?;
        let (_, source) = self.open(args)?;
        let found = filter.apply(source.assets());
        let (limit, offset) = page(args);
        let list = found.iter().skip(offset).take(limit).map(|&i| entry(source.assets(), i));
        let mut out = json!({"total": found.len(), "assets": list.collect::<Vec<_>>()});
        if offset + limit < found.len() {
            out["next_offset"] = (offset + limit).into();
        }
        Ok(Output::data(out))
    }

    fn info(&mut self, args: &Value) -> Result<Output> {
        let (_, source) = self.open(args)?;
        let i = asset(&*source, args["id"].as_u64().context("`id` is missing")?)?;
        let variant = variant(args);
        let mut out = entry(source.assets(), i);
        let pictures = |list: &[Texture]| -> Vec<Value> {
            list.iter().map(|t| json!({"name": t.name, "width": t.width, "height": t.height, "format": t.format})).collect()
        };
        match source.assets()[i].kind {
            Kind::Model => {
                let LoadedModel { model, clips, variants } = source.load_model(i, variant)?;
                let (lo, hi) = model.bounds(&model.rest_pose());
                out["size_in_meters"] = json!(((hi - lo) * source.unit()).to_array().map(|v| rounded(v, 1000.0)));
                out["triangles"] = (model.indices.len() / 3).into();
                out["bones"] = model.rest.len().into();
                out["variants"] = variants.into();
                out["textures"] = pictures(&model.textures).into();
                let clip = |c: &crate::scene::NamedClip| {
                    json!({"name": c.name, "type": c.kind, "seconds": rounded(c.clip.frames() / c.clip.fps(), 100.0)})
                };
                out["animations"] = clips.iter().map(clip).collect::<Vec<_>>().into();
            }
            Kind::Texture => out["textures"] = pictures(&source.load_textures(i)?).into(),
            Kind::Sound => {
                let s = source.load_sound(i)?;
                out["seconds"] = rounded(s.duration(), 100.0).into();
                (out["rate"], out["channels"], out["format"]) = (s.rate.into(), s.channels.into(), s.format.into());
            }
            Kind::World => {
                let w = source.load_world(i, variant)?;
                out["variants"] = w.variants.into();
                out["places"] = w.places.iter().map(|p| p.name.clone()).collect::<Vec<_>>().into();
            }
        }
        Ok(Output::data(out))
    }

    fn preview(&mut self, args: &Value) -> Result<Output> {
        let (_, source) = self.open(args)?;
        let ids = ids(&*source, args)?.context("`ids` is missing")?;
        ensure!((1..=25).contains(&ids.len()), "between 1 and 25 ids are possible");
        let columns = (ids.len() as f32).sqrt().ceil() as u32;
        let cell = match columns {
            1 => 640,
            2 => 400,
            _ => 256,
        };
        let mut sheet = RgbaImage::from_pixel(cell * columns, cell * (ids.len() as u32).div_ceil(columns), Rgba([18, 19, 22, 255]));
        let mut lines = Vec::new();
        for (n, &i) in ids.iter().enumerate() {
            let a = &source.assets()[i];
            let mut line = format!("{}. id {i}: {} ({})", n + 1, a.name, a.group);
            match self.picture(&*source, i, args, cell - 4) {
                Ok(p) => {
                    let (x, y) = (n as u32 % columns * cell + 2, n as u32 / columns * cell + 2);
                    let (dx, dy) = ((cell - 4 - p.width()) / 2, (cell - 4 - p.height()) / 2);
                    imageops::overlay(&mut sheet, &p, (x + dx).into(), (y + dy).into());
                }
                Err(e) if ids.len() == 1 => return Err(e),
                Err(e) => line += &format!(" - no picture: {e:#}"),
            }
            lines.push(line);
        }
        let mut png = std::io::Cursor::new(Vec::new());
        sheet.write_to(&mut png, image::ImageFormat::Png)?;
        let text = format!("Row by row, {columns} per row:\n{}", lines.join("\n"));
        let content = vec![
            json!({"type": "text", "text": text}),
            json!({"type": "image", "data": base64(png.get_ref()), "mimeType": "image/png"}),
        ];
        Ok(Output { content, data: None })
    }

    /// A picture of a model or texture that fits into a square
    fn picture(&mut self, source: &dyn Source, i: usize, args: &Value, size: u32) -> Result<RgbaImage> {
        match source.assets()[i].kind {
            Kind::Model => {
                let LoadedModel { model, clips, .. } = source.load_model(i, variant(args))?;
                ensure!(!model.indices.is_empty(), "the model has no geometry");
                let mut pose = model.rest_pose();
                if let Some(name) = args["animation"].as_str() {
                    let lower = name.to_lowercase();
                    let c = clips.iter().find(|c| c.name.to_lowercase().contains(&lower));
                    let c = &c.with_context(|| format!("there is no animation „{name}“"))?.clip;
                    let time = args["time"].as_f64().unwrap_or(0.5).clamp(0.0, 1.0) as f32;
                    c.apply(&model, (c.frames() - 1.0).max(0.0) * time, &mut pose);
                }
                let mut camera = Camera::frame(model.bounds(&pose), 1.0);
                let angle = |name: &str| args[name].as_f64().map(|v| (v as f32).to_radians());
                camera.yaw = angle("yaw").unwrap_or(camera.yaw);
                camera.pitch = angle("pitch").unwrap_or(camera.pitch).clamp(-1.54, 1.54);
                if self.renderer.is_none() {
                    self.renderer = Some(render::headless()?);
                }
                let r = self.renderer.as_mut().context("no renderer")?;
                r.set_model(Some(&model));
                let options = ViewOptions { grid: false, background: [0.2, 0.22, 0.26], ..Default::default() };
                r.render(&model, &pose, &camera, &options, [size; 2]);
                r.read_back()
            }
            Kind::Texture => {
                let mut t = source.load_textures(i)?.into_iter().next().context("the texture is empty")?;
                if t.is_invisible() {
                    t.make_opaque();
                }
                let p = RgbaImage::from_raw(t.width, t.height, t.rgba).context("the texture is damaged")?;
                let k = size as f32 / p.width().max(p.height()).max(1) as f32;
                // Whole numbers keep pixel art sharp.
                let (k, filter) = if k >= 1.0 { (k.floor().min(8.0), FilterType::Nearest) } else { (k, FilterType::Triangle) };
                let [w, h] = [p.width(), p.height()].map(|v| ((v as f32 * k) as u32).clamp(1, size));
                let p = imageops::resize(&p, w, h, filter);
                let mut ground = RgbaImage::from_fn(w, h, |x, y| {
                    let v = if (x / 8 + y / 8) % 2 == 0 { 92 } else { 108 };
                    Rgba([v, v, v, 255])
                });
                imageops::overlay(&mut ground, &p, 0, 0);
                Ok(ground)
            }
            _ => bail!("sounds and maps have no preview"),
        }
    }

    /// Values, maps, texts and scripts of the game the arguments ask for
    fn data(&mut self, args: &Value) -> Result<(PathBuf, Arc<dyn Source>, Arc<Dataset>)> {
        let (path, source) = self.open(args)?;
        let data = source.data().context("The data of this game cannot be read yet, only its models, pictures and sounds.")?;
        Ok((path, source, data))
    }

    fn tables(&mut self, args: &Value) -> Result<Output> {
        let (_, source, data) = self.data(args)?;
        let list = data.tables().map(|(id, _, list)| {
            let fields: BTreeSet<&String> = list.iter().filter_map(|r| r.value.as_object()).flat_map(|o| o.keys()).collect();
            json!({"table": id, "count": list.len(), "fields": fields, "example": list.first().map(|r| &r.id)})
        });
        let mut out = json!({"game": source.title(), "tables": list.collect::<Vec<_>>(), "notes": data.notes});
        if !data.languages.is_empty() {
            out["languages"] = data.languages.iter().map(|l| l.code).collect();
        }
        Ok(Output::data(out))
    }

    fn search_data(&mut self, args: &Value) -> Result<Output> {
        let table = args["table"].as_str();
        ensure!(table.is_none_or(|t| gamedata::TABLES.iter().any(|k| k.0 == t)), "unknown table „{}“", table.unwrap_or_default());
        let (_, _, data) = self.data(args)?;
        let found = data.search(table, args["query"].as_str().unwrap_or_default());
        let (limit, offset) = page(args);
        let fields: Vec<&str> = args["fields"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let list = found.iter().skip(offset).take(limit).map(|r| {
            let mut out = json!({"id": r.id, "name": data.label(&r.id)});
            fields.iter().filter(|f| !r.value[**f].is_null()).for_each(|f| out[*f] = r.value[*f].clone());
            out
        });
        let mut out = json!({"total": found.len(), "records": list.collect::<Vec<_>>()});
        if offset + limit < found.len() {
            out["next_offset"] = (offset + limit).into();
        }
        Ok(Output::data(out))
    }

    fn read_data(&mut self, args: &Value) -> Result<Output> {
        let (_, _, data) = self.data(args)?;
        let ids: Vec<&str> = args["ids"].as_array().context("`ids` is missing")?.iter().filter_map(Value::as_str).collect();
        ensure!((1..=50).contains(&ids.len()), "between 1 and 50 ids are possible");
        let language = match args["language"].as_str() {
            Some(code) => Some(data.languages.iter().position(|l| l.code == code).with_context(|| format!("There are no texts for the language „{code}“."))?),
            None => None,
        };
        let (mut records, mut names) = (Vec::new(), serde_json::Map::new());
        let mut texts = serde_json::Map::new();
        for id in ids {
            let r = data.get(id).with_context(|| format!("There is no record „{id}“. Get the ids from search_data."))?;
            gamedata::references(&r.value, &mut |to| {
                if to != id && data.get(to).is_some() {
                    names.insert(to.to_owned(), data.label(to).into());
                }
                if let Some(t) = language.and_then(|_| data.text(to, language)) {
                    texts.insert(to.to_owned(), t.into());
                }
            });
            if let Some(t) = language.and_then(|_| data.text(id, language)) {
                texts.insert(id.to_owned(), t.into());
            }
            let mut value = r.value.clone();
            if args["used_by"].as_bool() == Some(true) {
                value["referred_to_by"] = data.users(id).iter().take(200).map(|u| json!({"id": u.id, "name": data.label(&u.id)})).collect();
            }
            records.push(value);
        }
        let mut out = json!({"records": records, "names": names});
        if language.is_some() {
            out["texts"] = texts.into();
        }
        Ok(Output::data(out))
    }

    fn export_data(&mut self, args: &Value) -> Result<Output> {
        let folder = folder(args)?;
        let only: Option<Vec<String>> = args["tables"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_owned).collect());
        let (path, source, data) = self.data(args)?;
        let folder = match folder {
            Some(f) => f,
            None => self.folders()?.export(&games::identify(&path).title).join(naming::DATA),
        };
        let files = gamedata::export::export(&data, &source.title(), source.assets(), only.as_deref(), &folder)?;
        // There are hundreds of maps; the index lists them.
        let files: Vec<PathBuf> = files.into_iter().filter(|f| f.parent() == Some(&folder)).map(|p| p.components().collect()).collect();
        Ok(Output::data(json!({"folder": folder.components().collect::<PathBuf>(), "files": files, "maps": folder.join("maps").is_dir()})))
    }

    fn export(&mut self, args: &Value, progress: &Progress) -> Result<Output> {
        let filter = Filter::new(args)?;
        let folder = folder(args)?;
        let (path, source) = self.open(args)?;
        let chosen = match ids(&*source, args)? {
            Some(list) => list,
            None => {
                ensure!(filter.kind.is_some() && (filter.group.is_some() || !filter.words.is_empty()), "Give `ids`, or `kind` together with `group` or `query`.");
                filter.apply(source.assets())
            }
        };
        let max = args["max"].as_u64().unwrap_or(200) as usize;
        ensure!(!chosen.is_empty(), "Nothing matches.");
        ensure!(chosen.len() <= max, "{} assets match, more than `max` ({max}). Narrow the choice or raise `max`.", chosen.len());
        let folder = match folder {
            Some(f) => f,
            None => self.folders()?.export(&games::identify(&path).title),
        };
        let keep = args["animations"].as_array().map(|l| l.iter().filter_map(Value::as_str).map(str::to_lowercase).collect());
        let source = Chosen { source, keep };
        let (mut files, mut failed, mut notes) = (Vec::new(), Vec::new(), Vec::new());
        // An export writes one kind at a time.
        for (_, kind) in KINDS {
            let list: Vec<usize> = chosen.iter().copied().filter(|&i| source.assets()[i].kind == kind).collect();
            if list.is_empty() {
                continue;
            }
            let s = batch::export(&source, &list, variant(args), &folder, progress)?;
            // With one kind of separator
            files.extend(s.paths.iter().map(|p| p.components().collect::<PathBuf>()));
            failed.extend(s.failed.into_iter().map(|(name, why)| json!({"name": name, "reason": why})));
            notes.extend(s.notes.into_keys());
        }
        let mut out = json!({"exported": files.len(), "files": files});
        if !failed.is_empty() {
            out["failed"] = failed.into();
        }
        if !notes.is_empty() {
            out["notes"] = notes.into();
        }
        Ok(Output::data(out))
    }
}

/// Number of results and where they start
fn page(args: &Value) -> (usize, usize) {
    let number = |name: &str, default| args[name].as_u64().map_or(default, |v| v as usize);
    (number("limit", 50).clamp(1, 500), number("offset", 0))
}

/// The target folder, if one is given
fn folder(args: &Value) -> Result<Option<PathBuf>> {
    let Some(f) = args["folder"].as_str() else { return Ok(None) };
    ensure!(Path::new(f).is_absolute(), "`folder` has to be an absolute path");
    Ok(Some(PathBuf::from(f)))
}

/// The game meant by a title, a file name or a part of them. Otherwise all
/// candidates.
fn pick<'a>(games: &'a [Info], wanted: &str) -> Result<&'a Info, Vec<&'a Info>> {
    let plain = |s: &str| s.to_lowercase().replace('’', "'").replace('é', "e");
    let wanted = plain(wanted);
    let names = |g: &Info| [plain(&g.title), plain(&games::display_name(&g.path)), plain(&g.path.file_name().unwrap_or_default().to_string_lossy())];
    let tests: [&dyn Fn(&str) -> bool; 3] = [
        &|n| n == wanted,
        // "Pokémon Schwarze Edition" is not meant by the one that goes on with "2".
        &|n| n.split([' ', '-', '_', ':', ',']).collect::<Vec<_>>().ends_with(&wanted.split([' ', '-', '_', ':', ',']).collect::<Vec<_>>()),
        &|n| wanted.split_whitespace().all(|w| n.contains(w)),
    ];
    let mut found = Vec::new();
    for test in tests {
        found = games.iter().filter(|g| names(g).iter().any(|n| test(n))).collect();
        // Of two copies, the one that can be read
        if found.len() > 1 && found.iter().filter(|g| g.state == State::Ready).count() == 1 {
            found.retain(|g| g.state == State::Ready);
        }
        if let [one] = found[..] {
            return Ok(one);
        }
        if !found.is_empty() {
            break;
        }
    }
    Err(found)
}

/// Without the digits that only come from the conversion
fn rounded(v: f32, steps: f64) -> f64 {
    (v as f64 * steps).round() / steps
}

fn label(kind: Kind) -> &'static str {
    KINDS.iter().find(|k| k.1 == kind).map_or("", |k| k.0)
}

fn kind(args: &Value) -> Result<Option<Kind>> {
    let Some(name) = args["kind"].as_str() else { return Ok(None) };
    Ok(Some(KINDS.iter().find(|k| k.0 == name).with_context(|| format!("unknown kind „{name}“"))?.1))
}

fn variant(args: &Value) -> usize {
    args["variant"].as_u64().unwrap_or(0) as usize
}

fn asset(source: &dyn Source, id: u64) -> Result<usize> {
    ensure!((id as usize) < source.assets().len(), "There is no asset {id}. Get the ids from search_assets.");
    Ok(id as usize)
}

fn ids(source: &dyn Source, args: &Value) -> Result<Option<Vec<usize>>> {
    let Some(list) = args["ids"].as_array() else { return Ok(None) };
    let mut out = Vec::new();
    for v in list {
        let i = asset(source, v.as_u64().context("`ids` have to be numbers")?)?;
        if !out.contains(&i) {
            out.push(i);
        }
    }
    Ok(Some(out))
}

fn entry(assets: &[Asset], i: usize) -> Value {
    let a = &assets[i];
    json!({"id": i, "kind": label(a.kind), "group": a.group, "name": a.name, "path": a.path})
}

struct Filter {
    kind: Option<Kind>,
    group: Option<String>,
    words: Vec<String>,
}

impl Filter {
    fn new(args: &Value) -> Result<Self> {
        let words = args["query"].as_str().unwrap_or_default().to_lowercase().split_whitespace().map(str::to_owned).collect();
        Ok(Self { kind: kind(args)?, group: args["group"].as_str().map(str::to_owned), words })
    }

    fn apply(&self, assets: &[Asset]) -> Vec<usize> {
        let fits = |a: &Asset| {
            let hay = format!("{} {} {}", a.name, a.path, a.group).to_lowercase();
            self.kind.is_none_or(|k| k == a.kind) && self.group.as_ref().is_none_or(|g| *g == a.group) && self.words.iter().all(|w| hay.contains(w))
        };
        assets.iter().enumerate().filter(|(_, a)| fits(a)).map(|(i, _)| i).collect()
    }
}

/// A game whose models only have some of their animations
struct Chosen {
    source: Arc<dyn Source>,
    keep: Option<Vec<String>>,
}

impl Source for Chosen {
    fn unit(&self) -> f32 {
        self.source.unit()
    }
    fn world_unit(&self) -> f32 {
        self.source.world_unit()
    }
    fn title(&self) -> String {
        self.source.title()
    }
    fn platform(&self) -> &'static str {
        self.source.platform()
    }
    fn assets(&self) -> &[Asset] {
        self.source.assets()
    }
    fn credits(&self) -> Option<String> {
        self.source.credits()
    }
    fn has_data(&self) -> bool {
        self.source.has_data()
    }
    fn data(&self) -> Option<Arc<Dataset>> {
        self.source.data()
    }
    fn load_model(&self, asset: usize, variant: usize) -> Result<LoadedModel> {
        let mut m = self.source.load_model(asset, variant)?;
        if let Some(keep) = &self.keep {
            m.clips.retain(|c| keep.iter().any(|k| c.name.to_lowercase().contains(k)));
        }
        Ok(m)
    }
    fn load_textures(&self, asset: usize) -> Result<Vec<Texture>> {
        self.source.load_textures(asset)
    }
    fn load_sound(&self, asset: usize) -> Result<Sound> {
        self.source.load_sound(asset)
    }
    fn load_world(&self, asset: usize, variant: usize) -> Result<World> {
        self.source.load_world(asset, variant)
    }
}

fn base64(d: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let v = (0..3).fold(0, |v, i| v << 8 | *c.get(i).unwrap_or(&0) as usize);
        for i in 0..4 {
            out.push(if i <= c.len() { SIGNS[v >> (18 - 6 * i) & 63] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games::System;

    #[test]
    fn games_are_picked_by_title_or_file() {
        let game = |title: &str, file: &str| Info {
            path: Path::new("x").join(file), title: title.into(), system: System::Ds, code: String::new(), year: None, state: State::Ready,
        };
        let games = [
            game("Pokémon Weiße Edition", "White.nds"), game("Pokémon Weiße Edition 2", "White 2.nds"),
            game("Pokémon Karmesin", "Scarlet"), game("Pokémon: Let’s Go, Evoli!", "Eevee"),
        ];
        let title = |w: &str| pick(&games, w).map(|g| g.title.as_str()).map_err(|f| f.len());
        assert_eq!(title("pokemon weiße edition"), Ok("Pokémon Weiße Edition"));
        assert_eq!(title("Weiße Edition 2"), Ok("Pokémon Weiße Edition 2"));
        assert_eq!(title("scarlet"), Ok("Pokémon Karmesin"));
        assert_eq!(title("let's go"), Ok("Pokémon: Let’s Go, Evoli!"));
        assert_eq!((title("weiß"), title("blau")), (Err(2), Err(0)));
    }

    #[test]
    fn worlds_keep_their_unit() {
        struct Meters;
        impl Source for Meters {
            fn unit(&self) -> f32 {
                0.01
            }
            fn world_unit(&self) -> f32 {
                1.0
            }
            fn title(&self) -> String {
                String::new()
            }
            fn platform(&self) -> &'static str {
                ""
            }
            fn assets(&self) -> &[Asset] {
                &[]
            }
            fn load_model(&self, _: usize, _: usize) -> Result<LoadedModel> {
                bail!("")
            }
            fn load_textures(&self, _: usize) -> Result<Vec<Texture>> {
                bail!("")
            }
            fn load_sound(&self, _: usize) -> Result<Sound> {
                bail!("")
            }
        }
        let c = Chosen { source: Arc::new(Meters), keep: None };
        assert_eq!((c.unit(), c.world_unit()), (0.01, 1.0));
    }

    #[test]
    fn filters_combine() {
        let asset = |kind, group: &str, name: &str| Asset { kind, group: group.into(), name: name.into(), path: format!("a/{name}.bin") };
        let assets = [asset(Kind::Model, "Pokémon", "0025 Pikachu"), asset(Kind::Sound, "Rufe", "0025 Pikachu"), asset(Kind::Model, "Karten", "map")];
        let find = |v: Value| Filter::new(&v).unwrap().apply(&assets);
        assert_eq!(find(json!({"query": "PIKACHU 0025"})), [0, 1]);
        assert_eq!(find(json!({"query": "pikachu", "kind": "model"})), [0]);
        assert_eq!(find(json!({"group": "Karten"})), [2]);
        assert!(Filter::new(&json!({"kind": "x"})).is_err());
    }

    #[test]
    fn pictures_are_sent_as_text() {
        assert_eq!(["", "f", "fo", "foo", "foob"].map(|s| base64(s.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
    }
}
