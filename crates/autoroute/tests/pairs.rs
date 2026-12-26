//! Differential pairs whose lines cannot leave their pads side by side.

use ecad_autoroute::{Outcome, route, solid::point_to_side};
use ecad_board::Board;
use ecad_compute::{Choice, Compute, Watch};
use ecad_connect::{anchors, missing};
use ecad_geom::Vec2;
use ecad_rules::Rules;
use ecad_shape::Places;
use std::num::NonZeroUsize;

const START: &str = r#"(kicad_pcb (version 20260710) (generator "x")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (25 "Edge.Cuts" user))
(gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))"#;

/// A pad on the front: place, size and net.
type Pad = ((f64, f64), (f64, f64), &'static str);

fn board(pads: &[Pad]) -> Board {
    let pads = pads.iter().enumerate().map(|(i, ((x, y), (w, h), net))| {
        format!(
            r#"(footprint "P" (layer "F.Cu") (uuid "f{i}") (at {x} {y})
            (pad "1" smd rect (at 0 0) (size {w} {h}) (layers "F.Cu") (net "{net}") (uuid "p{i}")))"#
        )
    });
    Board::parse(format!("{START}{})", pads.collect::<String>())).unwrap()
}

/// Two rows of pins with the pair between others, so that its lines have to leave through vias or
/// one after the other, and a plug for them far away.
fn chip(pair: [(f64, f64); 2]) -> Vec<Pad> {
    let mut pads: Vec<Pad> = Vec::new();
    for i in 0..9 {
        let y = 7.0 + 0.65 * i as f64;
        for x in [5.0, 6.6] {
            let net = match pair.iter().position(|p| (p.0 - x).abs() < 0.01 && (p.1 - y).abs() < 0.01) {
                Some(0) => "USB_P",
                Some(_) => "USB_N",
                None => "GND",
            };
            if net != "GND" || i != 4 {
                pads.push(((x, y), (1.0, 0.35), net));
            }
        }
    }
    pads.push(((25.0, 9.3), (1.0, 1.0), "USB_P"));
    pads.push(((25.0, 10.7), (1.0, 1.0), "USB_N"));
    // Only the back is free for the way over there.
    (0..11).for_each(|i| pads.push(((15.0, 1.5 + 1.7 * i as f64), (1.0, 1.6), "WALL")));
    pads
}

fn routed(b: &mut Board) -> Outcome {
    let rules = Rules::load(b, &Places::new(b));
    let found = route(b, &rules, &Compute::new(Choice { cores: NonZeroUsize::new(2) }), &Watch::default());
    found.copper.add_to(b).unwrap();
    found
}

fn open(b: &Board) -> usize {
    anchors(b, 5_000, None).values().map(|a| missing(&a.iter().map(|a| a.place()).collect::<Vec<_>>()).len()).sum()
}

/// What the design checks find.
fn faults(b: &Board) -> Vec<String> {
    use ecad_drc::Kind;
    let kinds = [Kind::Clearance, Kind::HoleClearance, Kind::CopperEdgeClearance, Kind::ShortingItems, Kind::TracksCrossing];
    let checked = ecad_drc::check(b.clone(), true);
    checked.findings.iter().filter(|f| kinds.contains(&f.kind)).map(|f| format!("{} {:?}", f.message, f.items)).collect()
}

/// How much of the positive line lies next to the other one, and how long both are.
fn beside(found: &Outcome, b: &Board) -> (f64, [f64; 2]) {
    let lines = ["USB_P", "USB_N"].map(|n| found.copper.tracks.iter().filter(|t| b.nets[t.net.0 as usize] == n).collect::<Vec<_>>());
    let long = lines.each_ref().map(|l| l.iter().map(|t| t.a.distance(t.b)).sum::<f64>() / 1e6);
    let mut beside = 0.0;
    for t in &lines[0] {
        for i in 0..50 {
            let p = t.a.vec() + (t.b - t.a).vec().scaled((i as f64 + 0.5) / 50.0);
            let is_near = lines[1].iter().any(|o| o.layer == t.layer && point_to_side(p, o.a.vec(), o.b.vec()) < 0.9e6);
            beside += if is_near { t.a.distance(t.b) / 50e6 } else { 0.0 };
        }
    }
    (beside / long[0], long)
}

/// Tracks of a net that go back to where they come from.
fn turns_back(found: &Outcome) -> usize {
    let mut count = 0;
    for (i, a) in found.copper.tracks.iter().enumerate() {
        for b in found.copper.tracks[..i].iter().filter(|b| b.net == a.net && b.layer == a.layer) {
            for (p, from) in [(a.a, a.b), (a.b, a.a)] {
                for (q, to) in [(b.a, b.b), (b.b, b.a)] {
                    let (u, v): (Vec2, Vec2) = ((from - p).vec(), (to - q).vec());
                    count += (p == q && u.dot(v) > 0.01 * u.length() * v.length()) as usize;
                }
            }
        }
    }
    count
}

/// Routes a board and looks at what holds for all of them.
fn check(pads: &[Pad]) -> (f64, [f64; 2]) {
    let mut b = board(pads);
    let found = routed(&mut b);
    assert_eq!((found.open.len(), open(&b)), (0, 0));
    assert_eq!((faults(&b), turns_back(&found)), (Vec::new(), 0));
    beside(&found, &b)
}

#[test]
fn lines_come_together_where_pins_of_others_are_in_the_way() {
    // Another pin is between both, so they have to meet somewhere else, and then go to the back.
    let (beside, long) = check(&chip([(5.0, 8.95), (5.0, 10.25)]));
    assert!(beside > 0.85 && (long[0] - long[1]).abs() < 1.0, "{beside} {long:?}");
    // On different sides of the chip.
    let (beside, long) = check(&chip([(5.0, 8.95), (6.6, 8.95)]));
    assert!(beside > 0.65 && (long[0] - long[1]).abs() < 2.0, "{beside} {long:?}");
}

#[test]
fn a_third_pad_of_a_line_is_joined_too() {
    let mut pads = chip([(5.0, 8.95), (5.0, 10.25)]);
    pads.push(((10.0, 15.0), (0.8, 0.8), "USB_P"));
    let (beside, long) = check(&pads);
    // The way to it lies alone.
    assert!(beside > 0.65 && long[1] < 25.0, "{beside} {long:?}");
}

#[test]
fn plugs_that_fit_both_ways_have_each_line_twice() {
    // P N P N, as in a USB-C plug. The pair starts at the two in the middle.
    let mut pads = chip([(5.0, 8.95), (5.0, 10.25)]);
    pads.retain(|p| p.0.0 < 24.0);
    for (i, net) in ["USB_P", "USB_N", "USB_P", "USB_N"].into_iter().enumerate() {
        pads.push(((25.0, 9.25 + 0.5 * i as f64), (1.2, 0.3), net));
    }
    let (beside, long) = check(&pads);
    assert!(beside > 0.75 && long.iter().all(|l| *l < 27.0), "{beside} {long:?}");
}
