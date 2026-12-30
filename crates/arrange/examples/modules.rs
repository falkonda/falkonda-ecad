//! Which rows of pins hold one module, on many boards: `modules BOARD...`. For looking for false alarms.

use ecad_arrange::plugged::{misfits, plugged};
use ecad_board::Board;
use ecad_roles::Roles;

fn main() {
    let mut count = [0; 4];
    for path in std::env::args().skip(1) {
        let Ok(board) = Board::open(path.as_ref()) else { continue };
        count[0] += 1;
        let found = plugged(&board, &Roles::of(&board));
        let name = path.rsplit('/').next().unwrap_or(&path);
        count[1] += usize::from(!found.is_empty());
        for p in &found {
            count[2] += 1;
            let rows: Vec<&str> = p.rows.iter().map(|&i| board.footprints[i].reference()).collect();
            let values: Vec<&str> = p.rows.iter().map(|&i| board.footprints[i].value()).collect();
            let how = if p.is_sure { "by name" } else { "by sight" };
            println!("{name}: {rows:?} {values:?} {how}, {:?}, {:?} mm{}", p.known, p.apart, if p.is_there { "" } else { ", not there" });
        }
        for (why, b) in misfits(&board) {
            count[3] += 1;
            println!("{name}: {why:?}: {}", b.text);
        }
    }
    let [all, with, found, wrong] = count;
    println!("{all} boards, {found} modules on {with} of them, {wrong} findings");
}
