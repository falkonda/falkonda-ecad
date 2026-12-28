//! The converter for voltages: 96 cycles of its clock for each of its 12 bit numbers.

use crate::pico::TICKS;
use crate::{Reference, Source, Stop};
use std::collections::VecDeque;

const DEEP: usize = 4;
const TAKES: f64 = 96.0;

#[derive(Clone, Debug)]
pub(super) struct Adc {
    control: u32,
    result: u32,
    fifo_control: u32,
    fifo: VecDeque<u16>,
    lost: u32,
    divider: u32,
    listens: u32,
    forced: u32,
    /// When the one that runs is done, and what it will be.
    done: u64,
    value: u32,
    /// When the next one begins, if it takes one after the other.
    begins: u64,
    hz: f64,
}

impl Adc {
    pub fn new(hz: f64) -> Adc {
        Adc {
            control: 0,
            result: 0,
            fifo_control: 0,
            fifo: VecDeque::new(),
            lost: 0,
            divider: 0,
            listens: 0,
            forced: 0,
            done: u64::MAX,
            value: 0,
            begins: u64::MAX,
            hz,
        }
    }

    pub fn set_hz(&mut self, hz: f64) {
        self.hz = hz;
    }

    fn cycles(&self, count: f64) -> u64 {
        (count * TICKS / self.hz) as u64
    }

    fn channel(&self) -> u32 {
        self.control >> 12 & 7
    }

    pub fn is_on(&self) -> bool {
        self.control & 1 != 0
    }

    pub fn next(&self) -> u64 {
        self.done.min(self.begins)
    }

    /// Asks for the voltage. The answer comes by `give`.
    fn begin(&mut self, now: u64) -> Option<Stop> {
        if self.hz <= 0.0 || !self.is_on() {
            return None;
        }
        self.done = now + self.cycles(TAKES);
        self.begins = u64::MAX;
        if self.control & 8 != 0 {
            let every = 1.0 + f64::from(self.divider) / 256.0;
            self.begins = now + self.cycles(every.max(TAKES));
        }
        let source = match self.channel() {
            k @ 0..=3 => Source::Pin(k as u8),
            4 if self.control & 2 != 0 => Source::Warmth,
            _ => Source::Ground,
        };
        Some(Stop::Sample(source, Reference::Supply))
    }

    pub fn give(&mut self, part: f64) {
        self.value = (part * 4096.0).clamp(0.0, 4095.0) as u32;
    }

    pub fn look(&mut self, now: u64) -> Option<Stop> {
        if self.done <= now {
            self.done = u64::MAX;
            self.result = self.value;
            let robin = self.control >> 16 & 31;
            if robin != 0 {
                let next = (1..=5).map(|k| (self.channel() + k) % 5).find(|k| robin >> k & 1 != 0);
                self.control = self.control & !(7 << 12) | next.unwrap_or(0) << 12;
            }
            if self.fifo_control & 1 != 0 {
                if self.fifo.len() < DEEP {
                    let by = if self.fifo_control & 2 != 0 { 4 } else { 0 };
                    self.fifo.push_back((self.result >> by) as u16);
                } else {
                    self.lost |= 1 << 11;
                }
            }
        }
        if self.begins <= now { self.begin(now) } else { None }
    }

    fn is_full_enough(&self) -> bool {
        self.fifo.len() >= (self.fifo_control >> 24 & 15).max(1) as usize
    }

    pub fn line(&self) -> bool {
        (u32::from(self.is_full_enough()) | self.forced) & (self.listens | self.forced) != 0
    }

    pub fn wants(&self) -> bool {
        self.fifo_control & 8 != 0 && self.is_full_enough()
    }

    pub fn read(&mut self, at: u32, quiet: &mut bool) -> u32 {
        match at {
            0x00 => self.control | u32::from(self.is_on() && self.done == u64::MAX) << 8,
            0x04 => self.result,
            0x08 => {
                let n = self.fifo.len() as u32;
                self.fifo_control | self.lost | n << 16 | u32::from(n == 4) << 9 | u32::from(n == 0) << 8
            }
            0x0C => {
                *quiet = false;
                if self.fifo.is_empty() {
                    self.lost |= 1 << 10;
                }
                self.fifo.pop_front().unwrap_or(0).into()
            }
            0x10 => self.divider,
            0x14 => self.is_full_enough().into(),
            0x18 => self.listens,
            0x1C => self.forced,
            0x20 => self.line().into(),
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64) -> Option<Stop> {
        match at {
            0x00 => {
                let had_many = self.control & 8 != 0;
                self.control = value & 0x1F_700B;
                let many = value & 8 != 0;
                if !many {
                    self.begins = u64::MAX;
                }
                if (many && !had_many || value & 4 != 0) && self.done == u64::MAX {
                    return self.begin(now);
                }
                if many && !had_many {
                    self.begins = self.done;
                }
            }
            0x08 => {
                self.fifo_control = value & 0x0F00_000F;
                self.lost &= !value;
            }
            0x10 => self.divider = value & 0xFF_FFFF,
            0x18 => self.listens = value & 1,
            0x1C => self.forced = value & 1,
            _ => {}
        }
        None
    }
}
