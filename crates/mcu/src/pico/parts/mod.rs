//! The parts of an RP2040 around its two processors.

mod adc;
mod clocks;
pub(super) mod dma;
mod i2c;
mod io;
mod pio;
mod pwm;
mod spi;
mod ssi;
mod timer;
mod uart;
mod usb;

use super::sio::Sio;
use super::{TICKS, period_of};
use crate::meter::{Meter, Need};
use crate::{Pin, Stop};
use adc::Adc;
use clocks::Clocks;
use dma::Dma;
use i2c::I2c;
use io::{Io, PINS, Wants};
use pio::Pio;
use pwm::Pwm;
use spi::Spi;
use ssi::Ssi;
use timer::{Calendar, Guard, Timer};
use uart::Uart;
use usb::Usb;

/// The chip reads its button so long after it got its power, about.
const LOOKS_AFTER: u64 = (TICKS * 500e-6) as u64;

/// Pins of one of two equal parts for one of its signals: `signal` of every `of`, and which part it is.
const fn pins(function: usize, part: usize, signal: usize) -> u32 {
    let mut all = 0;
    let mut k = 0;
    while k < PINS {
        let (which, at) = match function {
            io::UART => ((k + 4) / 8 % 2, k % 4),
            io::SPI => (k / 8 % 2, k % 4),
            io::I2C => (k / 2 % 2, k % 2),
            _ => (k / 2 % 8, k % 2),
        };
        if which == part && at == signal {
            all |= 1 << k;
        }
        k += 1;
    }
    all
}

const UART: [[u32; 4]; 2] = [
    [pins(io::UART, 0, 0), pins(io::UART, 0, 1), pins(io::UART, 0, 2), pins(io::UART, 0, 3)],
    [pins(io::UART, 1, 0), pins(io::UART, 1, 1), pins(io::UART, 1, 2), pins(io::UART, 1, 3)],
];
const SPI: [[u32; 4]; 2] = [
    [pins(io::SPI, 0, 0), pins(io::SPI, 0, 1), pins(io::SPI, 0, 2), pins(io::SPI, 0, 3)],
    [pins(io::SPI, 1, 0), pins(io::SPI, 1, 1), pins(io::SPI, 1, 2), pins(io::SPI, 1, 3)],
];
const I2C: [[u32; 2]; 2] =
    [[pins(io::I2C, 0, 0), pins(io::I2C, 0, 1)], [pins(io::I2C, 1, 0), pins(io::I2C, 1, 1)]];
/// Pins where a clock comes out, with its number.
const CLOCKS: [(usize, usize); 4] = [(21, 0), (23, 1), (24, 2), (25, 3)];

/// Bits of the register that holds parts in reset.
mod held {
    pub const ADC: u32 = 0;
    pub const DMA: u32 = 2;
    pub const I2C: u32 = 3;
    pub const IO: u32 = 5;
    pub const PADS: u32 = 8;
    pub const PIO: u32 = 10;
    pub const PLL: u32 = 12;
    pub const PWM: u32 = 14;
    pub const RTC: u32 = 15;
    pub const SPI: u32 = 16;
    pub const TIMER: u32 = 21;
    pub const UART: u32 = 22;
    pub const USB: u32 = 24;
    pub const ALL: u32 = 0x1FF_FFFF;
}

#[derive(Clone, Debug)]
pub(super) struct Parts {
    /// Ticks of one cycle of the processors.
    pub period: u64,
    /// Until when what was read stays as it is, and whether reading changed nothing.
    pub still: u64,
    pub is_quiet: bool,
    /// A processor calls the other one.
    pub event: bool,
    pub flash_is_open: bool,
    pub waits_for_cable: bool,
    /// Something happened, so that others may have to do something.
    pub is_new: bool,
    /// The clock of the processors was so long and is another one now.
    pub stretched: Option<(u64, u64)>,
    pub stop: Option<Stop>,
    /// When its pins changed last.
    pub changed: u64,
    /// When something happens next, and up to when everything has happened.
    pub next: u64,
    pub done: u64,
    /// Interrupts that are held for each processor.
    pub lines: [u32; 2],
    /// When it begins with the program in the flash.
    pub starts: u64,
    /// Everything begins again. Whether the program wanted it.
    pub wants_reset: Option<bool>,
    pub second_is_off: bool,
    pub sio: Sio,
    clocks: Clocks,
    timer: Timer,
    guard: Guard,
    calendar: Calendar,
    io: Io,
    pwm: Pwm,
    uarts: [Uart; 2],
    spis: [Spi; 2],
    i2cs: [I2c; 2],
    adc: Adc,
    pios: [Pio; 2],
    pub dma: Dma,
    usb: Usb,
    ssi: Ssi,
    resets: u32,
    reset_choice: u32,
    forced_on: u32,
    forced_off: u32,
    psm_choice: u32,
    volts: [u32; 2],
    had: u32,
    others: [u32; 32],
    watched: u32,
    /// What the parts have been told of the pins.
    fed: Option<u32>,
    pub meter: Meter,
    pub waited: u64,
    pub need_is_new: bool,
}

impl Parts {
    pub fn new(quartz: Option<f64>, flash: u32) -> Parts {
        let mut parts = Parts {
            period: 1,
            still: u64::MAX,
            is_quiet: true,
            event: false,
            flash_is_open: true,
            waits_for_cable: false,
            is_new: true,
            stretched: None,
            stop: None,
            changed: 0,
            next: 0,
            done: 0,
            lines: [0; 2],
            starts: LOOKS_AFTER,
            wants_reset: None,
            second_is_off: false,
            sio: Sio::default(),
            clocks: Clocks::new(quartz),
            timer: Timer::new(0, None),
            guard: Guard::default(),
            calendar: Calendar::default(),
            io: Io::new(),
            pwm: Pwm::new(1),
            uarts: [Uart::new(0.0), Uart::new(0.0)],
            spis: [Spi::new(0.0), Spi::new(0.0)],
            i2cs: [I2c::new(1), I2c::new(1)],
            adc: Adc::new(0.0),
            pios: [Pio::new(1, 0), Pio::new(1, 1)],
            dma: Dma::new(),
            usb: Usb::new(),
            ssi: Ssi::new(flash.ilog2(), 1),
            resets: held::ALL,
            reset_choice: 0,
            forced_on: 0,
            forced_off: 0,
            psm_choice: 0,
            volts: [0xB1, 0x91],
            had: 1 << 8,
            others: [0; 32],
            watched: 0,
            fed: None,
            meter: Meter::default(),
            waited: 0,
            need_is_new: true,
        };
        parts.see_clocks(0);
        parts
    }

    /// Everything begins again, but for what a program has left for afterwards.
    pub fn reset(&mut self, quartz: Option<f64>, why: Why, now: u64) {
        let number = self.ssi.number;
        let mut new = Parts::new(quartz, 1 << self.ssi.size);
        new.ssi.number = number;
        if let Why::Guard(by_program) = why {
            new.guard = self.guard.clone();
            new.guard.begin_again(by_program);
            new.had = self.had;
        } else {
            new.had = if why == Why::Power { 1 << 8 } else { 1 << 16 };
        }
        let mut io = self.io.clone();
        io.reset();
        new.io = io;
        for (a, b) in new.uarts.iter_mut().zip(&mut self.uarts) {
            a.said = std::mem::take(&mut b.said);
        }
        new.usb.said = std::mem::take(&mut self.usb.said);
        (new.watched, new.meter, new.waited) = (self.watched, self.meter, self.waited);
        (new.done, new.starts, new.changed) = (now, now + LOOKS_AFTER, now);
        new.timer = Timer::new(now, None);
        new.stop = Some(Stop::Pins);
        *self = new;
        self.see_clocks(now);
    }

    /// The words by which a program says where it goes on after a reset.
    pub fn left_behind(&self) -> [u32; 4] {
        [4, 5, 6, 7].map(|k| self.guard.scratch[k])
    }

    pub fn forget_left(&mut self) {
        self.guard.scratch[4] = 0;
    }

    /// Ticks of the beat that the timers have.
    pub fn micro(&self) -> u64 {
        self.guard.step.unwrap_or((TICKS / 1e6) as u64)
    }

    pub fn hz(&self) -> f64 {
        self.clocks.hz[clocks::SYS]
    }

    fn see_clocks(&mut self, now: u64) {
        self.clocks.see(now);
        if !std::mem::take(&mut self.clocks.is_new) {
            return;
        }
        self.need_is_new = true;
        let hz = self.clocks.hz;
        let period = period_of(hz[clocks::SYS]);
        if period != self.period {
            self.stretched = Some((self.stretched.map_or(self.period, |s| s.0), period));
            self.period = period;
            self.pwm.set_period(period, now);
            self.pios.iter_mut().for_each(|p| p.set_period(period, now));
            self.i2cs.iter_mut().for_each(|i| i.period = period);
        }
        self.uarts.iter_mut().for_each(|u| u.set_hz(hz[clocks::PERI]));
        self.spis.iter_mut().for_each(|s| s.set_hz(hz[clocks::PERI]));
        self.adc.set_hz(hz[clocks::ADC]);
        self.calendar.see(hz[clocks::RTC], now);
        self.see_beat(now);
    }

    fn see_beat(&mut self, now: u64) {
        self.guard.see(self.clocks.hz[clocks::REF]);
        self.timer.set_step(self.guard.step, now);
    }

    pub fn is_dormant(&self) -> bool {
        self.clocks.is_dormant
    }

    /// While all its clocks stand still, only a pin wakes it.
    pub fn wakes_up(&mut self, now: u64) -> bool {
        self.timer.set_step(None, now);
        if self.io.line(2) {
            self.clocks.wake(now);
            self.timer.set_step(self.guard.step, now);
            self.is_new = true;
        }
        !self.clocks.is_dormant
    }

    fn wants(&self, now: u64) -> [Wants; 10] {
        let mut all = [Wants::default(); 10];
        let of = &self.io.of;
        let put = |w: &mut Wants, mask: u32, level: bool| {
            w.drives |= mask;
            w.out |= if level { mask } else { 0 };
        };
        for k in 0..2 {
            let u = &self.uarts[k];
            put(&mut all[io::UART], UART[k][0], u.tx);
            put(&mut all[io::UART], UART[k][3], false);
            let s = &self.spis[k];
            for (signal, level) in [(1, s.choice), (2, s.clock), (3, s.tx)] {
                put(&mut all[io::SPI], SPI[k][signal], level);
            }
            // Those two are only ever pulled down.
            let i = &self.i2cs[k];
            all[io::I2C].drives |= if i.data { 0 } else { I2C[k][0] } | if i.clock { 0 } else { I2C[k][1] };
            all[io::PIO0 + k] = self.pios[k].wants;
        }
        all[io::SIO] = Wants { out: self.sio.out[0], drives: self.sio.drives[0] };
        if of[io::PWM] != 0 {
            let w = &mut all[io::PWM];
            for k in 0..16 {
                let level = u32::from(self.pwm.out(k / 2, k % 2));
                w.out |= (level | level << 16) << k;
            }
            w.drives = !0;
            // A second pin that only counts what comes in drives nothing.
            for k in (0..8).filter(|k| self.pwm.listens_at(*k)) {
                w.drives &= !(0x2_0002 << (2 * k));
            }
        }
        if of[io::CLOCK] != 0 {
            for (pin, k) in CLOCKS {
                let half = self.half_of(k);
                put(&mut all[io::CLOCK], 1 << pin, half.is_some_and(|h| now / h % 2 == 1));
            }
        }
        all
    }

    /// Half a wave of a clock that comes out at a pin, if a circuit can follow it.
    fn half_of(&self, k: usize) -> Option<u64> {
        let hz = self.clocks.out(k);
        (hz > 0.0 && hz <= 2e6).then(|| period_of(2.0 * hz))
    }

    /// Lets each part know what the others have done.
    pub fn settle(&mut self, now: u64) {
        self.is_new = false;
        for _ in 0..4 {
            let wants = self.wants(now);
            let changed = self.io.see(&wants, now);
            if changed & self.watched != 0 {
                self.stop.get_or_insert(Stop::Pins);
                self.changed = now;
            }
            if self.fed == Some(self.io.level) {
                break;
            }
            self.feed(now);
        }
        let asks = self.asks();
        self.dma.see(asks, now, self.period);
        self.lines = self.held();
        self.see_next(now);
    }

    /// The levels at the pins, for those that listen there.
    fn feed(&mut self, now: u64) {
        self.fed = Some(self.io.level);
        let io = &self.io;
        for k in 0..2 {
            self.uarts[k].hear(io.hears_at(io::UART, UART[k][1], true), now);
            self.spis[k].rx = io.hears_at(io::SPI, SPI[k][0], false);
            let [data, clock] = I2C[k].map(|pins| io.hears_at(io::I2C, pins, true));
            self.i2cs[k].hear(data, clock, now);
            self.pios[k].stir_pins(now);
        }
        if io.of[io::PWM] != 0 {
            for k in 0..8 {
                let level = io.hears_at(io::PWM, pins(io::PWM, k, 1), false);
                self.pwm.hear(k, level, now);
            }
        }
    }

    fn see_next(&mut self, now: u64) {
        let mut next = self.starts.min(self.timer.next()).min(self.guard.next()).min(self.calendar.next());
        next = next.min(self.clocks.next(now)).min(self.pwm.next()).min(self.adc.next());
        for k in 0..2 {
            next = next.min(self.uarts[k].next()).min(self.spis[k].next());
            next = next.min(self.i2cs[k].next()).min(self.pios[k].next());
        }
        next = next.min(self.dma.next).min(self.usb.next());
        if self.io.of[io::CLOCK] != 0 {
            for (pin, k) in CLOCKS {
                if self.io.of[io::CLOCK] >> pin & 1 != 0
                    && let Some(half) = self.half_of(k)
                {
                    next = next.min((now / half + 1) * half);
                }
            }
        }
        self.next = next;
    }

    /// Lets everything happen whose moment this is, but for what moves words and the start.
    pub fn look(&mut self, now: u64) {
        self.done = now;
        if self.clocks.next(self.done.saturating_sub(1)) <= now {
            self.see_clocks(now);
        }
        self.timer.look(now);
        self.calendar.look(now);
        if self.guard.next() <= now {
            self.wants_reset = Some(false);
        }
        self.pwm.catch_up(now);
        for k in 0..2 {
            if self.uarts[k].next() <= now {
                self.uarts[k].look(now);
            }
            if self.spis[k].next() <= now {
                self.spis[k].look(now);
            }
            if self.i2cs[k].next() <= now {
                self.i2cs[k].look(now);
            }
            if self.pios[k].next() <= now {
                let heard = self.io.heard(now, self.period, &mut 0);
                self.pios[k].look(now, heard, self.io.level);
            }
        }
        if self.adc.next() <= now
            && let Some(stop) = self.adc.look(now)
        {
            self.stop = Some(stop);
        }
        if self.usb.next() <= now {
            self.usb.look(now);
        }
        self.is_new = true;
    }

    /// Those that ask to have a word moved, by the numbers of table 2.5.3.1.
    pub fn asks(&self) -> u64 {
        if !self.dma.is_used() {
            return 0;
        }
        let mut all = self.pios[0].asks() | self.pios[1].asks();
        let mut put = |at: usize, [out, into]: [bool; 2]| all |= u64::from(out) << at | u64::from(into) << (at + 1);
        for k in 0..2 {
            put(16 + 2 * k, self.spis[k].wants());
            put(20 + 2 * k, self.uarts[k].wants());
            put(32 + 2 * k, self.i2cs[k].wants());
        }
        for (k, beats) in self.pwm.beats.iter().enumerate() {
            all |= u64::from(*beats > 0) << (24 + k);
        }
        all | u64::from(self.adc.wants()) << 36
    }

    pub fn taken(&mut self, pace: usize) {
        if let 24..32 = pace {
            self.pwm.beats[pace - 24] = 0;
        }
    }

    fn held(&self) -> [u32; 2] {
        let bit = |is: bool, k: u32| u32::from(is) << k;
        let mut all = self.timer.lines()
            | bit(self.pwm.line(), 4)
            | bit(self.usb.line(), 5)
            | bit(self.dma.line(0), 11)
            | bit(self.dma.line(1), 12)
            | bit(self.adc.line(), 22)
            | bit(self.calendar.line(), 25);
        for k in 0..2 {
            all |= bit(self.pios[k].line(0), 7 + 2 * k as u32)
                | bit(self.pios[k].line(1), 8 + 2 * k as u32)
                | bit(self.spis[k].line(), 18 + k as u32)
                | bit(self.uarts[k].line(), 20 + k as u32)
                | bit(self.i2cs[k].line(), 23 + k as u32);
        }
        [0, 1].map(|k| all | bit(self.io.line(k), 13) | bit(self.sio.line(k), 15 + k as u32))
    }

    // Registers.

    /// Those where a write means something else than what is read there.
    fn is_raw(at: u32) -> bool {
        let low = at & 0xFFF;
        match at >> 14 {
            // The timer, pulses, pins, both serial ports, those with a clock, and the two-wire ones.
            0x1_0015 => matches!(low, 0x20 | 0x34),
            0x1_0014 => low == 0xA4,
            0x1_0005 => (0xF0..0x100).contains(&low),
            0x1_000D | 0x1_000E => matches!(low, 0 | 4 | 0x44),
            0x1_000F | 0x1_0010 => matches!(low, 8 | 0x20),
            0x1_0011 | 0x1_0012 => matches!(low, 0x10 | 0x40..=0x68),
            0x1_0013 => low == 0x0C,
            0x1_0016 => low == 4,
            0x1_4000 => matches!(low, 0x400 | 0x40C | 0x41C | 0x430 | 0x444),
            0x1_4044 => matches!(low, 0x50 | 0x58 | 0x64 | 0x70),
            0x1_4080 | 0x1_40C0 => matches!(low, 8 | 0x10..0x38),
            _ => false,
        }
    }

    pub fn read(&mut self, at: u32, which: usize, now: u64) -> Option<u32> {
        let low = at & 0xFFF;
        let (still, quiet) = (&mut self.still, &mut self.is_quiet);
        Some(match at >> 14 {
            // What a processor has at hand.
            0x3_4000 => {
                if low == 4 {
                    return Some(self.io.heard(now, self.period, still));
                }
                if low == 8 {
                    return Some(0x3D | u32::from(!self.io.button) << 1);
                }
                let (value, changed, is_quiet) = self.sio.read(low, which, now, still);
                *quiet &= is_quiet;
                self.is_new |= changed.mail || changed.pins;
                value
            }
            0x1_0000 => [0x2000_2927, 2][usize::from(low == 4)],
            0x1_0001 => self.others[low as usize / 4 % 8],
            0x1_0002 => self.clocks.read(low),
            0x1_0003 => match low {
                0 => self.resets,
                4 => self.reset_choice,
                _ => !self.resets & held::ALL,
            },
            0x1_0004 => match low {
                0 => self.forced_on,
                4 => self.forced_off,
                8 => self.psm_choice,
                _ => 0x1_FFFF & !self.forced_off,
            },
            0x1_0005 => self.io.read(low),
            0x1_0006 => self.io.read_flash_pins(low),
            0x1_0007 => self.io.read_pads(false, low),
            0x1_0008 => self.io.read_pads(true, low),
            0x1_0009 => {
                *still = (*still).min(self.clocks.next(now));
                self.clocks.read_quartz(low, now)
            }
            0x1_000A | 0x1_000B => {
                *still = (*still).min(self.clocks.next(now));
                self.clocks.read_pll((at >> 14 & 1) as usize, low, now)
            }
            0x1_000C => self.others[8 + low as usize / 4 % 16],
            0x1_000D | 0x1_000E => self.uarts[usize::from(at >> 14 == 0x1_000E)].read(low, quiet, now),
            0x1_000F | 0x1_0010 => self.spis[usize::from(at >> 14 == 0x1_0010)].read(low, quiet, now),
            0x1_0011 | 0x1_0012 => self.i2cs[usize::from(at >> 14 == 0x1_0012)].read(low, quiet, now),
            0x1_0013 => self.adc.read(low, quiet),
            0x1_0014 => self.pwm.read(low, now, still),
            0x1_0015 => self.timer.read(low, which, now, still),
            0x1_0016 => {
                *quiet = low != 0;
                self.guard.read(low, now)
            }
            0x1_0017 => self.calendar.read(low, now, still),
            0x1_0018 => {
                *quiet = low != 0x1C;
                self.clocks.read_ring(low, now)
            }
            0x1_0019 => match low {
                0 => self.volts[0] | 1 << 12,
                4 => self.volts[1],
                _ => self.had,
            },
            0x1_001B => 1,
            0x1_4000 => self.dma.read(low),
            0x1_4040 => self.usb.read_memory(low),
            0x1_4044 => {
                *quiet = low != 0x48;
                self.usb.read(low)
            }
            0x1_4080 | 0x1_40C0 => {
                self.pios[usize::from(at >> 14 == 0x1_40C0)].read(low, quiet, still, now)
            }
            // The store in front of the flash, and the way to the flash.
            0x0_5000 => match low {
                0 => self.others[24] ^ 3,
                8 => 2,
                _ => 0,
            },
            0x0_6000 => {
                *quiet = !(0x60..0xF0).contains(&low);
                self.ssi.read(low)
            }
            _ => return None,
        })
        .inspect(|_| self.is_new |= !self.is_quiet)
    }

    pub fn write(&mut self, at: u32, size: u32, value: u32, which: usize, now: u64) -> bool {
        self.is_new = true;
        let place = at >> 14;
        if place == 0x3_4000 {
            let changed = self.sio.write(at & 0xFFC, value, which, now, self.period);
            self.is_new = changed.pins || changed.mail;
            return true;
        }
        if place == 0x1_4040 {
            self.usb.write_memory(at & 0xFFF, &value.to_le_bytes()[..size as usize], now);
            return true;
        }
        let low = at & 0xFFC;
        let value = match at >> 12 & 3 {
            0 => value,
            _ if at >> 28 < 4 => value,
            _ if Parts::is_raw(at & !3) => value,
            how => {
                let (still, quiet) = (self.still, self.is_quiet);
                let Some(old) = self.read(at & 0xFFFF_CFFC, which, now) else { return false };
                (self.still, self.is_quiet) = (still, quiet);
                match how {
                    1 => old ^ value,
                    2 => old | value,
                    _ => old & !value,
                }
            }
        };
        self.is_new = true;
        let mut clocks_change = false;
        match place {
            0x1_0000 => {}
            0x1_0001 => self.others[low as usize / 4 % 8] = value,
            0x1_0002 => {
                self.clocks.write(low, value, now);
                clocks_change = true;
            }
            0x1_0003 => match low {
                0 => self.hold_in_reset(value & held::ALL, now),
                4 => self.reset_choice = value & held::ALL,
                _ => {}
            },
            0x1_0004 => match low {
                0 => self.forced_on = value,
                4 => {
                    self.forced_off = value & 0x1_FFFF;
                    self.second_is_off = value >> 16 & 1 != 0;
                }
                8 => self.psm_choice = value & 0x1_FFFF,
                _ => {}
            },
            0x1_0005 => {
                self.io.write(low, value);
                self.see_functions(now);
            }
            0x1_0006 => {
                self.io.write_flash_pins(low, value);
                if self.io.chosen == Some(true) {
                    self.ssi.let_go();
                }
            }
            0x1_0007 => {
                self.io.write_pads(false, low, value);
                self.fed = None;
                self.see_levels();
            }
            0x1_0008 => self.io.write_pads(true, low, value),
            0x1_0009 => {
                self.clocks.write_quartz(low, value, now);
                clocks_change = true;
            }
            0x1_000A | 0x1_000B => {
                self.clocks.write_pll((at >> 14 & 1) as usize, low, value, now);
                clocks_change = true;
            }
            0x1_000C => self.others[8 + low as usize / 4 % 16] = value,
            0x1_000D | 0x1_000E => self.uarts[usize::from(place == 0x1_000E)].write(low, value, now),
            0x1_000F | 0x1_0010 => self.spis[usize::from(place == 0x1_0010)].write(low, value, now),
            0x1_0011 | 0x1_0012 => self.i2cs[usize::from(place == 0x1_0012)].write(low, value, now),
            0x1_0013 => {
                let was_on = self.adc.is_on();
                if let Some(stop) = self.adc.write(low, value, now) {
                    self.stop = Some(stop);
                }
                self.need_is_new |= was_on != self.adc.is_on();
            }
            0x1_0014 => self.pwm.write(low, value, now),
            0x1_0015 => self.timer.write(low, value, now),
            0x1_0016 => {
                if self.guard.write(low, value, now) {
                    self.wants_reset = Some(true);
                }
                if low == 0x2C {
                    self.see_beat(now);
                }
            }
            0x1_0017 => self.calendar.write(low, value, self.clocks.hz[clocks::RTC], now),
            0x1_0018 => {
                self.clocks.write_ring(low, value, now);
                clocks_change = true;
            }
            0x1_0019 => match low {
                0 => self.volts[0] = value & 0xF3,
                4 => self.volts[1] = value & 0xF1,
                _ => {}
            },
            0x1_4000 => self.dma.write(low, value, now),
            0x1_4044 => self.usb.write(low, value, now),
            0x1_4080 | 0x1_40C0 => {
                let heard = self.io.heard(now, self.period, &mut 0);
                self.pios[usize::from(place == 0x1_40C0)].write(low, value, now, heard);
            }
            0x0_5000 => {
                if low == 0 {
                    self.others[24] = value ^ 3;
                }
            }
            0x0_6000 => self.ssi.write(low, value, self.io.chosen == Some(false)),
            _ => return false,
        }
        if clocks_change {
            self.see_clocks(now);
        }
        true
    }

    fn see_functions(&mut self, now: u64) {
        self.fed = None;
        self.pwm.catch_up(now);
        let pins = self.io.of[io::PWM];
        self.pwm.seen = (0..PINS).filter(|k| pins >> k & 1 != 0).fold(0, |all, k| all | 1 << (k / 2 % 8));
    }

    /// The board has to know of weak resistors, which are no change of what is driven.
    fn see_levels(&mut self) {
        self.stop.get_or_insert(Stop::Pins);
        self.changed = self.done;
    }

    fn hold_in_reset(&mut self, value: u32, now: u64) {
        let new = value & !self.resets;
        self.resets = value;
        let is = |k: u32| new >> k & 1 != 0;
        let (period, hz) = (self.period, self.clocks.hz);
        for k in 0..2 {
            let at = k as u32;
            if is(held::I2C + at) {
                self.i2cs[k] = I2c::new(period);
                self.fed = None;
            }
            if is(held::PIO + at) {
                self.pios[k] = Pio::new(period, k);
            }
            if is(held::PLL + at) {
                self.clocks.reset_pll(k, now);
            }
            if is(held::SPI + at) {
                self.spis[k] = Spi::new(hz[clocks::PERI]);
                self.fed = None;
            }
            if is(held::UART + at) {
                let said = std::mem::take(&mut self.uarts[k].said);
                self.uarts[k] = Uart::new(hz[clocks::PERI]);
                self.uarts[k].said = said;
                self.fed = None;
            }
        }
        if is(held::ADC) {
            self.adc = Adc::new(hz[clocks::ADC]);
        }
        if is(held::DMA) {
            self.dma = Dma::new();
        }
        if is(held::PWM) {
            self.pwm = Pwm::new(period);
            self.pwm.set_period(period, now);
            self.see_functions(now);
        }
        if is(held::RTC) {
            self.calendar = Calendar::default();
            self.calendar.see(hz[clocks::RTC], now);
        }
        if is(held::TIMER) {
            self.timer = Timer::new(now, self.guard.step);
        }
        if is(held::USB) {
            let said = std::mem::take(&mut self.usb.said);
            self.usb = Usb::new();
            self.usb.said = said;
        }
        if is(held::IO) || is(held::PADS) {
            self.io.reset_some(is(held::IO), is(held::PADS));
            self.see_functions(now);
            self.see_levels();
        }
        self.see_clocks(now);
    }

    // The board.

    pub fn watch(&mut self, pins: u128) {
        self.watched = pins as u32;
    }

    pub fn set_level(&mut self, k: usize, level: bool, now: u64) {
        if k == PINS + 1 {
            self.io.button = !level;
        } else {
            self.io.set_level(k, level, now);
        }
        self.is_new = true;
    }

    pub fn pin(&self, k: usize) -> Pin {
        // Weak ones hold what goes to the flash.
        if k < PINS { self.io.pin(k) } else { [Pin::Down, Pin::Up, Pin::Free][(k - PINS).min(2)] }
    }

    pub fn is_for_cable(&self) -> bool {
        self.io.button
    }

    pub fn give(&mut self, part: f64) {
        self.adc.give(part);
    }

    pub fn hear(&mut self, bytes: &[u8], now: u64) {
        if self.usb.is_open() || !self.uarts.iter().any(Uart::is_used) {
            self.usb.hear(bytes, now);
        } else if let Some(u) = self.uarts.iter_mut().find(|u| u.is_used()) {
            for b in bytes {
                u.type_in(*b, now);
            }
        }
        self.is_new = true;
    }

    /// What the program has said over USB, or over its serial ports if it doesn't use that.
    pub fn take_said(&mut self) -> Vec<u8> {
        let [a, b] = self.uarts.each_mut().map(|u| std::mem::take(&mut u.said));
        if self.usb.is_open() {
            return std::mem::take(&mut self.usb.said);
        }
        if a.is_empty() { b } else { a }
    }

    pub fn be_one_of(&mut self, number: u32) {
        self.ssi.number = number + 1;
    }

    pub fn misses(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.spis.iter().any(Spi::is_slave) {
            out.push("SPI as the one who listens");
        }
        if self.i2cs.iter().any(I2c::is_slave) {
            out.push("I²C as the one who listens");
        }
        if self.usb.is_host() {
            out.push("USB as the computer");
        }
        let is_fast = |(pin, k): &(usize, usize)| {
            self.io.of[io::CLOCK] >> pin & 1 != 0 && self.clocks.out(*k) > 0.0 && self.half_of(*k).is_none()
        };
        if CLOCKS.iter().any(is_fast) {
            out.push("A clock above 2 MHz at a pin");
        }
        out
    }

    /// What it needs with its clocks and parts as they are, from section 5.6 of its data sheet.
    pub fn need(&self) -> Need {
        if self.clocks.is_dormant {
            return Need::flat(0.18e-3);
        }
        let mega = self.hz() / 1e6;
        let usb = if self.clocks.hz[clocks::USB] > 0.0 { 1.4e-3 } else { 0.0 };
        let adc = if self.adc.is_on() { 0.15e-3 } else { 0.0 };
        let base = 0.4e-3 + usb + adc;
        Need { works: base + mega * 0.19e-3, waits: base + mega * 0.14e-3 }
    }
}

/// Why it begins again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Why {
    Power,
    Pin,
    /// The watchdog, or the program by it.
    Guard(bool),
}
