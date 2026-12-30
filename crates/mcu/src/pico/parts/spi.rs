//! Bytes over a clock and data (SPI), as the one who gives the clock.

use crate::pico::TICKS;
use std::collections::VecDeque;

const DEEP: usize = 8;

#[derive(Clone, Debug)]
pub(super) struct Spi {
    control: [u32; 2],
    before: u32,
    listens: u32,
    raised: u32,
    dma: u32,
    out: VecDeque<u16>,
    into: VecDeque<u16>,
    shifts: u32,
    hears: u32,
    /// Halves of a bit that are left, with the pause behind them.
    left: u32,
    turns: u64,
    silent: u64,
    half: u64,
    hz: f64,
    pub clock: bool,
    pub tx: bool,
    pub choice: bool,
    pub rx: bool,
}

impl Spi {
    pub fn new(hz: f64) -> Spi {
        Spi {
            control: [0; 2],
            before: 0,
            listens: 0,
            raised: 0,
            dma: 0,
            out: VecDeque::new(),
            into: VecDeque::new(),
            shifts: 0,
            hears: 0,
            left: 0,
            turns: u64::MAX,
            silent: u64::MAX,
            half: u64::MAX,
            hz,
            clock: false,
            tx: false,
            choice: true,
            rx: false,
        }
    }

    pub fn set_hz(&mut self, hz: f64) {
        self.hz = hz;
        let by = f64::from(self.before & 0xFE) * f64::from((self.control[0] >> 8 & 0xFF) + 1);
        self.half = if hz > 0.0 && by > 0.0 { (by * TICKS / hz / 2.0) as u64 } else { u64::MAX };
    }

    fn bits(&self) -> u32 {
        (self.control[0] & 15) + 1
    }

    fn polarity(&self) -> bool {
        self.control[0] >> 6 & 1 != 0
    }

    fn is_late(&self) -> bool {
        self.control[0] >> 7 & 1 != 0
    }

    fn is_on(&self) -> bool {
        self.control[1] & 2 != 0
    }

    pub fn is_slave(&self) -> bool {
        self.is_on() && self.control[1] & 4 != 0
    }

    /// Halves behind the last bit: the choice goes up between two words, but not if the data are late.
    fn pause(&self) -> u32 {
        if self.is_late() { 1 } else { 3 }
    }

    fn begin(&mut self, now: u64) {
        if self.left > 0 || !self.is_on() || self.is_slave() || self.half == u64::MAX {
            return;
        }
        let Some(word) = self.out.pop_front() else { return };
        self.shifts = u32::from(word) & ((1 << self.bits()) - 1);
        self.hears = 0;
        self.left = self.bits() * 2 + self.pause();
        self.choice = false;
        self.clock = self.polarity();
        if !self.is_late() {
            self.tx = self.shifts >> (self.bits() - 1) & 1 != 0;
        }
        self.turns = now + self.half;
    }

    pub fn next(&self) -> u64 {
        self.turns.min(self.silent)
    }

    pub fn look(&mut self, now: u64) {
        if self.silent <= now {
            self.silent = u64::MAX;
            self.raised |= 2;
        }
        if self.turns > now {
            return;
        }
        let at = self.turns;
        self.turns += self.half;
        let pause = self.pause();
        if self.left > pause {
            // An edge of the clock. The first of each bit is the one away from rest.
            let edge = self.bits() * 2 + pause - self.left;
            let is_first = edge % 2 == 0;
            self.clock = is_first != self.polarity();
            if is_first == self.is_late() {
                let bit = self.bits() - 1 - edge / 2;
                if self.is_late() {
                    self.tx = self.shifts >> bit & 1 != 0;
                } else if bit > 0 {
                    self.tx = self.shifts >> (bit - 1) & 1 != 0;
                }
            } else {
                let rx = if self.control[1] & 1 != 0 { self.tx } else { self.rx };
                self.hears = self.hears << 1 | u32::from(rx);
            }
            self.left -= 1;
            if self.left == pause {
                self.take(at);
            }
            return;
        }
        self.left -= 1;
        if self.is_late() && !self.out.is_empty() || self.left == 0 {
            self.left = 0;
            self.turns = u64::MAX;
            if self.out.is_empty() {
                self.choice = true;
            }
            self.begin(at);
        } else {
            self.choice = true;
        }
    }

    fn take(&mut self, now: u64) {
        if self.into.len() >= DEEP {
            self.raised |= 1;
        } else {
            self.into.push_back(self.hears as u16);
            self.silent = now + self.half.saturating_mul(64);
        }
    }

    fn all(&self) -> u32 {
        self.raised | u32::from(self.into.len() >= DEEP / 2) << 2 | u32::from(self.out.len() <= DEEP / 2) << 3
    }

    pub fn line(&self) -> bool {
        self.all() & self.listens != 0
    }

    pub fn wants(&self) -> [bool; 2] {
        [self.dma & 2 != 0 && self.is_on() && self.out.len() < DEEP, self.dma & 1 != 0 && !self.into.is_empty()]
    }

    pub fn read(&mut self, at: u32, quiet: &mut bool, now: u64) -> u32 {
        match at {
            0x00 | 0x04 => self.control[at as usize / 4],
            0x08 => {
                *quiet = false;
                let word = self.into.pop_front();
                self.raised &= !2;
                self.silent = if self.into.is_empty() { u64::MAX } else { now + self.half.saturating_mul(64) };
                word.unwrap_or(0).into()
            }
            0x0C => {
                u32::from(self.out.is_empty())
                    | u32::from(self.out.len() < DEEP) << 1
                    | u32::from(!self.into.is_empty()) << 2
                    | u32::from(self.into.len() >= DEEP) << 3
                    | u32::from(self.left > 0 || !self.out.is_empty()) << 4
            }
            0x10 => self.before,
            0x14 => self.listens,
            0x18 => self.all(),
            0x1C => self.all() & self.listens,
            0x24 => self.dma,
            0xFE0 => 0x22,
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
            0x00 => self.control[0] = value & 0xFFFF,
            0x04 => {
                self.control[1] = value & 15;
                if !self.is_on() {
                    (self.left, self.turns, self.choice) = (0, u64::MAX, true);
                }
            }
            0x08 if self.out.len() < DEEP => self.out.push_back(value as u16),
            0x10 => self.before = value & 0xFE,
            0x14 => self.listens = value & 15,
            0x20 => self.raised &= !(value & 3),
            0x24 => self.dma = value & 3,
            _ => {}
        }
        if matches!(at, 0x00 | 0x10) {
            self.set_hz(self.hz);
            if self.left == 0 {
                self.clock = self.polarity();
            }
        }
        self.begin(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever listens takes the data at the right edge, in all four ways.
    #[test]
    fn it_is_heard_in_all_modes() {
        for mode in 0..4u32 {
            let mut s = Spi::new(TICKS / 10.0);
            for (at, value) in [(0x10, 2), (0x00, 7 | mode << 6), (0x04, 2)] {
                s.write(at, value, 0);
            }
            let (polarity, late) = (mode & 1 != 0, mode & 2 != 0);
            for b in [0xA5, 0x3C, 0x01] {
                s.write(8, b, 0);
            }
            let (mut got, mut count, mut clock, mut now) = (0u32, 0, s.clock, 0);
            while s.turns != u64::MAX {
                now = s.next();
                s.look(now);
                if s.clock != clock {
                    clock = s.clock;
                    if (clock != polarity) != late {
                        got = got << 1 | u32::from(s.tx);
                        count += 1;
                    }
                }
                s.rx = !s.tx;
            }
            assert_eq!((got, count), (0xA5_3C01, 24), "mode {mode}");
            let halves = if late { 17 * 3 + 1 } else { 19 * 3 };
            assert!(now / 10 <= halves + 3, "{mode}: {now}");
            let back: Vec<u32> = (0..3).map(|_| s.read(8, &mut false, now)).collect();
            assert_eq!(s.read(0x0C, &mut false, now), 3);
            assert_eq!(back.len(), 3);
        }
    }
}
