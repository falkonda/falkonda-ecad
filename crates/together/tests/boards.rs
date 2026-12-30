//! Small boards with plugs, put together.

use ecad_board::Board;
use ecad_compute::{Choice, Compute};
use ecad_product::{By, Cable, End, Finding, Link, Member, Product, Spot, Whole};
use ecad_space::Place;
use ecad_together::{Body, Stood, cables, clashes, stand};
use std::sync::Arc;

/// Two rows of pins as KiCad's library draws them: pin 2 right of pin 1 for a header, left of it for a socket.
fn plug(reference: &str, kind: &str, rows: usize, at: [f64; 2], turn: f64, side: &str) -> String {
    let (across, height) = if kind == "PinHeader" { (2.54, 8.54) } else { (-2.54, 8.5) };
    let flip = if side == "B" { -1.0 } else { 1.0 };
    let pads: String = (0..2 * rows)
        .map(|i| {
            let (x, y) = (across * (i % 2) as f64, flip * 2.54 * (i / 2) as f64);
            format!("(pad \"{}\" thru_hole circle (at {x} {y} {turn}) (size 1.7 1.7) (drill 1) (layers \"*.Cu\") (net {} \"N{0}\"))", i + 1, i + 1)
        })
        .collect();
    let (left, right) = (across.min(0.0) - 1.27, across.max(0.0) + 1.27);
    let (top, low) = (flip * -1.27, flip * (2.54 * (rows - 1) as f64 + 1.27));
    format!(
        "(footprint \"Connector_{kind}_2.54mm:{kind}_2x{rows:02}_P2.54mm_Vertical\" (layer \"{side}.Cu\") (at {} {} {turn}) \
         (property \"Reference\" \"{reference}\" (at 0 0) (layer \"{side}.SilkS\")) \
         (property \"Height\" \"{height} mm\" (at 0 0) (layer \"{side}.Fab\")) \
         (fp_rect (start {left} {top}) (end {right} {low}) (stroke (width 0.1) (type solid)) (layer \"{side}.Fab\")) {pads})",
        at[0], at[1]
    )
}

/// A plain part.
fn part(reference: &str, at: [f64; 2], height: f64, side: &str) -> String {
    format!(
        "(footprint \"own:box\" (layer \"{side}.Cu\") (at {} {}) (property \"Reference\" \"{reference}\" (at 0 0) (layer \"{side}.SilkS\")) \
         (property \"Height\" \"{height} mm\" (at 0 0) (layer \"{side}.Fab\")) \
         (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.1) (type solid)) (layer \"{side}.Fab\")) \
         (pad \"1\" smd rect (at -1.5 0) (size 1 1) (layers \"{side}.Cu\") (net 1 \"N1\")) \
         (pad \"2\" smd rect (at 1.5 0) (size 1 1) (layers \"{side}.Cu\") (net 2 \"N2\")))",
        at[0], at[1]
    )
}

fn board([w, h]: [f64; 2], parts: &[String]) -> Board {
    let nets: String = (1..=20).map(|i| format!("(net {i} \"N{i}\")")).collect();
    Board::parse(format!(
        "(kicad_pcb (version 20240108) (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\") {nets} {} \
         (gr_rect (start 0 0) (end {w} {h}) (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\")))",
        parts.concat()
    ))
    .unwrap()
}

struct Case {
    product: Product,
    members: Vec<Option<Arc<Member>>>,
    bodies: Vec<Option<Arc<Body>>>,
}

impl Case {
    fn new(boards: Vec<Board>, links: Vec<Link>) -> Case {
        let compute = Compute::new(Choice::default());
        let mut product = Product::new("test");
        for i in 0..boards.len() {
            let name = ["a", "b", "c"][i];
            product.add("/x/t.ecad_product".as_ref(), format!("/x/{name}.kicad_pro").as_ref(), None);
        }
        product.links = links;
        let members = boards.iter().map(|b| Some(Arc::new(Member::new(None, Some(b))))).collect();
        let bodies = boards.into_iter().map(|b| Some(Arc::new(Body::new(Arc::new(b), None, &compute)))).collect();
        Case { product, members, bodies }
    }

    fn look(&self) -> (Stood, Vec<Finding>) {
        let whole = Whole::new(&self.product, self.members.clone());
        let stood = stand(&whole, &self.bodies);
        let mut all = stood.findings.clone();
        all.extend(clashes(&whole, &self.bodies, &stood));
        (stood, all)
    }

    /// Where a pin of a part is, on the face of its board.
    fn pin(&self, board: usize, place: &Place, part: &str, number: &str) -> [f32; 3] {
        let body = self.bodies[board].as_ref().unwrap();
        let f = &body.board.footprints[body.footprint(part).unwrap()];
        let [x, y] = body.space.at(f.pads.iter().find(|p| p.number == number).unwrap().position);
        place.point([x, y, 0.0])
    }
}

fn plugged(a: &str, b: &str) -> Link {
    Link::new(End::parse(a).unwrap(), End::parse(b).unwrap(), By::Plugged)
}

fn is_turn(p: &Place) -> bool {
    let [a, b, c] = p.axes;
    let size = a[0] * (b[1] * c[2] - b[2] * c[1]) - b[0] * (a[1] * c[2] - a[2] * c[1]) + c[0] * (a[1] * b[2] - a[2] * b[1]);
    (size - 1.0).abs() < 1e-4
}

#[test]
fn a_header_goes_into_its_socket() {
    for (side, turn) in [("F", 0.0), ("F", 90.0), ("B", 0.0), ("B", 270.0)] {
        let main = board([60.0, 40.0], &[plug("J1", "PinHeader", 3, [20.0, 12.0], 0.0, "F")]);
        let small = board([30.0, 20.0], &[plug("J2", "PinSocket", 3, [12.0, 10.0], turn, side)]);
        let case = Case::new(vec![main, small], vec![plugged("a.J1", "b.J2")]);
        let (stood, found) = case.look();
        assert!(found.is_empty(), "{side} {turn}: {found:#?}");
        let gap = stood.joints[0].unwrap().gap.unwrap();
        assert!((gap - 11.04).abs() < 0.02, "{gap}");
        let (a, b) = (stood.places[0].unwrap(), stood.places[1].unwrap());
        assert!(is_turn(&b), "{b:?}");
        for n in 1..=6 {
            let (p, q) = (case.pin(0, &a, "J1", &n.to_string()), case.pin(1, &b, "J2", &n.to_string()));
            // Over each other, with the gap and half of both boards between their middles.
            let away = [p[0] - q[0], p[1] - q[1], q[2] - p[2] - 1.6 - gap];
            assert!(away.iter().all(|d| d.abs() < 0.01), "{side} {turn} pin {n}: {p:?} {q:?}");
        }
    }
}

#[test]
fn finds_what_is_in_the_way() {
    let case = |height: f64, at: [f64; 2]| {
        let main = board([60.0, 40.0], &[plug("J1", "PinHeader", 3, [20.0, 12.0], 0.0, "F"), part("C1", at, height, "F")]);
        let small = board([30.0, 20.0], &[plug("J2", "PinSocket", 3, [12.0, 10.0], 0.0, "F")]);
        Case::new(vec![main, small], vec![plugged("a.J1", "b.J2")])
    };
    // Under the other board, which is 11 mm above.
    let found = case(14.0, [26.0, 12.0]).look().1;
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].says.starts_with("C1 of a and the board b"), "{}", found[0].says);
    assert!(case(10.0, [26.0, 12.0]).look().1.is_empty());
    // Beside it.
    assert!(case(14.0, [50.0, 30.0]).look().1.is_empty());
    // Somebody takes higher plugs.
    let mut high = case(14.0, [26.0, 12.0]);
    high.product.links[0].gap_mm = Some(15.0);
    assert!(high.look().1.is_empty());
}

#[test]
fn two_plugs_have_to_fit_at_once() {
    let boards = |shift: f64| {
        let main = [plug("J1", "PinHeader", 3, [10.0, 12.0], 0.0, "F"), plug("J2", "PinHeader", 3, [40.0, 12.0], 0.0, "F")];
        let small = [plug("J1", "PinSocket", 3, [40.0, 12.0], 0.0, "F"), plug("J2", "PinSocket", 3, [10.0 + shift, 12.0], 0.0, "F")];
        Case::new(vec![board([60.0, 40.0], &main), board([50.0, 30.0], &small)], vec![plugged("a.J1", "b.J1"), plugged("a.J2", "b.J2")])
    };
    assert!(boards(0.0).look().1.is_empty());
    let found = boards(1.3).look().1;
    let beside: Vec<_> = found.iter().filter(|f| f.kind == "beside").collect();
    assert_eq!(beside.len(), 1, "{found:#?}");
    assert!(beside[0].says.contains("1.3 mm"), "{}", beside[0].says);
}

/// One row, as many boards for headers have them.
fn row(reference: &str, kind: &str, at: [f64; 2], turn: f64, side: &str) -> String {
    let pads: String = (0..4)
        .map(|i| format!("(pad \"{0}\" thru_hole circle (at 0 {1} {turn}) (size 1.7 1.7) (drill 1) (layers \"*.Cu\") (net {0} \"N{0}\"))", i + 1, 2.54 * f64::from(i)))
        .collect();
    format!(
        "(footprint \"Connector_{kind}_2.54mm:{kind}_1x04_P2.54mm_Vertical\" (layer \"{side}.Cu\") (at {} {} {turn}) \
         (property \"Reference\" \"{reference}\" (at 0 0) (layer \"{side}.SilkS\")) (property \"Height\" \"8.5 mm\" (at 0 0) (layer \"{side}.Fab\")) \
         (fp_rect (start -1.2 -1.2) (end 1.2 8.8) (stroke (width 0.1) (type solid)) (layer \"{side}.Fab\")) {pads})",
        at[0], at[1]
    )
}

#[test]
fn one_row_goes_in_from_both_sides() {
    let main = board([60.0, 40.0], &[plug("J1", "PinHeader", 3, [10.0, 12.0], 0.0, "F"), row("J2", "PinHeader", [40.0, 12.0], 0.0, "B")]);
    let small = board([60.0, 40.0], &[plug("J1", "PinSocket", 3, [50.0, 12.0], 0.0, "F"), row("J2", "PinSocket", [20.0, 12.0], 0.0, "F")]);
    let found = Case::new(vec![main, small], vec![plugged("a.J1", "b.J1"), plugged("a.J2", "b.J2")]).look().1;
    let of: Vec<_> = found.iter().filter(|f| f.kind != "clash").map(|f| (f.kind, &*f.says)).collect();
    assert_eq!(of, [("soldered-behind", "a.J2 has to be soldered to the other side of its board than the file says")]);
}

#[test]
fn boards_on_a_cable_lie_beside_each_other() {
    let main = board([60.0, 40.0], &[plug("J1", "PinHeader", 3, [55.0, 12.0], 0.0, "F")]);
    let small = board([30.0, 20.0], &[plug("J2", "PinHeader", 3, [5.0, 10.0], 0.0, "F")]);
    let link = Link::new(End::new("a", "J1"), End::new("b", "J2"), By::Cable(Cable { length_mm: 100.0, wire_mm2: None }));
    let mut case = Case::new(vec![main, small], vec![link]);
    let (stood, found) = case.look();
    assert!(found.is_empty(), "{found:#?}");
    // To the right, where the plug is.
    let b = stood.places[1].unwrap();
    assert!(b.origin[0] > 60.0 && b.origin[2] == 0.0, "{b:?}");
    let whole = Whole::new(&case.product, case.members.clone());
    let wires = cables(&whole, &stood).remove(0).1;
    assert_eq!(wires.pieces.len(), 6);
    let long = |p: &ecad_solid::Piece| {
        let ring = p.points.len() / 43;
        let at = |i: usize| -> [f32; 3] { std::array::from_fn(|k| p.points[i * ring..(i + 1) * ring].iter().map(|p| p[k]).sum::<f32>() / ring as f32) };
        (1..41).map(|i| (0..3).map(|k| (at(i)[k] - at(i - 1)[k]).powi(2)).sum::<f32>().sqrt()).sum::<f32>()
    };
    assert!(wires.pieces.iter().all(|p| (long(p) - 100.0).abs() < 1.5), "{:?}", wires.pieces.iter().map(long).collect::<Vec<_>>());
    // Somebody puts it into the first one.
    case.product.boards[0].spot = Some(Spot::default());
    case.product.boards[1].spot = Some(Spot { at: [10.0, 0.0, 0.5], turn: 0.0, is_over: false });
    assert!(case.look().1.iter().any(|f| f.kind == "clash"));
}

#[test]
fn a_place_is_told_as_somebody_would_say_it() {
    let small = || board([30.0, 20.0], &[]);
    for spot in [Spot { at: [1.0, 2.0, 3.0], turn: 30.0, is_over: false }, Spot { at: [0.0, -2.5, 0.0], turn: 270.0, is_over: true }] {
        let mut case = Case::new(vec![small()], vec![]);
        case.product.boards[0].spot = Some(spot);
        assert_eq!(ecad_together::spot_of(&case.look().0.places[0].unwrap()), Some(spot));
    }
}
