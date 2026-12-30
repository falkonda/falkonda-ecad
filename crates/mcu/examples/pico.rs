//! Runs a program on an RP2040 alone, to look for mistakes: what it says, its pins, its speed.
//!
//! `cargo run --release -p ecad-mcu --example pico -- FILE SECONDS ["what to type"]`

use ecad_mcu::{Chip, Core, Stop, open};
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = args.first().expect("a file");
    let last: f64 = args.get(1).map_or(1.0, |s| s.parse().expect("seconds"));
    let mut types = args.get(2).map(|t| t.replace("\\n", "\r\n").replace("\\x04", "\x04"));
    let firmware = open(file.as_ref()).unwrap_or_else(|e| panic!("{e}"));
    let mut core = Chip::Pico.start(&firmware, Some(12e6)).unwrap_or_else(|e| panic!("{e}"));
    let shows = std::env::var("PINS").is_ok();
    core.watch(if shows { (1 << 30) - 1 } else { 0 });
    let begun = std::time::Instant::now();
    let mut old = [None; 30];
    let (mut at, mut stops) = (0.0, 0u64);
    while at < last {
        at += 1e-3;
        loop {
            match core.run(at) {
                Stop::Time => break,
                Stop::Sample(..) => core.give(0.5),
                Stop::Pins if shows => {
                    for (k, was) in old.iter_mut().enumerate() {
                        let now = Some(core.pin(k));
                        if now != *was {
                            println!("{:.9} {k} {:?}", core.changed(), core.pin(k));
                            *was = now;
                        }
                    }
                }
                _ => {}
            }
            stops += 1;
        }
        std::io::stdout().write_all(&core.said()).expect("a place to write");
        if at > last / 2.0
            && let Some(text) = types.take()
        {
            core.hear(text.as_bytes());
        }
    }
    let Core::Pico(p) = &mut core else { return };
    let took = begun.elapsed().as_secs_f64();
    println!("\n{:.3} s in {took:.2} s, {stops} stops, {:.0} MHz, charge {:?}", p.now(), p.hz() / 1e6, p.charge());
    println!("{:?} {:?}\n{}", p.trouble(), p.misses(), p.state());
}
