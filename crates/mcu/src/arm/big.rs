//! What a Cortex-M4 has beyond an M3: instructions that work on two or four numbers in a register at once, and
//! those for numbers with a point. Taken apart here, and what they do.

use super::float::{self, INVALID};
use super::ops::{Mode, PC, Size, ZERO, part};
use super::{Arm, Fault, LR, SP};

/// How two pairs of numbers, or two fours, come together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Both {
    /// Four bytes, then two halves.
    AddBytes,
    Add,
    /// The halves of the second one change places: the upper ones are added, or subtracted.
    AddSub,
    SubBytes,
    Sub,
    SubAdd,
}

/// What becomes of a result that doesn't fit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Fit {
    /// It is cut, and the flags `GE` tell about it.
    Tells,
    Stops,
    Halves,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Point {
    Add,
    Sub,
    Mul,
    NegMul,
    Div,
    /// Rounded after the product and after the sum. The names say what happens to the product.
    ThenAdd,
    ThenSub,
    /// Those that turn the sum around as well.
    NegThenAdd,
    NegThenSub,
    /// Rounded once.
    AndAdd,
    AndSub,
    NegAndAdd,
    NegAndSub,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Alone {
    Move,
    Abs,
    Neg,
    Root,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum More {
    Both { both: Both, fit: Fit, signed: bool, d: u8, n: u8, m: u8 },
    /// Byte by byte from one of the two, by the flags `GE`.
    Choose { d: u8, n: u8, m: u8 },
    /// Stops at the ends. The second one may be doubled first.
    AddStops { doubles: bool, subtracts: bool, d: u8, n: u8, m: u8 },
    ExtendTwo { signed: bool, d: u8, n: u8, m: u8, by: u8 },
    /// Halves times halves. `a` is added.
    Halves { high_n: bool, high_m: bool, d: u8, n: u8, m: u8, a: u8 },
    /// A word times a half, without the lowest 16 bits.
    WordHalf { high: bool, d: u8, n: u8, m: u8, a: u8 },
    /// Two products of halves at once.
    Pairs { subtracts: bool, swaps: bool, d: u8, n: u8, m: u8, a: u8 },
    /// The upper half of a long product.
    Upper { subtracts: bool, rounds: bool, d: u8, n: u8, m: u8, a: u8 },
    LongHalves { high_n: bool, high_m: bool, low: u8, high: u8, n: u8, m: u8 },
    LongPairs { subtracts: bool, swaps: bool, low: u8, high: u8, n: u8, m: u8 },
    LongTwice { low: u8, high: u8, n: u8, m: u8 },
    Differences { d: u8, n: u8, m: u8, a: u8 },
    StopTwo { signed: bool, d: u8, n: u8, bits: u8 },
    Pack { high: bool, d: u8, n: u8, m: u8, by: u8 },

    Point { does: Point, d: u8, n: u8, m: u8 },
    Alone { does: Alone, d: u8, m: u8 },
    /// The number stands in the instruction, in eight bits.
    Fixed { d: u8, v: u8 },
    /// `m` is [`ZERO`] times two if it is held against zero.
    Compare { loud: bool, d: u8, m: u8 },
    ToWhole { signed: bool, rounds: bool, d: u8, m: u8 },
    FromWhole { signed: bool, d: u8, m: u8 },
    /// Whole numbers with some bits behind the point.
    Behind { from_point: bool, signed: bool, wide: bool, d: u8, behind: u8 },
    Half { to_half: bool, high: bool, d: u8, m: u8 },
    LoadPoint { loads: bool, first: u8, count: u8, n: u8, off: i16, mode: Mode },
    /// Between the two kinds of registers.
    Across { to_core: bool, t: u8, s: u8 },
    AcrossTwo { to_core: bool, t: u8, u: u8, s: u8 },
    Status { reads: bool, t: u8 },
}

/// Held against zero, and not against a register.
pub(super) const NONE: u8 = 0xFF;

const _: () = assert!(size_of::<More>() <= 8 && ZERO == 16 && LR == 14);

/// Takes a long instruction apart that only the larger ones have.
pub(super) fn decode(w: u16, x: u16) -> Option<More> {
    let (n, a, d, m) = (part(w, 0, 4), part(x, 12, 4), part(x, 8, 4), part(x, 0, 4));
    let (kind, low) = (w >> 4 & 15, x >> 4 & 15);
    let bit = |k: u16| x >> k & 1 != 0;
    match w >> 4 {
        0xEAC if x & 0x8010 == 0 => {
            let by = part(x, 12, 3) << 2 | part(x, 6, 2);
            Some(More::Pack { high: bit(5), d, n, m, by })
        }
        0xF32 | 0xF3A if x & 0xF0F0 == 0 => {
            let signed = kind == 2;
            Some(More::StopTwo { signed, d, n, bits: m + u8::from(signed) })
        }
        0xFA2 | 0xFA3 if x & 0xF080 == 0xF080 => {
            let n = if n == PC { ZERO } else { n };
            Some(More::ExtendTwo { signed: kind == 2, d, n, m, by: part(x, 4, 2) * 8 })
        }
        0xFA8..=0xFAE if x & 0xF080 == 0xF000 => {
            let both = match kind & 7 {
                0 => Both::AddBytes,
                1 => Both::Add,
                2 => Both::AddSub,
                4 => Both::SubBytes,
                5 => Both::Sub,
                6 => Both::SubAdd,
                _ => return None,
            };
            let fit = *[Fit::Tells, Fit::Stops, Fit::Halves].get(usize::from(low & 3))?;
            Some(More::Both { both, fit, signed: low & 4 == 0, d, n, m })
        }
        0xFA8 if x & 0xF0C0 == 0xF080 => Some(More::AddStops { doubles: bit(4), subtracts: bit(5), d, n, m }),
        0xFAA if x & 0xF0F0 == 0xF080 => Some(More::Choose { d, n, m }),
        0xFB1..=0xFB7 => {
            let a = if a == PC { ZERO } else { a };
            Some(match (kind, low) {
                (1, 0..=3) => More::Halves { high_n: bit(5), high_m: bit(4), d, n, m, a },
                (2 | 4, 0 | 1) => More::Pairs { subtracts: kind == 4, swaps: bit(4), d, n, m, a },
                (3, 0 | 1) => More::WordHalf { high: bit(4), d, n, m, a },
                (5 | 6, 0 | 1) => More::Upper { subtracts: kind == 6, rounds: bit(4), d, n, m, a },
                (7, 0) => More::Differences { d, n, m, a },
                _ => return None,
            })
        }
        0xFBC | 0xFBD | 0xFBE => {
            let (low_at, high) = (a, d);
            Some(match (kind, low) {
                (12, 8..=11) => More::LongHalves { high_n: bit(5), high_m: bit(4), low: low_at, high, n, m },
                (12 | 13, 12 | 13) => More::LongPairs { subtracts: kind == 13, swaps: bit(4), low: low_at, high, n, m },
                (14, 6) => More::LongTwice { low: low_at, high, n, m },
                _ => return None,
            })
        }
        0xEC0..=0xEEF if x & 0xE00 == 0xA00 => point(w, x),
        _ => None,
    }
}

/// Those for numbers with a point.
fn point(w: u16, x: u16) -> Option<More> {
    let is_wide = x & 0x100 != 0;
    let n = part(w, 0, 4);
    // Four bits and one more, which stands somewhere else.
    let d = part(x, 12, 4) << 1 | part(w, 6, 1);
    let m = part(x, 0, 4) << 1 | part(x, 5, 1);
    let of_n = n << 1 | part(x, 7, 1);
    if w >> 8 != 0xEE {
        let (before, up, moves, loads) = (w & 0x100 != 0, w & 0x80 != 0, w & 0x20 != 0, w & 0x10 != 0);
        if !before && !up {
            // Two registers at once.
            let s = if is_wide { part(x, 0, 4) << 1 | part(x, 5, 1) << 5 } else { m };
            let is_it = w & 0x60 == 0x40 && x & 0xD0 == 0x10 && s < 31;
            return is_it.then_some(More::AcrossTwo { to_core: loads, t: part(x, 12, 4), u: n, s });
        }
        let first = if is_wide { part(x, 12, 4) << 1 | part(w, 6, 1) << 5 } else { d };
        let words = (x & 0xFF) as i16;
        let (count, off, mode) = match (before, up, moves) {
            (true, _, false) => (1 + u8::from(is_wide), if up { words * 4 } else { words * -4 }, Mode::Stays),
            (false, true, _) => ((words & if is_wide { !1 } else { !0 }) as u8, words * 4, if moves { Mode::After } else { Mode::Stays }),
            (true, false, true) => ((words & if is_wide { !1 } else { !0 }) as u8, words * -4, Mode::Before),
            _ => return None,
        };
        // Several from the address on don't move by themselves.
        let off = if !before && !moves { 0 } else { off };
        let fits = count > 0 && u32::from(first) + u32::from(count) <= 32;
        return fits.then_some(More::LoadPoint { loads, first, count, n, off, mode });
    }
    if x & 0x10 != 0 {
        let (t, to_core) = (part(x, 12, 4), w & 0x10 != 0);
        return match (is_wide, w >> 5 & 7) {
            (false, 0) if x & 0x6F == 0 => Some(More::Across { to_core, t, s: of_n }),
            (false, 7) if n == 1 => Some(More::Status { reads: to_core, t }),
            // One half of a register of 64 bits.
            (true, k @ (0 | 1)) if x & 0xEF == 0 => Some(More::Across { to_core, t, s: n << 1 | k as u8 }),
            _ => None,
        };
    }
    let second = x & 0x40 != 0;
    let two = |does| (!is_wide).then_some(More::Point { does, d, n: of_n, m });
    match (w >> 4 & 11, second) {
        (0, false) => two(Point::ThenAdd),
        (0, true) => two(Point::ThenSub),
        (1, false) => two(Point::NegThenSub),
        (1, true) => two(Point::NegThenAdd),
        (2, false) => two(Point::Mul),
        (2, true) => two(Point::NegMul),
        (3, false) => two(Point::Add),
        (3, true) => two(Point::Sub),
        (8, false) => two(Point::Div),
        (9, false) => two(Point::NegAndSub),
        (9, true) => two(Point::NegAndAdd),
        (10, false) => two(Point::AndAdd),
        (10, true) => two(Point::AndSub),
        (11, false) if !is_wide => Some(More::Fixed { d, v: n << 4 | part(x, 0, 4) }),
        (11, true) => {
            let high = x & 0x80 != 0;
            let alone = |does| Some(More::Alone { does, d, m });
            match n {
                10 | 11 | 14 | 15 => {
                    let wide = high;
                    let behind = (if wide { 32u8 } else { 16 }).checked_sub(m)?;
                    let (from_point, signed) = (n >= 14, n & 1 == 0);
                    // Registers of 64 bits aren't worked with.
                    (!is_wide).then_some(More::Behind { from_point, signed, wide, d, behind })
                }
                _ if is_wide => None,
                0 if high => alone(Alone::Abs),
                0 => alone(Alone::Move),
                1 if high => alone(Alone::Root),
                1 => alone(Alone::Neg),
                2 | 3 => Some(More::Half { to_half: n == 3, high, d, m }),
                4 => Some(More::Compare { loud: high, d, m }),
                5 => Some(More::Compare { loud: high, d, m: NONE }),
                8 => Some(More::FromWhole { signed: high, d, m }),
                12 | 13 => Some(More::ToWhole { signed: n == 13, rounds: !high, d, m }),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The unit for numbers with a point.
#[derive(Clone, Debug)]
pub(super) struct Unit {
    pub s: [u32; 32],
    pub status: u32,
    /// Who may use it, as the program has set it.
    pub access: u32,
    /// How interrupts treat its registers, the place where they belong, and what a new user begins with.
    pub context: u32,
    pub place: u32,
    pub fresh: u32,
    /// What runs now has used it.
    pub is_used: bool,
}

/// The registers have a place on the stack, but aren't there yet.
pub(super) const OWES: u32 = 1;
/// They are only put there if somebody else uses the unit.
pub(super) const LATER: u32 = 1 << 30;
const BY_ITSELF: u32 = 1 << 31;

impl Unit {
    pub fn new() -> Unit {
        Unit { s: [0; 32], status: 0, access: 0, context: LATER | BY_ITSELF, place: 0, fresh: 0, is_used: false }
    }

    fn is_on(&self) -> bool {
        self.access >> 20 & 15 == 15
    }
}

fn high(x: u32) -> i32 {
    x as i32 >> 16
}

fn low(x: u32) -> i32 {
    i32::from(x as i16)
}

fn half(x: u32, is_high: bool) -> i32 {
    if is_high { high(x) } else { low(x) }
}

fn join(high: i32, low: i32) -> u32 {
    (high as u32) << 16 | low as u32 & 0xFFFF
}

impl Arm {
    /// Runs one of them, and gives the cycles that it takes.
    pub(super) fn step_more(&mut self, op: More) -> u64 {
        macro_rules! r {
            ($k:expr) => {
                self.core.r[usize::from($k) & 31]
            };
        }
        match op {
            More::Both { both, fit, signed, d, n, m } => {
                let (n, m) = (r!(n), r!(m));
                let (out, flags) = together(both, fit, signed, n, m);
                if fit == Fit::Tells {
                    self.core.ge = flags;
                }
                r!(d) = out;
                1
            }
            More::Choose { d, n, m } => {
                let mask = (0..4).fold(0, |all, k| all | if self.core.ge >> k & 1 != 0 { 0xFF << (8 * k) } else { 0 });
                r!(d) = r!(n) & mask | r!(m) & !mask;
                1
            }
            More::AddStops { doubles, subtracts, d, n, m } => {
                let (n, m) = (r!(n) as i32, r!(m) as i32);
                let n = if doubles { self.stops(i64::from(n) * 2) } else { n };
                let (n, m) = (i64::from(n), i64::from(m));
                r!(d) = self.stops(if subtracts { m - n } else { m + n }) as u32;
                1
            }
            More::ExtendTwo { signed, d, n, m, by } => {
                let (value, n) = (r!(m).rotate_right(by.into()), r!(n));
                let one = |x: u32| if signed { i32::from(x as i8) } else { (x & 0xFF) as i32 };
                r!(d) = join(high(n) + one(value >> 16), low(n) + one(value));
                1
            }
            More::Halves { high_n, high_m, d, n, m, a } => {
                let product = half(r!(n), high_n) * half(r!(m), high_m);
                r!(d) = self.adds(product.into(), a);
                1
            }
            More::WordHalf { high, d, n, m, a } => {
                let product = i64::from(r!(n) as i32) * i64::from(half(r!(m), high));
                r!(d) = self.adds(product >> 16, a);
                1
            }
            More::Pairs { subtracts, swaps, d, n, m, a } => {
                let [one, two] = pairs(r!(n), r!(m), swaps);
                r!(d) = self.adds(if subtracts { one - two } else { one + two }, a);
                1
            }
            More::Upper { subtracts, rounds, d, n, m, a } => {
                let product = i64::from(r!(n) as i32) * i64::from(r!(m) as i32);
                let from = i64::from(r!(a) as i32) << 32;
                let out = if subtracts { from.wrapping_sub(product) } else { from.wrapping_add(product) };
                r!(d) = (out.wrapping_add(if rounds { 1 << 31 } else { 0 }) >> 32) as u32;
                1
            }
            More::LongHalves { high_n, high_m, low, high, n, m } => {
                let product = half(r!(n), high_n) * half(r!(m), high_m);
                self.adds_long(product.into(), low, high);
                1
            }
            More::LongPairs { subtracts, swaps, low, high, n, m } => {
                let [one, two] = pairs(r!(n), r!(m), swaps);
                self.adds_long(if subtracts { one - two } else { one + two }, low, high);
                1
            }
            More::LongTwice { low, high, n, m } => {
                let out = u64::from(r!(n)) * u64::from(r!(m)) + u64::from(r!(low)) + u64::from(r!(high));
                (r!(low), r!(high)) = (out as u32, (out >> 32) as u32);
                1
            }
            More::Differences { d, n, m, a } => {
                let (n, m) = (r!(n).to_le_bytes(), r!(m).to_le_bytes());
                let sum: u32 = n.iter().zip(m).map(|(n, m)| u32::from(n.abs_diff(m))).sum();
                r!(d) = r!(a).wrapping_add(sum);
                1
            }
            More::StopTwo { signed, d, n, bits } => {
                let n = r!(n);
                let (least, most) = if signed { (-(1 << (bits - 1)), (1 << (bits - 1)) - 1) } else { (0, (1 << bits) - 1) };
                let (a, b) = (high(n).clamp(least, most), low(n).clamp(least, most));
                self.core.q |= (a, b) != (high(n), low(n));
                r!(d) = join(a, b);
                1
            }
            More::Pack { high, d, n, m, by } => {
                let (n, m) = (r!(n), r!(m));
                r!(d) = if high {
                    let by = if by == 0 { 31 } else { by };
                    n & 0xFFFF_0000 | (m as i32 >> by) as u32 & 0xFFFF
                } else {
                    n & 0xFFFF | m << by & 0xFFFF_0000
                };
                1
            }
            _ => {
                if !self.takes_unit() {
                    return 1;
                }
                self.step_point(op)
            }
        }
    }

    /// Stops at the ends of 32 bits, and remembers that it had to.
    fn stops(&mut self, value: i64) -> i32 {
        let out = value.clamp(i32::MIN.into(), i32::MAX.into());
        self.core.q |= out != value;
        out as i32
    }

    /// Adds a register, cut to 32 bits, and remembers if that was too much. Without one the two products of a
    /// pair can be too much as well.
    fn adds(&mut self, value: i64, a: u8) -> u32 {
        let out = value + i64::from(self.core.r[usize::from(a) & 31] as i32);
        self.core.q |= i64::from(out as i32) != out;
        out as u32
    }

    fn adds_long(&mut self, value: i64, low: u8, high: u8) {
        let r = &mut self.core.r;
        let (low, high) = (usize::from(low), usize::from(high));
        let out = (i64::from(r[high]) << 32 | i64::from(r[low])).wrapping_add(value);
        (r[low], r[high]) = (out as u32, (out >> 32) as u32);
    }

    /// Before each instruction for numbers with a point. Gives whether it may go on.
    #[inline]
    fn takes_unit(&mut self) -> bool {
        if !self.unit.is_on() {
            self.core.fault = Some(Fault::Unit);
            return false;
        }
        // Loops are only skipped by what the other registers hold.
        self.is_busy = true;
        if self.unit.context & OWES != 0 {
            self.pay();
        }
        if !self.unit.is_used && self.unit.context & BY_ITSELF != 0 {
            self.unit.is_used = true;
            self.unit.status = self.unit.fresh & 0x07C0_0000;
        }
        true
    }

    /// Puts the registers of the one that was interrupted where they belong.
    fn pay(&mut self) {
        self.unit.context &= !OWES;
        self.put_unit(self.unit.place);
    }

    pub(super) fn put_unit(&mut self, to: u32) {
        for k in 0..16 {
            self.store_word(to.wrapping_add(k * 4), self.unit.s[k as usize]);
        }
        self.store_word(to.wrapping_add(64), self.unit.status);
    }

    pub(super) fn take_unit(&mut self, from: u32) {
        for k in 0..16 {
            self.unit.s[k as usize] = self.load_word(from.wrapping_add(k * 4));
        }
        self.unit.status = self.load_word(from.wrapping_add(64)) & 0xF7C0_009F;
    }

    fn step_point(&mut self, op: More) -> u64 {
        const SIGN: u32 = 1 << 31;
        let status = &mut self.unit.status;
        macro_rules! s {
            ($k:expr) => {
                self.unit.s[usize::from($k) & 31]
            };
        }
        match op {
            More::Point { does, d, n, m } => {
                let (to, n, m) = (s!(d), s!(n), s!(m));
                let (out, cycles) = match does {
                    Point::Add => (float::add(n, m, status), 1),
                    Point::Sub => (float::subtract(n, m, status), 1),
                    Point::Mul => (float::mul(n, m, status), 1),
                    Point::NegMul => (float::mul(n, m, status) ^ SIGN, 1),
                    Point::Div => (float::div(n, m, status), 14),
                    Point::ThenAdd | Point::ThenSub | Point::NegThenAdd | Point::NegThenSub => {
                        let product = float::mul(n, m, status);
                        let turns = matches!(does, Point::ThenSub | Point::NegThenAdd);
                        let product = if turns { product ^ SIGN } else { product };
                        let to = if matches!(does, Point::NegThenAdd | Point::NegThenSub) { to ^ SIGN } else { to };
                        (float::add(to, product, status), 3)
                    }
                    Point::AndAdd => (float::mul_add(to, n, m, status), 3),
                    Point::AndSub => (float::mul_add(to, n ^ SIGN, m, status), 3),
                    Point::NegAndAdd => (float::mul_add(to ^ SIGN, n ^ SIGN, m, status), 3),
                    Point::NegAndSub => (float::mul_add(to ^ SIGN, n, m, status), 3),
                };
                s!(d) = out;
                cycles
            }
            More::Alone { does, d, m } => {
                let m = s!(m);
                s!(d) = match does {
                    Alone::Move => m,
                    Alone::Abs => m & !SIGN,
                    Alone::Neg => m ^ SIGN,
                    Alone::Root => float::sqrt(m, status),
                };
                if does == Alone::Root { 14 } else { 1 }
            }
            More::Fixed { d, v } => {
                let v = u32::from(v);
                let high = if v & 0x40 != 0 { 0x3E00_0000 } else { 0x4000_0000 };
                s!(d) = (v & 0x80) << 24 | high | (v & 0x3F) << 19;
                1
            }
            More::Compare { loud, d, m } => {
                let other = if m == NONE { 0 } else { s!(m) };
                let flags = float::compare(s!(d), other, loud, status);
                let bits = flags.iter().fold(0, |all, bit| all << 1 | u32::from(*bit));
                self.unit.status = self.unit.status & 0x0FFF_FFFF | bits << 28;
                1
            }
            More::ToWhole { signed, rounds, d, m } => {
                s!(d) = float::to_whole(s!(m), signed, 32, 0, rounds, status);
                1
            }
            More::FromWhole { signed, d, m } => {
                let m = s!(m);
                let value = if signed { i64::from(m as i32) } else { m.into() };
                s!(d) = float::from_whole(value, 0, true, status);
                1
            }
            More::Behind { from_point, signed, wide, d, behind } => {
                let old = s!(d);
                s!(d) = if from_point {
                    let out = float::to_whole(old, signed, if wide { 32 } else { 16 }, behind.into(), false, status);
                    if wide || signed { out } else { out & 0xFFFF }
                } else {
                    let value = match (wide, signed) {
                        (true, true) => i64::from(old as i32),
                        (true, false) => old.into(),
                        (false, true) => i64::from(old as i16),
                        (false, false) => i64::from(old as u16),
                    };
                    float::from_whole(value, behind.into(), false, status)
                };
                1
            }
            More::Half { to_half, high, d, m } => {
                let m = s!(m);
                let shift = if high { 16 } else { 0 };
                s!(d) = if to_half {
                    s!(d) & !(0xFFFF << shift) | float::to_half(m, status) << shift
                } else {
                    float::from_half(m >> shift & 0xFFFF, status)
                };
                1
            }
            More::LoadPoint { loads, first, count, n, off, mode } => {
                let base = self.core.r[usize::from(n)];
                let base = if n == PC { base & !3 } else { base };
                let to = base.wrapping_add_signed(off.into());
                let at = if mode == Mode::After { base } else { to };
                if at & 3 != 0 {
                    self.core.fault = Some(Fault::Aligned(at));
                    return 1;
                }
                for k in 0..count {
                    let at = at.wrapping_add(u32::from(k) * 4);
                    if loads {
                        s!(first + k) = self.load(at, Size::Word);
                    } else {
                        self.store(at, Size::Word, s!(first + k));
                    }
                }
                if mode != Mode::Stays {
                    self.core.r[usize::from(n)] = if usize::from(n) == SP { to & !3 } else { to };
                }
                1 + u64::from(count)
            }
            More::Across { to_core, t, s } => {
                if to_core {
                    self.core.r[usize::from(t)] = s!(s);
                } else {
                    s!(s) = self.core.r[usize::from(t)];
                }
                1
            }
            More::AcrossTwo { to_core, t, u, s } => {
                let (t, u) = (usize::from(t), usize::from(u));
                if to_core {
                    (self.core.r[t], self.core.r[u]) = (s!(s), s!(s + 1));
                } else {
                    (s!(s), s!(s + 1)) = (self.core.r[t], self.core.r[u]);
                }
                2
            }
            More::Status { reads: true, t: PC } => {
                let bit = |k: u32| self.unit.status >> k & 1 != 0;
                (self.core.n, self.core.z, self.core.c, self.core.v) = (bit(31), bit(30), bit(29), bit(28));
                1
            }
            More::Status { reads, t } => {
                if reads {
                    self.core.r[usize::from(t)] = self.unit.status;
                } else {
                    self.unit.status = self.core.r[usize::from(t)] & 0xF7C0_009F;
                }
                1
            }
            _ => 1,
        }
    }
}

const _: () = assert!(INVALID == 1);

fn pairs(n: u32, m: u32, swaps: bool) -> [i64; 2] {
    let m = if swaps { m.rotate_left(16) } else { m };
    [i64::from(low(n) * low(m)), i64::from(high(n)) * i64::from(high(m))]
}

/// Works on all parts of two registers. Gives the flags `GE` too.
fn together(both: Both, fit: Fit, signed: bool, n: u32, m: u32) -> (u32, u8) {
    let bits = if matches!(both, Both::AddBytes | Both::SubBytes) { 8 } else { 16 };
    let swaps = matches!(both, Both::AddSub | Both::SubAdd);
    let m = if swaps { m.rotate_left(16) } else { m };
    let (mut out, mut flags) = (0, 0u8);
    for k in 0..32 / bits {
        let take = |x: u32| {
            let x = x >> (k * bits) & ((1 << bits) - 1);
            if signed { (x << (32 - bits)) as i32 >> (32 - bits) } else { x as i32 }
        };
        let (a, b) = (take(n), take(m));
        let adds = match both {
            Both::AddBytes | Both::Add => true,
            Both::SubBytes | Both::Sub => false,
            Both::AddSub => k == 1,
            Both::SubAdd => k == 0,
        };
        let value = if adds { a + b } else { a - b };
        let tells = if signed || !adds { value >= 0 } else { value >> bits != 0 };
        let value = match fit {
            Fit::Tells => value,
            Fit::Stops if signed => value.clamp(-(1 << (bits - 1)), (1 << (bits - 1)) - 1),
            Fit::Stops => value.clamp(0, (1 << bits) - 1),
            Fit::Halves => value >> 1,
        };
        out |= (value as u32 & ((1 << bits) - 1)) << (k * bits);
        let own = if bits == 8 { 1 } else { 3 };
        flags |= if tells { own << (k * bits / 8) } else { 0 };
    }
    (out, flags)
}
