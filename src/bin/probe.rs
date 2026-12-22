//! Developer tool: inspects archives and exercises the decoders without a GUI.

use anyhow::{Context, Result};
use pkm_rom_viewer::render::{self, Camera, ViewOptions};
use pkm_rom_viewer::scene::{Clip, Model};
use pkm_rom_viewer::switch::{anim::TrinityClip, flat, model, trpfs::Trpfs};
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
        "tr-extract" => {
            let fs = Trpfs::open(Path::new(arg(1)?))?;
            std::fs::write(arg(3)?, &**fs.read(arg(2)?)?)?;
        }
        c => anyhow::bail!("unknown command {c}"),
    }
    Ok(())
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
