//! Fills all zones of boards and says how long it took, with a number that changes if any point of the
//! copper does. For work on the speed of fills: the number has to stay.
//!
//! `cargo run --release -p ecad-fill --example pour -- BOARDS`

use ecad_board::Board;
use ecad_fill::pour;
use ecad_rules::Rules;
use ecad_shape::Places;
use ecad_shape::item::Outlines;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

fn main() {
    for path in std::env::args().skip(1) {
        let board = match Board::open(path.as_ref()) {
            Ok(board) => board,
            Err(e) => {
                println!("{path}: {e}");
                continue;
            }
        };
        let rules = Rules::load(&board, &Places::new(&board));
        let start = Instant::now();
        let poured = pour(&Outlines::new(&board, &rules), &Places::with_rules(&board, &rules), &rules);
        let took = start.elapsed().as_secs_f64();
        let mut sum = DefaultHasher::new();
        for f in &poured.fills {
            (f.zone, f.layer, &f.islands).hash(&mut sum);
            for p in &f.copper.polygons {
                p.outline.iter().chain(p.holes.iter().flatten()).for_each(|p| (p.x, p.y).hash(&mut sum));
            }
        }
        let pieces: usize = poured.fills.iter().map(|f| f.copper.polygons.len()).sum();
        println!("{:016x} {took:7.2} s {:5} fills {pieces:6} pieces  {path}", sum.finish(), poured.fills.len());
    }
}
