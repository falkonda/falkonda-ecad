//! Finds antennas that send together, and steers their beam.
//!
//!     cargo run --release -p ecad-antenna --example arrays -- BOARD.kicad_pcb GHZ [STEP_MM]

use ecad_advice::Advisor;
use ecad_antenna::{Found, Options, arrays, find};
use ecad_board::Board;
use ecad_rules::Rules;
use ecad_shape::Places;
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("a board");
    let hertz: f64 = std::env::args().nth(2).and_then(|a| a.parse().ok()).map_or(10.5e9, |g: f64| g * 1e9);
    let step = std::env::args().nth(3).and_then(|a| a.parse().ok());
    let board = Board::open(std::path::Path::new(&path)).unwrap();
    let rules = Rules::load(&board, &Places::new(&board));
    let advisor = Advisor::new(&board, &rules);
    let all = find(&advisor, &board);
    let copper: Vec<_> = all.iter().filter_map(|f| if let Found::Copper(a) = f { Some(a) } else { None }).collect();
    println!("{} found, {} of copper", all.len(), copper.len());
    for a in &copper {
        println!("  {:?} {} patches, fed {:?} layer {}, guess {:?}", a.plug, a.patches(), a.feed.at, a.feed.layer, a.guess(&advisor));
    }
    for array in arrays(&copper) {
        let _ = std::io::Write::flush(&mut std::io::stdout());
        println!("array of {}, ways {:?}, middle {}, limit {:?}", array.members.len(), array.ways, array.middle, array.limit(0, hertz));
        let options = Options { from: 0.85 * hertz, to: 1.15 * hertz, step, case: [None, None], surface: Default::default(), listen: vec![] };
        let start = Instant::now();
        let beams = match array.solve(&advisor, &board, &copper, options, hertz, &mut |time| {
            eprintln!("    {:.2} ns after {:.0} s", time * 1e9, start.elapsed().as_secs_f64());
            true
        }) {
            Ok(b) => b,
            Err(e) => {
                println!("  {e}");
                continue;
            }
        };
        let seen = &beams.seen;
        println!("  {} cells, {} steps, {:.1} s, {:.0} dB left, {:?}", seen.cells, seen.steps, start.elapsed().as_secs_f64(), seen.left, beams.remarks);
        for (i, h) in seen.hertz.iter().enumerate().step_by(10) {
            println!("    {:.3} GHz {:.1} dB, others {:.1?}", h / 1e9, 20.0 * seen.back[i].magnitude().log10(), seen.others.iter().map(|o| 20.0 * o[i].magnitude().log10()).collect::<Vec<_>>());
        }
        println!("  {:?}", seen.far);
        for way in 0..array.ways.len() {
            for to in [0.0, 15.0, 30.0, 45.0, 60.0] {
                let b = beams.steer(way, to);
                println!("  way {way} to {to}: at {:.1}, {:.1} dBi, {:.1} wide, side {:?}, back {:.1} dB, phase {:.0}", b.at, 10.0 * b.gain.log10(), b.width, b.side.map(|(s, a)| (10.0 * s.log10(), a)), 20.0 * b.back.log10(), b.phase);
            }
        }
    }
}
