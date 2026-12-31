//! Vias between ground areas, tracks as wide as before, and crystals that others stay away from.

use ecad_autoroute::balls::Down;
use ecad_autoroute::quiet::{Reason, length_inside};
use ecad_autoroute::solid::side_to_side;
use ecad_autoroute::task::{Task, ViaSize};
use ecad_autoroute::wishes::Wishes;
use ecad_autoroute::{NewVia, Outcome, ground_vias, route_as_wished, strip, with_first_ways};
use ecad_board::Board;
use ecad_compute::{Compute, Watch};
use ecad_fill::gaps;
use ecad_geom::{Pt, Vec2};
use ecad_rules::Rules;
use ecad_shape::Places;

/// A board of 40 by 30 mm with two layers. `sides` are those with an area on ground.
fn board(sides: &str, parts: &str) -> Board {
    let area = format!(
        r#"(zone (net "GND") (layers {sides}) (uuid "z") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.2)
        (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3)) (polygon (pts (xy 0.5 0.5) (xy 39.5 0.5) (xy 39.5 29.5) (xy 0.5 29.5))))"#
    );
    let start = r#"(kicad_pcb (version 20260710) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))"#;
    Board::parse(format!("{start}{parts}{})", if sides.is_empty() { String::new() } else { area })).unwrap()
}

/// A part with pads of 0.8 mm on the front: where they are, seen from the first one, and their nets.
fn part(name: &str, kind: &str, x: f64, y: f64, pads: &[(f64, f64, &str)]) -> String {
    let pad = |(i, (px, py, net)): (usize, &(f64, f64, &str))| {
        format!(r#"(pad "{}" smd rect (at {px} {py}) (size 0.8 0.8) (layers "F.Cu") (net "{net}") (uuid "{name}{i}"))"#, i + 1)
    };
    let pads: String = pads.iter().enumerate().map(pad).collect();
    format!(r#"(footprint "{kind}" (layer "F.Cu") (uuid "{name}") (at {x} {y}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS")) {pads})"#)
}

fn routed(b: &Board, wishes: &Wishes) -> Outcome {
    let rules = Rules::load(b, &Places::new(b));
    let out = route_as_wished(b, &rules, wishes, &Compute::new(Default::default()), &Watch::default());
    let mut done = b.clone();
    out.copper.add_to(&mut done).unwrap();
    assert_eq!((out.open.len(), gaps(&done, &rules).len()), (0, 0));
    out
}

fn on_ground<'a>(b: &'a Board, vias: &'a [NewVia]) -> impl Iterator<Item = &'a NewVia> {
    vias.iter().filter(|v| b.nets[v.net.0 as usize] == "GND")
}

fn signal() -> String {
    part("R1", "R", 5.0, 5.0, &[(0.0, 0.0, "A"), (2.0, 0.0, "GND")]) + &part("R2", "R", 30.0, 20.0, &[(0.0, 0.0, "A"), (2.0, 0.0, "GND")])
}

#[test]
fn ground_areas_are_joined_all_over() {
    let b = board(r#""F.Cu" "B.Cu""#, &signal());
    let found = routed(&b, &Wishes::default());
    assert!(found.ground_vias >= 8, "{}", found.ground_vias);
    let vias: Vec<Pt> = on_ground(&b, &found.copper.vias).map(|v| v.at).collect();
    for (x, y) in (0..=8).flat_map(|x| (0..=6).map(move |y| (x, y))) {
        let at = Pt { x: 1_000_000 + x * 4_700_000, y: 1_000_000 + y * 4_600_000 };
        let far = vias.iter().map(|v| v.distance(at)).fold(f64::INFINITY, f64::min);
        assert!(far < 10_500_000.0, "{at:?} is {far} from a via");
    }
    // Asked again, nothing is missing.
    let mut done = b.clone();
    found.copper.add_to(&mut done).unwrap();
    let rules = Rules::load(&done, &Places::new(&done));
    assert_eq!(ground_vias(&done, &rules, &Compute::new(Default::default()), &Watch::default()).vias, []);
}

#[test]
fn each_pad_has_its_own_way_down() {
    let parts: String = (0..6).map(|i| part(&format!("C{i}"), "Capacitor_SMD:C_0603", 6.0 + 5.0 * i as f64, 8.0 + 2.0 * i as f64, &[(0.0, 0.0, "A"), (1.6, 0.0, "GND")])).collect();
    let b = board(r#""F.Cu" "B.Cu""#, &parts);
    let found = routed(&b, &Wishes::default());
    let pads = b.footprints.iter().flat_map(|f| &f.pads).filter(|p| b.nets[p.net.0 as usize] == "GND");
    for p in pads {
        let own = on_ground(&b, &found.copper.vias).filter(|v| v.at.distance(p.position) < 1_500_000.0);
        assert!(own.count() > 0, "{:?}: {:?}", p.position, found.copper.vias);
        // The area on the front joins the two.
        assert!(found.copper.tracks.iter().all(|t| t.net != p.net));
    }
}

#[test]
fn nobody_has_to_have_them() {
    let b = board(r#""F.Cu" "B.Cu""#, &signal());
    assert_eq!(routed(&b, &Wishes { no_ground_vias: true, ..Wishes::default() }).ground_vias, 0);
    // One area has nothing to be joined to.
    let b = board(r#""B.Cu""#, &signal());
    let found = routed(&b, &Wishes::default());
    assert_eq!(found.ground_vias, 0, "{:?}", found.copper);
}

#[test]
fn what_was_there_before_comes_back() {
    let mut b = board(r#""F.Cu" "B.Cu""#, &signal());
    let old = r#"(segment (start 5 5) (end 5 20) (width 1.1) (layer "F.Cu") (net "A"))"#;
    let vias = [(12.3, 21.7), (33.1, 4.9)];
    b.edit("", |e| {
        e.add(old)?;
        for (x, y) in vias {
            e.add(&format!(r#"(via (at {x} {y}) (size 0.7) (drill 0.35) (layers "F.Cu" "B.Cu") (net "GND"))"#))?;
        }
        Ok(())
    })
    .unwrap();
    let before = strip(&mut b).unwrap();
    assert_eq!((before.widths.as_slice(), before.vias.len()), (&[("A".to_owned(), 1.1)][..], 2));
    let found = routed(&b, &Wishes { before, no_ground_vias: true, ..Wishes::default() });
    let wide: f64 = found.copper.tracks.iter().filter(|t| t.width == 1_100_000).map(|t| t.a.distance(t.b)).sum();
    assert!(wide > 0.9e6 * found.copper.length(), "{:?}", found.copper.tracks);
    let kept: Vec<(i32, i32, i32)> = on_ground(&b, &found.copper.vias).filter(|v| v.width == 700_000).map(|v| (v.at.x, v.at.y, v.drill)).collect();
    assert_eq!(kept, [(12_300_000, 21_700_000, 350_000), (33_100_000, 4_900_000, 350_000)]);
}

#[test]
fn widths_can_be_asked_for() {
    let b = board("", &signal());
    for width in [0.21, 0.5, 2.0] {
        let found = routed(&b, &Wishes { widths: vec![("A".into(), width)], ..Wishes::default() });
        let of_net = found.copper.tracks.iter().filter(|t| b.nets[t.net.0 as usize] == "A");
        let (mut all, mut good) = (0.0, 0.0);
        for t in of_net {
            all += t.a.distance(t.b);
            good += if t.width == (width * 1e6) as i32 { t.a.distance(t.b) } else { 0.0 };
        }
        assert!(good > 0.85 * all, "{width}: {good} of {all}, {:?}", found.copper.tracks);
    }
}

#[test]
fn heat_gets_out_of_chips() {
    let chip = r#"(footprint "QFN" (layer "F.Cu") (uuid "u") (at 20 15 30) (property "Reference" "U1" (at 0 0) (layer "F.SilkS"))
        (pad "1" smd rect (at -4 0 30) (size 0.8 0.3) (layers "F.Cu") (net "A") (uuid "u1"))
        (pad "2" smd rect (at 0 0 30) (size 4 3) (layers "F.Cu") (net "GND") (uuid "u2")))"#;
    let b = board(r#""B.Cu""#, &format!("{chip}{}", part("R1", "R", 5.0, 5.0, &[(0.0, 0.0, "A"), (2.0, 0.0, "GND")])));
    let found = routed(&b, &Wishes::default());
    let inside = on_ground(&b, &found.copper.vias).filter(|v| v.at.distance(Pt { x: 20_000_000, y: 15_000_000 }) < 2_500_000.0);
    assert!(inside.count() >= 6, "{:?}", found.copper.vias);
}

#[test]
fn others_stay_away_from_crystals() {
    let chip = [(0.0, 0.0, "XI"), (0.0, 2.0, "XO"), (4.0, 0.0, "GND"), (4.0, 2.0, "B"), (8.0, 0.0, "C"), (8.0, 2.0, "D"), (8.0, 4.0, "E"), (4.0, 4.0, "F")];
    let parts = [
        part("Y1", "Crystal:Crystal_SMD_3215-2Pin_3.2x1.5mm", 12.0, 14.0, &[(0.0, 0.0, "XI"), (0.0, 2.5, "XO")]),
        part("C1", "Capacitor_SMD:C_0402", 9.0, 14.0, &[(0.0, 0.0, "XI"), (-1.0, 0.0, "GND")]),
        part("C2", "Capacitor_SMD:C_0402", 9.0, 16.5, &[(0.0, 0.0, "XO"), (-1.0, 0.0, "GND")]),
        part("U1", "QFP", 18.0, 14.0, &chip),
        // Its straight way goes through between crystal and capacitors.
        part("R1", "R", 10.5, 4.0, &[(0.0, 0.0, "S"), (2.0, 0.0, "B")]),
        part("R2", "R", 10.5, 26.0, &[(0.0, 0.0, "S"), (2.0, 0.0, "C")]),
    ];
    let mut b = board("", &parts.concat());
    let found = routed(&b, &Wishes::default());
    found.copper.add_to(&mut b).unwrap();
    let places = Places::new(&b);
    let task = Task::new(&b, &Rules::load(&b, &places), &places);
    assert_eq!(task.quiet.len(), 1);
    let near: f64 = b.tracks.iter().map(|t| length_inside(&task, Reason::Crystal, t.net.0, task.layers.iter().position(|&l| l == t.layer).unwrap(), t.start.vec(), t.end.vec())).sum();
    assert_eq!(near, 0.0);
    // The straight way is one of those that are watched.
    let s = b.nets.iter().position(|n| n == "S").unwrap() as u32;
    let at = |x: f64, y: f64| Pt { x: (x * 1e6) as i32, y: (y * 1e6) as i32 }.vec();
    assert!(length_inside(&task, Reason::Crystal, s, 0, at(10.5, 4.0), at(10.5, 26.0)) > 2e6);
}

#[test]
fn wide_tracks_keep_away_from_copper_between_pads() {
    // A bridge of solder that belongs to no net lies on both pads.
    let bridge = r#"(footprint "F" (layer "F.Cu") (uuid "F1") (at 20 15) (property "Reference" "F1" (at 0 0) (layer "F.SilkS"))
        (fp_line (start -1.4 0) (end 1.4 0) (stroke (width 0.25) (type solid)) (layer "F.Cu") (uuid "s"))
        (pad "1" smd rect (at -1.6 0) (size 1.5 1.7) (layers "F.Cu") (net "A") (uuid "p1"))
        (pad "2" smd rect (at 1.6 0) (size 1.5 1.7) (layers "F.Cu") (net "B") (uuid "p2")))"#;
    let ends = part("R1", "R", 18.4, 27.0, &[(0.0, 0.0, "A")]) + &part("R2", "R", 21.6, 3.0, &[(0.0, 0.0, "B")]);
    let b = board("", &(ends + bridge));
    let found = routed(&b, &Wishes { widths: vec![("A".into(), 3.0)], ..Wishes::default() });
    let wide = found.copper.tracks.iter().filter(|t| t.width == 3_000_000);
    assert!(wide.clone().map(|t| t.a.distance(t.b)).sum::<f64>() > 5e6, "{:?}", found.copper.tracks);
    // Its right end is where the two are closest, or its middle for those above and below.
    let line = (Pt { x: 18_600_000, y: 15_000_000 }.vec(), Pt { x: 21_400_000, y: 15_000_000 }.vec());
    for t in wide {
        let far = side_to_side(t.a.vec(), t.b.vec(), line.0, line.1) - 1_500_000.0 - 125_000.0;
        assert!(far > 199_000.0, "{far} {t:?}");
    }
}

#[test]
fn ways_down_are_no_thinner_than_tracks_may_be() {
    // The least width of a track is more than that of the pads.
    let mut b = board(r#""B.Cu""#, &signal().replace("(size 0.8 0.8)", "(size 0.18 0.8)"));
    b.beside.settings = Some(r#"{"board": {"design_settings": {"rules": {"min_track_width": 0.2}}}}"#.into());
    let found = routed(&b, &Wishes::default());
    let least = found.copper.tracks.iter().map(|t| t.width).min();
    assert!(least >= Some(200_000), "{least:?}");
}

/// A part with two pads of 3 by 2.5 mm, and one with a pad of that size under it and six small ones around.
fn large_pads(kind: &str, name: &str, layers: &str) -> (Board, Vec<NewVia>) {
    let small: String = (0..6).map(|i| {
        let (x, y) = (if i < 3 { -3.0 } else { 3.0 }, (i % 3) as f64 * 1.3 - 1.3);
        format!(r#"(pad "{}" smd rect (at {x} {y}) (size 1 0.6) (layers {layers}) (net "A") (uuid "s{i}"))"#, i + 1)
    }).collect();
    let large = |n: u8, x: f64, net: &str| format!(r#"(pad "{n}" smd rect (at {x} 0) (size 3 2.5) (layers {layers}) (net "{net}") (uuid "l{n}"))"#);
    let pads = if kind == "two" { large(1, -4.0, "A") + &large(2, 4.0, "GND") } else { small + &large(7, 0.0, "GND") };
    let part = format!(r#"(footprint "{name}" (layer "F.Cu") (uuid "u") (at 20 15) (property "Reference" "{}" (at 0 0) (layer "F.SilkS")) {pads})"#, if kind == "two" { "C1" } else { "U1" });
    let b = board(r#""F.Cu" "B.Cu""#, &part);
    let vias = routed(&b, &Wishes::default()).copper.vias;
    (b, vias)
}

#[test]
fn only_pads_that_get_hot_have_holes() {
    let count = |(b, vias): (Board, Vec<NewVia>)| {
        let pad = b.footprints[0].pads.iter().find(|p| b.nets[p.net.0 as usize] == "GND").unwrap().position;
        // Its edges are 1.5 and 1.25 mm away.
        vias.iter().filter(|v| (v.at.x - pad.x).abs() < 1_500_000 && (v.at.y - pad.y).abs() < 1_250_000).count()
    };
    let open = r#""F.Cu" "F.Mask""#;
    assert_eq!(count(large_pads("two", "Capacitor_SMD:CP_Elec_6.3x7.7", open)), 0);
    assert!(count(large_pads("chip", "Package_SO:SOIC-8-1EP", open)) >= 4);
}

/// Under a closed mask, such as on touch keys, nothing is soldered. So a hole does no harm where there is no other room.
/// There is no other way out of a pad below a small chip.
#[test]
fn a_via_stands_in_the_small_ground_pad_below_a_chip() {
    let misses = |name: &str, kind: &str| {
        let pins: String = (0..8)
            .map(|i| format!(r#"(pad "{}" smd rect (at {} {}) (size 0.3 0.25) (layers "F.Cu" "F.Mask") (net "N{i}") (uuid "s{i}"))"#, i + 1, if i < 4 { -1.2 } else { 1.2 }, 0.5 * (i % 4) as f64 - 0.75))
            .collect();
        let part = format!(
            r#"(footprint "{kind}" (layer "F.Cu") (uuid "u") (at 10 10) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS")) {pins}
            (pad "9" smd rect (at 0 0) (size 1 1.6) (layers "F.Cu" "F.Mask") (net "GND") (uuid "e")))"#
        );
        let task = task_on(FOUR, &part, None);
        let pin = task.pins.iter().find(|p| p.width > 900_000.0).unwrap();
        pin.misses(pin.center, ViaSize { width: 600_000.0, drill: 300_000.0 }, None)
    };
    assert!(misses("U1", "Package_DFN_QFN:DFN-8-1EP") <= 0.0);
    assert!(misses("J1", "Connector:Conn_9") > 0.0);
}

#[test]
fn covered_pads_may_have_holes() {
    for (layers, keeps_solder) in [(r#""F.Cu" "F.Mask""#, true), (r#""F.Cu""#, false)] {
        let (b, _) = large_pads("two", "Capacitor_SMD:CP_Elec_6.3x7.7", layers);
        let task = Task::new(&b, &Rules::load(&b, &Places::new(&b)), &Places::new(&b));
        assert!(task.pins.iter().filter(|p| p.is_pad).all(|p| p.keeps_solder == keeps_solder));
    }
}

/// A chip with eight small pads, of which only the last has a net, and a large one on ground under it.
fn hot_chip(x: f64, y: f64) -> String {
    let small = |i: usize| (if i < 4 { -2.7 } else { 2.7 }, (i % 4) as f64 * 1.27 - 1.9);
    let pads: String = (0..8)
        .map(|i| {
            let (px, py) = small(i);
            format!(r#"(pad "{}" smd rect (at {px} {py}) (size 1.5 0.6) (layers "F.Cu" "F.Mask") (net "{}") (uuid "U{i}"))"#, i + 1, if i == 7 { "V" } else { "" })
        })
        .collect();
    let large = r#"(pad "9" smd rect (at 0 0) (size 2.4 3.3) (layers "F.Cu" "F.Mask") (net "GND") (uuid "U9"))"#;
    format!(r#"(footprint "Package_SO:SOIC-8-1EP" (layer "F.Cu") (uuid "U") (at {x} {y}) (property "Reference" "U1" (at 0 0) (layer "F.SilkS")) {pads}{large})"#)
}

#[test]
fn others_stay_away_under_hot_pads() {
    // The short way from one pin to the other, both through the board, is right under the chip.
    let pin = |name: &str, y: f64| {
        format!(r#"(footprint "R" (layer "F.Cu") (uuid "{name}") (at 20 {y}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS"))
        (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net "S") (uuid "{name}1")))"#)
    };
    let mut b = board(r#""F.Cu" "B.Cu""#, &(hot_chip(20.0, 15.0) + &pin("J1", 6.0) + &pin("J2", 24.0) + &part("R9", "R", 30.0, 16.9, &[(0.0, 0.0, "V"), (2.0, 0.0, "GND")])));
    let found = routed(&b, &Wishes::default());
    let middle = Pt { x: 20_000_000, y: 15_000_000 };
    let inside = on_ground(&b, &found.copper.vias).filter(|v| (v.at.x - middle.x).abs() < 1_200_000 && (v.at.y - middle.y).abs() < 1_650_000).count();
    assert!(inside >= 6, "{inside}");
    found.copper.add_to(&mut b).unwrap();
    let places = Places::new(&b);
    let task = Task::new(&b, &Rules::load(&b, &places), &places);
    let s = b.nets.iter().position(|n| n == "S").unwrap() as u32;
    let long = |t: &ecad_board::Track| length_inside(&task, Reason::Heat, s, task.layers.iter().position(|&l| l == t.layer).unwrap(), t.start.vec(), t.end.vec());
    assert_eq!(b.tracks.iter().filter(|t| t.net.0 == s).map(long).sum::<f64>(), 0.0);
    // There is such a place, on the back only.
    let at = |y: f64| Pt { x: 20_000_000, y: (y * 1e6) as i32 }.vec();
    assert!(length_inside(&task, Reason::Heat, s, 1, at(6.0), at(24.0)) > 3e6);
    assert_eq!(length_inside(&task, Reason::Heat, s, 0, at(6.0), at(24.0)), 0.0);
}

#[test]
fn surges_have_several_ways_to_ground() {
    let tvs = part("D1", "Diode_SMD:D_SMA_TVS", 10.0, 10.0, &[(0.0, 0.0, "A"), (4.0, 0.0, "GND")]).replace(r#"(pad "1""#, r#"(property "Value" "SMAJ5.0A" (at 0 0) (layer "F.Fab")) (pad "1""#);
    let b = board(r#""F.Cu" "B.Cu""#, &(tvs + &signal()));
    let found = routed(&b, &Wishes::default());
    let pad = b.footprints[0].pads[1].position;
    assert!(on_ground(&b, &found.copper.vias).filter(|v| v.at.distance(pad) < 2_500_000.0).count() >= 3, "{:?}", found.copper.vias);
}

/// The first one stands there before any track can take its place.
#[test]
fn first_ways_down_come_before_the_tracks() {
    let tvs = part("D1", "Diode_SMD:D_SMA_TVS", 10.0, 10.0, &[(0.0, 0.0, "A"), (4.0, 0.0, "GND")]).replace(r#"(pad "1""#, r#"(property "Value" "SMAJ5.0A" (at 0 0) (layer "F.Fab")) (pad "1""#);
    let b = board(r#""F.Cu" "B.Cu""#, &(tvs + &signal()));
    let rules = Rules::load(&b, &Places::new(&b));
    let task = Task::new(&b, &rules, &Places::new(&b));
    let (with, _, first) = with_first_ways(&b, &task, &rules).unwrap();
    let pad = b.footprints[0].pads[1].position;
    assert_eq!((first.vias.len(), with.vias.len()), (1, 1));
    assert!(first.vias[0].at.distance(pad) < 1_500_000.0, "{:?}", first.vias);
    // It stays, once.
    let found = routed(&b, &Wishes::default()).copper.vias;
    assert_eq!(found.iter().filter(|v| v.at == first.vias[0].at).count(), 1);
}

/// In a plug, the ground between two fast pairs gets its way down before they take all the room beside it.
#[test]
fn ground_between_fast_pairs_has_a_way_down_first() {
    let plug = |name: &str, x: f64, turn: f64| {
        let nets = ["GND", "PCIE_RX0_P", "PCIE_RX0_N", "GND", "PCIE_RX1_P", "PCIE_RX1_N", "GND"];
        let pad = |(i, net): (usize, &&str)| format!(r#"(pad "{i}" smd rect (at 0 {} {turn}) (size 0.9 0.35) (layers "F.Cu") (net "{net}") (uuid "{name}{i}"))"#, 0.8 * i as f64);
        let pads: String = nets.iter().enumerate().map(pad).collect();
        format!(r#"(footprint "Plug" (layer "F.Cu") (uuid "{name}") (at {x} 13 {turn}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS")) {pads})"#)
    };
    let b = board(r#""F.Cu" "B.Cu""#, &(plug("J1", 8.0, 0.0) + &plug("J2", 32.0, 0.0)));
    let places = Places::new(&b);
    let rules = Rules::load(&b, &places);
    let (_, _, first) = with_first_ways(&b, &Task::new(&b, &rules, &places), &rules).unwrap();
    assert_eq!(first.vias.len(), 2, "{:?}", first.vias);
    for (f, v) in b.footprints.iter().zip(&first.vias) {
        let pad = f.pads[3].position;
        assert!((v.at.y - pad.y).abs() < 1_000 && v.at.distance(pad) < 1_500_000.0, "{:?} for {pad:?}", v.at);
    }
    // The pairs still have room on both sides.
    routed(&b, &Wishes::default());
}

/// Copper spreads the heat by itself, so more holes than these carry no more of it.
#[test]
fn very_large_pads_have_few_holes() {
    let b = board(r#""F.Cu" "B.Cu""#, &(signal() + &hot_chip(20.0, 15.0).replace("(size 2.4 3.3)", "(size 12 11)").replace("(at -2.7 ", "(at -8 ").replace("(at 2.7 ", "(at 8 ")));
    let middle = Pt { x: 20_000_000, y: 15_000_000 };
    let vias = routed(&b, &Wishes::default()).copper.vias;
    let inside: Vec<Pt> = on_ground(&b, &vias).map(|v| v.at).filter(|v| (v.x - middle.x).abs() < 6_000_000 && (v.y - middle.y).abs() < 5_500_000).collect();
    assert!((16..=30).contains(&inside.len()), "{}", inside.len());
    // They reach into all corners.
    let far = inside.iter().map(|v| (v.x - middle.x).min(v.y - middle.y)).max().unwrap();
    assert!(far > 4_000_000, "{inside:?}");
}

/// Radio modules can be a bit smaller than 10 mm. Their name tells what they are.
#[test]
fn small_modules_are_known_by_their_name() {
    let module = |name: &str| {
        let pads: String = (0..12)
            .map(|i| {
                let (x, y) = (if i < 6 { -4.4 } else { 4.4 }, (i % 6) as f64 * 1.76 - 4.4);
                format!(r#"(pad "{i}" smd rect (at {x} {y}) (size 1 0.7) (layers "F.Cu" "F.Mask") (net "{}") (uuid "m{i}"))"#, if i < 2 { "GND" } else { "A" })
            })
            .collect();
        let part = format!(r#"(footprint "{name}" (layer "F.Cu") (uuid "m") (at 20 15) (property "Reference" "U1" (at 0 0) (layer "F.SilkS")) {pads})"#);
        let b = board(r#""F.Cu" "B.Cu""#, &part);
        let places = Places::new(&b);
        Task::new(&b, &Rules::load(&b, &places), &places).quiet.iter().filter(|q| q.reason == Reason::Module).count()
    };
    assert_eq!([module("RF_Module:Small"), module("Package_SO:Small")], [1, 0]);
}

/// The current of a fast signal comes back in the ground beside it, so others don't take that ground away.
#[test]
fn others_leave_the_ground_beside_fast_signals() {
    let hole = |name: &str, x: f64| {
        format!(r#"(footprint "R" (layer "F.Cu") (uuid "{name}") (at {x} 15) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS"))
        (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net "SLOW") (uuid "{name}1")))"#)
    };
    // The shortest way of the slow one is straight below the fast one.
    let fast = |name: &str, x: f64| part(name, "R", x, 15.0, &[(0.0, 0.0, "SD_CLK"), (0.0, 3.0, "GND")]);
    // Large pads on both sides of it leave the slow one only the back.
    let walls = r#"(footprint "R" (layer "F.Cu") (uuid "W") (at 20 15) (property "Reference" "W" (at 0 0) (layer "F.SilkS"))
        (pad "1" smd rect (at 0 -7) (size 22 13.2) (layers "F.Cu") (net "GND") (uuid "W1")) (pad "2" smd rect (at 0 7) (size 22 13.2) (layers "F.Cu") (net "GND") (uuid "W2")))"#;
    let mut b = board(r#""F.Cu" "B.Cu""#, &[hole("J1", 3.0), hole("J2", 37.0), fast("R1", 8.0), fast("R2", 32.0), walls.into()].concat());
    routed(&b, &Wishes::default()).copper.add_to(&mut b).unwrap();
    let of = |net: &str| b.tracks.iter().filter(|t| b.nets[t.net.0 as usize] == net).collect::<Vec<_>>();
    let (fast, slow) = (of("SD_CLK"), of("SLOW"));
    let (mut all, mut below) = (0, 0);
    for t in fast {
        let steps = (t.start.distance(t.end) / 1e5) as usize;
        for i in 0..steps {
            let at = t.start.vec() + (t.end.vec() - t.start.vec()).scaled(i as f64 / steps as f64);
            all += 1;
            below += slow.iter().any(|s| s.layer != t.layer && away(at, s.start.vec(), s.end.vec()) < 5e5) as usize;
        }
    }
    assert!(below * 10 < all, "{below} of {all}");
}

/// How far a point is from a line.
fn away(at: Vec2, a: Vec2, b: Vec2) -> f64 {
    let along = b - a;
    let t = ((at - a).dot(along) / along.dot(along).max(1.0)).clamp(0.0, 1.0);
    (at - a - along.scaled(t)).length()
}

/// The part `U1` with so many rows of so many balls.
fn chip(balls: i32, pitch: f64, size: f64) -> String {
    let ball = |i: i32| {
        let (x, y) = ((i % balls) as f64 * pitch, (i / balls) as f64 * pitch);
        format!(r#"(pad "{i}" smd circle (at {x} {y}) (size {size} {size}) (layers "F.Cu") (net "N{i}") (uuid "b{i}"))"#)
    };
    let balls: String = (0..balls * balls).map(ball).collect();
    format!(r#"(footprint "BGA" (layer "F.Cu") (uuid "U") (at 8 8) (property "Reference" "U1" (at 0 0) (layer "F.SilkS")) {balls})"#)
}

const FOUR: &str = r#"(4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal)"#;

/// What the router sees with other layers than the usual two.
fn task_on(layers: &str, part: &str, settings: Option<String>) -> Task {
    let b = board("", part);
    let mut b = Board::parse(b.doc.write(Default::default()).replace(r#"(2 "B.Cu" signal)"#, layers)).unwrap();
    b.beside.settings = settings.map(Into::into);
    let places = Places::new(&b);
    Task::new(&b, &Rules::load(&b, &places), &places)
}

/// A chip with many balls has no room for tracks between them, so its nets may use many vias.
#[test]
fn nets_of_many_balls_go_down_by_themselves() {
    let marked = |layers: &str, part: &str, down: Down| task_on(layers, part, None).nets.iter().filter(|n| n.goes_down == down).count();
    // Vias through the board fit between the balls of the first one, but not of the second one.
    assert_eq!(marked(FOUR, &chip(10, 1.0, 0.4), Down::Always), 100);
    assert_eq!(marked(FOUR, &chip(10, 0.8, 0.4), Down::Short), 100);
    // With two layers, few balls or much room there is no need.
    for (layers, part) in [(r#"(2 "B.Cu" signal)"#, chip(10, 0.8, 0.4)), (FOUR, chip(5, 0.8, 0.4)), (FOUR, chip(10, 1.5, 0.4))] {
        assert!(task_on(layers, &part, None).nets.iter().all(|n| n.goes_down == Down::Never));
    }
}

/// Tracks of the inner balls get so thin that they fit between two others, if the factory can make them.
#[test]
fn tracks_get_out_between_balls() {
    let necks = |least: f64| {
        let settings = serde_json::json!({
            "board": {"design_settings": {"rules": {"min_track_width": least, "min_clearance": 0.1}}},
            "net_settings": {"classes": [{"name": "Default", "clearance": 0.1, "track_width": 0.15, "via_diameter": 0.4, "via_drill": 0.2}], "meta": {"version": 3}}
        });
        let task = task_on(FOUR, &chip(10, 0.65, 0.33), Some(settings.to_string()));
        let neck = |ball: usize| {
            let at = Vec2::new(8e6 + (ball % 10) as f64 * 6.5e5, 8e6 + (ball / 10) as f64 * 6.5e5);
            let net = task.nets.iter().find(|n| n.pins.iter().any(|&p| (task.pins[p as usize].center - at).length() < 1.0));
            net.unwrap().neck.clone()
        };
        [neck(0)[0], neck(11)[0], neck(11)[1]]
    };
    // There are 0.12 mm between two balls, and some of it is kept as play. Other layers have no balls.
    assert_eq!(necks(0.1), [150_000.0, 110_000.0, 150_000.0]);
    // The factory can not make them.
    assert_eq!(necks(0.13), [150_000.0; 3]);
}

/// A size that the rules had before is no wish, so tracks and vias get the size of today.
#[test]
fn sizes_of_earlier_rules_do_not_come_back() {
    let mut b = board(r#""F.Cu" "B.Cu""#, &signal());
    b.edit("", |e| {
        e.add(r#"(segment (start 5 5) (end 5 20) (width 1.1) (layer "F.Cu") (net "A"))"#)?;
        e.add(r#"(via (at 12.3 21.7) (size 0.7) (drill 0.35) (layers "F.Cu" "B.Cu") (net "GND"))"#)?;
        Ok(())
    })
    .unwrap();
    b.beside.settings = Some(r#"{"text_variables":{"ROUTE_OLD_SIZES":"1.1, 0.7/0.35"}}"#.into());
    let before = strip(&mut b).unwrap();
    let found = routed(&b, &Wishes { before, no_ground_vias: true, ..Wishes::default() });
    assert!(found.copper.tracks.iter().all(|t| t.width != 1_100_000), "{:?}", found.copper.tracks);
    let at_old: Vec<_> = on_ground(&b, &found.copper.vias).filter(|v| (v.at.x, v.at.y) == (12_300_000, 21_700_000)).collect();
    assert!(at_old.iter().all(|v| (v.width, v.drill) == (600_000, 300_000)) && !at_old.is_empty(), "{at_old:?}");
}
