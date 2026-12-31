//! Developer tool: inspects archives and exercises the decoders without a GUI.

use anyhow::{Context, Result};
use pkm_rom_viewer::n3ds;
use pkm_rom_viewer::nds::{self, nitro::{self, TexSet}, rom::{Rom, decompress, embedded, narc}};
use pkm_rom_viewer::export;
use pkm_rom_viewer::library::{self, Kind};
use pkm_rom_viewer::render::{self, Camera, ViewOptions};
use pkm_rom_viewer::scene::{Clip, Model, Pose};
use pkm_rom_viewer::switch::{anim::TrinityClip, flat, model, trpfs::Trpfs};
use std::path::Path;
use std::time::Instant;

/// For libraries that only name this license
const BSD: &str = r#"All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its contributors
   may be used to endorse or promote products derived from this software
   without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
(INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE."#;

/// Asks cargo for all libraries that end up in the program for Windows, and
/// collects the texts of their licenses.
fn licenses() -> Result<String> {
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    let cargo = |args: &[&str]| -> Result<Vec<u8>> {
        let out = std::process::Command::new("cargo").args(args).output()?;
        anyhow::ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        Ok(out.stdout)
    };
    const TARGET: &str = "x86_64-pc-windows-msvc";
    let tree = String::from_utf8(cargo(&["tree", "--locked", "-e", "normal", "--target", TARGET, "--prefix", "none", "-f", "{p}"])?)?;
    let used: BTreeSet<(&str, &str)> = tree.lines().filter_map(|l| l.split_once(" v").map(|(n, v)| (n, v.split(' ').next().unwrap_or(v)))).collect();
    let all: serde_json::Value = serde_json::from_slice(&cargo(&["metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET])?)?;
    let packages: HashMap<(&str, &str), &serde_json::Value> = all["packages"].as_array().context("packages")?.iter().filter_map(|p| Some(((p["name"].as_str()?, p["version"].as_str()?), p))).collect();
    let mut list = String::new();
    let mut texts: BTreeMap<String, (String, Vec<String>)> = BTreeMap::new();
    for key in used.iter().filter(|k| k.0 != env!("CARGO_PKG_NAME")) {
        let p = packages.get(key).with_context(|| format!("{} is unknown", key.0))?;
        let dir = Path::new(p["manifest_path"].as_str().context("path")?).parent().context("folder")?;
        let label = format!("{} {}", key.0, key.1);
        list += &format!("{label}: {}{}\n", p["license"].as_str().unwrap_or("see below"), p["repository"].as_str().map_or(String::new(), |r| format!(", {r}")));
        let mut files: Vec<_> = std::fs::read_dir(dir)?.flatten().map(|e| e.path()).filter(|f| f.is_file()).collect();
        files.sort();
        let name = |f: &Path| f.file_name().unwrap_or_default().to_string_lossy().to_uppercase();
        files.retain(|f| ["LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE", "OFL"].iter().any(|n| name(f).starts_with(n)));
        let kind = p["license"].as_str().unwrap_or_default();
        // Of several licenses to choose from, one is enough.
        if !kind.contains("AND") && files.iter().any(|f| name(f).contains("MIT")) {
            files.retain(|f| name(f).contains("MIT"));
        }
        let mut found: Vec<String> = Vec::new();
        // Fonts have their own beside them, and the program around them another one.
        let fonts: Vec<_> = std::fs::read_dir(dir.join("fonts")).into_iter().flatten().flatten().map(|e| e.path()).filter(|f| name(f).ends_with(".TXT")).collect();
        let is_code_named = !files.is_empty();
        files.extend(fonts);
        files.sort();
        for f in files {
            found.push(String::from_utf8_lossy(&std::fs::read(&f)?).lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_owned());
        }
        found.retain(|t| !t.is_empty());
        if !is_code_named {
            found.push(match kind {
                k if k.contains("MIT") => include_str!("../../LICENSE").replace("\r\n", "\n").replace("(c) 2026 Stein-N", "the authors of the libraries above").trim().to_owned(),
                "MPL-2.0" => "Mozilla Public License 2.0, https://mozilla.org/MPL/2.0/\nThe source code is available at the addresses in the list, unchanged.".to_owned(),
                "BSD-3-Clause" => format!("Copyright (c) {}\n{BSD}", p["authors"].as_array().into_iter().flatten().filter_map(|a| a.as_str()).collect::<Vec<_>>().join(", ")),
                "Apache-2.0" => "Apache License 2.0, https://www.apache.org/licenses/LICENSE-2.0\nThe whole text stands at other libraries in this file.".to_owned(),
                k => anyhow::bail!("{label} has no text for {k}"),
            });
        }
        for text in found {
            // The same text with other line breaks
            let key = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let entry = texts.entry(key).or_insert_with(|| (text, Vec::new()));
            if !entry.1.contains(&label) {
                entry.1.push(label.clone());
            }
        }
    }
    let mut out = format!("Libraries inside of the Pkm ROM Viewer\n\n{list}");
    for (text, users) in texts.values() {
        out += &format!("\n{}\n{}\n\n{text}\n", "=".repeat(78), users.join(", "));
    }
    Ok(out)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str).context("missing argument");
    match arg(0)? {
        "tr-paths" => {
            let t = Instant::now();
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            eprintln!("open {:?}, files {}, packs {}, missing {}", t.elapsed(), fs.file_count(), fs.packs.len(), fs.missing_packs());
            let paths = fs.solve_paths();
            eprintln!("solved {} in {:?}", paths.len(), t.elapsed());
            for (i, p) in paths {
                println!("{p}\t{}", fs.pack_files[i as usize].len());
            }
        }
        // gfpak <archive> [index [out]]: files of an archive with their first bytes
        // gfpak-textures <archive> <out folder> <name[,name]>...: textures by name, side by side
        "gfpak-textures" => {
            let g = pkm_rom_viewer::gfpak::archive::Gfpak::open(Path::new(arg(1)?))?;
            for spec in &args[3..] {
                let mut list = Vec::new();
                for name in spec.split(',') {
                    let Some(i) = g.find_name(&format!("{name}.bntx")) else { println!("no {name}"); continue };
                    list.extend(pkm_rom_viewer::switch::bntx::load(&g.read(i)?)?);
                }
                let mut out = image::RgbaImage::new(list.iter().map(|t| t.width.min(512) * 2 + 4).sum(), 512);
                let mut x = 0;
                for t in &list {
                    println!("{} {}x{} {}", t.name, t.width, t.height, t.format);
                    // Color next to alpha
                    let (w, h) = (t.width.min(512), t.height.min(512));
                    for part in 0..2 {
                        for (px, py) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
                            let i = 4 * ((py * t.height / h) * t.width + px * t.width / w) as usize;
                            let c = if part == 0 { [t.rgba[i], t.rgba[i + 1], t.rgba[i + 2], 255] } else { [t.rgba[i + 3], t.rgba[i + 3], t.rgba[i + 3], 255] };
                            out.put_pixel(x + part * w + px, py, image::Rgba(c));
                        }
                    }
                    x += w * 2 + 4;
                }
                out.save(Path::new(arg(2)?).join(format!("{}.png", spec.split(',').next().unwrap_or("x"))))?;
            }
        }
        "gfpak" => {
            let g = pkm_rom_viewer::gfpak::archive::Gfpak::open(Path::new(arg(1)?))?;
            if let Some(i) = args.get(2) {
                let d = g.read(i.parse()?)?;
                match args.get(3) {
                    Some(out) => std::fs::write(out, d)?,
                    None => println!("{} bytes\n{}", d.len(), flat::dump(&d, 8, 3)),
                }
                return Ok(());
            }
            for (i, e) in g.entries.iter().enumerate() {
                let d = g.read(i)?;
                let head: String = d.iter().take(16).map(|&b| if (32..127).contains(&b) { b as char } else { '.' }).collect();
                println!("{i} {:016x} {:016x} {:016x} {:8} {head}", e.folder, e.name, e.path, d.len());
            }
        }
        // flat <file> [items]: structure of a FlatBuffers file
        "flat" => println!("{}", flat::dump(&std::fs::read(arg(1)?)?, 8, args.get(2).and_then(|s| s.parse().ok()).unwrap_or(3))),
        // gfpak-folders <folder>: folders inside all archives below, by hash
        "gfpak-folders" => {
            let mut stack = vec![std::path::PathBuf::from(arg(1)?)];
            while let Some(d) = stack.pop() {
                for p in std::fs::read_dir(d)?.flatten().map(|e| e.path()) {
                    if p.is_dir() { stack.push(p); continue; }
                    let Ok(g) = pkm_rom_viewer::gfpak::archive::Gfpak::open(&p) else { continue };
                    let mut folders = std::collections::BTreeMap::<u64, usize>::new();
                    g.entries.iter().for_each(|e| *folders.entry(e.folder).or_default() += 1);
                    println!("{} {}", p.display(), folders.iter().map(|(f, n)| format!("{f:016x}:{n}")).collect::<Vec<_>>().join(" "));
                }
            }
        }
        // gfpak-grep <archive> <text>: files that contain the text
        "gfpak-grep" => {
            let g = pkm_rom_viewer::gfpak::archive::Gfpak::open(Path::new(arg(1)?))?;
            for i in 0..g.entries.len() {
                let d = g.read(i)?;
                let Some(at) = memchr(&d, arg(2)?.as_bytes()) else { continue };
                println!("{i} {} {}", d.len(), String::from_utf8_lossy(&d[at.saturating_sub(40)..(at + 80).min(d.len())]).replace(|c: char| c.is_control(), "."));
            }
        }
        // gfpak-split <archive> <folder> [size limit]: writes the files, named by number and path hash
        "gfpak-split" => {
            let g = pkm_rom_viewer::gfpak::archive::Gfpak::open(Path::new(arg(1)?))?;
            std::fs::create_dir_all(arg(2)?)?;
            for (i, e) in g.entries.iter().enumerate() {
                let d = g.read(i)?;
                if args.get(3).and_then(|n| n.parse().ok()).is_none_or(|n: usize| d.len() < n) { std::fs::write(Path::new(arg(2)?).join(format!("{i}_{:016x}", e.path)), d)?; }
            }
        }
        // gfpak-strings <archive>...: file names and other words with a dot or slash in the files
        "gfpak-strings" => {
            let mut found = std::collections::BTreeSet::new();
            for a in &args[1..] {
                let g = pkm_rom_viewer::gfpak::archive::Gfpak::open(Path::new(a))?;
                for d in (0..g.entries.len()).filter_map(|i| g.read(i).ok()).filter(|d| !d.starts_with(b"BNTX")) {
                    for w in d.split(|b| !b.is_ascii_alphanumeric() && !b"._-/".contains(b)).filter(|w| w.len() > 7 && w.iter().any(|b| b"._".contains(b))) {
                        found.insert(String::from_utf8_lossy(w).into_owned());
                    }
                }
            }
            found.iter().for_each(|w| println!("{w}"));
        }
        // unity <bundle or folder> [object id | class number | -] [longest list]: objects of Unity
        // bundles as lines of JSON
        "unity" => {
            use pkm_rom_viewer::unity::{bundle::Bundle, serialized::Serialized};
            let (root, longest) = (Path::new(arg(1)?), args.get(3).and_then(|s| s.parse().ok()).unwrap_or(8));
            let wanted = args.get(2).and_then(|a| a.parse::<i64>().ok());
            let mut files = vec![root.to_path_buf()];
            while let Some(i) = files.iter().position(|p| p.is_dir()) {
                let dir = files.swap_remove(i);
                files.extend(std::fs::read_dir(dir)?.flatten().map(|e| e.path()));
            }
            files.sort();
            let show = |p: &Path| -> Result<()> {
                let b = Bundle::open(p)?;
                let file = p.strip_prefix(root)?.display().to_string().replace('\\', "/");
                for n in b.nodes.iter().filter(|n| !n.name.contains(".res")) {
                    let s = Serialized::parse(b.read_all(n)?)?;
                    if wanted.is_none() { println!("{}", serde_json::json!({"file": file, "node": n.name, "externals": s.externals})); }
                    for o in s.objects.iter().filter(|o| wanted.is_none_or(|w| w == o.id || w == o.class as i64)) {
                        let v = s.read(o)?;
                        let v = if wanted.is_some() { v.json(longest) } else { v.get("m_Name").json(0) };
                        println!("{}", serde_json::json!({"file": file, "id": o.id.to_string(), "class": o.class, "v": v}));
                    }
                }
                Ok(())
            };
            for p in files { if let Err(e) = show(&p) { println!("ERR {}: {e:#}", p.display()); } }
        }
        // unity-survey <folder>: content of all Unity bundles in short
        "unity-survey" => {
            use pkm_rom_viewer::unity::{bundle::Bundle, serialized::Serialized};
            use rayon::prelude::*;
            let mut stack = vec![Path::new(arg(1)?).to_path_buf()];
            let mut files = Vec::new();
            while let Some(d) = stack.pop() {
                for e in std::fs::read_dir(d)?.flatten() { if e.path().is_dir() { stack.push(e.path()) } else { files.push(e.path()) } }
            }
            files.sort();
            let line = |p: &std::path::PathBuf| -> Result<String> {
                let b = Bundle::open(p)?;
                let mut out = String::new();
                for n in b.nodes.iter().filter(|n| !n.name.contains(".res")) {
                    let s = Serialized::parse(b.read_all(n)?)?;
                    let mut classes = std::collections::BTreeMap::<i32, usize>::new();
                    s.objects.iter().for_each(|o| *classes.entry(o.class).or_default() += 1);
                    let v = s.of_class(142).next().map(|o| s.read(o)).transpose()?.unwrap_or(pkm_rom_viewer::unity::value::Value::Int(0));
                    let list: Vec<_> = v.get("m_Container").pairs().map(|p| p.0.text().to_owned()).collect();
                    out += &format!("{} {classes:?} {} {:?} deps {}", n.name, list.len(), &list[..list.len().min(5)], v.get("m_Dependencies").list().len());
                }
                Ok(out)
            };
            for (p, l) in files.par_iter().map(|p| (p, line(p))).collect::<Vec<_>>() {
                println!("{}\t{}", p.strip_prefix(arg(1)?)?.display().to_string().replace('\\', "/"), l.unwrap_or_else(|e| format!("ERR {e:#}")));
            }
        }
        "tr-dump" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            // A path or "#<hash>"
            let d = match arg(2)?.strip_prefix('#') {
                Some(h) => fs.read_hash(u64::from_str_radix(h, 16)?)?,
                None => fs.read(arg(2)?)?,
            };
            println!("{} bytes", d.len());
            println!("{}", flat::dump(&d, 8, args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3)));
        }
        // Lists a pack's files, naming them through strings found in the pack.
        "tr-pack" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let p = fs.pack_of(arg(2)?).context("no such file")?;
            let dir = &arg(2)?[..arg(2)?.rfind('/').unwrap() + 1];
            let files = fs.unpack(p)?;
            let mut names = std::collections::HashMap::new();
            for d in files.values() {
                for s in d.split(|b| !(33..127).contains(b)).filter(|s| s.len() > 4) {
                    let s = String::from_utf8_lossy(s);
                    for n in [s.to_string(), format!("{dir}{s}"), format!("pokemon/data/{s}")] {
                        names.insert(pkm_rom_viewer::switch::trpfs::hash_path(&n), n);
                    }
                }
            }
            for h in &fs.pack_files[p as usize] {
                let d = files.get(h);
                let head = d.map(|d| d[..d.len().min(16)].escape_ascii().to_string());
                println!("{h:016x} {:>8} {:?} {}", d.map_or(0, |d| d.len()), names.get(h), head.unwrap_or_default());
            }
        }
        // tr-render <arc> <model.trmdl> <out.png> [anim.tranm] [frame]
        "tr-render" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let t = Instant::now();
            let m = model::load(&fs, arg(2)?, None)?;
            println!("loaded in {:?}: {} verts, {} joints, {} meshes, {} materials", t.elapsed(), m.vertices.len(), m.rest.len(), m.meshes.len(), m.materials.len());
            for x in &m.materials { println!("  {} {:?} tex={:?}", x.name, x.alpha, x.texture.map(|t| &m.textures[t].name)); }
            let clip = args.get(4).map(|a| -> Result<_> {
                let cm = fs.read(&a.replace(".tranm", ".tracm")).ok();
                TrinityClip::load(fs.read(a).ok().as_deref().map(|v| &v[..]), cm.as_deref().map(|v| &v[..]))
            }).transpose()?;
            let frame = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(0.0);
            shoot(&m, clip.as_ref().map(|c| c as &dyn Clip), frame, arg(3)?)?;
        }
        "tr-quats" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let m = model::load(&fs, arg(2)?, None)?;
            for a in &args[3..] {
                let d = fs.read(a)?;
                for t in flat::root(&d)?.table(1).unwrap().vec(0).tables() {
                    let Some(i) = m.joint_names.iter().position(|n| Some(n.as_str()) == t.str(0)) else { continue };
                    let (k, b) = (t.u8(3, 0), t.table(4).unwrap());
                    let p = match k { 1 => b.field(0).unwrap(), 2 => b.vec(0).pos, _ => b.vec(1).pos };
                    let q = glam::Quat::from_mat3(&m.rest[i].rot);
                    println!("{} {k} {} {} {} {} {}", t.str(0).unwrap(), u64::from_le_bytes(b.buf[p..p + 8].try_into()?) & 0xFFFF_FFFF_FFFF, q.x, q.y, q.z, q.w);
                }
            }
        }
        // tr-check <arc> <list of paths> <every nth>
        "tr-check" => {
            use rayon::prelude::*;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let list = std::fs::read_to_string(arg(2)?)?;
            let n: usize = arg(3)?.parse()?;
            let paths: Vec<&str> = list.lines().filter_map(|l| l.split('\t').next()).filter(|p| p.ends_with(".trmdl")).step_by(n).collect();
            let errors: Vec<String> = paths.par_iter().filter_map(|p| match model::load(&fs, p, None) {
                Err(e) => Some(format!("{p}: {e:#}")),
                Ok(m) => {
                    let untextured = m.materials.iter().filter(|m| m.texture.is_none()).count();
                    let far = m.resolve(&m.rest_pose()).palette.iter().filter(|p| !p.abs_diff_eq(glam::Mat4::IDENTITY, 0.02)).count();
                    (untextured + far > 0).then(|| format!("~ {p}: {untextured}/{} untextured, {far} bones off", m.materials.len()))
                }
            }).collect();
            println!("{} models, {} notes", paths.len(), errors.len());
            errors.iter().for_each(|e| println!("{e}"));
        }
        // nds-check <rom>: loads every model and clip.
        "nds-check" => {
            let rom = Rom::open(Path::new(arg(1)?))?;
            println!("{} [{}] {} files", rom.title, rom.code, rom.files.len());
            let mut sets: Vec<(String, TexSet)> = Vec::new();
            let mut stats = std::collections::BTreeMap::<String, usize>::new();
            let mut errs = Vec::new();
            for pass in 0..2 {
                for (i, f) in rom.files.iter().enumerate() {
                    let Ok(members) = narc(rom.data(i)) else { continue };
                    for (k, raw) in members.iter().enumerate() {
                        let data = decompress(raw);
                        for (e, d) in embedded(&data).into_iter().enumerate() {
                            let name = format!("{}#{k}.{e}", f.path);
                            let kind = String::from_utf8_lossy(&d[..4]).into_owned();
                            if pass == 0 {
                                if let Ok(Some(t)) = TexSet::parse(d) {
                                    for x in 0..t.textures.len() {
                                        *stats.entry("textures".into()).or_default() += 1;
                                        if let Err(e) = t.decode(x, t.guess_palette(x)) { errs.push(format!("{name}: {e:#}")); }
                                    }
                                    sets.push((name, t));
                                }
                                continue;
                            }
                            *stats.entry(kind.clone()).or_default() += 1;
                            if kind == "BMD0" {
                                let own = TexSet::parse(d).ok().flatten();
                                for m in 0..nitro::model_names(d).map_or(0, |n| n.len()) {
                                    let refs = nitro::texture_refs(d, m).unwrap_or_default();
                                    let set = own.as_ref().or_else(|| sets.iter().map(|s| &s.1).max_by_key(|s| refs.iter().filter(|r| s.has(r)).count()));
                                    match nitro::load_model(d, m, set) {
                                        Ok(r) => {
                                            *stats.entry("models ok".into()).or_default() += 1;
                                            if r.missing_textures > 0 { *stats.entry("models missing textures".into()).or_default() += 1; }
                                            let (lo, hi) = r.model.bounds(&r.model.rest_pose());
                                            if !((hi - lo).length() < 20000.0) { errs.push(format!("{name}: bounds {lo} {hi}")); }
                                        }
                                        Err(e) => errs.push(format!("{name}: {e:#}")),
                                    }
                                }
                            } else if kind.starts_with('B') && kind != "BTX0" {
                                match nds::anim::load(d, None, &mut Vec::new()) {
                                    Ok(c) => *stats.entry("clips ok".into()).or_default() += c.len(),
                                    Err(e) => errs.push(format!("{name}: {e:#}")),
                                }
                            }
                        }
                    }
                }
            }
            println!("{stats:#?}\n{} errors", errs.len());
            errs.iter().take(40).for_each(|e| println!("{e}"));
        }
        // nds-render <rom> <file#member.embedded> <out> [clip#member] [frame]
        "nds-render" => {
            let rom = Rom::open(Path::new(arg(1)?))?;
            let fetch = |spec: &str| -> Result<Vec<u8>> {
                let (path, rest) = spec.split_once('#').context("file#member")?;
                let (k, e) = rest.split_once('.').unwrap_or((rest, "0"));
                let i = rom.files.iter().position(|f| f.path == path).context("no such file")?;
                let members = narc(rom.data(i))?;
                let data = decompress(members[k.parse::<usize>()?]);
                Ok(embedded(&data).get(e.parse::<usize>()?).context("no embedded file")?.to_vec())
            };
            let d = fetch(arg(2)?)?;
            let mut set = TexSet::parse(&d)?;
            if set.is_none() {
                let refs = nitro::texture_refs(&d, 0)?;
                let mut best = 0;
                for i in 0..rom.files.len() {
                    for raw in narc(rom.data(i)).unwrap_or_default() {
                        for d in embedded(&decompress(raw)) {
                            if let Ok(Some(t)) = TexSet::parse(d) {
                                let n = refs.iter().filter(|r| t.has(r)).count();
                                if n > best { best = n; set = Some(t); }
                            }
                        }
                    }
                }
                println!("textures {best}/{}", refs.len());
            }
            let mut m = nitro::load_model(&d, 0, set.as_ref())?.model;
            println!("{}: {} verts, {} joints, {} meshes, {} textures", m.name, m.vertices.len(), m.rest.len(), m.meshes.len(), m.textures.len());
            let clips = match args.get(4) {
                Some(c) => nds::anim::load(&fetch(c)?, set.as_ref(), &mut m.textures)?,
                None => Vec::new(),
            };
            let frame = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(0.0);
            shoot(&m, clips.first().map(|c| &*c.clip), frame, arg(3)?)?;
        }
        // masters-get <folder>: downloads the model pack of Pokémon Masters EX
        "masters-get" => {
            use std::sync::atomic::Ordering::Relaxed;
            let (t, p) = (Instant::now(), pkm_rom_viewer::masters::pack::Progress::default());
            let result = std::thread::scope(|s| {
                let job = s.spawn(|| pkm_rom_viewer::masters::pack::download(Path::new(&args[1]), &p));
                while !job.is_finished() {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    if t.elapsed().as_secs() % 10 == 0 {
                        println!("{:?}: {} of {} files, {} MB", t.elapsed(), p.done.load(Relaxed), p.total.load(Relaxed), p.bytes.load(Relaxed) / 1_000_000);
                    }
                }
                job.join().unwrap()
            });
            println!("{:?} after {:?}", result?, t.elapsed());
        }
        // pack-check <folder>: loads every look of every model of a pack
        "pack-check" => {
            use rayon::prelude::*;
            use pkm_rom_viewer::scene::Alpha;
            let lib = library::open(Path::new(arg(1)?))?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::Model).collect();
            let notes: Vec<(usize, usize, Vec<String>)> = list.par_iter().map(|&i| {
                let (mut looks, mut blended, mut notes) = (0, 0, Vec::new());
                let count = lib.load_model(i, 0).map_or(1, |m| m.variants.len().max(1));
                for v in 0..count {
                    let name = format!("{} [{v}]", lib.assets()[i].name);
                    let m = match lib.load_model(i, v) { Ok(m) => m.model, Err(e) => { notes.push(format!("ERR {name}: {e:#}")); continue; } };
                    looks += 1;
                    let (lo, hi) = m.bounds(&m.rest_pose());
                    let bare = m.materials.iter().filter(|m| m.texture.is_none()).count();
                    if bare > 0 { notes.push(format!("{name}: {bare} of {} materials without texture", m.materials.len())); }
                    if !(5.0..30.0).contains(&(hi.y - lo.y)) { notes.push(format!("{name}: height {:.1}", hi.y - lo.y)); }
                    let look = |a| m.materials.iter().filter(|m| m.alpha == a).map(|m| m.name.as_str()).collect::<Vec<_>>();
                    if !look(Alpha::Blend).is_empty() || !look(Alpha::Mask).is_empty() { blended += 1; notes.push(format!("~ {name}: blend {:?} mask {:?}", look(Alpha::Blend), look(Alpha::Mask))); }
                }
                (looks, blended, notes)
            }).collect();
            println!("{} models, {} looks, {} with transparency", list.len(), notes.iter().map(|n| n.0).sum::<usize>(), notes.iter().map(|n| n.1).sum::<usize>());
            notes.iter().flat_map(|n| &n.2).for_each(|n| println!("{n}"));
        }
        // icon <out.png>: the icon in several sizes
        "icon" => {
            let mut sheet = image::RgbaImage::from_pixel(560, 260, image::Rgba([70, 74, 84, 255]));
            let mut x = 4;
            for s in [256, 128, 64, 32, 24, 16] {
                let i = image::RgbaImage::from_raw(s, s, pkm_rom_viewer::icon::pokeball(s)).context("size")?;
                image::imageops::overlay(&mut sheet, &i, x, 2);
                x += s as i64 + 4;
            }
            sheet.save(arg(1)?)?;
        }
        // games <folder>: what the start page knows about each game
        "games" => {
            for g in library::discover(Path::new(arg(1)?)) {
                let i = pkm_rom_viewer::games::identify(&g);
                let folder = pkm_rom_viewer::folders::Folders { root: Default::default() }.export(&i.title);
                println!("{:?} {} | {} | {} | {:?} | {}", i.system, i.title, i.code, i.year.unwrap_or(0), i.state, folder.display());
            }
        }
        // list <game>: catalog summary
        "list" => {
            let t = Instant::now();
            let lib = library::open(Path::new(arg(1)?))?;
            println!("{} ({}) opened in {:?}", lib.title(), lib.platform(), t.elapsed());
            let mut groups = std::collections::BTreeMap::<_, (usize, Vec<String>)>::new();
            for a in lib.assets() {
                let g = groups.entry((a.kind, a.group.clone())).or_default();
                g.0 += 1;
                // ALL: every name instead of the first ones
                if g.1.len() < 4 || std::env::var("ALL").is_ok() { g.1.push(a.name.clone()); }
            }
            for ((k, g), (n, ex)) in groups { println!("{k:?} {g}: {n} {ex:?}"); }
            // Paths address assets, so they have to be unique.
            let mut seen = std::collections::HashSet::new();
            let twice: Vec<_> = lib.assets().iter().filter(|a| !seen.insert((a.kind, &a.path))).map(|a| &a.path).collect();
            if !twice.is_empty() { println!("{} paths are not unique: {:?}", twice.len(), &twice[..twice.len().min(5)]); }
        }
        // assets <game>: kind, group, name and path of everything, to compare two versions
        "assets" => {
            let lib = library::open(Path::new(arg(1)?))?;
            for a in lib.assets() { println!("{:?}\t{}\t{}\t{}", a.kind, a.group, a.name, a.path); }
        }
        // places <game>: where each asset is exported to
        "places" => {
            let lib = library::open(Path::new(arg(1)?))?;
            for kind in [Kind::Model, Kind::Texture, Kind::Sound, Kind::World] {
                let places = pkm_rom_viewer::naming::Places::new(lib.assets(), kind);
                for (i, a) in lib.assets().iter().enumerate().filter(|(_, a)| a.kind == kind) { println!("{}\t{}\t{}", places.of(i), a.group, a.name); }
            }
        }
        // view <game> <model name part> <out> [clip name part] [frame] [variant]
        "view" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::Model && (a.name.contains(arg(2).unwrap()) || a.path.contains(arg(2).unwrap()))).context("no such model")?;
            let t = Instant::now();
            let m = lib.load_model(i, args.get(6).and_then(|s| s.parse().ok()).unwrap_or(0))?;
            println!("{} ({}) loaded in {:?}: {} verts, {} joints, {} clips, variants {:?}", lib.assets()[i].name, lib.assets()[i].path, t.elapsed(), m.model.vertices.len(), m.model.rest.len(), m.clips.len(), m.variants);
            for c in m.clips.iter() { println!("  {} [{}] {} frames, {} matches", c.name, c.kind, c.clip.frames(), c.clip.matches(&m.model)); }
            // BASE: part of the name of a clip to put below, for additive ones
            let mut m = m;
            if let Some(b) = std::env::var("BASE").ok().and_then(|b| m.clips.iter().find(|x| x.name.contains(&b))) {
                let mut p = m.model.rest_pose();
                b.clip.apply(&m.model, 0.0, &mut p);
                m.model.rest = p.joints;
            }
            let clip = args.get(4).filter(|c| *c != "-").and_then(|c| m.clips.iter().find(|x| x.name.contains(c.as_str())));
            shoot(&m.model, clip.map(|c| &*c.clip), args.get(5).and_then(|s| s.parse().ok()).unwrap_or(0.0), arg(3)?)?;
        }
        // poses <game> <model> <out> <clip@frame[@look]>...: poses side by side, "-" is the rest pose
        "poses" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let name = arg(2)?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::Model && (a.name.contains(name) || a.path.contains(name))).context("no such model")?;
            let mut r = render::headless()?;
            let cell = std::env::var("CELL").ok().and_then(|c| c.parse().ok()).unwrap_or(360u32);
            let yaw = std::env::var("YAW").ok().and_then(|c| c.parse().ok()).unwrap_or(0.45f32);
            let columns = (args.len() as u32 - 4).min(4);
            let mut out = image::RgbaImage::new(cell * columns, cell * (args.len() as u32 - 4).div_ceil(columns));
            for (k, spec) in args[4..].iter().enumerate() {
                let v: Vec<&str> = spec.split('@').collect();
                let m = lib.load_model(i, v.get(2).and_then(|s| s.parse().ok()).unwrap_or(0))?;
                let mut pose = m.model.rest_pose();
                match m.clips.iter().find(|c| c.name.contains(v[0])) {
                    Some(c) => c.clip.apply(&m.model, v.get(1).and_then(|s| s.parse().ok()).unwrap_or(c.clip.frames() * 0.5), &mut pose),
                    None => println!("{spec}: rest pose"),
                }
                r.set_model(Some(&m.model));
                let camera = Camera { yaw, ..Camera::frame(m.model.bounds(&pose), 1.0) };
                let opts = ViewOptions { background: [0.2, 0.22, 0.26], ..Default::default() };
                r.render(&m.model, &pose, &camera, &opts, [cell - 2; 2]);
                image::imageops::replace(&mut out, &r.read_back()?, (k as u32 % columns * cell).into(), (k as u32 / columns * cell).into());
            }
            out.save(arg(3)?)?;
        }
        // export <game> <model> <out.glb> [variant] [json]: `json` also writes the
        // viewer's vertex bounds at sample times, to compare importers with
        "export" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::Model && (a.name.contains(arg(2).unwrap()) || a.path.contains(arg(2).unwrap()))).context("no such model")?;
            let m = lib.load_model(i, args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0))?;
            let t = Instant::now();
            let out = export::glb(&m, &Path::new(arg(3)?).file_stem().unwrap_or_default().to_string_lossy(), lib.unit())?;
            println!("{}: {} animations of {} clips, {:.1} MB in {:?} {:?}", lib.assets()[i].name, out.animations, m.clips.len(), out.glb.len() as f32 / 1e6, t.elapsed(), out.notes);
            std::fs::write(arg(3)?, &out.glb)?;
            let mut names = std::collections::HashMap::<&str, usize>::new();
            m.clips.iter().for_each(|c| *names.entry(c.name.split(" (").next().unwrap()).or_default() += 1);
            let mut checks = Vec::new();
            for c in &m.clips {
                // Joined clips have no single counterpart to compare with.
                let name = c.name.split(" (").next().unwrap();
                if names[name] > 1 { continue; }
                for part in [0.0, 0.37, 0.8] {
                    let frame = ((c.clip.frames() - 1.0) * part).round();
                    let mut p = m.model.rest_pose();
                    c.clip.apply(&m.model, frame, &mut p);
                    let (lo, hi) = m.model.bounds(&p);
                    checks.push(serde_json::json!({"clip": name, "time": frame / c.clip.fps(), "lo": (lo * lib.unit()).to_array(), "hi": (hi * lib.unit()).to_array()}));
                }
            }
            if args.get(5).is_none() { return Ok(()); }
            std::fs::write(format!("{}.json", arg(3)?), serde_json::Value::from(checks).to_string())?;
        }
        // opacity <game>: vertices that are not solid although their material is, and
        // triangles cut out by their vertices
        "opacity" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let (mut models, mut wrong, mut cut) = (0, 0, 0);
            for (i, a) in lib.assets().iter().enumerate().filter(|(_, a)| a.kind == Kind::Model) {
                let Ok(l) = lib.load_model(i, 0) else { continue };
                models += 1;
                for m in &l.model.meshes {
                    let material = &l.model.materials[m.material];
                    let list = l.model.indices[m.indices.start as usize..m.indices.end as usize].as_chunks::<3>().0;
                    let alpha = |t: &[u32; 3]| t.map(|i| l.model.vertices[i as usize].color[3]);
                    let bad = list.iter().filter(|t| alpha(t) != [1.0; 3]).count();
                    let gone = list.iter().filter(|t| alpha(t).iter().all(|v| *v < 0.5)).count();
                    match material.alpha {
                        pkm_rom_viewer::scene::Alpha::Opaque if bad > 0 => { wrong += 1; println!("OPAQUE {} {} {bad}", a.name, material.name); }
                        pkm_rom_viewer::scene::Alpha::Mask if gone > 0 => { cut += 1; println!("MASK {} {} {} {gone} of {}", a.group, a.name, material.name, list.len()); }
                        pkm_rom_viewer::scene::Alpha::Mask if bad > 0 => println!("PART {} {} {} {bad} of {}", a.group, a.name, material.name, list.len()),
                        _ => {}
                    }
                }
            }
            println!("{models} models, {wrong} solid parts with see-through vertices, {cut} tested parts with triangles cut out");
        }
        // marks <game> <world>: people, exits, signs and more of all maps in a world that have
        // no ground below them where the world view shows them
        "marks" => {
            use pkm_rom_viewer::world::Layer;
            const SQUARE: f32 = 100.0;
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::World && a.name.contains(&args[2])).context("no such map")?;
            let (w, data) = (lib.load_world(i, 0)?, lib.data().context("no data")?);
            let square = |v: f32| (v / SQUARE).floor() as i32;
            let mut ground: std::collections::HashMap<(i32, i32), Vec<[glam::Vec2; 3]>> = Default::default();
            for c in &w.cells {
                for b in c.batches.iter().filter(|b| b.layer == Layer::Ground) {
                    for t in c.indices[b.indices.start as usize..b.indices.end as usize].as_chunks::<3>().0 {
                        let t = t.map(|i| glam::Vec2::new(c.vertices[i as usize].pos[0], c.vertices[i as usize].pos[2]));
                        let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                        for x in square(lo.x)..=square(hi.x) {
                            (square(lo.y)..=square(hi.y)).for_each(|y| ground.entry((x, y)).or_default().push(t));
                        }
                    }
                }
            }
            // Some worlds have their ground in placed models.
            for (p, m) in w.props.iter().flat_map(|p| p.spots.iter().map(move |m| (p, m))) {
                let Some(l) = p.levels.first() else { continue };
                for t in l.batches.iter().flat_map(|b| l.indices[b.1.start as usize..b.1.end as usize].as_chunks::<3>().0) {
                    let t = t.map(|i| m.transform_point3(l.vertices[i as usize].pos.into())).map(|v| glam::Vec2::new(v.x, v.z));
                    let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                    for x in square(lo.x)..=square(hi.x) {
                        (square(lo.y)..=square(hi.y)).for_each(|y| ground.entry((x, y)).or_default().push(t));
                    }
                }
            }
            let below = |p: glam::Vec2| ground.get(&(square(p.x), square(p.y))).into_iter().flatten().any(|t| {
                let side = |a: glam::Vec2, b: glam::Vec2| (b - a).perp_dot(p - a);
                let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
                s.iter().all(|v| *v >= -0.01) || s.iter().all(|v| *v <= 0.01)
            });
            let (mut all, mut missing) = (0, 0);
            // Maps in meters: the ground has to be near in height as well.
            if let Some(base) = &w.map {
                let mut near: std::collections::HashMap<(i32, i32), Vec<[glam::Vec3; 3]>> = Default::default();
                let square = |v: f32| (v / 4.0).floor() as i32;
                for c in &w.cells {
                    for t in c.batches.iter().filter(|b| b.layer != Layer::Backdrop).flat_map(|b| c.indices[b.indices.start as usize..b.indices.end as usize].as_chunks::<3>().0) {
                        let t = t.map(|i| glam::Vec3::from(c.vertices[i as usize].pos));
                        let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                        for x in square(lo.x)..=square(hi.x).min(square(lo.x) + 200) {
                            (square(lo.z)..=square(hi.z).min(square(lo.z) + 200)).for_each(|z| near.entry((x, z)).or_default().push(t));
                        }
                    }
                }
                // Worlds of placed models have their ground in them.
                for (p, m) in w.props.iter().flat_map(|p| p.spots.iter().map(move |m| (p, m))) {
                    let Some(l) = p.levels.first() else { continue };
                    for t in l.batches.iter().flat_map(|b| l.indices[b.1.start as usize..b.1.end as usize].as_chunks::<3>().0) {
                        let t = t.map(|i| m.transform_point3(l.vertices[i as usize].pos.into()));
                        let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                        for x in square(lo.x)..=square(hi.x).min(square(lo.x) + 200) {
                            (square(lo.z)..=square(hi.z).min(square(lo.z) + 200)).for_each(|z| near.entry((x, z)).or_default().push(t));
                        }
                    }
                }
                let reach: f32 = std::env::var("REACH").ok().and_then(|r| r.parse().ok()).unwrap_or(1.0);
                let height = |p: glam::Vec3| near.get(&(square(p.x), square(p.z))).into_iter().flatten().filter_map(|t| {
                    let flat = t.map(|c| glam::Vec2::new(c.x, c.z));
                    let area = (flat[1] - flat[0]).perp_dot(flat[2] - flat[0]);
                    let part = |a: glam::Vec2, b: glam::Vec2| (b - a).perp_dot(glam::Vec2::new(p.x, p.z) - a) / area;
                    let s = [part(flat[1], flat[2]), part(flat[2], flat[0]), part(flat[0], flat[1])];
                    (area.abs() > 1e-6 && s.iter().all(|v| *v >= -1e-3)).then(|| (s[0] * t[0].y + s[1] * t[1].y + s[2] * t[2].y - p.y).abs())
                }).min_by(f32::total_cmp);
                for r in data.table("maps").iter().filter(|r| r.id == *base || r.value["part_of"] == **base) {
                    let mut out = Vec::new();
                    for key in ["people", "warps", "signs", "triggers", "items", "hidden_items"] {
                        let list: Vec<(usize, Option<f32>)> = r.value[key].as_array().into_iter().flatten().enumerate().filter_map(|(i, e)| {
                            let v = |k: usize| e["position"][k].as_f64().map(|v| v as f32);
                            Some((i, height(glam::Vec3::new(v(0)?, v(1)?, v(2)?))))
                        }).collect();
                        let without: Vec<String> = list.iter().filter(|h| h.1.is_none_or(|h| h > reach)).map(|(i, h)| format!("{i}:{}", h.map_or("-".into(), |h| format!("{h:.1}")))).collect();
                        (all, missing) = (all + list.len(), missing + without.len());
                        if !without.is_empty() { out.push(format!("{key} {}/{} ({})", without.len(), list.len(), without[..without.len().min(6)].join(" "))); }
                    }
                    if !out.is_empty() { println!("{} {}: {}", r.id, r.name, out.join(", ")); }
                }
                println!("{missing} of {all} without ground within {reach} m");
                return Ok(());
            }
            for r in data.table("maps") {
                let m = &r.value["matrix"];
                let Some(g) = w.grids.iter().find(|g| m["number"].as_u64() == Some(g.matrix as u64)) else { continue };
                let corner = [&m["x"], &m["y"]].map(|v| v.as_f64().unwrap_or(0.0) as f32 * m["fields"].as_f64().unwrap_or(32.0) as f32);
                let near = g.unit / 16.0;
                let mut out = Vec::new();
                for key in ["people", "warps", "signs", "triggers", "hidden_items"] {
                    let list = r.value[key].as_array().into_iter().flatten().filter_map(|e| Some([e["x"].as_f64()? as f32, e["y"].as_f64()? as f32]));
                    let list: Vec<bool> = list.map(|[x, y]| {
                        let p = (g.place)(glam::Vec3::new(corner[0] + x + 0.5, 0.0, corner[1] + y + 0.5) * g.unit);
                        // One on the edge may miss it by a hair.
                        [[0.0, 0.0], [6.0, 0.0], [-6.0, 0.0], [0.0, 6.0], [0.0, -6.0]].iter().any(|[a, b]| below(glam::Vec2::new(p.x + a * near, p.z + b * near)))
                    }).collect();
                    let without = list.iter().filter(|b| !**b).count();
                    (all, missing) = (all + list.len(), missing + without);
                    if without > 0 { out.push(format!("{key} {without}/{}", list.len())); }
                }
                if !out.is_empty() { println!("{} {}: {}", r.id, r.name, out.join(", ")); }
            }
            println!("{missing} of {all} without ground");
        }
        // ground <game> <world> [step in meters]: points on the ground one stands on where nothing
        // solid is to be seen, and where solid land lies above it
        "ground" => {
            use pkm_rom_viewer::scene::{Alpha, Wrap};
            use pkm_rom_viewer::world::Layer;
            use rayon::prelude::*;
            use glam::{Vec2, Vec3};
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::World && (a.name == args[2] || a.path == args[2])).context("no such map")?;
            let (w, floor) = (lib.load_world(i, 0)?, lib.load_collision(i)?);
            let step: f32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
            const SQUARE: f32 = 4.0;
            let square = |v: f32| (v / SQUARE).floor() as i32;
            // Triangles by square: corners, coordinates, opacity, material and layer
            type Face = ([Vec3; 3], [[f32; 2]; 3], [f32; 3], usize, Layer);
            let mut faces: std::collections::HashMap<(i32, i32), Vec<Face>> = Default::default();
            for c in &w.cells {
                for b in c.batches.iter().filter(|b| b.layer != Layer::Backdrop) {
                    for t in c.indices[b.indices.start as usize..b.indices.end as usize].as_chunks::<3>().0 {
                        let v = t.map(|i| &c.vertices[i as usize]);
                        let p = v.map(|v| Vec3::from(v.pos));
                        let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
                        for x in square(lo.x)..=square(hi.x) {
                            (square(lo.z)..=square(hi.z)).for_each(|z| faces.entry((x, z)).or_default().push((p, v.map(|v| v.uv), v.map(|v| v.color[3]), b.material, b.layer)));
                        }
                    }
                }
            }
            let parts = |t: &[Vec3; 3], p: Vec2| -> Option<[f32; 3]> {
                let f = t.map(|c| Vec2::new(c.x, c.z));
                let area = (f[1] - f[0]).perp_dot(f[2] - f[0]);
                let s = [1, 2, 0].map(|i| (f[(i + 1) % 3] - f[i]).perp_dot(p - f[i]) / area);
                (area.abs() > 1e-6 && s.iter().all(|v| *v >= -1e-4)).then_some(s)
            };
            let mix = |s: [f32; 3], v: [f32; 3]| s[0] * v[0] + s[1] * v[1] + s[2] * v[2];
            // Heights of everything solid at a place, and whether it is land
            let solid = |p: Vec2| -> Vec<(f32, bool, usize, bool)> {
                faces.get(&(square(p.x), square(p.y))).into_iter().flatten().filter_map(|(t, uv, alpha, m, layer)| {
                    let s = parts(t, p)?;
                    let material = &w.materials[*m];
                    if let (Alpha::Mask, Some(t)) = (material.alpha, material.texture.map(|t| &w.textures[t])) {
                        let c = [0, 1].map(|k| mix(s, uv.map(|u| u[k])));
                        let c = [material.uv.x, material.uv.y].map(|r| r[0] * c[0] + r[1] * c[1] + r[2]);
                        let size = [t.width as i32, t.height as i32];
                        let q: [i32; 2] = std::array::from_fn(|k| {
                            let v = (c[k] * size[k] as f32).floor() as i32;
                            match material.wrap[k] { Wrap::Clamp => v.clamp(0, size[k] - 1), Wrap::Repeat => v.rem_euclid(size[k]), Wrap::Mirror => { let v = v.rem_euclid(2 * size[k]); v.min(2 * size[k] - 1 - v) } }
                        });
                        if f32::from(t.rgba[(4 * (q[1] * size[0] + q[0]) + 3) as usize]) / 255.0 * mix(s, *alpha) < 0.5 { return None; }
                    }
                    Some((mix(s, t.map(|c| c.y)), *layer == Layer::Ground, *m, material.alpha != Alpha::Blend))
                }).collect()
            };
            // SEA: also how much of the ground and the sea around has nothing at all, whatever one can reach
            if std::env::var("SEA").is_ok() {
                let seen = |p: Vec2| faces.get(&(square(p.x), square(p.y))).into_iter().flatten().any(|(t, _, alpha, m, _)| parts(t, p).is_some_and(|s| w.materials[*m].alpha != Alpha::Blend || mix(s, *alpha) > 0.3));
                let (lo, hi) = w.bounds();
                let (mid, radius) = ((lo + hi) / 2.0, (hi.x - lo.x).min(hi.z - lo.z) / 2.0 * 0.8);
                // CIRCLE="x,z,radius": always the same, as the bounds depend on the sea
                let circle = std::env::var("CIRCLE").ok().map(|b| b.split(',').filter_map(|v| v.parse::<f32>().ok()).collect::<Vec<_>>()).filter(|b| b.len() == 3);
                let (mid, radius) = circle.map_or((mid, radius), |c| (Vec3::new(c[0], 0.0, c[1]), c[2]));
                let n = (radius / step) as i32;
                let spots: Vec<Vec2> = (-n..=n).flat_map(|x| (-n..=n).map(move |z| Vec2::new(x as f32, z as f32) * step)).filter(|p| p.length() < radius).map(|p| p + Vec2::new(mid.x, mid.z)).collect();
                let bare: Vec<&Vec2> = spots.par_iter().filter(|p| !seen(**p)).collect();
                println!("{}: {} of {} points within {radius:.0} m of {:.0},{:.0} have nothing at all ({:.2} %)", w.map.as_deref().unwrap_or("-"), bare.len(), spots.len(), mid.x, mid.z, 100.0 * bare.len() as f32 / spots.len() as f32);
                // BOX="x,z,x,z": those within, as a map of signs
                if let Some(b) = std::env::var("BOX").ok().map(|b| b.split(',').filter_map(|v| v.parse::<f32>().ok()).collect::<Vec<_>>()).filter(|b| b.len() == 4) {
                    let mut z = b[1];
                    while z <= b[3] {
                        let mut line = String::new();
                        let mut x = b[0];
                        while x <= b[2] { line.push(if seen(Vec2::new(x, z)) { '.' } else { '#' }); x += step; }
                        println!("{z:6.1} {line}");
                        z += step;
                    }
                }
                return Ok(());
            }
            let mut points: Vec<Vec3> = Vec::new();
            let is_wall = |t: &&[Vec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero().y.abs() < 0.2;
            for t in floor.near(Vec3::ZERO, 3000.0).filter(|t| !is_wall(t)) {
                let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                for x in (lo.x / step).ceil() as i32..=(hi.x / step).floor() as i32 {
                    for z in (lo.z / step).ceil() as i32..=(hi.z / step).floor() as i32 {
                        let p = Vec2::new(x as f32 * step, z as f32 * step);
                        if let Some(s) = parts(t, p) { points.push(Vec3::new(p.x, mix(s, t.map(|c| c.y)), p.y)); }
                    }
                }
            }
            points.sort_by(|a, b| a.to_array().map(f32::to_bits).cmp(&b.to_array().map(f32::to_bits)));
            points.dedup_by(|a, b| a.distance(*b) < 0.1);
            // Only where one gets to from people, doors and items without passing a wall
            let data = lib.data().context("no data")?;
            let base = w.map.clone().unwrap_or_default();
            let seeds: Vec<Vec3> = data.table("maps").iter().filter(|r| r.id == base || r.value["part_of"] == *base).flat_map(|r| ["people", "warps", "items"].map(|k| r.value[k].as_array().cloned().unwrap_or_default())).flatten().filter_map(|e| Some(Vec3::from([0, 1, 2].map(|k| e["position"][k].as_f64().unwrap_or(1e9) as f32)))).collect();
            let mut walls: std::collections::HashMap<(i32, i32), Vec<[Vec3; 3]>> = Default::default();
            for t in floor.near(Vec3::ZERO, 3000.0).filter(is_wall) {
                let (lo, hi) = (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
                for x in square(lo.x)..=square(hi.x) { (square(lo.z)..=square(hi.z)).for_each(|z| walls.entry((x, z)).or_default().push(*t)); }
            }
            let blocked = |a: Vec3, b: Vec3| {
                let (p, q) = (Vec2::new(a.x, a.z), Vec2::new(b.x, b.z));
                [square(p.x), square(q.x)].into_iter().any(|x| [square(p.y), square(q.y)].into_iter().any(|z| walls.get(&(x, z)).into_iter().flatten().any(|t| {
                    let y = t.map(|c| c.y);
                    if a.y + 0.8 < y[0].min(y[1]).min(y[2]) || a.y + 0.3 > y[0].max(y[1]).max(y[2]) { return false; }
                    let c = t.map(|c| Vec2::new(c.x, c.z));
                    // Seen from above a wall is the longest of its sides.
                    let (u, v) = [(c[0], c[1]), (c[1], c[2]), (c[2], c[0])].into_iter().max_by(|a, b| a.0.distance(a.1).total_cmp(&b.0.distance(b.1))).unwrap();
                    let side = |a: Vec2, b: Vec2, p: Vec2| (b - a).perp_dot(p - a);
                    side(u, v, p) * side(u, v, q) <= 0.0 && side(p, q, u) * side(p, q, v) <= 0.0
                })))
            };
            let key = |p: &Vec3| ((p.x / step).round() as i32, (p.z / step).round() as i32);
            let mut at: std::collections::HashMap<(i32, i32), Vec<usize>> = Default::default();
            points.iter().enumerate().for_each(|(i, p)| at.entry(key(p)).or_default().push(i));
            let mut seen = vec![false; points.len()];
            let mut open: Vec<usize> = Vec::new();
            for s in &seeds {
                let near = |i: &&usize| (points[**i].y - s.y).abs() < 0.5;
                let (x, z) = key(s);
                if let Some(i) = (-1..=1).flat_map(|a| (-1..=1).map(move |b| (x + a, z + b))).filter_map(|k| at.get(&k)).flatten().find(near) { open.push(*i); }
            }
            while let Some(i) = open.pop() {
                if std::mem::replace(&mut seen[i], true) { continue; }
                let (x, z) = key(&points[i]);
                for k in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
                    for j in at.get(&k).into_iter().flatten() {
                        if !seen[*j] && (points[*j].y - points[i].y).abs() < 0.8 * step.max(0.5) && !blocked(points[i], points[*j]) { open.push(*j); }
                    }
                }
            }
            println!("{} of {} points on the ground can be reached", seen.iter().filter(|s| **s).count(), points.len());
            let points: Vec<Vec3> = points.into_iter().zip(seen).filter(|p| p.1).map(|p| p.0).collect();
            // SPOTS=<meters>: middles of the squares of this size with ground to reach, to look at all of it
            if let Some(size) = std::env::var("SPOTS").ok().and_then(|s| s.parse::<f32>().ok()) {
                let mut by: std::collections::BTreeMap<(i32, i32), (Vec3, f32)> = Default::default();
                for p in &points { let e = by.entry(((p.z / size).floor() as i32, (p.x / size).floor() as i32)).or_default(); e.0 += *p; e.1 += 1.0; }
                println!("SHOTS {}", by.values().filter(|e| e.1 > 60.0).map(|e| { let m = e.0 / e.1; format!("{:.0},{:.0}", m.x, m.z) }).collect::<Vec<_>>().join(" "));
                return Ok(());
            }
            let checked: Vec<(Vec3, Option<Option<usize>>, Option<(f32, usize)>)> = points.par_iter().map(|p| {
                let list = solid(Vec2::new(p.x, p.z));
                let near = |h: &&(f32, bool, usize, bool)| (h.0 - p.y).abs() <= 0.6;
                // Nothing at all, or only something see-through, the uppermost of it
                let bare = if list.iter().filter(near).any(|h| h.3) { None } else { Some(list.iter().filter(near).max_by(|a, b| a.0.total_cmp(&b.0)).map(|h| h.2)) };
                let above = list.iter().filter(|h| h.1 && h.3 && h.0 > p.y + 0.6 && h.0 < p.y + 40.0).map(|h| (h.0 - p.y, h.2)).min_by(|a, b| a.0.total_cmp(&b.0));
                (*p, bare, above)
            }).collect();
            let (bare, thin) = (checked.iter().filter(|c| c.1 == Some(None)).count(), checked.iter().filter(|c| matches!(c.1, Some(Some(_)))).count());
            let under = checked.iter().filter(|c| c.2.is_some()).count();
            println!("{}: {} points, {bare} without anything ({:.2} %), {thin} with something see-through only, {under} below land ({:.2} %)", w.map.as_deref().unwrap_or("-"), points.len(), 100.0 * bare as f32 / points.len().max(1) as f32, 100.0 * under as f32 / points.len().max(1) as f32);
            if std::env::var("HEIGHTS").is_ok() {
                let mut by: std::collections::BTreeMap<String, usize> = Default::default();
                for c in checked.iter().filter(|c| c.1 == Some(None)) {
                    let d = solid(Vec2::new(c.0.x, c.0.z)).iter().map(|h| h.0 - c.0.y).min_by(|a, b| a.abs().total_cmp(&b.abs()));
                    *by.entry(d.map_or("none".into(), |d| format!("{:+04}", d.round().clamp(-20.0, 20.0)))).or_default() += 1;
                }
                println!("  nearest {by:?}");
                for c in checked.iter().filter(|c| c.1 == Some(None)).step_by(bare / 12 + 1) { println!("  {:.1} {:?}", c.0, solid(Vec2::new(c.0.x, c.0.z)).iter().map(|h| format!("{:.1}", h.0)).take(8).collect::<Vec<_>>()); }
            }
            // Where most of them are
            for (what, list) in [("bare", checked.iter().filter(|c| c.1 == Some(None)).map(|c| (c.0, String::new())).collect::<Vec<_>>()), ("thin", checked.iter().filter_map(|c| c.1.flatten().map(|m| (c.0, w.materials[m].texture.map_or(String::new(), |t| w.textures[t].name.clone())))).collect()), ("below", checked.iter().filter_map(|c| c.2.map(|a| (c.0, w.materials[a.1].texture.map_or(String::new(), |t| w.textures[t].name.clone())))).collect())] {
                let mut by: std::collections::BTreeMap<(i32, i32, String), usize> = Default::default();
                for (p, m) in list { *by.entry(((p.x / 20.0).floor() as i32, (p.z / 20.0).floor() as i32, m)).or_default() += 1; }
                let mut l: Vec<_> = by.into_iter().collect();
                l.sort_by_key(|e| std::cmp::Reverse(e.1));
                for ((x, z, m), n) in l.iter().take(std::env::var("TOP").ok().and_then(|t| t.parse().ok()).unwrap_or(8)) { println!("  {what} {n} around {},{} {m}", x * 20 + 10, z * 20 + 10); }
            }
        }
        // export-worlds <game> <part of names> <folder> [variant]: writes maps as GLB
        "export-worlds" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::World && lib.assets()[i].name.contains(&args[2])).collect();
            let variant = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
            let (t, progress) = (Instant::now(), pkm_rom_viewer::batch::Progress::default());
            let s = pkm_rom_viewer::batch::export(&*lib, &list, variant, Path::new(arg(3)?), &progress)?;
            println!("{} maps, {} files, {:.1} MB in {:?}, failed {:?}, notes {:?}", s.written, s.files, progress.bytes.into_inner() as f32 / 1e6, t.elapsed(), s.failed, s.notes);
        }
        // exports <game> <every nth>: exports models to memory
        "exports" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let n: usize = arg(2)?.parse()?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::Model).step_by(n).collect();
            let sizes: Vec<_> = list.par_iter().map(|&i| {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| export::glb(&lib.load_model(i, 0)?, "Modell", lib.unit())));
                (i, r.unwrap_or_else(|_| Err(anyhow::anyhow!("panic"))))
            }).collect();
            let mut notes = std::collections::BTreeMap::<String, usize>::new();
            let (mut total, mut largest) = (0, (0, 0));
            for (i, r) in &sizes {
                match r {
                    Ok(e) => {
                        total += e.glb.len();
                        largest = largest.max((e.glb.len(), *i));
                        e.notes.iter().for_each(|n| *notes.entry(n.split('„').next().unwrap().into()).or_default() += 1);
                    }
                    Err(e) => println!("ERR {}: {e:#}", lib.assets()[*i].name),
                }
            }
            println!("{} models, {:.0} MB, largest {} with {:.1} MB, notes {notes:?}", list.len(), total as f32 / 1e6, lib.assets()[largest.1].name, largest.0 as f32 / 1e6);
        }
        // world <game> <name> <out.png> [season] [place] [distance] [pitch] [yaw] [w] [seconds]
        "world" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::World && (a.name.contains(&args[2]) || a.path.ends_with(&args[2]))).context("no such map")?;
            let num = |i: usize, d: f32| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
            let t = Instant::now();
            let mut w = lib.load_world(i, num(4, 0.0) as usize)?;
            // HIDE="94,95": leaves out these materials
            for m in std::env::var("HIDE").unwrap_or_default().split(',').filter_map(|m| m.parse::<usize>().ok()) {
                w.cells.iter_mut().for_each(|c| c.batches.retain(|b| b.material != m));
            }
            println!("{} loaded in {:?}: {} cells, {} objects, {} triangles, {} batches, {} materials, {} textures, {} motions, {} places, {:?}, bounds {:?}", w.name, t.elapsed(), w.cells.len(), w.objects, w.triangles(), w.cells.iter().map(|c| c.batches.len()).sum::<usize>(), w.materials.len(), w.textures.len(), w.motions.len(), w.places.len(), w.variants, w.bounds());
            for c in &w.cells {
                for b in c.batches.iter().filter(|b| w.materials[b.material].texture.is_none()) {
                    let at = c.vertices[c.indices[b.indices.start as usize] as usize].pos;
                    println!("  untextured {:?} {} triangles at {at:?} color {:?}", b.layer, b.indices.len() / 3, w.materials[b.material].color);
                }
            }
            // "at:x,z": every surface exactly there, with its coordinates and colors
            if let Some((x, z)) = args.get(5).and_then(|n| n.strip_prefix("at:")).and_then(|n| n.split_once(',')) {
                let p = glam::Vec2::new(x.parse()?, z.parse()?);
                for (n, k, c, b) in w.cells.iter().enumerate().flat_map(|(n, c)| c.batches.iter().enumerate().map(move |(k, b)| (n, k, c, b))) {
                    for t in c.indices[b.indices.start as usize..b.indices.end as usize].as_chunks::<3>().0 {
                        let v = t.map(|i| c.vertices[i as usize]);
                        let f = v.map(|v| glam::Vec2::new(v.pos[0], v.pos[2]));
                        let area = (f[1] - f[0]).perp_dot(f[2] - f[0]);
                        let s = [1, 2, 0].map(|i| (f[(i + 1) % 3] - f[i]).perp_dot(p - f[i]) / area);
                        if area.abs() < 1e-6 || s.iter().any(|v| *v < 0.0) { continue; }
                        let m = &w.materials[b.material];
                        if let Some(t) = m.texture.map(|t| &w.textures[t]) {
                            let c = [0, 1].map(|k| (0..3).map(|i| s[i] * v[i].uv[k]).sum::<f32>());
                            let c = [m.uv.x, m.uv.y].map(|r| r[0] * c[0] + r[1] * c[1] + r[2]);
                            let q = [(c[0].rem_euclid(1.0) * t.width as f32) as usize, (c[1].rem_euclid(1.0) * t.height as f32) as usize];
                            println!("  picture {:?} {}x{} at {c:.3?} is {:?}", m.texture, t.width, t.height, &t.rgba[4 * (q[1].min(t.height as usize - 1) * t.width as usize + q[0].min(t.width as usize - 1))..][..4]);
                        }
                        println!("  y {:.2} cell {n} batch {k} material {} {:?} {:?} {} uv {:.2?} color {:.2?} normal {:.1?}", (0..3).map(|i| s[i] * v[i].pos[1]).sum::<f32>(), b.material, b.layer, m.alpha, m.texture.map_or("-", |t| &w.textures[t].name), v.map(|v| v.uv), v.map(|v| v.color), v.map(|v| v.normal));
                    }
                }
            }
            // "near:x,z": ground and models around a position
            if let Some((x, z)) = args.get(5).and_then(|n| n.strip_prefix("near:")).and_then(|n| n.split_once(',')) {
                let at = glam::Vec2::new(x.parse()?, z.parse()?);
                println!("ground {:?}", w.terrain.at(at.x, at.y));
                for p in &w.props {
                    for m in &p.spots {
                        let near = p.levels[0].vertices.iter().map(|v| m.transform_point3(v.pos.into())).filter(|v| glam::Vec2::new(v.x, v.z).distance(at) < 60.0);
                        let (lo, hi, n) = near.fold((f32::MAX, f32::MIN, 0), |a, v| (a.0.min(v.y), a.1.max(v.y), a.2 + 1));
                        if n > 0 { println!("  {} {n} vertices y {lo:.1}..{hi:.1} materials {:?}", p.name, p.levels[0].batches.iter().map(|b| (w.materials[b.0].texture, w.materials[b.0].color)).take(3).collect::<Vec<_>>()); }
                    }
                }
            }
            // MATERIALS: materials with their color, texture and the heights they cover
            if std::env::var("MATERIALS").is_ok() {
                for (i, m) in w.materials.iter().enumerate() {
                    let ys = || w.cells.iter().flat_map(|c| c.batches.iter().filter(|b| b.material == i).flat_map(move |b| c.indices[b.indices.start as usize..b.indices.end as usize].iter().map(move |k| c.vertices[*k as usize].pos[1])));
                    println!("  {} {:?} {:?} color {:?} y {:.2}..{:.2}", m.name, m.alpha, m.texture.map(|t| w.textures[t].name.as_str()), m.color, ys().fold(f32::MAX, f32::min), ys().fold(f32::MIN, f32::max));
                }
            }
            // LEVELS=<part of a name>: size, triangles and materials of each level of detail
            if let Ok(part) = std::env::var("LEVELS") {
                for p in w.props.iter().filter(|p| p.name.contains(&part)) {
                    println!("  {} x{} radius {:.1}", p.name, p.spots.len(), p.radius);
                    for l in &p.levels {
                        let (lo, hi) = l.vertices.iter().map(|v| glam::Vec3::from(v.pos)).fold((glam::Vec3::MAX, glam::Vec3::MIN), |a, v| (a.0.min(v), a.1.max(v)));
                        let parts: Vec<_> = l.batches.iter().map(|b| { let m = &w.materials[b.0]; (m.name.as_str(), b.1.len() / 3, m.alpha, m.texture.map(|t| w.textures[t].name.as_str())) }).collect();
                        println!("    {:.1}..{:.1} {parts:?}", lo, hi);
                    }
                }
            }
            // PALE: textures of props without any color, or none at all, with how far they reach
            if std::env::var("PALE").is_ok() {
                for p in &w.props {
                    for (m, ids) in p.levels[0].batches.iter().map(|b| (&w.materials[b.0], &p.levels[0].indices[b.1.start as usize..b.1.end as usize])) {
                        let mean = m.texture.map(|t| { let t = &w.textures[t]; let n = (t.rgba.len() / 4).max(1); (t.name.clone(), [0, 1, 2].map(|c| t.rgba.iter().skip(c).step_by(4).map(|v| *v as usize).sum::<usize>() / n)) });
                        if mean.as_ref().is_some_and(|(_, c)| c.iter().any(|v| *v < 245)) { continue; }
                        let (lo, hi) = ids.iter().map(|i| p.spots[0].transform_point3(p.levels[0].vertices[*i as usize].pos.into())).fold((glam::Vec3::MAX, glam::Vec3::MIN), |a, v| (a.0.min(v), a.1.max(v)));
                        if (hi - lo).length() > 20.0 { println!("  {} {mean:?} color {:?} {:?} {} triangles {lo:.0}..{hi:.0}", p.name, m.color, m.alpha, ids.len() / 3); }
                    }
                }
            }
            // "what:x,z" names the textures around a position
            if let Some((x, z)) = args.get(5).and_then(|n| n.strip_prefix("what:")).and_then(|n| n.split_once(',')) {
                let (x, z): (f32, f32) = (x.parse()?, z.parse()?);
                let reach: f32 = std::env::var("REACH").ok().and_then(|r| r.parse().ok()).unwrap_or(200.0);
                for b in w.cells.iter().flat_map(|c| c.batches.iter().map(move |b| (c, b))) {
                    let near: Vec<f32> = b.1.indices.clone().map(|i| b.0.vertices[b.0.indices[i as usize] as usize].pos).filter(|p| (p[0] - x).abs() < reach && (p[2] - z).abs() < reach).map(|p| p[1]).collect();
                    let (lo, hi) = near.iter().fold((f32::MAX, f32::MIN), |a, y| (a.0.min(*y), a.1.max(*y)));
                    if !near.is_empty() { println!("  {:?} {} {} y {lo:.1}..{hi:.1} {} corners", b.1.layer, w.materials[b.1.material].name, w.materials[b.1.material].texture.map_or("-", |t| &w.textures[t].name), near.len()); }
                }
            }
            let mut cam = Camera::frame(w.bounds(), 1.5);
            if let Some(p) = args.get(5).and_then(|n| w.places.iter().find(|p| p.name == *n)) { cam.target = p.position; }
            // Or a position as "x,z"
            if let Some((x, z)) = args.get(5).and_then(|n| n.split_once(',')) { cam.target = [x.parse()?, 0.0, z.parse()?].into(); }
            cam.target.y = w.terrain.at(cam.target.x, cam.target.z).unwrap_or(cam.target.y);
            cam.distance = num(6, cam.distance);
            (cam.pitch, cam.yaw) = (num(7, 1.0), num(8, 0.0));
            let mut r = render::headless()?;
            r.set_world(Some(&w));
            let width = num(9, 1200.0) as u32;
            let size = [width, width * 2 / 3];
            let opts = render::WorldOptions { objects: std::env::var("BARE").is_err(), wireframe: std::env::var("WIRE").is_ok(), ..Default::default() };
            if std::env::var("PROPS").is_ok() {
                let mut list: Vec<_> = w.props.iter().map(|p| (p.radius * p.spots[0].x_axis.length(), p)).collect();
                list.sort_by(|a, b| b.0.total_cmp(&a.0));
                let wanted = std::env::var("PROPS").unwrap_or_default();
                for (r, p) in list.iter().filter(|l| wanted.len() < 2 || l.1.name.contains(&wanted)).take(60) { println!("  {} radius {r:.0} at {:?} x{}", p.name, p.spots[0].transform_point3(p.middle), p.spots.len()); }
                for t in w.terrain.tiles.iter().filter(|_| wanted == "tiles") { println!("  tile {:?} heights {:?}..{:?}", t.corner, t.heights.iter().min(), t.heights.iter().max()); }
            }
            // SHOTS="<place or x,z> <distance> <pitch> <yaw>|…": further pictures, `_` for spaces
            for (n, shot) in std::env::var("SHOTS").unwrap_or_default().split('|').filter(|s| !s.is_empty()).enumerate() {
                let v: Vec<&str> = shot.split_whitespace().collect();
                let mut c = cam;
                let name = v[0].replace('_', " ");
                match v[0].split_once(',') {
                    Some((x, z)) => c.target = [x.parse()?, 0.0, z.parse()?].into(),
                    None => c.target = w.places.iter().find(|p| p.name == name).with_context(|| format!("no place {name}"))?.position,
                }
                c.target.y = w.terrain.at(c.target.x, c.target.z).unwrap_or(c.target.y);
                (c.distance, c.pitch, c.yaw) = (v[1].parse()?, v[2].parse()?, v[3].parse()?);
                r.render_world(&w, &c, &opts, num(10, 0.0), size);
                r.read_back()?.save(format!("{}_{n}.png", arg(3)?.trim_end_matches(".png")))?;
            }
            if std::env::var("PLACES").is_ok() {
                for p in &w.places { println!("  {} at {} radius {:.0}", p.name, p.position.as_ivec3(), p.radius); }
            }
            let cells = r.render_world(&w, &cam, &opts, num(10, 0.0), size).2;
            r.read_back()?.save(arg(3)?)?;
            let t = Instant::now();
            for k in 0..30 { r.render_world(&w, &cam, &opts, k as f32 / 30.0, size); }
            r.read_back()?;
            println!("{cells} cells in view, {:?} per frame", t.elapsed() / 30);
        }
        // islands <game> <model>: connected flat parts with height and extent
        "islands" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::Model && a.name.contains(&args[2])).context("no such model")?;
            let m = lib.load_model(i, 0)?.model;
            let mut found = std::collections::BTreeMap::<(String, i32), (glam::Vec3, glam::Vec3, usize)>::new();
            for x in &m.meshes {
                for t in m.indices[x.indices.start as usize..x.indices.end as usize].as_chunks::<3>().0 {
                    let p = t.map(|i| glam::Vec3::from(m.vertices[i as usize].pos));
                    let e = found.entry((m.materials[x.material].name.clone(), p[0].y.round() as i32)).or_insert((glam::Vec3::MAX, glam::Vec3::MIN, 0));
                    for q in p { *e = (e.0.min(q), e.1.max(q), e.2); }
                    e.2 += 1;
                }
            }
            for ((name, y), (lo, hi, n)) in found.iter().filter(|f| f.1.2 > 20) { println!("{name} y {y}: {n} triangles x {:.0}..{:.0} z {:.0}..{:.0}", lo.x, hi.x, lo.z, hi.z); }
        }
        // overhang <game> <group>: parts of map models that reach far outside
        "overhang" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::Model && lib.assets()[i].group == args[2]).collect();
            let found: Vec<String> = list.par_iter().flat_map_iter(|&i| {
                let mut out = Vec::new();
                let Ok(m) = lib.load_model(i, 0) else { return out };
                let m = m.model;
                for x in &m.meshes {
                    let used = &m.indices[x.indices.start as usize..x.indices.end as usize];
                    let (lo, hi) = used.iter().map(|&i| glam::Vec3::from(m.vertices[i as usize].pos)).fold((glam::Vec3::MAX, glam::Vec3::MIN), |a, p| (a.0.min(p), a.1.max(p)));
                    let mat = &m.materials[x.material];
                    let far = lo.x.min(lo.z).abs().max(hi.x.max(hi.z));
                    if far > 600.0 { out.push(format!("{} | {} | {} | {:?} {:?}", m.name, mat.name, mat.texture.map_or("-", |t| &m.textures[t].name), lo.as_ivec3().to_array(), hi.as_ivec3().to_array())); }
                }
                out
            }).collect();
            found.iter().for_each(|f| println!("{f}"));
        }
        // licenses: the libraries inside of the program with their licenses, for THIRD-PARTY.txt
        "licenses" => print!("{}", licenses()?),
        // drift <game> <model>: joints that end elsewhere than they began, for each clip
        "drift" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::Model && (a.name.contains(&args[2]) || a.path.contains(&args[2]))).context("no such model")?;
            let m = lib.load_model(i, 0)?;
            for c in &m.clips {
                let at = |frame: f32| {
                    let mut p = m.model.rest_pose();
                    c.clip.apply(&m.model, frame, &mut p);
                    p.joints
                };
                let (a, b) = (at(0.0), at((c.clip.frames() - 1.0).max(0.0)));
                let moved: Vec<String> = a.iter().zip(&b).enumerate().map(|(j, (a, b))| (j, b.trans - a.trans)).filter(|(_, d)| d.x.hypot(d.z) > 3.0)
                    .map(|(j, d)| format!("{j} {} {d:.0}", m.model.joint_names.get(j).map_or("", String::as_str))).take(3).collect();
                if !moved.is_empty() { println!("{}: {}", c.name, moved.join(" | ")); }
            }
        }
        // props <game> <part of world names>: placed models with their corners, how often they are
        // there and where the first one is; the same model only once
        "props" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let mut seen = std::collections::HashSet::new();
            for i in (0..lib.assets().len()).filter(|i| { let a = &lib.assets()[*i]; a.kind == Kind::World && (a.name.contains(&args[2]) || a.path.ends_with(&args[2])) }) {
                for p in lib.load_world(i, 0)?.props.iter().filter(|p| seen.insert(p.name.clone())) {
                    let Some(l) = p.levels.first() else { continue };
                    let (lo, hi) = l.vertices.iter().map(|v| glam::Vec3::from(v.pos)).fold((glam::Vec3::MAX, glam::Vec3::MIN), |a, p| (a.0.min(p), a.1.max(p)));
                    println!("{}\tx{}\tfrom {lo:.2}\tto {hi:.2}\tat {:.1} in {}", p.name, p.spots.len(), p.spots[0].transform_point3(glam::Vec3::ZERO), lib.assets()[i].path);
                }
            }
        }
        // worlds <game>: loads every map
        "worlds" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::World).collect();
            let bad: Vec<String> = list.par_iter().filter_map(|&i| {
                let t = Instant::now();
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lib.load_world(i, 0)));
                let name = &lib.assets()[i].name;
                if t.elapsed().as_millis() > if name == "Paldea" { 30_000 } else { 5000 } { return Some(format!("{name}: took {:?}", t.elapsed())); }
                match r {
                    Ok(Ok(w)) if w.cells.is_empty() && w.terrain.tiles.is_empty() && w.props.is_empty() => Some(format!("{name}: empty")),
                    Ok(Ok(w)) => { let n = w.materials.iter().filter(|m| m.texture.is_none()).count(); (n > 2).then(|| format!("{name}: {n} of {} materials without texture", w.materials.len())) }
                    Ok(Err(e)) => Some(format!("{name}: {e:#}")),
                    Err(_) => Some(format!("{name}: panic")),
                }
            }).collect();
            println!("{} maps, {} notes", list.len(), bad.len());
            bad.iter().for_each(|b| println!("{b}"));
        }
        // find <game> <text>: assets with the text in their name or path
        "find" => {
            let lib = library::open(Path::new(arg(1)?))?;
            for a in lib.assets().iter().filter(|a| a.name.contains(&args[2]) || a.path.contains(&args[2])) {
                println!("{:?} | {} | {} | {}", a.kind, a.group, a.name, a.path);
            }
        }
        // tr-split <arc> <pack name part> <dir>: writes the files of a pack, named by hash
        "tr-split" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let p = fs.packs.iter().position(|p| p.name.contains(&args[2])).context("no such pack")?;
            println!("{}", fs.packs[p].name);
            std::fs::create_dir_all(arg(3)?)?;
            for (h, d) in fs.unpack(p as u32)?.iter() { std::fs::write(Path::new(arg(3)?).join(format!("{h:016x}")), &**d)?; }
        }
        // tr-scene <arc> <path or #hash> [entries] [part of a name]: objects of a scene with their data
        "tr-scene" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let d = match arg(2)?.strip_prefix('#') { Some(h) => fs.read_hash(u64::from_str_radix(h, 16)?)?, None => fs.read(arg(2)?)? };
            fn walk(t: &flat::Table, depth: usize) {
                println!("{}{}", "  ".repeat(depth), t.str(0).unwrap_or("?"));
                for l in flat::dump(t.vec(1).bytes(), 6, 12).lines() { println!("{}| {l}", "  ".repeat(depth)); }
                if t.str(0) == Some("trinity_ObjectTemplate") && let Ok(d) = flat::root(t.vec(1).bytes()) {
                    for l in flat::dump(d.vec(5).bytes(), 6, 12).lines() { println!("{}: {l}", "  ".repeat(depth)); }
                }
                t.vec(2).tables().for_each(|c| walk(&c, depth + 1));
            }
            let n = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
            let r = flat::root(&d)?;
            println!("{} objects", r.vec(4).len);
            let part = args.get(4).map_or("", |s| s.as_str());
            r.vec(4).tables().filter(|t| part.is_empty() || memchr(t.vec(1).bytes(), part.as_bytes()).is_some()).take(n).for_each(|t| walk(&t, 0));
        }
        // tr-bntx <arc> <path> [out.png]: format and value range of a texture
        "tr-bntx" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            for path in arg(2)?.split(',') {
                let d = fs.read(path)?;
                let head = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
                let brti = head(head(0x28) as usize) as usize;
                println!("{path}: format {:#x} size {}x{} mips {} layers {} block {}", head(brti + 0x1C), head(brti + 0x24), head(brti + 0x28), head(brti + 0x16) & 0xFFFF, head(brti + 0x30), head(brti + 0x34));
                match pkm_rom_viewer::switch::bntx::load(&d) {
                    Ok(t) => { let t = &t[0]; println!("  {} {}", t.name, t.format); if let Ok(o) = arg(3) { image::RgbaImage::from_raw(t.width, t.height, t.rgba.iter().enumerate().map(|(i, v)| if i % 4 == 3 { 255 } else { *v }).collect()).unwrap().save(o)?; } }
                    Err(e) => println!("  {e:#}"),
                }
            }
        }
        // tr-survey <arc>: amounts of objects in the open world
        "tr-survey" => print!("{}", pkm_rom_viewer::switch::world::survey(&Trpfs::open(Path::new(arg(1)?))?)?),
        // tr-any <arc> <pack name part> <text>: like tr-grep, in packs of every kind
        "tr-any" => {
            use rayon::prelude::*;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let text = arg(3)?.as_bytes();
            let packs: Vec<u32> = (0..fs.packs.len() as u32).filter(|&p| fs.packs[p as usize].name.starts_with(&args[2])).collect();
            println!("{} packs", packs.len());
            let hits: Vec<String> = packs.par_iter().flat_map_iter(|&p| {
                let mut out = Vec::new();
                for (h, d) in fs.unpack(p).iter().flat_map(|f| f.iter()).filter(|(_, d)| !d.starts_with(b"BNTX")) {
                    if let Some(at) = memchr(d, text) {
                        let ctx = String::from_utf8_lossy(&d[at.saturating_sub(40)..(at + 80).min(d.len())]).replace(|c: char| c.is_control(), ".");
                        out.push(format!("{} {h:016x} {} {ctx}", fs.packs[p as usize].name, d.len()));
                    }
                }
                out
            }).collect();
            println!("{} hits", hits.len());
            hits.iter().for_each(|h| println!("{h}"));
        }
        // tr-grep <arc> <text>...: files containing all texts, by pack
        "tr-grep" => {
            use rayon::prelude::*;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let texts: Vec<&[u8]> = args[2..].iter().map(|s| s.as_bytes()).collect();
            let skip = |n: &str| [".bntx.", ".trmdl.", "_nrm", ".trmbf."].iter().any(|e| n.contains(e));
            let hits: Vec<String> = (0..fs.packs.len() as u32).into_par_iter().filter(|&p| !skip(&fs.packs[p as usize].name)).flat_map_iter(|p| {
                let mut out = Vec::new();
                for (h, d) in fs.unpack(p).iter().flat_map(|f| f.iter()).filter(|(_, d)| !d.starts_with(b"BNTX")) {
                    if texts.iter().all(|t| d.windows(t.len()).any(|w| w == *t)) {
                        let at = d.windows(texts[0].len()).position(|w| w == texts[0]).unwrap();
                        let ctx = String::from_utf8_lossy(&d[at.saturating_sub(60)..(at + 90).min(d.len())]).replace(|c: char| c.is_control(), ".");
                        out.push(format!("{} {h:016x} {} {ctx}", fs.packs[p as usize].name, d.len()));
                    }
                }
                out
            }).collect();
            println!("{} hits", hits.len());
            hits.iter().for_each(|h| println!("{h}"));
        }
        // tr-texts <arc> <word>...: German texts that contain one of the words, with their labels
        "tr-texts" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            for (i, p) in fs.packs.iter().enumerate().filter(|(_, p)| p.name.contains("messagedatGerman")) {
                let files = fs.unpack(i as u32)?;
                let labels = files.values().find_map(|d| pkm_rom_viewer::text::labels(d).ok()).unwrap_or_default();
                for lines in files.values().filter_map(|d| pkm_rom_viewer::text::lines(d).ok()) {
                    for (k, l) in lines.iter().enumerate().filter(|(_, l)| l.chars().count() < 60 && args[2..].iter().any(|w| l.contains(w))) {
                        println!("{} | {k} | {} | {l:?}", p.name, labels.get(k).map_or("", String::as_str));
                    }
                }
            }
        }
        // ctr <rom> <archive> <member>...: structure of 3DS archive members
        "ctr" => {
            let rom = n3ds::rom::Rom::open(Path::new(arg(1)?))?;
            let g = n3ds::rom::Garc::parse(rom.data(rom.find(arg(2)?).context("no such file")?))?;
            for i in &args[3..] {
                println!("#{i}\n{}", n3ds::source::describe(&g.get(i.parse()?), 0));
            }
        }
        // gf <rom> <archive> <member>...: models, textures and shaders in Game Freak's format
        "gf" => {
            let rom = n3ds::rom::Rom::open(Path::new(arg(1)?))?;
            let g = n3ds::rom::Garc::parse(rom.data(rom.find(arg(2)?).context("no such file")?))?;
            for m in &args[3..] {
                let d = g.get(m.parse()?);
                let mut parts = n3ds::gf::Parts::default();
                n3ds::gf::collect(&d, &mut parts);
                let shaders: Vec<_> = parts.shaders.iter().collect();
                println!("#{m} models {:?} textures {:?} shaders {}", parts.models.iter().map(|x| x.name()).collect::<Vec<_>>(), parts.textures.iter().map(|t| &t.name).collect::<Vec<_>>(), shaders.len());
                // SAVE=<folder>: the pictures as they are
                if let Ok(dir) = std::env::var("SAVE") {
                    std::fs::create_dir_all(&dir)?;
                    for t in parts.textures.iter().filter_map(|t| t.decode().ok()) {
                        let name = format!("{m}_{}", t.name);
                        let im = image::RgbaImage::from_raw(t.width, t.height, t.rgba).context("size")?;
                        im.save(Path::new(&dir).join(format!("{name}.png")))?;
                        // The opacity often says something else.
                        image::GrayImage::from_fn(im.width(), im.height(), |x, y| image::Luma([im.get_pixel(x, y)[3]])).save(Path::new(&dir).join(format!("{name}.a.png")))?;
                    }
                }
                for x in &parts.models {
                    match x.model(&shaders, &mut |n| parts.textures.iter().find(|t| t.name == n)?.decode().ok()) {
                        Ok(m) => println!("  {} joints {} meshes {} vertices {} triangles {} materials {:?}", m.name, m.joint_names.len(), m.meshes.len(), m.vertices.len(), m.indices.len() / 3, m.materials.iter().map(|x| (&x.name, x.alpha, x.texture.is_some())).collect::<Vec<_>>()),
                        Err(e) => println!("  ERR {e:#}"),
                    }
                }
            }
        }
        // gf-survey <rom>: what all archives hold in Game Freak's format
        "gf-survey" => {
            let rom = n3ds::rom::Rom::open(Path::new(arg(1)?))?;
            for (i, f) in rom.files.iter().enumerate() {
                let Ok(g) = n3ds::rom::Garc::parse(rom.data(i)) else { continue };
                let mut counts = [0; 4];
                let (mut models, mut textures, mut packs) = (Vec::new(), Vec::new(), std::collections::BTreeMap::<String, usize>::new());
                for m in 0..g.members.len() {
                    let d = g.get(m);
                    let kind = n3ds::rom::package(&d).map_or_else(|| String::from_utf8_lossy(&d[..d.len().min(4)]).into_owned(), |p| p.0.to_owned());
                    *packs.entry(kind).or_default() += 1;
                    let mut parts = n3ds::gf::Parts::default();
                    n3ds::gf::collect(&d, &mut parts);
                    for (c, n) in counts.iter_mut().zip([parts.models.len(), parts.textures.len(), parts.shaders.len(), parts.motions.len()]) { *c += n; }
                    models.extend(parts.models.iter().map(|x| x.name()));
                    textures.extend(parts.textures.iter().map(|t| t.name.clone()));
                }
                if counts.iter().sum::<usize>() == 0 { continue; }
                let some = |l: &[String]| l.iter().step_by((l.len() / 8).max(1)).take(9).cloned().collect::<Vec<_>>().join(" ");
                let mut kinds: Vec<_> = packs.into_iter().collect();
                kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
                println!("{} {} members {:?} models {} textures {} shaders {} motions {}\n    M {}\n    T {}", f.path, g.members.len(), &kinds[..kinds.len().min(3)], counts[0], counts[1], counts[2], counts[3], some(&models), some(&textures));
            }
        }
        // ctr-materials <rom> <archive#member>: settings of the materials of all models in it
        "ctr-materials" => {
            let rom = n3ds::rom::Rom::open(Path::new(arg(1)?))?;
            let (path, member) = arg(2)?.split_once('#').context("archive#member")?;
            let d = n3ds::rom::Garc::parse(rom.data(rom.find(path).context("no such file")?))?.get(member.parse()?).into_owned();
            let mut parts = Vec::new();
            n3ds::rom::leaves(&d, &mut parts);
            for b in parts.iter().filter_map(|p| n3ds::bch::Bch::parse(p).ok()) {
                for i in 0..b.model_names().len() { println!("## {}\n{}", b.model_names()[i], b.explain(i)?); }
            }
        }
        // materials <game> <model> <out dir>: materials and textures of a model
        "materials" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::Model && (a.name.contains(arg(2).unwrap()) || a.path == args[2])).context("no such model")?;
            let m = lib.load_model(i, 0)?.model;
            for x in &m.materials { println!("{:18} {:?} {:?} {:?} tex {:?} uv {:?}", x.name, x.alpha, x.cull, x.wrap, x.texture.map(|t| &m.textures[t].name), x.uv); }
            for x in &m.meshes {
                let used = || m.indices[x.indices.start as usize..x.indices.end as usize].iter().map(|i| &m.vertices[*i as usize]);
                let range = |f: &dyn Fn(&pkm_rom_viewer::scene::Vertex) -> f32| used().map(f).fold((f32::MAX, f32::MIN), |a, v| (a.0.min(v), a.1.max(v)));
                let show = |l: Vec<(f32, f32)>| l.iter().map(|(a, b)| format!("{a:.2}..{b:.2}")).collect::<Vec<_>>().join(" ");
                println!("mesh {} -> {} normal {} color {} uv {}", x.name, m.materials[x.material].name, show((0..3).map(|k| range(&|v| v.normal[k])).collect()), show((0..4).map(|k| range(&|v| v.color[k])).collect()), show((0..2).map(|k| range(&|v| v.uv[k])).collect()));
            }
            // Where a picture on top is missing in single places
            let of = &m;
            for (l, u) in of.meshes.iter().flat_map(|l| of.meshes.iter().filter(move |u| of.materials[u.material].name == format!("{}_upper", of.materials[l.material].name)).map(move |u| (l, u))) {
                let corners = |x: &pkm_rom_viewer::scene::Mesh| m.indices[x.indices.start as usize..x.indices.end as usize].as_chunks::<3>().0.iter().map(|t| t.map(|i| m.vertices[i as usize].pos.map(|p| p.round() as i32))).collect::<Vec<_>>();
                let there: std::collections::HashSet<_> = corners(u).into_iter().collect();
                let list = corners(l);
                let missing: Vec<_> = list.iter().filter(|t| !there.contains(*t)).collect();
                println!("only {}: {} of {} {:?}", m.materials[l.material].name, missing.len(), list.len(), missing.iter().take(6).map(|t| t[0]).collect::<Vec<_>>());
            }
            std::fs::create_dir_all(arg(3)?)?;
            for (k, t) in m.textures.iter().enumerate() { image::RgbaImage::from_raw(t.width, t.height, t.rgba.clone()).context("size")?.save(Path::new(arg(3)?).join(format!("{k}_{}.png", t.name.replace('/', "_"))))?; println!("{} {}x{} {}", t.name, t.width, t.height, t.format); }
        }
        // looks <game>: mean color of the texture of every material, to compare versions; the
        // last column marks nearly black ones
        "looks" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::Model).collect();
            let lines: Vec<String> = list.par_iter().map(|&i| {
                let a = &lib.assets()[i];
                let Ok(m) = lib.load_model(i, 0).map(|m| m.model) else { return String::new() };
                m.materials.iter().map(|x| {
                    let Some(t) = x.texture.map(|t| &m.textures[t]) else { return format!("{}\t{}\t{}\t{}\tnone\t\n", a.group, a.name, a.path, x.name) };
                    // Colors count by how much one sees of them.
                    let (mut sum, mut all) = ([0.0f64; 3], 0.0f64);
                    for p in t.rgba.as_chunks::<4>().0 {
                        (0..3).for_each(|k| sum[k] += p[k] as f64 * p[3] as f64);
                        all += p[3] as f64;
                    }
                    let mean = sum.map(|s| s / all.max(1.0));
                    let hash = t.rgba.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01B3));
                    format!("{}\t{}\t{}\t{}\t{:.0},{:.0},{:.0} {hash:016x}\t{}\n", a.group, a.name, a.path, x.name, mean[0], mean[1], mean[2], if all < 255.0 { "CLEAR" } else if mean.iter().all(|c| *c < 24.0) { "DARK" } else { "" })
                }).collect()
            }).collect();
            lines.iter().for_each(|l| print!("{l}"));
        }
        // frames <game> <model> <out dir> <clip[*repeats]>...: 1280x720 PNGs at 60 fps
        "frames" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::Model && a.name.contains(arg(2).unwrap())).context("no such model")?;
            sequence(&lib.load_model(i, 0)?, Path::new(arg(3)?), &args[4..])?;
        }
        // models <game> <every nth>: loads models with clips like the app does
        "models" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let n: usize = arg(2)?.parse()?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::Model).step_by(n).collect();
            let notes: Vec<String> = list.par_iter().filter_map(|&i| {
                let a = &lib.assets()[i];
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Option<String>> {
                    let m = lib.load_model(i, 0)?;
                    let rest = m.model.bounds(&m.model.rest_pose());
                    let size = (rest.1 - rest.0).length().max(1e-3);
                    if m.model.indices.is_empty() { return Ok(Some("no geometry".into())); }
                    for c in m.clips.iter().filter(|c| c.kind == "Skelett").take(3) {
                        let mut p = m.model.rest_pose();
                        c.clip.apply(&m.model, c.clip.frames() / 2.0, &mut p);
                        let b = m.model.bounds(&p);
                        // Exploding vertices reveal wrongly decoded tracks.
                        if lib.platform() != "Nintendo DS" && (b.1 - b.0).length() > size * 6.0 { return Ok(Some(format!("clip {} grows {:.1}x", c.name, (b.1 - b.0).length() / size))); }
                    }
                    Ok(None)
                }));
                match r {
                    Ok(Ok(x)) => x.map(|x| format!("{} {}: {x}", a.group, a.name)),
                    Ok(Err(e)) => Some(format!("ERR {} {}: {e:#}", a.group, a.name)),
                    Err(_) => Some(format!("PANIC {} {}", a.group, a.name)),
                }
            }).collect();
            println!("{} models, {} notes", list.len(), notes.len());
            notes.iter().take(40).for_each(|n| println!("{n}"));
        }
        // texture <game> <name part> <out>
        "texture" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let exact = lib.assets().iter().position(|a| a.kind == Kind::Texture && a.path == args[2]);
            let i = exact.or_else(|| lib.assets().iter().position(|a| a.kind == Kind::Texture && a.name.contains(args[2].as_str()))).context("no such texture")?;
            for (k, t) in lib.load_textures(i)?.iter().enumerate() {
                println!("{} {}x{} {}", t.name, t.width, t.height, t.format);
                if k == 0 { image::RgbaImage::from_raw(t.width, t.height, t.rgba.clone()).context("size")?.save(arg(3)?)?; }
            }
        }
        // sheets <game> <out folder> <text>[;every nth[;cell size[;columns[;all]]]]...: pictures of
        // the assets with the text in "group|name|path" side by side, with a list of their names
        "sheets" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            for (n, spec) in args[3..].iter().enumerate() {
                let v: Vec<&str> = spec.split(';').collect();
                let num = |i: usize, d: usize| v.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
                let (nth, cell, columns, all) = (num(1, 1), num(2, 128) as u32, num(3, 12), v.len() > 4);
                let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| { let a = &lib.assets()[i]; a.kind == Kind::Texture && format!("{}|{}|{}", a.group, a.name, a.path).contains(v[0]) }).step_by(nth).take(columns * 14).collect();
                let mut found = Vec::new();
                let mut index = String::new();
                for (i, r) in list.par_iter().map(|&i| (i, lib.load_textures(i))).collect::<Vec<_>>() {
                    let a = &lib.assets()[i];
                    match r {
                        Ok(t) => { let n = t.len(); found.extend(t.into_iter().take(if all { 40 } else { 1 }).map(|t| (format!("{} | {} | {} x{n}", a.group, a.name, a.path), t))) }
                        Err(e) => index += &format!("ERR {} {e:#}\n", a.name),
                    }
                }
                found.truncate(columns * 14);
                let mut out = image::RgbaImage::from_fn(cell * columns as u32, cell * found.len().div_ceil(columns).max(1) as u32, |x, y| {
                    let v = if x % cell == 0 || y % cell == 0 { 0 } else if (x / 8 + y / 8) % 2 == 0 { 90 } else { 120 };
                    image::Rgba([v, v, if v == 0 { 255 } else { v }, 255])
                });
                for (k, (name, t)) in found.into_iter().enumerate() {
                    let (column, row) = (k % columns, k / columns);
                    index += &format!("{row},{column} {name} | {} {}x{} {}\n", t.name, t.width, t.height, t.format);
                    let im = image::RgbaImage::from_raw(t.width, t.height, t.rgba).context("size")?;
                    let f = (cell - 2) as f32 / im.width().max(im.height()) as f32;
                    let (w, h) = ((im.width() as f32 * f).max(1.0) as u32, (im.height() as f32 * f).max(1.0) as u32);
                    let filter = if f < 1.0 { image::imageops::FilterType::Triangle } else { image::imageops::FilterType::Nearest };
                    image::imageops::overlay(&mut out, &image::imageops::resize(&im, w, h, filter), (column as u32 * cell + 1).into(), (row as u32 * cell + 1).into());
                }
                out.save(Path::new(arg(2)?).join(format!("{n}.png")))?;
                std::fs::write(Path::new(arg(2)?).join(format!("{n}.txt")), index)?;
            }
        }
        // model-sheets <game> <out folder> <text>[;every nth[;cell size[;columns[;all]]]]...: like
        // `sheets`, with pictures of models
        "model-sheets" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let mut r = render::headless()?;
            for (n, spec) in args[3..].iter().enumerate() {
                let v: Vec<&str> = spec.split(';').collect();
                let num = |i: usize, d: usize| v.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
                let (nth, cell, columns, all) = (num(1, 1), num(2, 128) as u32, num(3, 12), v.len() > 4);
                let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| { let a = &lib.assets()[i]; a.kind == Kind::Model && format!("{}|{}|{}", a.group, a.name, a.path).contains(v[0]) }).step_by(nth).take(columns * 14).collect();
                let list: Vec<(usize, usize)> = list.into_par_iter().flat_map(|i| {
                    let count = if all { lib.load_model(i, 0).map_or(1, |m| m.variants.len().max(1)) } else { 1 };
                    (0..count).into_par_iter().map(move |v| (i, v))
                }).collect();
                let mut out = image::RgbaImage::new(cell * columns as u32, cell * list.len().div_ceil(columns).max(1) as u32);
                let mut index = String::new();
                for (k, (i, look, m)) in list.par_iter().map(|&(i, look)| (i, look, lib.load_model(i, look))).collect::<Vec<_>>().into_iter().enumerate() {
                    let a = &lib.assets()[i];
                    let (row, column) = (k / columns, k % columns);
                    index += &format!("{row},{column} {} | {} | {}", a.group, a.name, a.path);
                    match m {
                        Ok(m) if !m.model.indices.is_empty() => {
                            index += &format!(" | {} clips {}\n", m.clips.len(), m.variants.get(look).map_or("", |v| v));
                            let pose = m.model.rest_pose();
                            r.set_model(Some(&m.model));
                            let opts = ViewOptions { background: [0.2, 0.22, 0.26], ..Default::default() };
                            r.render(&m.model, &pose, &Camera::frame(m.model.bounds(&pose), 1.0), &opts, [cell - 2; 2]);
                            image::imageops::replace(&mut out, &r.read_back()?, (column as u32 * cell).into(), (row as u32 * cell).into());
                        }
                        Ok(_) => index += " | empty\n",
                        Err(e) => index += &format!(" | ERR {e:#}\n"),
                    }
                }
                out.save(Path::new(arg(2)?).join(format!("{n}.png")))?;
                std::fs::write(Path::new(arg(2)?).join(format!("{n}.txt")), index)?;
            }
        }
        // named <game> <folder> <cell size> <part of group|name|path|>...: one picture for each
        // texture and model with such a name, and a list of them, to check names
        "named" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let (dir, cell): (&Path, u32) = (Path::new(arg(2)?), arg(3)?.parse()?);
            std::fs::create_dir_all(dir)?;
            let wanted = |a: &pkm_rom_viewer::library::Asset| args[4..].iter().any(|p| format!("{}|{}|{}|", a.group, a.name, a.path).contains(p.as_str()));
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| matches!(lib.assets()[i].kind, Kind::Texture | Kind::Model) && wanted(&lib.assets()[i])).collect();
            let fit = |im: image::RgbaImage| {
                let f = cell as f32 / im.width().max(im.height()) as f32;
                let filter = if f < 1.0 { image::imageops::FilterType::Triangle } else { image::imageops::FilterType::Nearest };
                image::imageops::resize(&im, ((im.width() as f32 * f) as u32).max(1), ((im.height() as f32 * f) as u32).max(1), filter)
            };
            let textures: Vec<(usize, Option<image::RgbaImage>)> = list.par_iter().filter(|i| lib.assets()[**i].kind == Kind::Texture).map(|&i| {
                let first = lib.load_textures(i).ok().and_then(|t| t.into_iter().next());
                (i, first.and_then(|t| image::RgbaImage::from_raw(t.width, t.height, t.rgba)).map(fit))
            }).collect();
            let mut pictures: std::collections::HashMap<usize, Option<image::RgbaImage>> = textures.into_iter().collect();
            let mut r = render::headless()?;
            for &i in list.iter().filter(|i| lib.assets()[**i].kind == Kind::Model) {
                let Ok(m) = lib.load_model(i, 0) else { continue };
                let pose = m.model.rest_pose();
                r.set_model(Some(&m.model));
                let opts = ViewOptions { background: [0.2, 0.22, 0.26], grid: false, ..Default::default() };
                r.render(&m.model, &pose, &Camera::frame(m.model.bounds(&pose), 1.0), &opts, [cell; 2]);
                pictures.insert(i, Some(r.read_back()?));
            }
            let mut index = String::new();
            for (k, i) in list.iter().enumerate() {
                let a = &lib.assets()[*i];
                if let Some(Some(im)) = pictures.get(i) { im.save(dir.join(format!("{k}.png")))?; }
                index += &format!("{k}\t{}\t{}\t{}\n", a.group, a.name, a.path);
            }
            std::fs::write(dir.join("list.txt"), index)?;
            println!("{} pictures", list.len());
        }
        // clip-sheet <game> <out.png> <cell size> <columns> <model>[;clip[;part of its length[;variant
        // [;yaw[;zoom]]]]]...: models in the middle of movements
        "clip-sheet" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let (cell, columns): (u32, usize) = (arg(3)?.parse()?, arg(4)?.parse()?);
            let list = args.get(5..).unwrap_or(&[]);
            let mut out = image::RgbaImage::new(cell * columns as u32, cell * list.len().div_ceil(columns).max(1) as u32);
            let mut r = render::headless()?;
            for (k, spec) in list.iter().enumerate() {
                let v: Vec<&str> = spec.split(';').collect();
                let num = |i: usize| v.get(i).and_then(|s| s.parse::<f32>().ok());
                let Some(i) = lib.assets().iter().position(|a| a.kind == Kind::Model && (a.name.contains(v[0]) || a.path.ends_with(v[0]))) else { println!("{k} no model {}", v[0]); continue };
                let m = lib.load_model(i, num(3).unwrap_or(0.0) as usize)?;
                let mut pose = m.model.rest_pose();
                let clip = v.get(1).filter(|c| !c.is_empty()).and_then(|c| m.clips.iter().find(|x| x.name.contains(*c)));
                if let Some(c) = clip { c.clip.apply(&m.model, (c.clip.frames() - 1.0) * num(2).unwrap_or(0.5), &mut pose); }
                println!("{k} {} | {} | {:?} | {:?}", lib.assets()[i].name, clip.map_or("-", |c| &c.name), m.variants, m.model.bounds(&pose));
                if std::env::var("LOOK").is_ok() {
                    for (i, x) in m.model.materials.iter().enumerate() { println!("  {} {:?} {:?} {:?} {:?}", x.name, x.alpha, x.color, pose.uv[i], x.texture.map(|t| &m.model.textures[t].name)); }
                    for (x, v) in m.model.meshes.iter().zip(&pose.mesh_visible) { println!("  {} {} {v}", x.name, m.model.materials[x.material].name); }
                }
                r.set_model(Some(&m.model));
                let opts = ViewOptions { background: [0.2, 0.22, 0.26], grid: false, ..Default::default() };
                let mut camera = Camera::frame(m.model.bounds(&pose), 1.0);
                camera.yaw = num(4).unwrap_or(camera.yaw);
                camera.distance *= num(5).unwrap_or(1.0);
                r.render(&m.model, &pose, &camera, &opts, [cell - 2; 2]);
                image::imageops::replace(&mut out, &r.read_back()?, ((k % columns) as u32 * cell).into(), ((k / columns) as u32 * cell).into());
            }
            out.save(arg(2)?)?;
        }
        // textures <game> <every nth>: decodes textures, prints failures and formats
        "textures" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let n: usize = arg(2)?.parse()?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::Texture).step_by(n).collect();
            let res: Vec<_> = list.par_iter().map(|&i| (i, std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // Without the pixels, which would not fit into memory together.
                lib.load_textures(i).map(|t| t.into_iter().map(|t| (t.is_invisible(), t.name, t.format)).collect::<Vec<_>>())
            })).unwrap_or_else(|_| Err(anyhow::anyhow!("panic"))))).collect();
            let mut stats = std::collections::BTreeMap::<String, usize>::new();
            for (i, r) in &res {
                let a = &lib.assets()[*i];
                match r {
                    Ok(t) => for (invisible, name, format) in t {
                        *stats.entry(format!("{} / {format}", a.group)).or_default() += 1;
                        if *invisible { println!("invisible {} | {} | {name}", a.group, a.name); }
                    },
                    Err(e) => println!("ERR {} | {} | {}: {e:#}", a.group, a.name, a.path),
                }
            }
            println!("{} assets", res.len());
            for (k, n) in stats { println!("{k}: {n}"); }
        }
        // placed <game> <model part>: scenes that place a model, with its matrix
        "placed" => {
            use pkm_rom_viewer::switch::world;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            for s in world::scenes(&fs)? {
                for p in world::placements(&fs, &world::path_of(&s)).unwrap_or_default().iter().filter(|p| p.model.contains(args[2].as_str())) {
                    println!("{s} {} {:?}", p.model, p.at.to_cols_array_2d());
                }
            }
        }
        // nds-files <rom> [path part]: kinds of members of each archive, in runs
        "nds-files" => {
            let rom = Rom::open(Path::new(arg(1)?))?;
            for (i, f) in rom.files.iter().enumerate().filter(|(_, f)| args.get(2).is_none_or(|p| f.path.contains(p))) {
                let data = rom.data(i);
                let members = narc(data).unwrap_or_else(|_| vec![data]);
                let mut runs: Vec<(String, usize, usize)> = Vec::new();
                for (k, m) in members.iter().enumerate() {
                    let d = decompress(m);
                    let kind: String = d.iter().take(4).map(|b| if b.is_ascii_alphanumeric() { *b as char } else { '.' }).collect();
                    match runs.last_mut() { Some(r) if r.0 == kind => r.2 = k, _ => runs.push((kind, k, k)) }
                }
                let text: Vec<String> = runs.iter().take(60).map(|(k, a, b)| if a == b { format!("{k}@{a}") } else { format!("{k}@{a}-{b}") }).collect();
                println!("{} ({}): {}", f.path, members.len(), text.join(" "));
            }
        }
        // groups <game> <group>: assets of a group by archive
        "groups" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let mut list = std::collections::BTreeMap::<String, (usize, Vec<String>)>::new();
            for a in lib.assets().iter().filter(|a| a.group == args[2]) {
                let e = list.entry(format!("{:?} {}", a.kind, a.path.split('#').next().unwrap())).or_default();
                e.0 += 1;
                if e.1.len() < 8 { e.1.push(a.name.clone()); }
            }
            for (p, (n, l)) in list { println!("{p} {n} {}", l.join(", ")); }
        }
        // archives <rom> <group> <out.png>: a few pictures of each archive in a group, a row each
        "archives" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let mut rows = std::collections::BTreeMap::<String, Vec<usize>>::new();
            for (i, a) in lib.assets().iter().enumerate().filter(|(_, a)| a.kind == Kind::Texture && a.group == args[2]) { rows.entry(a.path.split('#').next().unwrap().into()).or_default().push(i); }
            let (cell, columns) = (120, 7);
            let n = rows.len().div_ceil(2);
            let mut out = image::RgbaImage::from_pixel(cell * columns * 2 + 20, cell * n as u32, image::Rgba([60, 60, 70, 255]));
            for (r, (path, list)) in rows.iter().enumerate() {
                println!("{} {} {path} ({})", if r < n { 'L' } else { 'R' }, r % n, list.len());
                let step = (list.len() / columns as usize).max(1);
                let mut found: Vec<_> = list.iter().step_by(step).filter_map(|&i| lib.load_textures(i).ok()?.into_iter().next()).collect();
                if list.len() < columns as usize { found = list.iter().filter_map(|&i| lib.load_textures(i).ok()).flatten().collect(); }
                for (c, t) in found.into_iter().take(columns as usize).enumerate() {
                    let im = image::RgbaImage::from_raw(t.width, t.height, t.rgba).context("size")?;
                    let f = ((cell - 4) as f32 / im.width().max(im.height()) as f32).min(2.0);
                    let im = image::imageops::resize(&im, ((im.width() as f32 * f) as u32).max(1), ((im.height() as f32 * f) as u32).max(1), image::imageops::FilterType::Triangle);
                    let x = (c as u32 + if r < n { 0 } else { columns }) * cell + if r < n { 0 } else { 20 };
                    image::imageops::overlay(&mut out, &im, x.into(), ((r % n) as u32 * cell).into());
                }
            }
            out.save(arg(3)?)?;
        }
        // species <rom> <count>: German names of the first Pokémon as source code
        "species" => {
            let rom = Rom::open(Path::new(arg(1)?))?;
            let (names, _) = pkm_rom_viewer::nds::gallery::Guide::read(&rom).context("names")?.names();
            let list: Vec<String> = names.iter().skip(1).take(arg(2)?.parse()?).map(|n| format!("{n:?}")).collect();
            for l in list.chunks(8) { println!("    {},", l.join(", ")); }
        }
        // nds-match <rom> <other>: which archives of the first are most like which of the
        // other, by equal members
        "nds-match" => {
            use std::collections::{HashMap, HashSet};
            let (a, b) = (Rom::open(Path::new(arg(1)?))?, Rom::open(Path::new(arg(2)?))?);
            let hash = |d: &[u8]| { use std::hash::{Hash, Hasher}; let mut h = std::hash::DefaultHasher::new(); d.hash(&mut h); h.finish() };
            let members = |r: &Rom, i: usize| -> Vec<u64> { let d = r.data(i); narc(d).unwrap_or_else(|_| vec![d]).iter().filter(|m| m.len() > 48).map(|m| hash(&decompress(m))).collect() };
            let mut index: HashMap<u64, HashSet<usize>> = HashMap::new();
            for i in 0..b.files.len() { for h in members(&b, i) { index.entry(h).or_default().insert(i); } }
            for (i, f) in a.files.iter().enumerate() {
                let list = members(&a, i);
                let mut votes: HashMap<usize, usize> = HashMap::new();
                for h in &list { for &j in index.get(h).into_iter().flatten() { *votes.entry(j).or_default() += 1; } }
                let mut votes: Vec<_> = votes.into_iter().collect();
                votes.sort_by_key(|v| (std::cmp::Reverse(v.1), v.0));
                let text: Vec<String> = votes.iter().take(2).map(|(j, n)| format!("{} {n}", b.files[*j].path)).collect();
                println!("{} ({}): {}", f.path, list.len(), text.join(" | "));
            }
        }
        // g2d <rom> [path part]: headers of 2D graphics, palettes, screens and cells
        "g2d" => {
            use pkm_rom_viewer::bytes::Bytes;
            let rom = Rom::open(Path::new(arg(1)?))?;
            for (i, f) in rom.files.iter().enumerate().filter(|(_, f)| args.get(2).is_none_or(|p| f.path.contains(p))) {
                for (k, raw) in narc(rom.data(i)).unwrap_or_else(|_| vec![rom.data(i)]).iter().enumerate() {
                    let d = decompress(raw);
                    let u = |p: usize| d.u32_at(p).unwrap_or(0);
                    match d.get(..4).unwrap_or(&[]) {
                        b"RGCN" => println!("{}#{k} GCN h {} w {} depth {} map {:#x} type {:#x} size {} blocks {}", f.path, u(0x18) as i16, (u(0x18) >> 16) as i16, u(0x1C), u(0x20), u(0x24), u(0x28), u(0xC) >> 16),
                        b"RLCN" => println!("{}#{k} LCN depth {} ext {} size {} colors {}", f.path, u(0x18), u(0x1C), u(0x20), (d.len() - 0x28) / 2),
                        b"RCSN" => println!("{}#{k} CSN {}x{} color {:#x} size {}", f.path, u(0x18) & 0xFFFF, u(0x18) >> 16, u(0x1C), u(0x20)),
                        b"RECN" => println!("{}#{k} ECN cells {} attr {} map {:#x} blocks {}", f.path, u(0x18) & 0xFFFF, u(0x18) >> 16, u(0x20), u(0xC) >> 16),
                        _ => {}
                    }
                }
            }
        }
        // nds-texts <rom>: number of lines and the first ones of each text file
        "nds-texts" => {
            let rom = Rom::open(Path::new(arg(1)?))?;
            let i = rom.find_role("a/0/0/2").context("texts")?;
            for (k, m) in narc(rom.data(i))?.iter().enumerate() {
                let l = pkm_rom_viewer::text::lines(m).unwrap_or_default();
                println!("{k} {} {:?}", l.len(), l.iter().take(if args.get(3).is_some_and(|n| n.parse() == Ok(k)) { 1000 } else { 5 }).map(|t| t.chars().take(24).collect::<String>()).collect::<Vec<_>>());
            }
            std::fs::write(arg(2)?, rom.program()?)?;
        }
        // ctr-raw <rom> <out folder> <archive#member>...: writes unpacked members
        "ctr-raw" => {
            let rom = n3ds::rom::Rom::open(Path::new(arg(1)?))?;
            for spec in args[3..].iter() {
                let (path, member) = spec.split_once('#').context("archive#member")?;
                let g = n3ds::rom::Garc::parse(rom.data(rom.find(path).context("no such file")?))?;
                std::fs::write(Path::new(arg(2)?).join(spec.replace(['/', '#'], "_")), g.get(member.parse()?))?;
            }
        }
        // ctr-code <rom> <out folder>: the program and the German texts
        "ctr-code" => {
            let rom = n3ds::rom::Rom::open(Path::new(arg(1)?))?;
            let out = Path::new(arg(2)?);
            std::fs::write(out.join("code.bin"), rom.program()?)?;
            for path in ["a/0/7/6", "a/0/7/3"] {
                let g = n3ds::rom::Garc::parse(rom.data(rom.find(path).context("texts")?))?;
                for i in 0..g.members.len() {
                    let Ok(l) = pkm_rom_viewer::text::lines(&g.get(i)) else { continue };
                    println!("{path} {i} {} {:?}", l.len(), l.iter().take(4).map(|t| t.chars().take(20).collect::<String>()).collect::<Vec<_>>());
                    if l.get(1).is_some_and(|n| n == "Meisterball") { std::fs::write(out.join(format!("items_{i}.txt")), l.join("\n"))?; }
                }
            }
        }
        // ctr-magic <rom>: kinds of archive members of a 3DS game
        "ctr-magic" => {
            use rayon::prelude::*;
            let rom = n3ds::rom::Rom::open(Path::new(arg(1)?))?;
            let lines: Vec<String> = (0..rom.files.len()).into_par_iter().filter_map(|i| {
                let g = n3ds::rom::Garc::parse(rom.data(i)).ok()?;
                let mut kinds = std::collections::BTreeMap::<String, usize>::new();
                let n = g.members.len();
                for m in (0..n).step_by((n / 300).max(1)) {
                    let d = g.get(m);
                    let mut parts = Vec::new();
                    n3ds::rom::leaves(&d, &mut parts);
                    for p in parts {
                        let show = |b: &[u8]| b.iter().map(|b| if b.is_ascii_alphanumeric() { *b as char } else { '.' }).collect::<String>();
                        let tail = if p.len() > 40 { show(&p[p.len() - 40..p.len() - 36]) } else { String::new() };
                        *kinds.entry(if ["CLIM", "FLIM"].contains(&&*tail) { tail } else { show(&p[..p.len().min(4)]) }).or_default() += 1;
                    }
                }
                let mut list: Vec<_> = kinds.into_iter().collect();
                list.sort_by_key(|k| std::cmp::Reverse(k.1));
                list.truncate(6);
                Some(format!("{} ({n}) {list:?}", rom.files[i].path))
            }).collect();
            lines.iter().for_each(|l| println!("{l}"));
        }
        // tr-items <game>: items by picture; which ones only have a placeholder
        "tr-items" => {
            let dir = Path::new(arg(1)?);
            let fs = Trpfs::open(&pkm_rom_viewer::switch::source::SwitchSource::find_arc(dir).context("arc")?)?;
            let names = pkm_rom_viewer::text::lines(&fs.read("message/dat/German/common/itemname.dat")?)?;
            let picture = |i: usize| fs.read(&format!("appli/tex/icon_item/item_{i:04}/item_{i:04}.bntx")).ok();
            let pixels = |d: &[u8]| pkm_rom_viewer::switch::bntx::raw(d).map(|r| r.data).unwrap_or_default();
            let t = Instant::now();
            let empty = pixels(&picture(0).context("item 0")?);
            let blank: Vec<bool> = (0..names.len()).map(|i| picture(i).is_none_or(|d| pixels(&d) == empty)).collect();
            println!("{} names, {} without a picture, {:?}", names.len(), blank.iter().filter(|b| **b).count(), t.elapsed());
            let data = fs.read("world/data/item/itemdata/itemdata_array.bin")?;
            let (mut listed, mut other, mut bad) = (0, Vec::new(), Vec::new());
            for t in flat::root(&data)?.vec(0).tables() {
                let id = t.u32(0, 0) as usize;
                let icon = t.str(2).unwrap_or("-").to_owned();
                let own: Option<usize> = icon.trim_start_matches("item_").parse().ok();
                listed += 1;
                let name = names.get(id).cloned().unwrap_or_default();
                if own != Some(id) { other.push(format!("{id} {name} -> {icon}")); }
                if blank.get(id) == Some(&true) { bad.push(format!("{id} {name} -> {icon}{}", if own.is_some_and(|o| blank.get(o) == Some(&false)) { " HAS PICTURE" } else { "" })); }
            }
            println!("listed {listed}\nother picture {}: {:?}\nlisted but blank {}: {:?}", other.len(), &other[..other.len().min(80)], bad.len(), &bad[..bad.len().min(120)]);
        }
        // tr-missed <game> [extension]: models (or textures) in the packs that the catalog does not list
        "tr-missed" => {
            use rayon::prelude::*;
            let dir = Path::new(arg(1)?);
            let lib = library::open(dir)?;
            let fs = Trpfs::open(&pkm_rom_viewer::switch::source::SwitchSource::find_arc(dir).context("arc")?)?;
            let known: std::collections::HashSet<u64> = lib.assets().iter().map(|a| fs.hash_of(&a.path)).collect();
            let textures = args.get(2).is_some_and(|e| e == "bntx");
            let skip = |n: &str| ["messagedat", "param_", "navmesh"].iter().any(|e| n.contains(e));
            let mut hits: Vec<String> = (0..fs.packs.len() as u32).into_par_iter().filter(|&p| !skip(&fs.packs[p as usize].name)).flat_map_iter(|p| {
                let files = fs.unpack(p).unwrap_or_default();
                let mut out = Vec::new();
                for (h, d) in files.iter().filter(|(h, _)| !known.contains(h)) {
                    let name = if textures { pkm_rom_viewer::switch::bntx::name(d).ok() } else {
                        memchr(&d[..d.len().min(3000)], b".trmsh").map(|at| {
                            let start = d[..at].iter().rposition(|b| !b.is_ascii_graphic()).map_or(0, |i| i + 1);
                            String::from_utf8_lossy(&d[start..at]).into_owned()
                        })
                    };
                    if let Some(n) = name { out.push(format!("{} {h:016x} {n}", fs.packs[p as usize].name)); }
                }
                out
            }).collect();
            hits.sort();
            println!("{} missed", hits.len());
            hits.iter().for_each(|h| println!("{h}"));
        }
        // tr-words <arc> <start of a word>: all words of the packs that start so, with a pack
        "tr-words" => {
            use rayon::prelude::*;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let start = arg(2)?.as_bytes();
            let found = (0..fs.packs.len() as u32).into_par_iter().map(|p| {
                let mut out = std::collections::BTreeMap::new();
                for d in fs.unpack(p).iter().flat_map(|f| f.values()).filter(|d| !d.starts_with(b"BNTX")) {
                    for w in d.split(|b| !b.is_ascii_alphanumeric() && *b != b'_').filter(|w| w.len() > start.len() && w[..start.len()].eq_ignore_ascii_case(start)) {
                        out.insert(String::from_utf8_lossy(w).into_owned(), p);
                    }
                }
                out
            }).reduce(std::collections::BTreeMap::new, |mut a, b| { a.extend(b); a });
            found.iter().for_each(|(w, p)| println!("{w} {}", fs.packs[*p as usize].name));
        }
        // tr-schemas <arc>: binary schemas (BFBS) in all packs with the fields of their tables
        "tr-schemas" => {
            use rayon::prelude::*;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let mut found: Vec<String> = (0..fs.packs.len() as u32).into_par_iter().flat_map_iter(|p| {
                let files = fs.unpack(p).unwrap_or_default();
                files.iter().filter(|(_, d)| d.get(4..8) == Some(b"BFBS")).map(|(h, d)| {
                    let Ok(root) = flat::root(d) else { return format!("{h:016x} broken") };
                    let mut out = format!("{} {h:016x} root {} files {}\n", fs.packs[p as usize].name, root.table(4).and_then(|t| t.str(0)).unwrap_or("-"), files.len());
                    for o in root.vec(0).tables() {
                        let mut fields: Vec<(u32, String)> = o.vec(1).tables().map(|f| {
                            let t = f.table(1);
                            let base = |i| t.map_or(0, |t| t.u8(i, 0));
                            (f.field(2).map_or(0, |p| u32::from(d[p]) | u32::from(d[p + 1]) << 8), format!("{}:{}/{}", f.str(0).unwrap_or("?"), base(0), base(1)))
                        }).collect();
                        fields.sort();
                        out += &format!("  {}: {}\n", o.str(0).unwrap_or("?"), fields.iter().map(|f| format!("{} {}", f.0, f.1)).collect::<Vec<_>>().join(", "));
                    }
                    out
                }).collect::<Vec<_>>()
            }).collect();
            found.sort();
            println!("{} schemas", found.len());
            found.iter().for_each(|f| println!("{f}"));
        }
        // tr-tables <arc> [type] [first] [count]: files with a schema by type, or the rows of one
        "tr-tables" => {
            use pkm_rom_viewer::switch::schema::Sheets;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let sheets = Sheets::find(&fs, |n| ["data", "param_"].iter().any(|p| n.contains(p)) && !n.contains("message"));
            let num = |i: usize, d: usize| args.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
            match args.get(2) {
                Some(name) => for s in sheets.all(&fs, name).iter().take(num(5, 1)) {
                    let rows = s.rows();
                    println!("{:016x} {} rows", s.hash, rows.len());
                    if rows.is_empty() { println!("{}", s.root().map_or(serde_json::Value::Null, |r| r.json())); }
                    for r in rows.iter().skip(num(3, 0)).take(num(4, 3)) { println!("{}", r.json()); }
                },
                None => {
                    let mut names: Vec<&str> = sheets.names().collect();
                    names.sort();
                    for n in names { let all = sheets.all(&fs, n); println!("{n}: {} files, {:?} rows", all.len(), all.iter().take(4).map(|s| s.rows().len()).collect::<Vec<_>>()); }
                }
            }
        }
        // tr-scenes <arc>: scenes in all packs with their name, size and kinds of components
        "tr-scenes" => {
            use rayon::prelude::*;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            fn walk(t: &flat::Table, out: &mut std::collections::BTreeMap<String, usize>) {
                let mut kind = t.str(0).unwrap_or("?").to_owned();
                if kind == "trinity_ObjectTemplate" && let Ok(d) = flat::root(t.vec(1).bytes()) { kind = format!("{} <- {} {}", d.str(4).unwrap_or("?"), d.str(1).unwrap_or("-"), d.str(0).unwrap_or("-")); }
                *out.entry(kind).or_default() += 1;
                t.vec(2).tables().for_each(|c| walk(&c, out));
            }
            let mut found: Vec<String> = (0..fs.packs.len() as u32).into_par_iter().filter(|p| ["scene", "world"].iter().any(|w| fs.packs[*p as usize].name.contains(w))).flat_map_iter(|p| {
                let files = fs.unpack(p).unwrap_or_default();
                files.iter().filter(|(_, d)| !d.starts_with(b"BNTX")).filter_map(|(h, d)| {
                    let r = flat::root(d).ok()?;
                    let first = r.vec(4).table(0)?;
                    if !first.str(0)?.starts_with("trinity_") { return None; }
                    let mut kinds = std::collections::BTreeMap::new();
                    r.vec(4).tables().for_each(|t| walk(&t, &mut kinds));
                    Some(format!("{}\t{h:016x}\t{}\t{}\t{}\t{kinds:?}", r.str(0).unwrap_or("-"), d.len(), r.vec(4).len, fs.packs[p as usize].name))
                }).collect::<Vec<_>>()
            }).collect();
            found.sort();
            found.iter().for_each(|f| println!("{f}"));
        }
        // tr-sheets <arc> [name of a sheet]: property sheets of all scenes with examples, or all of one
        "tr-sheets" => {
            use rayon::prelude::*;
            use pkm_rom_viewer::switch::scene;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let found: Vec<(String, String)> = (0..fs.packs.len() as u32).into_par_iter().filter(|p| ["scene", "world"].iter().any(|w| fs.packs[*p as usize].name.contains(w))).flat_map_iter(|p| {
                let files = fs.unpack(p).unwrap_or_default();
                let mut out = Vec::new();
                for d in files.values().filter(|d| !d.starts_with(b"BNTX")) {
                    let Some(name) = scene::name(d) else { continue };
                    scene::walk(scene::entries(d), glam::Mat4::IDENTITY, &mut Vec::new(), &mut |e, m, above| {
                        for (sheet, v) in e.sheets() { out.push((sheet.to_owned(), format!("{name} {} [{}] <- {} {:?} {v}", above.join("/"), e.name(), e.template.unwrap_or("-"), m.transform_point3(glam::Vec3::ZERO)))); }
                    });
                }
                out
            }).collect();
            let mut all = std::collections::BTreeMap::<&str, Vec<&str>>::new();
            found.iter().for_each(|(s, l)| all.entry(s).or_default().push(l));
            match args.get(2) {
                Some(name) => all.get(name.as_str()).into_iter().flatten().for_each(|l| println!("{l}")),
                None => for (s, l) in all { println!("{s}: {} e.g. {}", l.len(), l[l.len() / 2]); },
            }
        }
        // lua-own <file>: classes of a file with plain names that are not part of the library
        "lua-own" => {
            let d = std::fs::read(arg(1)?)?;
            let (classes, code) = pkm_rom_viewer::switch::data::scripts::Scripts::own(&d).context("no such file")?;
            println!("{} functions, {classes:?}", code.functions.len());
        }
        // gfbcol <file>: materials, triangles and their corners in meters
        "gfbcol" => {
            for s in pkm_rom_viewer::gfpak::world::shapes(&std::fs::read(arg(1)?)?) {
                println!("{} {} triangles", s.material, s.triangles.len());
                s.triangles.iter().take(8).for_each(|t| println!("   {:?}", t.map(|p| p.to_array())));
            }
        }
        // amx <folder or file> [function]: translates all scripts and counts, or shows one function
        "amx" => {
            use pkm_rom_viewer::{lua::flow::{self, Action}, pawn};
            let path = Path::new(arg(1)?);
            let native = |h: u32| format!("native_{h:08x}");
            if path.is_file() {
                let s = pawn::read(&std::fs::read(path)?)?;
                let list = s.functions()?;
                // By its number, or "@" and the cell it starts at
                let at = args.get(2).and_then(|n| n.strip_prefix('@')?.parse::<usize>().ok());
                let f = at.map_or_else(|| list.get(args.get(2).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0)), |a| list.iter().find(|f| f.0 == a)).copied().context("no such function")?;
                let steps = s.steps(f.0, f.1, &|_| None, &native)?;
                let results = flow::results(&steps);
                let e = |e: &std::rc::Rc<flow::Expr>| e.show(&|n| n.to_owned(), &results);
                let l = |l: &[std::rc::Rc<flow::Expr>]| l.iter().map(e).collect::<Vec<_>>().join(", ");
                println!("{} functions, this one at {}", list.len(), f.0);
                for s in &steps {
                    let label = if s.target { format!("{:>5}: ", s.at) } else { "       ".into() };
                    println!("{label}{}", match &s.action {
                        Action::Call { function, arguments, position } => format!("{}{}({})", results.get(position).map_or(String::new(), |r| format!("r{r} = ")), e(function), l(arguments)),
                        Action::Set { target, value } => format!("{} = {}", e(target), e(value)),
                        Action::If { condition, to } => format!("if {} goto {to}", e(condition)),
                        Action::Goto(to) => format!("goto {to}"),
                        Action::Return(v) => format!("return {}", l(v)),
                        other => format!("{other:?}"),
                    });
                }
                return Ok(());
            }
            let t = Instant::now();
            // With a third argument all calls go into that file, one a line
            let mut listed = String::new();
            let (mut files, mut functions, mut steps, mut bad, mut calls) = (0, 0, 0, Vec::new(), 0);
            for f in std::fs::read_dir(path)?.flatten() {
                let Ok(s) = pawn::read(&std::fs::read(f.path())?) else { bad.push(format!("{:?}: not read", f.file_name())); continue };
                files += 1;
                for g in s.functions().unwrap_or_default() {
                    functions += 1;
                    match s.steps(g.0, g.1, &|_| None, &native) {
                        Ok(l) => {
                            steps += l.len();
                            calls += l.iter().filter(|s| matches!(s.action, Action::Call { .. })).count();
                            let results = flow::results(&l);
                            for a in l.iter().filter(|_| args.len() > 2) {
                                if let Action::Call { function, arguments, .. } = &a.action {
                                    let show = |e: &std::rc::Rc<flow::Expr>| e.show(&|n| n.to_owned(), &results);
                                    listed += &format!("{}\t{}\t{}\t{}\n", f.file_name().to_string_lossy(), g.0, show(function), arguments.iter().map(show).collect::<Vec<_>>().join("\t"));
                                }
                            }
                        }
                        Err(e) => bad.push(format!("{:?} {}: {e:#}", f.file_name(), g.0)),
                    }
                }
            }
            if let Some(out) = args.get(2) { std::fs::write(out, listed)?; }
            println!("{files} files, {functions} functions, {steps} steps, {calls} calls, {} errors in {:?}", bad.len(), t.elapsed());
            bad.iter().take(12).for_each(|b| println!("  {b}"));
        }
        // lua <file>: tree of the functions of a compiled script with their constants
        "lua" => {
            use pkm_rom_viewer::lua::chunk::{self, Constant, Function};
            fn walk(f: &Function, path: &str, depth: usize) {
                let words: Vec<&str> = f.constants.iter().filter_map(|c| match c { Constant::Text(s) => Some(&**s), _ => None }).take(14).collect();
                println!("{}{path} line {} params {} code {} constants {} outer {:?} locals {} {words:?}", "  ".repeat(depth), f.first_line, f.params, f.code.len(), f.constants.len(), f.outer.len(), f.locals.len());
                f.functions.iter().enumerate().for_each(|(i, f)| walk(f, &format!("{path}.{i}"), depth + 1));
            }
            walk(&chunk::read(&std::fs::read(arg(1)?)?)?, "0", 0);
        }
        // lua-steps <file> <function, like 0.12.3> [names]: steps of a function; "all" counts them for every function
        "lua-steps" => {
            use pkm_rom_viewer::lua::{chunk, flow::{self, Action}};
            use rayon::prelude::*;
            let main = chunk::read(&std::fs::read(arg(1)?)?)?;
            let words: std::collections::HashMap<String, String> = args.get(3).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).map(|(a, b)| (a.to_owned(), b.to_owned())).collect();
            if args[2] == "all" {
                fn gather<'a>(f: &'a chunk::Function, path: String, out: &mut Vec<(String, &'a chunk::Function)>) {
                    out.push((path.clone(), f));
                    f.functions.iter().enumerate().for_each(|(i, f)| gather(f, format!("{path}.{i}"), out));
                }
                let mut all = Vec::new();
                gather(&main, "0".into(), &mut all);
                let t = Instant::now();
                let counts: Vec<(String, Result<usize, String>)> = all.par_iter().map(|(p, f)| (p.clone(), flow::steps(f, &[], false).map(|s| s.len()).map_err(|e| format!("{e:#}")))).collect();
                println!("{} functions, {} steps in {:?}", counts.len(), counts.iter().filter_map(|c| c.1.as_ref().ok()).sum::<usize>(), t.elapsed());
                counts.iter().filter_map(|c| Some((&c.0, c.1.as_ref().err()?))).take(20).for_each(|e| println!("ERR {e:?}"));
                // CALLS: how often each function is called, with an example
                if std::env::var("CALLS").is_ok() {
                    let mut calls = std::collections::HashMap::<String, (usize, String)>::new();
                    let show = |e: &std::rc::Rc<flow::Expr>| e.show(&|n| words.get(n).cloned().unwrap_or_else(|| n.to_owned()), &Default::default());
                    for (_, f) in &all {
                        for s in flow::steps(f, &["_G".to_owned()], false).unwrap_or_default() {
                            let Action::Call { function, arguments, .. } = &s.action else { continue };
                            let e = calls.entry(show(function)).or_insert_with(|| (0, String::new()));
                            e.0 += 1;
                            let given = arguments.iter().map(show).collect::<Vec<_>>().join(", ");
                            if given.matches('"').count() > e.1.matches('"').count() && given.len() < 200 { e.1 = given; }
                        }
                    }
                    let mut calls: Vec<_> = calls.into_iter().collect();
                    calls.sort_by_key(|c| std::cmp::Reverse(c.1.0));
                    calls.iter().for_each(|c| println!("{} {}({})", c.1.0, c.0, c.1.1));
                }
                return Ok(());
            }
            let mut f = &main;
            for i in args[2].split('.').skip(1) { f = &f.functions[i.parse::<usize>()?]; }
            let steps = flow::steps(f, &["_G".to_owned()], true)?;
            let results = flow::results(&steps);
            let e = |e: &std::rc::Rc<flow::Expr>| e.show(&|n| words.get(n).cloned().unwrap_or_else(|| n.to_owned()), &results);
            let list = |l: &[std::rc::Rc<flow::Expr>]| l.iter().map(e).collect::<Vec<_>>().join(", ");
            for s in &steps {
                let label = if s.target { format!("{:>4}: ", s.at) } else { "      ".into() };
                println!("{label}{}", match &s.action {
                    Action::Call { function, arguments, position } => format!("{}{}({})", results.get(position).map_or(String::new(), |r| format!("r{r} = ")), e(function), list(arguments)),
                    Action::Set { target, value } => format!("{} = {}", e(target), e(value)),
                    Action::If { condition, to } => format!("if {} goto {to}", e(condition)),
                    Action::Goto(to) => format!("goto {to}"),
                    Action::Return(l) => format!("return {}", list(l)),
                    Action::For { variable, from, to, step, end } => format!("for {} = {}, {}, {} else {end}", e(variable), e(from), e(to), e(step)),
                    Action::Each { variables, function, arguments, end } => format!("each {} in {}({}) else {end}", list(variables), e(function), list(arguments)),
                });
            }
        }
        // text-codes <folder with .dat files> or <arc> <language>: control codes of all texts with their amount and arguments
        "text-codes" => {
            let mut files: Vec<(String, Vec<u8>)> = Vec::new();
            if let Some(language) = args.get(2) {
                let fs = Trpfs::open(Path::new(arg(1)?))?;
                for (i, p) in fs.packs.iter().enumerate().filter(|(_, p)| p.name.starts_with(&format!("arc/messagedat{language}")) && !p.name.contains("JPN_KANJI") ) {
                    for d in fs.unpack(i as u32)?.values() { files.push((p.name.clone(), d.to_vec())); }
                }
            } else {
                for e in std::fs::read_dir(arg(1)?)?.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "dat")) { files.push((e.path().display().to_string(), std::fs::read(e.path())?)); }
            }
            let mut codes = std::collections::BTreeMap::<(u16, usize), (usize, String, std::collections::BTreeSet<Vec<u16>>)>::new();
            let (mut lines, mut chars) = (0, 0);
            for (name, d) in &files {
                for l in pkm_rom_viewer::text::units(d).unwrap_or_default() {
                    (lines, chars) = (lines + 1, chars + l.len());
                    let mut i = 0;
                    while i < l.len() {
                        if l[i] == 0x10 && i + 2 < l.len() {
                            let n = l[i + 1] as usize;
                            let given = l.get(i + 3..i + 2 + n).unwrap_or_default().to_vec();
                            let e = codes.entry((l[i + 2], given.len())).or_insert_with(|| (0, name.clone(), Default::default()));
                            e.0 += 1;
                            if e.2.len() < 6 { e.2.insert(given); }
                            i += 2 + n;
                        } else {
                            if l[i] < 0x20 || (0xE000..0xF900).contains(&l[i]) { codes.entry((l[i], 99)).or_insert_with(|| (0, name.clone(), Default::default())).0 += 1; }
                            i += 1;
                        }
                    }
                }
            }
            println!("{} files, {lines} lines, {chars} characters", files.len());
            // SHOW=<code in hex>: a few short texts with it, codes in brackets
            if let Some(wanted) = std::env::var("SHOW").ok().and_then(|c| u16::from_str_radix(&c, 16).ok()) {
                let all = files.iter().flat_map(|(n, d)| pkm_rom_viewer::text::units(d).unwrap_or_default().into_iter().map(move |l| (n, l)));
                for (n, l) in all.filter(|(_, l)| l.len() < 90 && l.windows(3).any(|w| w[0] == 0x10 && w[2] == wanted)).step_by(7).take(6) {
                    let shown: String = l.iter().map(|u| if *u < 0x20 || *u >= 0xE000 { format!("[{u:x}]") } else { char::from_u32(*u as u32).unwrap_or('?').to_string() }).collect();
                    println!("{} {shown}", n.rsplit("German").next().unwrap_or(n));
                }
                return Ok(());
            }
            for ((code, n), (count, name, given)) in codes { println!("{code:04X} args {n} x{count} {name} {given:x?}"); }
        }
        // tr-row <arc> <path or #hash> <row>,...: fields of single rows of a list without a schema
        "tr-row" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let d = match arg(2)?.strip_prefix('#') { Some(h) => fs.read_hash(u64::from_str_radix(h, 16)?)?, None => fs.read(arg(2)?)? };
            let list = flat::root(&d)?.vec(0);
            println!("{} rows", list.len);
            for i in arg(3)?.split(',') {
                let Some(t) = list.table(i.parse()?) else { continue };
                println!("== {i}: {} fields", t.field_count());
                for k in 0..t.field_count() {
                    let Some(p) = t.field(k) else { continue };
                    let end = (k + 1..t.field_count()).chain(0..k).filter_map(|j| t.field(j)).filter(|q| *q > p).min().unwrap_or(p + 8).min(p + 32);
                    let v = t.vec(k);
                    let extra = if v.len > 0 && v.len < 300 && v.pos + v.len <= d.len() { format!("  vec {} {:02x?}", v.len, &d[v.pos..(v.pos + 48).min(d.len())]) } else { String::new() };
                    println!("  [{k}] {:02x?}{extra}", &d[p..end.min(d.len())]);
                }
            }
        }
        // tr-enums <arc> <type>: enumerations of the schema of a table
        "tr-enums" => {
            use pkm_rom_viewer::switch::schema::Sheets;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let sheets = Sheets::find(&fs, |n| ["data", "param_"].iter().any(|p| n.contains(p)) && !n.contains("message"));
            for (name, values) in sheets.one(&fs, arg(2)?).context("no such table")?.enums() { println!("{name}: {}", values.iter().map(|(n, w)| format!("{n} {w}")).collect::<Vec<_>>().join(", ")); }
        }
        // tr-shapes <arc>: collision files of all scenes with their kinds of shapes and triangles
        "tr-shapes" => {
            use pkm_rom_viewer::switch::havok;
            use rayon::prelude::*;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let found: Vec<(String, Result<(usize, usize), String>)> = (0..fs.packs.len() as u32).into_par_iter().flat_map_iter(|p| {
                let files = fs.unpack(p).unwrap_or_default();
                files.iter().filter(|(_, d)| d.get(4..8) == Some(b"TAG0")).map(|(h, d)| {
                    let mut kinds = havok::shapes(d).unwrap_or_default();
                    kinds.sort();
                    kinds.dedup();
                    (kinds.join("+"), havok::mesh(d).map(|m| (m.vertices.len(), m.triangles.len())).map_err(|e| format!("{h:016x} {} bytes: {e:#}", d.len())))
                }).collect::<Vec<_>>()
            }).collect();
            let mut by = std::collections::BTreeMap::<&str, (usize, usize, usize, String)>::new();
            for (k, r) in &found {
                let e = by.entry(k).or_default();
                e.0 += 1;
                match r { Ok((v, t)) => { e.1 += v; e.2 += t; } Err(x) => e.3 = x.clone() }
            }
            by.iter().for_each(|(k, e)| println!("{k}: {} files, {} vertices, {} triangles, {} errors {}", e.0, e.1, e.2, found.iter().filter(|f| f.0 == *k && f.1.is_err()).count(), e.3));
        }
        // tr-shape <arc> <path or #hash>: types and items of a collision file
        "tr-shape" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let d = match arg(2)?.strip_prefix('#') { Some(h) => fs.read_hash(u64::from_str_radix(h, 16)?)?, None => fs.read(arg(2)?)? };
            for n in [b"TYPE", b"TCRF", b"TCID", b"TNA1", b"TNAM", b"TBDY", b"TBOD", b"ITEM", b"DATA"] {
                if let Some(at) = d.windows(4).position(|w| w == n) { println!("{} at {at:x}, size {:02x?}", String::from_utf8_lossy(n), &d[at - 4..at]); }
            }
            pkm_rom_viewer::switch::havok::outline(&d)?.iter().for_each(|l| println!("{l}"));
        }
        // tr-tree <arc>: scenes with the paths of the scenes they include, and whether these exist
        "tr-tree" => {
            use rayon::prelude::*;
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let mut found: Vec<String> = (0..fs.packs.len() as u32).into_par_iter().filter(|p| ["scene", "world"].iter().any(|w| fs.packs[*p as usize].name.contains(w))).flat_map_iter(|p| {
                let files = fs.unpack(p).unwrap_or_default();
                files.iter().filter_map(|(h, d)| {
                    let name = pkm_rom_viewer::switch::scene::name(d)?;
                    fn walk(t: &flat::Table, out: &mut Vec<String>) {
                        if t.str(0) == Some("SubScene") && let Ok(d) = flat::root(t.vec(1).bytes()) { out.push(d.str(0).unwrap_or("?").to_owned()); }
                        t.vec(2).tables().for_each(|c| walk(&c, out));
                    }
                    let mut subs = Vec::new();
                    flat::root(d).ok()?.vec(4).tables().for_each(|t| walk(&t, &mut subs));
                    (!subs.is_empty()).then(|| format!("{name}\t{h:016x}\t{}\t{}", fs.packs[p as usize].name, subs.join(" ")))
                }).collect::<Vec<_>>()
            }).collect();
            found.sort();
            found.iter().for_each(|f| println!("{f}"));
        }
        // tr-pairs <arc>: scenes that exist once per edition, and in what the two files differ
        "tr-pairs" => {
            use pkm_rom_viewer::switch::{scene, trpfs::other_ending};
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let mut all = std::collections::HashMap::new();
            for p in (0..fs.packs.len() as u32).filter(|p| fs.packs[*p as usize].name.starts_with("arc/worldscene")) {
                for (h, d) in fs.unpack(p)?.iter().filter(|(_, d)| scene::name(d).is_some()) { all.insert(*h, (p, d.clone())); }
            }
            let (mut same, mut different, mut single, mut across) = (0, Vec::new(), Vec::new(), 0);
            for (h, (p, d)) in &all {
                let other = [".trscn", ".trsog"].iter().map(|k| other_ending(*h, &format!("_0{k}"), &format!("_1{k}"))).find(|o| all.contains_key(o));
                let name = scene::name(d).unwrap_or("?");
                match other.map(|o| &all[&o]) {
                    None => single.push(name),
                    Some((q, e)) => {
                        across += usize::from(p != q);
                        let n = d.iter().zip(e.iter()).filter(|(a, b)| a != b).count();
                        if d.len() == e.len() && n == 0 { same += 1 } else { different.push(format!("{name} {} {} bytes, {n} differ", d.len(), e.len())) }
                    }
                }
            }
            different.sort();
            single.sort();
            println!("{} scenes, {same} equal, {across} in another pack, {} different, {} alone", all.len(), different.len(), single.len());
            different.iter().take(40).for_each(|d| println!("  {d}"));
            println!("alone {:?}", &single[..single.len().min(30)]);
        }
        // tr-parents <arc>: single-byte fields of objects and their parents against how far apart their stored places are
        "tr-parents" => {
            use pkm_rom_viewer::switch::scene;
            type Table = std::collections::BTreeMap<String, ([usize; 3], String)>;
            // Fields without the name and the place. References are shown as such.
            fn marks(e: &scene::Entry) -> String {
                let short = if e.kind == "trinity_ScenePoint" { "P" } else { "O" };
                let list: Vec<String> = (2..e.data.field_count()).filter_map(|k| e.data.field(k).map(|p| {
                    let next = (0..e.data.field_count()).filter_map(|j| e.data.field(j)).filter(|q| *q > p).min().unwrap_or(p + 4);
                    if next - p < 4 || e.data.buf[p] < 2 { format!("{k}:{}", e.data.buf[p]) } else { format!("{k}:ref") }
                })).collect();
                format!("{short}{}{{{}}}", if e.template.is_some() { "t" } else { "" }, list.join(" "))
            }
            fn place(e: &scene::Entry) -> glam::Vec3 { e.local().transform_point3(glam::Vec3::ZERO) }
            fn walk(e: &scene::Entry, parent: Option<(&scene::Entry, glam::Vec3)>, name: &str, out: &mut Table) {
                if e.is_object() && let Some((p, at)) = parent && at.length() > 500.0 {
                    let mine = place(e);
                    // Near its parent as it is, small as an offset, or neither
                    let class = if mine.distance(at) < 200.0 { 0 } else if mine.length() < 200.0 { 1 } else { 2 };
                    let t = out.entry(format!("{} > {}", marks(p), marks(e))).or_default();
                    t.0[class] += 1;
                    if t.1.is_empty() || class == 0 { t.1 = format!("{name}: {} {at:.0} > {} {mine:.0}", p.name(), e.name()); }
                }
                let own = place(e);
                e.children().for_each(|c| walk(&c, if e.is_object() { Some((e, own)) } else { parent }, name, out));
            }
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let mut out = Table::new();
            for p in (0..fs.packs.len() as u32).filter(|p| fs.packs[*p as usize].name.starts_with("arc/worldscene")) {
                for d in fs.unpack(p)?.values() {
                    let Some(n) = scene::name(d) else { continue };
                    scene::entries(d).for_each(|e| walk(&e, None, n, &mut out));
                }
            }
            println!("absolute / offset / neither");
            for (k, (c, e)) in out { println!("{c:?} {k}   {e}"); }
        }
        // tr-chain <arc> <part of a scene name> <part of an object name>: objects with those above them, raw fields and places
        "tr-chain" => {
            use pkm_rom_viewer::switch::scene;
            fn walk(e: &scene::Entry, wanted: &str, above: &mut Vec<String>) {
                let place = if e.kind == "trinity_ScenePoint" { e.data.floats::<3>(1) } else { e.data.table(1).and_then(|t| t.floats::<3>(2)) };
                let raw: Vec<String> = (0..e.data.field_count()).filter(|k| *k != 1).filter_map(|k| e.data.field(k).map(|p| format!("{k}={:02x?}", &e.data.buf[p..(p + 4).min(e.data.buf.len())]))).collect();
                above.push(format!("{} [{}] <- {:?} at {place:?} {}", e.kind, e.name(), e.template, raw.join(" ")));
                if e.is_object() && e.name().contains(wanted) { above.iter().for_each(|a| println!("  {a}")); println!("  --"); }
                e.children().for_each(|c| walk(&c, wanted, above));
                above.pop();
            }
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            for p in (0..fs.packs.len() as u32).filter(|p| fs.packs[*p as usize].name.starts_with("arc/worldscene")) {
                for (h, d) in fs.unpack(p)?.iter() {
                    let Some(n) = scene::name(d).filter(|n| n.contains(args[2].as_str())) else { continue };
                    println!("{n} {h:016x}");
                    scene::entries(d).for_each(|e| walk(&e, arg(3).unwrap(), &mut Vec::new()));
                }
            }
        }
        // tr-packs <arc>: names and sizes of all packs
        "tr-packs" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            for (p, h) in fs.packs.iter().zip(&fs.pack_files) { println!("{}\t{}", p.name, h.len()); }
        }
        // events <bank folder> <file with words>: how many streams the words name
        "events" => {
            let banks = pkm_rom_viewer::switch::wwise::Banks::open(Path::new(arg(1)?));
            let words: Vec<String> = std::fs::read_to_string(arg(2)?)?.lines().map(str::to_owned).collect();
            let names = pkm_rom_viewer::switch::events::names(&banks, &words);
            let mut stats = std::collections::BTreeMap::<String, (usize, usize, Vec<&str>)>::new();
            for e in &banks.entries {
                let s = stats.entry(e.file_name().to_owned()).or_default();
                s.0 += 1;
                if let Some(n) = names.get(&e.id) { s.1 += 1; if s.1 % 40 == 1 { s.2.push(n); } }
            }
            for (bank, (all, named, some)) in stats { println!("{bank}: {named} of {all} {:?}", &some[..some.len().min(6)]); }
        }
        // sounds <game> <every nth>: decodes sounds and prints statistics
        "sounds" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let n: usize = arg(2)?.parse()?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::Sound).step_by(n).collect();
            let res: Vec<_> = list.par_iter().map(|&i| (i, lib.load_sound(i))).collect();
            let mut stats = std::collections::BTreeMap::<String, (usize, f32)>::new();
            for (i, r) in &res {
                let a = &lib.assets()[*i];
                match r {
                    Ok(s) => {
                        let e = stats.entry(format!("{} / {}", a.group, s.format)).or_default();
                        e.0 += 1;
                        e.1 += s.duration();
                        let peak = s.peaks(1).first().copied().unwrap_or(0.0);
                        if peak < 0.001 || s.duration() < 0.01 { println!("silent: {} {} {:.2}s {}", a.group, a.name, s.duration(), s.format); }
                    }
                    Err(e) => println!("ERR {} {}: {e:#}", a.group, a.name),
                }
            }
            println!("{} sounds", res.len());
            for (k, (n, d)) in stats { println!("{k}: {n}, avg {:.1}s", d / n as f32); }
        }
        // data <game> [table or id [query]]: counts and problems, records of a table, or one record
        "data" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let t = Instant::now();
            let d = lib.data().context("no data")?;
            match args.get(2) {
                None => {
                    println!("read in {:?}", t.elapsed());
                    for (id, title, list) in d.tables() { println!("{id} ({title}): {} {:?}", list.len(), list.iter().take(5).map(|r| r.name.as_str()).collect::<Vec<_>>()); }
                    println!("notes {:?}", d.notes);
                    let known = lib.assets().iter().map(|a| a.path.as_str()).collect();
                    let bad = d.check(&known);
                    println!("{} dead references {:?}", bad.len(), bad.iter().take(12).collect::<Vec<_>>());
                }
                Some(id) => match d.get(id) {
                    Some(r) => println!("{}", serde_json::to_string_pretty(&r.value)?),
                    None => for r in d.search(Some(id), args.get(3).map_or("", |q| q)) { println!("{}", r.value); },
                },
            }
        }
        // data-export <game> <folder>: all data as JSON files
        "data-export" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let d = lib.data().context("no data")?;
            println!("{} files", pkm_rom_viewer::gamedata::export::export(&d, &lib.title(), lib.assets(), None, Path::new(arg(2)?))?.len());
        }
        // lengths <game> <group> <every nth>: seconds of the sounds of a group
        "lengths" => {
            use rayon::prelude::*;
            let lib = library::open(Path::new(arg(1)?))?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| lib.assets()[i].kind == Kind::Sound && lib.assets()[i].group == args[2]).step_by(arg(3)?.parse()?).collect();
            for (i, r) in list.par_iter().map(|&i| (i, lib.load_sound(i).map(|s| s.duration()))).collect::<Vec<_>>() { print!("{} {}; ", lib.assets()[i].name, r.map_or_else(|e| e.to_string(), |d| format!("{d:.0}"))); }
            println!();
        }
        // wav <game> <name part> <out>
        // envelopes <game> <part of names> [columns]: length and loudness over time of sounds, to find the
        // same ones in another game
        "envelopes" => {
            use rayon::prelude::*;
            let columns: usize = args.get(3).and_then(|c| c.parse().ok()).unwrap_or(24);
            let lib = library::open(Path::new(arg(1)?))?;
            let list: Vec<usize> = (0..lib.assets().len()).filter(|&i| { let a = &lib.assets()[i]; a.kind == Kind::Sound && format!("{}|{}", a.group, a.name).contains(&args[2]) }).collect();
            let lines: Vec<String> = list.par_iter().filter_map(|&i| {
                let s = lib.load_sound(i).ok()?;
                Some(format!("{}\t{:.3}\t{}", lib.assets()[i].name, s.duration(), s.peaks(columns).iter().map(|p| format!("{p:.2}")).collect::<Vec<_>>().join(" ")))
            }).collect();
            lines.iter().for_each(|l| println!("{l}"));
        }
        "wav" => {
            let lib = library::open(Path::new(arg(1)?))?;
            let i = lib.assets().iter().position(|a| a.kind == Kind::Sound && a.name.contains(arg(2).unwrap())).context("no such sound")?;
            let s = lib.load_sound(i)?;
            println!("{} {} {:.2}s {} Hz x{}", lib.assets()[i].name, s.format, s.duration(), s.rate, s.channels);
            std::fs::write(arg(3)?, s.to_wav())?;
        }
        "tr-extract" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let d = match arg(2)?.strip_prefix('#') { Some(h) => fs.read_hash(u64::from_str_radix(h, 16)?)?, None => fs.read(arg(2)?)? };
            std::fs::write(arg(3)?, &**d)?;
        }
        c => anyhow::bail!("unknown command {c}"),
    }
    Ok(())
}

fn memchr(d: &[u8], text: &[u8]) -> Option<usize> {
    let first = *text.first()?;
    d.iter().enumerate().filter(|(_, b)| **b == first).map(|(i, _)| i).find(|&i| d[i..].starts_with(text))
}

fn shoot(m: &Model, clip: Option<&dyn Clip>, frame: f32, out: &str) -> Result<()> {
    let mut pose = m.rest_pose();
    if let Some(c) = clip {
        println!("clip: {} frames @ {} fps, {} matches", c.frames(), c.fps(), c.matches(m));
        c.apply(m, frame, &mut pose);
        let ang: Vec<f32> = pose.joints.iter().zip(&m.rest).map(|(a, b)| glam::Quat::from_mat3(&a.rot).angle_between(glam::Quat::from_mat3(&b.rot)).to_degrees()).collect();
        if std::env::var("JOINTS").is_ok() {
            for (i, (a, b)) in pose.joints.iter().zip(&m.rest).enumerate() {
                println!("{:26} ang {:6.1} dt {:.3} s {:?} t {:?} rest {:?}", m.joint_names[i], ang[i], (a.trans - b.trans).length(), a.scale.to_array(), a.trans.to_array(), b.trans.to_array());
            }
        }
        println!("mean angle to rest {:.2}, max {:.1}", ang.iter().sum::<f32>() / ang.len() as f32, ang.iter().cloned().fold(0.0, f32::max));
    }
    let pal = m.resolve(&pose).palette;
    let bad: Vec<_> = pal.iter().enumerate().filter(|(_, p)| !p.is_finite()).map(|(i, _)| i).collect();
    // In the rest pose every skin matrix should be close to identity.
    let far = pal.iter().filter(|p| !p.abs_diff_eq(glam::Mat4::IDENTITY, 0.02)).count();
    println!("palette {}: {} not finite {:?}, {far} differ from identity", pal.len(), bad.len(), &bad[..bad.len().min(8)]);
    let bounds = m.bounds(&pose);
    println!("bounds {bounds:?}");
    let mut r = render::headless()?;
    r.set_model(Some(m));
    let opts = ViewOptions { background: [0.1, 0.11, 0.13], ..Default::default() };
    r.render(m, &pose, &Camera::frame(bounds, 1.0), &opts, [720, 720]);
    r.read_back()?.save(out)?;
    Ok(())
}

/// Renders clips one after another, blending poses at the transitions.
fn sequence(m: &library::LoadedModel, out: &Path, specs: &[String]) -> Result<()> {
    const FPS: f32 = 60.0;
    const BLEND: usize = 15;
    let model = &m.model;
    let pose_at = |c: &dyn Clip, t: f32| {
        let mut p = model.rest_pose();
        let n = c.frames().max(1.0);
        c.apply(model, (t * c.fps()) % n, &mut p);
        p
    };
    let mut parts = Vec::new();
    for s in specs {
        let (name, n) = s.split_once('*').unwrap_or((s, "1"));
        let clip = &m.clips.iter().find(|c| c.name.contains(name)).with_context(|| format!("no clip {name}"))?.clip;
        let length = clip.frames() / clip.fps();
        // Frame the largest single pose; the camera follows any movement.
        let boxes: Vec<_> = (0..16)
            .map(|k| model.bounds(&pose_at(&**clip, (length * k as f32 / 16.0).min(length - 0.02))))
            .collect();
        let center = |b: &(glam::Vec3, glam::Vec3)| (b.0 + b.1) * 0.5;
        eprintln!("{name}: center moves from {:.2} to {:.2}", center(&boxes[0]), center(&boxes[15]));
        let size = boxes.iter().map(|b| (b.1 - b.0).length()).fold(0.0, f32::max);
        let mean = boxes.iter().map(center).sum::<glam::Vec3>() / boxes.len() as f32;
        let half = glam::Vec3::splat(size / 3f32.sqrt() * 0.5);
        let count = (length * n.parse::<f32>()? * FPS) as usize;
        parts.push((&**clip, count, Camera::frame((mean - half, mean + half), 16.0 / 9.0)));
    }
    std::fs::create_dir_all(out)?;
    let radius = parts.iter().map(|p| p.2.radius).fold(0.0, f32::max);
    let opts = ViewOptions { background: [0.012, 0.014, 0.022], ..Default::default() };
    let mut r = render::headless()?;
    r.set_model(Some(model));
    let mut cam = Camera { radius, ..parts.first().context("no clips")?.2 };
    let mut frame = 0;
    let mut last: Option<Pose> = None;
    let total: usize = parts.iter().map(|p| p.1).sum();
    let out = &out;
    rayon::scope(|scope| -> Result<()> {
        for (spec, (clip, count, goal)) in specs.iter().zip(&parts) {
            println!("{spec}\t{frame}\t{count}");
            let from = last.clone();
            for k in 0..*count {
                let mut pose = pose_at(*clip, k as f32 / FPS);
                if let (Some(a), true) = (&from, k < BLEND) {
                    let t = k as f32 / BLEND as f32;
                    let t = t * t * (3.0 - 2.0 * t);
                    for (j, a) in pose.joints.iter_mut().zip(&a.joints) {
                        let q = glam::Quat::from_mat3(&a.rot).slerp(glam::Quat::from_mat3(&j.rot), t);
                        j.rot = glam::Mat3::from_quat(q);
                        j.trans = a.trans.lerp(j.trans, t);
                        j.scale = a.scale.lerp(j.scale, t);
                    }
                }
                cam.target = cam.target.lerp(goal.target, 0.06);
                cam.distance += (goal.distance * 0.8 - cam.distance) * 0.06;
                cam.yaw = 0.65 + 0.3 * (frame as f32 / total as f32 * std::f32::consts::TAU).cos();
                r.render(model, &pose, &cam, &opts, [1280, 720]);
                let image = r.read_back()?;
                let path = out.join(format!("{frame:05}.png"));
                // Encoding is slower than rendering, so use the other cores.
                scope.spawn(move |_| image.save(&path).expect("write frame"));
                frame += 1;
                last = Some(pose);
            }
        }
        Ok(())
    })
}
