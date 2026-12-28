//! Pictures for the list of games. Switch games contain theirs. For the others
//! the cover comes from the internet once and is kept in a folder afterwards.

use crate::masters::pack;
use crate::{games, n3ds, nds, net};
use anyhow::{Context, Result, ensure};
use image::imageops::{self, FilterType};
use image::{DynamicImage, ImageReader, Limits, RgbaImage};
use serde_json::Value;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

const COVERS: &str = "https://art.gametdb.com";
/// Entry of Pokémon Masters EX in the App Store
const MASTERS: &str = "https://itunes.apple.com/lookup?id=1442061397&country=de";
/// Covers of the older games, by the names a preservation project gave them
const BOXES: &str = "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy";
const OLDER: [(&str, &str); 11] = [
    ("POKEMON RED", "/master/Named_Boxarts/Pokemon%20-%20Rote%20Edition%20(Germany)%20(SGB%20Enhanced)"),
    ("POKEMON BLUE", "/master/Named_Boxarts/Pokemon%20-%20Blaue%20Edition%20(Germany)%20(SGB%20Enhanced)"),
    ("POKEMON YELLOW", "/master/Named_Boxarts/Pokemon%20-%20Gelbe%20Edition%20-%20Special%20Pikachu%20Edition%20(Germany)%20(CGB%2BSGB%20Enhanced)"),
    ("POKEMON_GLD", "_Color/master/Named_Boxarts/Pokemon%20-%20Goldene%20Edition%20(Germany)%20(SGB%20Enhanced)%20(GB%20Compatible)"),
    ("POKEMON_SLV", "_Color/master/Named_Boxarts/Pokemon%20-%20Silberne%20Edition%20(Germany)%20(SGB%20Enhanced)%20(GB%20Compatible)"),
    ("PM_CRYSTAL", "_Color/master/Named_Boxarts/Pokemon%20-%20Kristall-Edition%20(Germany)"),
    ("AXV", "_Advance/master/Named_Boxarts/Pokemon%20-%20Rubin-Edition%20(Germany)"),
    ("AXP", "_Advance/master/Named_Boxarts/Pokemon%20-%20Saphir-Edition%20(Germany)"),
    ("BPR", "_Advance/master/Named_Boxarts/Pokemon%20-%20Feuerrote%20Edition%20(Germany)"),
    ("BPG", "_Advance/master/Named_Boxarts/Pokemon%20-%20Blattgruene%20Edition%20(Germany)"),
    ("BPE", "_Advance/master/Named_Boxarts/Pokemon%20-%20Smaragd-Edition%20(Germany)"),
];
const LARGEST: u64 = 4 << 20;

/// Square picture of a game, `size` pixels wide. `store` keeps downloads; files
/// in it are used as they are, so they can be replaced.
pub fn load(game: &Path, store: Option<&Path>, size: u32) -> Option<RgbaImage> {
    let ext = game.extension().unwrap_or_default().to_ascii_lowercase();
    // Not there before the download, but already offered
    if game.file_name().is_some_and(|n| n == pack::NAME) {
        return stored(store, "Masters EX", masters_icon).ok().map(|i| square(&i, 0.0, 1.0, size));
    }
    if game.is_dir() {
        // Not every dump has the icon, but the user may have put a picture there.
        let own = || stored(store, &games::identify(game).code, || anyhow::bail!("no picture")).ok();
        return switch_icon(game).or_else(own).map(|i| square(&i, 0.0, 1.0, size));
    }
    if matches!(ext.to_str(), Some("gb" | "gbc" | "sgb" | "gba")) {
        let code = games::identify(game).code;
        let id = if code.len() == 4 { &code[..3] } else { &code };
        let (_, place) = OLDER.iter().find(|o| o.0 == id)?;
        return stored(store, id, || fetch(&format!("{BOXES}{place}.png"))).ok().map(|i| square(&i, 0.0, 1.0, size));
    }
    // The boxes have a strip with the name of the console at one side.
    let (system, code, icon, left, right) = match ext.to_str()? {
        "nds" | "srl" => {
            let rom = nds::rom::Rom::open(game).ok()?;
            let icon = rom.icon();
            ("ds", rom.code, icon, 0.175, 1.0)
        }
        // Encrypted games have no readable icon, but their code is known.
        _ => ("3ds", games::identify(game).code, n3ds::rom::Rom::open(game).ok().and_then(|r| r.icon()), 0.0, 0.89),
    };
    // "CTR-P-ECRA"
    let id = code.rsplit('-').next().unwrap_or_default();
    match stored(store, id, || cover(system, id)) {
        Ok(i) => Some(square(&i, left, right, size)),
        Err(_) => icon.map(|i| square(&i, 0.0, 1.0, size)),
    }
}

/// Takes a picture from the folder or gets it and puts it there.
fn stored(store: Option<&Path>, name: &str, get: impl FnOnce() -> Result<Vec<u8>>) -> Result<RgbaImage> {
    let files = |ext: &&str| Some(store?.join(format!("{name}.{ext}")));
    let old = ["png", "jpg"].iter().filter_map(files).find_map(|p| decode(&fs::read(p).ok()?).ok());
    if let Some(i) = old {
        return Ok(i);
    }
    let data = get()?;
    let picture = decode(&data)?;
    if let Some(dir) = store {
        let ext = if data.starts_with(b"\x89PNG") { "png" } else { "jpg" };
        // Without a place to keep it, it is loaded again next time.
        let _ = fs::create_dir_all(dir).and_then(|()| fs::write(dir.join(format!("{name}.{ext}")), &data));
    }
    Ok(picture)
}

fn decode(data: &[u8]) -> Result<RgbaImage> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format()?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(4096), Some(4096));
    reader.limits(limits);
    Ok(reader.decode().map(DynamicImage::into_rgba8)?)
}

/// The largest square in the middle of the part between `left` and `right`.
fn square(i: &RgbaImage, left: f32, right: f32, size: u32) -> RgbaImage {
    let (w, h) = (i.width() as f32, i.height() as f32);
    let side = (w * (right - left)).min(h);
    let [x, y] = [w * (left + right), h].map(|v| ((v - side) / 2.0).round() as u32);
    let side = (side as u32).max(1);
    let part = imageops::crop_imm(i, x, y, side, side).to_image();
    // The icons of the older consoles are pixel art.
    let filter = if part.width() < size { FilterType::Nearest } else { FilterType::Lanczos3 };
    imageops::resize(&part, size, size, filter)
}

fn switch_icon(game: &Path) -> Option<RgbaImage> {
    let entries = fs::read_dir(game.join("control")).ok()?.flatten().map(|e| e.path());
    let name = |p: &PathBuf| p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut icons: Vec<PathBuf> = entries.filter(|p| name(p).starts_with("icon_")).collect();
    icons.sort_by_key(|p| match name(p).as_str() {
        "icon_German" => 0,
        "icon_AmericanEnglish" | "icon_BritishEnglish" => 1,
        _ => 2,
    });
    icons.iter().find_map(|p| decode(&fs::read(p).ok()?).ok())
}

/// Folders of the cover collection that may have the game, best one first
fn regions(id: &str) -> Vec<&'static str> {
    let own = match id.as_bytes().get(3) {
        Some(b'D' | b'P') => "DE",
        Some(b'E') => "US",
        Some(b'J') => "JA",
        Some(b'F') => "FR",
        Some(b'S') => "ES",
        Some(b'I') => "IT",
        Some(b'K') => "KO",
        _ => "EN",
    };
    let mut all = vec![own];
    all.extend(["EN", "US", "JA"].into_iter().filter(|r| *r != own));
    all
}

fn cover(system: &str, id: &str) -> Result<Vec<u8>> {
    // Becomes part of the address and of a file name.
    ensure!(id.len() == 4 && id.bytes().all(|b| b.is_ascii_alphanumeric()), "no product code");
    for region in regions(id) {
        match fetch(&format!("{COVERS}/{system}/coverM/{region}/{id}.jpg")) {
            Err(e) if matches!(e.downcast_ref(), Some(ureq::Error::StatusCode(404))) => {}
            other => return other,
        }
    }
    anyhow::bail!("no cover")
}

fn masters_icon() -> Result<Vec<u8>> {
    let entry: Value = serde_json::from_slice(&fetch(MASTERS)?)?;
    let url = entry["results"][0]["artworkUrl512"].as_str().filter(|u| u.starts_with("https://"));
    fetch(url.context("no icon")?)
}

fn fetch(url: &str) -> Result<Vec<u8>> {
    let mut reply = net::agent(Duration::from_secs(20)).get(url).call()?;
    Ok(reply.body_mut().with_config().limit(LARGEST).read_to_vec()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn png(i: &RgbaImage) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        i.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn the_strip_of_the_box_is_cut_off() {
        let (strip, art) = (Rgba([255, 0, 0, 255]), Rgba([0, 0, 255, 255]));
        let ds = RgbaImage::from_fn(400, 352, |x, _| if x < 70 { strip } else { art });
        let s = square(&ds, 0.175, 1.0, 64);
        assert_eq!(s.dimensions(), (64, 64));
        assert!(s.pixels().all(|p| *p == art));
        assert_eq!(square(&RgbaImage::from_pixel(1, 9, art), 0.0, 1.0, 8).dimensions(), (8, 8));
    }

    #[test]
    fn pictures_are_only_loaded_once() {
        let dir = std::env::temp_dir().join(format!("pkm-keyart-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let data = png(&RgbaImage::from_pixel(5, 4, Rgba([1, 2, 3, 255])));
        assert!(stored(Some(&dir), "IRBD", || anyhow::bail!("offline")).is_err());
        assert!(stored(Some(&dir), "IRBD", || Ok(b"<html>".to_vec())).is_err());
        assert!(!dir.exists());
        assert_eq!(stored(Some(&dir), "IRBD", || Ok(data)).unwrap().dimensions(), (5, 4));
        assert_eq!(stored(Some(&dir), "IRBD", || unreachable!()).unwrap().dimensions(), (5, 4));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn switch_games_bring_their_own() {
        let dir = std::env::temp_dir().join(format!("pkm-keyart-switch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("control")).unwrap();
        assert!(load(&dir, None, 8).is_none());
        for (name, v) in [("French", 1), ("AmericanEnglish", 2), ("German", 3)] {
            let icon = png(&RgbaImage::from_pixel(8, 8, Rgba([v, 0, 0, 255])));
            fs::write(dir.join(format!("control/icon_{name}.dat")), icon).unwrap();
            assert_eq!(load(&dir, None, 8).unwrap().get_pixel(0, 0)[0], v);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn covers_match_the_region() {
        assert_eq!(regions("IRBD"), ["DE", "EN", "US", "JA"]);
        assert_eq!(regions("ECRA"), ["EN", "US", "JA"]);
        assert!(cover("ds", "../x").is_err());
    }
}
