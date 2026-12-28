//! Small pictures of a game for lists and maps, loaded in the background.

use eframe::egui::{self, Rect, pos2, vec2};
use pkm_rom_viewer::library::Source;
use pkm_rom_viewer::scene::Texture;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

pub struct Picture {
    pub handle: egui::TextureHandle,
    pub width: u32,
    pub height: u32,
    /// Part that is neither transparent nor black, in pixels
    pub filled: Rect,
}

fn filled(t: &Texture) -> Rect {
    let mut r = Rect::NOTHING;
    for (i, _) in t.rgba.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] > 0 && p[..3] != [0; 3]) {
        let at = pos2((i as u32 % t.width) as f32, (i as u32 / t.width) as f32);
        r = r.union(Rect::from_min_size(at, vec2(1.0, 1.0)));
    }
    r
}

type Reply = (String, Option<Texture>);

/// People of the DS games have a texture for each step. Puts those standing
/// side by side: down, up and left, as on the Game Boy.
fn figure(list: &[Texture]) -> Option<Texture> {
    let first = list.first()?;
    // The first steps to use, counted in the order of the numbers in the names
    let steps = match list.len() {
        16 => [4, 0, 8],
        12 => [3, 0, 6],
        7 | 8 => [2, 0, 4],
        _ => return None,
    };
    let row = 4 * first.width as usize;
    if list.iter().any(|t| (t.width, t.height) != (first.width, first.height) || t.rgba.len() < row * t.height as usize) {
        return None;
    }
    let mut order = list.iter().map(|t| Some((t.name.rsplit_once('.')?.1.parse::<u32>().ok()?, t))).collect::<Option<Vec<_>>>()?;
    order.sort_by_key(|o| o.0);
    let mut rgba = Vec::with_capacity(3 * row * first.height as usize);
    for y in 0..first.height as usize {
        steps.iter().for_each(|s| rgba.extend_from_slice(&order[*s].1.rgba[y * row..][..row]));
    }
    Some(Texture { width: 3 * first.width, rgba, ..first.clone() })
}

pub struct Pictures {
    /// Numbers of the assets by path
    index: HashMap<String, usize>,
    /// None while a picture is on its way, or if it is damaged
    loaded: HashMap<String, Option<Picture>>,
    channel: (Sender<Reply>, Receiver<Reply>),
    /// Pictures on their way
    waiting: usize,
}

impl Default for Pictures {
    fn default() -> Self {
        Self { index: HashMap::new(), loaded: HashMap::new(), channel: channel(), waiting: 0 }
    }
}

impl Pictures {
    pub fn set(&mut self, textures: impl Iterator<Item = (String, usize)>) {
        *self = Self { index: textures.collect(), ..Default::default() };
    }

    /// Takes what has arrived. Returns whether more is to come.
    pub fn receive(&mut self, ctx: &egui::Context) -> bool {
        while let Ok((path, t)) = self.channel.1.try_recv() {
            let show = |t: Texture| Picture { handle: super::texture_view::upload(ctx, &t, true), width: t.width, height: t.height, filled: filled(&t) };
            self.loaded.insert(path, t.filter(|t| t.width > 0 && t.height > 0).map(show));
            self.waiting -= 1;
        }
        self.waiting > 0
    }

    /// The first texture of an asset, as soon as it is there
    pub fn get(&mut self, ctx: &egui::Context, source: &Arc<dyn Source>, path: &str) -> Option<&Picture> {
        self.receive(ctx);
        if !self.loaded.contains_key(path) {
            let i = *self.index.get(path)?;
            self.loaded.insert(path.to_owned(), None);
            self.waiting += 1;
            let (tx, source, path, ctx) = (self.channel.0.clone(), source.clone(), path.to_owned(), ctx.clone());
            rayon::spawn(move || {
                let load = || source.load_textures(i).ok().and_then(|l| figure(&l).or_else(|| l.into_iter().next()));
                let _ = tx.send((path, catch_unwind(AssertUnwindSafe(load)).ok().flatten()));
                ctx.request_repaint();
            });
        }
        self.loaded.get(path)?.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_become_a_sheet() {
        // The archive sorts them by name: 1, 10, 11, 12, 2, 3 and so on.
        let mut names: Vec<u32> = (1..=12).collect();
        names.sort_by_key(|n| n.to_string());
        let step = |n: u32| Texture { name: format!("man.{n}"), width: 1, height: 2, rgba: vec![n as u8; 8], format: String::new() };
        let list: Vec<Texture> = names.into_iter().map(step).collect();
        let t = figure(&list).unwrap();
        assert_eq!((t.width, t.height), (3, 2));
        assert_eq!(t.rgba.chunks(4).map(|p| p[0]).collect::<Vec<_>>(), [4, 1, 7, 4, 1, 7]);
        assert!(figure(&list[..5]).is_none());
        let mut spot = Texture { width: 3, height: 4, rgba: vec![0; 48], ..t };
        spot.rgba[4 * (2 * 3 + 1)..][..4].fill(255);
        assert_eq!(filled(&spot), Rect::from_min_size(pos2(1.0, 2.0), vec2(1.0, 1.0)));
    }
}
