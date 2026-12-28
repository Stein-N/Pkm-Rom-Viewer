//! Nintendo DS sound archives (SDAT): sample decoding and a sequence player.

use crate::audio::Sound;
use crate::bytes::Bytes;
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::sync::Arc;

pub struct Sdat {
    data: Vec<u8>,
    files: Vec<(usize, usize)>,
    pub sequences: Vec<Item>,
    pub wave_archives: Vec<Item>,
    pub streams: Vec<Item>,
    banks: Vec<Option<Bank>>,
}

pub struct Item {
    pub name: String,
    /// Number the program uses; the lists leave out missing entries.
    pub number: usize,
    file: usize,
    /// Bank index and volume, for sequences.
    bank: usize,
    volume: u8,
}

struct Bank {
    file: usize,
    archives: [usize; 4],
}

const SEQ: usize = 0;
const BANK: usize = 2;
const WAVEARC: usize = 3;
const STRM: usize = 7;

impl Sdat {
    pub fn parse(d: &[u8]) -> Result<Self> {
        if !d.magic(b"SDAT") {
            bail!("not an SDAT archive");
        }
        let (symb, info, fat) = (d.u32_at(0x10)? as usize, d.u32_at(0x18)? as usize, d.u32_at(0x20)? as usize);
        // Both tables hold one record list per kind; 0 marks missing entries.
        let list = |base: usize, kind: usize| -> Result<Vec<Option<usize>>> {
            let at = base + d.u32_at(base + 8 + 4 * kind)? as usize;
            (0..d.u32_at(at)? as usize)
                .map(|i| Ok(Some(d.u32_at(at + 4 + 4 * i)? as usize).filter(|&o| o != 0).map(|o| base + o)))
                .collect()
        };
        let names = |kind: usize| -> Vec<Option<String>> {
            if symb == 0 {
                return Vec::new();
            }
            let list = list(symb, kind).unwrap_or_default();
            list.into_iter().map(|p| d.fixed_str(p?, 64.min(d.len() - p?)).ok()).collect()
        };
        let items = |kind: usize, prefix: &str| -> Result<Vec<Item>> {
            let names = names(kind);
            let mut out = Vec::new();
            for (i, p) in list(info, kind)?.into_iter().enumerate() {
                let Some(p) = p else { continue };
                let name = names.get(i).cloned().flatten().filter(|n| !n.is_empty());
                let (bank, volume) = if kind == SEQ { (d.u16_at(p + 4)? as usize, d.u8_at(p + 6)?) } else { (0, 127) };
                out.push(Item {
                    number: i,
                    name: name.unwrap_or_else(|| format!("{prefix}_{i:04}")),
                    file: d.u16_at(p)? as usize,
                    bank,
                    volume,
                });
            }
            Ok(out)
        };
        let files = (0..d.u32_at(fat + 8)? as usize)
            .map(|i| Ok((d.u32_at(fat + 12 + 16 * i)? as usize, d.u32_at(fat + 16 + 16 * i)? as usize)))
            .collect::<Result<_>>()?;
        let mut banks = Vec::new();
        for p in list(info, BANK)? {
            banks.push(match p {
                Some(p) => {
                    let mut archives = [0; 4];
                    for (k, a) in archives.iter_mut().enumerate() {
                        *a = d.u16_at(p + 4 + 2 * k)? as usize;
                    }
                    Some(Bank { file: d.u16_at(p)? as usize, archives })
                }
                None => None,
            });
        }
        // Banks refer to archives by raw index, so keep gaps in this list.
        let arc_names = names(WAVEARC);
        let mut wave_archives = Vec::new();
        for (i, p) in list(info, WAVEARC)?.into_iter().enumerate() {
            let name = arc_names.get(i).cloned().flatten().unwrap_or_else(|| format!("WAVE_{i:04}"));
            let file = p.map_or(Ok(u16::MAX), |p| d.u16_at(p))? as usize;
            wave_archives.push(Item { number: i, name, file, bank: 0, volume: 127 });
        }
        let (sequences, streams) = (items(SEQ, "SEQ")?, items(STRM, "STRM")?);
        Ok(Self { data: d.to_vec(), files, sequences, wave_archives, streams, banks })
    }

    fn file(&self, i: usize) -> Result<&[u8]> {
        let (o, n) = *self.files.get(i).context("sound file id")?;
        self.data.sub(o, n)
    }

    pub fn wave_count(&self, archive: usize) -> usize {
        let count = || self.file(self.wave_archives.get(archive)?.file).ok()?.u32_at(0x38).ok();
        count().unwrap_or(0) as usize
    }

    pub fn wave(&self, archive: usize, index: usize) -> Result<Sound> {
        let w = wave(self.file(self.wave_archives.get(archive).context("wave archive")?.file)?, index)?;
        Ok(Sound { channels: 1, rate: w.rate, samples: w.samples, format: w.format.into() })
    }

    pub fn stream(&self, index: usize) -> Result<Sound> {
        strm(self.file(self.streams.get(index).context("stream index")?.file)?)
    }

    /// Renders a sequence to PCM; endless songs play twice and fade out.
    pub fn sequence(&self, index: usize) -> Result<Sound> {
        let item = self.sequences.get(index).context("sequence index")?;
        let bank = self.banks.get(item.bank).and_then(|b| b.as_ref()).context("sequence without bank")?;
        let archives: Vec<Option<&[u8]>> =
            bank.archives.iter().map(|&a| self.file(self.wave_archives.get(a)?.file).ok()).collect();
        let mut synth = Synth::new(self.file(item.file)?, self.file(bank.file)?, archives, item.volume)?;
        let mut samples = synth.render();
        let peak = samples.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        if peak > 0.0 {
            // Quiet effects keep some of their character; songs fill the range.
            let gain = (0.9 / peak).min(6.0);
            samples.iter_mut().for_each(|s| *s *= gain);
        }
        Ok(Sound { channels: 2, rate: RATE, samples, format: "SSEQ".into() })
    }
}

// ---------------------------------------------------------------- samples

struct Wave {
    rate: u32,
    samples: Vec<f32>,
    loop_start: Option<usize>,
    format: &'static str,
}

fn wave(swar: &[u8], index: usize) -> Result<Wave> {
    if !swar.magic(b"SWAR") || index >= swar.u32_at(0x38)? as usize {
        bail!("no such wave");
    }
    let p = swar.u32_at(0x3C + 4 * index)? as usize;
    let (kind, looped) = (swar.u8_at(p)?, swar.u8_at(p + 1)? != 0);
    let rate = swar.u16_at(p + 2)? as u32;
    let (start, rest) = (swar.u16_at(p + 6)? as usize, swar.u32_at(p + 8)? as usize);
    let data = p + 12;
    let bytes = (start + rest) * 4;
    let raw = swar.sub(data, bytes.min(swar.len().saturating_sub(data)))?;
    let (samples, per_word, format): (Vec<f32>, usize, _) = match kind {
        0 => (raw.iter().map(|&b| b as i8 as f32 / 128.0).collect(), 4, "PCM8"),
        1 => (raw.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect(), 2, "PCM16"),
        2 => (ima(raw), 8, "IMA-ADPCM"),
        k => bail!("wave type {k}"),
    };
    // ADPCM loop positions count the 4-byte header.
    let start = if kind == 2 { start.saturating_sub(1) } else { start } * per_word;
    Ok(Wave { rate, loop_start: (looped && start < samples.len()).then_some(start), samples, format })
}

const IMA_INDEX: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];
const IMA_STEP: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107,
    118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963,
    1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894,
    6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];

/// IMA ADPCM with a 4-byte header (initial sample and step index).
fn ima(d: &[u8]) -> Vec<f32> {
    let (Ok(first), Ok(index)) = (d.i16_at(0), d.u16_at(2)) else { return Vec::new() };
    let (mut v, mut index) = (first as i32, (index & 0x7F).min(88) as i32);
    let mut out = Vec::with_capacity(d.len() * 2);
    for &b in &d[4..] {
        for n in [b & 15, b >> 4] {
            let step = IMA_STEP[index as usize];
            let mut diff = step >> 3;
            for (bit, shift) in [(4, 0), (2, 1), (1, 2)] {
                if n & bit != 0 {
                    diff += step >> shift;
                }
            }
            v = (v + if n & 8 != 0 { -diff } else { diff }).clamp(-32767, 32767);
            index = (index + IMA_INDEX[(n & 7) as usize]).clamp(0, 88);
            out.push(v as f32 / 32768.0);
        }
    }
    out
}

fn strm(d: &[u8]) -> Result<Sound> {
    if !d.magic(b"STRM") {
        bail!("not a STRM");
    }
    let h = 0x18;
    let (kind, channels) = (d.u8_at(h)?, d.u8_at(h + 2)? as usize);
    let rate = d.u16_at(h + 4)? as u32;
    let data = d.u32_at(h + 0x10)? as usize;
    let blocks = d.u32_at(h + 0x14)? as usize;
    let (len, last) = (d.u32_at(h + 0x18)? as usize, d.u32_at(h + 0x20)? as usize);
    if channels == 0 || channels > 2 {
        bail!("STRM with {channels} channels");
    }
    let mut pcm = vec![Vec::new(); channels];
    let mut p = data;
    for b in 0..blocks {
        let n = if b + 1 == blocks { last } else { len };
        for ch in &mut pcm {
            let raw = d.sub(p, n)?;
            match kind {
                0 => ch.extend(raw.iter().map(|&b| b as i8 as f32 / 128.0)),
                1 => ch.extend(raw.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)),
                _ => ch.extend(ima(raw)),
            }
            p += if b + 1 == blocks { n.next_multiple_of(32) } else { n };
        }
    }
    let n = pcm.iter().map(Vec::len).min().unwrap_or(0);
    let samples = (0..n).flat_map(|i| pcm.iter().map(move |c| c[i])).collect();
    Ok(Sound { channels: channels as u16, rate, samples, format: "STRM".into() })
}

// ---------------------------------------------------------------- sequencer

const RATE: u32 = 32728;
/// The DS sound driver updates its channels about 192 times per second.
const TICK_RATE: f32 = 191.96;
const SILENCE: i32 = -92544;
const MAX_SECONDS: usize = 240;

#[derive(Clone)]
enum Osc {
    Wave(Arc<Wave>),
    /// Duty cycle in eighths.
    Pulse(f32),
    Noise,
}

#[derive(Clone)]
struct Note {
    osc: Osc,
    base: u8,
    adsr: [u8; 4],
    pan: u8,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Attack,
    Decay,
    Sustain,
    Release,
}

struct Voice {
    note: Note,
    track: usize,
    key: u8,
    velocity: i32,
    /// Remaining sequence ticks; `None` while tied.
    length: Option<u32>,
    stage: Stage,
    env: i32,
    pos: f64,
    step: f64,
    gain: [f32; 2],
    target: [f32; 2],
    lfo: u32,
    age: u32,
    /// Pitch glide in 1/64 semitones and its duration in driver ticks.
    glide: (f32, u32),
    noise: u32,
}

#[derive(Clone)]
struct Track {
    pc: usize,
    active: bool,
    wait: u32,
    calls: Vec<usize>,
    loops: Vec<(usize, u8)>,
    program: usize,
    volume: u8,
    expression: u8,
    pan: u8,
    transpose: i8,
    bend: i8,
    bend_range: u8,
    mono: bool,
    tie: bool,
    adsr: [Option<u8>; 4],
    /// depth, speed, type, range
    modulation: [u8; 4],
    mod_delay: u16,
    porta: bool,
    porta_key: u8,
    porta_time: u8,
    sweep: i16,
    condition: bool,
    jumps: HashMap<usize, u32>,
}

impl Track {
    fn new(pc: usize) -> Self {
        Self {
            pc, active: true, wait: 0, calls: Vec::new(), loops: Vec::new(), program: 0, volume: 127,
            expression: 127, pan: 64, transpose: 0, bend: 0, bend_range: 2, mono: true, tie: false,
            adsr: [None; 4], modulation: [0, 16, 0, 1], mod_delay: 0, porta: false, porta_key: 60, porta_time: 0,
            sweep: 0, condition: true, jumps: HashMap::new(),
        }
    }
}

struct Synth<'a> {
    seq: &'a [u8],
    bank: &'a [u8],
    archives: Vec<Option<&'a [u8]>>,
    waves: HashMap<(u16, u16), Option<Arc<Wave>>>,
    tracks: Vec<Option<Track>>,
    voices: Vec<Voice>,
    vars: [i16; 32],
    tempo: u16,
    tempo_count: u32,
    master: u8,
    volume: u8,
    rng: u32,
    /// Times the first track has jumped back.
    repeats: u32,
}

/// Level of a 0..=127 volume value in 1/10 dB.
fn level(v: u8) -> i32 {
    if v == 0 { -723 } else { ((v.min(127) as f32 / 127.0).log10() * 400.0).round().max(-723.0) as i32 }
}

fn attack_rate(v: u8) -> i32 {
    const FAST: [i32; 19] = [0, 1, 5, 14, 26, 38, 51, 63, 73, 84, 92, 100, 109, 116, 123, 127, 132, 137, 143];
    if v >= 0x6D { FAST[(0x7F - v.min(0x7F)) as usize] } else { 255 - v as i32 }
}

fn fall_rate(v: u8) -> i32 {
    match v {
        0x7F.. => 0xFFFF,
        0x7E => 0x3C00,
        0..0x32 => v as i32 * 2 + 1,
        _ => 0x1E00 / (0x7E - v as i32),
    }
}

impl<'a> Synth<'a> {
    fn new(seq: &'a [u8], bank: &'a [u8], archives: Vec<Option<&'a [u8]>>, volume: u8) -> Result<Self> {
        if !seq.magic(b"SSEQ") || !bank.magic(b"SBNK") {
            bail!("sequence or bank damaged");
        }
        let start = seq.u32_at(0x18)? as usize;
        let mut tracks = vec![None; 16];
        tracks[0] = Some(Track::new(0));
        Ok(Self {
            seq: seq.get(start..).context("sequence data")?,
            bank, archives, waves: HashMap::new(), tracks, voices: Vec::new(), vars: [-1; 32], tempo: 120,
            tempo_count: 240, master: 127, volume, rng: 0x1234_5678, repeats: 0,
        })
    }

    fn render(&mut self) -> Vec<f32> {
        let mut out: Vec<f32> = Vec::new();
        let mut due = 0.0f32;
        let limit = MAX_SECONDS * RATE as usize;
        let mut fade: Option<usize> = None;
        let fade_len = 4 * RATE as usize;
        while out.len() / 2 < limit {
            self.driver_tick();
            due += RATE as f32 / TICK_RATE;
            let n = due as usize;
            due -= n as f32;
            self.mix(n, &mut out);
            if self.voices.is_empty() && self.tracks.iter().flatten().all(|t| !t.active) {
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
        for i in from..frames {
            let g = 1.0 - (i - from) as f32 / fade_len as f32;
            out[2 * i] *= g.max(0.0);
            out[2 * i + 1] *= g.max(0.0);
        }
        out
    }

    fn driver_tick(&mut self) {
        self.tempo_count += self.tempo as u32;
        while self.tempo_count >= 240 {
            self.tempo_count -= 240;
            for v in &mut self.voices {
                if let Some(n) = &mut v.length {
                    *n = n.saturating_sub(1);
                    if *n == 0 {
                        v.stage = Stage::Release;
                    }
                }
            }
            for t in 0..16 {
                self.run_track(t);
            }
        }
        self.update_voices();
    }

    fn update_voices(&mut self) {
        let song = level(self.volume) + level(self.master);
        for v in &mut self.voices {
            let Some(t) = &self.tracks[v.track] else { continue };
            let [a, d, s, r] = v.note.adsr;
            match v.stage {
                Stage::Attack => {
                    v.env = v.env * attack_rate(a) / 255;
                    if v.env == 0 {
                        v.stage = Stage::Decay;
                    }
                }
                Stage::Decay => {
                    v.env -= fall_rate(d);
                    let floor = level(s) * 128;
                    if v.env <= floor {
                        v.env = floor;
                        v.stage = Stage::Sustain;
                    }
                }
                Stage::Sustain => {}
                Stage::Release => v.env -= fall_rate(r),
            }
            let [depth, speed, kind, range] = t.modulation;
            let mut wobble = 0.0;
            v.age += 1;
            if depth > 0 && v.age > t.mod_delay as u32 {
                v.lfo = (v.lfo + speed as u32 * 64) % 0x8000;
                let sine = (v.lfo as f32 / 32768.0 * std::f32::consts::TAU).sin();
                wobble = sine * 127.0 * depth as f32 * range as f32;
            }
            let mut pitch = (v.key as f32 - v.note.base as f32) * 64.0 + t.bend as f32 * t.bend_range as f32 / 2.0;
            if v.glide.1 > 0 && v.age < v.glide.1 {
                pitch += v.glide.0 * (1.0 - v.age as f32 / v.glide.1 as f32);
            }
            let (mut db, mut pan) = (0.0, t.pan as f32 - 64.0 + v.note.pan as f32 - 64.0);
            match kind {
                0 => pitch += wobble * 60.0 / 16384.0,
                1 => db += wobble * 60.0 / 16384.0,
                _ => pan += wobble / 128.0,
            }
            let ratio = 2f64.powf(pitch as f64 / 768.0);
            v.step = ratio / RATE as f64
                * match &v.note.osc {
                    Osc::Wave(w) => w.rate as f64,
                    // Key 69 plays A4; one step is one full period.
                    Osc::Pulse(_) => 440.0 * 2f64.powf((v.note.base as f64 - 69.0) / 12.0),
                    Osc::Noise => 440.0 * 8.0 * 2f64.powf((v.note.base as f64 - 69.0) / 12.0),
                };
            db += (song + v.velocity + level(t.volume) + level(t.expression) + v.env / 128) as f32;
            let amp = 10f32.powf(db.max(-723.0) / 200.0) * 0.35;
            let p = (pan + 64.0).clamp(0.0, 127.0) / 127.0;
            v.target = [amp * (1.0 - p).sqrt(), amp * p.sqrt()];
        }
        self.voices.retain(|v| v.env > SILENCE || v.stage == Stage::Attack);
    }

    fn mix(&mut self, n: usize, out: &mut Vec<f32>) {
        let base = out.len();
        out.resize(base + 2 * n, 0.0);
        for v in &mut self.voices {
            // Ramp gains over the tick to avoid clicks.
            let delta = [0, 1].map(|c| (v.target[c] - v.gain[c]) / n.max(1) as f32);
            let mut ended = false;
            for i in 0..n {
                let s = match &v.note.osc {
                    Osc::Wave(w) => {
                        let len = w.samples.len();
                        if v.pos >= len as f64 {
                            match w.loop_start {
                                Some(l) => v.pos = l as f64 + (v.pos - l as f64) % (len - l) as f64,
                                None => {
                                    ended = true;
                                    break;
                                }
                            }
                        }
                        let k = v.pos as usize;
                        let next = if k + 1 < len { k + 1 } else { w.loop_start.unwrap_or(k) };
                        let f = v.pos.fract() as f32;
                        w.samples[k] * (1.0 - f) + w.samples[next] * f
                    }
                    Osc::Pulse(duty) => if v.pos.fract() < *duty as f64 { 0.7 } else { -0.7 },
                    Osc::Noise => {
                        if v.pos >= 1.0 {
                            v.pos = v.pos.fract();
                            let bit = v.noise & 1;
                            v.noise >>= 1;
                            if bit != 0 {
                                v.noise ^= 0x6000;
                            }
                        }
                        if v.noise & 1 != 0 { -0.6 } else { 0.6 }
                    }
                };
                v.pos += v.step;
                for c in 0..2 {
                    v.gain[c] += delta[c];
                    out[base + 2 * i + c] += s * v.gain[c];
                }
            }
            if ended {
                v.stage = Stage::Release;
                v.env = SILENCE - 1;
            }
        }
    }

    fn random(&mut self) -> u32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.rng >> 16
    }

    fn run_track(&mut self, i: usize) {
        let Some(mut t) = self.tracks[i].take() else { return };
        if t.active {
            t.wait = t.wait.saturating_sub(1);
            let mut budget = 2000;
            while t.active && t.wait == 0 {
                budget -= 1;
                // A read past the end or an endless empty loop stops the track.
                if budget == 0 || self.step(i, &mut t).is_err() {
                    t.active = false;
                }
            }
        }
        // `step` may have replaced this slot only for other tracks.
        self.tracks[i] = Some(t);
    }

    fn varlen(&self, pc: &mut usize) -> Result<u32> {
        let mut v = 0u32;
        loop {
            let b = self.seq.u8_at(*pc)?;
            *pc += 1;
            v = v << 7 | (b & 0x7F) as u32;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
    }

    fn step(&mut self, index: usize, t: &mut Track) -> Result<()> {
        let mut cmd = self.seq.u8_at(t.pc)?;
        t.pc += 1;
        let mut skip = false;
        if cmd == 0xA2 {
            skip = !t.condition;
            cmd = self.seq.u8_at(t.pc)?;
            t.pc += 1;
        }
        // Prefixes replace the last operand by a random or variable value.
        let mut source = None;
        if cmd == 0xA0 || cmd == 0xA1 {
            source = Some(cmd);
            cmd = self.seq.u8_at(t.pc)?;
            t.pc += 1;
        }
        let velocity = if cmd < 0x80 {
            t.pc += 1;
            self.seq.u8_at(t.pc - 1)?
        } else {
            0
        };
        let var = if (0xB0..=0xBD).contains(&cmd) {
            t.pc += 1;
            self.seq.u8_at(t.pc - 1)? as usize & 31
        } else {
            0
        };
        let arg: i32 = match source {
            Some(0xA0) => {
                let (lo, hi) = (self.seq.i16_at(t.pc)? as i32, self.seq.i16_at(t.pc + 2)? as i32);
                t.pc += 4;
                lo + ((self.random() as i32 * (hi - lo + 1).max(1)) >> 16)
            }
            Some(_) => {
                t.pc += 1;
                self.vars[self.seq.u8_at(t.pc - 1)? as usize & 31] as i32
            }
            None => match cmd {
                0..=0x81 => self.varlen(&mut t.pc)? as i32,
                0x94 | 0x95 => {
                    t.pc += 3;
                    (self.seq.u32_at(t.pc - 4)? >> 8) as i32
                }
                0xB0..=0xBD | 0xE0..=0xE3 | 0xFE => {
                    t.pc += 2;
                    self.seq.i16_at(t.pc - 2)? as i32
                }
                0xC0..=0xD6 => {
                    t.pc += 1;
                    self.seq.u8_at(t.pc - 1)? as i32
                }
                _ => 0,
            },
        };
        if cmd == 0x93 {
            let (n, at) = (self.seq.u8_at(t.pc)? as usize & 15, self.seq.u32_at(t.pc)? >> 8);
            t.pc += 4;
            if !skip && n != index {
                self.tracks[n] = Some(Track::new(at as usize));
            }
            return Ok(());
        }
        if skip {
            return Ok(());
        }
        let byte = arg as u8;
        match cmd {
            0..=0x7F => {
                let key = (cmd as i32 + t.transpose as i32).clamp(0, 127) as u8;
                self.note_on(index, t, key, velocity, arg as u32);
                t.porta_key = key;
                if t.mono {
                    t.wait = arg as u32;
                    if arg == 0 {
                        // Plays until its sample ends.
                        t.wait = 1;
                    }
                }
            }
            0x80 => t.wait = arg as u32,
            0x81 => t.program = arg as usize,
            0x94 => {
                let to = arg as usize;
                if to < t.pc {
                    let n = t.jumps.entry(t.pc).or_insert(0);
                    *n += 1;
                    self.repeats = self.repeats.max(*n);
                }
                t.pc = to;
            }
            0x95 => {
                if t.calls.len() < 16 {
                    t.calls.push(t.pc);
                }
                t.pc = arg as usize;
            }
            0xFD => {
                if let Some(pc) = t.calls.pop() {
                    t.pc = pc;
                }
            }
            0xB0..=0xBD => {
                let (v, a) = (self.vars[var] as i32, arg);
                let set = match cmd {
                    0xB0 => Some(a),
                    0xB1 => Some(v + a),
                    0xB2 => Some(v - a),
                    0xB3 => Some(v * a),
                    0xB4 => Some(if a != 0 { v / a } else { v }),
                    0xB5 => Some(if a >= 0 { v << a.min(15) } else { v >> (-a).min(15) }),
                    0xB6 => Some(self.random() as i32 % (a.abs() + 1) * a.signum()),
                    _ => None,
                };
                if let Some(x) = set {
                    self.vars[var] = x as i16;
                }
                t.condition = match cmd {
                    0xB8 => v == a,
                    0xB9 => v >= a,
                    0xBA => v > a,
                    0xBB => v <= a,
                    0xBC => v < a,
                    0xBD => v != a,
                    _ => t.condition,
                };
            }
            0xC0 => t.pan = byte.min(127),
            0xC1 => t.volume = byte,
            0xC2 => self.master = byte,
            0xC3 => t.transpose = byte as i8,
            0xC4 => t.bend = byte as i8,
            0xC5 => t.bend_range = byte,
            0xC7 => t.mono = byte != 0,
            0xC8 => {
                t.tie = byte != 0;
                self.release_all(index);
            }
            0xC9 => {
                t.porta_key = (byte as i32 + t.transpose as i32).clamp(0, 127) as u8;
                t.porta = true;
            }
            0xCA..=0xCD => t.modulation[(cmd - 0xCA) as usize] = byte,
            0xCE => t.porta = byte != 0,
            0xCF => t.porta_time = byte,
            0xD0..=0xD3 => t.adsr[(cmd - 0xD0) as usize] = Some(byte.min(127)),
            0xD4 => t.loops.push((t.pc, byte)),
            0xD5 => t.expression = byte,
            0xE0 => t.mod_delay = arg as u16,
            0xE1 => self.tempo = (arg as u16).clamp(1, 1023),
            0xE3 => t.sweep = arg as i16,
            0xFC => {
                if let Some((pc, n)) = t.loops.pop() {
                    if n == 0 {
                        let k = t.jumps.entry(t.pc).or_insert(0);
                        *k += 1;
                        self.repeats = self.repeats.max(*k);
                        t.loops.push((pc, 0));
                        t.pc = pc;
                    } else if n > 1 {
                        t.loops.push((pc, n - 1));
                        t.pc = pc;
                    }
                }
            }
            0xFF => t.active = false,
            _ => {}
        }
        Ok(())
    }

    fn release_all(&mut self, track: usize) {
        for v in self.voices.iter_mut().filter(|v| v.track == track) {
            v.stage = Stage::Release;
        }
    }

    fn note_on(&mut self, index: usize, t: &Track, key: u8, velocity: u8, length: u32) {
        let glide = if t.porta { (t.porta_key as f32 - key as f32) * 64.0 } else { 0.0 } + t.sweep as f32;
        let ticks = |glide: f32| match t.porta_time {
            // Without a time the glide spans the note.
            0 => (length as f32 * 240.0 / self.tempo as f32) as u32,
            n => (glide.abs() * n as f32 * n as f32 / 2048.0) as u32,
        };
        let glide = (glide, if glide != 0.0 { ticks(glide) } else { 0 });
        if t.tie
            && let Some(v) = self.voices.iter_mut().find(|v| v.track == index && v.stage != Stage::Release) {
                v.key = key;
                v.velocity = level(velocity);
                v.glide = glide;
                v.age = 0;
                return;
            }
        let Some(mut note) = self.instrument(t.program, key) else { return };
        for (slot, over) in note.adsr.iter_mut().zip(t.adsr) {
            if let Some(v) = over {
                *slot = v;
            }
        }
        if self.voices.len() >= 32 {
            let quiet = (0..self.voices.len()).min_by_key(|&i| self.voices[i].env).unwrap();
            self.voices.swap_remove(quiet);
        }
        self.voices.push(Voice {
            note,
            track: index,
            key,
            velocity: level(velocity),
            length: (!t.tie && length > 0).then_some(length),
            stage: Stage::Attack,
            env: SILENCE,
            pos: 0.0,
            step: 0.0,
            gain: [0.0; 2],
            target: [0.0; 2],
            lfo: 0,
            age: 0,
            glide,
            noise: 0x7FFF,
        });
    }

    fn instrument(&mut self, program: usize, key: u8) -> Option<Note> {
        let b = self.bank;
        if program >= b.u32_at(0x38).ok()? as usize {
            return None;
        }
        let head = b.u32_at(0x3C + 4 * program).ok()?;
        let (kind, p) = (head as u8, (head >> 8 & 0xFFFF) as usize);
        let (kind, p) = match kind {
            16 => {
                let (lo, hi) = (b.u8_at(p).ok()?, b.u8_at(p + 1).ok()?);
                if key < lo || key > hi {
                    return None;
                }
                let e = p + 2 + 12 * (key - lo) as usize;
                (b.u16_at(e).ok()? as u8, e + 2)
            }
            17 => {
                let region = (0..8).find(|&i| b.u8_at(p + i).is_ok_and(|hi| hi != 0 && key <= hi))?;
                let e = p + 8 + 12 * region;
                (b.u16_at(e).ok()? as u8, e + 2)
            }
            k => (k, p),
        };
        let (wave_id, archive) = (b.u16_at(p).ok()?, b.u16_at(p + 2).ok()?);
        let osc = match kind {
            1 => {
                let source = self.archives.get(archive as usize).copied().flatten();
                let w = self
                    .waves
                    .entry((archive, wave_id))
                    .or_insert_with(|| wave(source?, wave_id as usize).ok().filter(|w| !w.samples.is_empty()).map(Arc::new));
                Osc::Wave(w.clone()?)
            }
            2 => Osc::Pulse((wave_id as f32 + 1.0).min(7.0) / 8.0),
            3 => Osc::Noise,
            _ => return None,
        };
        let adsr = [5, 6, 7, 8].map(|i| b.u8_at(p + i).unwrap_or(127));
        Some(Note { osc, base: b.u8_at(p + 4).ok()?, adsr, pan: b.u8_at(p + 9).ok()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_and_rates() {
        assert_eq!(level(127), 0);
        assert_eq!(level(0), -723);
        assert_eq!(level(64), -119);
        assert_eq!(attack_rate(127), 0);
        assert_eq!(attack_rate(0x6D), 143);
        assert_eq!(fall_rate(0), 1);
        assert_eq!(fall_rate(127), 0xFFFF);
    }

    #[test]
    fn ima_stays_in_range_and_doubles_length() {
        let d = [0, 0, 88, 0, 0x77, 0x77, 0xFF, 0xFF];
        let s = ima(&d);
        assert_eq!(s.len(), 8);
        assert!(s.iter().all(|v| v.abs() <= 1.0));
    }
}
