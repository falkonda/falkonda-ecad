//! A small program on an ESP32-C6, begun by the program that is burnt into the chip.

use ecad_mcu::{Chip, Core, Pin, Stop, read};

mod flash;
use flash::{PLAYER, READER, SLEEPER, flash, flash_with};

fn start(chip: &str) -> Core {
    start_with(chip, &flash())
}

fn start_with(chip: &str, flash: &[u8]) -> Core {
    let mut core = Chip::of(chip).unwrap().start(&read(flash).unwrap(), None).unwrap();
    core.set_level(9, true);
    core.watch(1 << 8 | 1 << 9);
    core.reset(true);
    core
}

/// Runs for a time, and gives when GPIO8 changed and to what, and what the program said.
fn run(
    core: &mut Core,
    until: f64,
    mut each: impl FnMut(&mut Core, f64) -> Stop,
) -> (Vec<(f64, Pin)>, String) {
    let (mut edges, mut said) = (Vec::new(), Vec::new());
    loop {
        let stop = each(core, until);
        said.extend(core.said());
        match stop {
            Stop::Time if core.now() >= until - 1e-7 => break,
            Stop::Pins => edges.push((core.changed(), core.pin(8))),
            _ => {}
        }
    }
    edges.dedup_by_key(|e| e.1);
    (edges, String::from_utf8(said).unwrap())
}

#[test]
fn a_program_runs_from_the_flash() {
    let mut core = start("ESP32-C6-WROOM-1-N8");
    let (edges, said) = run(&mut core, 0.05, Core::run);
    assert!(said.starts_with("ESP-ROM:esp32c6-20220919"), "{said}");
    assert!(said.contains("boot:0x8 (SPI_FAST_FLASH_BOOT)"), "{said}");
    assert!(said.contains("runs"), "{said}");
    assert!(said.contains("1 1 1 "), "{said}");
    let highs: Vec<f64> =
        edges.windows(2).filter(|w| w[0].1 == Pin::High).map(|w| w[1].0 - w[0].0).collect();
    assert!(highs.len() > 10, "{edges:?}");
    // The loop of the chip that waits is a few cycles late.
    assert!(highs.iter().all(|h| (h - 100e-6).abs() < 2e-6), "{highs:?}");
}

#[test]
fn it_sleeps_and_its_clock_wakes_it() {
    let mut core = start_with("ESP32-C6", &flash_with(&SLEEPER));
    let (edges, said) = run(&mut core, 0.07, Core::run);
    let up = edges.iter().position(|e| e.1 == Pin::High).unwrap();
    // 2720 ticks of 136 kHz.
    let slept = edges[up + 1].0 - edges[up].0;
    assert!((slept - 0.020).abs() < 20e-6, "{slept}");
    assert!(said.contains("slept") && !said.contains("woke"), "{said}");
    // In deep sleep it lets go of its pins, and 50 ms later it begins anew.
    assert!(core.sleeps());
    assert_eq!(core.pin(8), Pin::Free);
    let (_, said) = run(&mut core, 0.15, Core::run);
    assert!(said.contains("rst:0x5 (SLEEP_WAKEUP)") && said.contains("woke"), "{said}");
    assert!(!core.sleeps());
}

/// The figures are those of its data sheet: 27 mA with the processor at work, 180 µA in light sleep, 7 µA in deep.
#[test]
fn its_current_follows_what_it_does() {
    let mut core = start_with("ESP32-C6", &flash_with(&SLEEPER));
    let mut steps = Vec::new();
    run(&mut core, 0.07, |core, until| {
        let stop = core.run(until);
        if stop == Stop::Power {
            steps.push((core.now(), core.charge()));
        }
        stop
    });
    let asleep: Vec<_> = steps.iter().filter(|s| s.1.1 < 1e-3).collect();
    let [light, deep] = asleep[..] else { panic!("{steps:?}") };
    assert_eq!((light.1.1, deep.1.1), (180e-6, 7e-6));
    let woke = steps.iter().find(|s| s.0 > light.0).unwrap();
    assert!(((woke.1.0 - light.1.0) - 180e-6 * (woke.0 - light.0)).abs() < 1e-9);
    // Between both it works, with the clocks of some parts on.
    assert!((0.012..0.038).contains(&woke.1.1), "{woke:?}");
    let before = core.charge().0;
    let from = core.now();
    core.run(from + 0.01);
    assert!((core.charge().0 - before - 7e-8).abs() < 1e-12);
}

/// It asks whether whole bytes will do, and takes the answer to them.
#[test]
fn a_bus_hands_over_whole_bytes() {
    let mut core = start_with("ESP32-C6", &flash_with(&READER));
    core.watch(1 << 6 | 1 << 7 | 1 << 18);
    let mut messages = Vec::new();
    let (_, said) = run(&mut core, 0.04, |core, until| {
        let stop = core.run(until);
        if stop == Stop::Bytes {
            let message = core.message().unwrap();
            assert_eq!((message.clock, message.data), (6, 7));
            // The two in the middle only send.
            let reads = !matches!(message.bytes[0], 2 | 6);
            assert_eq!(message.answers, reads.then_some(2));
            assert!((message.bit - 100e-9).abs() < 1e-12, "{}", message.bit);
            let answers: Vec<_> = (0..message.bytes.len()).map(|k| Some(0x10 + k as u8)).collect();
            core.reply(&answers);
            messages.push(message.bytes);
        }
        stop
    });
    assert_eq!(messages[0][0], 0x9F);
    assert_eq!(messages[1..3], [vec![6], vec![2, 0, 0, 1, 0x11, 0x22, 0x33, 0x44]]);
    assert_eq!(messages[3][..4], [3, 0, 0, 1]);
    assert!(said.contains("131211\r\n") && said.contains("17161514\r\n"), "{said}");
}

#[test]
fn a_button_at_the_start_waits_for_a_download() {
    let mut core = start("ESP32-C6");
    core.set_level(9, false);
    core.set_level(8, true);
    let (edges, said) = run(&mut core, 0.02, Core::run);
    assert!(said.contains("waiting for download") || said.contains("wait usb download"), "{said}");
    assert!(edges.iter().all(|e| e.1 != Pin::Low));
}

#[test]
fn going_back_changes_nothing() {
    let straight = run(&mut start("ESP32-C6"), 0.04, Core::run);
    let mut chance = 0x1234_5678_9ABC_DEF1u64;
    let mut core = start("ESP32-C6");
    let again = run(&mut core, 0.04, |core, until| {
        chance ^= chance << 13;
        chance ^= chance >> 7;
        chance ^= chance << 17;
        let now = core.now();
        let outer = core.keep();
        core.forget(&outer);
        // Ahead in two pieces, and back once or twice: to the second moment, then to the first.
        if chance % 3 == 0 {
            core.run((now + 20e-6).min(until));
            let inner = core.keep();
            core.run((now + 50e-6).min(until));
            if chance % 2 == 0 {
                core.go_back(&inner);
                core.run((now + 30e-6).min(until));
            }
            core.go_back(&outer);
        }
        core.run((now + 17e-6).min(until))
    });
    assert_eq!(straight, again);
}

#[test]
fn a_program_for_another_chip_is_refused() {
    let mut bytes = flash();
    bytes[12] = 5;
    let chip = Chip::of("ESP32-C6-MINI-1-N4").unwrap();
    let said = chip.start(&read(&bytes).unwrap(), None).unwrap_err();
    assert_eq!(said, "This program is for an ESP32-C3, and here is an ESP32-C6.");
    assert_eq!(Chip::of("ESP32-C61-WROOM-1").map(|c| c.name()), None);
}

/// Whoever takes the sound at once has to get the same as somebody who looks at each edge.
#[test]
fn sound_goes_out_at_once_and_by_edges() {
    const PINS: [usize; 3] = [6, 7, 18];
    let begin = || {
        let mut core = start_with("ESP32-C6", &flash_with(&PLAYER));
        core.watch(PINS.iter().fold(0, |all, p| all | 1 << p));
        core
    };
    let mut whole: Vec<u32> = Vec::new();
    let mut frame = 0.0;
    run(&mut begin(), 0.03, |core, until| {
        let stop = core.run(until);
        if stop == Stop::Tones {
            let tones = core.tones().unwrap();
            assert_eq!([tones.clock, tones.side, tones.data], PINS);
            assert_eq!((tones.slots, tones.room), (2, 16));
            assert!(tones.is_late && tones.is_left_first);
            whole.extend(tones.words);
            frame = tones.frame;
            core.tones_are_taken();
        }
        stop
    });
    // 160 MHz by 14 5/29, 8 and 32.
    assert!((1.0 / frame - 44_099.6).abs() < 0.5, "{}", 1.0 / frame);
    assert_eq!(whole[..4], [0x2000_0000, 0x1000_0000, 0x2000_0000, 0x1000_0000]);
    assert_eq!(whole[64..66], [0xE000_0000, 0xF000_0000]);
    assert_eq!(whole[128..256], whole[..128]);

    let mut core = begin();
    let mut was = [false; 2];
    let mut bits: Vec<bool> = Vec::new();
    let mut edges = Vec::new();
    run(&mut core, 0.03, |core, until| {
        let stop = core.run(until);
        if stop == Stop::Pins {
            let [clock, side, data] = PINS.map(|p| core.pin(p) == Pin::High);
            if clock && !was[0] {
                // The number of a side begins one bit after its wire has changed.
                if was[1] != side || !bits.is_empty() {
                    bits.push(data);
                }
                was[1] = side;
                edges.push(core.changed());
            }
            was[0] = clock;
        }
        stop
    });
    let word = |b: &[bool]| b.iter().fold(0u32, |sum, b| sum << 1 | u32::from(*b)) << 16;
    let seen: Vec<u32> = bits[1..].chunks_exact(16).map(word).collect();
    let from = whole.windows(200).position(|w| w == &seen[..200]);
    assert!(from.is_some_and(|k| k < 4), "{:x?}", &seen[..8]);
    let each = (edges[3200] - edges[0]) / 3200.0;
    assert!((each * 32.0 / frame - 1.0).abs() < 1e-3, "{each}");
}
