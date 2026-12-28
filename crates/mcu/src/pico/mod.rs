//! An RP2040, the chip of the Raspberry Pi Pico: two processors, their memory and the parts around them.
//!
//! Like the [`Avr`](crate::Avr) it runs ahead of the circuit until one of its pins changes or it has to
//! know a voltage. Its large memories go back by themselves, the rest is copied.
//!
//! What it leaves out: the time that the flash takes when something isn't in the store in front of it, and
//! that two who want the same memory at once have to wait.

mod cpu;
mod legs;
mod parts;
mod rom;
mod sio;

use crate::esp::Memory;
use crate::{Firmware, Pin, Stop};
use cpu::{Cpu, Fault, Size};
pub use legs::{is_pico, numbered, pin_of};
use parts::{Parts, Why};

/// Time is counted in parts of a second of which each usual clock has whole ones: at 125 MHz a cycle is
/// 57456 of them.
pub(crate) const TICKS: f64 = 7_182_000_000_000.0;

pub(crate) fn period_of(hz: f64) -> u64 {
    (TICKS / hz).round().max(1.0) as u64
}

const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x4_2000;
/// The same in four pieces, one after the other, which a program may ask for.
const BANKS: u32 = 0x2100_0000;
/// So much is burnt in, from address 0 on.
const BURNT: u32 = 0x4000;
/// The store in front of the flash is memory too, if a program doesn't want it as a store.
const STORE: u32 = 0x1500_0000;
const STORE_SIZE: u32 = 0x4000;
const FLASH: u32 = 0x1000_0000;
/// Where the piece of the flash that begins everything runs.
const BEGINS: u32 = 0x2004_1F00;

#[derive(Debug)]
pub(super) struct World {
    rom: std::sync::Arc<[u8]>,
    flash: Memory,
    ram: Memory,
    parts: Parts,
}

impl World {
    /// Where something is in the memory that can change.
    #[inline(always)]
    fn place_in_ram(at: u32) -> Option<usize> {
        let k = at.wrapping_sub(RAM);
        if k < RAM_SIZE {
            return Some(k as usize);
        }
        World::place_in_others(at)
    }

    #[cold]
    fn place_in_others(at: u32) -> Option<usize> {
        let k = at.wrapping_sub(STORE);
        if k < STORE_SIZE {
            return Some((RAM_SIZE + k) as usize);
        }
        let k = at.wrapping_sub(BANKS);
        let (bank, word) = (k >> 16, k >> 2 & 0x3FFF);
        (bank < 4).then_some((word << 4 | bank << 2 | at & 3) as usize)
    }

    /// The flash is seen four times, in ways that differ only in how they use the store in front of it.
    fn place_in_flash(&self, at: u32) -> Option<usize> {
        (at >> 26 == FLASH >> 26).then_some(at as usize & 0xFF_FFFF & (self.flash.len() - 1))
    }

    /// Quickly, what is only memory.
    #[inline(always)]
    fn take(&self, at: u32, size: Size) -> Option<u32> {
        let (memory, k) = match World::place_in_ram(at) {
            Some(k) => (&self.ram, k),
            None => match self.place_in_flash(at) {
                Some(k) => (&self.flash, k),
                None => return self.take_burnt(at, size),
            },
        };
        match size {
            Size::Byte => Some(memory.byte(k)),
            Size::Half if at & 1 == 0 => Some(memory.half(k)),
            Size::Word if at & 3 == 0 => Some(memory.word(k)),
            _ => None,
        }
    }

    #[cold]
    fn take_burnt(&self, at: u32, size: Size) -> Option<u32> {
        let count = match size {
            Size::Byte => 1,
            Size::Half => 2,
            Size::Word => 4,
        };
        if at >= rom::SIZE || at % count != 0 {
            return None;
        }
        let bytes = &self.rom[at as usize..(at + count) as usize];
        Some(bytes.iter().rev().fold(0, |all, b| all << 8 | u32::from(*b)))
    }

    #[inline(always)]
    fn put(&mut self, at: u32, size: Size, value: u32) -> bool {
        let Some(k) = World::place_in_ram(at) else {
            // The flash can't be written like that. The store in front of it forgets something then. What is
            // burnt in stays as well: the maker's own USB code writes to address 0, and works on a chip.
            return at >> 26 == FLASH >> 26 || at < BURNT;
        };
        match size {
            Size::Byte => self.ram.set_byte(k, value),
            Size::Half if at & 1 == 0 => self.ram.set_half(k, value),
            Size::Word if at & 3 == 0 => self.ram.set_word(k, value),
            _ => return false,
        }
        true
    }

    pub fn read(&mut self, at: u32, which: usize, now: u64) -> Option<u32> {
        self.parts.read(at, which, now)
    }

    fn write(&mut self, at: u32, size: Size, value: u32, which: usize, now: u64) -> bool {
        let count = match size {
            Size::Byte => 1,
            Size::Half => 2,
            Size::Word => 4,
        };
        self.parts.write(at, count, value, which, now)
    }

    #[inline(always)]
    pub fn code(&self, at: u32) -> Option<u16> {
        if let Some(k) = self.place_in_flash(at)
            && self.parts.flash_is_open
        {
            return Some(self.flash.half(k) as u16);
        }
        World::place_in_ram(at).map(|k| self.ram.half(k) as u16)
    }

    // For what is burnt in.

    pub fn peek(&self, at: u32) -> Option<u32> {
        self.take(at, Size::Byte)
    }

    pub fn fill(&mut self, at: u32, byte: u8, count: u32) {
        for k in 0..count.min(RAM_SIZE) {
            self.put(at.wrapping_add(k), Size::Byte, byte.into());
        }
    }

    pub fn copy(&mut self, to: u32, from: u32, count: u32) {
        for k in 0..count.min(1 << 24) {
            let byte = self.take(from.wrapping_add(k), Size::Byte).unwrap_or(0);
            self.put(to.wrapping_add(k), Size::Byte, byte);
        }
    }

    /// Cycles that it takes: 45 ms for each 4 KiB, or 150 ms for each 64 KiB, as a W25Q does it.
    pub fn erase(&mut self, at: u32, count: u32) -> u64 {
        let from = at as usize & !0xFFF;
        self.flash.fill(from, count as usize, 0xFF);
        let long = f64::from(count >> 16) * 150e-3 + f64::from(count >> 12 & 15) * 45e-3;
        (long * self.parts.hz()) as u64
    }

    /// 0.4 ms for each 256 bytes. What is no longer erased can only lose bits.
    pub fn program(&mut self, at: u32, from: u32, count: u32) -> u64 {
        for k in 0..count {
            let byte = self.take(from.wrapping_add(k), Size::Byte).unwrap_or(0xFF);
            let to = (at.wrapping_add(k)) as usize & (self.flash.len() - 1);
            self.flash.set_byte(to, self.flash.byte(to) & byte);
        }
        (f64::from(count.div_ceil(256)) * 0.4e-3 * self.parts.hz()) as u64
    }

    // For what moves words by itself.

    fn fetch(&mut self, at: u32, size: Size, now: u64) -> u32 {
        if let Some(value) = self.take(at, size) {
            return value;
        }
        let whole = self.parts.read(at & !3, 0, now).unwrap_or(0);
        match size {
            Size::Byte => whole >> ((at & 3) * 8) & 0xFF,
            Size::Half => whole >> ((at & 2) * 8) & 0xFFFF,
            Size::Word => whole,
        }
    }

    fn place(&mut self, at: u32, size: Size, value: u32, now: u64) {
        if self.put(at, size, value) {
            return;
        }
        let whole = match size {
            Size::Byte => (value & 0xFF) * 0x0101_0101,
            Size::Half => (value & 0xFFFF) * 0x1_0001,
            Size::Word => value,
        };
        self.write(at, size, whole, 0, now);
    }

    /// What is burnt in looks for a program in the flash. Gives where it begins.
    fn find_program(&mut self) -> bool {
        let sum = self.flash.bytes[..252].iter().fold(!0u32, |sum, b| {
            (0..8).fold(sum ^ u32::from(*b) << 24, |s, _| s << 1 ^ if s >> 31 != 0 { 0x04C1_1DB7 } else { 0 })
        });
        if sum != self.flash.word(252) {
            return false;
        }
        self.copy(BEGINS, FLASH, 256);
        true
    }
}

/// How it was at a moment.
#[derive(Clone, Debug)]
pub struct PicoKept {
    at: [u64; 2],
    cpus: [Cpu; 2],
    parts: Parts,
    calls: [u32; 4],
    second_was_off: bool,
}

/// The chip with its program.
#[derive(Debug)]
pub struct Pico {
    cpus: [Cpu; 2],
    w: World,
    quartz: Option<f64>,
    /// What the second processor has been told so far to begin: how many words, and three of them.
    calls: [u32; 4],
    second_was_off: bool,
}

impl Clone for Pico {
    fn clone(&self) -> Pico {
        let w = World {
            rom: self.w.rom.clone(),
            flash: self.w.flash.clone(),
            ram: self.w.ram.clone(),
            parts: self.w.parts.clone(),
        };
        Pico { cpus: self.cpus.clone(), w, quartz: self.quartz, calls: self.calls, second_was_off: self.second_was_off }
    }
}

impl Pico {
    /// `flash` is what is in the flash from its first byte on, and `size` how much fits.
    pub fn new(flash: &[u8], size: usize, quartz: Option<f64>) -> Pico {
        let mut memory = Memory::new(size, 0xFF);
        memory.put(0, flash);
        let w = World {
            rom: rom::image().into(),
            flash: memory,
            ram: Memory::new((RAM_SIZE + STORE_SIZE) as usize, 0),
            parts: Parts::new(quartz, size as u32),
        };
        Pico { cpus: [Cpu::new(0, 0), Cpu::new(1, 0)], w, quartz, calls: [0; 4], second_was_off: true }
    }

    /// Puts a program in, in any form in which the tools write it.
    pub fn start(firmware: &Firmware, quartz: Option<f64>) -> Result<Pico, String> {
        const LARGEST: usize = 16 << 20;
        let from = if firmware.is_plain { 0 } else { FLASH };
        let flash = firmware.image(from, LARGEST);
        if firmware.outside(from, LARGEST) > 0 {
            return Err(if flash.is_empty() {
                "This program runs from memory, not from the flash. Build it for the flash.".to_owned()
            } else {
                "A part of this program belongs somewhere else than in the flash of an RP2040.".to_owned()
            });
        }
        let size = flash.len().next_power_of_two().max(2 << 20);
        let mut pico = Pico::new(&flash, size, quartz);
        if flash.len() < 256 || !pico.w.find_program() {
            return Err("This program is for another kind of processor than RP2040, or lacks its beginning (boot2).".to_owned());
        }
        Ok(pico)
    }

    pub fn keep(&mut self) -> PicoKept {
        PicoKept {
            at: [self.w.ram.keep(), self.w.flash.keep()],
            cpus: self.cpus.clone(),
            parts: self.w.parts.clone(),
            calls: self.calls,
            second_was_off: self.second_was_off,
        }
    }

    pub fn go_back(&mut self, kept: &PicoKept) {
        self.w.ram.go_back(kept.at[0]);
        self.w.flash.go_back(kept.at[1]);
        self.cpus.clone_from(&kept.cpus);
        self.w.parts.clone_from(&kept.parts);
        self.calls = kept.calls;
        self.second_was_off = kept.second_was_off;
    }

    pub fn forget(&mut self, before: &PicoKept) {
        self.w.ram.forget(before.at[0]);
        self.w.flash.forget(before.at[1]);
    }

    fn reset(&mut self, why: Why) {
        let now = self.time();
        if why == Why::Power {
            let size = self.w.ram.len();
            self.w.ram.fill(0, size, 0);
        }
        self.w.parts.reset(self.quartz, why, now);
        self.cpus = [Cpu::new(0, now), Cpu::new(1, now)];
        self.calls = [0; 4];
        self.second_was_off = true;
    }

    /// Begins again, after it had no power or was held in reset.
    pub fn restart(&mut self, is_power: bool) {
        self.reset(if is_power { Why::Power } else { Why::Pin });
    }

    /// How far it is.
    fn time(&self) -> u64 {
        let runs = self.cpus.iter().filter(|c| c.runs()).map(|c| c.now).min();
        // While none does anything, the last one that did tells.
        let rests = || self.cpus.iter().map(|c| c.now).max().unwrap_or(0);
        runs.unwrap_or_else(rests).max(self.w.parts.done)
    }

    pub fn now(&self) -> f64 {
        self.time() as f64 / TICKS
    }

    pub fn changed(&self) -> f64 {
        self.w.parts.changed as f64 / TICKS
    }

    pub fn hz(&self) -> f64 {
        self.w.parts.hz()
    }

    /// It waits for a new program over its cable, as its button was held at the start.
    pub fn waits(&self) -> bool {
        self.w.parts.waits_for_cable
    }

    /// What is burnt in begins, some time after the reset.
    fn begin(&mut self) {
        let parts = &mut self.w.parts;
        parts.starts = u64::MAX;
        let now = parts.done;
        self.cpus[0].now = now;
        let [magic, check, stack, to] = parts.left_behind();
        if magic == 0xB007_C0D3 && check == to ^ 0xB007_C0D3u32.wrapping_neg() {
            // The program has said where it goes on.
            parts.forget_left();
            self.cpus[0].begin(0, stack, to | 1);
            return;
        }
        if parts.is_for_cable() || !self.w.find_program() {
            self.w.parts.waits_for_cable = true;
            return;
        }
        self.cpus[0].begin(0, 0x2004_2000 - 0x800, BEGINS | 1);
        self.cpus[0].r[14] = 0;
    }

    /// What the second processor does until it has a program: it answers each word, and begins after six.
    fn answer_calls(&mut self) {
        while self.cpus[1].is_off
            && !self.w.parts.second_is_off
            && let Some(word) = self.w.parts.sio.mail[1].pop_front()
        {
            let k = &mut self.calls[0];
            match *k {
                0 | 1 if word == 0 => *k = 1,
                1 if word == 1 => *k = 2,
                2..=3 => {
                    self.calls[*k as usize - 1] = word;
                    self.calls[0] += 1;
                }
                4 => {
                    self.calls[3] = word;
                    self.calls[0] = 0;
                    let [_, table, stack, to] = self.calls;
                    self.cpus[1] = Cpu::new(1, self.cpus[0].now);
                    self.cpus[1].begin(table, stack, to);
                    self.cpus[1].irq.table = table;
                    self.cpus[1].r[14] = rom::waits_at();
                }
                _ => *k = 0,
            }
            self.w.parts.sio.mail[0].push_back(word);
            self.cpus[0].event = true;
            self.w.parts.is_new = true;
        }
    }

    /// Runs until a moment, or until the world around it has to know something.
    pub fn run(&mut self, until: f64) -> Stop {
        let last = (until * TICKS + 0.5).max(0.0) as u64;
        loop {
            if let Some(stop) = self.w.parts.stop.take() {
                return stop;
            }
            if let Some(by_program) = self.w.parts.wants_reset.take() {
                self.reset(Why::Guard(by_program));
                continue;
            }
            for k in 0..2 {
                if self.cpus[k].wants_reset {
                    self.reset(Why::Guard(true));
                }
            }
            if self.w.parts.is_new {
                self.see(self.time());
                if self.w.parts.stop.is_some() {
                    continue;
                }
            }
            if let Some(stop) = self.see_need() {
                return stop;
            }
            if self.w.parts.is_dormant() {
                let now = self.time();
                if self.w.parts.wakes_up(now) {
                    continue;
                }
                self.w.parts.waited += last.saturating_sub(now);
                self.w.parts.done = last.max(now);
                self.cpus.iter_mut().for_each(|c| c.now = c.now.max(last));
                return Stop::Time;
            }
            self.wake();
            let active = match (self.cpus[0].runs(), self.cpus[1].runs()) {
                (true, true) => Some(usize::from(self.cpus[1].now < self.cpus[0].now)),
                (true, _) => Some(0),
                (_, true) => Some(1),
                _ => None,
            };
            let ticks = |c: &Cpu| if c.is_off || c.is_dead { u64::MAX } else { c.next() };
            let next = self.w.parts.next.min(ticks(&self.cpus[0])).min(ticks(&self.cpus[1]));
            let now = active.map_or(u64::MAX, |k| self.cpus[k].now);
            if next <= now && next <= last {
                self.happen(next);
                continue;
            }
            if now >= last {
                self.rest_until(last);
                return Stop::Time;
            }
            let Some(k) = active else { continue };
            let other = &self.cpus[1 - k];
            // What it waits for may come from the other one.
            let mut limit = next.min(last);
            if other.runs() {
                limit = limit.min(other.now);
            }
            if self.cpus[k].irq.is_due {
                self.cpus[k].interrupt(&mut self.w);
            } else {
                self.cpus[k].step(&mut self.w, limit);
            }
        }
    }

    /// Nothing runs up to there.
    fn rest_until(&mut self, last: u64) {
        let from = self.time();
        if self.cpus.iter().all(|c| !c.runs()) {
            self.w.parts.waited += last.saturating_sub(from);
        }
        for c in self.cpus.iter_mut().filter(|c| !c.runs()) {
            c.now = c.now.max(last);
        }
    }

    /// The next thing inside happens, at its own moment.
    fn happen(&mut self, at: u64) {
        self.rest_until(at);
        let parts = &mut self.w.parts;
        if parts.next <= at {
            let (starts, moves) = (parts.starts <= at, parts.dma.next <= at);
            parts.look(at);
            if moves {
                parts::dma::go_on(&mut self.w, at);
            }
            if starts {
                self.begin();
            }
        }
        parts_done(&mut self.w.parts, at);
        for k in 0..2 {
            if self.cpus[k].next() <= at {
                self.cpus[k].look(&self.w);
            }
        }
        if self.w.parts.is_new {
            self.see(at);
        }
    }

    /// Something is new, so everybody looks at it.
    fn see(&mut self, now: u64) {
        self.answer_calls();
        if self.w.parts.second_is_off && !self.cpus[1].is_off {
            self.cpus[1] = Cpu::new(1, now);
        }
        if self.w.parts.second_is_off {
            self.calls = [0; 4];
            self.second_was_off = true;
        } else if std::mem::take(&mut self.second_was_off) {
            // It empties its mail and says that it is ready.
            self.w.parts.sio.mail[1].clear();
            self.w.parts.sio.mail[0].push_back(0);
            self.cpus[0].event = true;
        }
        self.w.parts.settle(now);
        if let Some((old, new)) = self.w.parts.stretched.take() {
            self.cpus.iter_mut().for_each(|c| c.stretch(old, new));
        }
        let lines = self.w.parts.lines;
        for (c, lines) in self.cpus.iter_mut().zip(lines) {
            c.hold(lines);
        }
    }

    fn wake(&mut self) {
        if std::mem::take(&mut self.w.parts.event) {
            self.cpus.iter_mut().for_each(|c| c.event = true);
        }
        let done = self.w.parts.done;
        for c in self.cpus.iter_mut().filter(|c| c.sleeps && !c.is_off) {
            let is_called = c.for_event && std::mem::take(&mut c.event);
            if is_called || c.irq.is_due || c.irq.wakes() {
                c.sleeps = false;
                c.now = c.now.max(done);
            }
        }
    }

    // Its current.

    fn see_need(&mut self) -> Option<Stop> {
        if !std::mem::take(&mut self.w.parts.need_is_new) {
            return None;
        }
        self.weigh().then_some(Stop::Power)
    }

    fn weigh(&mut self) -> bool {
        let need = self.w.parts.need();
        let (now, waited) = (self.now(), self.w.parts.waited as f64 / TICKS);
        self.w.parts.meter.change(now, waited, need)
    }

    /// The charge that it has taken since its first start, in ampere seconds, and its current now.
    pub fn charge(&mut self) -> (f64, f64) {
        self.weigh();
        let need = self.w.parts.meter.need;
        let sleeps = self.cpus.iter().all(|c| c.sleeps || c.is_off);
        let waited = self.w.parts.waited as f64 / TICKS;
        (self.w.parts.meter.charge(self.now(), waited), if sleeps { need.waits } else { need.works })
    }

    /// Whether all its clocks stand still. That a program waits for the next beat of a timer is no sleep.
    pub fn is_asleep(&self) -> bool {
        self.w.parts.is_dormant()
    }

    // The board.

    pub fn watch(&mut self, pins: u128) {
        self.w.parts.watch(pins);
    }

    pub fn set_level(&mut self, pin: usize, level: bool) {
        let now = self.time();
        self.w.parts.set_level(pin, level, now);
    }

    pub fn pin(&self, pin: usize) -> Pin {
        self.w.parts.pin(pin)
    }

    pub fn give(&mut self, part: f64) {
        self.w.parts.give(part);
    }

    pub fn said(&mut self) -> Vec<u8> {
        self.w.parts.take_said()
    }

    pub fn hear(&mut self, bytes: &[u8]) {
        let now = self.time();
        self.w.parts.hear(bytes, now);
    }

    pub fn be_one_of(&mut self, number: u32) {
        self.w.parts.be_one_of(number);
    }

    pub fn misses(&self) -> Vec<&'static str> {
        self.w.parts.misses()
    }

    /// The first thing that went wrong, and where.
    pub fn trouble(&self) -> Option<String> {
        self.cpus.iter().find_map(|c| c.trouble).map(|(at, fault): (u32, Fault)| format!("{fault} at {at:#x}"))
    }

    /// The registers of both processors, to look for mistakes.
    pub fn state(&self) -> String {
        let one = |c: &Cpu| {
            let r: Vec<String> = c.r.iter().map(|x| format!("{x:08x}")).collect();
            format!(
                "pc {:08x} runs {} sleeps {} off {} dead {} at {}\n{}",
                c.pc, c.irq.runs, c.sleeps, c.is_off, c.is_dead, c.now, r.join(" ")
            )
        };
        self.cpus.iter().map(one).collect::<Vec<_>>().join("\n")
    }
}

fn parts_done(parts: &mut Parts, at: u64) {
    parts.done = parts.done.max(at);
}
