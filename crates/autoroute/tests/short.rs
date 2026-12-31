//! Vias that do not go through the whole board.

use ecad_autoroute::{NewVia, Outcome, route_as_wished, short::{Allowed, Gain, told}, wishes::{ShortVias, Wishes}};
use ecad_board::{Board, Layer, NetId, ViaKind};
use ecad_compute::{Choice, Compute, Watch};
use ecad_rules::{Rules, Settings};
use ecad_shape::Places;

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
fn shut_in_at(x: f64, y: f64, net: &str) -> String {
    let ring = [((0.0, -1.5), (4.0, 1.0)), ((0.0, 1.5), (4.0, 1.0)), ((-1.5, 0.0), (1.0, 3.0)), ((1.5, 0.0), (1.0, 3.0))];
    let ring = ring.iter().enumerate().map(|(i, &(at, size))| pad(&format!("r{net}{i}"), "RING", (x + at.0, y + at.1), size, "F.Cu"));
    let own = pad(&format!("a{net}"), net, (x, y), (0.6, 0.6), "F.Cu") + &pad(&format!("b{net}"), net, (x - 4.0, y), (1.0, 1.0), "F.Cu");
    ring.collect::<String>() + &own + &pad(&format!("c{net}"), "SHEET", (x, y), (6.0, 6.0), "B.Cu")
}

fn shut_in() -> String {
    shut_in_at(10.0, 10.0, "A")
}

fn routed(b: &Board, short: &str) -> Outcome {
    routed_by(b, Rules::load(b, &Places::new(b)), short)
}

fn routed_by(b: &Board, rules: Rules, short: &str) -> Outcome {
    let (short_vias, wrong) = ShortVias::read(short);
    assert_eq!(wrong, Vec::<String>::new());
    let wishes = Wishes { short_vias, ..Wishes::default() };
    route_as_wished(b, &rules, &wishes, &Compute::new(Choice::default()), &Watch::default())
}

fn short(found: &Outcome) -> Vec<&NewVia> {
    found.copper.vias.iter().filter(|v| v.short.is_some()).collect()
}

/// A rule for all vias in an area below a chip holds for these, too, though its author hardly thought of them.
#[test]
fn rules_for_vias_in_an_area_hold_for_laser_vias() {
    let area = r#"(zone (name "chip") (layers "*.Cu") (uuid "k") (hatch edge 0.5)
        (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
        (polygon (pts (xy 7 7) (xy 13 7) (xy 13 13) (xy 7 13))))"#;
    let b = board("prepreg", 0.1, &(shut_in() + area));
    let size = |rule: &str| {
        let found = routed_by(&b, Rules::new(&b, Settings::of(&b), Some(&format!("(version 1) {rule}")), &Places::new(&b)), "");
        assert_eq!(found.open, []);
        short(&found).iter().map(|v| (v.width, v.drill)).collect::<Vec<_>>()
    };
    let usual = size("");
    assert!(usual.len() == 1 && usual[0].0 < 400_000 && usual[0].1 < 200_000, "{usual:?}");
    let ruled = r#"(rule "chip" (condition "A.intersectsArea('chip')") (constraint hole_size (min 0.2mm)) (constraint via_diameter (min 0.4mm)))"#;
    assert_eq!(size(ruled), [(400_000, 200_000)]);
}

#[test]
fn a_pad_that_is_shut_in_gets_out_by_a_laser_via() {
    let b = board("prepreg", 0.1, &shut_in());
    let found = routed(&b, "");
    assert_eq!(found.open, []);
    let short = short(&found);
    assert_eq!(short.len(), 1);
    assert_eq!(short[0].short, Some((Layer::F_CU, Layer::inner(1).unwrap(), ViaKind::Micro)));
    let net = NetId(b.nets.iter().position(|n| n == "A").unwrap() as u32);
    assert_eq!(found.short_vias, [Gain { net, vias: 1, connections: 1 }]);
    // What the file says about them comes back.
    let mut done = b.clone();
    found.copper.add_to(&mut done).unwrap();
    let again = Board::parse(done.doc.write(Default::default())).unwrap();
    let kinds = again.vias.iter().filter(|v| v.kind == ViaKind::Micro).count();
    assert_eq!(kinds, 1);
}

/// Two chips right behind each other, with so little between their pads that no via through the board fits there.
#[test]
fn a_board_that_is_too_full_gets_them_everywhere() {
    const COUNT: usize = 8;
    let at = |i: usize| 10.0 + (i as f64 - (COUNT - 1) as f64 / 2.0) * 0.8;
    let balls = (0..COUNT * COUNT).map(|i| {
        let (x, y) = (i % COUNT, i / COUNT);
        let net = format!("N{i}");
        pad(&format!("f{i}"), &net, (at(x), at(y)), (0.4, 0.4), "F.Cu") + &pad(&format!("b{i}"), &net, (at(y), at(x)), (0.4, 0.4), "B.Cu")
    });
    let b = board("prepreg", 0.1, &balls.collect::<String>());
    let plain = routed(&b, "no");
    let found = routed(&b, "");
    assert!(found.open.len() < plain.open.len(), "{} {}", found.open.len(), plain.open.len());
    assert!(short(&found).len() > COUNT * COUNT);
    // No connection is to blame alone.
    assert!(found.short_vias.iter().all(|g| g.connections == 0));
    let words = told(&b, &found.short_vias).unwrap();
    assert!(words.starts_with("The board is too full for vias that all go through it, so "), "{words}");
    println!("{} open, {} with plain vias; {words}", found.open.len(), plain.open.len());
}

#[test]
fn where_plain_vias_are_enough_there_are_no_others() {
    let more = pad("a", "A", (5.0, 5.0), (1.0, 1.0), "F.Cu") + &pad("b", "A", (15.0, 15.0), (1.0, 1.0), "B.Cu");
    let b = board("prepreg", 0.1, &more);
    let found = routed(&b, "");
    assert_eq!((found.open.len(), short(&found).len()), (0, 0));
}

#[test]
fn a_laser_only_goes_through_thin_soft_insulation() {
    let count = |b: Board| Allowed::of(&b, &Rules::load(&b, &Places::new(&b)), &ShortVias::default()).0.kinds.len();
    assert_eq!(count(board("prepreg", 0.1, "")), 3);
    assert_eq!(count(board("prepreg", 0.2, "")), 0);
    assert_eq!(count(board("core", 0.1, "")), 0);
}

#[test]
fn a_person_can_say_where_and_how_many() {
    let b = board("prepreg", 0.1, &shut_in());
    let open = |short: &str| routed(&b, short).open.len();
    assert_eq!((open("no"), open("most 0"), open("most 1")), (1, 1, 0));
    // In the ring, and somewhere else.
    assert_eq!((open("in 9 9 11 11"), open("in 1 1 5 5")), (0, 1));
}

#[test]
fn no_more_than_wished_when_several_need_one() {
    let b = board("prepreg", 0.1, &(shut_in_at(6.0, 5.0, "A") + &shut_in_at(14.0, 14.0, "B")));
    let found = |wish: &str| {
        let found = routed(&b, wish);
        (found.open.len(), short(&found).len())
    };
    assert_eq!((found("no"), found("most 1"), found("most 2"), found("")), ((2, 0), (1, 1), (0, 2), (0, 2)));
}

#[test]
fn the_copper_around_the_hole_is_as_wide_as_the_rules_ask() {
    let b = board("prepreg", 0.1, "");
    let mut rules = Rules::load(&b, &Places::new(&b));
    rules.settings.setup.annular_width = 150_000;
    let (allowed, _) = Allowed::of(&b, &rules, &ShortVias::default());
    assert!(!allowed.kinds.is_empty());
    assert!(allowed.kinds.iter().all(|k| k.size.width - k.size.drill >= 300_000.0));
}

/// Only two laser holes on top of each other get out: there is no room beside the pad on the second layer either.
#[test]
fn laser_holes_stand_on_top_of_each_other_where_there_is_no_room_beside() {
    let copper = ["F.Cu", "In1.Cu", "In2.Cu", "In3.Cu", "In4.Cu", "B.Cu"];
    let between = [("prepreg", 0.1), ("prepreg", 0.1), ("core", 1.0), ("prepreg", 0.1), ("prepreg", 0.1)];
    let sheet = |i: usize| between.get(i).map_or(String::new(), |(kind, high)| format!(r#"(layer "dielectric {i}" (type "{kind}") (thickness {high}) (material "FR4") (epsilon_r 4.4))"#));
    let stack: String = copper.iter().enumerate().map(|(i, name)| format!(r#"(layer "{name}" (type "copper") (thickness 0.035)){}"#, sheet(i))).collect();
    // A narrow frame around the pad on the second layer.
    let corners = [(9.53, 9.53), (10.47, 9.53), (10.47, 10.47), (9.53, 10.47), (9.53, 9.53)];
    let frame = corners.windows(2).map(|c| format!(r#"(segment (start {} {}) (end {} {}) (width 0.1) (layer "In1.Cu") (net "RING"))"#, c[0].0, c[0].1, c[1].0, c[1].1));
    let b = Board::parse(format!(
        r#"(kicad_pcb (version 20260710) (generator "x")
        (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (8 "In3.Cu" signal) (10 "In4.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
        (setup (stackup {stack}))
        (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts")){}{})"#,
        shut_in(), frame.collect::<String>()
    ))
    .unwrap();
    let with = |rule: &str| routed_by(&b, Rules::new(&b, Settings::of(&b), Some(&format!("(version 1) {rule}")), &Places::new(&b)), "");
    let found = with("");
    assert_eq!(found.open, []);
    let at = ecad_geom::Pt { x: 10_000_000, y: 10_000_000 };
    let holes: Vec<_> = short(&found).into_iter().filter(|v| v.at.distance(at) < 400_000.0).collect();
    let inner = |n| Layer::inner(n).unwrap();
    assert_eq!(holes.iter().map(|v| v.short).collect::<Vec<_>>(), [Some((Layer::F_CU, inner(1), ViaKind::Micro)), Some((inner(1), inner(2), ViaKind::Micro))]);
    assert_eq!(holes[0].at, holes[1].at);
    // They have to be filled, and the file says so.
    let mut done = b.clone();
    found.copper.add_to(&mut done).unwrap();
    assert!(done.doc.write(Default::default()).matches("(filling yes)").count() >= 2);
    assert!(told(&done, &found.short_vias).unwrap().contains("Laser holes that stand on others are filled with copper"));
    // Whoever does not want them can say so.
    assert_eq!(with("(rule \"one\" (constraint microvia_stack_depth (max 1)))").open.len(), 1);
}

/// Between the capacitors behind a fine chip there is no room but in their pads. The factory fills laser holes with copper, so no solder
/// gets lost. Contacts that slide into a socket stay as they are.
#[test]
fn laser_holes_may_be_in_any_pad_that_is_soldered() {
    let with = |kind: &str| {
        let ring = [((0.0, -0.85), (4.0, 1.0)), ((0.0, 0.85), (4.0, 1.0)), ((-0.85, 0.0), (1.0, 0.7))];
        let ring = ring.iter().enumerate().map(|(i, &(at, size))| pad(&format!("r{i}"), "RING", (10.0 + at.0, 10.0 + at.1), size, "F.Cu"));
        let part = format!(
            r#"(footprint "Capacitor_SMD:C_0201_0603Metric" (layer "F.Cu") (uuid "c") (at 10 10) (property "Reference" "C1" (at 0 0) (layer "F.SilkS"))
            (pad "1" {kind} rect (at 0 0) (size 0.3 0.3) (layers "F.Cu" "F.Mask") (net "A") (uuid "c1"))
            (pad "2" {kind} rect (at 0.85 0) (size 1 0.7) (layers "F.Cu" "F.Mask") (net "RING") (uuid "c2")))"#
        );
        let more = part + &pad("a", "A", (6.0, 10.0), (1.0, 1.0), "F.Cu") + &pad("s", "SHEET", (10.0, 10.0), (6.0, 6.0), "B.Cu");
        let b = board("prepreg", 0.1, &(ring.collect::<String>() + &more));
        let found = routed(&b, "");
        let mut done = b.clone();
        found.copper.add_to(&mut done).unwrap();
        (found.open.len(), done.doc.write(Default::default()).matches("(filling yes)").count())
    };
    assert_eq!(with("smd"), (0, 1));
    assert_eq!(with("connect"), (1, 0));
}
