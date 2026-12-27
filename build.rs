//! Gives the exe its icon. The resource is written as an object file by hand,
//! because the usual ways need a resource compiler that not every toolchain has.

#[path = "src/icon.rs"]
#[allow(dead_code)]
mod icon;

use std::path::Path;

const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
const ICON: u32 = 3;
const GROUP: u32 = 14;
const ENGLISH: u32 = 0x409;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    let var = |name| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" || var("CARGO_CFG_TARGET_ARCH") != "x86_64" {
        return;
    }
    let parts = parts();
    // Microsoft's linker takes compiled resources as they are.
    let (name, data) = if var("CARGO_CFG_TARGET_ENV") == "msvc" { ("icon.res", resources(&parts)) } else { ("icon.o", object(&parts)) };
    let file = Path::new(&var("OUT_DIR")).join(name);
    std::fs::write(&file, data).expect("the output folder is writable");
    println!("cargo:rustc-link-arg-bin=pkm-rom-viewer={}", file.display());
}

fn put(out: &mut Vec<u8>, values: &[u32]) {
    values.iter().for_each(|v| out.extend(v.to_le_bytes()));
}

fn put16(out: &mut Vec<u8>, values: &[u16]) {
    values.iter().for_each(|v| out.extend(v.to_le_bytes()));
}

/// A picture as it is stored inside an icon: a bitmap without file header,
/// bottom row first, followed by an unused mask
fn bitmap(size: u32) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out, &[40, size, size * 2]);
    put16(&mut out, &[1, 32]);
    put(&mut out, &[0; 6]);
    let pixels = icon::pokeball(size);
    for row in pixels.chunks(size as usize * 4).rev() {
        row.chunks(4).for_each(|p| out.extend([p[2], p[1], p[0], p[3]]));
    }
    out.resize(out.len() + (size.div_ceil(32) * 4 * size) as usize, 0);
    out
}

/// The pictures, and at the end the list of them
fn parts() -> Vec<Vec<u8>> {
    let mut parts: Vec<Vec<u8>> = SIZES.iter().map(|&s| bitmap(s)).collect();
    let mut group = Vec::new();
    put16(&mut group, &[0, 1, SIZES.len() as u16]);
    for (i, &s) in SIZES.iter().enumerate() {
        // 256 is written as 0.
        group.extend([s as u8, s as u8, 0, 0]);
        put16(&mut group, &[1, 32]);
        put(&mut group, &[parts[i].len() as u32]);
        put16(&mut group, &[i as u16 + 1]);
    }
    parts.push(group);
    parts
}

/// Compiled resource file: entries with their type and number, one after another
fn resources(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    // An empty entry marks the format.
    put(&mut out, &[0, 32, 0xFFFF, 0xFFFF, 0, 0, 0, 0]);
    for (i, p) in parts.iter().enumerate() {
        let (kind, number) = if i < SIZES.len() { (ICON, i as u32 + 1) } else { (GROUP, 1) };
        put(&mut out, &[p.len() as u32, 32, 0xFFFF | kind << 16, 0xFFFF | number << 16, 0, 0x1010 | ENGLISH << 16, 0, 0]);
        out.extend(p);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// COFF object with the two resource sections a linker expects: the tree with
/// its entries, and the data they point to.
fn object(parts: &[Vec<u8>]) -> Vec<u8> {
    let count = SIZES.len() as u32;

    // Three levels: type, number, language
    let directory = |tree: &mut Vec<u8>, entries: &[[u32; 2]]| {
        put(tree, &[0, 0, 0]);
        put16(tree, &[0, entries.len() as u16]);
        entries.iter().for_each(|e| put(tree, e));
    };
    let below = 1 << 31;
    let icons = 16 + 8 * 2;
    let groups = icons + 16 + 8 * count;
    let languages = groups + 16 + 8;
    let entries = languages + 24 * (count + 1);
    let mut tree = Vec::new();
    directory(&mut tree, &[[ICON, below | icons], [GROUP, below | groups]]);
    let numbers: Vec<_> = (0..count).map(|i| [i + 1, below | (languages + 24 * i)]).collect();
    directory(&mut tree, &numbers);
    directory(&mut tree, &[[1, below | (languages + 24 * count)]]);
    (0..=count).for_each(|i| directory(&mut tree, &[[ENGLISH, entries + 16 * i]]));
    let (mut data, mut relocations) = (Vec::new(), Vec::new());
    for p in parts {
        // The linker adds the address of the second section.
        put(&mut relocations, &[tree.len() as u32, 1]);
        put16(&mut relocations, &[3]);
        put(&mut tree, &[data.len() as u32, p.len() as u32, 0, 0]);
        data.extend(p);
        data.resize(data.len().next_multiple_of(8), 0);
    }

    let (tree_at, data_at) = (20 + 2 * 40, 20 + 2 * 40 + tree.len());
    let relocations_at = data_at + data.len();
    let symbols_at = relocations_at + relocations.len();
    let mut out = Vec::new();
    put16(&mut out, &[0x8664, 2]);
    put(&mut out, &[0, symbols_at as u32, 2]);
    put16(&mut out, &[0, 0]);
    let mut section = |name: &[u8; 8], size: usize, at: usize, relocations: usize, n: usize| {
        out.extend(name);
        put(&mut out, &[0, 0, size as u32, at as u32, relocations as u32, 0]);
        put16(&mut out, &[n as u16, 0]);
        // Initialized data, aligned to 8, readable
        put(&mut out, &[0x4040_0040]);
    };
    section(b".rsrc$01", tree.len(), tree_at, relocations_at, parts.len());
    section(b".rsrc$02", data.len(), data_at, 0, 0);
    out.extend(tree);
    out.extend(data);
    out.extend(relocations);
    for (name, number) in [(b".rsrc$01", 1), (b".rsrc$02", 2)] {
        out.extend(name);
        put(&mut out, &[0]);
        put16(&mut out, &[number, 0]);
        // A symbol of its own file, without additions
        out.extend([3, 0]);
    }
    // No long names
    put(&mut out, &[4]);
    out
}
