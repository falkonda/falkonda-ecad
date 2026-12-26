//! Patches for 10.5 GHz: the one that the makers of the AERIS-10 radar calculated with openEMS, and one
//! column of eight as on their board.
//!
//!     cargo run --release -p ecad-fields --example patches one|column STEP_MM PLIES [PERMITTIVITY]

use ecad_fields::{Area, Copper, Feed, Flat, Layer, Run};
use std::time::Instant;

/// The insulation in thinner sheets of the same, so that the grid gets lines between them.
fn plies(shape: &Area, thick: f64, count: usize, permittivity: f64, loss: f64) -> Vec<Layer> {
    let at = |i: usize| thick * i as f64 / count as f64;
    (0..count).map(|i| Layer { shape: vec![shape.clone()], from: at(i), to: at(i + 1), permittivity, loss }).collect()
}

/// 7.401 by 9.545 mm on 0.102 mm, fed from below 1.49 mm beside its middle. openEMS: 10.495 GHz, 47 ohms,
/// 7.19 dBi, 57 % go out.
fn one(step: f64, count: usize, permittivity: f64) -> Flat {
    let board = Area::rectangle([-19.05, -18.0], [19.05, 18.0]);
    let patch = Area::rectangle([-3.7005, -4.7725], [3.7005, 4.7725]);
    Flat {
        layers: plies(&board, thick(), count, permittivity, number_loss()),
        copper: vec![Copper { height: 0.0, areas: vec![board] }, Copper { height: thick(), areas: vec![patch] }],
        posts: vec![],
        feeds: vec![Feed { from: [1.49, 0.0, 0.0], to: [1.49, 0.0, thick()], half: [0.0; 2], ohms: 50.0 }],
        near: [[-3.7, -4.77], [3.7, 4.77]],
        steps: [step, 1.0],
        hertz: [8.5e9, 12.5e9],
        square: std::env::var("SQUARE").ok().and_then(|v| v.parse().ok()).unwrap_or(0.027),
    }
}

/// Along x: a line of 1.08 mm, and patches of 7.36 by 7.86 mm every 14.99 mm on 0.508 mm.
fn column(step: f64, count: usize, permittivity: f64) -> Flat {
    let board = Area::rectangle([-10.0, -14.0], [128.0, 14.0]);
    let (w, half) = (0.54, 3.93);
    let mut upper = vec![[0.0, -w]];
    for i in 0..8 {
        let from = 11.79 + 14.99 * f64::from(i);
        upper.extend([[from, -w], [from, -half], [from + 7.36, -half]]);
        if i < 7 {
            upper.push([from + 7.36, -w]);
        }
    }
    let lower: Vec<[f64; 2]> = upper.iter().rev().map(|p| [p[0], -p[1]]).collect();
    let outline = upper.into_iter().chain(lower).collect();
    let at = step / 3.0;
    Flat {
        layers: plies(&board, 0.508, count, permittivity, number_loss()),
        copper: vec![Copper { height: 0.0, areas: vec![board] }, Copper { height: 0.508, areas: vec![Area { outline, holes: vec![] }] }],
        posts: vec![],
        feeds: vec![Feed { from: [at, 0.0, 0.0], to: [at, 0.0, 0.508], half: [w - step / 3.0, 0.0], ohms: 50.0 }],
        near: [[0.0, -4.0], [124.5, 4.0]],
        steps: [step, 1.0],
        hertz: [8.5e9, 12.5e9],
        square: std::env::var("SQUARE").ok().and_then(|v| v.parse().ok()).unwrap_or(0.027),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, other: f64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(other);
    let is_one = args.first().is_none_or(|a| a == "one");
    let (step, count) = (number(1, 0.4), number(2, 2.0) as usize);
    let flat = if is_one { one(step, count, number(3, 3.48)) } else { column(step, count, number(3, 3.66)) };
    let start = Instant::now();
    let mut run = Run::new(&flat.scene(), 0, flat.hertz[0], flat.hertz[1]);
    let listen: Vec<f64> = if args.len() > 4 { (0..9).map(|i| 9.7e9 + 0.2e9 * f64::from(i)).collect() } else { vec![] };
    if !listen.is_empty() {
        run.listen(&listen);
    }
    run.settle(std::env::var("DOWN").ok().and_then(|v| v.parse().ok()).unwrap_or(40.0), &mut |_| start.elapsed().as_secs() < 200);
    let hertz: Vec<f64> = (0..=800).map(|i| 8.5e9 + 5e6 * f64::from(i)).collect();
    let answer = run.answer(&hertz);
    let back: Vec<f64> = answer.out[0].iter().map(|r| 20.0 * r.magnitude().log10()).collect();
    println!("{args:?}: {} cells, {} steps, {:.0} s, unknown {:.0} dB", run.cells(), answer.steps, start.elapsed().as_secs_f64(), answer.left);
    for i in (1..800).filter(|&i| back[i] < -4.0 && back[i] <= back[i - 1] && back[i] < back[i + 1]) {
        println!("  dip at {:.3} GHz, {:.1} dB", hertz[i] / 1e9, back[i]);
    }
    for f in run.far() {
        let into = 1.0 - answer.out[0][((f.hertz - 8.5e9) / 5e6).round() as usize].magnitude().powi(2);
        let part = f.out / into;
        println!("  {:.2} GHz: {:.0} % get in, {:.0} % of that go out, {:.2} dBi over all around, gain {:.2} dBi towards {:.0?}",
            f.hertz / 1e9, 100.0 * into, 100.0 * part, 10.0 * (f.gain / f.out).log10(), 10.0 * f.gain.log10(), f.towards);
    }
}

fn number_loss() -> f64 {
    std::env::var("LOSS").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0037)
}

fn thick() -> f64 {
    std::env::var("THICK").ok().and_then(|v| v.parse().ok()).unwrap_or(0.102)
}
