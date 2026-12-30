//! Four small processors that do nothing but pins, with a memory of 32 instructions for all of them.

use super::io::Wants;
use std::collections::VecDeque;

const MACHINES: usize = 4;
const DEEP: usize = 4;

/// Why a machine doesn't go on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Waits {
    No,
    /// For a word, room for one, or a flag.
    Others,
    Pins,
}

/// What came of an instruction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Did {
    Next,
    Jump,
    /// Another instruction comes at once, so its delay doesn't count.
    Exec,
    Stall(Waits),
}

#[derive(Clone, Debug)]
struct Machine {
    divider: u32,
    exec: u32,
    shift: u32,
    pins: u32,
    is_on: bool,
    pc: u32,
    x: u32,
    y: u32,
    into: u32,
    into_count: u32,
    out: u32,
    out_count: u32,
    /// One that doesn't come from the memory.
    other: Option<u16>,
    /// It has taken bits in and waits for room to hand them on.
    is_full: bool,
    /// It has raised a flag and waits until somebody lowers it.
    has_raised: bool,
    waits: Waits,
    /// Its beats: when the first one was, and how many until the next instruction.
    zero: u64,
    beat: u64,
    at: u64,
    tx: VecDeque<u32>,
    rx: VecDeque<u32>,
}

impl Machine {
    fn new() -> Machine {
        Machine {
            divider: 1 << 16,
            exec: 0x1_F000,
            shift: 0xC_0000,
            pins: 5 << 26,
            is_on: false,
            pc: 0,
            x: 0,
            y: 0,
            into: 0,
            into_count: 0,
            out: 0,
            out_count: 32,
            other: None,
            is_full: false,
            has_raised: false,
            waits: Waits::No,
            zero: 0,
            beat: 0,
            at: u64::MAX,
            tx: VecDeque::new(),
            rx: VecDeque::new(),
        }
    }

    fn by(&self) -> u64 {
        let whole = self.divider >> 16;
        u64::from(if whole == 0 { 65536 } else { whole }) << 8 | u64::from(self.divider >> 8 & 0xFF)
    }

    fn time(&self, beat: u64, period: u64) -> u64 {
        self.zero + (beat * self.by() >> 8) * period
    }

    /// Its first beat from a moment on.
    fn align(&mut self, now: u64, period: u64) {
        let cycles = now.saturating_sub(self.zero).div_ceil(period);
        let mut beat = (cycles << 8).div_ceil(self.by());
        while self.time(beat, period) < now {
            beat += 1;
        }
        self.beat = beat;
        self.at = self.time(beat, period);
    }

    fn deep(&self) -> [usize; 2] {
        match self.shift >> 30 {
            0 => [DEEP, DEEP],
            1 => [2 * DEEP, 0],
            2 => [0, 2 * DEEP],
            _ => [0, 0],
        }
    }

    fn threshold(&self, from: u32) -> u32 {
        match self.shift >> from & 31 {
            0 => 32,
            n => n,
        }
    }

    fn pulls_by_itself(&self) -> bool {
        self.shift >> 17 & 1 != 0
    }

    fn is_empty(&self) -> bool {
        self.out_count >= self.threshold(25)
    }

    fn refill(&mut self) {
        if self.pulls_by_itself()
            && self.is_empty()
            && let Some(word) = self.tx.pop_front()
        {
            (self.out, self.out_count) = (word, 0);
        }
    }

    fn side_count(&self) -> u32 {
        self.pins >> 29
    }
}

#[derive(Clone, Debug)]
pub(super) struct Pio {
    memory: [u16; 32],
    machines: [Machine; MACHINES],
    pub wants: Wants,
    flags: u32,
    debug: u32,
    bypass: u32,
    listens: [u32; 2],
    forced: [u32; 2],
    period: u64,
    number: usize,
    /// Words or flags are others than before, which another one may wait for.
    is_new: bool,
    /// What the instruction that runs does beside: to the directions or the levels, which, from where on
    /// and how many.
    side: Option<(bool, u32, u32, u32)>,
}

/// Puts some bits of a value at pins from a first one on.
fn mapped(value: u32, base: u32, count: u32) -> (u32, u32) {
    let mask = if count >= 32 { !0 } else { (1 << count) - 1 };
    ((value & mask).rotate_left(base), mask.rotate_left(base))
}

impl Pio {
    pub fn new(period: u64, number: usize) -> Pio {
        Pio {
            memory: [0; 32],
            machines: std::array::from_fn(|_| Machine::new()),
            wants: Wants::default(),
            flags: 0,
            debug: 0,
            bypass: 0,
            listens: [0; 2],
            forced: [0; 2],
            period,
            number,
            is_new: false,
            side: None,
        }
    }

    pub fn set_period(&mut self, period: u64, now: u64) {
        self.period = period;
        for m in &mut self.machines {
            m.zero = now;
            if m.is_on && m.waits == Waits::No {
                m.align(now, period);
            }
        }
    }

    pub fn next(&self) -> u64 {
        self.machines.iter().map(|m| m.at).min().unwrap_or(u64::MAX)
    }

    /// The pins have other levels, which it notices two cycles later.
    pub fn stir_pins(&mut self, now: u64) {
        let period = self.period;
        for m in self.machines.iter_mut().filter(|m| m.is_on && m.waits == Waits::Pins) {
            let was = m.at;
            m.align(now + 2 * period, period);
            m.at = m.at.min(was);
        }
    }

    /// Something changed that others may wait for.
    fn stir(&mut self, now: u64) {
        let period = self.period;
        for m in self.machines.iter_mut().filter(|m| m.is_on && m.waits == Waits::Others) {
            m.waits = Waits::No;
            m.align(now, period);
        }
    }

    /// Runs all whose moment it is. `heard` is what the pins were two cycles ago.
    pub fn look(&mut self, now: u64, heard: u32, level: u32) {
        let heard = heard & !self.bypass | level & self.bypass;
        for k in 0..MACHINES {
            if self.machines[k].at <= now {
                self.step(k, heard);
                // Another change is still on its way.
                let m = &mut self.machines[k];
                if m.waits == Waits::Pins && m.is_on && heard != level {
                    m.align(now + self.period, self.period);
                }
            }
        }
        self.settle(now + self.period);
    }

    fn put(&mut self, is_drive: bool, value: u32, base: u32, count: u32) {
        let (value, mask) = mapped(value, base, count);
        let word = if is_drive { &mut self.wants.drives } else { &mut self.wants.out };
        *word = *word & !mask | value;
    }

    fn step(&mut self, k: usize, heard: u32) {
        let (op, is_other) = match self.machines[k].other {
            Some(op) => (op, true),
            None => (self.memory[self.machines[k].pc as usize & 31], false),
        };
        let did = self.run(k, op, heard);
        let m = &mut self.machines[k];
        let side = m.side_count();
        let mut beats = 1;
        match did {
            // It fills itself and tries again with its next beat.
            Did::Stall(Waits::No) => {}
            Did::Stall(waits) => {
                m.waits = waits;
                m.at = u64::MAX;
                return;
            }
            Did::Exec => {
                if !is_other {
                    Pio::go_on(m);
                }
            }
            Did::Jump | Did::Next => {
                if is_other {
                    m.other = None;
                }
                if did == Did::Next && !is_other {
                    Pio::go_on(m);
                }
                beats += u64::from(u32::from(op) >> 8 & 31 & ((1 << (5 - side.min(5))) - 1));
            }
        }
        m.waits = Waits::No;
        m.beat += beats;
        m.at = if m.is_on { m.time(m.beat, self.period) } else { u64::MAX };
    }

    fn go_on(m: &mut Machine) {
        m.pc = if m.pc == m.exec >> 12 & 31 { m.exec >> 7 & 31 } else { (m.pc + 1) & 31 };
    }

    /// The flag that an instruction means.
    fn flag(k: usize, index: u32) -> u32 {
        1 << if index & 16 != 0 { index & 4 | (index + k as u32) & 3 } else { index & 7 }
    }

    fn run(&mut self, k: usize, op: u16, heard: u32) -> Did {
        let op = u32::from(op);
        // What goes along with it, also while it waits.
        let m = &self.machines[k];
        let side = m.side_count();
        if side > 0 {
            let bits = op >> (13 - side.min(5)) & ((1 << side.min(5)) - 1);
            let is_optional = m.exec >> 30 & 1 != 0;
            let count = side.min(5) - u32::from(is_optional);
            if !is_optional || bits >> count & 1 != 0 {
                let (base, is_drive) = (m.pins >> 10 & 31, m.exec >> 29 & 1 != 0);
                self.side = Some((is_drive, bits, base, count));
            }
        }
        let did = self.act(k, op, heard);
        if let Some((is_drive, bits, base, count)) = self.side.take() {
            self.put(is_drive, bits, base, count);
        }
        if op >> 13 != 3 {
            self.machines[k].refill();
        }
        did
    }

    fn act(&mut self, k: usize, op: u32, heard: u32) -> Did {
        let m = &mut self.machines[k];
        let (what, low) = (op >> 5 & 7, op & 31);
        match op >> 13 {
            0 => {
                let jumps = match what {
                    0 => true,
                    1 => m.x == 0,
                    2 => {
                        m.x = m.x.wrapping_sub(1);
                        m.x != !0
                    }
                    3 => m.y == 0,
                    4 => {
                        m.y = m.y.wrapping_sub(1);
                        m.y != !0
                    }
                    5 => m.x != m.y,
                    6 => heard >> (m.exec >> 24 & 31) & 1 != 0,
                    _ => !m.is_empty(),
                };
                if jumps {
                    m.pc = low;
                    return Did::Jump;
                }
            }
            1 => {
                let wants = what >> 2;
                let (is, waits) = match what & 3 {
                    0 => (heard >> low & 1, Waits::Pins),
                    1 => (heard >> ((m.pins >> 15 & 31) + low & 31) & 1, Waits::Pins),
                    _ => (u32::from(self.flags & Pio::flag(k, low) != 0), Waits::Others),
                };
                if is != wants {
                    return Did::Stall(waits);
                }
                if what & 3 == 2 && wants == 1 {
                    self.flags &= !Pio::flag(k, low);
                    self.is_new = true;
                }
            }
            2 => return self.take_in(k, what, low, heard),
            3 => return self.shift_out(k, what, low),
            4 if op & 0x80 == 0 => {
                let if_full = op >> 6 & 1 != 0;
                if if_full && m.into_count < m.threshold(20) {
                    return Did::Next;
                }
                if m.rx.len() >= m.deep()[1] {
                    self.debug |= 1 << k;
                    if op >> 5 & 1 != 0 {
                        return Did::Stall(Waits::Others);
                    }
                } else {
                    m.rx.push_back(m.into);
                    self.is_new = true;
                }
                (m.into, m.into_count) = (0, 0);
            }
            4 => {
                let if_empty = op >> 6 & 1 != 0;
                if if_empty && !m.is_empty() || m.pulls_by_itself() && !m.is_empty() {
                    return Did::Next;
                }
                match m.tx.pop_front() {
                    Some(word) => {
                        m.out = word;
                        self.is_new = true;
                    }
                    None if op >> 5 & 1 != 0 => {
                        self.debug |= 1 << (24 + k);
                        return Did::Stall(Waits::Others);
                    }
                    None => m.out = m.x,
                }
                m.out_count = 0;
            }
            5 => return self.copy(k, what, op >> 3 & 3, op & 7, heard),
            6 => {
                let flag = Pio::flag(k, low);
                if op >> 6 & 1 != 0 {
                    self.flags &= !flag;
                } else if op >> 5 & 1 != 0 {
                    if !m.has_raised {
                        self.flags |= flag;
                        m.has_raised = true;
                        self.is_new = true;
                        return Did::Stall(Waits::Others);
                    }
                    if self.flags & flag != 0 {
                        return Did::Stall(Waits::Others);
                    }
                    m.has_raised = false;
                } else {
                    self.flags |= flag;
                }
                self.is_new = true;
            }
            _ => match what {
                0 | 4 => {
                    let (base, count) = (m.pins >> 5 & 31, m.pins >> 26 & 7);
                    self.put(what == 4, low, base, count);
                }
                1 => m.x = low,
                2 => m.y = low,
                _ => {}
            },
        }
        Did::Next
    }

    fn take_in(&mut self, k: usize, what: u32, count: u32, heard: u32) -> Did {
        let m = &mut self.machines[k];
        let count = if count == 0 { 32 } else { count };
        let by_itself = m.shift >> 16 & 1 != 0;
        // It waits with what it has already taken in, until there is room.
        if !std::mem::take(&mut m.is_full) {
            let value = match what {
                0 => heard.rotate_right(m.pins >> 15 & 31),
                1 => m.x,
                2 => m.y,
                6 => m.into,
                7 => m.out,
                _ => 0,
            };
            let value = if count == 32 { value } else { value & ((1 << count) - 1) };
            m.into = match (count, m.shift >> 18 & 1 != 0) {
                (32, _) => value,
                (_, true) => m.into >> count | value << (32 - count),
                _ => m.into << count | value,
            };
            m.into_count = (m.into_count + count).min(32);
        }
        if by_itself && m.into_count >= m.threshold(20) {
            if m.rx.len() >= m.deep()[1] {
                self.debug |= 1 << k;
                m.is_full = true;
                return Did::Stall(Waits::Others);
            }
            m.rx.push_back(m.into);
            (m.into, m.into_count) = (0, 0);
            self.is_new = true;
        }
        Did::Next
    }

    fn shift_out(&mut self, k: usize, what: u32, count: u32) -> Did {
        let m = &mut self.machines[k];
        let count = if count == 0 { 32 } else { count };
        if m.pulls_by_itself() && m.is_empty() {
            if m.tx.is_empty() {
                self.debug |= 1 << (24 + k);
                return Did::Stall(Waits::Others);
            }
            m.refill();
            self.is_new = true;
            // Filling takes this one, and it goes out with the next.
            return Did::Stall(Waits::No);
        }
        let value = match (count, m.shift >> 19 & 1 != 0) {
            (32, _) => std::mem::take(&mut m.out),
            (_, true) => {
                let value = m.out & ((1 << count) - 1);
                m.out >>= count;
                value
            }
            _ => {
                let value = m.out >> (32 - count);
                m.out <<= count;
                value
            }
        };
        m.out_count = (m.out_count + count).min(32);
        if m.pulls_by_itself() && m.is_empty() && !m.tx.is_empty() {
            m.refill();
            self.is_new = true;
        }
        match what {
            0 | 4 => {
                let is_held = m.exec >> 18 & 1 != 0 && value >> (m.exec >> 19 & 31) & 1 == 0;
                let (base, pins) = (m.pins & 31, m.pins >> 20 & 63);
                if !is_held {
                    self.put(what == 4, value, base, pins);
                }
            }
            1 => m.x = value,
            2 => m.y = value,
            5 => {
                m.pc = value & 31;
                return Did::Jump;
            }
            6 => (m.into, m.into_count) = (value, count),
            7 => {
                m.other = Some(value as u16);
                return Did::Exec;
            }
            _ => {}
        }
        Did::Next
    }

    fn copy(&mut self, k: usize, to: u32, how: u32, from: u32, heard: u32) -> Did {
        let m = &mut self.machines[k];
        let value = match from {
            0 => heard.rotate_right(m.pins >> 15 & 31),
            1 => m.x,
            2 => m.y,
            5 => {
                let level = if m.exec >> 4 & 1 != 0 { m.rx.len() } else { m.tx.len() };
                if (level as u32) < m.exec & 15 { !0 } else { 0 }
            }
            6 => m.into,
            7 => m.out,
            _ => 0,
        };
        let value = match how {
            1 => !value,
            2 => value.reverse_bits(),
            _ => value,
        };
        match to {
            0 => {
                let (base, count) = (m.pins & 31, m.pins >> 20 & 63);
                self.put(false, value, base, count);
            }
            1 => m.x = value,
            2 => m.y = value,
            4 => {
                m.other = Some(value as u16);
                return Did::Exec;
            }
            5 => {
                m.pc = value & 31;
                return Did::Jump;
            }
            6 => (m.into, m.into_count) = (value, 0),
            7 => (m.out, m.out_count) = (value, 0),
            _ => {}
        }
        Did::Next
    }

    /// Those that ask for a word or have one, as the converter for voltages and the others do.
    pub fn asks(&self) -> u64 {
        let mut all = 0;
        for (k, m) in self.machines.iter().enumerate() {
            all |= u64::from(m.tx.len() < m.deep()[0]) << k | u64::from(!m.rx.is_empty()) << (k + 4);
        }
        all << (8 * self.number)
    }

    fn raw(&self) -> u32 {
        let mut all = (self.flags & 15) << 8;
        for (k, m) in self.machines.iter().enumerate() {
            all |= u32::from(!m.rx.is_empty()) << k | u32::from(m.tx.len() < m.deep()[0]) << (k + 4);
        }
        all
    }

    pub fn line(&self, k: usize) -> bool {
        self.raw() & self.listens[k] | self.forced[k] != 0
    }

    /// One bit for each of them.
    fn each(&self, is: impl Fn(&Machine) -> bool) -> u32 {
        self.machines.iter().enumerate().fold(0, |all, (k, m)| all | u32::from(is(m)) << k)
    }

    pub fn read(&mut self, at: u32, quiet: &mut bool, still: &mut u64, now: u64) -> u32 {
        match at {
            0x00 => self.each(|m| m.is_on),
            0x04 => {
                self.each(|m| m.rx.len() >= m.deep()[1])
                    | self.each(|m| m.rx.is_empty()) << 8
                    | self.each(|m| m.tx.len() >= m.deep()[0]) << 16
                    | self.each(|m| m.tx.is_empty()) << 24
            }
            0x08 => self.debug,
            0x0C => self.machines.iter().rev().fold(0, |all, m| {
                all << 8 | (m.rx.len() as u32) << 4 | m.tx.len() as u32
            }),
            0x20..0x30 => {
                *quiet = false;
                let k = (at as usize - 0x20) / 4;
                let word = self.machines[k].rx.pop_front();
                if word.is_none() {
                    self.debug |= 1 << (8 + k);
                }
                self.stir(now);
                word.unwrap_or(0)
            }
            0x30 => self.flags,
            0x38 => self.bypass,
            0x3C => self.wants.out,
            0x40 => self.wants.drives,
            0x44 => 32 << 16 | 4 << 8 | 4,
            0xC8..0x128 => {
                let (k, what) = ((at as usize - 0xC8) / 0x18, (at - 0xC8) % 0x18);
                let m = &self.machines[k];
                *still = (*still).min(if matches!(what, 0x0C | 0x10) { m.at } else { u64::MAX });
                match what {
                    0x00 => m.divider,
                    0x04 => m.exec | u32::from(m.other.is_some()) << 31,
                    0x08 => m.shift,
                    0x0C => m.pc,
                    0x10 => u32::from(m.other.unwrap_or(self.memory[m.pc as usize & 31])),
                    _ => m.pins,
                }
            }
            0x128 => self.raw(),
            0x12C | 0x138 => self.listens[usize::from(at == 0x138)],
            0x130 | 0x13C => self.forced[usize::from(at == 0x13C)],
            0x134 | 0x140 => {
                let k = usize::from(at == 0x140);
                self.raw() & self.listens[k] | self.forced[k]
            }
            _ => 0,
        }
    }

    pub fn write(&mut self, at: u32, value: u32, now: u64, heard: u32) {
        let period = self.period;
        match at {
            0x00 => {
                for k in 0..MACHINES {
                    let m = &mut self.machines[k];
                    if value >> (4 + k) & 1 != 0 {
                        (m.into, m.into_count, m.out_count, m.other, m.has_raised) = (0, 0, 32, None, false);
                        m.is_full = false;
                        m.waits = Waits::No;
                        if m.is_on {
                            m.align(now + period, period);
                        }
                    }
                    if value >> (8 + k) & 1 != 0 {
                        m.zero = now + period;
                        if m.is_on && m.waits == Waits::No {
                            m.align(now + period, period);
                        }
                    }
                    let on = value >> k & 1 != 0;
                    if on && !m.is_on {
                        m.refill();
                        m.waits = Waits::No;
                        m.align(now + period, period);
                    } else if !on {
                        m.at = u64::MAX;
                    }
                    m.is_on = on;
                }
            }
            0x08 => self.debug &= !value,
            0x10..0x20 => {
                let k = (at as usize - 0x10) / 4;
                let m = &mut self.machines[k];
                if m.tx.len() < m.deep()[0] {
                    m.tx.push_back(value);
                    if m.is_on {
                        m.refill();
                    }
                    self.stir(now + period);
                } else {
                    self.debug |= 1 << (16 + k);
                }
            }
            0x30 => {
                self.flags &= !value;
                self.stir(now + period);
            }
            0x34 => {
                self.flags |= value & 0xFF;
                self.stir(now + period);
            }
            0x38 => self.bypass = value,
            0x48..0xC8 => self.memory[(at as usize - 0x48) / 4] = value as u16,
            0xC8..0x128 => {
                let (k, what) = ((at as usize - 0xC8) / 0x18, (at - 0xC8) % 0x18);
                let m = &mut self.machines[k];
                match what {
                    0x00 => {
                        // The round that runs goes to its end first.
                        m.zero = if m.at == u64::MAX { now } else { m.at };
                        m.beat = 0;
                        m.divider = value;
                    }
                    0x04 => m.exec = value & 0x7FFF_FF9F,
                    0x08 => {
                        if (m.shift ^ value) >> 30 != 0 {
                            m.tx.clear();
                            m.rx.clear();
                        }
                        m.shift = value;
                    }
                    0x10 => {
                        m.other = Some(value as u16);
                        m.has_raised = false;
                        m.waits = Waits::No;
                        m.align(now, period);
                        self.step(k, heard);
                        self.settle(now + period);
                    }
                    0x14 => m.pins = value,
                    _ => {}
                }
            }
            0x12C | 0x138 => self.listens[usize::from(at == 0x138)] = value & 0xFFF,
            0x130 | 0x13C => self.forced[usize::from(at == 0x13C)] = value & 0xFFF,
            _ => {}
        }
    }

    /// Wakes those that wait for what another one did just now.
    pub fn settle(&mut self, now: u64) {
        if std::mem::take(&mut self.is_new) {
            self.stir(now);
        }
    }
}
