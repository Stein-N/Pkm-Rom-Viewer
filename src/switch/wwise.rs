//! Audiokinetic Wwise sound banks (BNK), packages (PCK) and WEM streams.

use crate::audio::Sound;
use crate::bytes::Bytes;
use anyhow::{Context, Result, anyhow, bail};
use memmap2::Mmap;
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs::File;
use std::io::Cursor;
use std::path::Path;

pub struct Entry {
    pub id: u32,
    file: usize,
    start: usize,
    len: usize,
    /// Bank whose objects reference this stream.
    bank: String,
}

#[derive(Default)]
pub struct Banks {
    /// Banks and packages by name
    pub(super) files: Vec<(String, Mmap)>,
    pub entries: Vec<Entry>,
}

impl Entry {
    pub fn file_name(&self) -> &str {
        &self.bank
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn bank_label(&self) -> String {
        match self.bank.as_str() {
            "BGM" => "Musik",
            "ME" => "Jingles",
            "ENV" => "Umgebung",
            "NPC" => "Charaktere",
            "PL" => "Spieler",
            "PM" => "Pokémon-Geräusche",
            "PM_VOICE" => "Pokémon-Rufe",
            "PM_SKILLS" => "Attacken",
            "BATTLE_SYSTEM" => "Kampf",
            "UI" | "UI_ADD" => "Menü",
            "DEMO" => "Zwischensequenzen",
            "PROPS" => "Objekte",
            "VIB" => "Vibration",
            "COMMON" | "Common" => "Allgemein",
            // Legends: Arceus and Z-A
            "PC" => "Spieler",
            "ADEMO" => "Zwischensequenzen",
            "DIALOG" | "Dialog" => "Stimmen",
            "SCENARIO_SCRIPT" => "Ereignisse",
            other if other.starts_with("PM_N") => "Pokémon-Geräusche",
            other => other,
        }
        .to_owned()
    }
}

impl Banks {
    /// Missing or damaged files are skipped; a game without audio is fine.
    pub fn open(dir: &Path) -> Self {
        let mut out = Self::default();
        let mut paths: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        paths.sort();
        let mut owner: HashMap<u32, String> = HashMap::new();
        let mut packed = Vec::new();
        // Some games have more than a thousand banks.
        let opened: Vec<_> = paths
            .into_par_iter()
            .filter_map(|p| {
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if !["bnk", "pck", "wem"].contains(&ext.as_str()) {
                    return None;
                }
                // SAFETY: read-only mapping of a game dump the viewer never writes to.
                let map = File::open(&p).ok().and_then(|f| unsafe { Mmap::map(&f).ok() })?;
                let name = p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let content = if ext == "bnk" { bank(&map).unwrap_or_default() } else { Default::default() };
                Some((ext, name, map, content))
            })
            .collect();
        for (ext, name, map, (media, sources)) in opened {
            let file = out.files.len();
            let add = |(id, start, len)| Entry { id, file, start, len, bank: name.clone() };
            if ext == "wem" {
                // A stream of its own, named by its number
                packed.extend(name.parse().ok().map(|id| add((id, 0, map.len()))));
            } else if ext == "bnk" {
                out.entries.extend(media.into_iter().map(add));
                for s in sources {
                    owner.entry(s).or_insert_with(|| name.clone());
                }
            } else {
                packed.extend(package(&map).unwrap_or_default().into_iter().map(add));
            }
            out.files.push((name, map));
        }
        // Banks only hold the beginning of streamed sounds.
        let streamed: std::collections::HashSet<u32> = packed.iter().map(|e| e.id).collect();
        out.entries.retain(|e| !streamed.contains(&e.id));
        out.entries.extend(packed);
        for e in &mut out.entries {
            if let Some(b) = owner.get(&e.id) {
                e.bank = b.clone();
            }
        }
        out.entries.sort_by(|a, b| (&a.bank, a.id).cmp(&(&b.bank, b.id)));
        out
    }

    /// Name and content of every file
    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files.iter().map(|(name, map)| (name.as_str(), &map[..]))
    }

    pub fn load(&self, index: usize) -> Result<Sound> {
        let e = self.entries.get(index).context("sound index")?;
        decode(self.files[e.file].1.sub(e.start, e.len)?)
    }
}

pub type Media = Vec<(u32, usize, usize)>;

/// Embedded media and all stream ids referenced by a bank.
pub fn bank(d: &[u8]) -> Result<(Media, Vec<u32>)> {
    let (mut index, mut data, mut sources) = (Vec::new(), 0, Vec::new());
    let mut p = 0;
    while p + 8 <= d.len() {
        let n = d.u32_at(p + 4)? as usize;
        let body = p + 8;
        match &d[p..p + 4] {
            b"DIDX" => {
                for i in 0..n / 12 {
                    let e = body + 12 * i;
                    index.push((d.u32_at(e)?, d.u32_at(e + 4)? as usize, d.u32_at(e + 8)? as usize));
                }
            }
            b"DATA" => data = body,
            b"HIRC" => {
                let mut q = body + 4;
                for _ in 0..d.u32_at(body)? {
                    let (kind, len) = (d.u8_at(q)?, d.u32_at(q + 1)? as usize);
                    let obj = q + 5;
                    match kind {
                        2 => sources.push(d.u32_at(obj + 9)?),
                        11 => {
                            let count = d.u32_at(obj + 5)?.min(256) as usize;
                            for i in 0..count {
                                sources.push(d.u32_at(obj + 9 + 14 * i + 5)?);
                            }
                        }
                        _ => {}
                    }
                    q = obj + len;
                }
            }
            _ => {}
        }
        p = body + n;
    }
    Ok((index.into_iter().map(|(id, o, l)| (id, data + o, l)).collect(), sources))
}

fn package(d: &[u8]) -> Result<Media> {
    if !d.magic(b"AKPK") {
        bail!("not a Wwise package");
    }
    let (langs, banks) = (d.u32_at(12)? as usize, d.u32_at(16)? as usize);
    let table = 28 + langs + banks;
    (0..d.u32_at(table)? as usize)
        .map(|i| {
            let e = table + 4 + 20 * i;
            let (id, align) = (d.u32_at(e)?, d.u32_at(e + 4)? as usize);
            Ok((id, align * d.u32_at(e + 12)? as usize, d.u32_at(e + 8)? as usize))
        })
        .collect()
}

pub fn decode(d: &[u8]) -> Result<Sound> {
    if !d.magic(b"RIFF") {
        bail!("not a WEM stream");
    }
    let (mut fmt, mut data) = (0, &d[0..0]);
    let mut p = 12;
    while p + 8 <= d.len() {
        let n = d.u32_at(p + 4)? as usize;
        match &d[p..p + 4] {
            b"fmt " => fmt = p + 8,
            b"data" => data = &d[p + 8..(p + 8 + n).min(d.len())],
            _ => {}
        }
        p += 8 + n;
    }
    if fmt == 0 {
        bail!("WEM without format chunk");
    }
    let (codec, channels) = (d.u16_at(fmt)?, d.u16_at(fmt + 2)?);
    let (rate, align) = (d.u32_at(fmt + 4)?, d.u16_at(fmt + 12)? as usize);
    if channels == 0 || channels > 8 || rate == 0 {
        bail!("implausible WEM header");
    }
    let (samples, rate, format) = match codec {
        0xFFFF => (vorbis(d)?, rate, "Wwise Vorbis"),
        0x8311 => (ptadpcm(data, channels as usize, align)?, rate, "PtADPCM"),
        0x0001 | 0xFFFE => {
            let pcm = data.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0);
            (pcm.collect(), rate, "PCM")
        }
        0x3039 => (opus(data, d.u32_at(fmt + 0x24)? as usize, channels as usize)?, 48000, "Opus"),
        c => bail!("Audioformat {c:#06x} wird nicht unterstützt"),
    };
    Ok(Sound { channels, rate, samples, format: format.into() })
}

fn vorbis(d: &[u8]) -> Result<Vec<f32>> {
    use lewton::inside_ogg::OggStreamReader;
    use ww2ogg::{CodebookLibrary, WwiseRiffVorbis};
    // Games ship one of two codebook sets; the wrong one fails to decode.
    let attempt = |books: CodebookLibrary| -> Result<Vec<f32>> {
        let mut ogg = Vec::new();
        WwiseRiffVorbis::new(Cursor::new(d), books)?.generate_ogg(&mut ogg)?;
        let mut r = OggStreamReader::new(Cursor::new(ogg))?;
        let mut out = Vec::new();
        while let Some(packet) = r.read_dec_packet_itl()? {
            out.extend(packet.iter().map(|&s| s as f32 / 32768.0));
        }
        if out.is_empty() {
            bail!("empty stream");
        }
        Ok(out)
    };
    CodebookLibrary::aotuv_codebooks()
        .map_err(anyhow::Error::from)
        .and_then(attempt)
        .or_else(|_| attempt(CodebookLibrary::default_codebooks()?))
}

/// Packets that one thread decodes at a time
const OPUS_PART: usize = 64;
/// Packets a decoder needs until its state no longer depends on where it began
const OPUS_LEAD: usize = 16;

fn opus(data: &[u8], seek_table: usize, channels: usize) -> Result<Vec<f32>> {
    let mut packets = Vec::new();
    let mut p = seek_table;
    // Each packet is prefixed with its big-endian size and a checksum.
    while p + 8 <= data.len() {
        let n = u32::from_be_bytes(data.sub(p, 4)?.try_into()?) as usize;
        let Ok(packet) = data.sub(p + 8, n) else { break };
        packets.push(packet);
        p += 8 + n;
    }
    // The decoder needs about as long as the sound lasts, so parts of long
    // ones are decoded side by side.
    let part = |i: usize| -> Result<Vec<f32>> {
        let mut dec = opus_decoder::OpusDecoder::new(48000, channels).map_err(|e| anyhow!("opus: {e:?}"))?;
        let mut pcm = vec![0f32; 5760 * channels];
        let mut out = Vec::new();
        let start = i * OPUS_PART;
        for k in start.saturating_sub(OPUS_LEAD)..(start + OPUS_PART).min(packets.len()) {
            let got = dec.decode_float(packets[k], &mut pcm, false).map_err(|e| anyhow!("opus: {e:?}"))?;
            if k >= start {
                out.extend_from_slice(pcm.get(..got * channels).context("opus: frame size")?);
            }
        }
        Ok(out)
    };
    let mut out = (0..packets.len().div_ceil(OPUS_PART)).into_par_iter().map(part).collect::<Result<Vec<_>>>()?.concat();
    // Encoder delay.
    out.drain(..(120 * channels).min(out.len()));
    Ok(out)
}

/// (step, next index) for the positive nibbles 8..=15 at index 0..=11; the
/// negative half mirrors it. Values documented by the vgmstream project.
const PT_FIRST: [(i32, usize); 16] = [
    (-14, 2), (-10, 2), (-7, 1), (-5, 1), (-3, 0), (-2, 0), (-1, 0), (0, 0),
    (0, 0), (1, 0), (2, 0), (3, 0), (5, 1), (7, 1), (10, 2), (14, 2),
];
const PT_STEP: [i32; 8] = [1, 3, 5, 7, 10, 14, 20, 28];
const PT_NEXT: [i32; 8] = [-1, 0, 0, 0, 1, 1, 2, 2];

fn pt_entry(index: usize, nibble: usize) -> (i32, usize) {
    match index {
        0 => PT_FIRST[nibble],
        1..=11 => {
            let k = if nibble < 8 { 7 - nibble } else { nibble - 8 };
            let step = PT_STEP[k] << (index - 1);
            let next = (index as i32 + PT_NEXT[k]).min(11) as usize;
            (if nibble < 8 { -step } else { step }, next)
        }
        _ => (0, 0),
    }
}

fn ptadpcm(data: &[u8], channels: usize, align: usize) -> Result<Vec<f32>> {
    let frame = align / channels;
    if frame < 6 {
        bail!("bad PtADPCM frame size");
    }
    let per_frame = 2 + (frame - 5) * 2;
    let blocks = data.len() / align;
    let mut out = vec![0f32; blocks * per_frame * channels];
    for b in 0..blocks {
        for c in 0..channels {
            let f = &data[b * align + c * frame..][..frame];
            let (mut h2, mut h1) = (f.i16_at(0)? as i32, f.i16_at(2)? as i32);
            let mut index = f[4].min(12) as usize;
            let mut put = |i: usize, v: i32| out[(b * per_frame + i) * channels + c] = v as f32 / 32768.0;
            put(0, h2);
            put(1, h1);
            for i in 0..per_frame - 2 {
                let nibble = (f[5 + i / 2] >> (4 * (i & 1)) & 15) as usize;
                let (step, next) = pt_entry(index, nibble);
                index = next;
                let s = (step + 2 * h1 - h2).clamp(-32768, 32767);
                put(i + 2, s);
                h2 = h1;
                h1 = s;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spot checks against rows of the published table.
    #[test]
    fn ptadpcm_table_matches_reference() {
        assert_eq!(pt_entry(1, 7), (-1, 0));
        assert_eq!(pt_entry(1, 0), (-28, 3));
        assert_eq!(pt_entry(2, 8), (2, 1));
        assert_eq!(pt_entry(2, 9), (6, 2));
        assert_eq!(pt_entry(4, 11), (56, 4));
        assert_eq!(pt_entry(4, 12), (80, 5));
        assert_eq!(pt_entry(9, 15), (7168, 11));
        assert_eq!(pt_entry(10, 14), (10240, 11));
        assert_eq!(pt_entry(11, 7), (-1024, 10));
        assert_eq!(pt_entry(11, 0), (-28672, 11));
    }
}
