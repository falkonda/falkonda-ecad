//! Lengths of nets that were just routed.

use ecad_board::{Board, NetId};
use ecad_tune::tune_new;
use std::path::Path;

const RULES: &str = r#"(version 1)
(rule "even" (condition "A.inDiffPair('*')") (constraint skew (max 0.1mm)))"#;

/// Two pairs 4 mm apart with room around them. The positive line of each one goes around a corner more.
fn board(name: &str) -> Board {
    let pair = |net: &str, y: f64| {
        let pad = |line: &str, x: f64, y: f64| {
            format!(
                r#"(footprint "P" (layer "F.Cu") (uuid "{net}{line}{x}") (at {x} {y})
                (pad "1" smd rect (at 0 0) (size 0.2 0.2) (layers "F.Cu") (net "{net}_{line}") (uuid "p{net}{line}{x}")))"#
            )
        };
        let track = |line: &str, a: (f64, f64), b: (f64, f64)| {
            format!(r#"(segment (start {} {}) (end {} {}) (width 0.2) (layer "F.Cu") (net "{net}_{line}") (uuid "t{net}{line}{}{}"))"#, a.0, a.1, b.0, b.1, a.0, a.1)
        };
        [
            pad("P", 5.0, y),
            pad("N", 5.0, y + 0.4),
            pad("P", 35.0, y - 1.0),
            pad("N", 35.0, y + 0.4),
            track("P", (5.0, y), (35.0, y)),
            track("P", (35.0, y), (35.0, y - 1.0)),
            track("N", (5.0, y + 0.4), (35.0, y + 0.4)),
        ]
        .concat()
    };
    let text = format!(
        r#"(kicad_pcb (version 20260710) (generator "x")
        (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "e"))
        {}{})"#,
        pair("OLD", 10.0),
        pair("NEW", 20.0)
    );
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.kicad_pcb"), text).unwrap();
    std::fs::write(dir.join("b.kicad_dru"), RULES).unwrap();
    std::fs::write(dir.join("b.kicad_pro"), "{}").unwrap();
    Board::open(&dir.join("b.kicad_pcb")).unwrap()
}

fn long(b: &Board, net: &str) -> f64 {
    b.tracks.iter().filter(|t| &*b.nets[t.net.0 as usize] == net).map(|t| t.start.distance(t.end)).sum::<f64>() / 1e6
}

#[test]
fn only_new_ones_get_shapes_and_one_step_takes_all_back() {
    let mut b = board("only_new");
    let new = |n: &str| NetId(b.nets.iter().position(|m| &**m == n).unwrap() as u32);
    let new = [new("NEW_P"), new("NEW_N")];
    let first = b.tracks.iter().find(|t| t.net == new[0]).unwrap().node;
    // What laid them is the step before.
    let before = b.tracks.len();
    b.edit("Route", |e| e.set_width(first, 150_000)).unwrap();
    let (right, all) = tune_new(&mut b, new.into_iter().collect()).unwrap();
    assert_eq!((right, all), (2, 2));
    assert!((long(&b, "NEW_P") - long(&b, "NEW_N")).abs() < 0.11);
    assert_eq!(long(&b, "OLD_N"), 30.0);
    b.undo().unwrap();
    assert_eq!((b.tracks.len(), long(&b, "NEW_N")), (before, 30.0));
    assert!(b.undo().is_none());
}
