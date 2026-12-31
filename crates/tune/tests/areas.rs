//! Shapes beside areas of copper.

use ecad_board::{Board, NetId};
use ecad_rules::Rules;
use ecad_shape::Places;
use ecad_tune::tune_new;
use std::path::Path;

/// A track of 30 mm that has to be 3 mm longer. Below it is no room, above it a corridor of 2 mm
/// up to `wall`. At the closed end of the corridor is a pad that only the area on ground joins.
fn board(name: &str, wall: f64) -> Board {
    let track = |net: &str, a: (f64, f64), b: (f64, f64)| {
        format!(
            r#"(segment (start {} {}) (end {} {}) (width 0.2) (layer "F.Cu") (net "{net}") (uuid "t{net}{}{}{}"))"#,
            a.0, a.1, b.0, b.1, a.0, a.1, b.0
        )
    };
    let pad = |net: &str, x: f64, y: f64| {
        format!(
            r#"(footprint "P" (layer "F.Cu") (uuid "f{x}{y}") (at {x} {y})
            (pad "1" smd rect (at 0 0) (size 0.2 0.2) (layers "F.Cu") (net "{net}") (uuid "p{x}{y}")))"#
        )
    };
    let text = format!(
        r#"(kicad_pcb (version 20260710) (generator "x")
        (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "e"))
        (zone (net "GND") (layers "F.Cu") (uuid "z") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.25)
         (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
         (polygon (pts (xy 0.5 0.5) (xy 39.5 0.5) (xy 39.5 29.5) (xy 0.5 29.5))))
        {}{}{}{}{}{}{}{}{}{})"#,
        pad("LONG", 5.0, 15.0),
        pad("LONG", 35.0, 15.0),
        track("LONG", (5.0, 15.0), (35.0, 15.0)),
        track("W", (5.0, 15.5), (36.0, 15.5)),
        track("W", (36.0, 15.5), (36.0, wall)),
        track("W", (5.0, wall), (36.0, wall)),
        pad("W", 5.0, 15.5),
        pad("W", 5.0, wall),
        pad("GND", 35.0, 14.0),
        pad("GND", 2.0, 2.0),
    );
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.kicad_pcb"), text).unwrap();
    let rule = r#"(version 1)
    (rule "long" (condition "A.NetName == 'LONG'") (constraint length (min 33mm) (max 33.5mm)))"#;
    std::fs::write(dir.join("b.kicad_dru"), rule).unwrap();
    std::fs::write(dir.join("b.kicad_pro"), "{}").unwrap();
    Board::open(&dir.join("b.kicad_pcb")).unwrap()
}

/// Whether the length is right after tuning, and whether everything is still connected.
fn tuned(name: &str, wall: f64) -> (bool, bool) {
    let mut b = board(name, wall);
    let is_whole = |b: &Board| ecad_fill::gaps(b, &Rules::load(b, &Places::new(b))).is_empty();
    assert!(is_whole(&b));
    let net = NetId(b.nets.iter().position(|m| &**m == "LONG").unwrap() as u32);
    let (right, all) = tune_new(&mut b, [net].into()).unwrap();
    assert_eq!(all, 1);
    (right == 1, is_whole(&b))
}

#[test]
fn a_shape_that_cuts_an_area_goes_again() {
    assert_eq!(tuned("cut", 13.0), (false, true));
    // With more room above, the area goes around it.
    assert_eq!(tuned("around", 9.0), (true, true));
}
