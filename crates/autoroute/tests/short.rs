//! Vias that do not go through the whole board.

use ecad_autoroute::{NewVia, Outcome, route_task, short::laser, strip, task::Task, wishes::Wishes};
use ecad_board::{Board, Layer, ViaKind};
use ecad_compute::Watch;
use ecad_rules::Rules;
use ecad_shape::Places;
use std::sync::Arc;

/// A board with four layers and what lies between them.
fn board(outer: &str, high: f64, more: &str) -> Board {
    let layer = |name: &str| format!(r#"(layer "{name}" (type "copper") (thickness 0.035))"#);
    let between = |i: u32, kind: &str, high: f64| format!(r#"(layer "dielectric {i}" (type "{kind}") (thickness {high}) (material "FR4") (epsilon_r 4.4) (loss_tangent 0.02))"#);
    let stack = [
        layer("F.Cu"), between(1, outer, high), layer("In1.Cu"), between(2, "core", 1.2), layer("In2.Cu"), between(3, outer, high), layer("B.Cu"),
    ];
    Board::parse(format!(
        r#"(kicad_pcb (version 20260710) (generator "x")
        (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (25 "Edge.Cuts" user))
        (setup (stackup {}))
        (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts")){more})"#,
        stack.concat()
    ))
    .unwrap()
}

fn pad(name: &str, net: &str, at: (f64, f64), size: (f64, f64), layer: &str) -> String {
    let (x, y) = at;
    let (w, h) = size;
    format!(
        r#"(footprint "P" (layer "{layer}") (uuid "f{name}") (at {x} {y})
        (pad "1" smd rect (at 0 0) (size {w} {h}) (layers "{layer}") (net "{net}") (uuid "p{name}")))"#
    )
}

/// A pad within a ring of another net on the front, and a sheet of a third net on the back: only a via that ends on
/// the way gets out.
fn shut_in() -> String {
    let ring = [((10.0, 8.5), (4.0, 1.0)), ((10.0, 11.5), (4.0, 1.0)), ((8.5, 10.0), (1.0, 3.0)), ((11.5, 10.0), (1.0, 3.0))];
    let ring: String = ring.iter().enumerate().map(|(i, &(at, size))| pad(&format!("r{i}"), "RING", at, size, "F.Cu")).collect();
    ring + &pad("a", "A", (10.0, 10.0), (0.6, 0.6), "F.Cu") + &pad("b", "A", (3.0, 3.0), (1.0, 1.0), "F.Cu") + &pad("c", "SHEET", (10.0, 10.0), (8.0, 8.0), "B.Cu")
}

fn routed(b: &Board, with: bool) -> Outcome {
    let mut b = b.clone();
    strip(&mut b).unwrap();
    let places = Places::new(&b);
    let rules = Rules::load(&b, &places);
    let mut plan = Wishes::default().plans(&b, &rules).0.pop().unwrap();
    if with {
        plan.shorts = laser(&b, &rules);
    }
    route_task(Task::planned(&b, &rules, &places, Arc::new(plan)), &b, &rules, &Watch::default(), std::env::var("LOG").is_ok())
}

fn short(found: &Outcome) -> Vec<&NewVia> {
    found.copper.vias.iter().filter(|v| v.short.is_some()).collect()
}

#[test]
fn a_pad_that_is_shut_in_gets_out_by_a_laser_via() {
    let b = board("prepreg", 0.1, &shut_in());
    assert_eq!(routed(&b, false).open.len(), 1);
    let found = routed(&b, true);
    assert_eq!(found.open, []);
    let short = short(&found);
    assert_eq!(short.len(), 1);
    assert_eq!(short[0].short, Some((Layer::F_CU, Layer::inner(1).unwrap(), ViaKind::Micro)));
    // What the file says about them comes back.
    let mut done = b.clone();
    found.copper.add_to(&mut done).unwrap();
    let again = Board::parse(done.doc.write(Default::default())).unwrap();
    let kinds = again.vias.iter().filter(|v| v.kind == ViaKind::Micro).count();
    assert_eq!(kinds, 1);
}

#[test]
fn where_plain_vias_are_enough_there_are_no_others() {
    let more = pad("a", "A", (5.0, 5.0), (1.0, 1.0), "F.Cu") + &pad("b", "A", (15.0, 15.0), (1.0, 1.0), "B.Cu");
    let b = board("prepreg", 0.1, &more);
    let found = routed(&b, true);
    assert_eq!((found.open.len(), short(&found).len()), (0, 0));
}

#[test]
fn a_laser_only_goes_through_thin_soft_insulation() {
    let count = |b: Board| laser(&b, &Rules::load(&b, &Places::new(&b))).len();
    assert_eq!(count(board("prepreg", 0.1, "")), 2);
    assert_eq!(count(board("prepreg", 0.2, "")), 0);
    assert_eq!(count(board("core", 0.1, "")), 0);
}
