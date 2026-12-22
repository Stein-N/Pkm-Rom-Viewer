//! Developer tool: inspects archives and exercises the decoders without a GUI.

use anyhow::{Context, Result};
use pkm_rom_viewer::switch::{flat, trpfs::Trpfs};
use std::path::Path;
use std::time::Instant;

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
        "tr-dump" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            let d = fs.read(arg(2)?)?;
            println!("{} bytes, pack {}", d.len(), fs.packs[fs.pack_of(arg(2)?).unwrap() as usize].name);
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
        "tr-extract" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            std::fs::write(arg(3)?, &**fs.read(arg(2)?)?)?;
        }
        c => anyhow::bail!("unknown command {c}"),
    }
    Ok(())
}
