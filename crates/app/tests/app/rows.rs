//! Rows of vias, drawn by hand.

use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Document;
use ecad_app::input::Key;
use ecad_board::Board;

/// A track between two pads on a board that is ground on both sides.
const BOARD: &str = r#"(kicad_pcb (version 20260710) (generator "test")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (fill no) (layer "Edge.Cuts") (uuid "edge"))
  (footprint "J" (layer "F.Cu") (uuid "f1") (at 10 20) (property "Reference" "J1" (at 0 -5) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "/RF") (uuid "p1"))
    (pad "2" thru_hole circle (at 0 10) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (net "GND") (uuid "p2"))
    (pad "3" smd rect (at 40 0) (size 1 1) (layers "F.Cu") (net "/RF") (uuid "p3")))
  (segment (start 10 20) (end 50 20) (width 0.3) (layer "F.Cu") (net "/RF") (uuid "t1"))
  (zone (net "GND") (layers "F.Cu" "B.Cu") (uuid "z1") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts (xy 0.5 0.5) (xy 59.5 0.5) (xy 59.5 39.5) (xy 0.5 39.5)))))"#;

fn person() -> Person {
    let mut p = Person::at(Document::new("board.kicad_pcb".into(), Board::parse(BOARD).unwrap()));
    p.app.run(Command::Rows);
    p
}

fn vias(p: &Person) -> Vec<[f64; 2]> {
    p.doc().board.vias.iter().map(|v| [v.position.x, v.position.y].map(|v| f64::from(v) / 1e6)).collect()
}

#[test]
fn a_track_gets_a_wall_on_both_sides() {
    let mut p = person();
    p.clicks(30.0, 20.0);
    p.waits_for_the_router();
    let shown = p.app.rows_shown().unwrap();
    assert!(shown.changes.added.len() > 20 && shown.idle == 0, "{}", shown.says());
    assert!(vias(&p).is_empty(), "they are only shown yet");
    p.presses(Key::Enter);
    let all = vias(&p);
    let (above, below): (Vec<[f64; 2]>, Vec<[f64; 2]>) = all.iter().partition(|v| v[1] < 20.0);
    assert!(above.len() > 10 && below.len() > 10, "{all:?}");
    assert!(all.iter().all(|v| (v[1] - 20.0).abs() > 0.5 && (v[1] - 20.0).abs() < 1.5), "{all:?}");
    // The tool stays. The same again finds nothing to do.
    p.clicks(30.0, 20.0);
    p.waits_for_the_router();
    assert!(p.app.rows_shown().unwrap().says().contains("there already"));
    p.presses(Key::Escape);
    p.command('z');
    assert!(vias(&p).is_empty());
}

#[test]
fn lines_areas_and_the_edge_get_vias_too() {
    let mut p = person();
    p.clicks(20.0, 5.0);
    p.clicks(40.0, 5.0);
    p.clicks(40.0, 5.0);
    p.waits_for_the_router();
    p.presses(Key::Enter);
    let line = vias(&p);
    assert!(line.len() > 5 && line.iter().all(|v| (v[1] - 5.0).abs() < 1e-6), "{line:?}");
    assert!(line.contains(&[20.0, 5.0]) && line.contains(&[40.0, 5.0]));

    p.drags([20.0, 25.0], [40.0, 35.0]);
    p.waits_for_the_router();
    p.presses(Key::Enter);
    let area = vias(&p).split_off(line.len());
    assert!(area.len() > 10 && area.iter().all(|v| v[0] > 20.0 && v[0] < 40.0 && v[1] > 25.0 && v[1] < 35.0));

    p.presses(Key::Enter);
    p.waits_for_the_router();
    let rowed = p.app.rows_shown().unwrap();
    assert!(rowed.blocked.is_empty(), "{:?}", rowed.blocked);
    p.presses(Key::Enter);
    let edge = vias(&p).split_off(line.len() + area.len());
    let to_edge = |v: &[f64; 2]| v[0].min(60.0 - v[0]).min(v[1]).min(40.0 - v[1]);
    assert!(edge.len() > 50 && edge.iter().all(|v| to_edge(v) > 0.3 && to_edge(v) < 1.5), "{edge:?}");
}
