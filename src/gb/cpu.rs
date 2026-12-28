//! The processor of the Game Boy with memory and sound chip, just complete
//! enough to run the sound code of a game. There is no screen, no input and
//! no interrupts.

use super::apu::Apu;

pub struct Machine {
    rom: Vec<u8>,
    bank: usize,
    ram: Vec<u8>,
    pub apu: Apu,
    a: u8,
    f: u8,
    /// B C D E H L
    r: [u8; 6],
    sp: u16,
    pc: u16,
}

const Z: u8 = 0x80;
const N: u8 = 0x40;
const H: u8 = 0x20;
const C: u8 = 0x10;

/// Where calls return to: nothing of the game is at this address.
const END: u16 = 0xFEA0;

impl Machine {
    pub fn new(rom: Vec<u8>) -> Self {
        Self { rom, bank: 1, ram: vec![0; 0x8000], apu: Apu::default(), a: 0, f: 0, r: [0; 6], sp: 0, pc: 0 }
    }

    pub fn read(&self, at: u16) -> u8 {
        let rom = |i: usize| self.rom.get(i).copied().unwrap_or(0xFF);
        match at {
            0..0x4000 => rom(at as usize),
            0x4000..0x8000 => rom(self.bank * 0x4000 + at as usize - 0x4000),
            0xFF10..0xFF40 => self.apu.read(at),
            _ => self.ram[at as usize - 0x8000],
        }
    }

    pub fn write(&mut self, at: u16, v: u8) {
        match at {
            0x2000..0x4000 => self.bank = (v as usize & (self.rom.len() / 0x4000).max(1) - 1).max(1),
            0..0x8000 => {}
            0xFF10..0xFF40 => self.apu.write(at, v),
            _ => self.ram[at as usize - 0x8000] = v,
        }
    }

    pub fn select(&mut self, bank: usize) {
        self.write(0x2000, bank as u8);
    }

    /// Runs a routine of the game until it returns. `false` if it does not.
    pub fn call(&mut self, at: u16, a: u8, de: u16) -> bool {
        self.a = a;
        [self.r[2], self.r[3]] = de.to_be_bytes();
        self.sp = 0xDFFE;
        self.push(END);
        self.pc = at;
        for _ in 0..200_000 {
            if self.pc == END {
                return true;
            }
            self.step();
        }
        false
    }

    fn next(&mut self) -> u8 {
        let v = self.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    fn next16(&mut self) -> u16 {
        u16::from_le_bytes([self.next(), self.next()])
    }

    fn push(&mut self, v: u16) {
        let [hi, lo] = v.to_be_bytes();
        self.write(self.sp.wrapping_sub(1), hi);
        self.write(self.sp.wrapping_sub(2), lo);
        self.sp = self.sp.wrapping_sub(2);
    }

    fn pop(&mut self) -> u16 {
        let v = u16::from_le_bytes([self.read(self.sp), self.read(self.sp.wrapping_add(1))]);
        self.sp = self.sp.wrapping_add(2);
        v
    }

    fn pair(&self, i: u8) -> u16 {
        match i {
            3 => self.sp,
            i => u16::from_be_bytes([self.r[2 * i as usize], self.r[2 * i as usize + 1]]),
        }
    }

    fn set_pair(&mut self, i: u8, v: u16) {
        match i {
            3 => self.sp = v,
            i => [self.r[2 * i as usize], self.r[2 * i as usize + 1]] = v.to_be_bytes(),
        }
    }

    /// Operand by its number: B C D E H L (HL) A
    fn get(&self, i: u8) -> u8 {
        match i {
            6 => self.read(self.pair(2)),
            7 => self.a,
            i => self.r[i as usize],
        }
    }

    fn set(&mut self, i: u8, v: u8) {
        match i {
            6 => self.write(self.pair(2), v),
            7 => self.a = v,
            i => self.r[i as usize] = v,
        }
    }

    fn flags(&mut self, z: bool, n: bool, h: bool, c: bool) {
        self.f = [(z, Z), (n, N), (h, H), (c, C)].iter().filter(|f| f.0).map(|f| f.1).sum();
    }

    fn condition(&self, i: u8) -> bool {
        let set = self.f & if i < 2 { Z } else { C } != 0;
        set == (i & 1 == 1)
    }

    /// add adc sub sbc and xor or cp
    fn arithmetic(&mut self, op: u8, v: u8) {
        let carry = if matches!(op, 1 | 3) && self.f & C != 0 { 1 } else { 0 };
        let a = self.a;
        match op {
            0 | 1 => {
                let sum = a as u16 + v as u16 + carry as u16;
                self.a = sum as u8;
                self.flags(self.a == 0, false, (a & 15) + (v & 15) + carry > 15, sum > 255);
            }
            2 | 3 | 7 => {
                let out = a.wrapping_sub(v).wrapping_sub(carry);
                self.flags(out == 0, true, (a & 15) < (v & 15) + carry, (a as u16) < v as u16 + carry as u16);
                if op != 7 {
                    self.a = out;
                }
            }
            _ => {
                self.a = match op {
                    4 => a & v,
                    5 => a ^ v,
                    _ => a | v,
                };
                self.flags(self.a == 0, false, op == 4, false);
            }
        }
    }

    /// rlc rrc rl rr sla sra swap srl
    fn shift(&mut self, op: u8, v: u8) -> u8 {
        let old = u8::from(self.f & C != 0);
        let (out, carry) = match op {
            0 => (v.rotate_left(1), v >> 7),
            1 => (v.rotate_right(1), v & 1),
            2 => (v << 1 | old, v >> 7),
            3 => (v >> 1 | old << 7, v & 1),
            4 => (v << 1, v >> 7),
            5 => (v >> 1 | v & 0x80, v & 1),
            6 => (v.rotate_left(4), 0),
            _ => (v >> 1, v & 1),
        };
        self.flags(out == 0, false, false, carry != 0);
        out
    }

    fn jump_relative(&mut self, really: bool) {
        let by = self.next() as i8;
        if really {
            self.pc = self.pc.wrapping_add_signed(by as i16);
        }
    }

    fn step(&mut self) {
        let op = self.next();
        let (y, z) = (op >> 3 & 7, op & 7);
        match op {
            0x00 | 0x10 | 0x76 | 0xF3 | 0xFB => {}
            0x08 => {
                let at = self.next16();
                let [lo, hi] = self.sp.to_le_bytes();
                self.write(at, lo);
                self.write(at.wrapping_add(1), hi);
            }
            0x18 => self.jump_relative(true),
            0x20 | 0x28 | 0x30 | 0x38 => {
                let c = self.condition(y - 4);
                self.jump_relative(c);
            }
            0x01 | 0x11 | 0x21 | 0x31 => {
                let v = self.next16();
                self.set_pair(op >> 4, v);
            }
            0x09 | 0x19 | 0x29 | 0x39 => {
                let (a, b) = (self.pair(2), self.pair(op >> 4));
                let z = self.f & Z != 0;
                self.flags(z, false, (a & 0xFFF) + (b & 0xFFF) > 0xFFF, a.checked_add(b).is_none());
                self.set_pair(2, a.wrapping_add(b));
            }
            0x02 | 0x12 | 0x22 | 0x32 | 0x0A | 0x1A | 0x2A | 0x3A => {
                let i = op >> 4;
                let at = self.pair(i.min(2));
                if op & 8 == 0 { self.write(at, self.a) } else { self.a = self.read(at) }
                match i {
                    2 => self.set_pair(2, at.wrapping_add(1)),
                    3 => self.set_pair(2, at.wrapping_sub(1)),
                    _ => {}
                }
            }
            0x03 | 0x13 | 0x23 | 0x33 => self.set_pair(op >> 4, self.pair(op >> 4).wrapping_add(1)),
            0x0B | 0x1B | 0x2B | 0x3B => self.set_pair(op >> 4, self.pair(op >> 4).wrapping_sub(1)),
            0x07 | 0x0F | 0x17 | 0x1F => {
                self.a = self.shift(y, self.a);
                self.f &= !Z;
            }
            0x27 => {
                let (mut by, mut carry) = (0, self.f & C != 0);
                let n = self.f & N != 0;
                if self.f & H != 0 || !n && self.a & 15 > 9 {
                    by |= 6;
                }
                if carry || !n && self.a > 0x99 {
                    by |= 0x60;
                    carry = true;
                }
                self.a = if n { self.a.wrapping_sub(by) } else { self.a.wrapping_add(by) };
                self.flags(self.a == 0, n, false, carry);
            }
            0x2F => {
                self.a = !self.a;
                self.f |= N | H;
            }
            0x37 => self.f = self.f & Z | C,
            0x3F => self.f = self.f & (Z | C) ^ C,
            0x00..0x40 => {
                let v = self.get(y);
                let keep = self.f & C != 0;
                match z {
                    4 => {
                        self.set(y, v.wrapping_add(1));
                        self.flags(v == 255, false, v & 15 == 15, keep);
                    }
                    5 => {
                        self.set(y, v.wrapping_sub(1));
                        self.flags(v == 1, true, v & 15 == 0, keep);
                    }
                    _ => {
                        let n = self.next();
                        self.set(y, n);
                    }
                }
            }
            0x40..0x80 => self.set(y, self.get(z)),
            0x80..0xC0 => self.arithmetic(y, self.get(z)),
            0xC0 | 0xC8 | 0xD0 | 0xD8 => {
                if self.condition(y) {
                    self.pc = self.pop();
                }
            }
            0xC9 | 0xD9 => self.pc = self.pop(),
            0xC1 | 0xD1 | 0xE1 => {
                let v = self.pop();
                self.set_pair(op >> 4 & 3, v);
            }
            0xF1 => {
                let [a, f] = self.pop().to_be_bytes();
                (self.a, self.f) = (a, f & 0xF0);
            }
            0xC5 | 0xD5 | 0xE5 => self.push(self.pair(op >> 4 & 3)),
            0xF5 => self.push(u16::from_be_bytes([self.a, self.f])),
            0xC3 => self.pc = self.next16(),
            0xC2 | 0xCA | 0xD2 | 0xDA => {
                let to = self.next16();
                if self.condition(y) {
                    self.pc = to;
                }
            }
            0xCD | 0xC4 | 0xCC | 0xD4 | 0xDC => {
                let to = self.next16();
                if op == 0xCD || self.condition(y) {
                    self.push(self.pc);
                    self.pc = to;
                }
            }
            0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => {
                self.push(self.pc);
                self.pc = op as u16 & 0x38;
            }
            0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE => {
                let v = self.next();
                self.arithmetic(y, v);
            }
            0xCB => {
                let op = self.next();
                let (y, z) = (op >> 3 & 7, op & 7);
                let v = self.get(z);
                match op >> 6 {
                    0 => {
                        let v = self.shift(y, v);
                        self.set(z, v);
                    }
                    1 => {
                        let c = self.f & C != 0;
                        self.flags(v >> y & 1 == 0, false, true, c);
                    }
                    2 => self.set(z, v & !(1 << y)),
                    _ => self.set(z, v | 1 << y),
                }
            }
            0xE0 | 0xF0 => {
                let at = 0xFF00 | self.next() as u16;
                if op == 0xE0 { self.write(at, self.a) } else { self.a = self.read(at) }
            }
            0xE2 | 0xF2 => {
                let at = 0xFF00 | self.r[1] as u16;
                if op == 0xE2 { self.write(at, self.a) } else { self.a = self.read(at) }
            }
            0xEA | 0xFA => {
                let at = self.next16();
                if op == 0xEA { self.write(at, self.a) } else { self.a = self.read(at) }
            }
            0xE8 | 0xF8 => {
                let v = self.next();
                let (sp, by) = (self.sp, v as i8 as u16);
                self.flags(false, false, (sp & 15) + (by & 15) > 15, (sp & 255) + (by & 255) > 255);
                if op == 0xE8 { self.sp = sp.wrapping_add(by) } else { self.set_pair(2, sp.wrapping_add(by)) }
            }
            0xE9 => self.pc = self.pair(2),
            0xF9 => self.sp = self.pair(2),
            // The console would stop here.
            0xD3 | 0xDB | 0xDD | 0xE3 | 0xE4 | 0xEB | 0xEC | 0xED | 0xF4 | 0xFC | 0xFD => self.pc = self.pc.wrapping_sub(1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(code: &[u8], a: u8) -> Machine {
        let mut rom = vec![0; 0x8000];
        rom[0x100..0x100 + code.len()].copy_from_slice(code);
        let mut m = Machine::new(rom);
        assert!(m.call(0x100, a, 0x1234));
        m
    }

    #[test]
    fn loops_and_memory() {
        // ld b,5 / ld hl,C000 / ld a,(hl) / add b / ld (hl),a / dec b / jr nz,-5 / ret
        let m = run(&[0x06, 5, 0x21, 0, 0xC0, 0x7E, 0x80, 0x77, 0x05, 0x20, 0xFA, 0xC9], 0);
        assert_eq!((m.read(0xC000), m.a), (15, 15));
    }

    #[test]
    fn flags_and_stack() {
        // cp 5 / push af / pop bc / ld a,c / ret
        assert_eq!(run(&[0xFE, 5, 0xF5, 0xC1, 0x79, 0xC9], 5).a, Z | N);
        assert_eq!(run(&[0xFE, 6, 0xF5, 0xC1, 0x79, 0xC9], 5).a, N | H | C);
        // add 1 / daa / ret: decimal 9 + 1
        assert_eq!(run(&[0xC6, 1, 0x27, 0xC9], 9).a, 0x10);
        // ld a,d / swap a / ret
        assert_eq!(run(&[0x7A, 0xCB, 0x37, 0xC9], 0).a, 0x21);
    }

    #[test]
    fn endless_code_is_stopped() {
        let mut rom = vec![0; 0x8000];
        rom[0x100..0x102].copy_from_slice(&[0x18, 0xFE]);
        assert!(!Machine::new(rom).call(0x100, 0, 0));
    }

    #[test]
    fn banks_are_switched_by_writing() {
        let mut rom = vec![0; 0x10000];
        rom[0xC000] = 7;
        let mut m = Machine::new(rom);
        m.select(3);
        assert_eq!(m.read(0x4000), 7);
    }
}
