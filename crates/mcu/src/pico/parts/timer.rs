//! Microseconds since the start with four alarms, the watchdog that gives them their beat, and the clock
//! with a date.

use crate::pico::{TICKS, period_of};

#[derive(Clone, Debug)]
pub(super) struct Timer {
    /// The count at a moment, and how long each of its steps lasts. It stands still without a step.
    count: u64,
    at: u64,
    step: Option<u64>,
    write_low: u32,
    held_high: [u32; 2],
    alarms: [u32; 4],
    armed: u32,
    raised: u32,
    listens: u32,
    forced: u32,
    paused: bool,
}

impl Timer {
    pub fn new(now: u64, step: Option<u64>) -> Timer {
        Timer {
            count: 0,
            at: now,
            step,
            write_low: 0,
            held_high: [0; 2],
            alarms: [0; 4],
            armed: 0,
            raised: 0,
            listens: 0,
            forced: 0,
            paused: false,
        }
    }

    pub fn now(&self, now: u64) -> u64 {
        match self.step.filter(|_| !self.paused) {
            Some(step) => self.count.wrapping_add(now.saturating_sub(self.at) / step),
            None => self.count,
        }
    }

    /// When it goes on by one.
    fn turns(&self, now: u64) -> u64 {
        match self.step.filter(|_| !self.paused) {
            Some(step) => self.at + (now.saturating_sub(self.at) / step + 1) * step,
            None => u64::MAX,
        }
    }

    pub fn set_step(&mut self, step: Option<u64>, now: u64) {
        if step != self.step {
            self.count = self.now(now);
            (self.at, self.step) = (now, step);
        }
    }

    /// When an alarm rings.
    fn rings(&self, k: usize) -> u64 {
        match self.step.filter(|_| self.armed >> k & 1 != 0 && !self.paused) {
            Some(step) => {
                let left = self.alarms[k].wrapping_sub(self.count as u32);
                // One that is for this very count waits for a whole round.
                self.at + (if left == 0 { 1 << 32 } else { u64::from(left) }) * step
            }
            None => u64::MAX,
        }
    }

    pub fn next(&self) -> u64 {
        if self.armed == 0 { u64::MAX } else { (0..4).map(|k| self.rings(k)).min().unwrap_or(u64::MAX) }
    }

    pub fn look(&mut self, now: u64) {
        for k in 0..4 {
            if self.rings(k) <= now {
                self.armed &= !(1 << k);
                self.raised |= 1 << k;
            }
        }
    }

    pub fn lines(&self) -> u32 {
        (self.raised | self.forced) & if self.forced != 0 { self.listens | self.forced } else { self.listens }
    }

    pub fn read(&mut self, at: u32, which: usize, now: u64, still: &mut u64) -> u32 {
        let time = self.now(now);
        if matches!(at, 0x08 | 0x0C | 0x24 | 0x28) {
            *still = (*still).min(self.turns(now));
        }
        match at {
            0x08 => self.held_high[which],
            0x0C => {
                self.held_high[which] = (time >> 32) as u32;
                time as u32
            }
            0x10..=0x1C => self.alarms[(at as usize - 0x10) / 4],
            0x20 => self.armed,
            0x24 => (time >> 32) as u32,
            0x28 => time as u32,
            0x2C => 7,
            0x30 => self.paused.into(),
            0x34 => self.raised,
            0x38 => self.listens,
            0x3C => self.forced,
            0x40 => self.lines(),
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64) {
        // Alarms count from the last change of the time on.
        let time = self.now(now);
        if let Some(step) = self.step.filter(|_| !self.paused) {
            self.at += (now.saturating_sub(self.at) / step) * step;
            self.count = time;
        }
        match at {
            0x00 => self.count = u64::from(value) << 32 | u64::from(self.write_low),
            0x04 => self.write_low = value,
            0x10..=0x1C => {
                let k = (at as usize - 0x10) / 4;
                self.alarms[k] = value;
                self.armed |= 1 << k;
            }
            0x20 => self.armed &= !value,
            0x30 => {
                self.paused = value & 1 != 0;
                self.at = now;
            }
            0x34 => self.raised &= !value,
            0x38 => self.listens = value & 15,
            0x3C => self.forced = value & 15,
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Guard {
    control: u32,
    load: u32,
    /// Why the chip began again: the time ran out, or the program wanted it.
    pub reason: u32,
    pub scratch: [u32; 8],
    pub tick: u32,
    /// When it bites, and what its count was at a moment.
    bites: Option<u64>,
    /// The length of a tick, if it has any.
    pub step: Option<u64>,
}

impl Default for Guard {
    fn default() -> Guard {
        Guard { control: 7 << 24, load: 0, reason: 0, scratch: [0; 8], tick: 1 << 9, bites: None, step: None }
    }
}

impl Guard {
    /// The length of the tick, from the clock that it divides.
    pub fn see(&mut self, hz: f64) {
        let by = self.tick & 0x1FF;
        self.step = (self.tick >> 9 & 1 != 0 && by > 0 && hz > 0.0).then(|| (TICKS * f64::from(by) / hz).round() as u64);
    }

    /// Each tick takes two from the count, a known fault of the chip.
    fn left(&self, now: u64) -> u32 {
        match (self.bites, self.step) {
            (Some(at), Some(step)) => (at.saturating_sub(now) * 2 / step) as u32,
            _ => self.load,
        }
    }

    fn start(&mut self, now: u64) {
        let runs = self.control >> 30 & 1 != 0;
        self.bites = self.step.filter(|_| runs).map(|s| now + u64::from(self.load) * s / 2);
    }

    pub fn next(&self) -> u64 {
        self.bites.unwrap_or(u64::MAX)
    }

    pub fn read(&self, at: u32, now: u64) -> u32 {
        match at {
            0x00 => self.control | self.left(now) & 0xFF_FFFF,
            0x08 => self.reason,
            0x0C..0x2C => self.scratch[(at as usize - 0x0C) / 4],
            0x2C => self.tick & 0x3FF | (self.tick & 1 << 9) << 1,
            _ => 0,
        }
    }

    /// Whether it wants everything to begin again now.
    pub fn write(&mut self, at: u32, value: u32, now: u64) -> bool {
        match at {
            0x00 => {
                let was = self.control;
                self.control = value & 0x4700_0000;
                if (was ^ self.control) >> 30 & 1 != 0 {
                    self.start(now);
                }
                return value >> 31 != 0;
            }
            0x04 => {
                self.load = value & 0xFF_FFFF;
                self.start(now);
            }
            0x0C..0x2C => self.scratch[(at as usize - 0x0C) / 4] = value,
            0x2C => self.tick = value & 0x3FF,
            _ => {}
        }
        false
    }

    pub fn begin_again(&mut self, by_program: bool) {
        let scratch = self.scratch;
        *self = Guard { scratch, reason: if by_program { 2 } else { 1 }, ..Guard::default() };
    }
}

/// The clock with a date.
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Calendar {
    divider: u32,
    setup: [u32; 2],
    control: u32,
    match_on: [u32; 2],
    /// Seconds since the start of a year that begins it, at a moment.
    date: [u32; 3],
    clock: [u32; 3],
    since: u64,
    step: Option<u64>,
    listens: u32,
    forced: u32,
    is_match: bool,
    held: u32,
}

impl Calendar {
    pub fn see(&mut self, hz: f64, now: u64) {
        let step = (hz > 0.0).then(|| period_of(hz) * u64::from(self.divider + 1));
        if step != self.step {
            self.catch_up(now);
            (self.step, self.since) = (step, now);
        }
    }

    fn runs(&self) -> bool {
        self.control & 1 != 0
    }

    fn days(&self) -> u32 {
        let [y, m, _] = self.date;
        match m {
            2 if y % 4 == 0 && self.control >> 8 & 1 == 0 => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    fn weekday(&self) -> u32 {
        self.held >> 24 & 7
    }

    fn tick(&mut self) {
        for (k, most) in [(2, 60), (1, 60), (0, 24)] {
            self.clock[k] += 1;
            if self.clock[k] < most {
                return self.compare();
            }
            self.clock[k] = 0;
        }
        self.held = (self.weekday() + 1) % 7 << 24;
        self.date[2] += 1;
        if self.date[2] > self.days() {
            self.date[2] = 1;
            self.date[1] += 1;
            if self.date[1] > 12 {
                (self.date[1], self.date[0]) = (1, self.date[0] + 1);
            }
        }
        self.compare();
    }

    fn compare(&mut self) {
        let [a, b] = self.match_on;
        let [y, m, d] = self.date;
        let [h, min, s] = self.clock;
        let same = |on: bool, want: u32, have: u32| !on || want == have;
        let bit = |w: u32, k: u32| w >> k & 1 != 0;
        self.is_match = bit(a, 28)
            && same(bit(a, 26), a >> 12 & 0xFFF, y)
            && same(bit(a, 25), a >> 8 & 15, m)
            && same(bit(a, 24), a & 31, d)
            && same(bit(b, 31), b >> 24 & 7, self.weekday())
            && same(bit(b, 30), b >> 16 & 31, h)
            && same(bit(b, 29), b >> 8 & 63, min)
            && same(bit(b, 28), b & 63, s);
    }

    fn catch_up(&mut self, now: u64) {
        let Some(step) = self.step.filter(|_| self.runs()) else {
            self.since = now;
            return;
        };
        while self.since + step <= now {
            self.since += step;
            self.tick();
        }
    }

    pub fn next(&self) -> u64 {
        let wants = self.listens & 1 != 0 && self.match_on[0] >> 28 & 1 != 0;
        match self.step {
            Some(step) if wants && self.runs() => self.since + step,
            _ => u64::MAX,
        }
    }

    pub fn look(&mut self, now: u64) {
        self.catch_up(now);
    }

    pub fn line(&self) -> bool {
        (self.is_match || self.forced & 1 != 0) && self.listens & 1 != 0
    }

    pub fn read(&mut self, at: u32, now: u64, still: &mut u64) -> u32 {
        self.catch_up(now);
        if let Some(step) = self.step {
            *still = (*still).min(self.since + step);
        }
        let [y, m, d] = self.date;
        let [h, min, s] = self.clock;
        match at {
            0x00 => self.divider,
            0x04 | 0x08 => self.setup[at as usize / 4 - 1],
            0x0C => self.control & 0x101 | (self.control & 1) << 1,
            0x10 => self.match_on[0] | (self.match_on[0] >> 28 & 1) << 29,
            0x14 => self.match_on[1],
            0x18 => y << 12 | m << 8 | d,
            0x1C => self.weekday() << 24 | h << 16 | min << 8 | s,
            0x20 => self.is_match.into(),
            0x24 => self.listens,
            0x28 => self.forced,
            0x2C => self.line().into(),
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, hz: f64, now: u64) {
        self.catch_up(now);
        match at {
            0x00 => {
                self.divider = value & 0xFFFF;
                self.see(hz, now);
            }
            0x04 | 0x08 => self.setup[at as usize / 4 - 1] = value,
            0x0C => {
                self.control = value & 0x101;
                if value & 1 << 4 != 0 {
                    let [a, b] = self.setup;
                    self.date = [a >> 12 & 0xFFF, a >> 8 & 15, a & 31];
                    self.clock = [b >> 16 & 31, b >> 8 & 63, b & 63];
                    self.held = b & 7 << 24;
                    self.since = now;
                }
            }
            0x10 => {
                self.match_on[0] = value & 0x1F0F_FFFF | value & 0x00F0_0000;
                self.compare();
            }
            0x14 => {
                self.match_on[1] = value;
                self.compare();
            }
            0x24 => self.listens = value & 1,
            0x28 => self.forced = value & 1,
            _ => {}
        }
    }
}
