//! Numbers with a point, as the unit of a Cortex-M4 works with them (FPv4-SP): 32 bits, all four ways to round,
//! and the marks for what went wrong or was rounded.
//!
//! Nearly everything is worked out by the computer that this runs on. What it can't tell, such as whether a
//! result was exact, is worked out here with whole numbers.

/// Marks in the status: a number that makes no sense, a division by zero, too large, too small, rounded, and a
/// tiny number that was taken as zero.
pub(super) const INVALID: u32 = 1;
const BY_ZERO: u32 = 2;
const LARGE: u32 = 4;
const SMALL: u32 = 8;
const ROUNDED: u32 = 16;
const TINY: u32 = 128;

const OTHER_HALF: u32 = 1 << 26;
const ONE_NAN: u32 = 1 << 25;
const NO_TINY: u32 = 1 << 24;
const WAY: u32 = 3 << 22;

const NAN: u32 = 0x7FC0_0000;
const QUIET: u32 = 1 << 22;
const SIGN: u32 = 1 << 31;
const INFINITE: u32 = 0x7F80_0000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Nan,
    Infinite,
    Zero,
    Usual,
}

/// A number taken apart: `size` times two to the power of `power`.
#[derive(Clone, Copy, Debug)]
struct Parts {
    kind: Kind,
    minus: bool,
    size: u128,
    power: i32,
    bits: u32,
}

impl Parts {
    fn of(bits: u32, status: &mut u32) -> Parts {
        let (minus, high, low) = (bits & SIGN != 0, bits >> 23 & 0xFF, bits & 0x7F_FFFF);
        let (kind, size, power) = match (high, low) {
            (0, 0) => (Kind::Zero, 0, 0),
            (0, _) if *status & NO_TINY != 0 => {
                *status |= TINY;
                (Kind::Zero, 0, 0)
            }
            (0, _) => (Kind::Usual, low, -149),
            (0xFF, 0) => (Kind::Infinite, 0, 0),
            (0xFF, _) => (Kind::Nan, low, 0),
            _ => (Kind::Usual, low | 1 << 23, high as i32 - 150),
        };
        Parts { kind, minus, size: size.into(), power, bits }
    }

    fn is(&self, kind: Kind) -> bool {
        self.kind == kind
    }
}

fn sign(minus: bool) -> u32 {
    if minus { SIGN } else { 0 }
}

/// The first of them that is none, as the result. One that warns goes before one that is quiet.
fn none(all: &[Parts], status: &mut u32) -> Option<u32> {
    let is_loud = |p: &&Parts| p.is(Kind::Nan) && p.bits & QUIET == 0;
    let loud = all.iter().find(is_loud);
    if loud.is_some() {
        *status |= INVALID;
    }
    let found = loud.or_else(|| all.iter().find(|p| p.is(Kind::Nan)))?;
    Some(if *status & ONE_NAN != 0 { NAN } else { found.bits | QUIET })
}

fn senseless(status: &mut u32) -> u32 {
    *status |= INVALID;
    NAN
}

/// Whether something that lies between two numbers goes to the larger one. `rest` is twice what is left, against
/// a whole step.
fn goes_up(way: u32, minus: bool, is_odd: bool, rest: std::cmp::Ordering, is_exact: bool) -> bool {
    use std::cmp::Ordering::{Equal, Greater};
    match way >> 22 & 3 {
        0 => rest == Greater || rest == Equal && is_odd,
        1 => !minus && !is_exact,
        2 => minus && !is_exact,
        _ => false,
    }
}

/// Cuts so many of the lowest bits off. Gives what is left, whether it goes up, and whether nothing was lost.
fn cut(size: u128, count: u32, way: u32, minus: bool) -> (u128, bool, bool) {
    if count == 0 {
        return (size, false, true);
    }
    if count > 127 {
        let is_exact = size == 0;
        return (0, goes_up(way, minus, false, std::cmp::Ordering::Less, is_exact), is_exact);
    }
    let (whole, rest) = (size >> count, size & ((1 << count) - 1));
    let up = goes_up(way, minus, whole & 1 != 0, rest.cmp(&(1 << (count - 1))), rest == 0);
    (whole, up, rest == 0)
}

/// Makes a number of what was worked out exactly.
fn round(minus: bool, size: u128, power: i32, status: &mut u32) -> u32 {
    if size == 0 {
        return sign(minus);
    }
    let length = 128 - size.leading_zeros() as i32;
    // The place of its highest bit says how large it is.
    let top = power + length - 1;
    let is_tiny = top < -126;
    if is_tiny && *status & NO_TINY != 0 {
        *status |= SMALL;
        return sign(minus);
    }
    let last = if is_tiny { -149 } else { top - 23 };
    let (mut whole, is_exact) = if power >= last {
        (size << (power - last), true)
    } else {
        let (whole, up, is_exact) = cut(size, (last - power) as u32, *status, minus);
        (whole + u128::from(up), is_exact)
    };
    let mut last = last;
    if whole >> 24 != 0 {
        whole >>= 1;
        last += 1;
    }
    if !is_exact {
        *status |= ROUNDED | if is_tiny { SMALL } else { 0 };
    }
    let high = if whole >> 23 != 0 { last + 150 } else { 0 };
    if high >= 0xFF {
        *status |= LARGE | ROUNDED;
        // Towards zero it stops at the largest one.
        let stops = match *status >> 22 & 3 {
            0 => false,
            1 => minus,
            2 => !minus,
            _ => true,
        };
        return sign(minus) | if stops { INFINITE - 1 } else { INFINITE };
    }
    sign(minus) | (high as u32) << 23 | whole as u32 & 0x7F_FFFF
}

/// The sum of two that are both there. Bits that are far too low only leave a trace.
fn sum(a: (bool, u128, i32), b: (bool, u128, i32), status: &mut u32) -> u32 {
    let high = |(minus, size, power): (bool, u128, i32)| {
        let shift = size.leading_zeros() as i32 - 20;
        (minus, size << shift, power - shift)
    };
    let (a, b) = (high(a), high(b));
    let (a, b) = if a.2 >= b.2 { (a, b) } else { (b, a) };
    let far = (a.2 - b.2) as u32;
    let small = if far > 120 { 1 } else { b.1 >> far | u128::from(b.1 & ((1 << far) - 1) != 0) };
    if a.0 == b.0 {
        return round(a.0, a.1 + small, a.2, status);
    }
    match a.1.cmp(&small) {
        std::cmp::Ordering::Equal => sign(*status & WAY == 2 << 22),
        std::cmp::Ordering::Greater => round(a.0, a.1 - small, a.2, status),
        std::cmp::Ordering::Less => round(b.0, small - a.1, a.2, status),
    }
}

/// Whether the computer's own result is right to the last bit, and all marks that it would make are there already.
#[inline(always)]
fn is_plain(status: u32, all: &[u32], out: u32) -> bool {
    let is_usual = |x: u32| (x >> 23 & 0xFF).wrapping_sub(1) < 254 || x << 1 == 0;
    status & (WAY | ROUNDED) == ROUNDED
        && all.iter().all(|x| is_usual(*x))
        && (out >> 23 & 0xFF).wrapping_sub(2) < 253
}

#[inline]
pub(super) fn add(a: u32, b: u32, status: &mut u32) -> u32 {
    let out = (f32::from_bits(a) + f32::from_bits(b)).to_bits();
    if is_plain(*status, &[a, b], out) { out } else { add_slowly(a, b, status) }
}

pub(super) fn subtract(a: u32, b: u32, status: &mut u32) -> u32 {
    // One that is none keeps its sign.
    add(a, if b & !SIGN > INFINITE { b } else { b ^ SIGN }, status)
}

fn add_slowly(a: u32, b: u32, status: &mut u32) -> u32 {
    let (x, y) = (Parts::of(a, status), Parts::of(b, status));
    if let Some(out) = none(&[x, y], status) {
        return out;
    }
    match (x.kind, y.kind) {
        (Kind::Infinite, Kind::Infinite) if x.minus != y.minus => senseless(status),
        (Kind::Infinite, _) => x.bits,
        (_, Kind::Infinite) => y.bits,
        (Kind::Zero, Kind::Zero) if x.minus == y.minus => sign(x.minus),
        (Kind::Zero, Kind::Zero) => sign(*status & WAY == 2 << 22),
        (Kind::Zero, _) => round(y.minus, y.size, y.power, status),
        (_, Kind::Zero) => round(x.minus, x.size, x.power, status),
        _ => sum((x.minus, x.size, x.power), (y.minus, y.size, y.power), status),
    }
}

#[inline]
pub(super) fn mul(a: u32, b: u32, status: &mut u32) -> u32 {
    let out = (f32::from_bits(a) * f32::from_bits(b)).to_bits();
    if is_plain(*status, &[a, b], out) { out } else { mul_slowly(a, b, status) }
}

fn mul_slowly(a: u32, b: u32, status: &mut u32) -> u32 {
    let (x, y) = (Parts::of(a, status), Parts::of(b, status));
    if let Some(out) = none(&[x, y], status) {
        return out;
    }
    let minus = x.minus != y.minus;
    match (x.kind, y.kind) {
        (Kind::Infinite, Kind::Zero) | (Kind::Zero, Kind::Infinite) => senseless(status),
        (Kind::Infinite, _) | (_, Kind::Infinite) => sign(minus) | INFINITE,
        _ => round(minus, x.size * y.size, x.power + y.power, status),
    }
}

#[inline]
pub(super) fn div(a: u32, b: u32, status: &mut u32) -> u32 {
    let out = (f32::from_bits(a) / f32::from_bits(b)).to_bits();
    if is_plain(*status, &[a, b], out) { out } else { div_slowly(a, b, status) }
}

fn div_slowly(a: u32, b: u32, status: &mut u32) -> u32 {
    let (x, y) = (Parts::of(a, status), Parts::of(b, status));
    if let Some(out) = none(&[x, y], status) {
        return out;
    }
    let minus = x.minus != y.minus;
    match (x.kind, y.kind) {
        (Kind::Infinite, Kind::Infinite) | (Kind::Zero, Kind::Zero) => senseless(status),
        (Kind::Infinite, _) => sign(minus) | INFINITE,
        (_, Kind::Zero) => {
            *status |= BY_ZERO;
            sign(minus) | INFINITE
        }
        (_, Kind::Infinite) | (Kind::Zero, _) => sign(minus),
        _ => {
            let from = x.size << 60;
            let out = from / y.size << 1 | u128::from(from % y.size != 0);
            round(minus, out, x.power - y.power - 61, status)
        }
    }
}

/// `sum + a * b`, rounded once.
#[inline]
pub(super) fn mul_add(to: u32, a: u32, b: u32, status: &mut u32) -> u32 {
    // The product of two numbers of 24 bits is exact in 53, and what is then added is rounded to a place that
    // is far below, unless it lies right between two.
    if *status & (WAY | ROUNDED) == ROUNDED {
        let wide = f64::from(f32::from_bits(a)) * f64::from(f32::from_bits(b)) + f64::from(f32::from_bits(to));
        let out = (wide as f32).to_bits();
        let below = wide.to_bits() & 0x1FFF_FFFF;
        if !(0x0FFF_FFFF..=0x1000_0001).contains(&below) && is_plain(*status, &[to, a, b], out) {
            return out;
        }
    }
    mul_add_slowly(to, a, b, status)
}

fn mul_add_slowly(to: u32, a: u32, b: u32, status: &mut u32) -> u32 {
    let z = Parts::of(to, status);
    let (x, y) = (Parts::of(a, status), Parts::of(b, status));
    let is_senseless = matches!((x.kind, y.kind), (Kind::Infinite, Kind::Zero) | (Kind::Zero, Kind::Infinite));
    let found = none(&[z, x, y], status);
    if is_senseless && z.is(Kind::Nan) && z.bits & QUIET != 0 {
        return senseless(status);
    }
    if let Some(out) = found {
        return out;
    }
    let minus = x.minus != y.minus;
    let is_infinite = x.is(Kind::Infinite) || y.is(Kind::Infinite);
    if is_senseless || is_infinite && z.is(Kind::Infinite) && z.minus != minus {
        return senseless(status);
    }
    if is_infinite {
        return sign(minus) | INFINITE;
    }
    if z.is(Kind::Infinite) {
        return z.bits;
    }
    let is_nothing = x.is(Kind::Zero) || y.is(Kind::Zero);
    match (is_nothing, z.is(Kind::Zero)) {
        (true, true) if minus == z.minus => sign(minus),
        (true, true) => sign(*status & WAY == 2 << 22),
        (true, _) => round(z.minus, z.size, z.power, status),
        (_, true) => round(minus, x.size * y.size, x.power + y.power, status),
        _ => sum((minus, x.size * y.size, x.power + y.power), (z.minus, z.size, z.power), status),
    }
}

pub(super) fn sqrt(a: u32, status: &mut u32) -> u32 {
    let out = f32::from_bits(a).sqrt().to_bits();
    if a & SIGN == 0 && is_plain(*status, &[a], out) {
        return out;
    }
    let x = Parts::of(a, status);
    if let Some(out) = none(&[x], status) {
        return out;
    }
    match x.kind {
        Kind::Zero => sign(x.minus),
        _ if x.minus => senseless(status),
        Kind::Infinite => x.bits,
        _ => {
            // An even power, and enough bits for a root of more than 24.
            let shift = 60 + (x.power & 1);
            let from = x.size << shift;
            let root = from.isqrt();
            round(false, root << 1 | u128::from(root * root != from), (x.power - shift) / 2 - 1, status)
        }
    }
}

/// Gives the marks N, Z, C and V. `is_loud` says that any number that is none is a mistake.
pub(super) fn compare(a: u32, b: u32, is_loud: bool, status: &mut u32) -> [bool; 4] {
    let (x, y) = (Parts::of(a, status), Parts::of(b, status));
    let is_none = |p: &Parts| p.is(Kind::Nan);
    if is_none(&x) || is_none(&y) {
        let is_wrong = [x, y].iter().any(|p| is_none(p) && (is_loud || p.bits & QUIET == 0));
        *status |= if is_wrong { INVALID } else { 0 };
        return [false, false, true, true];
    }
    let value = |p: &Parts| if p.is(Kind::Zero) { 0.0 } else { f32::from_bits(p.bits) };
    let (x, y) = (value(&x), value(&y));
    [x < y, x == y, x >= y, false]
}

/// A whole number with so many bits behind the point. `rounds` goes by the way that is set, else towards zero.
pub(super) fn to_whole(a: u32, signed: bool, bits: u32, behind: u32, rounds: bool, status: &mut u32) -> u32 {
    let x = Parts::of(a, status);
    let (low, high) = if signed {
        (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
    } else {
        (0, (1i128 << bits) - 1)
    };
    let end = |minus: bool| if minus { low } else { high };
    let out = match x.kind {
        Kind::Nan => {
            *status |= INVALID;
            0
        }
        Kind::Zero => 0,
        Kind::Infinite => {
            *status |= INVALID;
            end(x.minus)
        }
        Kind::Usual => {
            let power = x.power + behind as i32;
            let way = if rounds { *status } else { WAY };
            let (size, is_exact) = if power > 60 {
                (1 << 90, true)
            } else if power >= 0 {
                (x.size << power, true)
            } else {
                let (whole, up, is_exact) = cut(x.size, -power as u32, way, x.minus);
                (whole + u128::from(up), is_exact)
            };
            let value = if x.minus { -(size as i128) } else { size as i128 };
            if !(low..=high).contains(&value) {
                *status |= INVALID;
                end(x.minus)
            } else {
                *status |= if is_exact { 0 } else { ROUNDED };
                value
            }
        }
    };
    out as u32
}

/// The other way. `rounds` goes by the way that is set, else to the nearest.
pub(super) fn from_whole(value: i64, behind: u32, rounds: bool, status: &mut u32) -> u32 {
    let mut own = if rounds { *status } else { *status & !WAY };
    let out = round(value < 0, value.unsigned_abs().into(), -(behind as i32), &mut own);
    *status |= own & 0xFF;
    out
}

/// From a number of 16 bits.
pub(super) fn from_half(half: u32, status: &mut u32) -> u32 {
    let (minus, high, low) = (sign(half >> 15 & 1 != 0), half >> 10 & 31, half & 0x3FF);
    match (high, low) {
        (0, 0) => minus,
        (0, _) => {
            let mut own = 0;
            minus | round(false, low.into(), -24, &mut own)
        }
        (31, 0) if *status & OTHER_HALF == 0 => minus | INFINITE,
        (31, _) if *status & OTHER_HALF == 0 => {
            if low & 1 << 9 == 0 {
                *status |= INVALID;
            }
            if *status & ONE_NAN != 0 { NAN } else { minus | NAN | low << 13 }
        }
        _ => minus | (high + 112) << 23 | low << 13,
    }
}

pub(super) fn to_half(a: u32, status: &mut u32) -> u32 {
    let x = Parts::of(a, status);
    let minus = u32::from(x.minus) << 15;
    let is_other = *status & OTHER_HALF != 0;
    match x.kind {
        Kind::Nan => {
            if x.bits & QUIET == 0 || is_other {
                *status |= INVALID;
            }
            match (is_other, *status & ONE_NAN != 0) {
                (true, _) => minus,
                (_, true) => 0x7E00,
                _ => minus | 0x7E00 | x.bits >> 13 & 0x1FF,
            }
        }
        Kind::Infinite if is_other => {
            *status |= INVALID;
            minus | 0x7FFF
        }
        Kind::Infinite => minus | 0x7C00,
        Kind::Zero => minus,
        Kind::Usual => {
            let top = x.power + 127 - x.size.leading_zeros() as i32;
            let is_tiny = top < -14;
            let last = if is_tiny { -24 } else { top - 10 };
            let (whole, up, is_exact) = if x.power >= last {
                (x.size << (x.power - last), false, true)
            } else {
                cut(x.size, (last - x.power) as u32, *status, x.minus)
            };
            let whole = whole as u32 + u32::from(up);
            // One more in the lowest place can also make the power larger.
            let out = if is_tiny { whole } else { ((last + 24) as u32) * 0x400 + whole };
            if out >= if is_other { 0x8000 } else { 0x7C00 } {
                if is_other {
                    *status |= INVALID;
                    return minus | 0x7FFF;
                }
                *status |= LARGE | ROUNDED;
                let stops = match *status >> 22 & 3 {
                    0 => false,
                    1 => x.minus,
                    2 => !x.minus,
                    _ => true,
                };
                return minus | if stops { 0x7BFF } else { 0x7C00 };
            }
            if !is_exact {
                *status |= ROUNDED | if is_tiny { SMALL } else { 0 };
            }
            minus | out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers with their ends and their middle mixed.
    fn some(seed: &mut u64) -> u32 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        let x = (*seed >> 20) as u32;
        match *seed & 7 {
            0 => x & 0x8000_0003,
            1 => x & SIGN | INFINITE | x & 0x40_0001,
            2 => x & SIGN | 0x3F80_0000 | x & 15,
            3 => x & 0x807F_FFFF,
            4 | 5 => x & 0x80FF_FFFF | 0x3F00_0000,
            _ => x,
        }
    }

    /// The quick ways give what the exact ones do.
    #[test]
    fn quick_is_exact() {
        let mut seed = 88_172_645_463_325_252;
        for _ in 0..400_000 {
            let [a, b, c] = [(); 3].map(|()| some(&mut seed));
            let (mut one, mut two) = (ROUNDED, ROUNDED);
            assert_eq!(add(a, b, &mut one), add_slowly(a, b, &mut two), "{a:x} + {b:x}");
            assert_eq!(mul(a, b, &mut one), mul_slowly(a, b, &mut two), "{a:x} * {b:x}");
            assert_eq!(div(a, b, &mut one), div_slowly(a, b, &mut two), "{a:x} / {b:x}");
            assert_eq!(mul_add(c, a, b, &mut one), mul_add_slowly(c, a, b, &mut two), "{c:x} + {a:x} * {b:x}");
            assert_eq!(one, two);
            // This computer rounds to the nearest as well.
            let mut own = 0;
            let (x, y) = (f32::from_bits(a), f32::from_bits(b));
            for (ours, its) in [(add_slowly(a, b, &mut own), x + y), (mul_slowly(a, b, &mut own), x * y), (div_slowly(a, b, &mut own), x / y), (sqrt(a, &mut own), x.sqrt())] {
                assert!(its.is_nan() && f32::from_bits(ours).is_nan() || ours == its.to_bits(), "{a:x} {b:x} {ours:x}");
            }
        }
    }
}
