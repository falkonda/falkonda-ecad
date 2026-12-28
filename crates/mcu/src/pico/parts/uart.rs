//! A serial port with its two stores of 32 characters. It makes and hears the edges at its pins.

use crate::pico::TICKS;
use std::collections::VecDeque;

const TOO_MANY: u32 = 1 << 3;

#[derive(Clone, Debug)]
pub(super) struct Uart {
    whole: u32,
    part: u32,
    line: u32,
    control: u32,
    levels: u32,
    listens: u32,
    raised: u32,
    dma: u32,
    errors: u32,
    out: VecDeque<u8>,
    into: VecDeque<u16>,
    /// Bits that go out, the lowest first, how many are left, and when the next one begins.
    shifts: u32,
    left: u32,
    turns: u64,
    pub tx: bool,
    pub rx: bool,
    /// What comes in: its bits so far, how many, and when it looks next.
    hears: u32,
    heard: u32,
    looks: u64,
    /// When it says that nothing more comes.
    silent: u64,
    bit: u64,
    hz: f64,
    /// What it sent, for a person to read.
    pub said: Vec<u8>,
}

impl Uart {
    pub fn new(hz: f64) -> Uart {
        Uart {
            whole: 0,
            part: 0,
            line: 0,
            control: 0x300,
            levels: 0x12,
            listens: 0,
            raised: 0,
            dma: 0,
            errors: 0,
            out: VecDeque::new(),
            into: VecDeque::new(),
            shifts: 0,
            left: 0,
            turns: u64::MAX,
            tx: true,
            rx: true,
            hears: 0,
            heard: 0,
            looks: u64::MAX,
            silent: u64::MAX,
            bit: u64::MAX,
            hz,
            said: Vec::new(),
        }
    }

    pub fn set_hz(&mut self, hz: f64) {
        self.hz = hz;
        let by = f64::from(self.whole) + f64::from(self.part) / 64.0;
        self.bit = if hz > 0.0 && by >= 1.0 { (16.0 * by * TICKS / hz) as u64 } else { u64::MAX };
    }

    fn deep(&self) -> usize {
        if self.line >> 4 & 1 != 0 { 32 } else { 1 }
    }

    fn word(&self) -> u32 {
        5 + (self.line >> 5 & 3)
    }

    fn parity(&self, byte: u32) -> Option<bool> {
        let odd = byte.count_ones() % 2 == 1;
        (self.line & 2 != 0).then_some(match (self.line >> 7 & 1 != 0, self.line >> 2 & 1 != 0) {
            (true, even) => !even,
            (_, true) => odd,
            _ => !odd,
        })
    }

    fn is_on(&self, bit: u32) -> bool {
        self.control & 1 != 0 && self.control >> bit & 1 != 0
    }

    fn fill_level(sel: u32) -> usize {
        [4, 8, 16, 24, 28, 28, 28, 28][sel as usize & 7]
    }

    fn begin(&mut self, now: u64) {
        if self.left > 0 || !self.is_on(8) || self.bit == u64::MAX {
            return;
        }
        let Some(byte) = self.out.pop_front() else { return };
        let level = if self.deep() == 1 { 0 } else { Uart::fill_level(self.levels) };
        if self.out.len() == level {
            self.raised |= 1 << 5;
        }
        self.said.push(byte);
        let n = self.word();
        let byte = u32::from(byte) & (1 << n) - 1;
        (self.shifts, self.left) = (byte << 1, n + 1);
        if let Some(p) = self.parity(byte) {
            self.shifts |= u32::from(p) << self.left;
            self.left += 1;
        }
        let stops = 1 + (self.line >> 3 & 1);
        self.shifts |= 3 << self.left;
        self.left += stops;
        self.tx = false;
        self.turns = now + self.bit;
    }

    /// The level at the pin where it hears.
    pub fn hear(&mut self, level: bool, now: u64) {
        let fell = self.rx && !level;
        self.rx = level;
        if fell && self.looks == u64::MAX && self.is_on(9) && self.bit != u64::MAX {
            (self.hears, self.heard) = (0, 0);
            self.looks = now + self.bit / 2;
        }
    }

    pub fn next(&self) -> u64 {
        self.turns.min(self.looks).min(self.silent)
    }

    pub fn look(&mut self, now: u64) {
        if self.turns <= now {
            self.left -= 1;
            self.shifts >>= 1;
            if self.left == 0 {
                (self.tx, self.turns) = (true, u64::MAX);
                self.begin(now);
            } else {
                self.tx = self.shifts & 1 != 0;
                self.turns += self.bit;
            }
        }
        if self.looks <= now {
            self.look_at_bit();
        }
        if self.silent <= now {
            self.silent = u64::MAX;
            self.raised |= 1 << 6;
        }
    }

    fn look_at_bit(&mut self) {
        let level = u32::from(self.rx);
        if self.heard == 0 && level == 1 {
            // Too short for a beginning.
            self.looks = u64::MAX;
            return;
        }
        self.hears |= level << self.heard;
        self.heard += 1;
        let n = self.word();
        let parity = self.line >> 1 & 1;
        let at = self.looks;
        self.looks += self.bit;
        if self.heard < n + parity + 2 {
            return;
        }
        self.looks = u64::MAX;
        let byte = self.hears >> 1 & ((1 << n) - 1);
        let mut word = byte as u16;
        if level == 0 {
            word |= 1 << 8;
            if self.hears == 0 {
                word |= 1 << 10;
            }
        }
        if self.parity(byte).is_some_and(|p| u32::from(p) != self.hears >> (n + 1) & 1) {
            word |= 1 << 9;
        }
        self.take(word, at);
    }

    /// A character has come in.
    fn take(&mut self, word: u16, now: u64) {
        self.raised |= u32::from(word >> 8 & 7) << 7;
        if self.into.len() >= self.deep() {
            self.raised |= 1 << 10;
            self.errors |= TOO_MANY;
            return;
        }
        self.into.push_back(word);
        let level = if self.deep() == 1 { 1 } else { Uart::fill_level(self.levels >> 3) };
        if self.into.len() == level {
            self.raised |= 1 << 4;
        }
        self.silent = now + self.bit.saturating_mul(32);
    }

    /// Characters that a person types, for a port that no pin has.
    pub fn type_in(&mut self, byte: u8, now: u64) -> bool {
        let fits = self.is_on(9) && self.into.len() < self.deep();
        if fits {
            self.take(byte.into(), now);
        }
        fits
    }

    pub fn line(&self) -> bool {
        self.raised & self.listens != 0
    }

    pub fn wants(&self) -> [bool; 2] {
        [self.dma & 2 != 0 && self.is_on(8) && self.out.len() < self.deep(), self.dma & 1 != 0 && !self.into.is_empty()]
    }

    pub fn is_used(&self) -> bool {
        self.control & 1 != 0
    }

    pub fn read(&mut self, at: u32, quiet: &mut bool, now: u64) -> u32 {
        match at {
            0x00 => {
                *quiet = false;
                let word = self.into.pop_front();
                if self.into.is_empty() {
                    self.raised &= !(1 << 6);
                    self.silent = u64::MAX;
                } else {
                    self.silent = now + self.bit.saturating_mul(32);
                }
                let level = if self.deep() == 1 { 1 } else { Uart::fill_level(self.levels >> 3) };
                if self.into.len() < level {
                    self.raised &= !(1 << 4);
                }
                self.errors = self.errors & TOO_MANY | u32::from(word.unwrap_or(0) >> 8 & 7);
                u32::from(word.unwrap_or(0))
            }
            0x04 => self.errors,
            0x18 => {
                u32::from(self.out.is_empty()) << 7
                    | u32::from(self.into.len() >= self.deep()) << 6
                    | u32::from(self.out.len() >= self.deep()) << 5
                    | u32::from(self.into.is_empty()) << 4
                    | u32::from(self.left > 0 || !self.out.is_empty()) << 3
            }
            0x24 => self.whole,
            0x28 => self.part,
            0x2C => self.line,
            0x30 => self.control,
            0x34 => self.levels,
            0x38 => self.listens,
            0x3C => self.raised,
            0x40 => self.raised & self.listens,
            0x48 => self.dma,
            0xFE0 => 0x11,
            0xFE4 => 0x10,
            0xFE8 => 0x34,
            0xFF0 => 0x0D,
            0xFF4 => 0xF0,
            0xFF8 => 0x05,
            0xFFC => 0xB1,
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64) {
        match at {
            0x00 => {
                if self.out.len() < self.deep() {
                    self.out.push_back(value as u8);
                    let level = if self.deep() == 1 { 0 } else { Uart::fill_level(self.levels) };
                    if self.out.len() > level {
                        self.raised &= !(1 << 5);
                    }
                }
            }
            0x04 => self.errors = 0,
            0x24 => self.whole = value & 0xFFFF,
            0x28 => self.part = value & 63,
            0x2C => self.line = value & 0xFF,
            0x30 => self.control = value & 0xFF87,
            0x34 => self.levels = value & 63,
            0x38 => self.listens = value & 0x7FF,
            0x44 => self.raised &= !value,
            0x48 => self.dma = value & 7,
            _ => {}
        }
        if matches!(at, 0x24 | 0x28 | 0x2C) {
            self.set_hz(self.hz);
        }
        self.begin(now);
        if self.line & 1 != 0 && self.left == 0 {
            self.tx = false;
        } else if self.left == 0 {
            self.tx = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_out_comes_in_again() {
        let mut u = Uart::new(TICKS / 10.0);
        for (at, value) in [(0x24, 1), (0x2C, 3 << 5 | 1 << 4 | 2 | 4), (0x30, 0x301)] {
            u.write(at, value, 0);
        }
        for b in b"Hi!" {
            u.write(0, u32::from(*b), 0);
        }
        let mut now = 0;
        u.hear(false, now);
        while u.next() < 1_000_000 && now < 100_000 {
            now = u.next();
            u.look(now);
            let tx = u.tx;
            u.hear(tx, now);
        }
        let got: Vec<u32> = (0..3).map(|_| u.read(0, &mut false, now)).collect();
        assert_eq!(got, [72, 105, 33]);
        // Eleven bits each, of 160 ticks.
        assert!((3 * 11 * 160..3 * 11 * 160 + 33 * 160).contains(&now), "{now}");
        assert_eq!(u.read(0x18, &mut false, now), 0x90);
    }
}
