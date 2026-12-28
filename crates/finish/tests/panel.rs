//! The factory files of a panel hold as much as those of its boards.

use ecad_board::Board;
use ecad_fab::{GerberOptions, Job, Stamp, gerbers};
use ecad_panel::{Cut, Wish, panel};
use std::path::Path;

/// How often things are flashed and drawn, and how many areas are filled, by the end of the file's name.
fn counted(board: &Board) -> Vec<(String, [usize; 3])> {
    let milled = ecad_panel::for_the_mill(board);
    let board = milled.as_ref().unwrap_or(board);
    let files = gerbers(&Job { board, name: "a", stamp: &Stamp::at(0) }, &GerberOptions::to_make());
    let count = |text: &str, end: &str| text.lines().filter(|l| l.ends_with(end)).count();
    files.iter().map(|f| (f.name.clone(), ["D03*", "D01*", "G36*"].map(|e| count(&f.text, e)))).collect()
}

#[test]
fn every_layer_has_all_copies() {
    let course = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/courses/blinker.kicad_pcb");
    let board = Board::open(&course).unwrap();
    let one = counted(&board);
    for cut in [Cut::Score, Cut::Tabs] {
        let p = panel(&board, &Wish { across: Some(3), down: Some(2), cut: Some(cut), rails: None }).unwrap();
        let all = counted(&p.board);
        for (name, [flashed, drawn, filled]) in &one {
            let Some((_, now)) = all.iter().find(|a| a.0 == *name) else { panic!("{name} is missing") };
            // Three marks on each side, and the holes that hold the sheet have openings in the mask.
            let holes = if name.contains("Mask") { 4 + p.plan.tabs.iter().map(|t| t.holes.len()).sum::<usize>() } else { 0 };
            let marks = if name.contains("Mask") || name.contains("_Cu") { 3 } else { 0 };
            if name.contains("Edge") {
                assert_eq!(now[0], 0);
                continue;
            }
            assert_eq!(*now, [flashed * 6 + marks + holes, drawn * 6, filled * 6], "{name} {cut:?}");
        }
    }
}
