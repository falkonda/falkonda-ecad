use crate::problem::Problem;
use crate::random::Random;
use crate::state::State;
use crate::*;
use ecad_board::Layer;
use ecad_geom::{MM, Rect, pt};

/// A chip with its capacitors, crystal and LED in a heap on one corner of the board, lying at odd
/// angles, and a connector and a locked hole where they belong.
fn board() -> Board {
    let part = |lib: &str, name: &str, value: &str, at: &str, more: &str, pads: &[(&str, f64, f64, &str, &str)]| {
        let pads: String = pads.iter().map(|(number, x, y, net, function)| {
            format!(
                r#"(pad "{number}" smd rect (at {x} {y}) (size 0.6 0.5) (layers "F.Cu") (net "{net}") (pinfunction "{function}"))"#
            )
        }).collect();
        let half = if lib.contains("QFP") { 5.0 } else if lib.contains("Conn") { 3.5 } else { 1.1 };
        let yard = format!(
            r#"(fp_rect (start -{half} -{}) (end {half} {}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd"))"#,
            half * 0.7, half * 0.7,
        );
        format!(
            r#"(footprint "{lib}" {more} (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS"))
            (property "Value" "{value}" (at 0 0) (layer "F.Fab")) {yard} {pads})"#
        )
    };
    let two = |lib: &str, name: &str, value: &str, at: &str, a: &str, b: &str| {
        part(lib, name, value, at, "", &[("1", -0.6, 0.0, a, ""), ("2", 0.6, 0.0, b, "")])
    };
    let text = [
        r#"(gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))"#.into(),
        part("Package_QFP:LQFP", "U1", "MCU", "3 3 30", "", &[
            ("1", -4.0, -2.0, "+3V3", "VDD"), ("2", -4.0, 0.0, "XI", "X1"), ("3", -4.0, 1.0, "XO", "X2"),
            ("4", 4.0, 2.0, "+3V3", "VDD"), ("5", 4.0, 0.0, "GND", "VSS"), ("6", 4.0, -2.0, "LED", "PA1"),
            ("7", -4.0, -1.0, "GND", "VSS"), ("8", 0.0, 3.0, "TX", "TX"),
        ]),
        two("Capacitor_SMD:C_0402", "C1", "100n", "3 3 45", "+3V3", "GND"),
        two("Capacitor_SMD:C_0402", "C2", "100n", "4 3 90", "+3V3", "GND"),
        two("Capacitor_SMD:C_0402", "C5", "12p", "3 4", "XI", "GND"),
        two("Capacitor_SMD:C_0402", "C6", "12p", "4 4 200", "XO", "GND"),
        two("Crystal:Crystal_SMD", "Y1", "12MHz", "5 5 270", "XI", "XO"),
        two("Resistor_SMD:R_0402", "R1", "1k", "-20 5", "LED", "LED_A"),
        two("LED_SMD:LED_0603", "D1", "red", "-20 5", "LED_A", "GND"),
        part("Connector_JST:Conn", "J1", "UART", "35 15 90", "", &[
            ("1", -2.0, 0.0, "TX", ""), ("2", 0.0, 0.0, "GND", ""), ("3", 2.0, 0.0, "+3V3", ""),
        ]),
        part("Resistor_SMD:R_0402", "R9", "0", "20 15", "(locked yes)", &[("1", -0.6, 0.0, "", ""), ("2", 0.6, 0.0, "", "")]),
    ];
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) {})"#,
        text.concat()
    )).unwrap()
}

fn node(b: &Board, name: &str) -> NodeId {
    b.footprints.iter().find(|f| f.reference() == name).unwrap().node
}

fn place(b: &Board, name: &str) -> (Pt, f64) {
    let f = b.footprints.iter().find(|f| f.reference() == name).unwrap();
    (f.transform.translate, f.transform.rotate.normalized().0)
}

fn state(p: &Problem) -> State<'_> {
    State::new(p, p.parts.iter().map(|p| p.start).collect())
}

#[test]
fn places_all_parts_and_says_why() {
    let mut board = board();
    let (before, saved) = (place(&board, "J1"), board.doc.write(Default::default()));
    let options = Options::default();
    let found = arrange(&board, Roles::of(&board), &options, &|_| true);
    let best = &found[0];
    assert!(best.no_room.is_empty());
    assert_eq!((best.report.overlaps, best.report.outside), (0, 0), "{:?}", best.report);
    assert_eq!(best.moves.len(), 8);
    let why = |name: &str| best.moves.iter().find(|m| m.reference == name).unwrap().reason.as_str();
    assert!(why("C1").contains("of U1, because it steadies its supply"), "{}", why("C1"));
    assert!(why("Y1").contains("of U1, because clock tracks must be short"), "{}", why("Y1"));

    board.edit("Place", |e| best.apply(e)).unwrap();
    assert_eq!(place(&board, "J1"), before);
    assert_eq!(place(&board, "R9").0, pt(20 * MM, 15 * MM));
    // Read anew, the board is as good as was said, and nothing lies aslant.
    let problem = Problem::new(&board, Roles::of(&board), &Options { keep_angles: true, ..options });
    let again = state(&problem);
    assert!(again.cost.is_legal(), "{:?}", again.cost);
    assert!((again.cost.wires - best.report.wires).abs() < 0.1, "{:?} {:?}", again.cost, best.report);
    assert!(problem.parts.iter().all(|p| p.base.0 == 0.0));
    assert!(best.report.reach(&[ecad_roles::BondKind::Decoupling]).unwrap() < 3.0, "{:?}", best.report);
    board.undo();
    assert_eq!(board.doc.write(Default::default()), saved);
}

#[test]
fn finds_the_same_again_and_stops_when_told() {
    let board = board();
    let options = Options { effort: 0.2, ..Options::default() };
    let places = || {
        let found = arrange(&board, Roles::of(&board), &options, &|_| true);
        found.iter().flat_map(|f| f.moves.iter().map(|m| (m.to, m.angle.0 as i32))).collect::<Vec<_>>()
    };
    assert_eq!(places(), places());
    assert!(arrange(&board, Roles::of(&board), &options, &|p| p < 0.3).is_empty());
}

#[test]
fn parts_on_the_other_side_come_back_as_planned() {
    let mut board = board();
    let options = Options { both_sides: true, move_connectors: true, ..Options::default() };
    let problem = Problem::new(&board, Roles::of(&board), &options);
    let mut random = Random::new(5);
    let places: Vec<_> = problem.parts.iter().map(|p| {
        let at = pt(random.below(40 * MM as usize) as i32, random.below(30 * MM as usize) as i32);
        if p.is_fixed { p.start } else { problem::Place { at, pose: random.below(8) as u8 } }
    }).collect();
    let planned = State::new(&problem, places.clone());
    board.edit("Place", |e| Proposal::new(&problem, &places).apply(e)).unwrap();
    let problem = Problem::new(&board, Roles::of(&board), &options);
    let real = state(&problem);
    let same = |a: f64, b: f64| (a - b).abs() < 0.05 * a.max(1.0);
    let (a, b) = (planned.cost, real.cost);
    assert!(same(a.wires, b.wires) && same(a.pulls, b.pulls) && same(a.overlap, b.overlap) && same(a.outside, b.outside), "{a:?} {b:?}");
}

#[test]
fn others_follow_a_part_that_was_moved() {
    let mut board = board();
    let options = Options::default();
    let best = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
    board.edit("Place", |e| best.apply(e)).unwrap();
    let chip = node(&board, "U1");
    let from = place(&board, "U1").0;
    let to = pt(if from.x > 20 * MM { 8 * MM } else { 30 * MM }, 22 * MM);
    board.edit("Move", |e| e.translate(&[chip], pt(to.x - from.x, to.y - from.y))).unwrap();
    let next = adapt(&board, Roles::of(&board), &[chip], &options, &|_| true).unwrap();
    board.edit("Follow", |e| next.apply(e)).unwrap();
    assert_eq!(place(&board, "U1").0, to);
    assert_eq!((next.report.overlaps, next.report.outside), (0, 0));
    assert!(next.report.reach(&[ecad_roles::BondKind::Decoupling]).unwrap() < 3.0, "{:?}", next.report);
}

#[test]
fn finds_a_free_place_near_a_point() {
    let mut board = board();
    let part = node(&board, "C1");
    let target = pt(20 * MM, 15 * MM);
    let (at, angle) = place_near(&board, Roles::of(&board), part, 0, target).unwrap();
    board.edit("Move", |e| {
        let (from, old) = (pt(3 * MM, 3 * MM), Angle(45.0));
        e.rotate(&[part], from, Angle(angle.0 - old.0))?;
        e.translate(&[part], pt(at.x - from.x, at.y - from.y))
    }).unwrap();
    let f = board.footprints.iter().find(|f| f.node == part).unwrap();
    let far = f.pads[0].position.distance(target) / MM as f64;
    // R9 lies on the point itself.
    assert!((0.5..2.0).contains(&far), "{far}");
    let options = Options { only: Some([part].into()), ..Options::default() };
    let problem = Problem::new(&board, Roles::of(&board), &options);
    assert!(state(&problem).cost.is_legal());
}

#[test]
fn undo_goes_back_exactly() {
    for board in [board(), channels()] {
        undo_goes_back_on(&board);
    }
}

fn undo_goes_back_on(board: &Board) {
    let problem = Problem::new(board, Roles::of(board), &Options { both_sides: true, ..Options::default() });
    let moves = Moves::new(&problem);
    let mut random = Random::new(3);
    let mut now = State::new(&problem, anneal::scatter(&problem, &mut random));
    let mut change = Vec::new();
    for k in 0..2000 {
        let (cost, places) = (now.cost, now.places.clone());
        moves.pick(&now, &mut random, 20e6, &mut change);
        now.try_places(&change);
        if k % 3 == 0 {
            now.keep();
            let fresh = State::new(&problem, now.places.clone()).cost;
            assert!((fresh.total(1.0) - now.cost.total(1.0)).abs() < 1e-6, "{fresh:?} {:?}", now.cost);
        } else {
            now.undo();
            assert_eq!((now.cost, &now.places), (cost, &places));
        }
    }
}

/// Parts that were only just brought in, beside each other, with nothing drawn yet.
fn new_board() -> Board {
    let part = |lib: &str, name: &str, x: i32, drawn: &str, pads: &str| format!(
        r#"(footprint "{lib}" (layer "F.Cu") (at {x} 10) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS"))
        (property "Value" "" (at 0 0) (layer "F.Fab")) {drawn} {pads})"#
    );
    let rect = |layer: &str, x: f64, y: f64, to_x: f64, to_y: f64| format!(
        r#"(fp_rect (start {x} {y}) (end {to_x} {to_y}) (stroke (width 0.05) (type solid)) (fill no) (layer "{layer}"))"#
    );
    let body = |x: f64, y: f64, to_x: f64, to_y: f64| {
        rect("F.Fab", x, y, to_x, to_y) + &rect("F.CrtYd", x - 0.5, y - 0.5, to_x + 0.5, to_y + 0.5)
    };
    let row = |x: f64, y: f64, nets: &[&str]| -> String {
        let pad = |(i, net): (usize, &&str)| format!(
            r#"(pad "{}" smd rect (at {} {y}) (size 0.6 1.2) (layers "F.Cu") (net "{net}"))"#, i + 1, x + i as f64
        );
        nets.iter().enumerate().map(pad).collect()
    };
    let line = r#"(fp_line (start -4 3) (end 4 3) (stroke (width 0.1) (type solid)) (layer "Dwgs.User"))
        (fp_text user "PCB Edge" (at 0 2.6) (layer "Dwgs.User"))"#;
    let hole = r#"(pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask"))"#;
    let mut text: String = (0..4).map(|i| part("MountingHole:MountingHole_3.2mm_M3", &format!("H{i}"), i * 5, "", hole)).collect();
    text += &part("Connector_USB:USB_C_Receptacle_Horizontal", "J1", 30, &(body(-4.5, -4.0, 4.5, 4.0) + line),
        &row(-2.0, -3.5, &["VBUS", "D+", "D-", "CC", "GND"]));
    text += &part("Connector_JST:JST_PH_S4B-PH-SM4-TB_1x04_Horizontal", "J2", 45, &body(-4.0, -1.0, 4.0, 6.5),
        &row(-1.5, -0.5, &["SDA", "SCL", "VBUS", "GND"]));
    text += &part("RF_Module:ESP32-WROOM-32", "U1", 60, &body(-9.0, -15.0, 9.0, 10.0),
        &row(-4.0, 9.5, &["D+", "D-", "CC", "SDA", "SCL", "VBUS", "GND", "IO"]));
    text += &part("Resistor_SMD:R_0603", "R1", 80, &body(-0.8, -0.4, 0.8, 0.4), &row(-0.5, 0.0, &["CC", "GND"]));
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) {text})"#
    )).unwrap()
}

#[test]
fn a_new_board_gets_an_outline_with_connectors_at_its_edge() {
    let mut board = new_board();
    let best = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    let edge = best.outline.unwrap().bounds;
    assert!(best.no_room.is_empty());
    board.edit("Place", |e| best.apply(e)).unwrap();
    let closed = ecad_shape::closed::board_area(&board, 10_000);
    assert!(closed.is_good);
    assert_eq!(closed.area.bounds(), edge);

    let on = |name: &str, x: f64, y: f64| {
        let f = board.footprints.iter().find(|f| f.reference() == name).unwrap();
        f.transform.apply(pt((x * 1e6) as i32, (y * 1e6) as i32))
    };
    // How far a point is from the edge that it is nearest to, if the part looks that way.
    let is_at_edge = |front: Pt, back: Pt| {
        let d = front - back;
        let sides = [(edge.max.x - front.x, d.x), (front.x - edge.min.x, -d.x), (edge.max.y - front.y, d.y), (front.y - edge.min.y, -d.y)];
        sides.iter().any(|&(far, ahead)| far.abs() <= MM / 4 && ahead > MM / 2)
    };
    assert!(is_at_edge(on("J1", 0.0, 3.0), on("J1", 0.0, 0.0)), "{:?} in {edge:?}", on("J1", 0.0, 3.0));
    assert!(is_at_edge(on("J2", 0.0, 6.5), on("J2", 0.0, 0.0)), "{:?} in {edge:?}", on("J2", 0.0, 6.5));
    assert!(is_at_edge(on("U1", 0.0, -15.0), on("U1", 0.0, 0.0)), "{:?} in {edge:?}", on("U1", 0.0, -15.0));
    let mut corners: Vec<(bool, bool)> = (0..4).map(|i| {
        let at = on(&format!("H{i}"), 0.0, 0.0);
        let (x, y) = ((at.x - edge.min.x).min(edge.max.x - at.x), (at.y - edge.min.y).min(edge.max.y - at.y));
        assert!((2 * MM..5 * MM).contains(&x) && (2 * MM..5 * MM).contains(&y), "{at:?} in {edge:?}");
        (at.x - edge.min.x > 5 * MM, at.y - edge.min.y > 5 * MM)
    }).collect();
    corners.sort_unstable();
    corners.dedup();
    assert_eq!(corners.len(), 4);

    // Once they have their place, they keep it.
    let again = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    assert!(again.outline.is_none());
    let names: Vec<&str> = again.moves.iter().map(|m| m.reference.as_str()).collect();
    assert_eq!(names, ["U1", "R1"]);
}

#[test]
fn measures_the_way_to_the_edge() {
    let corners = [(0, 0), (20, 0), (20, 10), (10, 10), (10, 30), (0, 30)];
    let area: Vec<Pt> = corners.iter().map(|&(x, y)| pt(x * MM, y * MM)).collect();
    let region = region::Region::new(&area.into(), &[]);
    let far = |x: i32, y: i32| [0, 1, 2, 3].map(|q| region.to_edge(pt(x * MM, y * MM), q).round() as i32);
    assert_eq!(far(4, 3), [16, 3, 4, 27]);
    assert_eq!(far(4, 20), [6, 20, 4, 10]);
    // Right of the long arm and below the short one.
    assert_eq!(far(13, 14), [-3, 14, 13, -4]);
}

#[test]
fn a_connector_in_a_notch_opens_the_edge() {
    let text = new_board().doc.write(Default::default());
    // The edge around the plug, open towards the outside.
    let notch = r#"(fp_line (start -3 3) (end -3 -1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
        (fp_line (start -3 -1) (end 3 -1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
        (fp_line (start 3 -1) (end 3 3) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
        (fp_text user "PCB Edge""#;
    let mut board = Board::parse(text.replacen(r#"(fp_text user "PCB Edge""#, notch, 1)).unwrap();
    let best = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    board.edit("Place", |e| best.apply(e)).unwrap();
    let closed = ecad_shape::closed::board_area(&board, 10_000);
    assert!(closed.is_good);
    let (w, h) = best.outline.unwrap().size();
    let missing = (w * h) as f64 - closed.area.area().abs();
    assert!((missing / 1e12 - 24.0).abs() < 0.1, "{missing}");
}

#[test]
fn names_stand_beside_their_parts() {
    let mut board = board();
    let best = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    board.edit("Place", |e| best.apply(e)).unwrap();
    let mut boxes: Vec<Rect> = Vec::new();
    for f in &board.footprints {
        let pads: Vec<Rect> = f.pads.iter().map(|p| Rect::of([p.position]).grown(MM / 4)).collect();
        let t = f.texts.iter().find(|t| t.field.as_deref() == Some("Reference")).unwrap();
        if ["J1", "R9"].contains(&t.text.as_str()) {
            continue;
        }
        assert!([0.0, 90.0].contains(&t.angle.normalized().0), "{} {:?}", t.text, t.angle);
        let ink = ecad_shape::item::text(t, &t.text, 10_000).bounds();
        assert!(!pads.iter().any(|p| p.touches(&ink)), "{} is on a pad", t.text);
        let room = pads.iter().fold(Rect::EMPTY, |a, b| a.union(*b));
        assert!(room.grown(5 * MM / 2).touches(&ink), "{} is too far away", t.text);
        assert!(!boxes.iter().any(|b| b.touches(&ink)), "{} is on another name", t.text);
        boxes.push(ink);
    }
    // They were found once, so there is nothing left to do.
    let all = board.footprints.iter().map(|f| f.node).collect();
    let again = labels::labels(&board, &all);
    assert!(again.len() < 5, "{again:?}");
}

#[test]
fn layouts_are_judged_by_their_tracks() {
    let board = board();
    let found = arrange(&board, Roles::of(&board), &Options::default(), &|_| true);
    let count = found.len();
    let compute = ecad_compute::Compute::new(Default::default());
    let watch = ecad_compute::Watch::default();
    let all = try_out(&board, found, &compute, &watch).unwrap();
    assert_eq!(all.len(), count);
    let (done, total) = watch.progress();
    assert!(total > 0 && done <= total, "{done} of {total}");
    for pair in all.windows(2) {
        assert!(pair[0].left() <= pair[1].left());
    }
    let best = &all[0];
    assert!(best.routed.open.is_empty(), "{:?}", best.routed.open);
    let finished = best.finished().unwrap();
    assert_eq!(finished.tracks.len(), best.placed().tracks.len() + best.routed.copper.tracks.len());
    // The board that was given stays as it was.
    let place = |b: &Board| b.footprints.iter().map(|f| f.pads[0].position).collect::<Vec<_>>();
    assert_ne!(place(&finished), place(&board));
}

/// Three times the same sheet, each with a chip, its capacitor, a resistor and two knobs, and a
/// connector that all of them lead to.
fn channels() -> Board {
    let mut text = String::from(
        r#"(kicad_pcb (version 20250114) (generator "test") (general (thickness 1.6)) (paper "A4")
        (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (31 "F.CrtYd" user "F.Courtyard")
        (35 "F.Fab" user) (25 "Edge.Cuts" user)) (net 0 "")
        (gr_rect (start 0 0) (end 80 60) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))"#,
    );
    let mut part = |name: &str, value: &str, path: &str, (w, h): (f64, f64), nets: &[String]| {
        let pads: String = nets.iter().enumerate().map(|(i, net)| format!(
            r#"(pad "{}" thru_hole circle (at {} 0) (size 1.2 1.2) (drill 0.7) (layers "*.Cu") (net "{net}"))"#,
            i + 1, (i as f64 - (nets.len() - 1) as f64 / 2.0) * 2.0,
        )).collect();
        text += &format!(
            r#"(footprint "test:{value}" (layer "F.Cu") (at 90 10) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS"))
            (property "Value" "{value}" (at 0 0) (layer "F.Fab")) (path "{path}")
            (fp_rect (start -{w} -{h}) (end {w} {h}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {pads})"#
        );
    };
    let net = |c: usize, n: &str| format!("/CH{c}/{n}");
    for c in 1..=3 {
        let (sheet, gnd, vcc) = (format!("/sheet-{c}"), "GND".to_owned(), "VCC".to_owned());
        let at = |symbol: &str| format!("{sheet}/{symbol}");
        part(&format!("U{c}"), "LM358", &at("u"), (5.0, 3.0), &[net(c, "a"), net(c, "b"), gnd.clone(), vcc.clone()]);
        part(&format!("C{c}"), "100n", &at("c"), (2.0, 1.0), &[vcc.clone(), gnd.clone()]);
        part(&format!("R{c}"), "10k", &at("r"), (2.0, 1.0), &[net(c, "a"), net(c, "x")]);
        part(&format!("RV{}", 2 * c), "knob", &at("v"), (5.0, 5.0), &[net(c, "x"), net(c, "b"), gnd.clone()]);
        part(&format!("RV{}", 2 * c + 1), "knob", &at("w"), (5.0, 5.0), &[net(c, "b"), net(c, "out"), gnd]);
    }
    part("J1", "plug", "/j", (6.0, 2.0), &[net(1, "out"), net(2, "out"), net(3, "out"), "GND".into(), "VCC".into()]);
    Board::parse(text + ")").unwrap()
}

#[test]
fn channels_look_alike() {
    let mut board = channels();
    let options = Options { count: 1, ..Options::default() };
    let best = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
    assert!(best.no_room.is_empty());
    board.edit("Place", |e| best.apply(e)).unwrap();
    let at = |name: &str| {
        let f = board.footprint(name).unwrap();
        (f.transform.translate, f.transform.rotate.normalized())
    };
    let names = |c: usize| [format!("U{c}"), format!("C{c}"), format!("R{c}"), format!("RV{}", 2 * c), format!("RV{}", 2 * c + 1)];
    let mut apart = Vec::new();
    for c in 2..=3 {
        let by: Vec<_> = names(1).iter().zip(&names(c)).map(|(a, b)| {
            assert_eq!(at(a).1, at(b).1, "{b} is turned another way than {a}");
            at(b).0 - at(a).0
        }).collect();
        assert!(by.iter().all(|b| *b == by[0]), "channel {c}: {by:?}");
        apart.push(by[0]);
    }
    // They stand in a row or a column, or in an angle.
    let in_line = |p: &ecad_geom::Pt| p.x == 0 || p.y == 0;
    let last = apart[1] - apart[0];
    assert!([apart[0], apart[1], last].iter().filter(|p| in_line(p)).count() >= 2, "{apart:?}");
}

#[test]
fn circuits_on_one_page_repeat_too() {
    // The same board, but each symbol is drawn on its own.
    let mut text = channels().doc.write(Default::default());
    for c in 1..=3 {
        for kind in ["u", "c", "r", "v", "w"] {
            text = text.replace(&format!("(path \"/sheet-{c}/{kind}\")"), &format!("(path \"/{kind}{c}\")"));
        }
    }
    assert!(!text.contains("sheet-1"));
    let mut board = Board::parse(text).unwrap();
    let roles = Roles::of(&board);
    let problem = Problem::new(&board, roles.clone(), &Options { move_connectors: true, ..Options::default() });
    let teams = &problem.alike.teams;
    assert_eq!(teams.len(), 1, "{teams:?}");
    assert_eq!(teams[0].channels.len(), 3, "{teams:?}");
    let mut names: Vec<&str> = teams[0].channels[1].iter().map(|&i| problem.parts[i as usize].reference.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["C2", "R2", "RV4", "RV5", "U2"]);

    let best = arrange(&board, roles, &Options { count: 1, move_connectors: true, ..Options::default() }, &|_| true).remove(0);
    assert!(best.no_room.is_empty());
    board.edit("Place", |e| best.apply(e)).unwrap();
    // Seen from its chip, each part is at the same place, however the channel is turned.
    let seen = |chip: &str, part: &str| {
        let at = |name: &str| board.footprint(name).unwrap().transform;
        (at(chip).invert(at(part).translate), (at(part).rotate - at(chip).rotate).normalized())
    };
    for c in 2..=3 {
        for (kind, one, other) in [("C", 1, c), ("R", 1, c), ("RV", 2, 2 * c), ("RV", 3, 2 * c + 1)] {
            let (a, b) = (seen("U1", &format!("{kind}{one}")), seen(&format!("U{c}"), &format!("{kind}{other}")));
            assert_eq!(a, b, "{kind}{other}");
        }
    }
}

/// A connector with two rows of pins along x at `rows`, drawn with `lines` and a courtyard around the pins.
fn socket(lib: &str, name: &str, at: &str, rows: [f64; 2], pins: usize, lines: &[[f64; 4]]) -> String {
    let half = (pins / 2 - 1) as f64 * 0.4;
    let pads: String = (0..pins).map(|i| {
        let (x, y) = (-half + (i % (pins / 2)) as f64 * 0.8, rows[i / (pins / 2)]);
        format!(r#"(pad "{}" smd rect (at {x} {y}) (size 0.5 1) (layers "F.Cu") (net "{name}{i}"))"#, i + 1)
    }).collect();
    let lines: String = lines.iter().map(|[a, b, c, d]| {
        format!(r#"(fp_line (start {a} {b}) (end {c} {d}) (stroke (width 0.1) (type solid)) (layer "F.SilkS"))"#)
    }).collect();
    let (x, y0, y1) = (half + 1.0, rows[0].min(rows[1]) - 1.0, rows[0].max(rows[1]) + 1.0);
    format!(
        r#"(footprint "{lib}" (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS")) {lines} {pads}
        (fp_rect (start -{x} {y0}) (end {x} {y1}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")))"#
    )
}

fn board_of(parts: &[String]) -> Board {
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) {})"#,
        parts.concat()
    )).unwrap()
}

#[test]
fn two_connectors_of_one_module_stay_together() {
    let module = [[-20.0, -20.0, 20.0, -20.0], [20.0, -20.0, 20.0, 20.0], [20.0, 20.0, -20.0, 20.0], [-20.0, 20.0, -20.0, -20.0]];
    let mut parts = vec![
        socket("Modules:Conn_Left", "J1", "50 50", [-15.0, -12.0], 40, &module),
        socket("Modules:Conn_Right", "J2", "50 50.5 90", [12.0, 15.0], 40, &module),
    ];
    // Without a drawing in common they are only two connectors.
    parts.push(socket("Modules:Conn_Other", "J3", "50 50", [-1.5, 1.5], 10, &[]));
    let mut b = board_of(&parts);
    let roles = Roles::of(&b);
    let best = arrange(&b, roles, &Options::default(), &|_| true).swap_remove(0);
    assert!(best.no_room.is_empty(), "{:?}", best.no_room);
    b.edit("Place", |e| best.apply(e)).unwrap();
    assert_eq!(place(&b, "J1"), place(&b, "J2"));
    assert_ne!(place(&b, "J1").0, place(&b, "J3").0);
    let area = Rect::of(b.shapes.iter().flat_map(|s| match s.geometry {
        ecad_geom::Geometry::Rect { a, b, .. } => [a, b],
        _ => panic!("{:?}", s.geometry),
    }));
    let at = place(&b, "J1").0;
    assert!(area.contains(at - pt(20 * MM, 20 * MM)) && area.contains(at + pt(20 * MM, 20 * MM)), "the module lies over the board");
}

#[test]
fn a_connector_goes_into_its_cage() {
    // Open to the right in its own drawing, which is three quarter turns from where pin 1 of the connector looks.
    let line = |a: f64, b: f64, c: f64, d: f64| {
        format!(r#"(fp_line (start {a} {b}) (end {c} {d}) (stroke (width 0.1) (type solid)) (layer "F.Fab"))"#)
    };
    let pad = |x: f64, y: f64| format!(r#"(pad "" thru_hole circle (at {x} {y}) (size 1.4 1.4) (drill 1) (layers "*.Cu") (net "GND"))"#);
    let cage = format!(
        r#"(footprint "Conn:SFP_Cage" (layer "F.Cu") (at 80 80) (property "Reference" "J5" (at 0 0) (layer "F.SilkS")) {} {})"#,
        [line(-10.0, -8.0, 38.0, -8.0), line(38.0, -8.0, 38.0, 8.0), line(38.0, 8.0, -10.0, 8.0), line(-10.0, 8.0, -10.0, -8.0)].concat(),
        [pad(-6.0, -7.0), pad(-6.0, 7.0), pad(10.0, -7.0), pad(10.0, 7.0), pad(20.0, -7.0), pad(20.0, 7.0)].concat(),
    );
    let mut b = board_of(&[cage, socket("Conn:SFP_1x20", "J6", "80 81", [-4.1, 4.1], 20, &[]), socket("Conn:Header", "J7", "80 79", [-1.5, 1.5], 10, &[])]);
    let roles = Roles::of(&b);
    let best = arrange(&b, roles, &Options::default(), &|_| true).swap_remove(0);
    b.edit("Place", |e| best.apply(e)).unwrap();
    let (cage, inner) = (place(&b, "J5"), place(&b, "J6"));
    assert_eq!(cage.0, inner.0);
    // Pin 1 looks up in the connector's own drawing.
    assert_eq!((inner.1 + 90.0 - cage.1).rem_euclid(360.0), 0.0, "{cage:?} {inner:?}");
}

/// A chip with 10 by 10 balls whose supply comes in at its middle, and six capacitors for it.
fn ball_grid(layers: &str) -> Board {
    let pad = |number: String, x: f64, y: f64, size: f64, net: &str| {
        format!(r#"(pad "{number}" smd rect (at {x} {y}) (size {size} {size}) (layers "F.Cu") (net "{net}"))"#)
    };
    let part = |lib: &str, name: &str, value: &str, at: &str, half: f64, pads: &str| format!(
        r#"(footprint "{lib}" (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS")) (property "Value" "{value}" (at 0 0) (layer "F.Fab"))
        (fp_rect (start -{half} -{half}) (end {half} {half}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {pads})"#
    );
    let balls: String = (0..100).map(|i| {
        let (x, y) = (i % 10, i / 10);
        let net = match ((3..7).contains(&x) && (3..7).contains(&y), (x + y) % 2) {
            (true, 0) => "+1V0".into(),
            (true, _) => "GND".into(),
            _ => format!("S{}", i / 2),
        };
        pad(format!("{}{}", (b'A' + y as u8) as char, x + 1), f64::from(x) * 0.8 - 3.6, f64::from(y) * 0.8 - 3.6, 0.4, &net)
    }).collect();
    let two = [pad("1".into(), -0.5, 0.0, 0.5, "+1V0"), pad("2".into(), 0.5, 0.0, 0.5, "GND")].concat();
    let capacitors: String = (1..7).map(|i| part("Capacitor_SMD:C_0402", &format!("C{i}"), "100n", &format!("{i} 2"), 0.9, &two)).collect();
    let chip = part("Package_BGA:BGA-100", "U1", "FPGA", "20 15", 4.5, &balls);
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) {layers} (2 "B.Cu" signal) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {chip}{capacitors})"#
    )).unwrap()
}

#[test]
fn capacitors_go_under_a_field_of_pins() {
    let count_under = |layers: &str| {
        let mut board = ball_grid(layers);
        let found = arrange(&board, Roles::of(&board), &Options { count: 1, effort: 0.5, ..Options::default() }, &|_| true);
        assert!(found[0].no_room.is_empty());
        board.edit("Place", |e| found[0].apply(e)).unwrap();
        let chip = board.footprints.iter().find(|f| f.reference() == "U1").unwrap();
        assert_eq!(chip.side, ecad_board::Layer::F_CU);
        board.footprints.iter().filter(|f| {
            let d = f.transform.translate - chip.transform.translate;
            f.side != chip.side && d.x.abs() < 4 * MM && d.y.abs() < 4 * MM
        }).count()
    };
    assert_eq!(count_under(r#"(4 "In1.Cu" signal) (6 "In2.Cu" signal)"#), 6);
    // With two layers the tracks from the pins need the room on the back.
    assert_eq!(count_under(""), 0);
}

#[test]
fn a_sensor_keeps_away_from_what_gets_hot() {
    let part = |lib: &str, name: &str, value: &str, at: &str, more: &str, pins: [(&str, &str); 2]| {
        let pads: String = pins.iter().enumerate().map(|(i, (net, function))| format!(
            r#"(pad "{}" smd rect (at {} 0) (size 1 1.5) (layers "F.Cu") (net "{net}") (pinfunction "{function}"))"#, i + 1, i as f64 * 3.0 - 1.5,
        )).collect();
        format!(
            r#"(footprint "{lib}" {more} (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS")) (property "Value" "{value}" (at 0 0) (layer "F.Fab"))
            (fp_rect (start -2.5 -1.5) (end 2.5 1.5) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {pads})"#
        )
    };
    let away = |value: &str, seed: u64| {
        let mut board = Board::parse(format!(
            r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
            (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {} {} {})"#,
            part("Connector_JST:Conn", "J1", "5V", "30 20", "(locked yes)", [("+5V", "+5V"), ("GND", "GND")]),
            part("Resistor_SMD:R_2512", "R1", value, "5 5", "", [("+5V", ""), ("GND", "")]),
            part("Package_TO_SOT_SMD:SOT-23", "U1", "TMP102", "6 6", "", [("+5V", "VCC"), ("GND", "GND")]),
        )).unwrap();
        let found = arrange(&board, Roles::of(&board), &Options { count: 1, seed, ..Options::default() }, &|_| true);
        let why = &found[0].moves.iter().find(|m| m.reference == "U1").unwrap().reason;
        assert_eq!(why.contains("away from R1"), value == "22", "{why}");
        board.edit("Place", |e| found[0].apply(e)).unwrap();
        place(&board, "R1").0.distance(place(&board, "U1").0) / f64::from(MM)
    };
    // 1.1 W, and nothing worth mentioning.
    let (hot, cold) = (away("22", 1), away("100k", 1));
    assert!(hot > 15.0 && hot > 2.0 * cold, "{hot} {cold}");
}

/// A board with parts of two pads in one heap, and whatever else is given.
fn heap(size: (f64, f64), outline: bool, parts: usize, more: &str) -> Board {
    let own: String = (1..=parts).map(|i| {
        let nets = [i, i + 1].map(|n| if n % 5 == 0 { "GND".into() } else { format!("S{n}") });
        let pad = |k: usize| format!(r#"(pad "{}" smd rect (at {} 0) (size 0.8 0.9) (layers "F.Cu") (net "{}"))"#, k + 1, k as f64 * 1.6 - 0.8, nets[k]);
        format!(
            r#"(footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at -20 5) (property "Reference" "R{i}" (at 0 0) (layer "F.Fab")) (property "Value" "1k" (at 0 0) (layer "F.Fab"))
            (fp_rect (start -1.5 -0.75) (end 1.5 0.75) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {}{})"#, pad(0), pad(1),
        )
    }).collect();
    let edge = format!(r#"(gr_rect (start 0 0) (end {} {}) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))"#, size.0, size.1);
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) {} {own}{more})"#,
        if outline { &edge } else { "" }
    )).unwrap()
}

fn placed(mut board: Board) -> (Board, Proposal) {
    let found = arrange(&board, Roles::of(&board), &Options { count: 1, effort: 0.5, ..Options::default() }, &|_| true).remove(0);
    board.edit("Place", |e| found.apply(e)).unwrap();
    (board, found)
}

#[test]
fn parts_go_to_both_sides_if_one_is_too_small() {
    let on_back = |size| {
        let (board, found) = placed(heap(size, true, 24, ""));
        assert!(found.no_room.is_empty(), "{size:?}: {} without room", found.no_room.len());
        board.footprints.iter().filter(|f| f.side == ecad_board::Layer::B_CU).count()
    };
    // They take 108 mm².
    assert!(on_back((11.0, 10.0)) > 4);
    assert_eq!(on_back((20.0, 15.0)), 0);
}

#[test]
fn a_footprint_may_draw_the_whole_board() {
    // Its connector is on the back.
    let module = r#"(footprint "Modules:Card" (locked yes) (layer "F.Cu") (at 15 10) (property "Reference" "U9" (at 0 0) (layer "F.Fab")) (property "Value" "Card" (at 0 0) (layer "F.Fab"))
        (fp_rect (start -15 -10) (end 15 10) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
        (fp_rect (start -12 5) (end 12 9) (stroke (width 0.05) (type solid)) (fill no) (layer "B.CrtYd"))
        (pad "1" smd rect (at -10 7) (size 1 2) (layers "B.Cu") (net "S1")) (pad "2" smd rect (at 10 7) (size 1 2) (layers "B.Cu") (net "S2")))"#;
    let (board, found) = placed(heap((0.0, 0.0), false, 12, module));
    assert!(found.no_room.is_empty(), "{} without room", found.no_room.len());
    assert!(board.footprints.iter().all(|f| f.side == ecad_board::Layer::F_CU));
}

#[test]
fn radio_parts_go_under_their_shield() {
    let pad = |x: f64, y: f64| format!(r#"(pad "1" smd rect (at {x} {y}) (size 1 1) (layers "F.Cu") (net "GND"))"#);
    let along = [-9.0, -4.5, 0.0, 4.5, 9.0];
    let pads: String = along.iter().flat_map(|&v| [pad(v, -9.0), pad(v, 9.0)]).chain(along[1..4].iter().flat_map(|&v| [pad(-9.0, v), pad(9.0, v)])).collect();
    let yard = |half: f64| format!(r#"(fp_rect (start -{half} -{half}) (end {half} {half}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd"))"#);
    let shield = format!(
        r#"(footprint "Own:BMI-20" (layer "F.Cu") (at -20 5) (property "Reference" "J5" (at 0 0) (layer "F.Fab")) (property "Value" "can" (at 0 0) (layer "F.Fab")) {}{}{pads})
        (footprint "Connector_JST:Conn" (layer "F.Cu") (at -20 5) (property "Reference" "J1" (at 0 0) (layer "F.Fab")) (property "Value" "x" (at 0 0) (layer "F.Fab")) {}
        (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "S1")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "GND")))"#,
        yard(9.75), yard(8.25), yard(2.0),
    );
    let (board, found) = placed(heap((40.0, 30.0), true, 12, &shield));
    assert!(found.no_room.is_empty());
    let middle = place(&board, "J5").0;
    let is_under = |name: &str| {
        let d = place(&board, name).0 - middle;
        d.x.abs().max(d.y.abs()) < 8 * MM
    };
    assert!((1..=12).all(|i| is_under(&format!("R{i}"))));
    assert!(!is_under("J1"));
}

#[test]
fn a_round_board_has_its_sockets_at_the_edge() {
    let mut board = new_board();
    let best = arrange(&board, Roles::of(&board), &Options { form: Form::Round, ..Options::default() }, &|_| true).remove(0);
    let outline = best.outline.unwrap();
    assert!(best.no_room.is_empty() && outline.form == Form::Round);
    board.edit("Place", |e| best.apply(e)).unwrap();
    let closed = ecad_shape::closed::board_area(&board, 10_000);
    assert!(closed.is_good && (closed.area.area().abs() / 1e12 / outline.area() - 1.0).abs() < 0.01);
    let (middle, radius) = (state::middle(&outline.bounds), outline.size().0 as f64 / 2e6);
    let f = board.footprints.iter().find(|f| f.reference() == "J1").unwrap();
    // The ends of its front are at the edge or a little inside, and the middle of it is no deeper.
    let from_middle = |x: i32| f.transform.apply(pt(x * MM, 3 * MM)).distance(middle) / 1e6;
    let ends = from_middle(-4).max(from_middle(4));
    assert!(ends <= radius + 0.1 && ends > radius - 1.0, "{ends} of {radius}");
}

#[test]
fn the_smallest_board_is_smaller_and_still_connected() {
    let board = heap((0.0, 0.0), false, 24, "");
    let (roles, compute) = (Roles::of(&board), ecad_compute::Compute::new(Default::default()));
    let options = Options { room: 1.5, ..Options::default() };
    let try_it = |options: &Options, below| {
        smallest(&board, &roles, options, below, &compute, &Default::default(), &|_| Ok(())).unwrap()
    };
    let one_side = try_it(&options, None).unwrap();
    assert_eq!(one_side.left(), 0);
    // The parts take 108 mm².
    let area = one_side.proposal.outline.unwrap().area();
    assert!((108.0..150.0).contains(&area), "{area}");
    let both = try_it(&Options { both_sides: true, ..options.clone() }, Some(area)).unwrap();
    let both = both.proposal.outline.unwrap().area();
    assert!(both < 0.8 * area, "{both}");
    assert!(try_it(&options, Some(100.0)).is_none());
}

#[test]
fn who_stops_early_gets_a_layout_though_parts_have_no_room() {
    let board = heap((0.0, 0.0), false, 24, "");
    let (roles, compute) = (Roles::of(&board), ecad_compute::Compute::new(Default::default()));
    // The parts take 108 mm².
    let options = Options { area: Some(60.0), ..Options::default() };
    let first = arrange(&board, roles.clone(), &options, &|_| true);
    assert!(!first.is_empty() && first.iter().all(|p| !p.no_room.is_empty()));
    let watch = ecad_compute::Watch::default();
    watch.stop();
    let all = crate::place_and_route_from(&board, &roles, &options, first, &compute, &watch, &|_| Ok(()), &mut |_| ()).unwrap();
    assert!(!all.is_empty());
}

#[test]
fn a_smaller_board_with_parts_on_the_back_is_offered_beside_the_others() {
    let board = heap((0.0, 0.0), false, 40, "");
    let (roles, compute) = (Roles::of(&board), ecad_compute::Compute::new(Default::default()));
    let of = |offers_back| {
        let options = Options { offers_back, count: 2, effort: 0.4, ..Options::default() };
        place_and_route(&board, &roles, &options, &compute, &Default::default()).unwrap()
    };
    assert!(of(false).iter().all(|t| t.to_back() == 0));
    let all = of(true);
    let area = |t: &Trial| t.proposal.outline.unwrap().area();
    // The best one has all parts on the front, and one with some on the back comes last.
    assert_eq!(all.iter().filter(|t| t.to_back() > 0).count(), 1);
    let (first, last) = (&all[0], all.last().unwrap());
    assert!(first.to_back() == 0 && last.to_back() > 0 && last.is_good());
    assert!(area(last) <= 0.85 * area(first), "{} {}", area(first), area(last));
}

#[test]
fn only_small_parts_that_nobody_reaches_for_go_to_the_back() {
    let part = |lib: &str, name: &str, x: i32, size: i32, pads: &str| format!(
        r#"(footprint "{lib}" (layer "F.Cu") (at {x} 10) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS")) (property "Value" "" (at 0 0) (layer "F.Fab"))
        (fp_rect (start -{size} -{size}) (end {size} {size}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {pads})"#
    );
    let flat = r#"(pad "1" smd rect (at -0.5 0) (size 0.5 0.5) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 0.5 0) (size 0.5 0.5) (layers "F.Cu") (net "B"))"#;
    let wired = flat.replace("smd rect", "thru_hole circle").replace(r#"(layers "F.Cu")"#, r#"(drill 0.3) (layers "*.Cu")"#);
    let parts = [
        part("Resistor_SMD:R_0603", "R1", 10, 1, flat), part("Resistor_THT:R_Axial", "R2", 20, 1, &wired),
        part("LED_SMD:LED_0603", "D1", 30, 1, flat), part("Button_Switch_SMD:SW", "SW1", 40, 1, flat),
        part("Package_SO:SOIC-8", "U1", 50, 1, flat), part("Package_QFP:LQFP-64", "U2", 60, 5, flat),
    ];
    let board = Board::parse(format!(r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) {})"#, parts.concat())).unwrap();
    let problem = Problem::new(&board, Roles::of(&board), &Options { both_sides: true, ..Options::default() });
    let may: Vec<&str> = problem.parts.iter().filter(|p| p.flip.is_some()).map(|p| p.reference.as_str()).collect();
    assert_eq!(may, ["R1", "U1"]);
}

#[test]
fn says_how_much_larger_a_board_has_to_be() {
    let fit = |w: f64, h: f64| {
        let board = heap((w, h), true, 24, "");
        fit(&board, &Roles::of(&board), &Options::default(), &|_| true).unwrap()
    };
    assert!(fit(20.0, 15.0).is_good());
    let small = fit(8.0, 6.0);
    // 108 mm² on both sides of 48.
    assert!(!small.is_good() && !small.both_sides);
    assert!(small.larger.is_some_and(|l| (1.05..1.8).contains(&l)), "{small:?}");
    assert!(small.text().contains("longer and wider"), "{}", small.text());
}

#[test]
fn names_without_room_get_small_or_go() {
    // Two rows of pads close to each other with long names, and nothing free around them.
    let part = |i: i32, name: &str| format!(
        r#"(footprint "Resistor_SMD:R_0402" (layer "F.Cu") (at {} {}) (property "Reference" "{name}" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15)))) (property "Value" "1k" (at 0 0) (layer "F.Fab"))
        (pad "1" smd rect (at -0.5 0) (size 0.9 0.9) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 0.5 0) (size 0.9 0.9) (layers "F.Cu") (net "B")))"#,
        1.0 + 2.0 * f64::from(i % 5), 0.6 + 1.1 * f64::from(i / 5),
    );
    let of = |parts: i32, size: (f64, f64)| {
        let parts: String = (0..parts).map(|i| part(i, &format!("R{}", 100 + i))).collect();
        let mut board = Board::parse(format!(
            r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
            (gr_rect (start 0 0) (end {} {}) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {parts})"#, size.0, size.1
        )).unwrap();
        let all = board.footprints.iter().map(|f| f.node).collect();
        let found = labels::labels(&board, &all);
        board.edit("Names", |e| labels::apply(&found, e)).unwrap();
        let names = board.footprints.iter().map(|f| f.texts.iter().find(|t| t.field.as_deref() == Some("Reference")).unwrap());
        names.map(|t| (t.visible, t.size.y)).collect::<Vec<_>>()
    };
    assert_eq!(of(1, (20.0, 20.0)), [(true, MM)]);
    let crowded = of(25, (10.0, 5.6));
    assert!(crowded.iter().filter(|n| !n.0).count() > 15, "{crowded:?}");
}

/// The same board with a field for some of its parts.
fn with_fields(board: &Board, fields: &[(&str, &str, &str)]) -> Board {
    let mut text = board.doc.write(Default::default());
    for (part, name, value) in fields {
        let at = text.find(&format!(r#"(property "Reference" "{part}""#)).unwrap();
        text.insert_str(at, &format!(r#"(property "{name}" "{value}" (at 0 0) (layer "F.Fab") (hide yes)) "#));
    }
    Board::parse(text).unwrap()
}

#[test]
fn parts_go_where_a_person_wants_them() {
    let board = with_fields(&new_board(), &[
        ("J1", wish::FIELD, "bottom edge 14"),
        ("J2", wish::FIELD, "left edge"),
        ("U1", wish::FIELD, "right"),
        ("R1", wish::FIELD, "at 12 8 turned 90, back"),
        ("H0", wish::FIELD, "middle"),
    ]);
    for form in [Form::Rectangle, Form::Round] {
        let (mut board, options) = (board.clone(), Options { form, count: 1, room: 3.0, ..Options::default() });
        let best = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
        assert!(best.no_room.is_empty(), "{form:?}");
        let why = &best.moves.iter().find(|m| m.reference == "R1").unwrap().reason;
        assert_eq!(why, "where it is wanted: at 12 8 back turned 90");
        board.edit("Place", |e| best.apply(e)).unwrap();
        assert_eq!(broken(&board), [], "{form:?}");
        let edge = best.outline.unwrap().bounds;
        assert_eq!(place(&board, "R1"), (edge.min + pt(12 * MM, 8 * MM), 90.0));
        let r = board.footprints.iter().find(|f| f.reference() == "R1").unwrap();
        assert_eq!(r.side, ecad_board::Layer::B_CU);
        // Its opening looks down and to the left.
        assert_eq!(place(&board, "J1").1, 0.0);
        assert_eq!(place(&board, "J2").1, 270.0);
        if form == Form::Rectangle {
            assert_eq!(place(&board, "J1").0.x, edge.min.x + 14 * MM);
        }
    }
}

/// Every part says that it is to stay where it is, and all are placed anew.
#[test]
fn parts_stay_where_a_person_keeps_them() {
    let options = Options { count: 1, room: 3.0, ..Options::default() };
    let mut first = with_fields(&new_board(), &[("R1", wish::FIELD, "back turned 90 at 12 8")]);
    let best = arrange(&first, Roles::of(&first), &options, &|_| true).remove(0);
    first.edit("Place", |e| best.apply(e)).unwrap();
    let here = Here::of(&first).unwrap();
    let wishes: Vec<Wish> = first.footprints.iter().map(|f| here.wish(f)).collect();
    let of = |name: &str| wishes[first.footprints.iter().position(|f| f.reference() == name).unwrap()].to_string();
    assert_eq!(of("R1"), "at 12 8 back turned 90");
    assert!(of("J1").contains(" edge "), "{}", of("J1"));
    let mut again = first.clone();
    again.edit("Keep", |e| {
        let all: Vec<_> = e.board().footprints.iter().map(|f| f.node).collect();
        all.iter().zip(&wishes).try_for_each(|(n, w)| e.set_field(*n, wish::FIELD, &w.to_string()))
    }).unwrap();
    assert_eq!(broken(&again), []);
    // Moved away, they find back.
    again.edit("Move", |e| {
        let all: Vec<_> = e.board().footprints.iter().map(|f| f.node).collect();
        all.iter().enumerate().try_for_each(|(i, n)| e.translate(&[*n], pt(i as i32 * MM, MM)))
    }).unwrap();
    let best = arrange(&again, Roles::of(&again), &Options { count: 1, ..Options::default() }, &|_| true).remove(0);
    again.edit("Place", |e| best.apply(e)).unwrap();
    for (a, b) in first.footprints.iter().zip(&again.footprints) {
        let away = a.transform.translate.distance(b.transform.translate);
        assert!(away < 2_000.0 && a.side == b.side, "{}: {} became {}", a.reference(), here.wish(a), here.wish(b));
        assert_eq!(a.transform.rotate.normalized(), b.transform.rotate.normalized(), "{}", a.reference());
    }
}

/// A place that was named exactly counts, also if something is there. Then that is said.
#[test]
fn says_what_is_in_the_way_of_a_named_place() {
    let plain = board();
    let here = Here::of(&plain).unwrap();
    let chip = plain.footprints.iter().find(|f| f.reference() == "U1").unwrap();
    let wish = here.wish(chip).to_string();
    let board = with_fields(&plain, &[("C1", wish::FIELD, &wish)]);
    let node = board.footprints.iter().find(|f| f.reference() == "C1").unwrap().node;
    let options = Options { only: Some(HashSet::from([node])), ..Options::default() };
    let found = arrange(&board, Roles::of(&board), &options, &|_| true);
    assert_eq!(found[0].on_others, [node], "{wish}");
    assert!(found[0].no_room.is_empty());
}

#[test]
fn says_what_is_not_as_wanted() {
    let mut board = with_fields(&board(), &[
        ("J1", wish::FIELD, "left"), ("U1", wish::FIELD, "somewhere"), ("C1", wish::FIELD, "back"), ("C2", wish::FIELD, "at 90 5"),
    ]);
    let texts = |b: &Board| broken(b).into_iter().map(|b| b.text).collect::<Vec<_>>();
    let before = texts(&board);
    assert_eq!(before.len(), 4, "{before:?}");
    let found = arrange(&board, Roles::of(&board), &Options { count: 1, ..Options::default() }, &|_| true);
    board.edit("Place", |e| found[0].apply(e)).unwrap();
    let after = texts(&board);
    let [a, b] = &after[..] else { panic!("{after:?}") };
    assert!(after.iter().any(|t| t.starts_with("The field Placement of U1 says \"somewhere\"")), "{a}");
    assert!(after.iter().any(|t| t.starts_with("C2 is off the board")), "{b}");
}

#[test]
fn tall_parts_keep_out_of_low_places() {
    let area = r#"(zone (net 0) (net_name "") (layer "F.Cu") (name "max 3 mm") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
        (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
        (polygon (pts (xy 0 0) (xy 14 0) (xy 14 20) (xy 0 20))))"#;
    let tall: Vec<String> = (1..=6).map(|i| format!("R{i}")).collect();
    let fields: Vec<(&str, &str, &str)> = tall.iter().map(|r| (r.as_str(), "Height", "8")).collect();
    let board = with_fields(&heap((24.0, 20.0), true, 24, area), &fields);
    let (mut board, found) = placed(board);
    assert!(found.no_room.is_empty());
    let is_low = |b: &Board, name: &str| place(b, name).0.x < 15 * MM;
    assert!(tall.iter().all(|r| !is_low(&board, r)));
    assert!((7..=24).any(|i| is_low(&board, &format!("R{i}"))));
    assert_eq!(broken(&board), []);
    let (node, at) = (node(&board, "R1"), place(&board, "R1").0);
    board.edit("Move", |e| e.translate(&[node], pt(5 * MM - at.x, 0))).unwrap();
    assert_eq!(broken(&board)[0].text, "R1 is 8.0 mm tall, but only 3 mm are free on the front in that area");
}

/// Vias in the pad under a chip lead its heat away. No pins stick out of them, unlike out of other holes.
#[test]
fn vias_under_a_chip_are_no_pins() {
    let area = |layer: &str| format!(
        r#"(zone (net 0) (net_name "") (layer "{layer}") (name "max 1.2 mm") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25)
        (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed)) (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))
        (polygon (pts (xy -5 -5) (xy 60 -5) (xy 60 30) (xy -5 30))))"#
    );
    let chip = |hole: &str, height: &str| {
        let part = format!(
            r#"(footprint "Package_SON:WSON-8" (layer "F.Cu") (at 40 10 30) (property "Reference" "U1" (at 0 0) (layer "F.SilkS")) (property "Height" "{height}" (at 0 0) (layer "F.Fab"))
            (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd"))
            (pad "9" smd rect (at 0 0 30) (size 3 1) (layers "F.Cu") (net "GND")) (pad "9" thru_hole circle (at {hole} 30) (size 0.5 0.5) (drill 0.2) (layers "*.Cu") (net "GND")))"#
        );
        let fields = ["R1", "R2", "R3"].map(|r| (r, "Height", "0.5"));
        broken(&with_fields(&few(&(part + &area("F.Cu") + &area("B.Cu"))), &fields)).into_iter().map(|b| b.text).collect::<Vec<_>>()
    };
    // It is just as tall as there is room.
    assert_eq!(chip("1.2 0", "1.2"), [""; 0]);
    assert_eq!(chip("0 1.2", "1.2"), ["The pins of U1 stick out about 1.5 mm, but only 1.2 mm are free on the back in that area"]);
    assert_eq!(chip("1.2 0", "1.3"), ["U1 is 1.3 mm tall, but only 1.2 mm are free on the front in that area"]);
}

#[test]
fn what_is_too_tall_for_a_side_goes_to_the_other() {
    let folder = std::env::temp_dir().join(format!("ecad-tall-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("b.kicad_pro"), r#"{"text_variables": {"MAX_HEIGHT_FRONT": "2 mm"}}"#).unwrap();
    let text = with_fields(&heap((24.0, 20.0), true, 12, ""), &[("R3", "Height", "5 mm")]).doc.write(Default::default());
    std::fs::write(folder.join("b.kicad_pcb"), text).unwrap();
    let (board, found) = placed(Board::open(&folder.join("b.kicad_pcb")).unwrap());
    let on_back = board.footprints.iter().filter(|f| f.side == ecad_board::Layer::B_CU);
    assert_eq!(on_back.map(|f| f.reference()).collect::<Vec<_>>(), ["R3"]);
    assert_eq!(broken(&board), []);
    let why = &found.moves.iter().find(|m| m.reference == "R3").unwrap().reason;
    assert!(why.starts_with("on the back as the front has room for only 2 mm, near R"), "{why}");
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The parts of a small new board, with some more things on it.
fn few(more: &str) -> Board {
    let part = |name: &str, at: &str, nets: [&str; 2]| format!(
        r#"(footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 -1.5) (layer "F.SilkS"))
        (fp_rect (start -1.5 -0.7) (end 1.5 0.7) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd"))
        (pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu") (net "{}"))
        (pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu") (net "{}")))"#, nets[0], nets[1],
    );
    let text = [part("R1", "10 10", ["A", "B"]), part("R2", "20 10", ["B", "C"]), part("R3", "30 10", ["C", "A"]), more.to_owned()];
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) {})"#,
        text.concat()
    )).unwrap()
}

#[test]
fn a_new_board_ends_near_its_parts() {
    let hole = r#"(footprint "MountingHole:MountingHole_2.2mm_M2" (layer "F.Cu") (at 0 0) (property "Reference" "H1" (at 0 0) (layer "F.Fab"))
        (pad "" np_thru_hole circle (at 0 0) (size 2.2 2.2) (drill 2.2) (layers "*.Cu" "*.Mask")))"#;
    for (more, form, most) in [("", Form::Rectangle, 50.0), ("", Form::Round, 65.0), (hole, Form::Rectangle, 110.0)] {
        let board = few(more);
        let options = Options { form, effort: 0.2, count: 1, ..Options::default() };
        let found = arrange(&board, Roles::of(&board), &options, &|_| true);
        let outline = found[0].outline.unwrap();
        assert!(outline.area() <= most, "{form:?} {} mm²", outline.area());
        let mut done = board.clone();
        done.edit("Place parts", |e| found[0].apply(e)).unwrap();
        // Nothing reaches the edge, and a hole went along with its corner. Around it, room is short.
        let gap = if more.is_empty() { MM / 2 } else { MM / 4 };
        let area = outline.polygon();
        for p in done.footprints.iter().flat_map(|f| &f.pads) {
            let half = i32::max(p.stack.on(Layer::F_CU).size.x, p.stack.on(Layer::F_CU).size.y) / 2 + gap;
            for corner in [pt(-half, -half), pt(half, -half), pt(half, half), pt(-half, half)] {
                let corner = if form == Form::Round { pt(corner.x * 7 / 10, corner.y * 7 / 10) } else { corner };
                assert!(area.contains(p.position + corner), "{form:?} {:?} in {:?}", p.position, outline.bounds);
            }
        }
    }
}

#[test]
fn logos_get_a_free_place() {
    let logo = |name: &str, more: &str| format!(
        r#"(footprint "Symbol:LOGO" (layer "F.Cu") (at 100 100) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS") (hide yes)) {more}
        (fp_circle (center 0 0) (end 1 0) (stroke (width 0.1) (type solid)) (fill no) (layer "F.SilkS")))"#
    );
    let edge = r#"(gr_rect (start 5 5) (end 35 15) (stroke (width 0.05) (type solid)) (fill no) (layer "Edge.Cuts"))"#;
    let wanted = r#"(property "Placement" "at 26 7" (at 0 0) (layer "F.Fab") (hide yes))"#;
    let huge = r#"(footprint "Symbol:LOGO" (layer "F.Cu") (at 100 100) (property "Reference" "LOGO9" (at 0 0) (layer "F.SilkS") (hide yes))
        (fp_circle (center 0 0) (end 9 0) (stroke (width 0.1) (type solid)) (fill no) (layer "F.SilkS")))"#;
    let mut board = few(&[edge, &logo("LOGO1", ""), &logo("LOGO2", ""), &logo("LOGO3", wanted), huge].concat());
    let all = board.footprints.iter().map(|f| f.node).collect();
    let left = place_art(&mut board, &all).unwrap();
    assert_eq!(left, [node(&board, "LOGO9")]);
    assert_eq!(place(&board, "LOGO3").0, pt(31 * MM, 12 * MM));
    assert_eq!(place(&board, "LOGO9").0, pt(100 * MM, 100 * MM));
    assert_eq!(place(&board, "R1").0, pt(10 * MM, 10 * MM));
    let [a, b] = ["LOGO1", "LOGO2"].map(|n| place(&board, n).0);
    // Side by side, on the board and beside the parts.
    assert!((2 * MM..4 * MM).contains(&(a.distance(b) as i32)), "{a:?} {b:?}");
    for at in [a, b] {
        assert!((6 * MM..34 * MM).contains(&at.x) && (6 * MM..14 * MM).contains(&at.y), "{at:?}");
        assert!(["R1", "R2", "R3", "LOGO3"].iter().all(|n| place(&board, n).0.distance(at) > 1.9 * f64::from(MM)), "{at:?}");
    }
}

/// The board with these tracks and vias added: ends, net, and whether they are locked.
fn with_copper(board: &mut Board, tracks: &[(&str, &str, &str, bool)], vias: &[(&str, &str, bool)]) {
    let locked = |is: bool| if is { "(locked yes) " } else { "" };
    board.edit("Tracks", |e| {
        for (a, b, net, lock) in tracks {
            e.add(&format!(r#"(segment (start {a}) (end {b}) (width 0.2) {}(layer "F.Cu") (net "{net}"))"#, locked(*lock)))?;
        }
        for (at, net, lock) in vias {
            e.add(&format!(r#"(via (at {at}) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") {}(net "{net}"))"#, locked(*lock)))?;
        }
        Ok::<_, ecad_board::EditError>(())
    }).unwrap();
}

/// The board with all parts placed, each at its best place.
fn settled() -> Board {
    let mut board = board();
    let best = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    board.edit("Place", |e| best.apply(e)).unwrap();
    board
}

fn pad(b: &Board, name: &str, number: &str) -> String {
    let f = b.footprints.iter().find(|f| f.reference() == name).unwrap();
    let p = f.pads.iter().find(|p| p.number == number).unwrap().position;
    format!("{} {}", f64::from(p.x) / 1e6, f64::from(p.y) / 1e6)
}

#[test]
fn a_locked_way_to_a_via_goes_with_its_part() {
    let mut board = settled();
    let at = pad(&board, "C1", "2");
    let (x, y) = at.split_once(' ').unwrap();
    let via = format!("{x} {}", y.parse::<f64>().unwrap() + 0.6);
    with_copper(&mut board, &[(&at, &via, "GND", true)], &[(&via, "GND", true)]);
    let options = Options { only: Some([node(&board, "C1")].into()), ..Options::default() };
    let mut plan = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
    let nodes = [board.tracks[0].node, board.vias[0].node];
    plan.moves[0].to = plan.moves[0].from + pt(MM, 0);
    let old = old_tracks(&board, &plan);
    assert!(nodes.iter().all(|n| old.contains(n)), "{old:?}");
    // It is still of use while the part stays.
    plan.moves[0].to = plan.moves[0].from;
    plan.moves[0].angle = plan.moves[0].from_angle;
    assert!(old_tracks(&board, &plan).is_empty());
}

#[test]
fn locked_tracks_between_parts_hold_them() {
    let mut board = settled();
    let (a, b) = (pad(&board, "R1", "2"), pad(&board, "D1", "1"));
    with_copper(&mut board, &[(&a, &b, "LED_A", true)], &[]);
    let before = ["R1", "D1"].map(|n| place(&board, n));
    let best = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    let old = old_tracks(&board, &best);
    assert!(old.is_empty(), "{old:?}");
    board.edit("Place", |e| best.apply(e)).unwrap();
    assert_eq!(["R1", "D1"].map(|n| place(&board, n)), before);
    let problem = Problem::new(&board, Roles::of(&board), &Options::default());
    let held: Vec<&str> = problem.parts.iter().filter(|p| p.is_held).map(|p| p.reference.as_str()).collect();
    assert_eq!(held, ["R1", "D1"]);
    // A person who asks for this part in particular gets it moved.
    let only = Options { only: Some([node(&board, "R1")].into()), ..Options::default() };
    let problem = Problem::new(&board, Roles::of(&board), &only);
    assert!(!problem.parts.iter().find(|p| p.reference == "R1").unwrap().is_fixed);
}

#[test]
fn parts_keep_off_locked_copper() {
    let mut board = board();
    // A long locked track across the middle of the board, and nothing else on its net.
    with_copper(&mut board, &[("2 20", "30 8", "OTHER", true)], &[]);
    let best = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    assert!(best.no_room.is_empty());
    board.edit("Place", |e| best.apply(e)).unwrap();
    let track = ecad_shape::Shape::track(board.tracks[0].start, board.tracks[0].end, 200_000);
    let outlines = ecad_shape::item::Outlines::without_rules(&board, 5000);
    for f in board.footprints.iter().filter(|f| f.reference() != "R9") {
        for p in &f.pads {
            let shape = outlines.shape(ecad_rules::Item::Pad(f, p), Layer::F_CU);
            assert!(!shape.touches(&track, 0), "{} lies on the track", f.reference());
        }
    }
}

#[test]
fn loose_tracks_under_a_part_that_moved_are_laid_again() {
    let mut board = settled();
    let options = Options { only: Some([node(&board, "R1")].into()), ..Options::default() };
    let mut plan = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
    let to = pt(20 * MM, 25 * MM);
    with_copper(&mut board, &[("15 24.4", "25 24.4", "TX", false), ("15 28", "25 28", "TX", false)], &[]);
    plan.moves[0].to = to;
    let old = old_tracks(&board, &plan);
    assert_eq!(old, [board.tracks[0].node]);
}

/// Vias that join two areas of ground belong to no part, so they stay where parts of ground move.
#[test]
fn vias_between_areas_stay_when_parts_move() {
    let mut board = settled();
    let areas = r#"(zone (net "GND") (layers "F.Cu" "B.Cu") (polygon (pts (xy 0 0) (xy 60 0) (xy 60 60) (xy 0 60))))"#;
    board.edit("Ground", |e| e.add(areas).map(|_| ())).unwrap();
    let at = pad(&board, "C1", "2");
    let (x, y) = at.split_once(' ').unwrap();
    let out = format!("{x} {}", y.parse::<f64>().unwrap() + 0.6);
    // One in the middle of nowhere, one that is led to the capacitor, one in its pad, and one on another net.
    with_copper(&mut board, &[(&at, &out, "GND", false)], &[("20 25", "GND", false), (&out, "GND", false), (&at, "GND", false), ("22 27", "VCC", false)]);
    let options = Options { only: Some([node(&board, "C1")].into()), ..Options::default() };
    let mut plan = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
    plan.moves[0].to = plan.moves[0].from + pt(MM, 0);
    let vias: Vec<NodeId> = board.vias.iter().map(|v| v.node).collect();
    let old = old_tracks(&board, &plan);
    assert!(!old.contains(&vias[0]) && old.contains(&vias[1]) && old.contains(&vias[2]), "{old:?} {vias:?}");
    // It goes if the part comes to stand on it, also with a pad on the same net.
    let c = board.footprints.iter().find(|f| f.reference() == "C1").unwrap();
    let from = c.pads.iter().find(|p| p.number == "2").unwrap().position;
    (plan.moves[0].to, plan.moves[0].angle) = (plan.moves[0].from + pt(20 * MM - from.x, 25 * MM - from.y), plan.moves[0].from_angle);
    assert!(old_tracks(&board, &plan).contains(&vias[0]));
}

/// The board with these texts printed on the front.
fn with_texts(board: &mut Board, texts: &[(&str, &str)]) {
    board.edit("Texts", |e| {
        for (text, at) in texts {
            e.add(&format!(r#"(gr_text "{text}" (at {at} 0) (layer "F.SilkS") (effects (font (size 0.8 0.8) (thickness 0.12))))"#))?;
        }
        Ok::<_, ecad_board::EditError>(())
    }).unwrap();
}

/// The middle of a text, and the distance from there to a pad.
fn from_text(b: &Board, text: &str, part: &str, number: &str) -> f64 {
    let t = b.texts.iter().find(|t| t.text == text).unwrap();
    let f = b.footprints.iter().find(|f| f.reference() == part).unwrap();
    let p = f.pads.iter().find(|p| p.number == number).unwrap().position;
    f64::from(t.position.x - p.x).hypot(f64::from(t.position.y - p.y)) / 1e6
}

#[test]
fn labels_go_with_the_pins_they_speak_of() {
    let mut board = settled();
    // J1 stands upright at the right edge: its pins 1 to 3 lie below each other.
    let pins = ["1", "2", "3"].map(|n| pad(&board, "J1", n));
    let beside = pins.map(|p| {
        let (x, y) = p.split_once(' ').unwrap();
        format!("{} {y}", x.parse::<f64>().unwrap() - 4.5)
    });
    with_texts(&mut board, &[("TX", &beside[0]), ("GND", &beside[1]), ("3V3", &beside[2]), ("My board rev C", "20 28")]);
    let before = from_text(&board, "TX", "J1", "1");
    let title = board.texts.iter().find(|t| t.text.starts_with("My")).unwrap().position;
    let j1 = node(&board, "J1");
    let options = Options { only: Some([j1].into()), ..Options::default() };
    let mut plan = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
    // To the left edge, the other way round.
    let m = plan.moves.iter_mut().find(|m| m.node == j1).unwrap();
    (m.to, m.angle) = (pt(5 * MM, 24 * MM), ecad_geom::Angle(270.0));
    board.edit("Place", |e| plan.apply(e)).unwrap();
    for (text, own) in [("TX", "1"), ("GND", "2"), ("3V3", "3")] {
        let far = from_text(&board, text, "J1", own);
        assert!(far < before + 2.0, "{text} is {far} mm away");
        for other in ["1", "2", "3"].into_iter().filter(|o| *o != own) {
            assert!(from_text(&board, text, "J1", other) > far, "{text} is nearer to pin {other}");
        }
        let t = board.texts.iter().find(|t| t.text == text).unwrap();
        assert!(t.angle.0 == 0.0 || t.angle.0 == 90.0, "{text} lies at {}", t.angle.0);
    }
    // The title speaks of no part.
    assert_eq!(board.texts.iter().find(|t| t.text.starts_with("My")).unwrap().position, title);
}

#[test]
fn a_title_under_a_part_moves_to_a_free_place() {
    title_under_a_part("F.SilkS");
}

#[test]
fn text_in_copper_goes_from_under_a_part_too() {
    title_under_a_part("F.Cu");
}

fn title_under_a_part(layer: &str) {
    let mut board = settled();
    with_texts(&mut board, &[("Falling water rev 2", "12 26")]);
    if layer != "F.SilkS" {
        let text = board.doc.write(Default::default());
        let at = text.find("gr_text").unwrap();
        let (before, after) = text.split_at(at);
        board = Board::parse(format!("{before}{}", after.replacen("F.SilkS", layer, 1))).unwrap();
        assert_eq!(board.texts[0].layer, Layer::F_CU);
    }
    let r1 = node(&board, "R1");
    let options = Options { only: Some([r1].into()), ..Options::default() };
    let mut plan = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
    plan.moves.iter_mut().find(|m| m.node == r1).unwrap().to = pt(12 * MM, 26 * MM);
    board.edit("Place", |e| plan.apply(e)).unwrap();
    let t = &board.texts[0];
    let room = ecad_shape::item::text(t, &t.text, 5000).bounds();
    let outlines = ecad_shape::item::Outlines::without_rules(&board, 5000);
    for f in &board.footprints {
        for p in &f.pads {
            let pad = outlines.shape(ecad_rules::Item::Pad(f, p), Layer::F_CU).bounds();
            assert!(!pad.touches(&room), "the title lies on {}", f.reference());
        }
    }
    let from = f64::from(t.position.x - 12 * MM).hypot(f64::from(t.position.y - 26 * MM)) / 1e6;
    assert!((0.5..8.0).contains(&from), "{from}");
}

#[test]
fn a_part_that_stands_out_over_the_edge_stays() {
    // Its left third is off the board, as with the antenna of a radio module.
    let body = r#"(fp_rect (start -9 -4) (end 5 4) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))"#;
    let name = r#"(property "Reference" "U1""#;
    let text = settled().doc.write(Default::default());
    assert!(text.contains(name));
    let mut board = Board::parse(text.replace(name, &format!("{body}{name}"))).unwrap();
    let u1 = node(&board, "U1");
    let (from, angle) = place(&board, "U1");
    board.edit("Out", |e| {
        e.rotate(&[u1], from, ecad_geom::Angle(-angle))?;
        e.translate(&[u1], pt(6 * MM - from.x, 0))
    }).unwrap();
    let at = place(&board, "U1");
    let best = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    board.edit("Place", |e| best.apply(e)).unwrap();
    assert_eq!(place(&board, "U1"), at);
    let all = Options { move_connectors: true, ..Options::default() };
    let problem = Problem::new(&board, Roles::of(&board), &all);
    assert!(!problem.parts.iter().find(|p| p.reference == "U1").unwrap().is_fixed);
}

#[test]
fn parts_stay_on_the_front_while_they_fit() {
    let text = board().doc.write(Default::default());
    let on_back = |edge: &str| {
        let board = Board::parse(text.replace("(end 40 30)", edge)).unwrap();
        let options = Options { move_connectors: true, ..Options::default() };
        let found = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
        (found.moves.iter().filter(|m| m.flips).count(), found.no_room.len())
    };
    assert_eq!(on_back("(end 40 30)"), (0, 0));
    assert_eq!(on_back("(end 14 13)"), (0, 0));
}

#[test]
fn only_sockets_come_near_the_edge() {
    // As many parts as fit well, on a board that somebody drew.
    let (board, _) = placed(heap((20.0, 15.0), true, 20, ""));
    let inside = Rect { min: pt(0, 0), max: pt(20 * MM, 15 * MM) }.grown(-9 * MM / 10);
    for f in &board.footprints {
        let body = labels::body(f)[0];
        assert!(inside.contains(body.min) && inside.contains(body.max), "{}: {body:?}", f.reference());
    }
    // Where they do not fit otherwise, they go there all the same.
    let (_, found) = placed(heap((12.0, 9.5), true, 20, ""));
    assert!(found.no_room.is_empty());
}

#[test]
fn channels_with_knobs_all_look_the_same_way() {
    let board = channels();
    let problem = Problem::new(&board, Roles::of(&board), &Options::default());
    assert!(problem.alike.teams.iter().any(|t| t.is_panel));
    for seed in 1..=4 {
        let options = Options { count: 1, effort: 0.2, seed, ..Options::default() };
        let best = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
        let angle = |name: &str| best.moves.iter().find(|m| m.reference == name).unwrap().angle.0;
        assert_eq!((angle("RV2"), angle("RV2")), (angle("RV4"), angle("RV6")), "seed {seed}");
    }
}

#[test]
fn a_review_tells_good_places_from_bad_ones() {
    use review::{Habit, review};
    let mut board = board();
    let best = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    board.edit("Place", |e| best.apply(e)).unwrap();
    let good = review(&board, Roles::of(&board));
    // Ten parts on 40 x 30 mm: how empty the board is does not count here.
    let placed = review::Review { checks: good.checks.iter().filter(|c| c.habit != Habit::Size).cloned().collect() };
    assert!(placed.points() > 9.0, "{good:#?}");
    // A capacitor far away from its pin, at the edge.
    let c1 = node(&board, "C1");
    let from = place(&board, "C1").0;
    let far = pt(if place(&board, "U1").0.x > 20 * MM { 1 } else { 39 } * MM, 29 * MM + MM / 2);
    board.edit("Move", |e| e.translate(&[c1], far - from)).unwrap();
    let c2 = node(&board, "C2");
    let at_c1 = far + pt(MM / 2, 0) - place(&board, "C2").0;
    board.edit("Move", |e| e.translate(&[c2], at_c1)).unwrap();
    let bad = review(&board, Roles::of(&board));
    assert!(bad.points() < good.points() - 1.0, "{} {}", bad.points(), good.points());
    for habit in [Habit::Fits, Habit::Helpers, Habit::EdgeRoom] {
        let c = bad.of(habit).unwrap();
        assert!(c.remarks.iter().any(|r| r.parts.contains(&c1) || r.parts.contains(&c2)), "{habit:?} {c:?}");
        assert!(c.good < good.of(habit).unwrap().good, "{habit:?}");
    }
}

/// A battery socket `J1`, a test point `TP1` on ground, a button and a header, all with room around them.
fn sockets(more: &str) -> Board {
    let body = |w: f64, h: f64| format!(r#"(fp_rect (start -{w} -{h}) (end {w} {h}) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))"#);
    let hole = |number: &str, x: f64, net: &str| format!(r#"(pad "{number}" thru_hole circle (at {x} 0) (size 1.4 1.4) (drill 0.8) (layers "*.Cu" "*.Mask") (net "{net}"))"#);
    let part = |name: &str, lib: &str, value: &str, at: &str, inside: String| format!(
        r#"(footprint "{lib}" (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 -5 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
        (property "Value" "{value}" (at 0 0 0) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15)))) {inside})"#);
    let all = [
        part("J1", "Connector_JST:JST_PH_B2B-PH-K_1x02_P2.00mm_Vertical", "18650 Li-ion", "10 10", body(3.0, 2.0) + &hole("1", -1.0, "+BATT") + &hole("2", 1.0, "BAT_N")),
        part("J2", "Connector_PinHeader_2.54mm:PinHeader_1x04_P2.54mm_Vertical", "Conn_01x04", "30 10",
            body(5.2, 1.3) + &hole("1", -3.81, "/MCU/U0TXD") + &hole("2", -1.27, "/MCU/U0RXD") + &hole("3", 1.27, "+3V3") + &hole("4", 3.81, "GND")),
        part("TP1", "TestPoint:TestPoint_Pad_D1.5mm", "TestPoint", "20 25", r#"(pad "1" smd circle (at 0 0) (size 1.5 1.5) (layers "F.Cu") (net "GND"))"#.into()),
        part("SW1", "Button_Switch_SMD:SW_SPST_TL3342", "SW_Push", "35 25", body(3.0, 3.0) + &hole("1", -3.0, "CHIP_PU") + &hole("2", 3.0, "GND")),
        part("R1", "Resistor_SMD:R_0603", "10k", "10 25", hole("1", -1.0, "CHIP_PU") + &hole("2", 1.0, "+3V3")),
    ];
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 45 35) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {} {more})"#, all.concat()
    )).unwrap()
}

fn print_words(board: &mut Board) {
    let roles = Roles::of(board);
    let all = signs::signs(board, &roles);
    board.edit("Words", |e| signs::print(e, &roles, &all).map(|_| ())).unwrap();
}

#[test]
fn a_new_board_says_what_to_connect_where() {
    let mut board = sockets("");
    print_words(&mut board);
    let mut words: Vec<&str> = board.texts.iter().map(|t| t.text.as_str()).collect();
    words.sort_unstable();
    assert_eq!(words, ["+", "-", "3V3", "BAT", "GND", "GND", "RESET", "RX", "TX"]);
    // Each stands at its own pin.
    for (word, part, own, other) in [("+", "J1", "1", "2"), ("-", "J1", "2", "1"), ("TX", "J2", "1", "2"), ("RX", "J2", "2", "1"), ("RX", "J2", "2", "3"), ("3V3", "J2", "3", "4")] {
        assert!(from_text(&board, word, part, own) < from_text(&board, word, part, other), "{word} is nearer to pin {other}");
    }
    let roles = Roles::of(&board);
    assert_eq!(signs::strays(&board, &roles), []);
    // What is there already is not printed twice.
    assert_eq!(signs::signs(&board, &roles).iter().filter(|s| !s.pins.is_empty()).count(), 0);
}

#[test]
fn a_battery_behind_a_fuse_has_one_plus_and_one_minus() {
    // The net at the plug has no name of its own, only the one behind the fuse.
    let part = |name: &str, lib: &str, value: &str, at: &str, nets: [&str; 2]| format!(
        r#"(footprint "{lib}" (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 -5 0) (layer "F.SilkS")) (property "Value" "{value}" (at 0 0 0) (layer "F.Fab"))
        (pad "1" smd circle (at -1 0) (size 1.2 1.2) (layers "F.Cu") (net "{}")) (pad "2" smd circle (at 1 0) (size 1.2 1.2) (layers "F.Cu") (net "{}")))"#, nets[0], nets[1]);
    let more = part("J9", "Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical", "Conn_01x02", "10 17", ["Net-(J9-Pin_1)", "GND"])
        + &part("F1", "Fuse:Fuse_0603", "500mA", "16 17", ["Net-(J9-Pin_1)", "+BATT"]);
    let board = sockets(&more);
    let j9 = board.footprints.iter().find(|f| f.reference() == "J9").unwrap();
    let all = signs::signs(&board, &Roles::of(&board));
    let mut pins: Vec<(&str, &str)> = all.iter().find(|s| s.part == j9.node).unwrap().pins.iter()
        .map(|(pad, word)| (j9.pads.iter().find(|p| p.node == *pad).unwrap().number.as_str(), word.as_str())).collect();
    pins.sort_unstable();
    assert_eq!(pins, [("1", "+"), ("2", "-")]);
    // With its signs printed, nothing is missing, even if they are nearer to a lamp than to the plug.
    let lamp = part("D9", "LED_SMD:LED_0603", "RED", "10 21", ["+3V3", "GND"]);
    let mut board = sockets(&(more.clone() + &lamp));
    with_texts(&mut board, &[("+", "9 19.2"), ("-", "11 19.2")]);
    let roles = Roles::of(&board);
    assert!(signs::signs(&board, &roles).iter().all(|s| s.part != node(&board, "J9")));
    assert_eq!((signs::half_marked(&board, &roles), signs::strays(&board, &roles)), (vec![], vec![]));
    // Two minuses at such a plug are a mistake.
    let mut board = sockets(&more);
    with_texts(&mut board, &[("-", "9 18.8"), ("-", "11 18.8")]);
    let found = signs::strays(&board, &Roles::of(&board));
    assert_eq!(found.iter().map(|s| (s.word.as_str(), s.is_sign, s.at[0] == node(&board, "J9"))).collect::<Vec<_>>(), [("-", true, true)]);
}

#[test]
fn a_lamp_under_a_module_has_its_word() {
    let part = |name: &str, lib: &str, at: &str, half: f64, pads: &str| format!(
        r#"(footprint "{lib}" (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 0 0) (layer "F.Fab")) (property "Value" "X" (at 0 0 0) (layer "F.Fab"))
        (fp_rect (start -{half} -{half}) (end {half} {half}) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab")) {pads})"#);
    let pad = |number: &str, x: f64, y: f64, net: &str| format!(r#"(pad "{number}" smd circle (at {x} {y}) (size 0.8 0.8) (layers "F.Cu") (net "{net}"))"#);
    // The module is held by pins in its corners.
    let lamp = part("D9", "LED_SMD:LED_0603", "70 20", 0.8, &(pad("1", -0.8, 0.0, "GND") + &pad("2", 0.8, 0.0, "READY")));
    let module = part("J9", "Connector:Module_Socket", "70 20", 12.0, &(pad("1", -11.0, -11.0, "GND") + &pad("2", 11.0, 11.0, "+3V3")));
    let text = sockets(&(lamp + &module)).doc.write(Default::default()).replace("(end 45 35)", "(end 90 40)");
    let mut board = Board::parse(text).unwrap();
    print_words(&mut board);
    assert!(board.texts.iter().any(|t| t.text == "READY"), "{:?}", board.texts.iter().map(|t| &t.text).collect::<Vec<_>>());
}

#[test]
fn words_of_a_terminal_stand_outside_it_though_a_button_is_near() {
    let part = |name: &str, lib: &str, at: &str, yard: [f64; 4], pads: &str| {
        let [left, top, right, bottom] = yard;
        format!(r#"(footprint "{lib}" (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 0 0) (layer "F.Fab")) (property "Value" "X" (at 0 0 0) (layer "F.Fab"))
        (fp_rect (start {left} {top}) (end {right} {bottom}) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab")) {pads})"#)
    };
    let pad = |number: &str, x: f64, y: f64, net: &str| format!(r#"(pad "{number}" smd rect (at {x} {y}) (size 1.8 1.2) (layers "F.Cu") (net "{net}"))"#);
    let pins = pad("1", 0.0, 0.0, "+5V") + &pad("2", 3.5, 0.0, "/SIG") + &pad("3", 7.0, 0.0, "GND");
    // The terminal opens to the lower edge of the board, and the pads of the button are nearer to its words than its pins.
    let terminal = part("J9", "TerminalBlock:Block_1x03", "66 34.5", [-1.75, -3.1, 8.75, 5.4], &pins);
    let pads = [(-3.5, "GND"), (3.5, "/RESET")].map(|(x, net)| pad("1", x, 2.0, net) + &pad("2", x, -2.0, net)).concat();
    let button = part("SW9", "Button_Switch_SMD:SW_Push", "69.5 27", [-3.0, -2.6, 3.0, 2.6], &pads);
    let text = sockets(&(terminal + &button)).doc.write(Default::default()).replace("(end 45 35)", "(end 90 40)");
    let mut board = Board::parse(text).unwrap();
    print_words(&mut board);
    for word in ["5V", "SIG"] {
        let own = board.texts.iter().find(|t| t.text == word).unwrap_or_else(|| panic!("no {word}"));
        assert!(own.position.y < 31_400_000, "{word} at {:?}", own.position);
    }
    assert_eq!(crate::signs::strays(&board, &ecad_roles::Roles::of(&board)), []);
}

#[test]
fn a_plus_without_its_minus_is_seen_and_completed() {
    let mut board = sockets("");
    assert_eq!(signs::half_marked(&board, &Roles::of(&board)), []);
    print_words(&mut board);
    let roles = Roles::of(&board);
    assert_eq!(signs::half_marked(&board, &roles), []);
    let minus = board.texts.iter().find(|t| t.text == "-").unwrap().node;
    board.edit("Delete", |e| e.delete(&[minus])).unwrap();
    let found = signs::half_marked(&board, &roles);
    assert_eq!(found.iter().map(|s| (s.part, s.pins[0].1.as_str())).collect::<Vec<_>>(), [(node(&board, "J1"), "-")]);
    board.edit("Words", |e| signs::print(e, &roles, &found).map(|_| ())).unwrap();
    assert_eq!(signs::half_marked(&board, &roles), []);
    assert!(from_text(&board, "-", "J1", "2") < from_text(&board, "-", "J1", "1"));
}

#[test]
fn a_plus_and_a_minus_stand_upright_at_their_pins_and_not_under_a_part() {
    // A large chip right beside the battery.
    let near = r#"(footprint "Package_SO:SOIC-8" (layer "F.Cu") (at 17 10) (property "Reference" "U9" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
        (fp_rect (start -3.5 -9) (end 3.5 9) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))
        (pad "1" smd rect (at -3 -8) (size 1 1) (layers "F.Cu") (net "GND")))"#;
    let mut board = sockets(near);
    print_words(&mut board);
    for (word, pin) in [("+", "1"), ("-", "2")] {
        let t = board.texts.iter().find(|t| t.text == word).unwrap();
        assert!(!(13.5e6..20.5e6).contains(&f64::from(t.position.x)), "{word} is under the chip");
        assert_eq!(t.angle.0.rem_euclid(180.0), 0.0);
        assert!(from_text(&board, word, "J1", pin) < 4.5);
    }
}

#[test]
fn nothing_is_printed_where_the_schematic_says_nothing() {
    let named = sockets("").doc.write(Default::default());
    let plain = named.replace("+BATT", "Net-(J1-Pin_1)").replace("BAT_N", "Net-(J1-Pin_2)").replace("18650 Li-ion", "Conn_01x02");
    let board = Board::parse(plain).unwrap();
    let j1 = node(&board, "J1");
    assert!(signs::signs(&board, &Roles::of(&board)).iter().all(|s| s.part != j1));
}

#[test]
fn a_plug_that_prints_its_own_value_is_not_labelled_again() {
    let title = |layer: &str| {
        let plug = format!(r#"(footprint "Connector_JST:JST_SH" (layer "F.Cu") (at 10 17) (property "Reference" "J9" (at 0 -5 0) (layer "F.Fab")) (property "Value" "USB5" (at 0 3 0) (layer "{layer}"))
            (pad "1" smd circle (at -1 0) (size 1.2 1.2) (layers "F.Cu") (net "Net-(J9-Pin_1)")) (pad "2" smd circle (at 1 0) (size 1.2 1.2) (layers "F.Cu") (net "Net-(J9-Pin_2)")))"#);
        let board = sockets(&plug);
        let j9 = node(&board, "J9");
        signs::signs(&board, &Roles::of(&board)).into_iter().find(|s| s.part == j9).and_then(|s| s.title)
    };
    assert_eq!(title("F.Fab").as_deref(), Some("USB5"));
    assert_eq!(title("F.SilkS"), None);
}

#[test]
fn pins_on_the_other_side_of_the_board_are_not_meant() {
    let below = r#"(footprint "Connector:Card" (layer "B.Cu") (at 9 14.5) (property "Reference" "J7" (at 0 0 0) (layer "B.Fab")) (property "Value" "X" (at 0 0 0) (layer "B.Fab"))
        (pad "1" smd rect (at 0 0) (size 1 1) (layers "B.Cu") (net "GND")) (pad "2" smd rect (at 9 0) (size 1 1) (layers "B.Cu") (net "BAT_N")))"#;
    let mut board = sockets(below);
    with_texts(&mut board, &[("+", "9 14"), ("-", "11 14")]);
    assert_eq!(signs::strays(&board, &Roles::of(&board)), []);
}

#[test]
fn a_plus_beside_a_ground_test_point_is_a_mistake() {
    let mut board = sockets("");
    // Two millimetres from the test point, six from the battery.
    board.edit("Move", |e| e.translate(&[node(&sockets(""), "TP1")], pt(-10 * MM, -8 * MM))).unwrap();
    with_texts(&mut board, &[("+", "10 15.5"), ("-", "11 12.6")]);
    let found = signs::strays(&board, &Roles::of(&board));
    assert_eq!(found.iter().map(|s| (s.word.as_str(), s.is_sign)).collect::<Vec<_>>(), [("+", true)]);
    assert_eq!(found[0].means.map(|m| m[0]), Some(node(&board, "J1")));
    let mut is_good = false;
    board.edit("Move", |e| {
        is_good = signs::straighten(e, &found[0])?;
        Ok(())
    }).unwrap();
    assert!(is_good);
    assert_eq!(signs::strays(&board, &Roles::of(&board)), []);
    assert!(from_text(&board, "+", "J1", "1") < from_text(&board, "+", "J1", "2"));
}

#[test]
fn a_plus_at_a_test_point_of_the_same_battery_is_right() {
    // The test point is nearer to the plus than the plug of the battery, and a solar plug below has a plus of its own.
    let part = |name: &str, lib: &str, value: &str, at: &str, pads: &str| format!(
        r#"(footprint "{lib}" (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 -5 0) (layer "F.SilkS")) (property "Value" "{value}" (at 0 0 0) (layer "F.Fab")) {pads})"#);
    let pad = |number: &str, x: f64, net: &str| format!(r#"(pad "{number}" smd circle (at {x} 0) (size 1.5 1.5) (layers "F.Cu") (net "{net}"))"#);
    let more = |net: &str| part("TP2", "TestPoint:TestPoint_Pad_D1.5mm", "TestPoint", "4 10", &pad("1", 0.0, net))
        + &part("J3", "Connector_JST:JST_PH_B2B-PH-K_1x02_P2.00mm_Vertical", "PANEL 6V", "10 15", &(pad("1", -1.0, "PANEL") + &pad("2", 1.0, "GND")));
    let strays = |net: &str| {
        let mut board = sockets(&more(net));
        with_texts(&mut board, &[("+", "5.5 10")]);
        signs::strays(&board, &Roles::of(&board)).len()
    };
    assert_eq!(strays("+BATT"), 0);
    // At the ground it is wrong all the same.
    assert_eq!(strays("GND"), 1);
}

#[test]
fn a_plus_is_left_out_sooner_than_at_the_wrong_pin() {
    let mut board = sockets("");
    with_texts(&mut board, &[("+", "9 13"), ("-", "11 13")]);
    let before = board.clone();
    // Test points on ground all around the battery's plus leave no place that is clear.
    let ring = (0..12).map(|i| {
        let a = f64::from(i) * std::f64::consts::PI / 6.0;
        format!(r#"(footprint "TestPoint:TestPoint_Pad_D1.0mm" (layer "F.Cu") (at {:.2} {:.2}) (property "Reference" "TP{}" (at 0 0 0) (layer "F.Fab"))
            (pad "1" smd circle (at 0 0) (size 1 1) (layers "F.Cu") (net "GND")))"#, 29.0 + 1.6 * a.cos(), 24.0 + 1.6 * a.sin(), 10 + i)
    });
    let ring: Vec<String> = ring.collect();
    board.edit("Ring", |e| ring.iter().try_for_each(|r| e.add(r).map(|_| ()))).unwrap();
    let j1 = node(&board, "J1");
    let options = Options { only: Some([j1].into()), ..Options::default() };
    let mut plan = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
    let m = plan.moves.iter_mut().find(|m| m.node == j1).unwrap();
    (m.to, m.angle) = (pt(30 * MM, 24 * MM), ecad_geom::Angle(0.0));
    board.edit("Place", |e| plan.apply(e)).unwrap();
    assert_eq!(crate::left_out(&before, &board), [("+".to_owned(), "J1".to_owned())]);
}

#[test]
fn channels_from_one_page_get_their_own_numbers() {
    // The value of the socket is that of the page, so all of them say the same.
    let titles = |pages: [&str; 2]| {
        let parts = pages.iter().enumerate().map(|(i, page)| format!(
            r#"(footprint "Connector_PinHeader_2.54mm:PinHeader_1x02_P2.54mm_Vertical" (layer "F.Cu") (at {x} 10) (sheetname "{page}") (property "Reference" "J{n}" (at 0 -5 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
            (property "Value" "CH1" (at 0 0 0) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))
            (pad "1" thru_hole circle (at 0 0) (size 1.4 1.4) (drill 0.8) (layers "*.Cu") (net "Net-(J{n}-Pin_1)")) (pad "2" thru_hole circle (at 2.54 0) (size 1.4 1.4) (drill 0.8) (layers "*.Cu") (net "Net-(J{n}-Pin_2)")))"#,
            x = 10 + 15 * i, n = 7 + i));
        let board = Board::parse(format!(
            r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
            (gr_rect (start 0 0) (end 45 35) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {})"#, parts.collect::<String>()
        )).unwrap();
        signs::signs(&board, &Roles::of(&board)).into_iter().filter_map(|s| s.title).collect::<Vec<_>>()
    };
    assert_eq!(titles(["/CH1/", "/CH2/"]), ["CH1", "CH2"]);
    // Better no number than a wrong one.
    assert_eq!(titles(["/Left/", "/Right/"]), Vec::<String>::new());
}

#[test]
fn the_name_of_a_large_part_stays_with_it() {
    // Print all around leaves no room beside the socket, but there is some past its end, on the pads of J2.
    let pads: String = (0..5).map(|i| format!(r#"(pad "{i}" thru_hole circle (at 0 {}) (size 1.8 1.8) (drill 1) (layers "*.Cu" "*.Mask"))"#, 2 * i)).collect();
    let bar = |x: f64, y: f64, to_x: f64, to_y: f64| format!(r#"(fp_line (start {x} {y}) (end {to_x} {to_y}) (stroke (width 7) (type solid)) (layer "F.SilkS"))"#);
    let print = [bar(14.0, 5.0, 75.0, 5.0), bar(14.0, 30.0, 75.0, 30.0), bar(8.5, 3.0, 8.5, 34.0), bar(77.0, 3.0, 77.0, 34.0)].concat();
    let board = Board::parse(format!(r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 100 50) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
        (footprint "a:Socket" (layer "F.Cu") (at 60 25)
            (property "Reference" "J1" (at 0 30 0) (layer "F.SilkS") (effects (font (size 2 2) (thickness 0.3))))
            (fp_rect (start -30 -8) (end 30 8) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))
            (fp_rect (start -30 -8) (end 30 8) (stroke (width 0.1) (type solid)) (fill no) (layer "F.SilkS")))
        (footprint "a:Pins" (layer "F.Cu") (at 17 8) {pads} {print}
            (property "Reference" "J2" (at 0 0 0) (layer "F.Fab") (effects (font (size 1 1) (thickness 0.15))))))"#)).unwrap();
    let j1 = board.footprints[0].node;
    let l = labels::labels(&board, &[j1].into()).remove(0);
    let own = labels::body(&board.footprints[0])[0];
    assert!(!l.hide && labels::gap(&own, &Rect::of([l.to])) < 9.0, "{l:?}");
}

/// Resistors on the back of a chip with a field of pins, between two of its signals each.
#[test]
fn parts_on_the_back_leave_room_for_vias() {
    let resistor = |i: usize, a: usize, b: usize| {
        let pad = |k: usize, net: usize| format!(r#"(pad "{}" smd rect (at {} 0) (size 0.54 0.64) (layers "B.Cu") (net "S{net}"))"#, k + 1, k as f64 * 1.02 - 0.51);
        format!(
            r#"(footprint "Resistor_SMD:R_0402" (layer "B.Cu") (at {i} 5) (property "Reference" "R{i}" (at 0 0) (layer "B.SilkS")) (property "Value" "100" (at 0 0) (layer "B.Fab"))
            (fp_rect (start -0.93 -0.47) (end 0.93 0.47) (stroke (width 0.05) (type solid)) (fill no) (layer "B.CrtYd")) {}{})"#, pad(0, a), pad(1, b),
        )
    };
    let text = ball_grid(r#"(4 "In1.Cu" signal) (6 "In2.Cu" signal)"#).doc.write(Default::default());
    let more = [resistor(1, 0, 1), resistor(2, 5, 10), resistor(3, 9, 14)].concat();
    let (board, found) = placed(Board::parse(format!("{}{more})", text.trim_end().strip_suffix(')').unwrap())).unwrap());
    assert!(found.no_room.is_empty());
    let chip = board.footprints.iter().find(|f| f.reference() == "U1").unwrap();
    for f in board.footprints.iter().filter(|f| f.reference().starts_with('R')) {
        for p in &f.pads {
            // Half of both pads is not nearly enough if a via is to be between them.
            let near = chip.pads.iter().filter(|q| q.net == p.net).map(|q| q.position.distance(p.position) / 1e6).fold(f64::INFINITY, f64::min);
            assert!((0.7..3.0).contains(&near), "{} {}: {near}", f.reference(), p.number);
        }
    }
}

#[test]
fn a_new_board_ends_below_an_antenna() {
    // The first 6 mm of the module are its antenna. Areas of footprints are drawn where they are on the board.
    let name = r#"(property "Reference" "U1""#;
    let area = r#"(zone (net 0) (net_name "") (layers "F.Cu" "B.Cu") (hatch edge 0.5) (keepout (tracks not_allowed) (vias not_allowed) (pads not_allowed) (copperpour not_allowed) (footprints allowed))
        (polygon (pts (xy 51 -5) (xy 69 -5) (xy 69 1) (xy 51 1))))"#;
    let text = new_board().doc.write(Default::default());
    let at = text.find(name).unwrap();
    let mut board = Board::parse(format!("{}{area}{}", &text[..at], &text[at..])).unwrap();
    let best = arrange(&board, Roles::of(&board), &Options::default(), &|_| true).remove(0);
    assert!(best.no_room.is_empty());
    let edge = best.outline.as_ref().unwrap().bounds;
    board.edit("Place", |e| best.apply(e)).unwrap();
    let u1 = board.footprints.iter().find(|f| f.reference() == "U1").unwrap();
    let outside = |y: i32| {
        let p = u1.transform.apply(pt(0, y * MM));
        (edge.min.x - p.x).max(p.x - edge.max.x).max(edge.min.y - p.y).max(p.y - edge.max.y)
    };
    assert!((5 * MM..=6 * MM + MM / 4).contains(&outside(-15)), "{} of the antenna is over the edge", outside(-15));
    for p in &u1.pads {
        assert!(edge.grown(-MM / 4).contains(p.position), "a pad is over the edge");
    }
    // It counts as at the edge once the outline is drawn.
    let review = review::review(&board, Roles::of(&board));
    assert!(review.of(review::Habit::Openings).unwrap().remarks.is_empty());
}

#[test]
fn words_of_two_buttons_are_not_mixed_up() {
    // The way of the word beside the second button is nearly as near to the first.
    let button = |name: &str, x: i32, net: &str| format!(
        r#"(footprint "Button_Switch_SMD:SW_SPST_TL3342" (layer "F.Cu") (at {x} 10) (property "Reference" "{name}" (at 0 0 0) (layer "F.Fab")) (property "Value" "SW_Push" (at 0 0 0) (layer "F.Fab"))
        (fp_rect (start -3 -3) (end 3 3) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))
        (pad "1" smd rect (at -3 0) (size 1 1) (layers "F.Cu") (net "{net}")) (pad "2" smd rect (at 3 0) (size 1 1) (layers "F.Cu") (net "GND")))"#);
    let pull = |name: &str, x: i32, net: &str| format!(
        r#"(footprint "Resistor_SMD:R_0603" (layer "F.Cu") (at {x} 2) (property "Reference" "{name}" (at 0 0 0) (layer "F.Fab")) (property "Value" "10k" (at 0 0 0) (layer "F.Fab"))
        (pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu") (net "{net}")) (pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu") (net "+3V3")))"#);
    let mut board = Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 40 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {}{}{}{})"#, pull("R1", 10, "CHIP_PU"), pull("R2", 21, "BOOT"), button("SW1", 10, "CHIP_PU"), button("SW2", 21, "BOOT")
    )).unwrap();
    print_words(&mut board);
    let far = |word: &str, x: i32| {
        let t = board.texts.iter().find(|t| t.text == word).unwrap();
        let ink = ecad_shape::item::text(t, &t.text, 10_000).bounds();
        let d = |a: i32, b: i32, lo: i32, hi: i32| f64::from((lo - b).max(a - hi).max(0));
        d(ink.min.x, ink.max.x, (x - 3) * MM, (x + 3) * MM).hypot(d(ink.min.y, ink.max.y, 7 * MM, 13 * MM)) / 1e6
    };
    assert!(far("RESET", 21) > 2.0 * far("RESET", 10), "{} {}", far("RESET", 21), far("RESET", 10));
    assert!(far("BOOT", 10) > 2.0 * far("BOOT", 21), "{} {}", far("BOOT", 10), far("BOOT", 21));
}

#[test]
fn every_lamp_of_a_new_board_says_what_it_shows() {
    let lamp = |i: usize, net: &str| format!(
        r#"(footprint "LED_SMD:LED_0603" (layer "F.Cu") (at -20 5) (property "Reference" "D{i}" (at 0 -1.5 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15)))) (property "Value" "red" (at 0 0 0) (layer "F.Fab"))
        (fp_rect (start -1.5 -0.75) (end 1.5 0.75) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd"))
        (pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu") (net "{net}") (pinfunction "K")) (pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu") (net "+3V3") (pinfunction "A")))"#);
    // The chip that switches them.
    let pads: String = ["CHRG", "STDBY", "STATUS", "GND", "+3V3"].iter().enumerate()
        .map(|(i, n)| format!(r#"(pad "{}" smd rect (at {} 0) (size 0.6 1.2) (layers "F.Cu") (net "{n}") (pinfunction "{n}"))"#, i + 1, i as f64 - 2.0)).collect();
    let chip = format!(r#"(footprint "Package_SO:SOIC" (layer "F.Cu") (at -20 5) (property "Reference" "U1" (at 0 0) (layer "F.Fab")) (property "Value" "x" (at 0 0) (layer "F.Fab"))
        (fp_rect (start -3 -1.5) (end 3 1.5) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {pads})"#);
    let all: String = ["CHRG", "STDBY", "STATUS"].iter().enumerate().map(|(i, n)| lamp(i + 1, n)).collect::<String>() + &chip;
    let (mut board, found) = placed(heap((0.0, 0.0), false, 30, &all));
    assert!(found.no_room.is_empty());
    print_words(&mut board);
    let mut words: Vec<&str> = board.texts.iter().map(|t| t.text.as_str()).collect();
    words.sort_unstable();
    assert_eq!(words, ["CHRG", "STATUS", "STDBY"]);
}

#[test]
fn a_crystal_keeps_away_from_the_coil_of_a_converter() {
    let part = |lib: &str, name: &str, value: &str, half: f64, pads: &[(&str, f64, f64, &str, &str)]| {
        let pads: String = pads.iter().map(|(n, x, y, net, pin)| format!(r#"(pad "{n}" smd rect (at {x} {y}) (size 0.8 0.6) (layers "F.Cu") (net "{net}") (pinfunction "{pin}"))"#)).collect();
        format!(r#"(footprint "{lib}" (layer "F.Cu") (at -20 5) (property "Reference" "{name}" (at 0 0) (layer "F.Fab")) (property "Value" "{value}" (at 0 0) (layer "F.Fab"))
            (fp_rect (start -{half} -{half}) (end {half} {half}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {pads})"#)
    };
    let converter = part("Package_TO_SOT_SMD:SOT-23-6", "U2", "TPS54331", 1.8, &[
        ("1", -1.1, -1.0, "GND", "GND"), ("2", -1.1, 0.0, "SW", "SW"), ("3", -1.1, 1.0, "+5V", "VIN"), ("4", 1.1, 1.0, "+3V3", "FB"),
    ]) + &part("Inductor_SMD:L_4x4", "L1", "4.7uH", 2.2, &[("1", -1.6, 0.0, "SW", "1"), ("2", 1.6, 0.0, "+3V3", "2")]);
    let text = board().doc.write(Default::default());
    // Hardly more room than the parts need.
    let text = text.replace("(end 40 30)", "(end 21 16)").replace("(at 35 15 90)", "(at 17 8 90)").replace("(at 20 15)", "(at 10 1)");
    let end = text.rfind(')').unwrap();
    let (board, _) = placed(Board::parse(format!("{}{converter})", &text[..end])).unwrap());
    let problem = Problem::new(&board, Roles::of(&board), &Options::default());
    let names = |t: &through::Through| t.parts.map(|p| problem.parts[p as usize].reference.clone());
    let pair = problem.throughs.iter().find(|t| matches!(t.kind, through::Way::Quiet) && names(t) == ["Y1", "L1"]).unwrap();
    let at = |x: i32| Place { at: pt(x * MM, 0), pose: 0 };
    let cost = |x: i32| pair.cost(&problem, [at(0), at(x)]);
    assert!(cost(3) > 5.0 && cost(5) < cost(3) && cost(9) == 0.0, "{} {} {}", cost(3), cost(5), cost(9));
    // And in the places that were found.
    let now = pair.parts.map(|p| problem.parts[p as usize].start);
    assert!(pair.cost(&problem, now) < 2.0);
}

#[test]
fn counts_the_names_that_are_lost_or_far_away() {
    // Parts with room around them, so that the outcome of a search does not matter.
    let mut board = sockets("");
    let all = board.footprints.iter().map(|f| f.node).collect();
    let found = labels::labels(&board, &all);
    board.edit("Names", |e| labels::apply(&found, e)).unwrap();
    let good = labels::astray(&board, &board);
    assert!(good < 1.0, "{good}");
    let before = board.clone();
    let name = |board: &Board, part: &str| board.footprints.iter().find(|f| f.reference() == part).unwrap().texts.iter().find(|t| t.text == part).unwrap().node;
    let (j1, j2) = (name(&board, "J1"), name(&board, "J2"));
    board.edit("Hide", |e| e.hide_text(j2)).unwrap();
    assert_eq!(labels::astray(&before, &board), good + 1.0);
    board.edit("Move", |e| e.translate(&[j1], pt(0, 40 * MM))).unwrap();
    assert_eq!(labels::astray(&before, &board), good + 2.0);
}

#[test]
fn a_small_board_gives_up_a_millimetre_for_a_name() {
    use crate::trial::with_names;
    // One row less of a board of 18 x 13 mm does not pay for a lost name, but two rows do, and on a large board one does.
    assert!(with_names(18.0 * 12.0, 1.0) > with_names(18.0 * 12.5, 0.0));
    assert!(with_names(18.0 * 11.0, 1.0) < with_names(18.0 * 13.0, 0.0));
    assert!(with_names(80.0 * 58.0, 1.0) < with_names(80.0 * 60.0, 0.0));
}

#[test]
fn a_voltage_is_not_read_for_a_minus_or_for_another_part() {
    // A plug in the corner, with more room at its minus than at its plus.
    let body = |w: f64, h: f64| format!(r#"(fp_rect (start -{w} -{h}) (end {w} {h}) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))"#);
    let part = |name: &str, lib: &str, at: &str, inside: String| format!(
        r#"(footprint "{lib}" (layer "F.Cu") (at {at}) (property "Reference" "{name}" (at 0 0 0) (layer "F.Fab")) (property "Value" "" (at 0 0 0) (layer "F.Fab")) {inside})"#);
    let pad = |number: &str, x: f64, net: &str| format!(r#"(pad "{number}" thru_hole circle (at {x} 0) (size 1.6 1.6) (drill 1) (layers "*.Cu" "*.Mask") (net "{net}"))"#);
    let plug = part("J1", "Connector_PinHeader_2.54mm:PinHeader_1x02", "2.8 1.5", body(2.6, 1.3) + &pad("1", -1.27, "+5V") + &pad("2", 1.27, "GND"));
    let chip = |name: &str, at: &str| part(name, "Capacitor_SMD:C_0603", at, body(1.6, 0.8) + &pad("1", -0.8, "+5V") + &pad("2", 0.8, "GND"));
    let print = |width: i32, more: &str| {
        let mut board = Board::parse(format!(
            r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
            (gr_rect (start 0 0) (end {width} 12) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {plug}{more})"#
        )).unwrap();
        print_words(&mut board);
        board
    };
    let at = |board: &Board, word: &str| board.texts.iter().find(|t| t.text == word).map(|t| ecad_shape::item::text(t, &t.text, 10_000).bounds());
    for (width, more) in [(30, chip("C1", "25 8")), (9, chip("C1", "4 5.6")), (12, chip("C1", "3 6.8") + &chip("C2", "7 6.8"))] {
        let board = print(width, &more);
        let (plus, minus) = (at(&board, "+").unwrap(), at(&board, "-").unwrap());
        let Some(title) = at(&board, "5V") else {
            assert!(width < 30, "there is room");
            continue;
        };
        assert!(labels::gap(&title, &plus) <= labels::gap(&title, &minus), "{more}");
        let own = labels::gap(&title, &labels::body(&board.footprints[0])[0]);
        assert!(board.footprints[1..].iter().all(|f| labels::gap(&title, &labels::body(f)[0]) >= own), "{more}");
    }
}

#[test]
fn a_name_does_not_hide_under_another_part() {
    // Resistors all around the way of the name leave only the free room inside the button, or places beyond.
    let part = |name: &str, x: f64, y: f64, half: f64, pad: f64| format!(
        r#"(footprint "Own:Part" (layer "F.Cu") (at {x} {y}) (property "Reference" "{name}" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15)))) (property "Value" "" (at 0 0 0) (layer "F.Fab"))
        (fp_rect (start -{half} -{half}) (end {half} {half}) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))
        (pad "1" smd rect (at -{pad} 0) (size 1 1) (layers "F.Cu") (net "A")) (pad "2" smd rect (at {pad} 0) (size 1 1) (layers "F.Cu") (net "B")))"#);
    let mut board = Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {}{})"#, part("SW1", 10.0, 10.0, 4.0, 4.5), part("R1", 16.0, 10.0, 0.8, 0.8)
    )).unwrap();
    let all = board.footprints.iter().map(|f| f.node).collect();
    let found = labels::labels(&board, &all);
    let before = board.clone();
    board.edit("Names", |e| labels::apply(&found, e)).unwrap();
    assert_eq!(labels::astray(&before, &board), 0.0);
    // Put there by hand, it counts as lost.
    let r1 = board.footprints[1].texts.iter().find(|t| t.text == "R1").unwrap();
    let (node, by) = (r1.node, pt(10 * MM, 10 * MM) - r1.position);
    board.edit("Move", |e| e.translate(&[node], by)).unwrap();
    assert_eq!(labels::astray(&before, &board), 1.0);
}

#[test]
fn a_new_board_has_a_long_connector_between_its_holes() {
    let pads: String = (0..20).map(|i| format!(r#"(pad "{}" thru_hole circle (at {} 0) (size 1.7 1.7) (drill 1) (layers "*.Cu" "*.Mask") (net "S{}"))"#, i + 1, i as f64 * 2.54 - 24.13, i + 1)).collect();
    let header = format!(
        r#"(footprint "Connector_PinHeader_2.54mm:PinHeader_1x20" (layer "F.Cu") (at -20 5) (property "Reference" "J1" (at 0 0) (layer "F.Fab")) (property "Value" "x" (at 0 0) (layer "F.Fab"))
        (fp_rect (start -25.9 -1.8) (end 25.9 1.8) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {pads})"#);
    let hole = |i: usize| format!(
        r#"(footprint "MountingHole:MountingHole_3.2mm_M3" (layer "F.Cu") (at -20 5) (property "Reference" "H{i}" (at 0 0) (layer "F.Fab")) (property "Value" "" (at 0 0) (layer "F.Fab"))
        (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask")))"#);
    let more: String = (1..=4).map(hole).collect::<String>() + &header;
    let size = |aspect: f64| {
        let options = Options { count: 1, effort: 0.5, aspect, area: Some(900.0), ..Options::default() };
        let board = heap((0.0, 0.0), false, 40, &more);
        let found = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
        assert!(found.no_room.is_empty());
        let (w, h) = found.outline.unwrap().size();
        (w as f64 / 1e6, h as f64 / 1e6)
    };
    // The connector is 51.8 mm long, and the holes at both sides of it 3.2 mm each. A board that has to be longer
    // than asked for is lower instead: 25 mm would be usual for this area.
    let (width, height) = size(1.4);
    assert!(width > 58.0 && height < 18.0, "{width} {height}");
}

#[test]
fn a_card_lies_over_the_board_and_not_beside_it() {
    // The socket of an M.2 card, which is drawn 28 mm deep, on a board with a given edge.
    let line = |x1: f64, y1: f64, x2: f64, y2: f64| format!(r#"(fp_line (start {x1} {y1}) (end {x2} {y2}) (stroke (width 0.1) (type solid)) (layer "F.SilkS"))"#);
    let pads: String = (0..20).map(|i| format!(r#"(pad "{i}" smd rect (at {} -5) (size 0.3 1.5) (layers "F.Cu") (net "N{}"))"#, f64::from(i) - 9.5, i % 4)).collect();
    let socket = format!(r#"(footprint "Own:M.2 M Key socket" (layer "F.Cu") (at 30 30) (property "Reference" "J1" (at 0 0 0) (layer "F.SilkS")) (property "Value" "" (at 0 0 0) (layer "F.Fab"))
        (fp_rect (start -11 -5.7) (end 11 2.5) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab")) {}{}{} {pads})"#,
        line(-11.5, 0.0, -11.5, 28.0), line(11.5, 0.0, 11.5, 28.0), line(-11.5, 28.0, 11.5, 28.0));
    let mut board = Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 60 50) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {socket})"#
    )).unwrap();
    for seed in 1..=3 {
        let options = Options { move_connectors: true, seed, ..Options::default() };
        let best = arrange(&board, Roles::of(&board), &options, &|_| true).remove(0);
        board.edit("Place", |e| best.apply(e)).unwrap();
        let t = board.footprints[0].transform;
        for (x, y) in [(-11.5, 0.0), (11.5, 28.0)] {
            let at = t.apply(pt((x * 1e6) as i32, (y * 1e6) as i32));
            assert!((0..=60 * MM).contains(&at.x) && (0..=50 * MM).contains(&at.y), "{at:?}");
        }
        assert!(review::review(&board, Roles::of(&board)).of(review::Habit::Openings).is_none());
    }
}

#[test]
fn every_name_in_a_crowd_finds_a_place() {
    // Resistors so close that no name fits between them. All names go around the block, where they compete.
    let part = |i: usize| {
        let (x, y) = (20.0 + (i % 5) as f64 * 1.9, 20.0 + (i / 5) as f64 * 1.0);
        format!(r#"(footprint "R:R_0402" (layer "F.Cu") (at {x} {y}) (property "Reference" "R{}" (at 0 0 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15)))) (property "Value" "" (at 0 0 0) (layer "F.Fab"))
        (pad "1" smd rect (at -0.5 0) (size 0.6 0.6) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 0.5 0) (size 0.6 0.6) (layers "F.Cu") (net "B")))"#, i + 1)
    };
    let board = Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {})"#, (0..30).map(part).collect::<String>()
    )).unwrap();
    let all = board.footprints.iter().map(|f| f.node).collect();
    let lost = labels::labels(&board, &all).iter().filter(|l| l.hide).count();
    assert_eq!(lost, 0);
}

/// A board that is mostly empty costs points, whoever placed it. With few parts, the copper may need the room.
#[test]
fn a_board_much_larger_than_its_parts_loses_points() {
    let size = |count: usize, side: usize| {
        let parts: String = (0..count).map(|i| format!(
            r#"(footprint "R:R" (layer "F.Cu") (at {} {}) (property "Reference" "R{i}" (at 0 0) (layer "F.SilkS"))
            (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "A{i}")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "B{i}")))"#,
            3 + 4 * (i % 4), 3 + 3 * (i / 4),
        )).collect();
        let text = format!(r#"(kicad_pcb (version 20260101) (generator "t") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
            (gr_rect (start 0 0) (end {side} {side}) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {parts})"#);
        let board = Board::parse(&text).unwrap();
        let found = review::review(&board, Roles::of(&board));
        found.of(review::Habit::Size).map(|c| (c.good, c.remarks.len()))
    };
    let (small, large) = (size(16, 18).unwrap(), size(16, 60).unwrap());
    assert!(small.0 > 0.4 && large == (0.0, 1), "{small:?} {large:?}");
    assert!(size(4, 60).is_none());
}
