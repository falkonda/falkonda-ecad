//! The lines of a board that have to pass one chip after the other, such as commands of memories, and how much of
//! each finished one is a branch: BOARD...
use ecad_board::Board;
use ecad_intent::Intent;
use ecad_roles::Roles;
use ecad_rules::Rules;
use ecad_shape::Places;

fn main() {
    for path in std::env::args().skip(1) {
        let board = Board::open(path.as_ref()).unwrap();
        let rules = Rules::load(&board, &Places::new(&board));
        let intent = Intent::of(&board, &Roles::of(&board), &rules);
        println!("{path}: {} lines", intent.chains.len());
        for c in &intent.chains {
            let pads = c.pads().map(|r| {
                let f = &board.footprints[r.part as usize];
                format!("{}.{}", f.reference(), f.pads[r.pad as usize].number)
            });
            let long: f64 = board.tracks.iter().filter(|t| t.net == c.net).map(|t| t.start.distance(t.end)).sum();
            println!("    {:28} {:6.1} mm  {}", board.nets[c.net.0 as usize], long / 1e6, pads.collect::<Vec<_>>().join(" "));
        }
    }
}
