//! The part that leads a fast bus (SPI2), over one, two or four wires, from its own registers or straight
//! from memory. Each edge of its clock is a change of the pins, unless nothing is there that sees them.

use super::{Parts, base, carrier, due, source};
use crate::esp::space::Space;
use crate::{Message, Stop};

const CLOCK: u8 = 63;
/// The four wires for data: out to the others, in from them, and two more.
const LINES: [u8; 4] = [65, 64, 67, 66];
const CHOICES: [u8; 6] = [68, 101, 102, 103, 104, 105];
const INTS: u32 = base::BUS + 0x3C;
const DONE: u32 = 1 << 12;
const WORDS: u32 = base::BUS + 0x98;

/// What a part of a message is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Part {
    #[default]
    Command,
    Address,
    Nothing,
    Out,
    Into,
}

#[derive(Clone, Copy, Debug, Default)]
struct Piece {
    part: Part,
    bits: u32,
    lanes: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Bus {
    pieces: Vec<Piece>,
    piece: usize,
    bit: u32,
    /// 0: the other chip is being chosen. 1 and 2: the halves of a cycle. 3: the end. 4: rests.
    phase: u8,
    next: f64,
    period: f64,
    first: f64,
    is_second: bool,
    idle: bool,
    out: Vec<u8>,
    into: Vec<u8>,
    /// Somebody was asked whether the bytes will do.
    has_asked: bool,
}

impl Bus {
    pub fn is_busy(&self) -> bool {
        !self.pieces.is_empty()
    }
}

impl Parts {
    fn has_bus(&self, k: u32, bit: u32) -> bool {
        self.has(base::BUS + k, bit)
    }

    fn begin_bus(&mut self, now: u64, space: &mut Space) {
        let user = self.get(base::BUS + 0x10);
        let ctrl = self.get(base::BUS + 0x08);
        let length = (self.get(base::BUS + 0x1C) & 0x3_FFFF) + 1;
        let is = |bit: u32| user >> bit & 1 != 0;
        let lanes = |two: bool, four: bool| {
            if four {
                4
            } else if two {
                2
            } else {
                1
            }
        };
        let mut pieces = Vec::new();
        if is(31) {
            let bits = (self.get(base::BUS + 0x18) >> 28) + 1;
            let lanes = lanes(ctrl >> 8 & 1 != 0, ctrl >> 9 & 1 != 0);
            pieces.push(Piece { part: Part::Command, bits, lanes });
        }
        if is(30) {
            let bits = (self.get(base::BUS + 0x14) >> 27) + 1;
            let lanes = lanes(ctrl >> 5 & 1 != 0, ctrl >> 6 & 1 != 0);
            pieces.push(Piece { part: Part::Address, bits, lanes });
        }
        if is(29) {
            let bits = (self.get(base::BUS + 0x14) & 0xFF) + 1;
            pieces.push(Piece { part: Part::Nothing, bits, lanes: 1 });
        }
        if is(27) {
            let lanes = lanes(is(12), is(13));
            pieces.push(Piece { part: Part::Out, bits: length, lanes });
        }
        if is(28) && !(is(0) && is(27)) {
            let lanes = lanes(ctrl >> 14 & 1 != 0, ctrl >> 15 & 1 != 0);
            pieces.push(Piece { part: Part::Into, bits: length, lanes });
        }
        let bytes = length.div_ceil(8) as usize;
        let out = if !is(27) {
            Vec::new()
        } else if self.has_bus(0x30, 28) {
            self.fetch(carrier::BUS, bytes, space).unwrap_or_default()
        } else {
            let from = if is(25) { 32 } else { 0 };
            let all: Vec<u8> =
                (0..16).flat_map(|k| self.get(WORDS + k * 4).to_le_bytes()).collect();
            all[from..].iter().copied().take(bytes).collect()
        };
        let clock = self.get(base::BUS + 0x0C);
        let cycle = self.clock(0xC4, [40e6, 80e6, super::FAST, 40e6], false);
        let (period, first) = if clock >> 31 != 0 {
            (cycle, cycle / 2.0)
        } else {
            let pre = f64::from((clock >> 18 & 15) + 1) * cycle;
            let n = f64::from((clock >> 12 & 63) + 1);
            // The first half lasts as long as the clock is not at rest.
            (pre * n, pre * f64::from((clock >> 6 & 63) + 1).min(n - 0.5))
        };
        let idle = self.has_bus(0x20, 29);
        let is_second = idle != is(9);
        let seen = self.is_listened(CLOCK) || LINES.iter().any(|s| self.is_listened(*s));
        let setup = if is(7) { (self.get(base::BUS + 0x14) >> 17 & 31) + 1 } else { 0 };
        self.choose(true, now);
        self.put_signal(CLOCK, idle, now);
        let mut next = now as f64 + f64::from(setup) * period;
        if !is_second {
            next += period / 2.0;
        }
        let bus = Bus {
            pieces,
            piece: 0,
            bit: 0,
            phase: 1,
            next,
            period,
            first,
            is_second,
            idle,
            out,
            into: vec![0; if is(28) { bytes } else { 0 }],
            has_asked: false,
        };
        self.bus = bus;
        self.skip_empty();
        if !is_second {
            self.put_data(now);
        }
        if !seen {
            let level = self.input(LINES[1]);
            self.bus.into.fill(if level { 0xFF } else { 0 });
            self.bus_unseen();
        }
        self.set_due(due::BUS, (self.bus.next as u64).max(now + 1));
    }

    /// Whether bytes will do for all that comes now: one wire each way, and a clock whose rising edge
    /// takes the data.
    fn is_plain(&self) -> bool {
        let bus = &self.bus;
        let bits: u32 = bus.pieces.iter().map(|p| p.bits).sum();
        let is_low_first = self.has_bus(0x08, 25) || self.has_bus(0x08, 23);
        let is_one_wire = self.has_bus(0x10, 17);
        let is_known =
            |p: &Piece| p.lanes == 1 && matches!(p.part, Part::Out | Part::Command | Part::Address);
        // A fast one alone, or with what it needs to know before.
        let reads = bus.pieces.last().is_some_and(|p| p.part == Part::Into && p.lanes == 1);
        let sends = bus.pieces.len() - usize::from(reads);
        bus.idle == bus.is_second
            && bits % 8 == 0
            && !is_low_first
            && !is_one_wire
            && bus.pieces[..sends].iter().all(is_known)
            && self.only_pin(CLOCK).is_some()
            && self.only_pin(LINES[0]).is_some()
    }

    /// The bytes on the wire for data, and the first that is wanted back.
    fn on_wire(&self) -> (Vec<u8>, Option<usize>) {
        let bus = &self.bus;
        if let [Piece { part: Part::Out, .. }] = bus.pieces[..] {
            return (bus.out.clone(), (!bus.into.is_empty()).then_some(0));
        }
        let mut bits: Vec<bool> = Vec::new();
        let mut from = (!bus.into.is_empty()).then_some(0);
        for piece in &bus.pieces {
            let value = match piece.part {
                Part::Command => (self.get(base::BUS + 0x18) as u16).to_le_bytes().to_vec(),
                Part::Address => self.get(base::BUS + 0x04).to_be_bytes().to_vec(),
                Part::Out => bus.out.clone(),
                Part::Into | Part::Nothing => {
                    from = Some(bits.len() / 8);
                    vec![if bits.last() == Some(&true) { 0xFF } else { 0 }; bus.into.len()]
                }
            };
            if piece.part == Part::Out && from.is_some() {
                from = Some(bits.len() / 8);
            }
            bits.extend((0..piece.bits).map(|k| self.bit_of(&value, k, false)));
        }
        (bits.chunks(8).map(|b| b.iter().fold(0, |sum, b| sum << 1 | u8::from(*b))).collect(), from)
    }

    pub fn message(&self, speed: f64) -> Option<Message> {
        if !self.bus.has_asked || !self.bus.is_busy() {
            return None;
        }
        let (bytes, from) = self.on_wire();
        Some(Message {
            clock: self.only_pin(CLOCK)?,
            data: self.only_pin(LINES[0])?,
            answers: from.map(|_| self.pin_into(LINES[1])).unwrap_or_default(),
            bytes,
            bit: self.bus.period / speed,
        })
    }

    /// Whoever is on the wires has all bytes.
    pub fn reply(&mut self, answers: &[Option<u8>], now: u64) {
        let (bytes, from) = self.on_wire();
        let level = if self.input(LINES[1]) { 0xFF } else { 0 };
        if let Some(from) = from {
            for (into, answer) in self.bus.into.iter_mut().zip(&answers[from..]) {
                *into = answer.unwrap_or(level);
            }
        }
        let last = bytes.last().is_some_and(|b| b & 1 != 0);
        self.put_signal(LINES[0], last, now);
        self.bus_unseen();
        self.set_due(due::BUS, (self.bus.next as u64).max(now + 1));
    }

    /// Nothing sees the wires, so only the time matters.
    fn bus_unseen(&mut self) {
        let cycles: f64 = self.bus.pieces.iter().map(|p| f64::from(p.bits.div_ceil(p.lanes))).sum();
        self.bus.next += cycles * self.bus.period;
        self.bus.phase = 3;
    }

    /// The pins that choose another chip.
    fn choose(&mut self, is_on: bool, now: u64) {
        let misc = self.get(base::BUS + 0x20);
        for (k, signal) in CHOICES.into_iter().enumerate() {
            let is_chosen = is_on && misc >> k & 1 == 0;
            let is_high_active = misc >> (7 + k) & 1 != 0;
            self.put_signal(signal, is_chosen == is_high_active, now);
        }
    }

    fn skip_empty(&mut self) {
        while self.bus.pieces.get(self.bus.piece).is_some_and(|p| self.bus.bit >= p.bits) {
            self.bus.piece += 1;
            self.bus.bit = 0;
        }
    }

    /// The bit of some bytes that comes at a place.
    fn bit_of(&self, bytes: &[u8], k: u32, low_first: bool) -> bool {
        let byte = bytes.get((k / 8) as usize).copied().unwrap_or(0);
        byte >> if low_first { k % 8 } else { 7 - k % 8 } & 1 != 0
    }

    /// Puts the bits of the cycle that comes on the wires.
    fn put_data(&mut self, now: u64) {
        let Some(piece) = self.bus.pieces.get(self.bus.piece).copied() else { return };
        let low_first = self.has_bus(0x08, 25);
        let is_one_wire = self.has_bus(0x10, 17);
        let mut levels = [None; 4];
        for lane in 0..piece.lanes {
            let k = self.bus.bit + lane;
            let level = match piece.part {
                Part::Command => {
                    let value = self.get(base::BUS + 0x18) as u16;
                    Some(self.bit_of(&value.to_le_bytes(), k, low_first))
                }
                Part::Address => {
                    let value = self.get(base::BUS + 0x04);
                    Some(if low_first {
                        self.bit_of(&value.to_le_bytes(), k, true)
                    } else {
                        self.bit_of(&value.to_be_bytes(), k, false)
                    })
                }
                Part::Out => Some(self.bit_of(&self.bus.out, k, low_first)),
                Part::Nothing | Part::Into => None,
            };
            // The highest bit is on the highest wire.
            levels[(piece.lanes - 1 - lane) as usize] = level;
        }
        let takes_all = piece.part == Part::Into && (piece.lanes > 1 || is_one_wire);
        for (k, signal) in LINES.into_iter().enumerate() {
            let is_used = (k as u32) < piece.lanes;
            // The wire for the answers is only driven if data goes out over it too.
            let drives = if k == 1 {
                is_used && piece.lanes > 1 && !takes_all
            } else {
                !(takes_all && is_used)
            };
            self.set_drives(signal, drives, now);
            match levels[k] {
                Some(level) => self.put_signal(signal, level, now),
                None if k > 1 => self.put_signal(signal, true, now),
                None => {}
            }
        }
    }

    fn take_data(&mut self) {
        let Some(piece) = self.bus.pieces.get(self.bus.piece).copied() else { return };
        let both = piece.part == Part::Out && self.has_bus(0x10, 0) && !self.bus.into.is_empty();
        if piece.part != Part::Into && !both {
            return;
        }
        let low_first = self.has_bus(0x08, 23);
        let is_one_wire = self.has_bus(0x10, 17);
        for lane in 0..piece.lanes {
            let wire = match piece.lanes {
                1 if is_one_wire => 0,
                1 => 1,
                n => n - 1 - lane,
            };
            if self.input(LINES[wire as usize]) {
                let k = self.bus.bit + lane;
                let place = if low_first { k % 8 } else { 7 - k % 8 };
                if let Some(byte) = self.bus.into.get_mut((k / 8) as usize) {
                    *byte |= 1 << place;
                }
            }
        }
    }

    pub(super) fn bus_moves(&mut self, now: u64, space: &mut Space) {
        let at = self.bus.next;
        match self.bus.phase {
            1 if !self.bus.has_asked && self.stop.is_some() => {
                // First what else has just happened has to be seen.
                self.set_due(due::BUS, now + 1);
                return;
            }
            1 if !self.bus.has_asked && self.is_plain() => {
                self.bus.has_asked = true;
                self.stop = Some(Stop::Bytes);
                self.is_urgent = true;
                // Without a reply it goes on by itself.
            }
            1 => {
                self.put_signal(CLOCK, !self.bus.idle, now);
                if self.bus.is_second {
                    self.put_data(now)
                } else {
                    self.take_data()
                }
                self.bus.phase = 2;
                self.bus.next = at + self.bus.first;
            }
            2 => {
                self.put_signal(CLOCK, self.bus.idle, now);
                if self.bus.is_second {
                    self.take_data();
                }
                self.bus.bit += self.bus.pieces.get(self.bus.piece).map_or(1, |p| p.lanes);
                self.skip_empty();
                if !self.bus.is_second {
                    self.put_data(now);
                }
                self.bus.next = at + self.bus.period - self.bus.first;
                self.bus.phase = 1;
                if self.bus.piece >= self.bus.pieces.len() {
                    let user = self.get(base::BUS + 0x10);
                    let hold = self.bits(base::BUS + 0x14, 22, 5);
                    if user >> 6 & 1 != 0 {
                        self.bus.next += f64::from(hold) * self.bus.period;
                    }
                    self.bus.phase = 3;
                }
            }
            3 => {
                if !self.has_bus(0x20, 30) {
                    self.choose(false, now);
                }
                self.set_drives(LINES[1], false, now);
                let into = std::mem::take(&mut self.bus.into);
                self.bus = Bus { phase: 4, idle: self.bus.idle, ..Bus::default() };
                if !into.is_empty() {
                    if self.has_bus(0x30, 27) {
                        self.deliver(carrier::BUS, &into, true, space);
                    } else {
                        let from = if self.has_bus(0x10, 24) { WORDS + 32 } else { WORDS };
                        let limit = if from == WORDS { 64 } else { 32 };
                        self.set_bytes(from, &into[..into.len().min(limit)]);
                    }
                }
                self.set(INTS, self.get(INTS) | DONE);
                self.tell_bus();
                self.set_due(due::BUS, u64::MAX);
                return;
            }
            _ => return,
        }
        self.set_due(due::BUS, (self.bus.next as u64).max(now + 1));
    }

    fn tell_bus(&mut self) {
        let told = self.get(INTS) & self.get(base::BUS + 0x34);
        self.raise(source::BUS, told != 0);
    }

    pub(super) fn read_bus(&self, k: u32) -> u32 {
        match k {
            0x00 => {
                let sends = self.bus.phase != 4 && self.bus.is_busy();
                self.get(base::BUS) & !(3 << 23) | u32::from(sends) << 24
            }
            0x40 => self.get(INTS) & self.get(base::BUS + 0x34),
            _ => self.get(base::BUS + k),
        }
    }

    pub(super) fn write_bus(&mut self, k: u32, value: u32, now: u64, space: &mut Space) {
        let at = base::BUS + k;
        match k {
            0x00 => {
                self.set(at, value & 0x3_FFFF);
                if value >> 24 & 1 != 0 && !self.has_bus(0xE0, 26) {
                    self.begin_bus(now, space);
                } else if value >> 23 & 1 != 0 && !self.bus.is_busy() {
                    self.choose(false, now);
                    self.put_signal(CLOCK, self.has_bus(0x20, 29), now);
                }
            }
            0x30 => self.set(at, value & !(7 << 29)),
            0x38 => self.set(INTS, self.get(INTS) & !value),
            0x40 => {}
            0x44 => self.set(INTS, self.get(INTS) | value),
            0xE0 => self.set(at, value & !(1 << 27)),
            _ => self.set(at, value),
        }
        self.tell_bus();
    }

    pub(super) fn start_bus(&mut self, now: u64) {
        self.bus = Bus { phase: 4, ..Bus::default() };
        self.set_due(due::BUS, u64::MAX);
        self.set_drives(LINES[1], false, now);
        self.choose(false, now);
    }
}
