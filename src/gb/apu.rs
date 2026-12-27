//! The sound chip of the Game Boy: two pulse channels, one with freely chosen
//! waves and one with noise.

pub const RATE: u32 = 48_000;
const CLOCK: u32 = 4_194_304;
/// Clocks simulated at once; the chip does not react faster.
const STEP: u32 = 4;

#[derive(Default, Clone, Copy)]
struct Channel {
    on: bool,
    /// Clocks until the next step of the wave
    timer: u32,
    place: u8,
    length: u16,
    volume: u8,
    envelope: u8,
}

#[derive(Default)]
pub struct Apu {
    /// Registers from FF10 on, with the wave at the end
    regs: Vec<u8>,
    channels: [Channel; 4],
    noise: u16,
    sweep: (u16, u8, bool),
    clock: u32,
    tick: u8,
    /// Sum of all steps of the sample in progress
    sum: [f32; 2],
    count: u32,
    due: u32,
    /// Levels the capacitors at the output have adapted to
    level: [f32; 2],
    pub samples: Vec<f32>,
}

const DUTY: [u8; 4] = [0b0000_0001, 0b1000_0001, 0b1000_0111, 0b0111_1110];

impl Apu {
    fn reg(&self, at: usize) -> u8 {
        self.regs.get(at).copied().unwrap_or(0)
    }

    pub fn read(&self, at: u16) -> u8 {
        if at == 0xFF26 {
            let on = (0..4).filter(|&i| self.channels[i].on).fold(0, |v, i| v | 1 << i);
            return self.reg(0x16) & 0x80 | 0x70 | on;
        }
        self.reg(at as usize - 0xFF10)
    }

    pub fn write(&mut self, at: u16, v: u8) {
        self.regs.resize(0x30, 0);
        let i = at as usize - 0xFF10;
        self.regs[i] = v;
        if i == 0x16 && v & 0x80 == 0 {
            self.channels = Default::default();
            return;
        }
        if i >= 0x14 {
            return;
        }
        let (c, part) = (i / 5, i % 5);
        match part {
            1 => self.channels[c].length = if c == 2 { 256 - v as u16 } else { 64 - (v & 63) as u16 },
            // Without any volume the channel has no power.
            2 if c != 2 && v & 0xF8 == 0 => self.channels[c].on = false,
            0 if c == 2 && v & 0x80 == 0 => self.channels[c].on = false,
            4 if v & 0x80 != 0 => self.trigger(c),
            _ => {}
        }
    }

    fn frequency(&self, c: usize) -> u16 {
        self.reg(5 * c + 3) as u16 | (self.reg(5 * c + 4) as u16 & 7) << 8
    }

    fn trigger(&mut self, c: usize) {
        let envelope = self.reg(5 * c + 2);
        let powered = if c == 2 { self.reg(10) & 0x80 != 0 } else { envelope & 0xF8 != 0 };
        let ch = &mut self.channels[c];
        ch.on = powered;
        ch.volume = envelope >> 4;
        ch.envelope = envelope & 7;
        if ch.length == 0 {
            ch.length = if c == 2 { 256 } else { 64 };
        }
        if c >= 2 {
            ch.place = 0;
        }
        if c == 3 {
            self.noise = 0x7FFF;
        }
        ch.timer = 0;
        if c == 0 {
            let sweep = self.reg(0);
            self.sweep = (self.frequency(0), (sweep >> 4 & 7).max(u8::from(sweep & 7 != 0) * 8 * u8::from(sweep >> 4 & 7 == 0)), sweep & 0x77 != 0);
            if sweep & 7 != 0 {
                self.swept();
            }
        }
    }

    /// The next frequency of a glide; one that is too high ends the sound.
    fn swept(&mut self) -> u16 {
        let sweep = self.reg(0);
        let by = self.sweep.0 >> (sweep & 7);
        let next = if sweep & 8 != 0 { self.sweep.0.saturating_sub(by) } else { self.sweep.0 + by };
        if next > 2047 {
            self.channels[0].on = false;
        }
        next.min(2047)
    }

    /// 512 times a second
    fn slow(&mut self) {
        self.tick = (self.tick + 1) % 8;
        if self.tick % 2 == 0 {
            for c in 0..4 {
                let counts = self.reg(5 * c + 4) & 0x40 != 0;
                let ch = &mut self.channels[c];
                if counts && ch.length > 0 {
                    ch.length -= 1;
                    ch.on &= ch.length > 0;
                }
            }
        }
        if self.tick % 4 == 2 && self.sweep.2 {
            self.sweep.1 = self.sweep.1.saturating_sub(1);
            if self.sweep.1 == 0 {
                let sweep = self.reg(0);
                let pace = sweep >> 4 & 7;
                self.sweep.1 = if pace == 0 { 8 } else { pace };
                if pace != 0 {
                    let next = self.swept();
                    if self.channels[0].on && sweep & 7 != 0 {
                        self.sweep.0 = next;
                        self.regs[3] = next as u8;
                        self.regs[4] = self.regs[4] & 0xF8 | (next >> 8) as u8;
                        self.swept();
                    }
                }
            }
        }
        if self.tick == 7 {
            for c in [0, 1, 3] {
                let envelope = self.reg(5 * c + 2);
                let ch = &mut self.channels[c];
                if envelope & 7 == 0 {
                    continue;
                }
                ch.envelope = ch.envelope.saturating_sub(1);
                if ch.envelope == 0 {
                    ch.envelope = envelope & 7;
                    ch.volume = if envelope & 8 != 0 { (ch.volume + 1).min(15) } else { ch.volume.saturating_sub(1) };
                }
            }
        }
    }

    /// Level of a channel from -1 to 1
    fn output(&mut self, c: usize) -> f32 {
        let period = match c {
            0 | 1 => 4 * (2048 - self.frequency(c) as u32),
            2 => 2 * (2048 - self.frequency(2) as u32),
            _ => {
                let v = self.reg(18);
                let divisor = [8u32, 16, 32, 48, 64, 80, 96, 112][v as usize & 7];
                divisor << (v >> 4)
            }
        };
        if !self.channels[c].on {
            return 0.0;
        }
        self.channels[c].timer += STEP;
        while self.channels[c].timer >= period.max(1) {
            self.channels[c].timer -= period.max(1);
            if c == 3 {
                let bit = (self.noise ^ self.noise >> 1) & 1;
                self.noise = self.noise >> 1 | bit << 14;
                if self.reg(18) & 8 != 0 {
                    self.noise = self.noise & !0x40 | bit << 6;
                }
            } else {
                self.channels[c].place = (self.channels[c].place + 1) % if c == 2 { 32 } else { 8 };
            }
        }
        let ch = self.channels[c];
        let v = match c {
            0 | 1 => (DUTY[self.reg(5 * c + 1) as usize >> 6] >> (7 - ch.place) & 1) * ch.volume,
            2 => {
                let byte = self.reg(0x20 + ch.place as usize / 2);
                let v = if ch.place % 2 == 0 { byte >> 4 } else { byte & 15 };
                match self.reg(12) >> 5 & 3 {
                    0 => 0,
                    n => v >> (n - 1),
                }
            }
            _ => (!self.noise as u8 & 1) * ch.volume,
        };
        v as f32 / 7.5 - 1.0
    }

    /// Plays for a while and adds to `samples`, both sides in turn.
    pub fn run(&mut self, clocks: u32) {
        for _ in 0..clocks / STEP {
            self.clock += STEP;
            if self.clock >= CLOCK / 512 {
                self.clock -= CLOCK / 512;
                self.slow();
            }
            let (sides, volume) = (self.reg(0x15), self.reg(0x14));
            for c in 0..4 {
                let v = self.output(c);
                for side in 0..2 {
                    // The upper half is the left side.
                    if sides >> (c + 4 * (1 - side)) & 1 != 0 {
                        let volume = volume >> (4 * (1 - side)) & 7;
                        self.sum[side] += v * (volume + 1) as f32 / 8.0;
                    }
                }
            }
            self.count += 1;
            self.due += RATE * STEP;
            if self.due >= CLOCK {
                self.due -= CLOCK;
                for side in 0..2 {
                    let v = std::mem::take(&mut self.sum[side]) / self.count as f32;
                    self.level[side] += (v - self.level[side]) * 0.0012;
                    self.samples.push((v - self.level[side]) * 0.22);
                }
                self.count = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Crossings of zero per second
    fn pitch(a: &Apu) -> f32 {
        let left: Vec<f32> = a.samples.iter().step_by(2).copied().skip(4800).collect();
        let ups = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        ups as f32 / (left.len() as f32 / RATE as f32)
    }

    fn chip() -> Apu {
        let mut a = Apu::default();
        [(0xFF26, 0x80), (0xFF24, 0x77), (0xFF25, 0xFF)].into_iter().for_each(|(r, v)| a.write(r, v));
        a
    }

    #[test]
    fn a_pulse_has_its_pitch() {
        let mut a = chip();
        // 131072 / (2048 - 1750) = 440 Hz
        [(0xFF16, 0x80), (0xFF17, 0xF0), (0xFF18, 1750u16 as u8), (0xFF19, 0x80 | (1750u16 >> 8) as u8)].into_iter().for_each(|(r, v)| a.write(r, v));
        a.run(CLOCK);
        assert_eq!(a.samples.len() / 2, RATE as usize);
        assert!((pitch(&a) - 440.0).abs() < 3.0, "{}", pitch(&a));
        assert_eq!(a.read(0xFF26) & 15, 2);
    }

    #[test]
    fn sounds_end_by_length_and_envelope() {
        let mut a = chip();
        // 1/256 s long
        [(0xFF16, 63), (0xFF17, 0xF0), (0xFF19, 0xC7)].into_iter().for_each(|(r, v)| a.write(r, v));
        a.run(CLOCK / 16);
        assert_eq!(a.read(0xFF26) & 15, 0);
        // One step less every 1/64 s
        let mut a = chip();
        [(0xFF21, 0xF1), (0xFF22, 0x33), (0xFF23, 0x80)].into_iter().for_each(|(r, v)| a.write(r, v));
        a.run(CLOCK);
        assert!(a.samples[..9600].iter().any(|s| s.abs() > 0.05));
        assert_eq!(a.channels[3].volume, 0);
    }
}
