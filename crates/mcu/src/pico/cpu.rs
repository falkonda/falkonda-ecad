//! A Cortex-M0+: the instructions of ARMv6-M with their cycles, interrupts and sleep.
//!
//! Moments are in ticks, see [`super::TICKS`], as both processors and all parts have clocks of their own.

use super::World;
use crate::arm::interrupts::{Interrupts, number};

const SP: usize = 13;
const LR: usize = 14;
const PC: usize = 15;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Size {
    Byte,
    Half,
    Word,
}

/// Why the program can't go on as it was written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Fault {
    Instruction,
    Address(u32),
    Aligned(u32),
    Break,
    Kind,
    Return,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::Instruction => f.write_str("There is no instruction"),
            Fault::Address(to) => write!(f, "Nothing is at the address {to:#x}, asked for"),
            Fault::Aligned(to) => write!(f, "The address {to:#x} doesn't fit the size of what is there, used"),
            Fault::Break => f.write_str("A breakpoint"),
            Fault::Kind => f.write_str("A jump to a place without code"),
            Fault::Return => f.write_str("A wrong end of an interrupt"),
        }
    }
}

/// The timer inside the core. It counts down to zero, again and again.
#[derive(Clone, Copy, Default, Debug)]
struct Tick {
    control: u32,
    load: u32,
    value: u32,
    /// When it gets to zero next.
    zero: Option<u64>,
}

/// How it was when it came by a place in the program.
#[derive(Clone, Copy, Default, Debug)]
struct Mark {
    is_set: bool,
    pc: u32,
    r: [u32; 15],
    flags: u32,
    at: u64,
    age: u8,
}

#[derive(Clone, Debug)]
pub(super) struct Cpu {
    pub r: [u32; 16],
    pub pc: u32,
    /// The other of the two stack pointers.
    other: u32,
    own_stack: bool,
    is_limited: bool,
    n: bool,
    z: bool,
    c: bool,
    v: bool,
    pub event: bool,
    pub sleeps: bool,
    /// It sleeps until something calls it, and not only for an interrupt.
    pub for_event: bool,
    pub fault: Option<Fault>,
    pub now: u64,
    pub irq: Interrupts,
    tick: Tick,
    mark: Mark,
    /// Something happened since the mark that can change what a loop does.
    pub is_busy: bool,
    pub wants_reset: bool,
    /// It failed while it handled a failure, and does nothing more.
    pub is_dead: bool,
    /// It is held in reset, or waits in what is burnt in until the other one gives it a program.
    pub is_off: bool,
    pub trouble: Option<(u32, Fault)>,
    /// 0 or 1.
    pub which: usize,
}

impl Cpu {
    pub fn new(which: usize, now: u64) -> Cpu {
        Cpu {
            r: [0; 16],
            pc: 0,
            other: 0,
            own_stack: false,
            is_limited: false,
            n: false,
            z: false,
            c: false,
            v: false,
            event: false,
            sleeps: false,
            for_event: false,
            fault: None,
            now,
            irq: Interrupts::new(0xC0, 1 << 9),
            tick: Tick::default(),
            mark: Mark::default(),
            is_busy: true,
            wants_reset: false,
            is_dead: false,
            is_off: true,
            trouble: None,
            which,
        }
    }

    pub fn runs(&self) -> bool {
        !(self.is_off || self.sleeps || self.is_dead)
    }

    /// Goes to a program: its table of interrupts, the end of its stack and where it begins.
    pub fn begin(&mut self, table: u32, stack: u32, to: u32) {
        self.irq.table = table & 0xFFFF_FF00;
        self.r[SP] = stack & !3;
        self.r[LR] = !0;
        self.pc = to & !1;
        self.is_off = false;
        self.is_busy = true;
        if to & 1 == 0 {
            self.fault = Some(Fault::Kind);
        }
    }

    // The timer inside.

    fn tick_step(&self, w: &World) -> u64 {
        if self.tick.control & 4 != 0 { w.parts.period } else { w.parts.micro() }
    }

    fn tick_now(&self, w: &World) -> u32 {
        match self.tick.zero {
            Some(zero) => {
                let left = zero.saturating_sub(self.now).div_ceil(self.tick_step(w)) as u32;
                if left > self.tick.load { 0 } else { left }
            }
            None => self.tick.value,
        }
    }

    fn write_tick(&mut self, at: u32, value: u32, w: &World) {
        self.tick.value = self.tick_now(w);
        match at {
            0x10 => self.tick.control = value & 7 | self.tick.control & 1 << 16,
            0x14 => {
                self.tick.load = value & 0xFF_FFFF;
                if self.tick.zero.is_some() && self.tick.value != 0 {
                    return;
                }
            }
            _ => (self.tick.value, self.tick.control) = (0, self.tick.control & 7),
        }
        let t = self.tick;
        let left = if t.value == 0 { u64::from(t.load) + 1 } else { t.value.into() };
        let runs = t.control & 1 != 0 && t.load != 0;
        self.tick.zero = runs.then(|| self.now + left * self.tick_step(w));
    }

    /// When something happens inside of it.
    pub fn next(&self) -> u64 {
        self.tick.zero.unwrap_or(u64::MAX)
    }

    pub fn look(&mut self, w: &World) {
        let Some(zero) = self.tick.zero.filter(|z| *z <= self.now) else { return };
        self.tick.control |= 1 << 16;
        self.tick.value = 0;
        let whole = (u64::from(self.tick.load) + 1) * self.tick_step(w);
        self.tick.zero = (self.tick.load != 0).then_some(zero + whole);
        if self.tick.control & 2 != 0 {
            self.raise(number::TICK);
        }
    }

    /// The processor's clock is another one from now on.
    pub fn stretch(&mut self, old: u64, new: u64) {
        if let Some(zero) = self.tick.zero.filter(|z| *z > self.now && self.tick.control & 4 != 0) {
            self.tick.zero = Some(self.now + (zero - self.now).div_ceil(old) * new);
        }
    }

    // Memory.

    fn load(&mut self, w: &mut World, at: u32, size: Size) -> u32 {
        if let Some(value) = w.take(at, size) {
            return value;
        }
        if at & match size { Size::Byte => 0, Size::Half => 1, Size::Word => 3 } != 0 {
            self.fault = Some(Fault::Aligned(at));
            return 0;
        }
        let whole = if at >> 24 == 0xE0 {
            self.is_busy = true;
            Some(self.read_core(at & !3, w))
        } else {
            w.parts.is_quiet = true;
            let value = w.read(at & !3, self.which, self.now);
            self.is_busy |= !w.parts.is_quiet;
            value
        };
        let Some(whole) = whole else {
            self.fault = Some(Fault::Address(at));
            return 0;
        };
        let value = whole >> ((at & 3) * 8);
        match size {
            Size::Byte => value & 0xFF,
            Size::Half => value & 0xFFFF,
            Size::Word => value,
        }
    }

    fn store(&mut self, w: &mut World, at: u32, size: Size, value: u32) {
        self.is_busy = true;
        if w.put(at, size, value) {
            return;
        }
        if at & match size { Size::Byte => 0, Size::Half => 1, Size::Word => 3 } != 0 {
            self.fault = Some(Fault::Aligned(at));
            return;
        }
        // The way to the parts repeats what is shorter than a word.
        let whole = match size {
            Size::Byte => (value & 0xFF) * 0x0101_0101,
            Size::Half => (value & 0xFFFF) * 0x1_0001,
            Size::Word => value,
        };
        if at >> 24 == 0xE0 {
            self.write_core(at & !3, whole, w);
        } else if !w.write(at, size, whole, self.which, self.now) {
            self.fault = Some(Fault::Address(at));
        }
    }

    /// Cycles of one that loads or stores: the parts at the processor itself are quicker.
    fn far(at: u32) -> u64 {
        if at >> 28 == 0xD { 1 } else { 2 }
    }

    fn read_core(&mut self, at: u32, w: &World) -> u32 {
        let irq = &self.irq;
        let outer = |bits: u128| (bits >> number::OUTER) as u32;
        match at {
            0xE000_E010 => {
                let value = self.tick.control;
                self.tick.control &= 7;
                value
            }
            0xE000_E014 => self.tick.load,
            0xE000_E018 => self.tick_now(w),
            0xE000_E100 | 0xE000_E180 => outer(irq.enabled),
            0xE000_E200 | 0xE000_E280 => outer(irq.pending),
            0xE000_E400..0xE000_E420 => {
                let k = (at - 0xE000_E400) as usize + 16;
                u32::from_le_bytes([0, 1, 2, 3].map(|i| irq.priority[k + i]))
            }
            0xE000_ED00 => 0x410C_C601,
            0xE000_ED04 => {
                let waits = irq.pending & irq.enabled;
                let first = if waits == 0 { 0 } else { waits.trailing_zeros() };
                let bit = |k: u8| u32::from(irq.pending >> k & 1 != 0);
                u32::from(irq.runs) | first << 12 | u32::from(outer(irq.pending) != 0) << 22
                    | bit(number::LATER) << 28 | bit(number::TICK) << 26 | bit(number::NMI) << 31
            }
            0xE000_ED08 => irq.table,
            0xE000_ED0C => 0xFA05_0000,
            0xE000_ED10 => irq.sleep,
            0xE000_ED14 => 0x208,
            0xE000_ED1C | 0xE000_ED20 => {
                let k = (at - 0xE000_ED18) as usize + 4;
                u32::from_le_bytes([0, 1, 2, 3].map(|i| irq.priority[k + i]))
            }
            0xE000_ED90 => 0x0800,
            _ => 0,
        }
    }

    fn write_core(&mut self, at: u32, value: u32, w: &World) {
        let irq = &mut self.irq;
        let outer = u128::from(value) << number::OUTER;
        let ranks = |irq: &mut Interrupts, k: usize| {
            for i in 0..4 {
                irq.priority[k + i] = value.to_le_bytes()[i] & 0xC0;
            }
        };
        match at {
            0xE000_E010 | 0xE000_E014 | 0xE000_E018 => self.write_tick(at & 0xFF, value, w),
            0xE000_E100 => irq.enabled |= outer,
            0xE000_E180 => irq.enabled &= !outer,
            0xE000_E200 => irq.pending |= outer,
            0xE000_E280 => irq.pending = irq.pending & !outer | irq.lines & outer,
            0xE000_E400..0xE000_E420 => ranks(irq, (at - 0xE000_E400) as usize + 16),
            0xE000_ED04 => {
                let bit = |k: u32| value >> k & 1 != 0;
                if bit(31) {
                    irq.pending |= 1 << number::NMI;
                }
                for (set, clear, which) in [(28, 27, number::LATER), (26, 25, number::TICK)] {
                    if bit(set) {
                        irq.pending |= 1 << which;
                    } else if bit(clear) {
                        irq.pending &= !(1 << which);
                    }
                }
            }
            0xE000_ED08 => irq.table = value & 0xFFFF_FF00,
            0xE000_ED0C if value >> 16 == 0x05FA => self.wants_reset |= value & 4 != 0,
            0xE000_ED10 => irq.sleep = value & 0x16,
            0xE000_ED1C | 0xE000_ED20 => ranks(irq, (at - 0xE000_ED18) as usize + 4),
            _ => {}
        }
        self.irq.see();
    }

    // Interrupts.

    pub fn raise(&mut self, which: u8) {
        self.irq.raise(which);
        // A program can ask to be woken by each one, also by those that it doesn't let in.
        self.event |= self.irq.sleep & 1 << 4 != 0;
    }

    pub fn hold(&mut self, lines: u32) {
        let before = self.irq.pending;
        self.irq.hold(lines.into());
        if self.irq.pending != before {
            self.is_busy = true;
            self.event |= self.irq.sleep & 1 << 4 != 0;
        }
    }

    fn status(&self) -> u32 {
        self.flags() | 1 << 24 | u32::from(self.irq.runs)
    }

    fn flags(&self) -> u32 {
        [self.n, self.z, self.c, self.v].iter().fold(0, |all, bit| all << 1 | u32::from(*bit)) << 28
    }

    fn set_flags(&mut self, status: u32) {
        let bit = |k: u32| status >> k & 1 != 0;
        (self.n, self.z, self.c, self.v) = (bit(31), bit(30), bit(29), bit(28));
    }

    pub fn interrupt(&mut self, w: &mut World) {
        if let Some(which) = self.irq.most_urgent() {
            self.enter(which, w);
        }
    }

    fn enter(&mut self, which: u8, w: &mut World) {
        self.sleeps = false;
        let is_thread = self.irq.runs == 0;
        let to = self.r[SP];
        let odd = to & 4 != 0;
        let to = to.wrapping_sub(32) & !7;
        let r = &self.r;
        let status = self.status() | u32::from(odd) << 9;
        let frame = [r[0], r[1], r[2], r[3], r[12], r[LR], self.pc, status];
        for (k, value) in frame.into_iter().enumerate() {
            self.store(w, to.wrapping_add(k as u32 * 4), Size::Word, value);
        }
        self.r[SP] = to;
        let back = match (is_thread, self.own_stack) {
            (false, _) => 0xFFFF_FFF1,
            (true, false) => 0xFFFF_FFF9,
            (true, true) => 0xFFFF_FFFD,
        };
        if is_thread && self.own_stack {
            std::mem::swap(&mut self.r[SP], &mut self.other);
        }
        self.r[LR] = back;
        self.fault = None;
        self.jump_to_handler(which, w);
        self.now += 15 * w.parts.period;
    }

    fn jump_to_handler(&mut self, which: u8, w: &mut World) {
        self.irq.pending &= !(1 << which);
        self.irq.active |= 1 << which;
        self.irq.runs = which;
        self.irq.see();
        self.event = true;
        self.is_busy = true;
        let to = self.load(w, self.irq.table.wrapping_add(u32::from(which) * 4), Size::Word);
        self.pc = to & !1;
        if to & 1 == 0 {
            self.fault = Some(Fault::Kind);
        }
    }

    fn leave(&mut self, back: u32, w: &mut World) {
        let which = self.irq.runs;
        let (to_thread, own) = (back & 8 != 0, back & 4 != 0);
        if !matches!(back & 15, 1 | 9 | 13) {
            self.fault = Some(Fault::Return);
            return;
        }
        self.irq.active &= !(1 << which);
        self.is_busy = true;
        // A line that is still held asks again.
        self.irq.pending |= self.irq.lines & 1 << which;
        self.irq.see();
        if self.irq.is_due
            && let Some(next) = self.irq.most_urgent()
        {
            self.r[LR] = back;
            self.jump_to_handler(next, w);
            self.now += 8 * w.parts.period;
            return;
        }
        if to_thread && own {
            std::mem::swap(&mut self.r[SP], &mut self.other);
        }
        if to_thread {
            self.own_stack = own;
        }
        let from = self.r[SP];
        for (k, r) in [0, 1, 2, 3, 12, LR].into_iter().enumerate() {
            self.r[r] = self.load(w, from.wrapping_add(k as u32 * 4), Size::Word);
        }
        let pc = self.load(w, from.wrapping_add(24), Size::Word);
        let status = self.load(w, from.wrapping_add(28), Size::Word);
        self.pc = pc & !1;
        self.r[SP] = from.wrapping_add(32) | if status >> 9 & 1 != 0 { 4 } else { 0 };
        self.set_flags(status);
        self.irq.runs = (status & 0x3F) as u8;
        self.event = true;
        self.now += 13 * w.parts.period;
        self.irq.see();
        if to_thread && self.irq.sleep & 2 != 0 {
            self.sleeps = true;
            self.for_event = false;
        }
    }

    /// Tells the program of a fault, or stops for good if that fails too. This core knows only one kind.
    fn fail(&mut self, fault: Fault, w: &mut World) {
        self.trouble.get_or_insert((self.pc, fault));
        let is_worst = self.irq.active & (1 << number::HARD | 1 << number::NMI) != 0;
        if is_worst {
            self.is_dead = true;
        } else {
            self.enter(number::HARD, w);
        }
    }

    fn special(&self, which: u8) -> u32 {
        let process = self.own_stack && self.irq.runs == 0;
        match which {
            0..=7 => {
                let runs = if which & 1 != 0 { u32::from(self.irq.runs) } else { 0 };
                runs | if which & 4 == 0 { self.flags() } else { 0 }
            }
            8 | 9 if (which == 9) == process => self.r[SP],
            8 | 9 => self.other,
            16 => self.irq.primask.into(),
            20 => u32::from(self.is_limited) | u32::from(process) << 1,
            _ => 0,
        }
    }

    fn set_special(&mut self, which: u8, value: u32) {
        let process = self.own_stack && self.irq.runs == 0;
        match which {
            0..=3 => self.set_flags(value),
            8 | 9 if (which == 9) == process => self.r[SP] = value & !3,
            8 | 9 => self.other = value & !3,
            16 => self.irq.primask = value & 1 != 0,
            20 => {
                self.is_limited = value & 1 != 0;
                if self.irq.runs == 0 && process != (value & 2 != 0) {
                    self.own_stack = !process;
                    std::mem::swap(&mut self.r[SP], &mut self.other);
                }
            }
            _ => {}
        }
        self.irq.see();
    }

    // Instructions.

    fn holds(&self, cond: u16) -> bool {
        let holds = match cond >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => self.n == self.v && !self.z,
            _ => return true,
        };
        holds != (cond & 1 != 0)
    }

    fn signs(&mut self, out: u32) -> u32 {
        (self.n, self.z) = (out >> 31 != 0, out == 0);
        out
    }

    fn sum(&mut self, a: u32, b: u32, carry: bool) -> u32 {
        let (half, over) = a.overflowing_add(b);
        let (out, more) = half.overflowing_add(carry.into());
        self.c = over | more;
        self.v = (a ^ out) & (b ^ out) & 1 << 31 != 0;
        self.signs(out)
    }

    /// 0 left, 1 right, 2 right with the sign, 3 round.
    fn shift(&mut self, kind: u16, value: u32, by: u32) -> u32 {
        let (out, carry) = match (kind, by) {
            (_, 0) => (value, self.c),
            (0, 1..=31) => (value << by, value >> (32 - by) & 1 != 0),
            (0, 32) => (0, value & 1 != 0),
            (1, 1..=31) => (value >> by, value >> (by - 1) & 1 != 0),
            (1, 32) => (0, value >> 31 != 0),
            (2, 1..=31) => ((value as i32 >> by) as u32, value >> (by - 1) & 1 != 0),
            (2, _) => ((value as i32 >> 31) as u32, value >> 31 != 0),
            (3, _) => {
                let out = value.rotate_right(by);
                (out, out >> 31 != 0)
            }
            _ => (0, false),
        };
        self.c = carry;
        self.signs(out)
    }

    /// Goes to an address that says by its lowest bit what kind of code is there.
    fn go_kind(&mut self, to: u32, w: &mut World) {
        if to >= 0xF000_0000 && self.irq.runs != 0 {
            return self.leave(to, w);
        }
        if to & 1 == 0 {
            self.fault = Some(Fault::Kind);
        }
        self.pc = to & !1;
    }

    fn math(&mut self, op: u16, d: usize, m: u32) -> bool {
        let a = self.r[d];
        let out = match op {
            0 => self.signs(a & m),
            1 => self.signs(a ^ m),
            2..=4 => self.shift(op - 2, a, m & 0xFF),
            5 => self.sum(a, m, self.c),
            6 => self.sum(a, !m, self.c),
            7 => self.shift(3, a, m & 0xFF),
            8 => {
                self.signs(a & m);
                return false;
            }
            9 => self.sum(!m, 0, true),
            10 => {
                self.sum(a, !m, true);
                return false;
            }
            11 => {
                self.sum(a, m, false);
                return false;
            }
            12 => self.signs(a | m),
            13 => self.signs(a.wrapping_mul(m)),
            14 => self.signs(a & !m),
            _ => self.signs(!m),
        };
        self.r[d] = out;
        true
    }

    /// Runs one instruction. `limit` is when the next thing happens that can change what a loop sees.
    pub fn step(&mut self, w: &mut World, limit: u64) {
        let at = self.pc;
        let Some(op) = w.code(at) else {
            if at < super::rom::SIZE {
                return super::rom::call(self, w);
            }
            return self.fail(self.fault.unwrap_or(Fault::Address(at)), w);
        };
        let ahead = at.wrapping_add(4);
        self.pc = at.wrapping_add(2);
        let low = |k: u16| usize::from(op >> k & 7);
        let imm8 = u32::from(op & 0xFF);
        let mut loops = false;
        let cycles = match op >> 11 {
            0..=2 => {
                let by = u32::from(op >> 6 & 31);
                let kind = op >> 11;
                let by = if by == 0 && kind != 0 { 32 } else { by };
                self.r[low(0)] = self.shift(kind, self.r[low(3)], by);
                1
            }
            3 => {
                let b = if op & 1 << 10 != 0 { u32::from(op >> 6 & 7) } else { self.r[low(6)] };
                let a = self.r[low(3)];
                self.r[low(0)] = if op & 1 << 9 != 0 { self.sum(a, !b, true) } else { self.sum(a, b, false) };
                1
            }
            4 => {
                self.r[low(8)] = self.signs(imm8);
                1
            }
            5 => {
                self.sum(self.r[low(8)], !imm8, true);
                1
            }
            6 => {
                self.r[low(8)] = self.sum(self.r[low(8)], imm8, false);
                1
            }
            7 => {
                self.r[low(8)] = self.sum(self.r[low(8)], !imm8, true);
                1
            }
            8 if op & 1 << 10 == 0 => {
                self.math(op >> 6 & 15, low(0), self.r[low(3)]);
                1
            }
            8 => self.high(op, ahead, w),
            9 => {
                let from = (ahead & !3).wrapping_add(imm8 * 4);
                self.r[low(8)] = self.load(w, from, Size::Word);
                2
            }
            10 | 11 => {
                let to = self.r[low(3)].wrapping_add(self.r[low(6)]);
                let d = low(0);
                match op >> 9 & 7 {
                    0 => self.store(w, to, Size::Word, self.r[d]),
                    1 => self.store(w, to, Size::Half, self.r[d]),
                    2 => self.store(w, to, Size::Byte, self.r[d]),
                    3 => self.r[d] = self.load(w, to, Size::Byte) as i8 as u32,
                    4 => self.r[d] = self.load(w, to, Size::Word),
                    5 => self.r[d] = self.load(w, to, Size::Half),
                    6 => self.r[d] = self.load(w, to, Size::Byte),
                    _ => self.r[d] = self.load(w, to, Size::Half) as i16 as u32,
                }
                Cpu::far(to)
            }
            12..=17 => {
                let off = u32::from(op >> 6 & 31);
                let (size, off) = match op >> 12 {
                    6 => (Size::Word, off * 4),
                    7 => (Size::Byte, off),
                    _ => (Size::Half, off * 2),
                };
                let to = self.r[low(3)].wrapping_add(off);
                if op & 1 << 11 != 0 {
                    self.r[low(0)] = self.load(w, to, size);
                } else {
                    self.store(w, to, size, self.r[low(0)]);
                }
                Cpu::far(to)
            }
            18 | 19 => {
                let to = self.r[SP].wrapping_add(imm8 * 4);
                if op & 1 << 11 != 0 {
                    self.r[low(8)] = self.load(w, to, Size::Word);
                } else {
                    self.store(w, to, Size::Word, self.r[low(8)]);
                }
                2
            }
            20 => {
                self.r[low(8)] = (ahead & !3).wrapping_add(imm8 * 4);
                1
            }
            21 => {
                self.r[low(8)] = self.r[SP].wrapping_add(imm8 * 4);
                1
            }
            22 | 23 => self.mixed(op, w),
            24 => {
                let n = low(8);
                let mut to = self.r[n];
                for k in (0..8).filter(|k| op >> k & 1 != 0) {
                    self.store(w, to, Size::Word, self.r[k]);
                    to = to.wrapping_add(4);
                }
                self.r[n] = to;
                1 + u64::from((op & 0xFF).count_ones())
            }
            25 => {
                let n = low(8);
                let mut from = self.r[n];
                for k in (0..8).filter(|k| op >> k & 1 != 0) {
                    self.r[k] = self.load(w, from, Size::Word);
                    from = from.wrapping_add(4);
                }
                if op >> n & 1 == 0 {
                    self.r[n] = from;
                }
                1 + u64::from((op & 0xFF).count_ones())
            }
            26 | 27 => match op >> 8 & 15 {
                14 => {
                    self.fault = Some(Fault::Instruction);
                    1
                }
                15 => {
                    self.raise(number::SERVICE);
                    if !self.irq.is_due {
                        // Nobody may answer now.
                        self.irq.pending &= !(1 << number::SERVICE);
                        self.fault = Some(Fault::Break);
                    }
                    1
                }
                cond if self.holds(cond) => {
                    self.pc = ahead.wrapping_add_signed(i32::from(op as i8) * 2);
                    loops = op & 0x80 != 0;
                    2
                }
                _ => 1,
            },
            28 => {
                self.pc = ahead.wrapping_add_signed(i32::from((op << 5) as i16 >> 4));
                loops = op & 1 << 10 != 0;
                2
            }
            30 => self.long(op, at, w),
            _ => {
                self.fault = Some(Fault::Instruction);
                1
            }
        };
        self.now += cycles * w.parts.period;
        if let Some(fault) = self.fault.take() {
            self.pc = at;
            return self.fail(fault, w);
        }
        if loops {
            self.skip_waiting(limit, w);
        }
    }

    /// Those that reach all sixteen registers.
    fn high(&mut self, op: u16, ahead: u32, w: &mut World) -> u64 {
        let m = usize::from(op >> 3 & 15);
        let d = usize::from(op & 7 | op >> 4 & 8);
        let value = if m == PC { ahead } else { self.r[m] };
        let old = if d == PC { ahead } else { self.r[d] };
        match op >> 8 & 3 {
            1 => {
                self.sum(old, !value, true);
                1
            }
            3 => {
                if op & 0x80 != 0 {
                    self.r[LR] = self.pc | 1;
                }
                self.go_kind(value, w);
                2
            }
            kind => {
                let out = if kind == 0 { old.wrapping_add(value) } else { value };
                match d {
                    PC => {
                        self.pc = out & !1;
                        return 2;
                    }
                    SP => self.r[SP] = out & !3,
                    _ => self.r[d] = out,
                }
                1
            }
        }
    }

    fn mixed(&mut self, op: u16, w: &mut World) -> u64 {
        let (d, m) = (usize::from(op & 7), self.r[usize::from(op >> 3 & 7)]);
        match op >> 8 & 15 {
            0 => {
                let by = u32::from(op & 0x7F) * 4;
                let sp = self.r[SP];
                self.r[SP] = if op & 0x80 != 0 { sp.wrapping_sub(by) } else { sp.wrapping_add(by) };
                1
            }
            2 => {
                self.r[d] = match op >> 6 & 3 {
                    0 => m as i16 as u32,
                    1 => m as i8 as u32,
                    2 => m & 0xFFFF,
                    _ => m & 0xFF,
                };
                1
            }
            4 | 5 => {
                let count = (op & 0x1FF).count_ones();
                let mut to = self.r[SP].wrapping_sub(count * 4);
                self.r[SP] = to;
                for k in (0..9).filter(|k| op >> k & 1 != 0) {
                    self.store(w, to, Size::Word, self.r[if k == 8 { LR } else { k }]);
                    to = to.wrapping_add(4);
                }
                1 + u64::from(count)
            }
            6 if op & 0xFFEF == 0xB662 => {
                self.irq.primask = op & 1 << 4 != 0;
                self.irq.see();
                self.is_busy = true;
                1
            }
            10 if op >> 6 & 3 != 2 => {
                self.r[d] = match op >> 6 & 3 {
                    0 => m.swap_bytes(),
                    1 => m.swap_bytes().rotate_left(16),
                    _ => (m as u16).swap_bytes() as i16 as u32,
                };
                1
            }
            12 | 13 => {
                let count = u64::from((op & 0x1FF).count_ones());
                let mut from = self.r[SP];
                for k in (0..8).filter(|k| op >> k & 1 != 0) {
                    self.r[k] = self.load(w, from, Size::Word);
                    from = from.wrapping_add(4);
                }
                if op & 1 << 8 == 0 {
                    self.r[SP] = from;
                    return 1 + count;
                }
                let to = self.load(w, from, Size::Word);
                self.r[SP] = from.wrapping_add(4);
                self.go_kind(to, w);
                3 + count
            }
            14 => {
                self.fault = Some(Fault::Break);
                1
            }
            15 if op & 15 == 0 => match op >> 4 & 15 {
                2 => {
                    self.is_busy = true;
                    self.sleeps = !std::mem::take(&mut self.event);
                    self.for_event = true;
                    2
                }
                3 => {
                    self.sleeps = true;
                    self.for_event = false;
                    2
                }
                4 => {
                    self.event = true;
                    w.parts.event = true;
                    1
                }
                _ => 1,
            },
            _ => {
                self.fault = Some(Fault::Instruction);
                1
            }
        }
    }

    /// The few with 32 bits.
    fn long(&mut self, first: u16, at: u32, w: &mut World) -> u64 {
        let second = w.code(at.wrapping_add(2)).unwrap_or(0xFFFF);
        let next = at.wrapping_add(4);
        self.pc = next;
        if second & 0xD000 == 0xD000 {
            let s = u32::from(first >> 10 & 1);
            let i1 = !(u32::from(second >> 13 & 1) ^ s) & 1;
            let i2 = !(u32::from(second >> 11 & 1) ^ s) & 1;
            let far = s << 24 | i1 << 23 | i2 << 22 | u32::from(first & 0x3FF) << 12 | u32::from(second & 0x7FF) << 1;
            self.r[LR] = next | 1;
            self.pc = next.wrapping_add_signed((far << 7) as i32 >> 7);
            return 3;
        }
        match (first, second) {
            (0xF380..=0xF38F, _) if second >> 8 == 0x88 => {
                self.is_busy = true;
                self.set_special(second as u8, self.r[usize::from(first & 15)]);
            }
            (0xF3EF, _) if second >> 12 == 8 => {
                self.r[usize::from(second >> 8 & 15)] = self.special(second as u8);
            }
            (0xF3BF, _) if second >> 8 == 0x8F => {}
            _ => self.fault = Some(Fault::Instruction),
        }
        3
    }

    /// A loop that comes back to exactly how it was, and changed nothing on its way, goes on like that
    /// until something happens. So its rounds up to there don't have to be run.
    fn skip_waiting(&mut self, limit: u64, w: &mut World) {
        self.mark.age = self.mark.age.wrapping_add(1);
        if self.mark.is_set && self.mark.pc == self.pc && !self.is_busy {
            self.mark.is_set = false;
            if self.r[..PC] == self.mark.r && self.flags() == self.mark.flags {
                let end = limit.min(w.parts.still);
                let round = self.now - self.mark.at;
                self.now += end.saturating_sub(self.now) / round * round;
                return;
            }
        }
        // Most loops do something, so not each of them is looked at.
        if self.mark.age % 8 == 0 {
            let mut r = [0; 15];
            r.copy_from_slice(&self.r[..PC]);
            self.mark = Mark { is_set: true, pc: self.pc, r, flags: self.flags(), at: self.now, age: 0 };
            self.is_busy = false;
            w.parts.still = u64::MAX;
        }
    }
}
