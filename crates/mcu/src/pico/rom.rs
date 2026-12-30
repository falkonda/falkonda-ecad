//! What is burnt into the chip, as section 2.8.3 of its data sheet describes it: tables by which programs
//! find functions, and the functions. They are done here at once and take the cycles that the sheet
//! tells. Nothing of the original is in here.

use super::cpu::Cpu;
use super::World;

/// The room of the ROM.
pub(super) const SIZE: u32 = 0x4000;
/// Functions begin here, one every four bytes.
const CODE: u32 = 0x100;
const FUNCTIONS: u32 = 0x1000;
const DATA: u32 = 0x1100;
const SINGLE: u32 = 0x1200;
const DOUBLE: u32 = 0x1300;
const WORDS: u32 = 0x1400;
const LOOKUP: u32 = 0;

/// Their names in the table. The first one finds the others.
const NAMES: [&[u8; 2]; 20] = [
    b"??", b"P3", b"R3", b"L3", b"T3", b"MS", b"S4", b"MC", b"C4", b"IF", b"EX", b"RE", b"RP", b"FC", b"CX",
    b"UB", b"WV", b"DT", b"DE", b"EC",
];
/// The numbers of the functions for numbers with a point.
const FLOATS: u32 = 32;
const DOUBLES: u32 = 64;
/// Average cycles, tables 170 and 171. Those with 0 aren't there.
const SINGLE_TAKES: [u16; 32] = [
    71, 74, 58, 71, 0, 0, 63, 40, 39, 39, 38, 55, 53, 54, 52, 587, 577, 653, 577, 524, 789, 25, 667, 62, 60, 58,
    57, 54, 53, 42, 41, 15,
];
const DOUBLE_TAKES: [u16; 32] = [
    91, 95, 155, 183, 0, 0, 169, 75, 74, 63, 62, 69, 68, 64, 62, 1617, 1618, 1891, 1718, 804, 428, 39, 2168, 55,
    56, 50, 49, 64, 63, 53, 52, 23,
];

fn place(function: u32) -> u32 {
    CODE + function * 4 + 1
}

/// Where the second processor waits for a program, and goes back to when that is done.
pub(super) fn waits_at() -> u32 {
    place(16)
}

/// The bytes that a program can read.
pub(super) fn image() -> Vec<u8> {
    let mut out = vec![0; SIZE as usize];
    let mut put = |at: u32, bytes: &[u8]| out[at as usize..][..bytes.len()].copy_from_slice(bytes);
    put(0, &0x2004_1F00u32.to_le_bytes());
    put(4, &place(LOOKUP).to_le_bytes());
    put(0x10, &[b'M', b'u', 1, 3]);
    for (k, at) in [FUNCTIONS, DATA, place(LOOKUP)].into_iter().enumerate() {
        put(0x14 + k as u32 * 2, &(at as u16).to_le_bytes());
    }
    let entry = |name: &[u8; 2], at: u32| {
        let at = (at as u16).to_le_bytes();
        [name[0], name[1], at[0], at[1]]
    };
    for (k, name) in NAMES.iter().enumerate().skip(1) {
        put(FUNCTIONS + (k as u32 - 1) * 4, &entry(name, place(k as u32)));
    }
    let data = [(b"CR", WORDS + 8), (b"GR", WORDS), (b"FS", CODE), (b"SF", SINGLE), (b"FE", CODE), (b"SD", DOUBLE)];
    for (k, (name, at)) in data.into_iter().enumerate() {
        put(DATA + k as u32 * 4, &entry(name, at));
    }
    for k in 0..32 {
        for (table, first, takes) in [(SINGLE, FLOATS, SINGLE_TAKES), (DOUBLE, DOUBLES, DOUBLE_TAKES)] {
            if takes[k as usize] != 0 {
                put(table + k * 4, &place(first + k).to_le_bytes());
            }
        }
    }
    put(WORDS + 8, b"A simulated ROM\0");
    out
}

/// The program jumped into the ROM.
pub(super) fn call(cpu: &mut Cpu, w: &mut World) {
    let function = cpu.pc.wrapping_sub(CODE) / 4;
    let [a, b, c, d] = [cpu.r[0], cpu.r[1], cpu.r[2], cpu.r[3]];
    cpu.is_busy = true;
    let mut takes = 10;
    match function {
        LOOKUP => {
            let mut at = a;
            let found = loop {
                let word = (0..4).rev().fold(0, |all, k| all << 8 | w.peek(at + k).unwrap_or(0));
                match word {
                    _ if word & 0xFFFF == b & 0xFFFF => break word >> 16,
                    _ if word & 0xFFFF == 0 || takes > 5000 => break 0,
                    _ => at += 4,
                }
                takes += 7;
            };
            cpu.r[0] = found;
        }
        1 => (cpu.r[0], takes) = (a.count_ones(), 20),
        2 => (cpu.r[0], takes) = (a.reverse_bits(), 22),
        3 => (cpu.r[0], takes) = (a.leading_zeros(), 10),
        4 => (cpu.r[0], takes) = (a.trailing_zeros(), 11),
        5 | 6 => {
            w.fill(a, b as u8, c);
            // Four words at a time, and what doesn't fit alone.
            takes = 20 + u64::from(c) * 3 / 8 + if a & 3 != 0 { 12 } else { 0 };
        }
        7 | 8 => {
            w.copy(a, b, c);
            takes = 25 + if (a | b) & 3 == 0 { u64::from(c) * 3 / 4 } else { u64::from(c) * 5 };
        }
        9 | 10 | 13 | 14 => {
            w.parts.flash_is_open = function == 14 || function == 13;
            takes = 200;
        }
        11 => {
            takes = w.erase(a, b);
            w.parts.is_quiet = false;
        }
        12 => takes = w.program(a, b, c),
        15 => {
            // It waits for a new program over its cable.
            w.parts.waits_for_cable = true;
            cpu.is_off = true;
            return;
        }
        16 => {
            cpu.is_off = true;
            return;
        }
        FLOATS..DOUBLES if SINGLE_TAKES[(function - FLOATS) as usize] != 0 => {
            single(function - FLOATS, cpu, [a, b, c]);
            takes = SINGLE_TAKES[(function - FLOATS) as usize].into();
        }
        DOUBLES..96 if DOUBLE_TAKES[(function - DOUBLES) as usize] != 0 => {
            double(function - DOUBLES, cpu, [a, b, c, d]);
            takes = DOUBLE_TAKES[(function - DOUBLES) as usize].into();
        }
        _ => {
            // Nothing that a program may call.
            cpu.fault = Some(super::cpu::Fault::Kind);
            let at = cpu.pc;
            cpu.trouble.get_or_insert((at, super::cpu::Fault::Kind));
            cpu.is_dead = true;
            return;
        }
    }
    cpu.now += takes * w.parts.period;
    cpu.pc = cpu.r[14] & !1;
}

/// Too small numbers are nothing here, and what is no number is without end.
fn in_single(bits: u32) -> f32 {
    match bits >> 23 & 0xFF {
        0 => f32::from_bits(bits & 1 << 31),
        0xFF => f32::from_bits(bits & 0xFF80_0000),
        _ => f32::from_bits(bits),
    }
}

fn out_single(value: f32) -> u32 {
    if value.is_nan() { f32::INFINITY.to_bits() } else { in_single(value.to_bits()).to_bits() }
}

fn in_double(low: u32, high: u32) -> f64 {
    let bits = u64::from(high) << 32 | u64::from(low);
    match bits >> 52 & 0x7FF {
        0 => f64::from_bits(bits & 1 << 63),
        0x7FF => f64::from_bits(bits & 0xFFF << 52),
        _ => f64::from_bits(bits),
    }
}

fn out_double(value: f64) -> [u32; 2] {
    let bits = if value.is_nan() { f64::INFINITY.to_bits() } else { value.to_bits() };
    let bits = in_double(bits as u32, (bits >> 32) as u32).to_bits();
    [bits as u32, (bits >> 32) as u32]
}

/// Two to a power that a program gives.
fn power(n: u32) -> f64 {
    2f64.powi((n as i32).clamp(-1000, 1000))
}

/// The nearest `f32` of a whole number over a power of two, rounded only once.
fn nearest(value: i128, n: u32) -> f32 {
    (value as f32) * 2f32.powi(-(n as i32).clamp(-60, 60)) * 2f32.powi(-((n as i32) - (n as i32).clamp(-60, 60)).clamp(-60, 60))
}

fn wide(low: u32, high: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low)
}

/// Turned into a whole number, always down.
fn whole(function: u32, value: f64, n: u32, cpu: &mut Cpu) {
    let value = if function % 2 == 0 || function == 8 { value * power(n) } else { value }.floor();
    match function {
        7 | 8 => cpu.r[0] = value as i32 as u32,
        9 | 10 => cpu.r[0] = value as u32,
        _ => {
            let out = if function < 29 { value as i64 as u64 } else { value as u64 };
            (cpu.r[0], cpu.r[1]) = (out as u32, (out >> 32) as u32);
        }
    }
}

fn single(function: u32, cpu: &mut Cpu, [a, b, c]: [u32; 3]) {
    let (x, y) = (in_single(a), in_single(b));
    let out = match function {
        0 => x + y,
        1 => x - y,
        2 => x * y,
        3 => x / y,
        6 if x < 0.0 => f32::NEG_INFINITY,
        6 => x.sqrt(),
        // The point of a `_float2fix` stands at an even place, that of a `_float2int` at none.
        7 | 9 => return whole(function, x.into(), 0, cpu),
        8 | 10 => return whole(function, x.into(), b, cpu),
        27 | 29 => return whole(function, x.into(), 0, cpu),
        28 | 30 => return whole(function, x.into(), b, cpu),
        11 => a as i32 as f32,
        12 => nearest((a as i32).into(), b),
        13 => a as f32,
        14 => nearest(a.into(), b),
        15 => f64::from(x).cos() as f32,
        16 => f64::from(x).sin() as f32,
        17 => f64::from(x).tan() as f32,
        18 => {
            cpu.r[1] = out_single(f64::from(x).cos() as f32);
            f64::from(x).sin() as f32
        }
        19 => f64::from(x).exp() as f32,
        20 if x <= 0.0 => f32::NEG_INFINITY,
        20 => f64::from(x).ln() as f32,
        21 => {
            cpu.r[0] = i32::from(x > y).wrapping_sub(i32::from(x < y)) as u32;
            return;
        }
        22 => f64::from(x).atan2(y.into()) as f32,
        23 => wide(a, b) as i64 as f32,
        24 => nearest((wide(a, b) as i64).into(), c),
        25 => wide(a, b) as f32,
        26 => nearest(wide(a, b).into(), c),
        _ => {
            [cpu.r[0], cpu.r[1]] = out_double(x.into());
            return;
        }
    };
    cpu.r[0] = out_single(out);
}

fn double(function: u32, cpu: &mut Cpu, [a, b, c, d]: [u32; 4]) {
    let (x, y) = (in_double(a, b), in_double(c, d));
    let out = match function {
        0 => x + y,
        1 => x - y,
        2 => x * y,
        3 => x / y,
        6 if x < 0.0 => f64::NEG_INFINITY,
        6 => x.sqrt(),
        7 | 9 | 27 | 29 => return whole(function, x, 0, cpu),
        8 | 10 | 28 | 30 => return whole(function, x, c, cpu),
        11 => (a as i32).into(),
        12 => f64::from(a as i32) * power(b.wrapping_neg()),
        13 => a.into(),
        14 => f64::from(a) * power(b.wrapping_neg()),
        15 => x.cos(),
        16 => x.sin(),
        17 => x.tan(),
        18 => {
            [cpu.r[2], cpu.r[3]] = out_double(x.cos());
            x.sin()
        }
        19 => x.exp(),
        20 if x <= 0.0 => f64::NEG_INFINITY,
        20 => x.ln(),
        21 => {
            cpu.r[0] = i32::from(x > y).wrapping_sub(i32::from(x < y)) as u32;
            return;
        }
        22 => x.atan2(y),
        23 => wide(a, b) as i64 as f64,
        24 => wide(a, b) as i64 as f64 * power(c.wrapping_neg()),
        25 => wide(a, b) as f64,
        26 => wide(a, b) as f64 * power(c.wrapping_neg()),
        _ => {
            cpu.r[0] = out_single(x as f32);
            return;
        }
    };
    [cpu.r[0], cpu.r[1]] = out_double(out);
}
