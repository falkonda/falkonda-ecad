//! Runs the instructions of a Cortex-M4 here and in QEMU (`mps2-an386`), with random registers, flags and ways
//! to round, and says where the two differ: `against [how many of each kind] [states] [only these names]`.
//!
//! The program that does it is `tests/m4.bin`, its source `tests/programs/m4`.

use ecad_mcu::{Arm, Stm32};
use std::process::Command;

const PROGRAM: &[u8] = include_bytes!("../tests/m4.bin");
const PLAN: usize = 0x1_0000;
const STATE: usize = 48;
/// The middle of the memory that instructions may touch.
const MIDDLE: u32 = 0x2000_0400 + 128;

/// Small letters `d`, `n`, `m`, `a`, `h` stand for registers, others for any bit. A name with a star touches
/// memory, by the register 1.
const KINDS: &[(&str, &str)] = &[
    // Those that an M3 has too.
    ("and bic orr orn", "11101010 0ooSnnnn 0iiidddd iittmmmm"),
    ("eor", "11101010 100Snnnn 0iiidddd iittmmmm"),
    ("add adc sbc", "11101011 0000nnnn 0iiidddd iittmmmm"),
    ("adc", "11101011 0101nnnn 0iiidddd iittmmmm"),
    ("sbc", "11101011 0111nnnn 0iiidddd iittmmmm"),
    ("sub", "11101011 1011nnnn 0iiidddd iittmmmm"),
    ("rsb", "11101011 1101nnnn 0iiidddd iittmmmm"),
    ("and imm", "11110i00 000Snnnn 0iiidddd iiiiiiii"),
    ("adc imm", "11110i01 010Snnnn 0iiidddd iiiiiiii"),
    ("shift", "11111010 0ttSnnnn 1111dddd 0000mmmm"),
    ("extend", "11111010 0u0unnnn 1111dddd 10iimmmm"),
    ("mla", "11111011 0000nnnn aaaadddd 0000mmmm"),
    ("mls", "11111011 0000nnnn aaaadddd 0001mmmm"),
    ("smull", "11111011 1000nnnn aaaahhhh 0000mmmm"),
    ("umull", "11111011 1010nnnn aaaahhhh 0000mmmm"),
    ("smlal", "11111011 1100nnnn aaaahhhh 0000mmmm"),
    ("umlal", "11111011 1110nnnn aaaahhhh 0000mmmm"),
    ("sdiv", "11111011 1001nnnn 1111dddd 1111mmmm"),
    ("udiv", "11111011 1011nnnn 1111dddd 1111mmmm"),
    ("ssat", "11110011 0000nnnn 0iiidddd ii0iiiii"),
    ("usat", "11110011 1000nnnn 0iiidddd ii0iiiii"),
    ("rev", "11111010 1001mmmm 1111dddd 10oommmm"),
    ("clz", "11111010 1011mmmm 1111dddd 1000mmmm"),
    // Two or four numbers at once.
    ("add8", "11111010 1000nnnn 1111dddd 0uf0mmmm"),
    ("qadd8", "11111010 1000nnnn 1111dddd 0u01mmmm"),
    ("add16", "11111010 1001nnnn 1111dddd 0uf0mmmm"),
    ("qadd16", "11111010 1001nnnn 1111dddd 0u01mmmm"),
    ("asx", "11111010 1010nnnn 1111dddd 0uf0mmmm"),
    ("qasx", "11111010 1010nnnn 1111dddd 0u01mmmm"),
    ("sub8", "11111010 1100nnnn 1111dddd 0uf0mmmm"),
    ("qsub8", "11111010 1100nnnn 1111dddd 0u01mmmm"),
    ("sub16", "11111010 1101nnnn 1111dddd 0uf0mmmm"),
    ("qsub16", "11111010 1101nnnn 1111dddd 0u01mmmm"),
    ("sax", "11111010 1110nnnn 1111dddd 0uf0mmmm"),
    ("qsax", "11111010 1110nnnn 1111dddd 0u01mmmm"),
    ("sel", "11111010 1010nnnn 1111dddd 1000mmmm"),
    ("qadd", "11111010 1000nnnn 1111dddd 10oommmm"),
    ("xtab16", "11111010 0010nnnn 1111dddd 10iimmmm"),
    ("uxtab16", "11111010 0011nnnn 1111dddd 10iimmmm"),
    ("xtb16", "11111010 001u1111 1111dddd 10iimmmm"),
    ("smlaxy", "11111011 0001nnnn aaaadddd 00xymmmm"),
    ("smulxy", "11111011 0001nnnn 1111dddd 00xymmmm"),
    ("smlad", "11111011 0010nnnn aaaadddd 000xmmmm"),
    ("smuad", "11111011 0010nnnn 1111dddd 000xmmmm"),
    ("smlaw", "11111011 0011nnnn aaaadddd 000xmmmm"),
    ("smulw", "11111011 0011nnnn 1111dddd 000xmmmm"),
    ("smlsd", "11111011 0100nnnn aaaadddd 000xmmmm"),
    ("smusd", "11111011 0100nnnn 1111dddd 000xmmmm"),
    ("smmla", "11111011 0101nnnn aaaadddd 000xmmmm"),
    ("smmul", "11111011 0101nnnn 1111dddd 000xmmmm"),
    ("smmls", "11111011 0110nnnn aaaadddd 000xmmmm"),
    ("usada8", "11111011 0111nnnn aaaadddd 0000mmmm"),
    ("usad8", "11111011 0111nnnn 1111dddd 0000mmmm"),
    ("smlalxy", "11111011 1100nnnn aaaahhhh 10xymmmm"),
    ("smlald", "11111011 1100nnnn aaaahhhh 110xmmmm"),
    ("smlsld", "11111011 1101nnnn aaaahhhh 110xmmmm"),
    ("umaal", "11111011 1110nnnn aaaahhhh 0110mmmm"),
    ("ssat16", "11110011 0010nnnn 0000dddd 0000iiii"),
    ("usat16", "11110011 1010nnnn 0000dddd 0000iiii"),
    ("pkh", "11101010 1100nnnn 0iiidddd iit0mmmm"),
    ("msr", "11110011 1000nnnn 1000MM00 00000000"),
    // Numbers with a point.
    ("vmla", "11101110 0D00NNNN DDDD1010 NoM0MMMM"),
    ("vnmla", "11101110 0D01NNNN DDDD1010 NoM0MMMM"),
    ("vmul", "11101110 0D10NNNN DDDD1010 NoM0MMMM"),
    ("vadd", "11101110 0D11NNNN DDDD1010 NoM0MMMM"),
    ("vdiv", "11101110 1D00NNNN DDDD1010 N0M0MMMM"),
    ("vfnma", "11101110 1D01NNNN DDDD1010 NoM0MMMM"),
    ("vfma", "11101110 1D10NNNN DDDD1010 NoM0MMMM"),
    ("vmov imm", "11101110 1D11IIII DDDD1010 0000IIII"),
    ("vmov abs", "11101110 1D110000 DDDD1010 o1M0MMMM"),
    ("vneg vsqrt", "11101110 1D110001 DDDD1010 o1M0MMMM"),
    ("vcvtb from", "11101110 1D110010 DDDD1010 T1M0MMMM"),
    ("vcvtb to", "11101110 1D110011 DDDD1010 T1M0MMMM"),
    ("vcmp", "11101110 1D110100 DDDD1010 E1M0MMMM"),
    ("vcmp zero", "11101110 1D110101 DDDD1010 E1000000"),
    ("vcvt from int", "11101110 1D111000 DDDD1010 S1M0MMMM"),
    ("vcvt to int", "11101110 1D11110S DDDD1010 R1M0MMMM"),
    ("vcvt from fixed 32", "11101110 1D11101U DDDD1010 11I0IIII"),
    ("vcvt to fixed 32", "11101110 1D11111U DDDD1010 11I0IIII"),
    ("vcvt from fixed 16", "11101110 1D11101U DDDD1010 01I00III"),
    ("vcvt to fixed 16", "11101110 1D11111U DDDD1010 01I00III"),
    ("vmov core", "11101110 000LNNNN dddd1010 N0010000"),
    ("vmov half", "11101110 00xL0NNN dddd1011 00010000"),
    ("vmov two", "11101100 010Lnnnn dddd1010 0001MMMM"),
    ("vmov double", "11101100 010Lnnnn dddd1011 00010MMM"),
    ("vmsr", "11101110 11100001 dddd1010 00010000"),
    ("vmrs", "11101110 11110001 dddd1010 00010000"),
    ("vmrs flags", "11101110 11110001 11111010 00010000"),
    ("vldr *", "11101101 UD0L0001 DDDD1010 000IIIII"),
    ("vldr double *", "11101101 U00L0001 0DDD1011 000IIIII"),
    ("vldm *", "11101100 1DWL0001 0DDD1010 00001III"),
    ("vldm down *", "11101101 0D1L0001 0DDD1010 00001III"),
    ("vldm double *", "11101100 10WL0001 0DDD1011 000001I0"),
];

struct Luck(u64);

impl Luck {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    /// Any number, but often one at an end.
    fn value(&mut self) -> u32 {
        let x = self.next();
        match self.next() % 12 {
            0 => x & 0x8000_0003,
            1 => x & 0x8000_0000 | 0x7F80_0000 | x & 0x40_0001,
            2 => x & 0x8000_0000 | 0x3F80_0000 | x & 15,
            3 => x & 0x807F_FFFF,
            4 => 0x7FFF_7FFF ^ x & 0x8001_8001,
            5 => x & 0xFFFF,
            6 => x & 0x8000_000F | 0x4B00_0000 | x & 0x180_0000,
            7 => x & 0x801F_FFFF | 0x3300_0000 | x & 0x0F80_0000,
            8 | 9 => x & 0x80FF_FFFF | 0x3F00_0000,
            _ => x,
        }
    }

    /// Fills in the letters of a pattern.
    fn encode(&mut self, pattern: &str) -> [u16; 2] {
        loop {
            let mut fields = std::collections::BTreeMap::new();
            let mut bits = 0u32;
            for c in pattern.chars().filter(|c| *c != ' ') {
                let bit = match c {
                    '0' => 0,
                    '1' => 1,
                    'n' | 'd' | 'm' | 'a' | 'h' => {
                        // Not the stack, not the program, and the one for memory only if it is meant.
                        let (value, left) = fields.entry(c).or_insert_with(|| {
                            let k = self.next() % 13;
                            (if k == 1 { 14 } else { k }, 4)
                        });
                        *left = if *left == 0 { 3 } else { *left - 1 };
                        *value >> *left & 1
                    }
                    _ => self.next() & 1,
                };
                bits = bits << 1 | bit;
            }
            let of = |c: char| fields.get(&c).map(|f| f.0);
            let same_long = of('a').is_some() && of('a') == of('h');
            // Two registers at once can't be the same when they are taken.
            let same_two = pattern.starts_with("11101100 010") && of('n') == of('d');
            // Without a shift it is another one, or none at all.
            let is_wrong = pattern.contains("ii0iiiii") && bits & 0x70C0 == 0 && bits & 1 << 21 != 0;
            if !same_long && !same_two && !is_wrong {
                return [(bits >> 16) as u16, bits as u16];
            }
        }
    }
}

struct One {
    name: &'static str,
    code: [u16; 2],
    condition: Option<u8>,
    touches: bool,
}

fn image(ops: &[One], states: &[u32], is_here: bool, tells_all: bool) -> Vec<u8> {
    let mut image = PROGRAM.to_vec();
    image.resize(PLAN, 0xFF);
    // Serial port 1 of an STM32F4.
    let port = if is_here { [0x4001_3800, 0x4002_1018, 1 << 14] } else { [0; 3] };
    let count = states.len() / STATE / 2;
    let mut words = port.to_vec();
    words.extend([u32::from(tells_all), ops.len() as u32, count as u32]);
    for op in ops {
        let mut half: Vec<u16> = op.condition.map(|c| 0xBF08 | u16::from(c) << 4).into_iter().collect();
        half.extend(op.code);
        // On to where it was called from.
        half.extend([0xF8DD, 0xF008]);
        half.resize(6, 0xBF00);
        words.extend(half.chunks(2).map(|h| u32::from(h[0]) | u32::from(h[1]) << 16));
        words.push(op.touches.into());
    }
    words.extend(states);
    image.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    image
}

fn here(image: &[u8]) -> String {
    let chip = Stm32::of("STM32F411CEU6").expect("it is known");
    let mut arm = Arm::new(image, chip, None);
    let mut said = String::new();
    while !said.contains(['.', '!']) {
        arm.run(arm.now() + 1.0);
        said += &String::from_utf8_lossy(&arm.said());
        if let Some((at, fault)) = arm.trouble {
            said += &format!("{at:08x}! {fault}");
        }
    }
    said
}

fn there(image: &[u8]) -> std::io::Result<String> {
    let path = std::env::temp_dir().join(format!("against-{}.bin", std::process::id()));
    std::fs::write(&path, image)?;
    let out = Command::new("qemu-system-arm")
        .args(["-M", "mps2-an386", "-display", "none", "-monitor", "none", "-serial", "none"])
        .args(["-semihosting-config", "enable=on,target=native", "-kernel"])
        .arg(&path)
        .output()?;
    std::fs::remove_file(path)?;
    // It talks to the debugger over the way for mistakes.
    Ok(String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned())
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |k: usize, usual| args.get(k).and_then(|a| a.parse().ok()).unwrap_or(usual);
    let (each, count): (usize, usize) = (number(0, 24), number(1, 256));
    let only = args.get(2);
    let mut luck = Luck(0x9E37_79B9_7F4A_7C15);
    let mut ops = Vec::new();
    for (name, pattern) in KINDS.iter().filter(|k| only.is_none_or(|o| k.0.contains(&**o))) {
        for _ in 0..each {
            let condition = (luck.next() % 16 == 0).then(|| (luck.next() % 14) as u8);
            ops.push(One { name, code: luck.encode(pattern), condition, touches: name.ends_with('*') });
        }
    }
    let states: Vec<u32> = (0..2 * count * STATE)
        .map(|k| match k % STATE {
            1 if k >= count * STATE => MIDDLE,
            14 => luck.next() & 0xF80F_0000,
            // Often rounded to the nearest, and with the mark that something was rounded.
            15 if luck.next() % 2 == 0 => luck.next() & 0xF000_009F | 0x10,
            15 => luck.next() & 0xF7C0_009F,
            _ => luck.value(),
        })
        .collect();
    let both = |ops: &[One], all: bool| -> std::io::Result<[String; 2]> {
        let begun = std::time::Instant::now();
        let ours = here(&image(ops, &states, true, all));
        let middle = begun.elapsed();
        let its = there(&image(ops, &states, false, all))?;
        eprintln!("{middle:.1?} here, {:.1?} in QEMU", begun.elapsed() - middle);
        Ok([ours, its])
    };
    let [ours, its] = both(&ops, false)?;
    for (who, said) in [("Here", &ours), ("QEMU", &its)] {
        if said.lines().count() <= ops.len() {
            let k = said.lines().count().saturating_sub(1);
            println!("{who} stopped at {} {:04x?}: {:?}", ops[k].name, ops[k].code, said.lines().last());
        }
    }
    let differ: Vec<usize> =
        ours.lines().zip(its.lines()).take(ops.len()).enumerate().filter(|(_, (a, b))| a != b).map(|(k, _)| k).collect();
    println!("{} instructions with {count} states each, {} differ", ops.len(), differ.len());
    let mut shown = Vec::new();
    for k in differ {
        let op = &ops[k];
        if shown.contains(&op.name) || shown.len() >= 12 {
            continue;
        }
        shown.push(op.name);
        println!("{} {:04x?}, if {:?}", op.name, op.code, op.condition);
        let [ours, its] = both(&ops[k..=k], true)?;
        let words = |said: &str| -> Vec<u32> {
            said.split_whitespace().filter_map(|w| u32::from_str_radix(w, 16).ok()).collect()
        };
        let (ours, its) = (words(&ours), words(&its));
        let step = STATE + if op.touches { 64 } else { 0 };
        let wrong = ours.chunks(step).zip(its.chunks(step)).enumerate().filter(|(_, (a, b))| a != b);
        for (j, (a, b)) in wrong.take(4) {
            if a.len() < step {
                continue;
            }
            let from = &states[(j + if op.touches { count } else { 0 }) * STATE..][..STATE];
            for i in (0..step).filter(|i| a[*i] != b[*i]) {
                println!("  state {j}, word {i}: {:08x} here, {:08x} there, {:08x?} before", a[i], b[i], from.get(i));
            }
            println!("  r {:08x?}\n  s {:08x?}", &from[..16], &from[16..]);
        }
    }
    Ok(())
}
