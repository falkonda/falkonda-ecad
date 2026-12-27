//! Places the parts of finished boards again, from their nets alone, and judges the outcome beside the
//! board of people. Without tracks, so that a change to the search can be judged in a minute.
//!
//!     score [--seeds N] [--drawn] [--save DIR] BOARD...
//!
//! `--drawn` keeps the edge of the board. The numbers of ours are means over the seeds; `wires` and `pulls`
//! are the costs that the search goes by.

use ecad_arrange::review::{Habit, Review, review};
use ecad_arrange::{Options, arrange};
use ecad_autoroute::strip;
use ecad_board::{Board, Layer};
use ecad_roles::{Drawn, Roles};
use ecad_schematic::Design;
use rayon::prelude::*;
use std::path::Path;

fn line(name: &str, all: &[Review], rest: &str) -> String {
    let mean = |of: &dyn Fn(&Review) -> Option<f64>| {
        let found: Vec<f64> = all.iter().filter_map(of).collect();
        (!found.is_empty()).then(|| found.iter().sum::<f64>() / found.len() as f64)
    };
    let mut out = format!("{name:28.28}{:6.2}", mean(&|r| Some(r.points())).unwrap_or(0.0));
    for h in Habit::ALL {
        match mean(&|r| r.of(h).map(|c| c.good)) {
            Some(n) => out.push_str(&format!("{n:>9.2}")),
            None => out.push_str(&format!("{:>9}", "-")),
        }
    }
    out + "  " + rest
}

fn main() {
    let (mut seeds, mut keeps_edge, mut save, mut paths) = (2, false, None, Vec::new());
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--seeds" => seeds = args.next().unwrap().parse().unwrap(),
            "--drawn" => keeps_edge = true,
            "--save" => save = args.next(),
            _ => paths.push(a),
        }
    }
    print!("{:28}{:>6}", "", "points");
    Habit::ALL.iter().for_each(|h| print!("{:>9}", format!("{h:?}").chars().take(8).collect::<String>()));
    println!();
    let one = |path: &String| {
        let name = Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let mut board = Board::open(path.as_ref()).unwrap();
        let drawn = Design::load(&Path::new(path).with_extension("kicad_sch")).map(|d| Drawn::of(&d)).unwrap_or_default();
        let people = review(&board, Roles::with_hints(&board, &drawn));
        strip(&mut board).unwrap();
        let mut gone: Vec<_> = board.zones.iter().map(|z| z.node).collect();
        if !keeps_edge {
            gone.extend(board.shapes.iter().filter(|s| s.layers.contains(Layer::EDGE)).map(|s| s.node));
        }
        gone.extend(board.texts.iter().map(|t| t.node));
        board.edit("Start over", |e| e.delete(&gone)).unwrap();
        let start = std::time::Instant::now();
        let ours: Vec<_> = (1..=seeds).into_par_iter().map(|seed| {
            let options = Options { move_connectors: true, count: 1, seed, ..Options::default() };
            let found = arrange(&board, Roles::with_hints(&board, &drawn), &options, &|_| true);
            let mut board = board.clone();
            let best = found.first().expect("a layout");
            board.edit("Place", |e| best.apply(e)).unwrap();
            if let Some(folder) = save.as_ref().filter(|_| seed == 1) {
                std::fs::write(format!("{folder}/{name}.kicad_pcb"), board.doc.write(Default::default())).unwrap();
            }
            let area = best.outline.map_or(0.0, |o| o.area());
            (review(&board, Roles::with_hints(&board, &drawn)), best.report.wires, best.report.pulls, area)
        }).collect();
        let n = ours.len() as f64;
        let mean = |of: fn(&(Review, f64, f64, f64)) -> f64| ours.iter().map(of).sum::<f64>() / n;
        let rest = format!(
            "wires {:6.0} pulls {:5.0} area {:6.0} in {:.0} s", mean(|o| o.1), mean(|o| o.2), mean(|o| o.3), start.elapsed().as_secs_f64()
        );
        let reviews: Vec<Review> = ours.into_iter().map(|o| o.0).collect();
        (line(&format!("{name} people"), &[people], ""), line("    ours", &reviews, &rest))
    };
    for path in &paths {
        let (people, ours) = one(path);
        println!("{people}\n{ours}");
    }
}
