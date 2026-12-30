//! Which parts of finished boards have their names printed, by what kind of part it is, and how full the side is:
//! `cargo run --release -p ecad-arrange --example named -- BOARD...`

use ecad_arrange::labels::{body, letters};
use ecad_board::{Board, Layer};
use ecad_roles::{Kind, Roles};
use ecad_shape::closed::board_area;

fn main() {
    println!("{:28} {:>4} {:>4}  {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}", "board", "side", "full", "people", "chips", "semis", "R C L", "larger", "points");
    for path in std::env::args().skip(1) {
        let Ok(board) = Board::open(path.as_ref()) else { continue };
        let roles = Roles::of(&board);
        let area = board_area(&board, 10_000).area.area().abs() / 1e12;
        for side in 0..2 {
            let (mut n, mut covered) = ([[0; 2]; 6], 0.0);
            for (f, r) in board.footprints.iter().zip(&roles.parts) {
                if usize::from(f.side == Layer::B_CU) != side || f.pads.is_empty() || letters(f.reference()).is_none() {
                    continue;
                }
                let own = body(f)[side];
                let size = if own.is_empty() { 0.0 } else { own.size().0 as f64 * own.size().1 as f64 / 1e12 };
                covered += size;
                let class = match r.kind {
                    Kind::Connector | Kind::Switch | Kind::Battery | Kind::Jumper => 0,
                    Kind::Chip | Kind::Regulator => 1,
                    Kind::Diode | Kind::Led | Kind::Transistor | Kind::Crystal | Kind::Protection | Kind::Relay | Kind::Transformer | Kind::Fuse => 2,
                    Kind::Resistor | Kind::Capacitor | Kind::Inductor | Kind::Ferrite if size < 6.0 => 3,
                    Kind::Resistor | Kind::Capacitor | Kind::Inductor | Kind::Ferrite => 4,
                    Kind::TestPoint => 5,
                    _ => continue,
                };
                let is_named = f.texts.iter().any(|t| t.visible && t.text == f.reference() && [Layer::F_SILK, Layer::B_SILK].contains(&t.layer));
                n[class][0] += usize::from(is_named);
                n[class][1] += 1;
            }
            if n.iter().map(|c| c[1]).sum::<usize>() < 5 {
                continue;
            }
            let name = std::path::Path::new(&path).file_stem().unwrap().to_string_lossy().into_owned();
            let all: Vec<String> = n.iter().map(|c| format!("{:>4}/{:<4}", c[0], c[1])).collect();
            println!("{name:28.28} {:>4} {:3.0}%  {}", ["top", "back"][side], 100.0 * covered / area, all.join(" "));
        }
    }
}
