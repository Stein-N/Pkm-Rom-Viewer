//! Plays the music and sounds of the cartridge: a player for the sound engine
//! that nearly all games of the console share.
//!
//! A song has one list of commands per track. Its instruments are samples or
//! the four sound channels the console inherited from the Game Boy.

use super::rom::Rom;
use crate::audio::Sound;
use crate::bytes::Bytes;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::sync::Arc;

const RATE: u32 = 44100;
/// Pictures per second; the engine works once per picture.
const FRAME_RATE: f64 = 59.7275;
/// Rate at which the engine mixes; instruments without pitch play at it.
const MIX_RATE: f64 = 13379.0;
/// Tempo that is one step per picture
const TEMPO_STEP: u32 = 150;
const FADE_SECONDS: usize = 5;
const LONGEST_SECONDS: usize = 600;
/// Volume the games choose for samples, and that of the other channels
const SAMPLE_GAIN: f32 = 13.0 / 16.0 / 256.0;
const CHANNEL_GAIN: f32 = 0.23 / 15.0;
const LOUDNESS: f32 = 1.2;

/// Lengths of notes and pauses in steps
const LENGTHS: [u8; 49] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 28, 30, 32, 36, 40, 42, 44,
    48, 52, 54, 56, 60, 64, 66, 68, 72, 76, 78, 80, 84, 88, 90, 92, 96,
];
/// Differences in packed samples
const STEPS: [i8; 16] = [0, 1, 4, 9, 16, 25, 36, 49, -64, -49, -36, -25, -16, -9, -4, -1];

/// Place of the list of songs and their number
pub fn songs(rom: &Rom) -> Option<(usize, usize)> {
    let valid = |i: usize, _: usize| {
        let player = rom.word(i + 1);
        player & 0xFFFF == player >> 16 && player >> 16 < 32 && rom.aligned(rom.word(i)).is_some_and(|a| tracks(rom, a).is_some())
    };
    rom.tables(2, 100, valid).into_iter().max_by_key(|t| t.1)
}

/// Number of tracks of the song with its header at `at`
pub fn tracks(rom: &Rom, at: usize) -> Option<usize> {
    let count = rom.data.u8_at(at).ok()? as usize;
    if count == 0 {
        return Some(0);
    }
    let valid = count <= 16 && rom.follow(at + 4).is_ok() && (0..count).all(|k| rom.follow(at + 8 + 4 * k).is_ok_and(|t| rom.data[t] >= 0x80));
    valid.then_some(count)
}

/// Place of the instruments with the cries, one per Pokémon
pub fn cries(rom: &Rom) -> Option<(usize, usize)> {
    let cry = |i: usize, _: usize| rom.word(i) == 0x3C20 && rom.aligned(rom.word(i + 1)).is_some_and(|a| Wave::read(rom, a).is_ok());
    rom.tables(3, 200, cry).into_iter().next()
}

pub fn cry(rom: &Rom, instrument: usize) -> Result<Sound> {
    let w = Wave::read(rom, rom.follow(instrument + 4)?)?;
    let samples = w.samples(rom)?;
    Ok(Sound { channels: 1, rate: (w.pitch / 1024).max(1), samples, format: if w.packed { "DPCM" } else { "PCM 8 Bit" }.into() })
}

/// Header of a sample
#[derive(Clone, Copy, Debug)]
struct Wave {
    at: usize,
    packed: bool,
    looped: Option<usize>,
    /// 1024 times the rate at which it sounds like the middle C
    pitch: u32,
    len: usize,
}

impl Wave {
    fn read(rom: &Rom, at: usize) -> Result<Self> {
        let d = rom.data.sub(at, 16)?;
        let (kind, looped, start, len) = (d.u16_at(0)?, d[3] & 0xC0 != 0, d.u32_at(8)? as usize, d.u32_at(12)? as usize);
        let w = Self { at: at + 16, packed: kind & 1 != 0, looped: (looped && start < len).then_some(start), pitch: d.u32_at(4)?, len };
        if kind > 1 || !(1..1 << 22).contains(&len) || w.pitch > 1 << 27 {
            bail!("Kein Klang bei {at:#x}");
        }
        rom.data.sub(w.at, w.bytes()).context("Klang ist abgeschnitten")?;
        Ok(w)
    }

    fn bytes(&self) -> usize {
        if self.packed { self.len.div_ceil(64) * 33 } else { self.len }
    }

    fn samples(&self, rom: &Rom) -> Result<Vec<f32>> {
        let d = rom.data.sub(self.at, self.bytes())?;
        let mut out: Vec<f32> = Vec::with_capacity(self.len);
        if !self.packed {
            out.extend(d.iter().map(|b| *b as i8 as f32 / 128.0));
            return Ok(out);
        }
        // Blocks of a full sample and 63 differences
        for block in d.chunks_exact(33) {
            let mut v = block[0] as i8;
            out.push(v as f32 / 128.0);
            for i in 1..64 {
                let b = block[1 + i / 2];
                v = v.wrapping_add(STEPS[(if i % 2 == 0 { b >> 4 } else { b & 15 }) as usize]);
                out.push(v as f32 / 128.0);
            }
        }
        out.truncate(self.len);
        Ok(out)
    }
}

/// What makes the sound of an instrument
#[derive(Clone)]
enum Osc {
    Sample { samples: Arc<Vec<f32>>, looped: Option<usize>, pitch: f64, fixed: bool },
    /// Share of each period that is high, and the register for sliding pitch
    Square { duty: f64, sweep: u8 },
    Table([f32; 32]),
    Noise { short: bool },
}

impl Osc {
    /// Number of the Game Boy channel; each plays one note at a time.
    fn channel(&self, kind: u8) -> Option<u8> {
        (!matches!(self, Self::Sample { .. })).then_some(kind & 7)
    }
}

struct Note {
    osc: Osc,
    channel: Option<u8>,
    key: u8,
    pan: i32,
    adsr: [u8; 4],
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Stage {
    Attack,
    Decay,
    Sustain,
    Release,
    Echo,
}

struct Voice {
    note: Note,
    track: usize,
    /// Key in the list of commands, to end it by
    key: u8,
    velocity: u8,
    priority: u8,
    /// Remaining steps; `None` plays until it is ended.
    gate: Option<u32>,
    stage: Stage,
    env: i32,
    /// Pictures until the next step of a Game Boy channel
    wait: u8,
    /// Quiet end of a note: volume and length
    echo: (u8, u8),
    pos: f64,
    step: f64,
    gain: [f32; 2],
    target: [f32; 2],
    noise: u16,
    level: f32,
    /// Pitch change and time of the sliding square channel
    slide: (f64, f64),
}

struct Track {
    pc: usize,
    active: bool,
    wait: u32,
    running: u8,
    key: u8,
    velocity: u8,
    gate: u8,
    calls: Vec<usize>,
    repeated: u8,
    key_shift: i8,
    volume: u8,
    pan: i32,
    bend: i32,
    bend_range: i32,
    tune: i32,
    lfo_speed: u8,
    lfo_delay: u8,
    lfo_wait: u8,
    lfo_phase: u8,
    depth: u8,
    lfo_kind: u8,
    /// Current value of the vibrato
    wobble: i32,
    program: usize,
    priority: u8,
    echo: (u8, u8),
    jumps: HashMap<usize, u32>,
}

impl Track {
    fn new(pc: usize) -> Self {
        Self {
            pc,
            active: true,
            wait: 0,
            running: 0,
            key: 60,
            velocity: 127,
            gate: 0,
            calls: Vec::new(),
            repeated: 0,
            key_shift: 0,
            volume: 0,
            pan: 0,
            bend: 0,
            bend_range: 2,
            tune: 0,
            lfo_speed: 22,
            lfo_delay: 0,
            lfo_wait: 0,
            lfo_phase: 0,
            depth: 0,
            lfo_kind: 0,
            wobble: 0,
            program: 0,
            priority: 0,
            echo: (0, 0),
            jumps: HashMap::new(),
        }
    }

    fn vibrate(&mut self) {
        if self.lfo_speed == 0 || self.depth == 0 {
            self.wobble = 0;
            return;
        }
        if self.lfo_wait > 0 {
            self.lfo_wait -= 1;
            return;
        }
        self.lfo_phase = self.lfo_phase.wrapping_add(self.lfo_speed);
        // Triangle between -64 and 64
        let p = self.lfo_phase;
        let y = if (p.wrapping_sub(64) as i8) < 0 { p as i8 as i32 } else { 128 - p as i32 };
        self.wobble = (self.depth as i32 * y) >> 6;
    }

    /// Volume at the left and the right
    fn volumes(&self) -> [i32; 2] {
        let mut x = self.volume as i32 * 2;
        if self.lfo_kind == 1 {
            x = (x * (self.wobble + 128)) >> 7;
        }
        let y = (2 * self.pan + if self.lfo_kind == 2 { self.wobble } else { 0 }).clamp(-128, 127);
        [((127 - y) * x) >> 8, ((y + 128) * x) >> 8]
    }

    /// Shift of the pitch in 256th of a key
    fn pitch(&self) -> i32 {
        let wobble = if self.lfo_kind == 0 { 16 * self.wobble } else { 0 };
        (self.tune + self.bend * self.bend_range) * 4 + ((self.key_shift as i32) << 8) + wobble
    }
}

struct Player<'a> {
    rom: &'a Rom,
    voices_at: usize,
    tracks: Vec<Track>,
    voices: Vec<Voice>,
    tempo: u32,
    count: u32,
    /// How often the most repeated jump back was taken
    repeats: u32,
    waves: HashMap<usize, Option<(Arc<Vec<f32>>, Wave)>>,
    /// Echo of the room: strength, and what was played in the last pictures
    reverb: f32,
    echo: Vec<[f32; 2]>,
    echo_at: usize,
}

/// Plays the song with its header at `at`. Endless ones play twice and fade.
pub fn song(rom: &Rom, at: usize) -> Result<Sound> {
    let count = tracks(rom, at).filter(|n| *n > 0).context("Lied ohne Spuren")?;
    let starts = (0..count).map(|k| rom.follow(at + 8 + 4 * k)).collect::<Result<Vec<_>>>()?;
    let reverb = rom.data[at + 3];
    let frame = RATE as usize * 100 / 5973;
    let mut p = Player {
        rom,
        voices_at: rom.follow(at + 4)?,
        tracks: starts.into_iter().map(Track::new).collect(),
        voices: Vec::new(),
        tempo: TEMPO_STEP,
        count: 0,
        repeats: 0,
        waves: HashMap::new(),
        reverb: if reverb & 0x80 != 0 { (reverb & 0x7F) as f32 } else { 0.0 },
        echo: vec![[0.0; 2]; 7 * frame],
        echo_at: 0,
    };
    let mut samples = p.play(frame);
    let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    if peak > 0.98 {
        samples.iter_mut().for_each(|s| *s *= 0.98 / peak);
    }
    Ok(Sound { channels: 2, rate: RATE, samples, format: format!("Sequenz, {count} Spuren") })
}

impl Player<'_> {
    fn play(&mut self, frame: usize) -> Vec<f32> {
        let mut out = Vec::new();
        let mut due = 0.0;
        let mut fade: Option<usize> = None;
        let fade_len = FADE_SECONDS * RATE as usize;
        while out.len() / 2 < LONGEST_SECONDS * RATE as usize {
            self.count += self.tempo;
            while self.count >= TEMPO_STEP {
                self.count -= TEMPO_STEP;
                self.tick();
            }
            self.shape();
            due += RATE as f64 / FRAME_RATE;
            let n = due as usize;
            due -= n as f64;
            self.mix(n, frame, &mut out);
            if self.voices.is_empty() && self.tracks.iter().all(|t| !t.active) {
                self.ring_out(frame, &mut out);
                return out;
            }
            if self.repeats >= 2 && fade.is_none() {
                fade = Some(out.len() / 2);
            }
            if fade.is_some_and(|f| out.len() / 2 >= f + fade_len) {
                break;
            }
        }
        let frames = out.len() / 2;
        let from = fade.unwrap_or(frames.saturating_sub(fade_len));
        for (i, s) in out[2 * from..].iter_mut().enumerate() {
            *s *= (1.0 - (i / 2) as f32 / fade_len as f32).max(0.0);
        }
        out
    }

    /// Lets the echo of the room fade away.
    fn ring_out(&mut self, frame: usize, out: &mut Vec<f32>) {
        for _ in 0..90 {
            if self.echo.iter().all(|e| e[0].abs().max(e[1].abs()) < 0.002) {
                break;
            }
            self.mix(frame, frame, out);
        }
    }

    /// One step of the song
    fn tick(&mut self) {
        for i in 0..self.tracks.len() {
            for v in self.voices.iter_mut().filter(|v| v.track == i) {
                if let Some(n) = &mut v.gate {
                    *n = n.saturating_sub(1);
                    if *n == 0 && v.stage != Stage::Echo {
                        v.stage = Stage::Release;
                    }
                }
            }
            if !self.tracks[i].active {
                continue;
            }
            // An endless loop without pauses or a read past the end stops the track.
            let mut budget = 2000;
            while self.tracks[i].active && self.tracks[i].wait == 0 {
                budget -= 1;
                if budget == 0 || self.command(i).is_err() {
                    self.finish(i);
                }
            }
            let t = &mut self.tracks[i];
            t.wait = t.wait.saturating_sub(1);
            t.vibrate();
        }
    }

    fn finish(&mut self, track: usize) {
        self.tracks[track].active = false;
        self.release(track, None);
    }

    fn release(&mut self, track: usize, key: Option<u8>) {
        for v in self.voices.iter_mut().filter(|v| v.track == track && key.is_none_or(|k| k == v.key)) {
            if v.stage != Stage::Echo {
                v.stage = Stage::Release;
            }
        }
    }

    fn command(&mut self, i: usize) -> Result<()> {
        let d = &self.rom.data[..];
        let rom = self.rom;
        let t = &mut self.tracks[i];
        let mut cmd = d.u8_at(t.pc)?;
        if cmd < 0x80 {
            // Another argument for the last command
            cmd = t.running;
        } else {
            t.pc += 1;
            if cmd >= 0xBD {
                t.running = cmd;
            }
        }
        let arg = |t: &mut Track| -> Result<u8> {
            t.pc += 1;
            d.u8_at(t.pc - 1)
        };
        match cmd {
            0x80..=0xB0 => t.wait = LENGTHS[cmd as usize - 0x80] as u32,
            0xB2 => {
                let to = rom.follow(t.pc)?;
                if to <= t.pc {
                    let n = t.jumps.entry(t.pc).or_default();
                    *n += 1;
                    self.repeats = self.repeats.max(*n);
                }
                t.pc = to;
            }
            0xB3 => {
                if t.calls.len() >= 3 {
                    bail!("too many calls");
                }
                t.calls.push(t.pc + 4);
                t.pc = rom.follow(t.pc)?;
            }
            0xB4 => t.pc = t.calls.pop().unwrap_or(t.pc),
            0xB5 => {
                let n = arg(t)?;
                t.repeated += 1;
                if n == 0 || t.repeated < n {
                    if n == 0 {
                        self.repeats = self.repeats.max(t.repeated as u32);
                        t.repeated = t.repeated.min(100);
                    }
                    t.pc = rom.follow(t.pc)?;
                } else {
                    t.repeated = 0;
                    t.pc += 4;
                }
            }
            // Variables shared with the program; jumps depending on them are not taken.
            0xB9 => {
                let op = arg(t)?;
                t.pc += 2;
                if op >= 6 {
                    t.pc += 4;
                }
            }
            0xBA => t.priority = arg(t)?,
            0xBB => self.tempo = arg(t)? as u32 * 2,
            0xBC => t.key_shift = arg(t)? as i8,
            0xBD => t.program = arg(t)? as usize,
            0xBE => t.volume = arg(t)?,
            0xBF => t.pan = arg(t)? as i32 - 64,
            0xC0 => t.bend = arg(t)? as i32 - 64,
            0xC1 => t.bend_range = arg(t)? as i32,
            0xC2 => t.lfo_speed = arg(t)?,
            0xC3 => t.lfo_delay = arg(t)?,
            0xC4 => t.depth = arg(t)?,
            0xC5 => t.lfo_kind = arg(t)?,
            0xC8 => t.tune = arg(t)? as i32 - 64,
            0xCD => match arg(t)? {
                0 => {}
                1 | 13 => t.pc += 4,
                8 => t.echo.0 = arg(t)?,
                9 => t.echo.1 = arg(t)?,
                12 => t.pc += 2,
                _ => t.pc += 1,
            },
            0xCE => {
                if d.u8_at(t.pc)? < 0x80 {
                    t.key = arg(t)?;
                }
                let key = t.key;
                self.release(i, Some(key));
            }
            0xCF.. => {
                t.gate = LENGTHS[cmd as usize - 0xCF];
                // Key, velocity and additional length are optional.
                let mut extra = 0;
                for k in 0..3 {
                    let v = d.u8_at(t.pc)?;
                    if v >= 0x80 {
                        break;
                    }
                    t.pc += 1;
                    match k {
                        0 => t.key = v,
                        1 => t.velocity = v,
                        _ => extra = v,
                    }
                }
                let gate = (cmd != 0xCF).then_some(t.gate as u32 + extra as u32);
                self.start(i, gate);
            }
            // The end of the track, or unknown
            _ => self.finish(i),
        }
        Ok(())
    }

    fn start(&mut self, i: usize, gate: Option<u32>) {
        let (program, key) = (self.tracks[i].program, self.tracks[i].key);
        let Some(note) = self.instrument(program, key) else { return };
        let t = &mut self.tracks[i];
        if t.lfo_delay > 0 {
            (t.lfo_wait, t.lfo_phase, t.wobble) = (t.lfo_delay, 0, 0);
        }
        if note.channel.is_some() {
            // A channel belongs to the more important note, or to the first track.
            let busy = self.voices.iter().find(|v| v.note.channel == note.channel && !matches!(v.stage, Stage::Release | Stage::Echo));
            if busy.is_some_and(|v| v.priority > t.priority || (v.priority == t.priority && v.track < i)) {
                return;
            }
            self.voices.retain(|v| v.note.channel != note.channel);
        } else if self.voices.len() >= 32 {
            let quiet = (0..self.voices.len()).min_by_key(|&k| self.voices[k].env).unwrap_or(0);
            self.voices.swap_remove(quiet);
        }
        self.voices.push(Voice {
            track: i,
            key: t.key,
            velocity: t.velocity,
            priority: t.priority,
            gate,
            stage: Stage::Attack,
            env: 0,
            wait: note.adsr[0],
            echo: t.echo,
            pos: 0.0,
            step: 0.0,
            gain: [0.0; 2],
            target: [0.0; 2],
            noise: 0x7FFF,
            level: 0.0,
            slide: (1.0, 0.0),
            note,
        });
    }

    /// Finds what a key plays with an instrument. Some consist of others: one
    /// for each range of keys, or one for each key.
    fn instrument(&mut self, program: usize, key: u8) -> Option<Note> {
        let d = &self.rom.data[..];
        let mut at = self.voices_at + 12 * program;
        let (mut play, mut pan) = (key, 0);
        match d.u8_at(at).ok()? {
            k if k & 0x80 != 0 => {
                at = self.rom.follow(at + 4).ok()? + 12 * key as usize;
                play = d.u8_at(at + 1).ok()?;
                let side = d.u8_at(at + 3).ok()?;
                if side & 0x80 != 0 {
                    pan = (side as i32 - 0xC0) * 2;
                }
            }
            k if k & 0x40 != 0 => {
                let index = d.u8_at(self.rom.follow(at + 8).ok()? + key as usize).ok()?;
                at = self.rom.follow(at + 4).ok()? + 12 * index as usize;
            }
            _ => {}
        }
        let head = d.sub(at, 12).ok()?;
        let data = head.u32_at(4).ok()?;
        let osc = match head[0] & 0xC7 {
            0 => {
                let place = self.rom.place(data)?;
                let read = || {
                    let w = Wave::read(self.rom, place).ok()?;
                    Some((Arc::new(w.samples(self.rom).ok()?), w))
                };
                let (samples, w) = self.waves.entry(place).or_insert_with(read).clone()?;
                Osc::Sample { samples, looped: w.looped, pitch: w.pitch as f64 / 1024.0, fixed: head[0] & 8 != 0 }
            }
            k @ (1 | 2) => Osc::Square { duty: [0.125, 0.25, 0.5, 0.75][data as usize & 3], sweep: if k == 1 { head[3] } else { 0 } },
            3 => {
                let w = d.sub(self.rom.place(data)?, 16).ok()?;
                Osc::Table(std::array::from_fn(|i| (w[i / 2] >> (4 * (1 - i % 2)) & 15) as f32 / 7.5 - 1.0))
            }
            4 => Osc::Noise { short: data & 1 != 0 },
            _ => return None,
        };
        let channel = osc.channel(head[0]);
        let mut adsr = [head[8], head[9], head[10], head[11]];
        if channel.is_some() {
            adsr = [adsr[0] & 7, adsr[1] & 7, adsr[2] & 15, adsr[3] & 7];
        }
        Some(Note { osc, channel, key: play, pan, adsr })
    }

    /// Moves envelopes, volumes and pitches on by one picture.
    fn shape(&mut self) {
        for v in &mut self.voices {
            let t = &self.tracks[v.track];
            let [left, right] = t.volumes();
            let velocity = v.velocity as i32;
            let l = (((127 - v.note.pan) * velocity * left) >> 14).clamp(0, 255);
            let r = (((128 + v.note.pan) * velocity * right) >> 14).clamp(0, 255);
            let key = (v.note.key as f64 + t.pitch() as f64 / 256.0).clamp(0.0, 178.0);
            let hertz = 440.0 * 2f64.powf((key - 69.0) / 12.0);
            if v.note.channel.is_some() {
                // These know only three positions.
                let (pan, goal) = match (l, r) {
                    _ if r >= l && r / 2 >= l => ([0.0, 1.0], ((l + r) >> 4).min(15)),
                    _ if l > r && l / 2 >= r => ([1.0, 0.0], ((l + r) >> 4).min(15)),
                    _ => ([1.0, 1.0], ((l + r) >> 4).min(15)),
                };
                if !channel_envelope(v, goal) {
                    v.stage = Stage::Echo;
                    v.echo.1 = 0;
                    v.env = 0;
                }
                let volume = match v.note.osc {
                    // The channel with its own waveform has four volumes.
                    Osc::Table(_) => [0.0, 3.75, 7.5, 11.25, 15.0][[0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4][v.env.clamp(0, 15) as usize]],
                    _ => v.env as f32,
                };
                v.target = pan.map(|p| p * volume * CHANNEL_GAIN);
            } else {
                sample_envelope(v);
                v.target = [l, r].map(|x| ((x * v.env) >> 8) as f32 * SAMPLE_GAIN);
            }
            v.step = match &v.note.osc {
                Osc::Sample { pitch, fixed, .. } => (if *fixed { MIX_RATE } else { pitch * 2f64.powf((key - 60.0) / 12.0) }) / RATE as f64,
                Osc::Square { sweep, .. } => {
                    let shape = (*sweep >> 4 & 7, *sweep & 8 != 0, *sweep & 7);
                    if let (time @ 1.., down, shift @ 1..) = shape {
                        v.slide.1 += 128.0 / FRAME_RATE;
                        while v.slide.1 >= time as f64 {
                            v.slide.1 -= time as f64;
                            // The slide changes the length of a period.
                            let period = 131072.0 / (hertz * v.slide.0);
                            let next = if down { period + (2048.0 - period) / 2f64.powi(shift as i32) } else { period - (2048.0 - period) / 2f64.powi(shift as i32) };
                            if next <= 1.0 {
                                v.stage = Stage::Echo;
                                v.echo.1 = 0;
                                break;
                            }
                            v.slide.0 *= period / next.min(2048.0);
                        }
                    }
                    hertz * v.slide.0 / RATE as f64
                }
                Osc::Table(_) => hertz / 2.0 / RATE as f64,
                Osc::Noise { .. } => noise_rate(key as i32) / RATE as f64,
            };
        }
        self.voices.retain(|v| !(v.stage == Stage::Echo && v.echo.1 == 0));
    }

    fn mix(&mut self, n: usize, frame: usize, out: &mut Vec<f32>) {
        let base = out.len();
        out.resize(base + 2 * n, 0.0);
        let mut samples = vec![[0.0f32; 2]; n];
        for v in &mut self.voices {
            let sampled = v.note.channel.is_none();
            for (i, sum) in samples.iter_mut().enumerate() {
                let Some(s) = v.next() else {
                    (v.stage, v.echo.1) = (Stage::Echo, 0);
                    break;
                };
                for c in 0..2 {
                    // Steps of the volume would click.
                    v.gain[c] += (v.target[c] - v.gain[c]) * 0.04;
                    if sampled {
                        sum[c] += s * v.gain[c];
                    } else {
                        out[base + 2 * i + c] += s * v.gain[c];
                    }
                }
            }
        }
        self.voices.retain(|v| !(v.stage == Stage::Echo && v.echo.1 == 0));
        let len = self.echo.len();
        for (i, s) in samples.iter_mut().enumerate() {
            if self.reverb > 0.0 {
                // Both sides of the last and the next to last round, for both sides
                let (a, b) = (self.echo[self.echo_at], self.echo[(self.echo_at + frame) % len]);
                let r = (a[0] + a[1] + b[0] + b[1]) * self.reverb / 512.0;
                s[0] += r;
                s[1] += r;
            }
            self.echo[self.echo_at] = *s;
            self.echo_at = (self.echo_at + 1) % len;
            for c in 0..2 {
                out[base + 2 * i + c] = (out[base + 2 * i + c] + s[c]) * LOUDNESS;
            }
        }
    }
}

impl Voice {
    /// The next sample; `None` after the end
    fn next(&mut self) -> Option<f32> {
        let s = match &self.note.osc {
            Osc::Sample { samples, looped, .. } => {
                let len = samples.len();
                if self.pos >= len as f64 {
                    let l = (*looped)?;
                    self.pos = l as f64 + (self.pos - l as f64) % (len - l) as f64;
                }
                let k = self.pos as usize;
                let next = if k + 1 < len { k + 1 } else { looped.unwrap_or(k) };
                let f = self.pos.fract() as f32;
                samples[k] * (1.0 - f) + samples[next] * f
            }
            Osc::Square { duty, .. } => {
                // Rounds the edges, which would alias otherwise.
                let (p, s) = (self.pos.fract(), self.step.min(0.5));
                let smooth = |t: f64| match () {
                    _ if t < s => { let x = t / s; 2.0 * x - x * x - 1.0 }
                    _ if t > 1.0 - s => { let x = (t - 1.0) / s; x * x + 2.0 * x + 1.0 }
                    _ => 0.0,
                };
                let flat = if p < *duty { 1.0 } else { -1.0 };
                (flat + smooth(p) - smooth((p + 1.0 - duty).fract())) as f32
            }
            Osc::Table(w) => w[(self.pos.fract() * 32.0) as usize & 31],
            Osc::Noise { short } => {
                // The mean of all values within one sample
                let whole = (self.pos as usize).min(256);
                let mut sum = 0.0;
                for _ in 0..whole {
                    let bit = (self.noise ^ self.noise >> 1) & 1;
                    self.noise = self.noise >> 1 | bit << 14;
                    if *short {
                        self.noise = self.noise & !0x40 | bit << 6;
                    }
                    sum += if self.noise & 1 == 0 { 1.0 } else { -1.0 };
                }
                if whole > 0 {
                    self.level = sum / whole as f32;
                    self.pos = self.pos.fract();
                }
                self.level
            }
        };
        self.pos += self.step;
        Some(s)
    }
}

fn sample_envelope(v: &mut Voice) {
    let [attack, decay, sustain, release] = v.note.adsr.map(i32::from);
    match v.stage {
        Stage::Attack => {
            v.env += attack;
            if v.env >= 255 {
                v.env = 255;
                v.stage = Stage::Decay;
            } else if attack == 0 {
                (v.stage, v.echo.1) = (Stage::Echo, 0);
            }
        }
        Stage::Decay => {
            v.env = (v.env * decay) >> 8;
            if v.env <= sustain {
                v.env = sustain;
                v.stage = if sustain == 0 { Stage::Release } else { Stage::Sustain };
            }
        }
        Stage::Sustain => {}
        Stage::Release => {
            v.env = (v.env * release) >> 8;
            if v.env <= v.echo.0 as i32 {
                v.env = v.echo.0 as i32;
                if v.env == 0 {
                    v.echo.1 = 0;
                }
                v.stage = Stage::Echo;
            }
        }
        Stage::Echo => v.echo.1 = v.echo.1.saturating_sub(1),
    }
}

/// Moves the volume of a Game Boy channel towards `goal` one step at a time.
/// False when the note is over.
fn channel_envelope(v: &mut Voice, goal: i32) -> bool {
    let [attack, decay, sustain, release] = v.note.adsr;
    let floor = (goal * sustain as i32 + 15) >> 4;
    let mut due = |time: u8| {
        if v.wait > 1 {
            v.wait -= 1;
            return false;
        }
        v.wait = time;
        true
    };
    match v.stage {
        Stage::Attack => {
            if attack == 0 {
                v.env = goal;
            } else if due(attack) {
                v.env += 1;
            }
            if v.env >= goal {
                v.env = goal;
                v.stage = Stage::Decay;
                v.wait = decay;
            }
        }
        Stage::Decay => {
            if decay == 0 {
                v.env = floor;
            } else if due(decay) {
                v.env -= 1;
            }
            if v.env <= floor {
                v.env = floor;
                v.stage = Stage::Sustain;
            }
        }
        Stage::Sustain => v.env = floor,
        Stage::Release => {
            if release == 0 {
                v.env = 0;
            } else if due(release) {
                v.env -= 1;
            }
            let echo = (goal * v.echo.0 as i32 + 255) >> 8;
            if v.env <= echo {
                v.env = echo;
                v.stage = Stage::Echo;
                return echo > 0 && v.echo.1 > 0;
            }
        }
        Stage::Echo => v.echo.1 = v.echo.1.saturating_sub(1),
    }
    true
}

/// Changes per second of the noise channel for a key
fn noise_rate(key: i32) -> f64 {
    // The keys from 21 on go through all useful pairs of divisor and shift.
    let i = (key - 21).clamp(0, 59);
    let (divisor, shift) = if i < 56 { (7 - i % 4, 13 - i / 4) } else { (59 - i, 0) };
    let base = if divisor == 0 { 1048576.0 } else { 524288.0 / divisor as f64 };
    base / 2f64.powi(shift + 1)
}

#[cfg(test)]
mod tests {
    use super::super::rom::tests::cartridge;
    use super::*;

    const P: u32 = 0x0800_0000;

    /// One track with the given commands and a square wave as its instrument
    fn jukebox(commands: &[u8]) -> Rom {
        let mut r = cartridge(&[1 | 0x80 << 24, P + 0x180, P + 0x200]);
        // Square wave at full volume without a slide
        r.data[0x180..0x18C].copy_from_slice(&[1, 60, 0, 8, 2, 0, 0, 0, 0, 0, 15, 0]);
        r.data[0x200..][..commands.len()].copy_from_slice(commands);
        r
    }

    fn crossings(s: &Sound) -> usize {
        let left: Vec<f32> = s.samples.iter().step_by(2).copied().collect();
        left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    #[test]
    fn notes_have_the_right_pitch_and_length() {
        // Volume, tempo 150 and the note A4 for a whole of 96 steps
        let r = jukebox(&[0xBB, 75, 0xBD, 0, 0xBE, 127, 0xFF, 69, 127, 0xB0, 0xB1]);
        let s = song(&r, 0x100).unwrap();
        let seconds = 96.0 / FRAME_RATE as f32;
        assert!((s.duration() - seconds).abs() < 0.06, "{}", s.duration());
        let hertz = crossings(&s) as f32 / seconds;
        assert!((hertz - 440.0).abs() < 5.0, "{hertz}");
        assert!(s.samples.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn endless_songs_play_twice_and_fade() {
        let mut commands = vec![0xBE, 127, 0xFF, 69, 127, 0xB0, 0xB2];
        commands.extend((P + 0x202).to_le_bytes());
        let s = song(&jukebox(&commands), 0x100).unwrap();
        let seconds = 2.0 * 96.0 / FRAME_RATE as f32 + FADE_SECONDS as f32;
        assert!((s.duration() - seconds).abs() < 0.1, "{}", s.duration());
        assert!(s.samples[s.samples.len() - 2].abs() < 0.01);
    }

    #[test]
    fn damaged_songs_end() {
        // A loop without a pause, and nothing
        let mut commands = vec![0xB2];
        commands.extend((P + 0x200).to_le_bytes());
        assert!(song(&jukebox(&commands), 0x100).unwrap().duration() < 6.0);
        assert!(song(&jukebox(&[]), 0x104).is_err());
        assert!(song(&jukebox(&[0xB3, 0, 0, 0, 0]), 0x100).unwrap().duration() < 1.0);
    }

    #[test]
    fn packed_samples_are_differences() {
        let mut r = cartridge(&[1, 8000 << 10, 0, 64]);
        r.data[0x110..0x113].copy_from_slice(&[10, 0x01, 0x2F]);
        let w = Wave::read(&r, 0x100).unwrap();
        let s = w.samples(&r).unwrap();
        assert_eq!(s.len(), 64);
        assert_eq!([s[0], s[1], s[2], s[3]].map(|v| v * 128.0), [10.0, 11.0, 15.0, 14.0]);
        assert!(Wave::read(&r, 0x3F8).is_err());
    }

    #[test]
    fn noise_covers_all_rates() {
        assert_eq!(noise_rate(80), 524288.0);
        assert!((21..80).all(|k| noise_rate(k) < noise_rate(k + 1)));
        assert_eq!(noise_rate(0), noise_rate(21));
    }
}
