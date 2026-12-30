//! Parts that line up on a board take their tracks along.

use ecad_board::Board;
use ecad_even::{FINE, Move, Way, bumps, move_all, offsets, order, place_of};
use ecad_route::Settings;
use ecad_sexpr::NodeId;
use std::time::Duration;

fn board() -> Board {
    let pad = |name: &str, x: i32, y: i32, net: &str| {
        format!(
            r#"(footprint "P" (layer "F.Cu") (uuid "f{name}") (at {x} {y})
  (property "Reference" "{name}" (at 0 0) (layer "F.SilkS") (uuid "r{name}"))
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "{net}") (uuid "p{name}")))"#
        )
    };
    let track = |x1: i32, y1: i32, x2: i32, y2: i32, net: &str| {
        format!(
            r#"(segment (start {x1} {y1}) (end {x2} {y2}) (width 0.3) (layer "F.Cu") (net "{net}") (uuid "s{net}"))"#
        )
    };
    let all = [
        pad("R1", 20, 10, "A"),
        pad("R2", 23, 15, "B"),
        pad("R3", 21, 24, "C"),
        pad("J1", 5, 10, "A"),
        pad("J2", 5, 15, "B"),
        pad("J3", 5, 24, "C"),
        track(5, 10, 20, 10, "A"),
        track(5, 15, 23, 15, "B"),
        track(5, 24, 21, 24, "C"),
    ];
    let text = format!(
        r#"(kicad_pcb (version 20260710) (generator "x")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (5 "F.SilkS" user))
(gr_rect (start 0 0) (end 60 40) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "d"))
{})"#,
        all.join("\n")
    );
    Board::parse(&text).unwrap()
}

fn go(board: &Board, way: Way) -> (Board, usize, Vec<NodeId>) {
    let parts = &board.footprints[..3];
    let things: Vec<_> = parts.iter().map(place_of).collect();
    let by = offsets(&things, way, FINE).unwrap();
    let moves: Vec<Move> = order(&things, &by).into_iter().map(|i| Move { node: parts[i].node, by: by[i] }).collect();
    let nodes = moves.iter().map(|m| m.node).collect();
    let done = move_all(board, &moves, "Line up", Some(&Settings::default()), Duration::from_secs(20)).unwrap();
    (done.board, done.open.len(), nodes)
}

#[test]
fn tracks_go_along_and_one_undo_takes_all_back() {
    let old = board();
    for way in [Way::Middle, Way::Down] {
        let (mut new, open, nodes) = go(&old, way);
        assert_eq!(open, 0);
        assert!(ecad_route::torn(&old, &new).is_empty(), "{way:?}");
        assert_eq!(bumps(&old, &new, &nodes), []);
        let at: Vec<_> = new.footprints[..3].iter().map(|f| f.transform.translate).collect();
        match way {
            Way::Middle => assert!(at.iter().all(|p| p.x == at[0].x), "{at:?}"),
            _ => assert_eq!(at[1].y - at[0].y, at[2].y - at[1].y),
        }
        assert_eq!(new.undo().as_deref(), Some("Line up"));
        assert_eq!(new.doc.write(Default::default()).to_string(), old.doc.write(Default::default()).to_string());
    }
}

#[test]
fn lying_on_another_part_is_told() {
    let old = board();
    let node = old.footprints[0].node;
    let by = old.footprints[1].transform.translate - old.footprints[0].transform.translate;
    let new = move_all(&old, &[Move { node, by }], "Line up", None, Duration::ZERO).unwrap().board;
    assert_eq!(bumps(&old, &new, &[node]), [("R1".to_owned(), "R2".to_owned())]);
}
