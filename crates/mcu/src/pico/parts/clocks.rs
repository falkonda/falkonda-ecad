//! Where the clocks come from: a quartz, a ring that swings by itself, two PLLs, and what divides them.

use crate::pico::TICKS;

/// The ring, as it swings after a reset. Each chip differs.
const RING: f64 = 6.5e6;
/// Seconds that a PLL needs to lock, about.
const LOCKS: f64 = 50e-6;

#[derive(Clone, Copy, Debug)]
struct Pll {
    control: u32,
    power: u32,
    times: u32,
    after: u32,
    ready: u64,
}

const PLL: Pll = Pll { control: 1, power: 0x2D, times: 0, after: 0x7_7000, ready: u64::MAX };

/// Places of the clocks among their registers.
pub(super) const REF: usize = 4;
pub(super) const SYS: usize = 5;
pub(super) const PERI: usize = 6;
pub(super) const USB: usize = 7;
pub(super) const ADC: usize = 8;
pub(super) const RTC: usize = 9;

#[derive(Clone, Debug)]
pub(super) struct Clocks {
    /// The quartz of the board.
    quartz: Option<f64>,
    quartz_control: u32,
    quartz_start: u32,
    quartz_ready: u64,
    quartz_count: u64,
    /// The quartz, or the ring, stands still until a pin or the clock wakes it.
    pub is_dormant: bool,
    ring: [u32; 7],
    plls: [Pll; 2],
    controls: [u32; 10],
    dividers: [u32; 10],
    resus: u32,
    enables: [u32; 4],
    meter: [u32; 7],
    /// Hertz of each of them.
    pub hz: [f64; 10],
    pub is_new: bool,
}

impl Clocks {
    pub fn new(quartz: Option<f64>) -> Clocks {
        let mut dividers = [0x100; 10];
        dividers[PERI] = 0x100;
        let mut clocks = Clocks {
            quartz,
            quartz_control: 0xD1_EAA0,
            quartz_start: 0xC4,
            quartz_ready: u64::MAX,
            quartz_count: 0,
            is_dormant: false,
            ring: [0xAA0, 0, 0, 0x7773_6177, 0xAA0, 0, 0],
            plls: [PLL; 2],
            controls: [0; 10],
            dividers,
            resus: 0xFF,
            enables: [!0; 4],
            meter: [0, 0, 0x1FF_FFFF, 1, 8, 0, 0],
            hz: [0.0; 10],
            is_new: true,
        };
        clocks.see(0);
        clocks
    }

    fn quartz_runs(&self, now: u64) -> bool {
        self.quartz_ready <= now
    }

    fn quartz_hz(&self, now: u64) -> f64 {
        if self.quartz_runs(now) { self.quartz.unwrap_or(0.0) } else { 0.0 }
    }

    fn ring_hz(&self) -> f64 {
        let by = self.ring[4];
        let by = match by {
            0xAA0..=0xAC0 if by > 0xAA0 => by - 0xAA0,
            _ => 32,
        };
        // It swings at about twelve times that, divided by sixteen after a reset.
        RING * 16.0 / f64::from(by.max(1)) * if self.ring[4] == 0xAA0 { 2.0 } else { 1.0 }
    }

    fn pll_hz(&self, k: usize, now: u64) -> f64 {
        let p = &self.plls[k];
        let from = self.quartz_hz(now) / f64::from((p.control & 63).max(1));
        if p.control >> 8 & 1 != 0 {
            return from;
        }
        if p.power & 0x21 != 0 || p.ready > now {
            return 0.0;
        }
        let after = (p.after >> 16 & 7).max(1) * (p.after >> 12 & 7).max(1);
        if p.power & 8 != 0 { 0.0 } else { from * f64::from(p.times) / f64::from(after) }
    }

    fn divided(&self, k: usize, from: f64) -> f64 {
        let by = self.dividers[k];
        let by = if by >> 8 == 0 { 65536.0 } else { f64::from(by) / 256.0 };
        from / by
    }

    /// Works out what each clock does now.
    pub fn see(&mut self, now: u64) {
        let (sys_pll, usb_pll) = (self.pll_hz(0, now), self.pll_hz(1, now));
        let (ring, quartz) = (self.ring_hz(), self.quartz_hz(now));
        let old = self.hz;
        let c = self.controls;
        let aux = |k: usize| (c[k] >> 5 & 15) as usize;
        let from = match c[REF] & 3 {
            2 => quartz,
            1 if aux(REF) & 3 == 0 => usb_pll,
            1 => 0.0,
            _ => ring,
        };
        self.hz[REF] = self.divided(REF, from);
        let others = [sys_pll, usb_pll, ring, quartz, 0.0, 0.0, 0.0, 0.0];
        let from = if c[SYS] & 1 != 0 { others[aux(SYS) & 7] } else { self.hz[REF] };
        let sys = self.divided(SYS, from);
        // Without a clock nothing could go on at all. A real one stands still there.
        self.hz[SYS] = if sys > 0.0 { sys } else { ring };
        let sys = self.hz[SYS];
        let on = |k: usize| c[k] >> 11 & 1 != 0;
        self.hz[PERI] = if on(PERI) { [sys, sys_pll, usb_pll, ring, quartz, 0.0, 0.0, 0.0][aux(PERI) & 7] } else { 0.0 };
        for k in [USB, ADC, RTC] {
            let from = [usb_pll, sys_pll, ring, quartz, 0.0, 0.0, 0.0, 0.0][aux(k) & 7];
            self.hz[k] = if on(k) { self.divided(k, from) } else { 0.0 };
        }
        for k in 0..4 {
            let from = match aux(k) {
                0 => sys_pll,
                3 => usb_pll,
                4 => ring,
                5 => quartz,
                6 => sys,
                7 => self.hz[USB],
                8 => self.hz[ADC],
                9 => self.hz[RTC],
                10 => self.hz[REF],
                _ => 0.0,
            };
            self.hz[k] = if on(k) { self.divided(k, from) } else { 0.0 };
        }
        self.is_new |= old != self.hz;
    }

    pub fn next(&self, now: u64) -> u64 {
        let all = [self.quartz_ready, self.plls[0].ready, self.plls[1].ready];
        all.into_iter().filter(|t| *t > now).min().unwrap_or(u64::MAX)
    }

    fn quartz_wait(&self) -> f64 {
        let times = if self.quartz_start >> 20 & 1 != 0 { 4.0 } else { 1.0 };
        let hz = self.quartz.unwrap_or(12e6);
        // What the program tells it to wait, but no quartz swings sooner than this.
        (f64::from(self.quartz_start & 0x3FFF) * 256.0 * times / hz).max(0.3e-3)
    }

    fn start_quartz(&mut self, now: u64) {
        let wait = (self.quartz_wait() * TICKS) as u64;
        self.quartz_ready = if self.quartz.is_some() { now + wait } else { u64::MAX };
    }

    /// Something woke it from standing still.
    pub fn wake(&mut self, now: u64) {
        if std::mem::take(&mut self.is_dormant) && self.quartz_ready != u64::MAX {
            self.start_quartz(now);
        }
        self.see(now);
    }

    pub fn read_quartz(&self, at: u32, now: u64) -> u32 {
        match at {
            0x00 => self.quartz_control,
            0x04 => u32::from(self.quartz_runs(now)) << 31 | u32::from(self.quartz_control >> 12 == 0xFAB) << 12,
            0x08 => 0x7761_6B65,
            0x0C => self.quartz_start,
            0x1C => {
                let left = self.quartz_count.saturating_sub(now) as f64 / TICKS;
                (left * self.quartz.unwrap_or(12e6)).ceil() as u32
            }
            _ => 0,
        }
    }

    pub fn write_quartz(&mut self, at: u32, value: u32, now: u64) {
        match at {
            0x00 => {
                let was_on = self.quartz_control >> 12 == 0xFAB;
                self.quartz_control = value & 0xFF_FFFF;
                match value >> 12 & 0xFFF {
                    0xFAB if !was_on => self.start_quartz(now),
                    0xD1E => self.quartz_ready = u64::MAX,
                    _ => {}
                }
            }
            0x08 if value == 0x636F_6D61 => self.is_dormant = true,
            0x0C => self.quartz_start = value,
            0x1C => {
                let long = f64::from(value & 0xFF) / self.quartz.unwrap_or(12e6);
                self.quartz_count = now + (long * TICKS) as u64;
            }
            _ => {}
        }
        self.see(now);
    }

    pub fn read_ring(&self, at: u32, now: u64) -> u32 {
        match at {
            0x00..=0x14 => self.ring[at as usize / 4],
            0x18 => 1 << 31 | 1 << 12,
            // Bits by chance, as good as nobody can tell them before.
            0x1C => {
                let mut x = (now / 1000).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ now >> 7;
                x ^= x >> 29;
                x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                (x >> 40) as u32 & 1
            }
            _ => 0,
        }
    }

    pub fn write_ring(&mut self, at: u32, value: u32, now: u64) {
        match at {
            0x0C if value == 0x636F_6D61 => self.is_dormant = true,
            0x00..=0x14 if at != 0x0C => self.ring[at as usize / 4] = value,
            _ => {}
        }
        self.see(now);
    }

    pub fn read_pll(&self, k: usize, at: u32, now: u64) -> u32 {
        let p = &self.plls[k];
        match at {
            0x00 => p.control | u32::from(p.ready <= now) << 31,
            0x04 => p.power,
            0x08 => p.times,
            0x0C => p.after,
            _ => 0,
        }
    }

    pub fn write_pll(&mut self, k: usize, at: u32, value: u32, now: u64) {
        let has_from = self.quartz_runs(now);
        let p = &mut self.plls[k];
        let old = (p.power & 0x21, p.times, p.control & 63);
        match at {
            0x00 => p.control = value & 0x13F,
            0x04 => p.power = value & 0x2D,
            0x08 => p.times = value & 0xFFF,
            0x0C => p.after = value & 0x7_7000,
            _ => {}
        }
        if old != (p.power & 0x21, p.times, p.control & 63) {
            let runs = p.power & 0x21 == 0 && p.times >= 16 && has_from;
            p.ready = if runs { now + (LOCKS * TICKS) as u64 } else { u64::MAX };
        }
        self.see(now);
    }

    pub fn reset_pll(&mut self, k: usize, now: u64) {
        self.plls[k] = PLL;
        self.see(now);
    }

    pub fn read(&self, at: u32) -> u32 {
        let k = at as usize / 12;
        match at {
            0x00..0x78 => match at % 12 {
                0 => self.controls[k],
                4 if k == PERI => 0,
                4 => self.dividers[k],
                _ if k == REF => 1 << (self.controls[REF] & 3).min(2),
                _ if k == SYS => 1 << (self.controls[SYS] & 1),
                _ => 1,
            },
            0x78 => self.resus,
            0x7C => 0,
            0x80..0x98 => self.meter[(at as usize - 0x80) / 4],
            0x98 => 1 << 4,
            0x9C => {
                let hz = match self.meter[5] {
                    1 => self.pll_hz(0, u64::MAX - 1),
                    2 => self.pll_hz(1, u64::MAX - 1),
                    3 | 4 => self.ring_hz(),
                    5 => self.quartz_hz(u64::MAX - 1),
                    8..=13 => self.hz[self.meter[5] as usize - 4],
                    _ => 0.0,
                };
                (hz / 1e3 * 32.0) as u32
            }
            0xA0..0xB0 => self.enables[(at as usize - 0xA0) / 4],
            0xB0 => !0,
            0xB4 => 0x7FFF,
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64) {
        let k = at as usize / 12;
        match at {
            0x00..0x78 => match at % 12 {
                0 => self.controls[k] = value,
                4 => self.dividers[k] = value,
                _ => {}
            },
            0x78 => self.resus = value,
            0x80..0x98 => self.meter[(at as usize - 0x80) / 4] = value,
            0xA0..0xB0 => self.enables[(at as usize - 0xA0) / 4] = value,
            _ => {}
        }
        self.see(now);
    }

    /// A clock that comes out at a pin, by its number: when it changes next and its level.
    pub fn out(&self, k: usize) -> f64 {
        self.hz[k]
    }
}
