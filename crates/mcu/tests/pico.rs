//! A program on an RP2040 without a board. `programs/pico` is its source, `pico.bin` what is in the flash.
//! It makes a wave of 1 kHz, a quarter of it high, at GPIO2, and changes GPIO3 each millisecond in an
//! interrupt. It answers the letters that come in at GPIO1.

use ecad_mcu::{Chip, Core, Pin, Reference, Source, Stop, read};

mod sensor;
use sensor::Sensor;

const PROGRAM: &[u8] = include_bytes!("pico.bin");
const LAMPS: usize = 6;
const SDA: usize = 4;
const SCL: usize = 5;

struct Table {
    core: Core,
    sensor: Option<Sensor>,
    seen: Vec<(f64, usize, Pin)>,
    pins: Vec<Pin>,
    volts: f64,
    warmth: f64,
}

/// The program as the file that is dropped on a Pico: blocks of 256 bytes, each with its place.
fn uf2() -> Vec<u8> {
    let count = PROGRAM.len().div_ceil(256);
    let mut out = Vec::new();
    for (k, piece) in PROGRAM.chunks(256).enumerate() {
        let place = 0x1000_0000 + 256 * k as u32;
        for word in [0x0A32_4655, 0x9E5D_5157, 0x2000, place, 256, k as u32, count as u32, 0xE48B_FF56] {
            out.extend(word.to_le_bytes());
        }
        out.extend(piece);
        out.resize(512 * (k + 1) - 4, 0);
        out.extend(0x0AB1_6F30u32.to_le_bytes());
    }
    out
}

impl Table {
    fn new(quartz: f64) -> Table {
        let core = Chip::of("RP2040").unwrap().start(&read(&uf2()).unwrap(), Some(quartz)).unwrap();
        let mut t =
            Table { core, sensor: None, seen: Vec::new(), pins: vec![Pin::Free; 30], volts: 0.0, warmth: 0.706 };
        for pin in [1, SDA, SCL, 9, 31] {
            t.core.set_level(pin, true);
        }
        t.core.watch((1 << 30) - 1);
        t
    }

    /// Up to where it answers.
    fn ready() -> Table {
        let mut t = Table::new(12e6);
        t.run(0.07);
        assert_eq!(t.said(), "ready 0\r\n");
        t.seen.clear();
        t
    }

    fn run(&mut self, seconds: f64) {
        let end = self.core.now() + seconds;
        loop {
            match self.core.run(end) {
                Stop::Time => return,
                Stop::Sample(source, reference) => {
                    assert_eq!(reference, Reference::Supply);
                    let volts = if source == Source::Pin(0) { self.volts } else { self.warmth };
                    self.core.give(volts / 3.3);
                }
                Stop::Pins => {
                    for (k, old) in self.pins.iter_mut().enumerate() {
                        let new = self.core.pin(k);
                        if new != std::mem::replace(old, new) {
                            self.seen.push((self.core.changed(), k, new));
                        }
                    }
                    self.see_wire();
                    // What it sends over SPI comes back to it.
                    self.core.set_level(16, self.core.pin(19) == Pin::High);
                }
                _ => {}
            }
        }
    }

    fn see_wire(&mut self) {
        let mut pulls = self.sensor.as_ref().is_some_and(|s| s.pulls);
        for _ in 0..2 {
            let [clock, line] = [SCL, SDA].map(|p| self.core.pin(p) != Pin::Low);
            let line = line && !pulls;
            if let Some(sensor) = &mut self.sensor {
                pulls = sensor.see(clock, line);
            }
            self.core.set_level(SCL, clock);
            self.core.set_level(SDA, line && !pulls);
        }
    }

    fn times(&self, pin: usize, does: Pin) -> Vec<f64> {
        self.seen.iter().filter(|s| (s.1, s.2) == (pin, does)).map(|s| s.0).collect()
    }

    fn said(&mut self) -> String {
        String::from_utf8(self.core.said()).unwrap()
    }

    fn ask(&mut self, letter: &str) -> String {
        self.core.hear(letter.as_bytes());
        // To clear a sector of the flash takes 45 ms.
        self.run(if letter == "F" { 0.08 } else { 0.02 });
        self.said().trim_end().to_owned()
    }
}

fn close(a: f64, b: f64, by: f64) {
    assert!((a / b - 1.0).abs() < by, "{a} is not {b}");
}

#[test]
fn waves_and_interrupts_are_on_time() {
    // A wrong quartz makes all of it faster.
    for quartz in [12e6, 13e6] {
        let mut t = Table::new(quartz);
        // Time is counted in parts that fit the usual clocks, others are rounded to some millionths.
        let by = if quartz == 12e6 { 1e-9 } else { 1e-5 };
        t.run(0.15);
        assert_eq!(t.core.hz(), 125e6 * quartz / 12e6);
        let ms = 1e-3 * 12e6 / quartz;
        let (up, down) = (t.times(2, Pin::High), t.times(2, Pin::Low));
        close((up[60] - up[10]) / 50.0, ms, by);
        let first = down.iter().find(|d| **d > up[10]).unwrap();
        close(first - up[10], ms / 4.0, by.max(1e-6));
        // Each alarm is set some microseconds after the one before has rung.
        let rings = t.times(3, Pin::High);
        close((rings[30] - rings[5]) / 25.0, 2.0 * ms, 3e-3);
        assert_eq!(t.core.trouble(), None);
    }
}

#[test]
fn it_counts_cycles_and_talks_to_its_second_processor() {
    let mut t = Table::ready();
    assert_eq!(t.ask("A"), "66");
    assert_eq!(t.ask("2"), "143");
    // 125,001 rounds of `subs` and `bne`, which take 3 cycles, and some interrupts in between.
    let took = t.ask("t");
    let took: f64 = took.split(' ').next().unwrap().parse().unwrap();
    close(took, 125_001.0 * 3.0 / 125.0, 3e-3);
}

/// One third and the sine of 1, as IEEE 754 rounds them.
#[test]
fn the_burnt_in_functions_calculate() {
    let mut t = Table::ready();
    assert_eq!(t.ask("f"), format!("{} {}", 1f32.sin(), 1.0 / 3.0));
}

#[test]
fn it_measures() {
    let mut t = Table::ready();
    for volts in [0.0, 0.7, 1.65, 3.29] {
        t.volts = volts;
        let said = t.ask("a");
        let (knob, warm) = said.split_once(' ').unwrap();
        close(knob.parse::<f64>().unwrap() + 1.0, volts / 3.3 * 4096.0 + 1.0, 2e-3);
        close(warm.parse().unwrap(), 0.706 / 3.3 * 4096.0, 2e-3);
    }
}

#[test]
fn it_reads_a_sensor() {
    let mut t = Table::ready();
    assert_eq!(t.ask("i"), "false [0, 0] true", "nobody is there");
    t.sensor = Some(Sensor::new());
    t.seen.clear();
    assert!(t.ask("i").starts_with("true [30, "));
    let ups = t.times(SCL, Pin::Up);
    let shortest = ups.windows(2).map(|w| w[1] - w[0]).fold(1.0, f64::min);
    // The hal counts 312 cycles for 400 kHz, and the sheet adds some to that: 4.3.14.
    assert!((2.4e-6..2.8e-6).contains(&shortest), "{shortest}");
}

#[test]
fn bytes_go_round() {
    let mut t = Table::ready();
    assert_eq!(t.ask("s"), "[165, 60, 1]");
    let ups = t.times(18, Pin::High);
    assert_eq!(ups.len(), 24);
    // 125 MHz through 32 is the fastest that isn't above 4 MHz.
    close(ups[7] - ups[0], 7.0 * 32.0 / 125e6, 1e-6);
}

/// The lamps get 24 bits each: a one is high for 0.8 µs and a zero for 0.4 µs, in 1.25 µs.
#[test]
fn a_state_machine_drives_lamps_by_dma() {
    let mut t = Table::ready();
    assert_eq!(t.ask("l"), "lamps");
    let (ups, downs) = (t.times(LAMPS, Pin::High), t.times(LAMPS, Pin::Low));
    assert_eq!((ups.len(), downs.len()), (72, 72));
    close((ups[71] - ups[0]) / 71.0, 1.25e-6, 2e-3);
    let bits = ups.iter().zip(&downs).map(|(u, d)| {
        let high = d - u;
        assert!((high - 0.375e-6).abs() < 0.13e-6 || (high - 0.875e-6).abs() < 0.13e-6, "{high}");
        high > 0.6e-6
    });
    let mut words = [0u32; 3];
    for (k, bit) in bits.enumerate() {
        words[k / 24] = words[k / 24] << 1 | u32::from(bit);
    }
    assert_eq!(words, [0x010_2FF, 0xFF_00FF, 0x80_0000]);
}

#[test]
fn a_state_machine_measures_a_pulse() {
    let mut t = Table::ready();
    t.core.hear(b"m");
    t.run(0.001);
    t.core.set_level(7, true);
    t.run(100e-6);
    t.core.set_level(7, false);
    t.run(0.01);
    let said = t.said();
    // Two instructions for each round.
    close(said.trim_end().parse().unwrap(), 100e-6 * 125e6 / 2.0, 1e-3);
}

#[test]
fn it_sleeps_and_waits() {
    let mut t = Table::ready();
    let slept = t.ask("z");
    let us: f64 = slept.strip_prefix("slept ").unwrap().parse().unwrap();
    assert!((9000.0..10100.0).contains(&us), "{us}");
    assert_eq!(t.ask("b"), "");
    assert_eq!(t.core.pin(25), Pin::High);
    t.core.set_level(9, false);
    t.run(0.002);
    assert_eq!((t.said().as_str(), t.core.pin(25)), ("pressed\r\n", Pin::Low));
}

#[test]
fn the_watchdog_bites() {
    let mut t = Table::ready();
    assert_eq!(t.ask("w"), "waits");
    t.run(0.08);
    assert_eq!(t.said(), "ready 1\r\n", "it began again because of the timer");
}

#[test]
fn it_writes_its_flash() {
    let mut t = Table::ready();
    assert_eq!(t.ask("F"), "ffffffff 5a5a5a5a");
    // The flash keeps it without power.
    t.core.reset(true);
    t.run(0.08);
    assert_eq!(t.said(), "ready 0\r\n");
    assert_eq!(t.ask("F"), "5a5a5a5a 5a5a5a5a");
}

/// A board goes back a little in time when one of its parts changes its mind.
#[test]
fn it_goes_back() {
    let mut t = Table::ready();
    let kept = t.core.keep();
    let first = [t.ask("F"), t.ask("2"), t.ask("t"), t.ask("l")];
    let (seen, end) = (std::mem::take(&mut t.seen), t.core.now());
    t.core.go_back(&kept);
    t.pins = (0..30).map(|k| t.core.pin(k)).collect();
    assert_eq!([t.ask("F"), t.ask("2"), t.ask("t"), t.ask("l")], first);
    assert_eq!((t.core.now(), t.seen.len()), (end, seen.len()));
    assert!(t.seen == seen);
}

#[test]
fn a_mistake_is_told() {
    let mut t = Table::ready();
    assert_eq!(t.ask("x"), "breaks");
    assert!(t.core.trouble().is_some_and(|t| t.contains("0x30000000")), "{:?}", t.core.trouble());
    assert_eq!(t.ask("A"), "", "it never comes back from there");
}

#[test]
fn without_a_program_it_waits() {
    let nothing = Chip::Pico.start(&read(&[0xFF; 512]).unwrap(), None);
    assert!(nothing.is_err_and(|e| e.contains("boot2")));
    // With the button held it doesn't begin either.
    let mut t = Table::new(12e6);
    t.core.set_level(31, false);
    t.core.reset(true);
    t.run(0.1);
    assert!(t.core.waits());
    assert_eq!(t.said(), "");
}
