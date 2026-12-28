//! Switch games before the Trinity engine, with loose files and GFPAK archives:
//! Let's Go, Pikachu!/Eevee! and Sword/Shield.

pub mod archive;
#[cfg(test)]
mod build;
pub mod events;
pub mod files;
pub mod gfbanm;
pub mod gfbmdl;
pub mod names;
pub mod paint;
pub mod sarc;
pub mod source;
pub mod wave;
pub mod world;
