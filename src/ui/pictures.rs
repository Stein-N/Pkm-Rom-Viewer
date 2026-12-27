//! Small pictures of a game for lists and maps, loaded in the background.

use eframe::egui;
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
}

type Reply = (String, Option<Texture>);

pub struct Pictures {
    /// Numbers of the assets by path
    index: HashMap<String, usize>,
    /// None while a picture is on its way, or if it is damaged
    loaded: HashMap<String, Option<Picture>>,
    channel: (Sender<Reply>, Receiver<Reply>),
}

impl Default for Pictures {
    fn default() -> Self {
        Self { index: HashMap::new(), loaded: HashMap::new(), channel: channel() }
    }
}

impl Pictures {
    pub fn set(&mut self, textures: impl Iterator<Item = (String, usize)>) {
        *self = Self { index: textures.collect(), ..Default::default() };
    }

    /// The first texture of an asset, as soon as it is there
    pub fn get(&mut self, ctx: &egui::Context, source: &Arc<dyn Source>, path: &str) -> Option<&Picture> {
        while let Ok((path, t)) = self.channel.1.try_recv() {
            let show = |t: Texture| Picture { handle: super::texture_view::upload(ctx, &t, true), width: t.width, height: t.height };
            self.loaded.insert(path, t.filter(|t| t.width > 0 && t.height > 0).map(show));
        }
        if !self.loaded.contains_key(path) {
            let i = *self.index.get(path)?;
            self.loaded.insert(path.to_owned(), None);
            let (tx, source, path, ctx) = (self.channel.0.clone(), source.clone(), path.to_owned(), ctx.clone());
            rayon::spawn(move || {
                let load = || source.load_textures(i).ok().and_then(|l| l.into_iter().next());
                let _ = tx.send((path, catch_unwind(AssertUnwindSafe(load)).ok().flatten()));
                ctx.request_repaint();
            });
        }
        self.loaded.get(path)?.as_ref()
    }
}
