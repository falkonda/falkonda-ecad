//! Decides which names finished boards would get, and compares that with what people printed:
//! `cargo run --release -p ecad-arrange --example print_names -- [auto|all|larger|none] [--write FOLDER] BOARD...`

use ecad_arrange::names::{Need, Which, is_named, print_names};
use ecad_board::{Board, Layer};
use std::collections::HashSet;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    let which = args.next_if(|a| a.parse::<Which>().is_ok()).map_or(Which::Auto, |a| a.parse().unwrap());
    let folder = args.next_if(|a| a == "--write").and_then(|_| args.next());
    println!("{:28} {:>4}  {:>9} {:>9} {:>9}   {:>9} {:>9} {:>9} {:>8} {:>7} {:>6}", "board", "side", "people", "other", "small", "people", "other", "small", "crowded", "no room", "s");
    for path in args {
        let Ok(mut board) = Board::open(path.as_ref()) else { continue };
        let all: HashSet<_> = board.footprints.iter().map(|f| f.node).collect();
        let count = |b: &Board, side: Layer, need: Need| {
            let own = b.footprints.iter().filter(|f| f.side == side && Need::of(f) == need);
            let (mut all, mut named) = (0, 0);
            own.for_each(|f| (all, named) = (all + 1, named + usize::from(is_named(f))));
            format!("{named:>4}/{all:<4}")
        };
        let before = board.clone();
        let start = Instant::now();
        let told = board.edit("Names", |e| print_names(e, &all, which, &|_| true)).unwrap();
        let time = start.elapsed().as_secs_f64();
        let name = std::path::Path::new(&path).file_stem().unwrap().to_string_lossy().into_owned();
        for (i, side) in [Layer::F_CU, Layer::B_CU].into_iter().enumerate() {
            if board.footprints.iter().filter(|f| f.side == side && Need::of(f) != Need::Nobody).count() < 5 {
                continue;
            }
            let words: Vec<String> = [&before, &board].iter().map(|b| [Need::People, Need::Part, Need::Small].map(|n| count(b, side, n)).join(" ")).collect();
            let lost = board.footprints.iter().filter(|f| f.side == side && told.no_room.contains(&f.node)).count();
            println!("{name:28.28} {:>4}  {} {:7.0}% {lost:7} {time:6.2}", ["top", "back"][i], words.join("   "), 100.0 * told.crowded[i]);
        }
        if let Some(folder) = &folder {
            std::fs::write(format!("{folder}/{name}.kicad_pcb"), board.doc.write(ecad_sexpr::Style::Normal)).unwrap();
        }
    }
}
