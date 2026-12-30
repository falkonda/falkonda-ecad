//! Eight counters that make waves at two pins each, or count what comes in at the second one.

#[derive(Clone, Copy, Debug)]
struct Slice {
    control: u32,
    /// In sixteenths.
    divider: u32,
    level: u32,
    top: u32,
    /// Values that hold from the next round on.
    next_level: u32,
    next_top: u32,
    /// Steps since the start of its round, at a moment in sixteenths of a cycle after `at`.
    count: u32,
    down: bool,
    at: u64,
    rest: u64,
    rounds: u32,
}

const SLICE: Slice = Slice {
    control: 0,
    divider: 16,
    level: 0,
    top: 0xFFFF,
    next_level: 0,
    next_top: 0xFFFF,
    count: 0,
    down: false,
    at: 0,
    rest: 0,
    rounds: 0,
};

impl Slice {
    fn on(&self) -> bool {
        self.control & 1 != 0
    }

    fn is_centered(&self) -> bool {
        self.control & 2 != 0
    }

    /// 0 runs freely, the others look at the pin: while it is high, when it rises, when it falls.
    fn mode(&self) -> u32 {
        self.control >> 4 & 3
    }

    fn by(&self) -> u64 {
        u64::from(if self.divider >> 4 == 0 { 256 << 4 | self.divider & 15 } else { self.divider })
    }

    fn step(&mut self) {
        if self.is_centered() {
            // It goes up to the top and down again, and stays twice at both ends.
            if self.down {
                if self.count == 0 { self.down = false; self.wrap() } else { self.count -= 1 }
            } else if self.count >= self.top {
                self.down = true;
            } else {
                self.count += 1;
            }
        } else if self.count >= self.top {
            self.count = 0;
            self.wrap();
        } else {
            self.count = (self.count + 1) & 0xFFFF;
        }
    }

    fn wrap(&mut self) {
        (self.level, self.top) = (self.next_level, self.next_top);
        self.rounds += 1;
    }

    /// Steps until something changes that can be seen: a level is crossed, or the round is over.
    fn until_change(&self) -> u64 {
        let c = u64::from(self.count);
        let top = u64::from(self.top);
        let levels = [u64::from(self.level & 0xFFFF), u64::from(self.level >> 16)];
        if self.is_centered() && self.down {
            let crossed = levels.into_iter().filter(|l| *l > 0 && *l <= c).map(|l| c - l + 1);
            return crossed.min().unwrap_or(u64::MAX).min(c + 1);
        }
        let end = if c > top { 1 } else { top - c + 1 };
        levels.into_iter().filter(|l| *l > c && *l <= top).map(|l| l - c).min().unwrap_or(u64::MAX).min(end)
    }

    /// Goes on by many steps that change nothing in between.
    fn jump(&mut self, steps: u64) {
        let steps = steps as u32;
        if self.down { self.count -= steps } else { self.count += steps }
    }

    fn go_on(&mut self, mut steps: u64) {
        while steps > 0 {
            let quiet = (self.until_change() - 1).min(steps);
            if quiet > 0 {
                self.jump(quiet);
                steps -= quiet;
            } else {
                self.step();
                steps -= 1;
            }
        }
    }

    fn out(&self, channel: usize) -> bool {
        let level = self.level >> (16 * channel) & 0xFFFF;
        (self.count < level) != (self.control >> (2 + channel) & 1 != 0)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Pwm {
    slices: [Slice; 8],
    raised: u32,
    listens: u32,
    forced: u32,
    /// The level at the second pin of each.
    inputs: u8,
    /// Slices whose changes someone sees at once. The others are caught up with when they are asked.
    pub seen: u8,
    /// Ends of rounds that a transfer waits for.
    pub beats: [u32; 8],
    period: u64,
}

impl Pwm {
    pub fn new(period: u64) -> Pwm {
        Pwm { slices: [SLICE; 8], raised: 0, listens: 0, forced: 0, inputs: 0, seen: 0, beats: [0; 8], period }
    }

    fn catch(&mut self, k: usize, now: u64) {
        let s = &mut self.slices[k];
        let cycles = now.saturating_sub(s.at) / self.period;
        s.at += cycles * self.period;
        let runs = s.on() && (s.mode() == 0 || s.mode() == 1 && self.inputs >> k & 1 != 0);
        if !runs || cycles == 0 {
            return;
        }
        let all = s.rest + cycles * 16;
        s.rest = all % s.by();
        let steps = all / s.by();
        s.go_on(steps);
        self.count_rounds(k);
    }

    fn count_rounds(&mut self, k: usize) {
        let rounds = std::mem::take(&mut self.slices[k].rounds);
        if rounds > 0 {
            self.raised |= 1 << k;
            self.beats[k] = (self.beats[k] + rounds).min(1);
        }
    }

    pub fn catch_up(&mut self, now: u64) {
        (0..8).for_each(|k| self.catch(k, now));
    }

    pub fn set_period(&mut self, period: u64, now: u64) {
        self.catch_up(now);
        self.period = period;
        self.slices.iter_mut().for_each(|s| s.at = now);
    }

    pub fn next(&self) -> u64 {
        let mut next = u64::MAX;
        for (k, s) in self.slices.iter().enumerate() {
            let is_seen = (u32::from(self.seen) | self.listens & !self.raised) >> k & 1 != 0;
            let runs = s.on() && (s.mode() == 0 || s.mode() == 1 && self.inputs >> k & 1 != 0);
            if is_seen && runs {
                let left = s.until_change() * s.by() - s.rest;
                next = next.min(s.at + left.div_ceil(16) * self.period);
            }
        }
        next
    }

    /// Its second pin only listens.
    pub fn listens_at(&self, k: usize) -> bool {
        self.slices[k].mode() != 0
    }

    pub fn out(&self, k: usize, channel: usize) -> bool {
        self.slices[k].out(channel)
    }

    /// The level at the second pin of a slice is another.
    pub fn hear(&mut self, k: usize, level: bool, now: u64) {
        if self.inputs >> k & 1 == u8::from(level) {
            return;
        }
        self.catch(k, now);
        self.inputs ^= 1 << k;
        let s = &mut self.slices[k];
        if s.on() && (s.mode() == 2 && level || s.mode() == 3 && !level) {
            s.rest += 16;
            if s.rest >= s.by() {
                s.rest -= s.by();
                s.step();
                self.count_rounds(k);
            }
        }
    }

    pub fn line(&self) -> bool {
        self.raised & self.listens | self.forced != 0
    }

    pub fn read(&mut self, at: u32, now: u64, still: &mut u64) -> u32 {
        if at < 0xA0 {
            let k = at as usize / 0x14;
            self.catch(k, now);
            let s = &self.slices[k];
            return match at % 0x14 {
                0x00 => s.control,
                0x04 => s.divider,
                0x08 => {
                    if s.on() {
                        *still = (*still).min(s.at + (s.by() - s.rest).div_ceil(16) * self.period);
                    }
                    s.count
                }
                0x0C => s.next_level,
                _ => s.next_top,
            };
        }
        self.catch_up(now);
        match at {
            0xA0 => (0..8).fold(0, |all, k| all | (self.slices[k].control & 1) << k),
            0xA4 => {
                // A round may end without that anybody is told.
                *still = now;
                self.raised
            }
            0xA8 => self.listens,
            0xAC => self.forced,
            0xB0 => self.raised & self.listens | self.forced,
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64) {
        self.catch_up(now);
        if at < 0xA0 {
            let k = at as usize / 0x14;
            let s = &mut self.slices[k];
            match at % 0x14 {
                0x00 => {
                    s.control = value & 0x3F;
                    if value & 0x40 != 0 {
                        s.count = s.count.saturating_sub(1);
                    }
                    if value & 0x80 != 0 {
                        s.count += 1;
                    }
                }
                0x04 => s.divider = value & 0xFFF,
                0x08 => (s.count, s.rest) = (value & 0xFFFF, 0),
                0x0C => s.next_level = value,
                _ => s.next_top = value & 0xFFFF,
            }
            if !s.on() {
                // Nothing goes round, so new values hold at once.
                (s.level, s.top) = (s.next_level, s.next_top);
            }
            return;
        }
        match at {
            0xA0 => {
                for k in 0..8 {
                    self.slices[k].control = self.slices[k].control & !1 | value >> k & 1;
                }
            }
            0xA4 => self.raised &= !value,
            0xA8 => self.listens = value & 0xFF,
            0xAC => self.forced = value & 0xFF,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wave_changes_when_it_should() {
        let mut p = Pwm::new(10);
        p.seen = 1;
        p.write(0x10, 9, 0);
        p.write(0x0C, 3, 0);
        p.write(0x04, 2 << 4, 0);
        p.write(0x00, 1, 0);
        // Ten steps of two cycles, three of them high.
        let mut now = 0;
        let mut seen = Vec::new();
        for _ in 0..5 {
            now = p.next();
            p.catch_up(now);
            seen.push((now, p.out(0, 0)));
        }
        assert_eq!(seen, [(60, false), (200, true), (260, false), (400, true), (460, false)]);
        assert_eq!(p.read(0xA4, now, &mut 0), 1);
    }

    #[test]
    fn a_centered_wave_is_twice_as_long() {
        let mut p = Pwm::new(1);
        p.seen = 1;
        p.write(0x10, 9, 0);
        p.write(0x0C, 3, 0);
        p.write(0x00, 3, 0);
        let mut was = true;
        let mut seen = Vec::new();
        while seen.len() < 4 {
            let now = p.next();
            p.catch_up(now);
            if p.out(0, 0) != was {
                was = !was;
                seen.push(now);
            }
        }
        // High from 3 before to 3 behind the middle, every 20.
        assert_eq!(seen, [3, 17, 23, 37]);
    }

    #[test]
    fn it_counts_what_comes_in() {
        let mut p = Pwm::new(1);
        p.write(0x00, 1 | 2 << 4, 0);
        for k in 0..10 {
            p.hear(0, k % 2 == 0, k * 7);
        }
        assert_eq!(p.read(0x08, 100, &mut 0), 5);
    }
}
