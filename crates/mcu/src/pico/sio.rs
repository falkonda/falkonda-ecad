//! What sits right at both processors: pins, the mailboxes between them, locks, dividers and interpolators.

use std::collections::VecDeque;

/// One way between the processors holds so many words.
const DEEP: usize = 8;
/// Cycles of a division.
const DIVIDES: u64 = 8;

#[derive(Clone, Copy, Default, Debug)]
struct Divider {
    a: u32,
    b: u32,
    signed: bool,
    quotient: u32,
    rest: u32,
    ready: u64,
    is_dirty: bool,
}

impl Divider {
    fn begin(&mut self, at: u64) {
        (self.quotient, self.rest) = match (self.signed, self.b) {
            // As the circuit does it: nothing goes in most often.
            (true, 0) => (if (self.a as i32) < 0 { 1 } else { !0 }, self.a),
            (false, 0) => (!0, self.a),
            (true, _) => {
                let (a, b) = (self.a as i32, self.b as i32);
                (a.wrapping_div(b) as u32, a.wrapping_rem(b) as u32)
            }
            _ => (self.a / self.b, self.a % self.b),
        };
        (self.ready, self.is_dirty) = (at, true);
    }
}

#[derive(Clone, Copy, Default, Debug)]
struct Lanes {
    sum: [u32; 2],
    base: [u32; 3],
    control: [u32; 2],
}

/// What both lanes give, and what lies over their masks.
struct Out {
    lanes: [u32; 2],
    full: u32,
    raw: [u32; 2],
    over: [bool; 2],
}

impl Lanes {
    /// `is_first` can blend, the other one can clamp.
    fn out(&self, is_first: bool) -> Out {
        let c = self.control;
        let bit = |lane: usize, k: u32| c[lane] >> k & 1 != 0;
        let mut raw = [0; 2];
        let mut whole = [0; 2];
        let mut over = [false; 2];
        for lane in 0..2 {
            let from = self.sum[if bit(lane, 16) { 1 - lane } else { lane }];
            let shifted = from >> (c[lane] & 31);
            let (low, high) = (c[lane] >> 5 & 31, c[lane] >> 10 & 31);
            let up_to = !0u32 >> (31 - high);
            let mut value = shifted & up_to & !0u32 << low;
            over[lane] = shifted & !up_to != 0;
            if bit(lane, 15) && value >> high & 1 != 0 {
                value |= !up_to;
            }
            raw[lane] = value;
            whole[lane] = if bit(lane, 18) { from } else { value };
        }
        let mut lanes = [0, 1].map(|k| self.base[k].wrapping_add(whole[k]));
        let mut full = self.base[2].wrapping_add(raw[0]).wrapping_add(raw[1]);
        if is_first && bit(0, 21) {
            let part = raw[1] & 0xFF;
            let [a, b] = [self.base[0], self.base[1]];
            let mix = if bit(1, 15) {
                let (a, b) = (i64::from(a as i32), i64::from(b as i32));
                (a + ((b - a) * i64::from(part) >> 8)) as u32
            } else {
                let (a, b) = (i64::from(a), i64::from(b));
                (a + ((b - a) * i64::from(part) >> 8)) as u32
            };
            lanes = [part, mix];
            full = self.base[2].wrapping_add(raw[0]);
        } else if !is_first && bit(0, 22) {
            let [a, b] = [self.base[0], self.base[1]];
            lanes[0] = if bit(0, 15) {
                (raw[0] as i32).max(a as i32).min(b as i32) as u32
            } else {
                raw[0].max(a).min(b)
            };
        }
        Out { lanes, full, raw, over }
    }

    fn read(&mut self, at: u32, is_first: bool) -> u32 {
        let out = self.out(is_first);
        let forced = |lane: usize| out.lanes[lane] | (self.control[lane] >> 19 & 3) << 28;
        let value = match at {
            0x00 | 0x04 => self.sum[at as usize / 4],
            0x08..=0x10 => self.base[at as usize / 4 - 2],
            0x14 | 0x20 => forced(0),
            0x18 | 0x24 => forced(1),
            0x1C | 0x28 => out.full,
            0x2C => {
                let [a, b] = out.over;
                self.control[0] & 0x7F_FFFF | u32::from(a) << 23 | u32::from(b) << 24 | u32::from(a | b) << 25
            }
            0x30 => self.control[1],
            0x34 | 0x38 => out.raw[(at as usize - 0x34) / 4],
            _ => 0,
        };
        if matches!(at, 0x14..=0x1C) {
            let new = [0, 1].map(|k| out.lanes[if self.control[k] >> 17 & 1 != 0 { 1 - k } else { k }]);
            self.sum = new;
        }
        value
    }

    fn write(&mut self, at: u32, value: u32) {
        match at {
            0x00 | 0x04 => self.sum[at as usize / 4] = value,
            0x08..=0x10 => self.base[at as usize / 4 - 2] = value,
            0x2C => self.control[0] = value & 0x7F_FFFF,
            0x30 => self.control[1] = value & 0x1F_FFFF,
            0x34 | 0x38 => {
                let k = (at as usize - 0x34) / 4;
                self.sum[k] = self.sum[k].wrapping_add(value & 0xFF_FFFF);
            }
            0x3C => {
                for k in 0..2 {
                    let half = (value >> (16 * k)) as u16;
                    let signed = self.control[k] >> 15 & 1 != 0;
                    self.base[k] = if signed { half as i16 as u32 } else { half.into() };
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Sio {
    /// What the pins get, and which of them it drives. Those of the flash come second.
    pub out: [u32; 2],
    pub drives: [u32; 2],
    /// Words on their way to each processor.
    pub mail: [VecDeque<u32>; 2],
    /// Written while it was full, read while it was empty.
    lost: [[bool; 2]; 2],
    locks: u32,
    dividers: [Divider; 2],
    lanes: [[Lanes; 2]; 2],
}

/// What an access changed that others have to know of.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) struct Changed {
    pub pins: bool,
    pub mail: bool,
}

impl Sio {
    /// Whether a processor is told about its mail.
    pub fn line(&self, which: usize) -> bool {
        !self.mail[which].is_empty() || self.lost[which][0] || self.lost[which][1]
    }

    /// Gives the value and whether reading changed something.
    pub fn read(&mut self, at: u32, which: usize, now: u64, still: &mut u64) -> (u32, Changed, bool) {
        let mut changed = Changed::default();
        let mut quiet = true;
        let value = match at {
            0x000 => which as u32,
            0x010..=0x01C => self.out[0],
            0x020..=0x02C => self.drives[0],
            0x030..=0x03C => self.out[1],
            0x040..=0x04C => self.drives[1],
            0x050 => {
                let [over, under] = self.lost[which];
                u32::from(!self.mail[which].is_empty())
                    | u32::from(self.mail[1 - which].len() < DEEP) << 1
                    | u32::from(over) << 2
                    | u32::from(under) << 3
            }
            0x058 => {
                (quiet, changed.mail) = (false, true);
                let word = self.mail[which].pop_front();
                self.lost[which][1] |= word.is_none();
                word.unwrap_or(0)
            }
            0x05C => self.locks,
            0x060 | 0x068 => self.dividers[which].a,
            0x064 | 0x06C => self.dividers[which].b,
            0x070 => {
                quiet = false;
                self.dividers[which].is_dirty = false;
                self.dividers[which].quotient
            }
            0x074 => self.dividers[which].rest,
            0x078 => {
                let d = &self.dividers[which];
                if d.ready > now {
                    *still = (*still).min(d.ready);
                }
                u32::from(d.ready <= now) | u32::from(d.is_dirty) << 1
            }
            0x080..0x100 => {
                let k = (at >> 6 & 1) as usize;
                quiet = !matches!(at & 0x3F, 0x14..=0x1C);
                self.lanes[which][k].read(at & 0x3F, k == 0)
            }
            0x100..0x180 => {
                let bit = 1 << ((at >> 2) & 31);
                let was = self.locks & bit != 0;
                self.locks |= bit;
                quiet = was;
                if was { 0 } else { bit }
            }
            _ => 0,
        };
        (value, changed, quiet)
    }

    pub fn write(&mut self, at: u32, value: u32, which: usize, now: u64, period: u64) -> Changed {
        let mut changed = Changed::default();
        match at {
            0x010..0x050 => {
                let place = ((at - 0x10) >> 5) as usize;
                let mask = if place == 0 { 0x3FFF_FFFF } else { 0x3F };
                let word = if at & 0x10 != 0 { &mut self.out[place] } else { &mut self.drives[place] };
                let new = match at >> 2 & 3 {
                    0 => value,
                    1 => *word | value,
                    2 => *word & !value,
                    _ => *word ^ value,
                };
                changed.pins = *word != new & mask;
                *word = new & mask;
            }
            0x050 => {
                self.lost[which] = [self.lost[which][0] && value & 4 == 0, self.lost[which][1] && value & 8 == 0];
                changed.mail = true;
            }
            0x054 => {
                changed.mail = true;
                if self.mail[1 - which].len() < DEEP {
                    self.mail[1 - which].push_back(value);
                } else {
                    self.lost[which][0] = true;
                }
            }
            0x060..=0x06C => {
                let d = &mut self.dividers[which];
                d.signed = at & 8 != 0;
                if at & 4 == 0 { d.a = value } else { d.b = value }
                d.begin(now + DIVIDES * period);
            }
            0x070 | 0x074 => {
                let d = &mut self.dividers[which];
                if at == 0x070 { d.quotient = value } else { d.rest = value }
                (d.ready, d.is_dirty) = (now, true);
            }
            0x080..0x100 => self.lanes[which][(at >> 6 & 1) as usize].write(at & 0x3F, value),
            0x100..0x180 => self.locks &= !(1 << ((at >> 2) & 31)),
            _ => {}
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(s: &mut Sio, at: u32) -> u32 {
        s.read(at, 0, 1000, &mut 0).0
    }

    #[test]
    fn it_divides() {
        let mut s = Sio::default();
        for (signed, a, b, quotient, rest) in [
            (0, 17u32, 5u32, 3u32, 2u32),
            (8, -17i32 as u32, 5, -3i32 as u32, -2i32 as u32),
            (8, 1 << 31, !0, 1 << 31, 0),
            (0, 7, 0, !0, 7),
            (8, -7i32 as u32, 0, 1, -7i32 as u32),
        ] {
            s.write(0x60 + signed, a, 0, 0, 10);
            s.write(0x64 + signed, b, 0, 0, 10);
            assert_eq!((asks(&mut s, 0x74), asks(&mut s, 0x70)), (rest, quotient), "{a:x} by {b:x}");
        }
        s.write(0x60, 1, 0, 990, 10);
        assert_eq!(asks(&mut s, 0x78), 2);
    }

    #[test]
    fn lanes_do_what_the_sheet_says() {
        let mut s = Sio::default();
        // The example of section 2.3.1.7.
        s.write(0x80, 0xDEAD_BEEF, 0, 0, 1);
        s.write(0xAC, 8 | 4 << 5 | 7 << 10 | 1 << 15, 0, 0, 1);
        assert_eq!(asks(&mut s, 0xB4), 0xFFFF_FFB0);
        // Halfway between 500 and 1000.
        s.write(0xAC, 1 << 21 | 31 << 10, 0, 0, 1);
        s.write(0xB0, 31 << 10, 0, 0, 1);
        s.write(0x88, 500, 0, 0, 1);
        s.write(0x8C, 1000, 0, 0, 1);
        s.write(0x84, 128, 0, 0, 1);
        assert_eq!(asks(&mut s, 0xA4), 750);
        // Clamped to 0 to 255, with a shift by two.
        s.write(0xEC, 2 | 29 << 10 | 1 << 15 | 1 << 22, 0, 0, 1);
        s.write(0xCC, 255, 0, 0, 1);
        for (value, out) in [(-1024i32, 0), (512, 128), (4096, 255)] {
            s.write(0xC0, value as u32, 0, 0, 1);
            assert_eq!(asks(&mut s, 0xE0), out);
        }
    }

    #[test]
    fn a_lock_belongs_to_the_first() {
        let mut s = Sio::default();
        assert_eq!((asks(&mut s, 0x10C), asks(&mut s, 0x10C)), (8, 0));
        s.write(0x10C, 0, 1, 0, 1);
        assert_eq!(asks(&mut s, 0x10C), 8);
    }
}
