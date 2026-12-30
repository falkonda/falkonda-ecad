//! The pins: who drives each of them, what they hear, and the interrupts that they give.

use crate::Pin;

/// Pins of the chip, and behind them the six that go to the flash.
pub(super) const PINS: usize = 30;
const ALL: u32 = (1 << PINS) - 1;

/// Functions, by the numbers that a program gives them.
pub(super) const SPI: usize = 1;
pub(super) const UART: usize = 2;
pub(super) const I2C: usize = 3;
pub(super) const PWM: usize = 4;
pub(super) const SIO: usize = 5;
pub(super) const PIO0: usize = 6;
pub(super) const CLOCK: usize = 8;

/// What a part that sits behind pins drives, a bit for each pin.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) struct Wants {
    pub out: u32,
    pub drives: u32,
}

/// Normal, turned over, always low, always high: which pins have which.
#[derive(Clone, Copy, Default, Debug)]
struct Over {
    turned: u32,
    low: u32,
    high: u32,
}

impl Over {
    fn apply(&self, word: u32) -> u32 {
        (word ^ self.turned) & !self.low | self.high
    }

    fn set(&mut self, k: usize, how: u32) {
        let bit = 1 << k;
        for (mask, is_it) in [(&mut self.turned, how == 1), (&mut self.low, how == 2), (&mut self.high, how == 3)] {
            *mask = if is_it { *mask | bit } else { *mask & !bit };
        }
    }
}

#[derive(Clone, Debug)]
struct Tells {
    listens: [u32; 4],
    forced: [u32; 4],
}

const TELLS: Tells = Tells { listens: [0; 4], forced: [0; 4] };

#[derive(Clone, Debug)]
pub(super) struct Io {
    controls: [u32; 36],
    pads: [u32; 36],
    volts: [u32; 2],
    /// Which pins belong to each function.
    pub of: [u32; 10],
    out_over: Over,
    drive_over: Over,
    in_over: Over,
    ups: u32,
    downs: u32,
    /// Those that a program has cut off: for going out, and for coming in.
    no_out: u32,
    hears: u32,
    /// What the pins do.
    pub out: u32,
    pub drives: u32,
    /// The levels that the board gives, and for which pins it does.
    around: u32,
    told: u32,
    /// What the parts hear, before and since the last change of it.
    pub level: u32,
    before: u32,
    since: u64,
    edges: [u32; 4],
    tells: [Tells; 3],
    /// The flash is chosen by hand: low, high, or not at all.
    pub chosen: Option<bool>,
    /// The button that a board may have at the pin that chooses the flash.
    pub button: bool,
}

impl Io {
    pub fn new() -> Io {
        let mut io = Io {
            controls: [31; 36],
            pads: [0x56; 36],
            volts: [0; 2],
            of: [0; 10],
            out_over: Over::default(),
            drive_over: Over::default(),
            in_over: Over::default(),
            ups: 0,
            downs: ALL,
            no_out: 0,
            hears: ALL,
            out: 0,
            drives: 0,
            around: 0,
            told: 0,
            level: 0,
            before: 0,
            since: 0,
            edges: [0; 4],
            tells: [TELLS; 3],
            chosen: None,
            button: false,
        };
        // Those of the flash: the clock is held low, the choice high, the data by weak ones.
        io.pads[PINS + 1] = 0x5A;
        io
    }

    /// After a reset. The board stays as it is.
    pub fn reset(&mut self) {
        *self = Io { around: self.around, told: self.told, button: self.button, ..Io::new() };
    }

    pub fn reset_some(&mut self, functions: bool, pads: bool) {
        let new = Io::new();
        if pads {
            (self.pads, self.volts) = (new.pads, new.volts);
            self.see_pads();
        }
        if functions {
            self.controls[..PINS].copy_from_slice(&new.controls[..PINS]);
            (self.edges, self.tells) = (new.edges, new.tells);
            (0..PINS).for_each(|k| self.see_control(k));
        }
    }

    fn see_pads(&mut self) {
        let of = |bit: u32| (0..PINS).fold(0, |all, k| all | (self.pads[k] >> bit & 1) << k);
        (self.ups, self.downs, self.hears, self.no_out) = (of(3), of(2), of(6), of(7));
    }

    fn see_control(&mut self, k: usize) {
        let c = self.controls[k];
        if k >= PINS {
            if k == PINS + 1 {
                self.chosen = match c >> 8 & 3 {
                    2 => Some(false),
                    3 => Some(true),
                    _ => None,
                };
            }
            return;
        }
        for (f, mask) in self.of.iter_mut().enumerate() {
            *mask = *mask & !(1 << k) | u32::from((c & 31) as usize == f) << k;
        }
        self.out_over.set(k, c >> 8 & 3);
        self.drive_over.set(k, c >> 12 & 3);
        self.in_over.set(k, c >> 16 & 3);
    }

    /// Puts together what all of them want. Which pins do something else now.
    pub fn see(&mut self, wants: &[Wants; 10], now: u64) -> u32 {
        let (mut out, mut drives) = (0, 0);
        for (mask, w) in self.of.iter().zip(wants) {
            out |= w.out & mask;
            drives |= w.drives & mask;
        }
        let old = (self.out, self.drives);
        self.out = self.out_over.apply(out);
        self.drives = self.drive_over.apply(drives) & !self.no_out & ALL;
        self.hear(now);
        (old.0 ^ self.out) & (old.1 | self.drives) | old.1 ^ self.drives
    }

    /// Works out the levels that the parts hear.
    fn hear(&mut self, now: u64) {
        let outside = self.around & self.told | self.ups & !self.told;
        let pad = self.out & self.drives | outside & !self.drives;
        let level = self.in_over.apply(pad & self.hears) & ALL;
        let changed = level ^ self.level;
        if changed == 0 {
            return;
        }
        (self.before, self.since, self.level) = (self.level, now, level);
        for k in 0..PINS {
            if changed >> k & 1 != 0 {
                self.edges[k / 8] |= if level >> k & 1 != 0 { 8 } else { 4 } << (k % 8 * 4);
            }
        }
    }

    pub fn set_level(&mut self, k: usize, level: bool, now: u64) {
        if k < PINS {
            self.told |= 1 << k;
            self.around = self.around & !(1 << k) | u32::from(level) << k;
            self.hear(now);
        }
    }

    /// What a program reads: two cycles late, as it passes two steps that wait for the clock.
    pub fn heard(&self, now: u64, period: u64, still: &mut u64) -> u32 {
        let from = self.since + 2 * period;
        if now < from && self.since != 0 {
            *still = (*still).min(from);
            self.before
        } else {
            self.level
        }
    }

    /// The level that a part hears at the pins of its function, of which `among` are for this signal.
    pub fn hears_at(&self, function: usize, among: u32, otherwise: bool) -> bool {
        let pins = self.of[function] & among;
        if pins == 0 { otherwise } else { self.level & pins != 0 }
    }

    pub fn pin(&self, k: usize) -> Pin {
        let bit = 1 << k;
        match () {
            () if self.drives & bit != 0 && self.out & bit != 0 => Pin::High,
            () if self.drives & bit != 0 => Pin::Low,
            // With both it holds what is there, which nobody notices.
            () if self.ups & self.downs & bit != 0 => Pin::Free,
            () if self.ups & bit != 0 => Pin::Up,
            () if self.downs & bit != 0 => Pin::Down,
            () => Pin::Free,
        }
    }

    /// Four bits for each of eight pins: low, high, has fallen, has risen.
    fn raw(&self, group: usize) -> u32 {
        let mut out = self.edges[group];
        for k in 0..8usize {
            if group * 8 + k < PINS {
                out |= if self.level >> (group * 8 + k) & 1 != 0 { 2 } else { 1 } << (k * 4);
            }
        }
        out
    }

    fn told_to(&self, who: usize, group: usize) -> u32 {
        let t = &self.tells[who];
        if t.listens[group] == 0 { t.forced[group] } else { self.raw(group) & t.listens[group] | t.forced[group] }
    }

    /// Whether a processor is told, or, as the third, who wakes the clocks.
    pub fn line(&self, who: usize) -> bool {
        (0..4).any(|g| self.told_to(who, g) != 0)
    }

    pub fn read(&self, at: u32) -> u32 {
        let k = at as usize / 8;
        match at {
            0x000..0x0F0 if at & 4 != 0 => self.controls[k],
            0x000..0x0F0 => self.status(k),
            0x0F0..0x100 => self.raw((at as usize - 0xF0) / 4),
            0x100..0x190 => {
                let (who, what) = ((at as usize - 0x100) / 0x30, (at as usize - 0x100) % 0x30);
                let group = what / 4 % 4;
                match what / 0x10 {
                    0 => self.tells[who].listens[group],
                    1 => self.tells[who].forced[group],
                    _ => self.told_to(who, group),
                }
            }
            _ => 0,
        }
    }

    fn status(&self, k: usize) -> u32 {
        let bit = |word: u32, to: u32| (word >> k & 1) << to;
        bit(self.out, 8) | bit(self.out, 9) | bit(self.drives, 12) | bit(self.drives, 13)
            | bit(self.level, 17) | bit(self.level, 19)
    }

    pub fn write(&mut self, at: u32, value: u32) {
        match at {
            0x000..0x0F0 if at & 4 != 0 => {
                self.controls[at as usize / 8] = value & 0x3003_331F;
                self.see_control(at as usize / 8);
            }
            0x0F0..0x100 => self.edges[(at as usize - 0xF0) / 4] &= !(value & 0xCCCC_CCCC),
            0x100..0x190 => {
                let (who, what) = ((at as usize - 0x100) / 0x30, (at as usize - 0x100) % 0x30);
                match what / 0x10 {
                    0 => self.tells[who].listens[what / 4 % 4] = value,
                    1 => self.tells[who].forced[what / 4 % 4] = value,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub fn read_flash_pins(&self, at: u32) -> u32 {
        match at {
            0x00..0x30 if at & 4 != 0 => self.controls[PINS + at as usize / 8],
            0x08 => u32::from(!self.button) * (1 << 17 | 1 << 19),
            _ => 0,
        }
    }

    pub fn write_flash_pins(&mut self, at: u32, value: u32) {
        if at < 0x30 && at & 4 != 0 {
            self.controls[PINS + at as usize / 8] = value & 0x3003_331F;
            self.see_control(PINS + at as usize / 8);
        }
    }

    pub fn read_pads(&self, is_flash: bool, at: u32) -> u32 {
        let (first, count) = if is_flash { (PINS, 6) } else { (0, PINS) };
        match at as usize / 4 {
            0 => self.volts[usize::from(is_flash)],
            k if k <= count => self.pads[first + k - 1],
            _ => 0xDA,
        }
    }

    pub fn write_pads(&mut self, is_flash: bool, at: u32, value: u32) {
        let (first, count) = if is_flash { (PINS, 6) } else { (0, PINS) };
        match at as usize / 4 {
            0 => self.volts[usize::from(is_flash)] = value & 1,
            k if k <= count => {
                self.pads[first + k - 1] = value & 0xFF;
                self.see_pads();
            }
            _ => {}
        }
    }
}
