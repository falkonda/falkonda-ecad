//! The part that sends sound to a chip with an amplifier or a converter (I2S): a clock for the bits, a
//! wire that says which side is meant, and one with the numbers, which it takes from memory by itself.
//! Listening and quick pulses (PDM) are missing.

use super::{HZ, Parts, base, carrier, due};
use crate::esp::space::Space;
use crate::{Stop, Tones};

/// Signals: the clock of the bits, the side, and the data.
const CLOCK: u8 = 13;
const SIDE: u8 = 14;
const DATA: u8 = 15;
const CONF: u32 = base::SOUND + 0x24;
/// So many frames are taken out of memory at once. The real one has room for 64 words.
const FRAMES: u32 = 16;

/// How what goes out is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Shape {
    /// Numbers for each frame, bits that each has room for, and bits that count.
    slots: u32,
    room: u32,
    bits: u32,
    /// Ticks for each bit.
    bit: f64,
    /// Bits for which the wire for the side has its first level, and that level.
    first: u32,
    first_level: bool,
    /// The data come one bit after the side has changed.
    late: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Sound {
    runs: bool,
    shape: Shape,
    /// The numbers that go out now, with their first bit highest.
    words: Vec<u32>,
    begun: f64,
    /// Halves of bits that are out already, if somebody has to see the edges.
    half: Option<u32>,
    has_asked: bool,
    /// The last bit of the frame before.
    last: bool,
}

impl Parts {
    fn has_sound(&self, bit: u32) -> bool {
        self.has(CONF, bit)
    }

    /// Ticks of its clock, from the source and a division that isn't whole.
    fn sound_clock(&self) -> f64 {
        let conf = self.get(base::CLOCKS + 0x70);
        let hz = [40e6, 240e6, 160e6, 160e6][(conf >> 20 & 3) as usize];
        let parts = self.get(base::CLOCKS + 0x74);
        let (z, y, x) = (parts & 0x1FF, parts >> 9 & 0x1FF, parts >> 18 & 0x1FF);
        let part = if z == 0 {
            0.0
        } else {
            let less = f64::from(z) / f64::from((x + 1) * z + y);
            if parts >> 27 & 1 != 0 { 1.0 - less } else { less }
        };
        HZ as f64 / hz * (f64::from((conf >> 12 & 0xFF).max(1)) + part)
    }

    fn sound_shape(&self) -> Shape {
        let conf = self.get(base::SOUND + 0x2C);
        let room = (conf >> 24 & 31) + 1;
        Shape {
            slots: self.bits(base::SOUND + 0x54, 16, 4) + 1,
            room,
            bits: ((conf >> 13 & 31) + 1).min(room),
            bit: self.sound_clock() * f64::from((conf >> 7 & 63) + 1),
            first: (conf & 0x7F) + 1,
            first_level: self.has_sound(17),
            late: conf >> 29 & 1 != 0,
        }
    }

    /// Takes the numbers of the next frames out of memory.
    fn take_sound(&mut self, space: &mut Space) {
        let shape = self.sound_shape();
        self.sound.shape = shape;
        let enabled = self.get(base::SOUND + 0x54) & 0xFFFF;
        let is_on = |k: u32| enabled >> k & 1 != 0;
        let (is_mono, is_same) = (self.has_sound(5), self.has_sound(6));
        let skips = self.has(base::SOUND + 0x54, 20);
        // With one number for all, the others are only told what the first one is.
        let takes = |k: u32| if is_mono { k == enabled.trailing_zeros() } else { skips || is_on(k) };
        let size = match shape.bits {
            0..=8 => 1,
            9..=16 => 2,
            17..=24 if !self.has_sound(16) => 3,
            _ => 4,
        };
        let count = (0..shape.slots).filter(|k| takes(*k)).count() * size * FRAMES as usize;
        let mut bytes = self.fetch(carrier::SOUND, count, space).unwrap_or_default();
        bytes.resize(count, 0);
        let mut bytes = bytes.chunks_exact(size);
        let single = self.get(base::SOUND + 0x68);
        let (is_big, is_low_first) = (self.has_sound(7), self.has_sound(18));
        let is_left = self.has_sound(15);
        let raise = |value: u32| {
            let value = value << (32 - shape.bits);
            let value = if is_low_first { value.reverse_bits() << (32 - shape.bits) } else { value };
            if is_left { value } else { value >> (shape.room - shape.bits) }
        };
        let mut words = Vec::with_capacity((shape.slots * FRAMES) as usize);
        for _ in 0..FRAMES {
            let mut before = None;
            for k in 0..shape.slots {
                let own = takes(k).then(|| bytes.next()).flatten().map(|b| {
                    let add = |sum: u32, b: &u8| sum << 8 | u32::from(*b);
                    raise(if is_big { b.iter().fold(0, add) } else { b.iter().rev().fold(0, add) })
                });
                let own = own.filter(|_| is_on(k));
                before = own.or(before);
                words.push(own.or(before.filter(|_| is_same)).unwrap_or_else(|| raise(single)));
            }
        }
        self.sound.words = words;
    }

    fn sound_bits(&self) -> u32 {
        self.sound.words.len() as u32 * self.sound.shape.room
    }

    /// The level of the data and of the side at a bit.
    fn sound_levels(&self, bit: u32) -> (bool, bool) {
        let Sound { shape, words, last, .. } = &self.sound;
        let is_first = bit % (shape.slots * shape.room) < shape.first;
        let own = |bit: u32| words[(bit / shape.room) as usize] >> (31 - bit % shape.room) & 1 != 0;
        let data = match (shape.late, bit) {
            (true, 0) => *last,
            (true, _) => own(bit - 1),
            _ => own(bit),
        };
        (data, is_first == shape.first_level)
    }

    /// What goes out now, for those who can take it at once.
    pub fn tones(&self, speed: f64) -> Option<Tones> {
        let Sound { shape, words, .. } = &self.sound;
        let is_even = shape.slots * shape.room == 2 * shape.first;
        if self.sound.half != Some(0) || !self.sound.runs || !is_even {
            return None;
        }
        Some(Tones {
            clock: self.only_pin(CLOCK)?,
            side: self.only_pin(SIDE)?,
            data: self.only_pin(DATA)?,
            words: words.clone(),
            slots: shape.slots as usize,
            room: shape.room,
            is_late: shape.late,
            is_left_first: !shape.first_level,
            frame: f64::from(shape.slots * shape.room) * shape.bit / speed,
        })
    }

    /// Whoever is on the wires has them all.
    pub fn tones_are_taken(&mut self, now: u64) {
        self.sound.half = None;
        self.set_due(due::SOUND, self.sound_ends().max(now + 1));
    }

    fn sound_ends(&self) -> u64 {
        (self.sound.begun + f64::from(self.sound_bits()) * self.sound.shape.bit) as u64
    }

    pub(super) fn sound_moves(&mut self, now: u64, space: &mut Space) {
        if !self.sound.runs {
            return;
        }
        let Some(half) = self.sound.half else {
            // The next ones, right behind the last.
            self.sound.begun += f64::from(self.sound_bits()) * self.sound.shape.bit;
            return self.begin_sound(now, space);
        };
        if half == 0 && !self.sound.has_asked {
            if self.stop.is_some() {
                // First what else has just happened has to be seen.
                return self.set_due(due::SOUND, now + 1);
            }
            self.sound.has_asked = true;
            self.stop = Some(Stop::Tones);
            self.is_urgent = true;
            // Without somebody who takes them it goes on by itself.
            return self.set_due(due::SOUND, now + 1);
        }
        if half >= self.sound_bits() * 2 {
            self.sound.last = self.sound.words.last().is_some_and(|w| {
                w >> (32 - self.sound.shape.room) & 1 != 0
            });
            self.sound.half = None;
            return self.sound_moves(now, space);
        }
        if half % 2 == 0 {
            let (data, side) = self.sound_levels(half / 2);
            self.put_signal(CLOCK, false, now);
            self.put_signal(SIDE, side, now);
            self.put_signal(DATA, data, now);
        } else {
            self.put_signal(CLOCK, true, now);
        }
        self.sound.half = Some(half + 1);
        let next = self.sound.begun + f64::from(half + 1) * self.sound.shape.bit / 2.0;
        self.set_due(due::SOUND, (next as u64).max(now + 1));
    }

    fn begin_sound(&mut self, now: u64, space: &mut Space) {
        self.take_sound(space);
        self.sound.has_asked = false;
        let is_seen = [CLOCK, SIDE, DATA].iter().any(|s| self.is_listened(*s));
        self.sound.half = is_seen.then_some(0);
        let next = if is_seen { now + 1 } else { self.sound_ends().max(now + 1) };
        self.set_due(due::SOUND, next);
    }

    pub(super) fn read_sound(&self, k: u32) -> u32 {
        match k {
            0x10 => self.get(base::SOUND + 0x0C) & self.get(base::SOUND + 0x14),
            0x6C => u32::from(!self.sound.runs),
            _ => self.get(base::SOUND + k),
        }
    }

    pub(super) fn write_sound(&mut self, k: u32, value: u32, now: u64, space: &mut Space) {
        let at = base::SOUND + k;
        match k {
            0x18 => self.set(base::SOUND + 0x0C, self.get(base::SOUND + 0x0C) & !value),
            0x0C | 0x10 => {}
            // The settings are taken over at once.
            0x20 => self.set(at, value & !(1 << 8)),
            0x24 => {
                self.set(at, value & !(1 << 8));
                // It runs by its own clock, and with plain numbers.
                let runs = value & 1 << 2 != 0 && value & (1 << 3 | 1 << 20 | 1) == 0;
                if runs && !self.sound.runs {
                    self.sound = Sound { runs, begun: now as f64, ..Sound::default() };
                    self.begin_sound(now, space);
                } else if !runs {
                    self.stop_sound();
                }
            }
            _ => self.set(at, value),
        }
    }

    pub(super) fn stop_sound(&mut self) {
        self.sound = Sound::default();
        self.set_due(due::SOUND, u64::MAX);
    }
}
