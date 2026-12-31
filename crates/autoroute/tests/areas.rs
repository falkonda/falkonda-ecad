//! Areas in which other distances hold than elsewhere.

use ecad_autoroute::{Why, route, task::Task, world::Piece};
use ecad_board::Board;
use ecad_compute::{Choice, Compute, Watch};
use ecad_geom::Vec2;
use ecad_rules::{Item, Kind, Rules, Settings};
use ecad_shape::Places;
use ecad_shape::item::Outlines;
use ecad_board::Layer;

/// One layer, a wall with a passage of 1.5 mm in the middle, and an area around it.
fn board(nets: usize) -> Board {
    board_with(nets, r#"(layer "F.Cu")"#)
}

/// The same with the area on these layers.
fn board_with(nets: usize, area: &str) -> Board {
    let mut text = String::from(
        r#"(kicad_pcb (version 20260710) (generator "x")
        (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))"#,
    );
    for (y0, y1) in [(0.0, 9.25), (10.75, 20.0)] {
        text += &format!(
            r#"(zone (layers "F.Cu" "B.Cu") (uuid "w{y0}") (hatch edge 0.5) (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed))
            (polygon (pts (xy 9 {y0}) (xy 11 {y0}) (xy 11 {y1}) (xy 9 {y1}))))"#
        );
    }
    text += &format!(r#"(zone {area} (uuid "area") (name "TIGHT") (hatch edge 0.5) (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
        (polygon (pts (xy 8 8) (xy 12 8) (xy 12 12) (xy 8 12))))
        (zone (layer "B.Cu") (uuid "not") (hatch edge 0.5) (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints allowed))
        (polygon (pts (xy 0 0) (xy 20 0) (xy 20 20) (xy 0 20))))"#);
    for i in 0..nets {
        let y = 10.0 + 2.0 * (i as f64 - (nets as f64 - 1.0) / 2.0);
        for x in [3.0, 17.0] {
            text += &format!(
                r#"(footprint "P" (layer "F.Cu") (uuid "f{i}{x}") (at {x} {y}) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "N{i}") (uuid "p{i}{x}")))"#
            );
        }
    }
    Board::parse(text + ")").unwrap()
}

const WIDE: &str = "(rule wide (constraint clearance (min 0.5mm)))";
const TIGHT: &str = r#"(rule tight (condition "A.intersectsArea('TIGHT') || B.intersectsArea('TIGHT')") (constraint clearance (min 0.15mm)))"#;

fn rules(b: &Board, text: &str) -> Rules {
    Rules::new(b, Settings::of(b), Some(&format!("(version 1)\n{text}")), &Places::new(b))
}

/// How many connections stay open, and how many pairs of tracks are too close.
fn routed(rules_of_board: &str) -> (usize, usize) {
    let mut b = board(3);
    let r = rules(&b, rules_of_board);
    let found = route(&b, &r, &Compute::new(Choice::default()), &Watch::default());
    found.copper.add_to(&mut b).unwrap();
    let (r, places) = (rules(&b, rules_of_board), Places::new(&b));
    let (checker, outlines) = (r.on(&b, &places), Outlines::new(&b, &r));
    let mut close = 0;
    for (i, t) in b.tracks.iter().enumerate() {
        for o in b.tracks[..i].iter().filter(|o| o.net != t.net && o.layer == t.layer) {
            let (t, o) = (Item::Track(t), Item::Track(o));
            let gap = checker.eval(Kind::Clearance, t, Some(o), Some(Layer::F_CU)).map_or(0, |l| l.min());
            close += outlines.shape(t, Layer::F_CU).touches(&outlines.shape(o, Layer::F_CU), gap - 500) as usize;
        }
    }
    (found.open.len(), close)
}

#[test]
fn tracks_come_closer_to_each_other_where_an_area_allows_it() {
    assert!(routed(WIDE).0 > 0);
    assert_eq!(routed(&format!("{WIDE}{TIGHT}")), (0, 0));
}

#[test]
fn distances_depend_on_what_reaches_into_an_area() {
    let b = board(2);
    let task = Task::new(&b, &rules(&b, &format!("{WIDE}{TIGHT}")), &Places::new(&b));
    let at = |x: f64, y: f64| Vec2::new(x * 1e6, y * 1e6);
    let nets: Vec<u32> = task.pins.iter().map(|p| p.net).collect();
    let line = |net: u32, a: Vec2, b: Vec2| Piece { net, layers: 1, a, b, half: 100_000.0, drill: 0.0 };
    let (one, two) = (nets[0], *nets.iter().find(|n| **n != nets[0]).unwrap());
    let gap = |a: (Vec2, Vec2), b: (Vec2, Vec2)| task.gap_of(&line(one, a.0, a.1), &line(two, b.0, b.1)).track.round();
    let (inside, partly, outside) = ((at(9.0, 9.0), at(10.0, 9.0)), (at(5.0, 10.0), at(9.0, 10.0)), (at(1.0, 7.0), at(7.0, 7.0)));
    assert_eq!([gap(inside, inside), gap(partly, inside), gap(partly, outside), gap(outside, outside)], [150_000.0, 150_000.0, 150_000.0, 500_000.0]);
}

/// KiCad asks for the distance of an area wherever a track reaches into it, also from a pad that is outside.
#[test]
fn pads_beside_an_area_are_as_far_from_tracks_as_it_asks() {
    let far = r#"(rule far (condition "A.intersectsArea('TIGHT') || B.intersectsArea('TIGHT')") (constraint clearance (min 0.6mm)))"#;
    let pad = |x: f64| format!(r#"(footprint "P" (layer "F.Cu") (uuid "o{x}") (at {x} 10) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "O") (uuid "q{x}")))"#);
    let text = board(2).doc.write(Default::default());
    let text = text.trim_end().trim_end_matches(')').to_owned() + &pad(12.7) + &pad(14.5) + ")";
    let b = Board::parse(text).unwrap();
    let task = Task::new(&b, &rules(&b, far), &Places::new(&b));
    let class = task.nets[task.pins.iter().find(|p| b.nets[p.net as usize] == "N0").unwrap().net as usize].class;
    let gap = |x: f64| {
        let thing = task.things.iter().find(|t| t.solid.distance(Vec2::new(x * 1e6, 10e6), 1.0) == 0.0 && t.layers & 1 == 1).unwrap();
        task.gaps[thing.gaps as usize][class].track.round()
    };
    // The first one begins 0.2 mm beside the area, the second one 2 mm.
    assert_eq!([gap(12.7), gap(14.5)], [600_000.0, 200_000.0]);
}

/// Makers of boards etch the thinner copper inside of a board finer than that outside.
#[test]
fn distances_depend_on_the_layer() {
    let b = board_with(2, r#"(layers "F.Cu" "B.Cu")"#);
    let gaps = |of_board: &str, x: f64| {
        let task = Task::new(&b, &rules(&b, of_board), &Places::new(&b));
        let nets: Vec<u32> = task.pins.iter().map(|p| p.net).collect();
        let line = |net: u32, layers: u32| Piece { net, layers, a: Vec2::new(x, 9e6), b: Vec2::new(x + 1e6, 9e6), half: 100_000.0, drill: 0.0 };
        let (one, two) = (nets[0], *nets.iter().find(|n| **n != nets[0]).unwrap());
        [1, 2, 3].map(|on| task.gap_of(&line(one, on), &line(two, 3)).track.round() / 1e6)
    };
    let back = r#"(rule back (layer "B.Cu") (constraint clearance (min 0.3mm)))"#;
    assert_eq!(gaps(&format!("{WIDE}{back}"), 1e6), [0.5, 0.3, 0.5]);
    let tight = TIGHT.replace("(rule tight", r#"(rule tight (layer "B.Cu")"#);
    let all = format!("{WIDE}{back}{tight}");
    assert_eq!([gaps(&all, 1e6), gaps(&all, 9e6)], [[0.5, 0.3, 0.5], [0.5, 0.15, 0.5]]);
}

#[test]
fn tracks_get_as_thin_as_a_rule_says_if_others_are_so_thin() {
    let b = board(2);
    let usual = r#"(rule usual (condition "A.NetName == 'N0'") (constraint track_width (min 0.05mm) (opt 0.08mm)))"#;
    let fine = r#"(rule fine (condition "A.NetName == 'N1'") (constraint track_width (min 0.06mm) (opt 0.06mm)))"#;
    let thinnest = |of_board: &str| {
        let task = Task::new(&b, &rules(&b, of_board), &Places::new(&b));
        let net = b.nets.iter().position(|n| n == "N0").unwrap();
        task.classes[task.nets[net].class].thinnest[0]
    };
    assert_eq!([thinnest(usual), thinnest(&format!("{usual}{fine}"))], [80_000.0, 60_000.0]);
}

/// An area that keeps the surroundings of an antenna free often has the antenna's own pad inside.
#[test]
fn a_pad_inside_an_area_without_tracks_is_forbidden_and_not_without_room() {
    let pad = r#"(footprint "A" (layer "F.Cu") (uuid "a") (at 10 5) (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu") (net "N0") (uuid "ap")))"#;
    let text = board(1).doc.write(Default::default());
    let b = Board::parse(text.trim_end().trim_end_matches(')').to_owned() + pad + ")").unwrap();
    let found = route(&b, &rules(&b, ""), &Compute::new(Choice::default()), &Watch::default());
    assert_eq!(found.open.iter().map(|o| o.why).collect::<Vec<_>>(), [Why::Forbidden]);
}
