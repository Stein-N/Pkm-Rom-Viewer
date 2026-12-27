//! Plays music and sounds by running the sound program of the game.

use super::apu::RATE;
use super::cpu::Machine;
use super::rom::{ANY, BANK, Rom};
use crate::audio::Sound;
use crate::bytes::Bytes;
use anyhow::{Context, Result, ensure};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

/// Clocks between two pictures; the sound program runs once for each.
const FRAME: u32 = 70_224;
const FRAMES: f32 = 59.73;
/// What is played of music that never ends, in seconds
const LONGEST: f32 = 240.0;
const FADE: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Music,
    Effect,
    Cry,
}

/// Something to play
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Track {
    pub kind: Kind,
    pub bank: usize,
    pub id: usize,
    /// Changes of a cry in pitch and length
    pub pitch: u16,
    pub length: u16,
}

/// Where the parts of a sound program are
#[derive(Clone, Copy, Debug)]
struct Engine {
    bank: usize,
    start: u16,
    /// Yellow has this part only once, in another bank
    update: (usize, u16),
}

pub struct Player {
    rom: Vec<u8>,
    second: bool,
    /// One per bank with music in the first generation
    engines: Vec<Engine>,
    /// Second generation: pitch of cries, followed by their length
    cry: u16,
    pub tracks: Vec<Track>,
}

impl Player {
    pub fn new(rom: &Rom) -> Self {
        let mut p = Self { rom: rom.data.clone(), second: rom.second, engines: Vec::new(), cry: 0, tracks: Vec::new() };
        if rom.second { p.find_second(rom) } else { p.find_first(rom) };
        p
    }

    fn find_first(&mut self, rom: &Rom) {
        let mut known = std::collections::HashSet::new();
        for bank in 1..rom.data.len() / BANK {
            let area = bank * BANK..(bank + 1) * BANK;
            if rom.data[area.start..area.start + 3] != [0xFF; 3] {
                continue;
            }
            // ld (sound), a / cp FF / jp z; Yellow loads the number again
            let start = rom.find(area.clone(), &[0xEA, 0x01, 0xC0, 0xFE, 0xFF, 0xCA]);
            let start = start.or_else(|| rom.find(area.clone(), &[0xEA, 0x01, 0xC0, 0xFA, 0x01, 0xC0, 0xFE, 0xFF, 0xCA]));
            // ld c, 0 / ld b, 0 / ld hl, playing sounds / add hl, bc / ld a, (hl) / and a / jr z
            let update = rom.find(area.clone(), &[0x0E, 0, 0x06, 0, 0x21, 0x26, 0xC0, 0x09, 0x7E, 0xA7, 0x28]);
            let address = |at: usize| (at % BANK + BANK) as u16;
            let update = update.map(|u| (bank, address(u))).or(self.engines.first().map(|e| e.update));
            let (Some(start), Some(update)) = (start, update) else { continue };
            self.engines.push(Engine { bank, start: address(start), update });
            // Each channel of a sound has an entry of its own; the first says how many there are.
            let mut id = 1;
            while id < 0xFF {
                let at = area.start + 3 * id;
                let (Some(head), Some(first)) = (rom.byte(at), rom.pointer(at + 1)) else { break };
                let count = (head >> 6) as usize + 1;
                if head & 0x38 != 0 {
                    break;
                }
                // Banks repeat the common sounds.
                let mut key = vec![head];
                for c in 0..count {
                    let part = rom.pointer(at + 3 * c + 1).map_or(0, |p| rom.at(bank, p));
                    key.extend(rom.data[part..].iter().take(24).take_while(|b| **b != 0xFF));
                }
                let kind = if head & 7 < 4 { Kind::Music } else { Kind::Effect };
                // The raw cries are listed with the Pokémon.
                let cry = (0x14..0x86).contains(&id) && kind == Kind::Effect;
                if first >= BANK && !cry && known.insert(key) {
                    self.tracks.push(Track { kind, bank, id, pitch: 0, length: 0x80 });
                }
                id += count;
            }
        }
        self.tracks.sort_by_key(|t| (t.kind != Kind::Music, t.bank, t.id));
    }

    fn find_second(&mut self, rom: &Rom) {
        // The routine that starts music switches banks around the real one.
        let Some(play) = rom.find(0..BANK, &[0xE5, 0xD5, 0xC5, 0xF5, 0xF0, ANY, 0xF5, 0x3E, ANY, 0xE0, ANY, 0xEA, 0, 0x20, 0x7B, 0xA7, 0x28, ANY, 0xCD]) else { return };
        let bank = rom.data[play + 8] as usize;
        let start = rom.data.u16_at(play + 19).unwrap_or(0);
        // The second one of this kind; the first one only clears everything.
        let mut from = 0;
        let mut update = None;
        while let Some(at) = rom.find(from..BANK, &[0xE5, 0xD5, 0xC5, 0xF5, 0xF0, ANY, 0xF5, 0x3E, bank as i16, 0xE0, ANY, 0xEA, 0, 0x20, 0xCD]) {
            update = rom.data.u16_at(at + 15).ok();
            from = at + 1;
        }
        let Some(update) = update else { return };
        self.engines.push(Engine { bank, start, update: (bank, update) });
        // ld hl, cries / add hl, bc (6 x) / ld e, (hl) ... ld (pitch), a
        let cry = rom.find(0..BANK, &[0x21, ANY, ANY, 9, 9, 9, 9, 9, 9, 0x5E, 0x23, 0x56, 0x23, 0x2A, 0xEA]);
        self.cry = cry.and_then(|c| rom.data.u16_at(c + 15).ok()).unwrap_or(0);
        // ld hl, table / add hl, de (3 x): music, then sounds
        let mut from = rom.at(bank, start as usize);
        for kind in [Kind::Music, Kind::Effect] {
            let mut table = None;
            while let Some(at) = rom.find(from..from + 0x200, &[0x21, ANY, ANY, 0x19, 0x19, 0x19]) {
                from = at + 6;
                let Some(p) = rom.pointer(at + 1).map(|p| rom.at(bank, p)) else { continue };
                // The cries, whose channels start at the fifth, are in between.
                let head = |i: usize| -> Option<u8> { rom.byte(rom.at(rom.byte(p + 3 * i)? as usize, rom.pointer(p + 3 * i + 1)?)) };
                // All sounds are in one bank, which ends the table; music is in several.
                let near = |i: usize| kind == Kind::Music || rom.byte(p + 3 * i) == rom.byte(p);
                let fits = |i: usize| near(i) && head(i).is_some_and(|h| (h & 0x38 == 0) && (h & 7 < 4) == (kind == Kind::Music));
                let count = (0..255).take_while(|&i| fits(i)).count();
                if count > if kind == Kind::Effect { 150 } else { 80 } {
                    table = Some(count);
                    break;
                }
            }
            let Some(count) = table else { continue };
            self.tracks.extend((0..count).skip(usize::from(kind == Kind::Music)).map(|id| Track { kind, bank, id, pitch: 0, length: 0 }));
        }
    }

    /// Switches to a bank and notes it where the games look it up to return
    /// from another one.
    fn enter(&self, m: &mut Machine, bank: usize) {
        m.select(bank);
        let places: &[u16] = if self.second { &[0xFF9D, 0xFF9F] } else { &[0xFFB8] };
        places.iter().for_each(|&p| m.write(p, bank as u8));
    }

    /// Where all channels are in their notes. The counters in between never
    /// repeat exactly, as the tempo has fractions.
    fn state(&self, m: &Machine) -> u64 {
        let mut h = DefaultHasher::new();
        if self.second {
            // Pointer, pointer to return to and number of repetitions
            let base = (self.cry & 0xFF00).wrapping_sub(0x100) | 1;
            for c in 0..4 {
                [6, 7, 8, 9, 0x18].iter().for_each(|k| m.read(base.wrapping_add(0x32 * c + k)).hash(&mut h));
            }
        } else {
            (0..8).for_each(|k| m.read(0xC006 + k).hash(&mut h));
            (0..8).for_each(|k| m.read(0xC016 + k).hash(&mut h));
            (0..4).for_each(|k| m.read(0xC0BE + k).hash(&mut h));
        }
        h.finish()
    }

    pub fn play(&self, t: Track) -> Result<Sound> {
        let engine = *self.engines.iter().find(|e| e.bank == t.bank).or(self.engines.first()).context("Die Tonausgabe des Spiels wurde nicht gefunden")?;
        let mut m = Machine::new(self.rom.clone());
        [(0xFF26, 0x80), (0xFF24, 0x77), (0xFF25, 0xFF)].into_iter().for_each(|(r, v)| m.write(r, v));
        self.enter(&mut m, engine.bank);
        if self.second {
            // Clears the memory of the sound program first.
            ensure!(m.call(0x4000, 0, 0), "Der Sound lässt sich nicht abspielen");
            // Cries and sounds have routines of their own behind that for music.
            let (offset, id) = match t.kind {
                Kind::Music => (0, t.id),
                Kind::Cry => (0x49, t.id),
                Kind::Effect => (0xD4, t.id),
            };
            if t.kind == Kind::Cry {
                let words = [t.pitch, t.length].map(u16::to_le_bytes);
                words.iter().flatten().enumerate().for_each(|(i, b)| m.write(self.cry + i as u16, *b));
            }
            ensure!(m.call(engine.start + offset, id as u8, id as u16), "Der Sound lässt sich nicht abspielen");
        } else {
            // Bank of the sounds, and the changes of a cry
            let start = [(0xC0EF, engine.bank as u8), (0xC0F0, engine.bank as u8), (0xC0F1, t.pitch as u8), (0xC0F2, t.length as u8)];
            start.into_iter().for_each(|(r, v)| m.write(r, v));
            ensure!(m.call(engine.start, t.id as u8, 0), "Der Sound lässt sich nicht abspielen");
        }

        let mut seen: HashMap<u64, usize> = HashMap::new();
        let (mut quiet, mut looped, mut last) = (0, None, 0);
        let patience = if t.kind == Kind::Music { 180 } else { 40 };
        let mut end = (LONGEST * FRAMES) as usize;
        let mut frame = 0;
        while frame < end {
            self.enter(&mut m, engine.update.0);
            ensure!(m.call(engine.update.1, 0, 0), "Der Sound lässt sich nicht abspielen");
            let before = m.apu.samples.len();
            m.apu.run(FRAME);
            frame += 1;
            // Finished channels often stay on without any volume.
            let (low, high) = m.apu.samples[before..].iter().fold((f32::MAX, f32::MIN), |r, s| (r.0.min(*s), r.1.max(*s)));
            quiet = if high - low < 0.004 { quiet + 1 } else { 0 };
            if quiet > patience {
                break;
            }
            let state = self.state(&m);
            if looped.is_none() && t.kind == Kind::Music && state != last {
                last = state;
                // Two parts of a melody may begin alike, but not all four channels at once.
                if let Some(first) = seen.insert(state, frame).filter(|f| frame - f > 60) {
                    let length = frame - first;
                    looped = Some(length);
                    // A second round, then the end
                    end = end.min(first + 2 * length + (FADE * FRAMES) as usize);
                }
            }
        }
        let mut samples = std::mem::take(&mut m.apu.samples);
        if frame >= end {
            let fade = (FADE * RATE as f32) as usize;
            let frames = samples.len() / 2;
            let from = frames.saturating_sub(fade);
            for (i, s) in samples.iter_mut().enumerate().skip(2 * from) {
                *s *= 1.0 - (i / 2 - from) as f32 / fade as f32;
            }
        } else {
            let silent = quiet as f32 / FRAMES * RATE as f32;
            samples.truncate((samples.len() - 2 * (silent as usize).min(samples.len() / 2)).max(2));
        }
        ensure!(samples.iter().any(|s| s.abs() > 1e-3), "Dieser Eintrag enthält keinen Ton");
        Ok(Sound { channels: 2, rate: RATE, samples, format: "Game Boy".into() })
    }
}
