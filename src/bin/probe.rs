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
        "tr-extract" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            std::fs::write(arg(3)?, &**fs.read(arg(2)?)?)?;
        }
        c => anyhow::bail!("unknown command {c}"),
    }
    Ok(())
}
