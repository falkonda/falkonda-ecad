//! Moves words by itself, on twelve ways, each at the pace of a part or as quickly as it goes.

use crate::pico::World;
use crate::pico::cpu::Size;

/// Ways.
const WAYS: usize = 12;
/// Without a pace, so many words are moved at once and take their time together.
const AT_ONCE: u32 = 32;

mod bit {
    pub const ON: u32 = 1;
    pub const FIRST: u32 = 1 << 1;
    pub const READ_ON: u32 = 1 << 4;
    pub const WRITE_ON: u32 = 1 << 5;
    pub const RING_WRITES: u32 = 1 << 10;
    pub const QUIET: u32 = 1 << 21;
    pub const SWAP: u32 = 1 << 22;
    pub const SNIFF: u32 = 1 << 23;
    pub const BUSY: u32 = 1 << 24;
}

#[derive(Clone, Copy, Default, Debug)]
struct Way {
    from: u32,
    to: u32,
    /// Those that are left, and how many the next round has.
    left: u32,
    reload: u32,
    control: u32,
}

impl Way {
    fn is_busy(&self) -> bool {
        self.control & bit::BUSY != 0
    }

    fn pace(&self) -> usize {
        (self.control >> 15 & 63) as usize
    }

    fn step(&mut self, reads: bool) {
        let bytes = 1 << (self.control >> 2 & 3).min(2);
        let is_ring = (self.control & bit::RING_WRITES == 0) == reads;
        let size = self.control >> 6 & 15;
        let (at, moves) = if reads {
            (&mut self.from, self.control & bit::READ_ON != 0)
        } else {
            (&mut self.to, self.control & bit::WRITE_ON != 0)
        };
        if moves {
            let next = at.wrapping_add(bytes);
            let mask = if is_ring && size > 0 { (1 << size) - 1 } else { !0 };
            *at = *at & !mask | next & mask;
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::pico) struct Dma {
    ways: [Way; WAYS],
    raised: u32,
    listens: [u32; 2],
    forced: [u32; 2],
    timers: [u32; 4],
    /// What is left over at each of the timers, and whether each has a beat that nobody took.
    rests: [u32; 4],
    beats: u32,
    beat_at: u64,
    sniff: u32,
    sum: u32,
    last: usize,
    /// When it is done with what it did last.
    free: u64,
    /// When it goes on, as far as is known.
    pub next: u64,
}

impl Dma {
    pub fn new() -> Dma {
        let mut ways = [Way::default(); WAYS];
        for (k, way) in ways.iter_mut().enumerate() {
            way.control = (k as u32) << 11;
        }
        Dma {
            ways,
            raised: 0,
            listens: [0; 2],
            forced: [0; 2],
            timers: [0; 4],
            rests: [0; 4],
            beats: 0,
            beat_at: 0,
            sniff: 0,
            sum: 0,
            last: 0,
            free: 0,
            next: u64::MAX,
        }
    }

    pub fn is_used(&self) -> bool {
        self.ways.iter().any(Way::is_busy)
    }

    pub fn line(&self, k: usize) -> bool {
        self.raised & self.listens[k] | self.forced[k] != 0
    }

    /// The way that goes next, if one can.
    fn choose(&self, asks: u64) -> Option<usize> {
        let asks = asks | 1 << 63 | u64::from(self.beats) << 59;
        let can = |k: &usize| {
            let w = &self.ways[*k];
            w.is_busy() && w.control & bit::ON != 0 && asks >> w.pace() & 1 != 0
        };
        let round = || (1..=WAYS).map(|k| (self.last + k) % WAYS).filter(can);
        round().find(|k| self.ways[*k].control & bit::FIRST != 0).or_else(|| round().next())
    }

    fn timer_is_used(&self) -> bool {
        self.ways.iter().any(|w| w.is_busy() && (59..63).contains(&w.pace()))
    }

    /// Looks when it goes on, with those that ask for something.
    pub fn see(&mut self, asks: u64, now: u64, period: u64) {
        self.next = match self.choose(asks) {
            Some(_) => self.free.max(now),
            None if self.timer_is_used() => self.beat_at.max(now) + self.until_beat() * period,
            None => u64::MAX,
        };
    }

    /// Cycles until one of the timers has a beat.
    fn until_beat(&self) -> u64 {
        let used = |k: usize| self.ways.iter().any(|w| w.is_busy() && w.pace() == 59 + k);
        let one = |k: usize| {
            let (x, y) = (self.timers[k] >> 16, self.timers[k] & 0xFFFF);
            if x == 0 || y == 0 { u64::MAX >> 40 } else { u64::from((y - self.rests[k].min(y - 1)).div_ceil(x)) }
        };
        (0..4).filter(|k| used(*k)).map(one).min().unwrap_or(1)
    }

    fn beat(&mut self, now: u64, period: u64) {
        let cycles = now.saturating_sub(self.beat_at) / period;
        self.beat_at += cycles * period;
        for k in 0..4 {
            let (x, y) = (u64::from(self.timers[k] >> 16), u64::from(self.timers[k] & 0xFFFF));
            if x > 0 && y > 0 {
                let all = u64::from(self.rests[k]) + cycles * x;
                self.rests[k] = (all % y) as u32;
                if all >= y {
                    self.beats |= 1 << k;
                }
            }
        }
    }

    fn start(&mut self, k: usize) {
        let w = &mut self.ways[k];
        if w.control & bit::ON != 0 && !w.is_busy() {
            w.left = w.reload;
            w.control |= bit::BUSY;
            if w.left == 0 {
                self.end(k);
            }
        }
    }

    fn end(&mut self, k: usize) {
        let w = &mut self.ways[k];
        w.control &= !bit::BUSY;
        if w.control & bit::QUIET == 0 {
            self.raised |= 1 << k;
        }
        let then = (w.control >> 11 & 15) as usize;
        if then != k && then < WAYS {
            self.start(then);
        }
    }

    fn smell(&mut self, k: usize, value: u32, size: Size) {
        let s = self.sniff;
        if s & 1 == 0 || (s >> 1 & 15) as usize != k {
            return;
        }
        let bytes = match size {
            Size::Byte => 1,
            Size::Half => 2,
            Size::Word => 4,
        };
        let value = if s >> 9 & 1 != 0 { value.swap_bytes() >> (32 - bytes * 8) } else { value };
        let kind = s >> 5 & 15;
        for i in 0..bytes {
            let byte = value >> (8 * i) & 0xFF;
            match kind {
                0 | 1 => {
                    let byte = if kind == 1 { byte.reverse_bits() >> 24 } else { byte };
                    self.sum ^= byte << 24;
                    for _ in 0..8 {
                        self.sum = self.sum << 1 ^ if self.sum >> 31 != 0 { 0x04C1_1DB7 } else { 0 };
                    }
                }
                2 | 3 => {
                    let byte = if kind == 3 { byte.reverse_bits() >> 24 } else { byte };
                    self.sum = (self.sum ^ byte << 8) & 0xFFFF;
                    for _ in 0..8 {
                        self.sum = (self.sum << 1 ^ if self.sum >> 15 & 1 != 0 { 0x1021 } else { 0 }) & 0xFFFF;
                    }
                }
                14 => self.sum ^= byte.count_ones() & 1,
                15 if i == 0 => self.sum = self.sum.wrapping_add(value),
                _ => {}
            }
        }
    }

    fn shown_sum(&self) -> u32 {
        let out = if self.sniff >> 10 & 1 != 0 { self.sum.reverse_bits() } else { self.sum };
        if self.sniff >> 11 & 1 != 0 { !out } else { out }
    }

    pub fn read(&self, at: u32) -> u32 {
        if at < 0x300 {
            let w = &self.ways[at as usize / 0x40];
            // The same four in another order, each time with another one last.
            let which = [0, 1, 2, 3, 3, 0, 1, 2, 3, 2, 0, 1, 3, 1, 2, 0][(at as usize >> 2) & 15];
            return match which {
                0 => w.from,
                1 => w.to,
                2 => w.left,
                _ => w.control,
            };
        }
        match at {
            0x400 => self.raised,
            0x404 | 0x414 => self.listens[usize::from(at == 0x414)],
            0x408 | 0x418 => self.forced[usize::from(at == 0x418)],
            0x40C | 0x41C => {
                let k = usize::from(at == 0x41C);
                self.raised & self.listens[k] | self.forced[k]
            }
            0x420..0x430 => self.timers[(at as usize - 0x420) / 4],
            0x434 => self.sniff,
            0x438 => self.shown_sum(),
            0x448 => WAYS as u32,
            0x800..0xB00 if at & 0x3F == 4 => self.ways[(at as usize - 0x800) / 0x40].reload,
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64) {
        if at < 0x300 {
            let k = at as usize / 0x40;
            let which = [0, 1, 2, 3, 3, 0, 1, 2, 3, 2, 0, 1, 3, 1, 2, 0][(at as usize >> 2) & 15];
            let w = &mut self.ways[k];
            match which {
                0 => w.from = value,
                1 => w.to = value,
                2 => w.reload = value,
                _ => w.control = w.control & bit::BUSY | value & 0xFF_FFFF,
            }
            // The last of each four starts it, but for a zero.
            if at & 15 == 12 && (value != 0 || which == 3) {
                if !self.is_used() {
                    self.free = now;
                }
                self.start(k);
            }
            return;
        }
        match at {
            0x400 | 0x40C | 0x41C => self.raised &= !value,
            0x404 | 0x414 => self.listens[usize::from(at == 0x414)] = value & 0xFFF,
            0x408 | 0x418 => self.forced[usize::from(at == 0x418)] = value & 0xFFF,
            0x420..0x430 => {
                self.timers[(at as usize - 0x420) / 4] = value;
                self.beat_at = now;
            }
            0x430 => (0..WAYS).filter(|k| value >> k & 1 != 0).for_each(|k| self.start(k)),
            0x434 => self.sniff = value & 0xFFF,
            0x438 => self.sum = value,
            0x444 => {
                for k in (0..WAYS).filter(|k| value >> k & 1 != 0) {
                    self.ways[k].control &= !bit::BUSY;
                    self.ways[k].left = 0;
                }
            }
            _ => {}
        }
    }
}

/// Moves the next words.
pub(in crate::pico) fn go_on(w: &mut World, now: u64) {
    let period = w.parts.period;
    if w.parts.dma.timer_is_used() {
        w.parts.dma.beat(now, period);
    }
    let asks = w.parts.asks();
    let Some(k) = w.parts.dma.choose(asks) else { return };
    w.parts.dma.last = k;
    let way = w.parts.dma.ways[k];
    let size = [Size::Byte, Size::Half, Size::Word, Size::Word][(way.control >> 2 & 3) as usize];
    let pace = way.pace();
    if (59..63).contains(&pace) {
        w.parts.dma.beats &= !(1 << (pace - 59));
    }
    let count = if pace == 63 { way.left.min(AT_ONCE) } else { 1 };
    for i in 0..count {
        let at = w.parts.dma.ways[k];
        let value = w.fetch(at.from, size, now);
        let value = match size {
            _ if at.control & bit::SWAP == 0 => value,
            Size::Byte => value,
            Size::Half => value.swap_bytes() >> 16,
            Size::Word => value.swap_bytes(),
        };
        if at.control & bit::SNIFF != 0 {
            w.parts.dma.smell(k, value, size);
        }
        let way = &mut w.parts.dma.ways[k];
        way.step(true);
        way.step(false);
        way.left -= 1;
        // At its own moment, for a part that it goes to.
        w.place(at.to, size, value, now + u64::from(i) * period);
        if pace < 63 {
            w.parts.taken(pace);
        }
        if !w.parts.dma.ways[k].is_busy() {
            break;
        }
    }
    let d = &mut w.parts.dma;
    d.free = now + u64::from(count) * period;
    if d.ways[k].is_busy() && d.ways[k].left == 0 {
        d.end(k);
    }
}
