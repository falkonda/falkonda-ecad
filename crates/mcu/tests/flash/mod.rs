/// Says "runs", then lets GPIO8 be high for 100 µs and low for 300 µs, again and again, and says each time
/// whether GPIO9 is high. It uses `esp_rom_printf` and `esp_rom_delay_us` of the chip.
const PROGRAM: [u32; 25] = [
    0x00000517, 0x05a50513, 0x400002b7, 0x028280e7, 0x60091437, 0x08000313, 0x56642a23, 0x10000493,
    0x4901d044, 0x0513c404, 0x02b70640, 0x80e74000, 0xc4440402, 0x12c00513, 0x400002b7, 0x040280e7,
    0x00000517, 0x02050513, 0x81a55c4c, 0x09058985, 0x400002b7, 0x028280e7, 0x7572b7f1, 0x000a736e,
    0x00206425,
];

/// Sleeps lightly for 2720 ticks of the slow clock of 136 kHz with GPIO8 high, says "slept", and then deeply
/// for 6800 ticks. If it begins because of that, it says "woke".
pub const SLEEPER: [u32; 59] = [
    0x600b0437, 0x600b14b7, 0xc0048493, 0x600b1937, 0x600919b7, 0x10000293, 0x08000513, 0x56a9aa23,
    0x0259a223, 0x41042503, 0x01f57513, 0x00500593, 0x04b50e63, 0x02092223, 0x00001637, 0xaa060613,
    0x0059a423, 0x064000ef, 0x15c42503, 0xfe055ee3, 0x0059a623, 0x00000517, 0x08850513, 0x040000ef,
    0x00004537, 0xa9850513, 0x40000337, 0x04030313, 0x000300e7, 0x00100513, 0x02a92223, 0x00002637,
    0xa9060613, 0x024000ef, 0x0000006f, 0x00000517, 0x05750513, 0x008000ef, 0x0000006f, 0x40000337,
    0x02830313, 0x00030067, 0x10000537, 0x00a4a823, 0x0144a583, 0x00c585b3, 0x80000537, 0x02a4aa23,
    0x00b4a023, 0x00a4a223, 0x01000593, 0x12b42423, 0x16a42423, 0x12a42023, 0x00008067, 0x70656c73,
    0x77000a74, 0x0a656b6f, 0x00000000,
];

/// Asks a memory at the bus who it is (0x9F), writes four bytes to address 1 and reads them back, over GPIO6
/// (clock, 10 MHz), GPIO7 (out), GPIO2 (in) and GPIO18 (choice). It says both answers, the first byte last.
pub const READER: [u32; 75] = [
    0x60081437, 0x600914b7, 0x03f00513, 0x56a4a623, 0x04100513, 0x56a4a823, 0x04400513, 0x58a4ae23,
    0x00040537, 0x0c050513, 0x02a4a223, 0x08200513, 0x24a4aa23, 0x60090937, 0x00001537, 0x20050513,
    0x00a92623, 0x00001537, 0x00a92e23, 0x02a92023, 0x04a92623, 0x00003537, 0x04350513, 0x00a42623,
    0x03e00513, 0x02a42023, 0x09f00593, 0x90000637, 0x01700693, 0x068000ef, 0x098000ef, 0x00600593,
    0x80000637, 0x00000693, 0x054000ef, 0x44332537, 0x21150513, 0x08a42c23, 0x10000513, 0x00a42223,
    0x00200593, 0xc8000637, 0x01f00693, 0x030000ef, 0x7d000513, 0x40000337, 0x04030313, 0x000300e7,
    0x08042c23, 0x00300593, 0xd0000637, 0x01f00693, 0x00c000ef, 0x03c000ef, 0x0000006f, 0x70000537,
    0x00b56533, 0x00a42c23, 0x00c42823, 0xb8000537, 0x00a42a23, 0x00d42e23, 0x01000537, 0x00a42023,
    0x00042703, 0x00a77733, 0xfe071ce3, 0x00008067, 0x09842583, 0x00000517, 0x01450513, 0x40000337,
    0x02830313, 0x00030067, 0x000a7825,
];

/// The flash with the first program.
pub fn flash() -> Vec<u8> {
    flash_with(&PROGRAM)
}

/// The flash with a program in the place of a bootloader.
pub fn flash_with(program: &[u32]) -> Vec<u8> {
    let bytes: Vec<u8> = program.iter().flat_map(|w| w.to_le_bytes()).collect();
    let words = [0x2002_01E9u32, 0x4081_0000, 0xEE, 13, 0, 0, 0x4081_0000, bytes.len() as u32];
    let mut out: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    out.extend(&bytes);
    out.resize((out.len() + 1).next_multiple_of(16) - 1, 0);
    out.push(bytes.iter().fold(0xEF, |sum, b| sum ^ b));
    // So that it counts as all that is in the flash.
    out.resize(0x8000, 0xFF);
    out.extend([0xAA, 0x50]);
    out
}
