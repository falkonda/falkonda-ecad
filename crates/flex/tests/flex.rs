//! Boards that bend, from how they are drawn to how they are folded.

use ecad_board::{Board, Layer};
use ecad_flex::{FILMS, Flex, Fold, Kind, Material, Motion, Plan, Severity, Way, across, add_area, add_bend, add_stiffener, check, is_unsettled, make_whole, repair, set_bend, stiffen, usual_layers};
use ecad_geom::{MM, Pt, parse_mm, pt};
use ecad_poly::PolySet;

fn at(x: f64, y: f64) -> Pt {
    pt((x * 1e6) as i32, (y * 1e6) as i32)
}

/// Two rigid ends of 20 × 20 mm with 20 mm between that is only 10 mm wide.
const BONE: &str = "(gr_poly (pts (xy 0 0) (xy 20 0) (xy 20 5) (xy 40 5) (xy 40 0) (xy 60 0) (xy 60 20) (xy 40 20) (xy 40 15) (xy 20 15) (xy 20 20) (xy 0 20)) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\"))";

fn board(layers: usize, edge: &str, inside: &str) -> Board {
    let inner: String = (1..layers - 1).map(|i| format!("({} \"In{i}.Cu\" signal) ", 2 * i + 2)).collect();
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\") \
         (layers (0 \"F.Cu\" signal) {inner}(2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (1 \"F.Mask\" user) (3 \"B.Mask\" user) (25 \"Edge.Cuts\" user)) \
         (setup (pad_to_mask_clearance 0)) (net 0 \"\") (net 1 \"A\") (net 2 \"GND\") {edge} {inside})"
    );
    Board::parse(text).unwrap()
}

fn doit(b: &mut Board, plan: Result<Plan, String>) {
    let plan = plan.unwrap();
    b.edit(plan.label, |e| plan.apply(e)).unwrap();
    assert!(!is_unsettled(b));
}

/// The bone with its middle flexible, from 21 to 39 mm.
fn bone(inside: &str) -> Board {
    let mut b = board(4, BONE, inside);
    let layers = usual_layers(&b);
    assert_eq!(layers, [Layer::inner(1).unwrap(), Layer::inner(2).unwrap()]);
    let plan = add_area(&b, &[at(20.0, 0.0), at(40.0, 20.0)], &layers);
    doit(&mut b, plan);
    b
}

fn bent(b: &mut Board, x: f64, way: Way) {
    bent_at(b, at(x, 10.0), way);
}

fn bent_at(b: &mut Board, spot: Pt, way: Way) {
    let flex = Flex::of(b);
    let line = across(&flex, spot, None, &way).expect("nothing is in the way");
    let plan = add_bend(b, line, way);
    doit(b, plan);
}

fn kinds(b: &Board) -> Vec<Kind> {
    check(b).into_iter().map(|f| f.kind).collect()
}

fn is_near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
}

#[test]
fn a_flexible_area_is_in_the_file() {
    let b = bone("");
    let flex = Flex::of(&b);
    let a = &flex.areas[0];
    assert_eq!((a.name().as_str(), a.kept.len(), flex.is_whole), ("Flex 1", 2, false));
    assert!((a.area.area() * 1e-12 - 200.0).abs() < 1e-6);
    // 18 + 50 + 18 µm, and film of 27.5 µm on both sides.
    let layup = a.layup.as_ref().unwrap();
    assert_eq!((layup.thickness, layup.is_film), (141_000, true));
    assert!(layup.middle().abs() < 1e-6 && (layup.top - 0.0705).abs() < 2e-3, "{layup:?}");
    // The rigid part keeps its thickness.
    assert!((b.thickness - 1_600_000).abs() < 1_000, "{}", b.thickness);
    // Vias and copper stay away from where it begins, 1.27 and 0.64 mm to both sides at both ends.
    let names: Vec<&str> = b.zones.iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names.iter().filter(|n| **n == "Flex 1 edge: no vias").count(), 2, "{names:?}");
    assert_eq!(names.iter().filter(|n| **n == "Flex 1 edge: no copper").count(), 2, "{names:?}");
    let vias = b.zones.iter().find(|z| z.name.ends_with("no vias")).unwrap();
    assert_eq!(vias.outline[0].bounds().size().0, 2 * 1_270_000);
    assert_eq!(kinds(&b), []);

    // It is all the same when it is read again.
    let again = Board::parse(b.doc.write(Default::default())).unwrap();
    assert_eq!(Flex::of(&again).areas[0].layup, a.layup);
    assert!(!is_unsettled(&again));
}

#[test]
fn it_can_be_taken_back() {
    let mut b = board(4, BONE, "");
    let before = b.doc.write(Default::default());
    let plan = add_area(&b, &[at(20.0, 0.0), at(40.0, 20.0)], &usual_layers(&b));
    doit(&mut b, plan);
    bent(&mut b, 30.0, Way::default());
    b.undo();
    assert_eq!(Flex::of(&b).bends.len(), 0);
    b.undo();
    assert_eq!(b.doc.write(Default::default()), before);
}

#[test]
fn some_things_can_not_be_made() {
    let two = board(2, BONE, "");
    let says = |b: &Board, to: &[Pt], layers: &[Layer]| add_area(b, to, layers).unwrap_err();
    assert!(says(&two, &[at(20.0, 0.0), at(40.0, 20.0)], &[Layer::F_CU]).contains("four layers"));
    let b = bone("");
    let inner = usual_layers(&b);
    assert!(says(&b, &[at(30.0, 0.0), at(50.0, 20.0)], &inner).contains("Flex 1 is there already"));
    assert!(says(&b, &[at(100.0, 0.0), at(120.0, 20.0)], &inner).contains("Nothing of the board"));
    let four = board(4, BONE, "");
    assert!(says(&four, &[at(20.0, 0.0), at(40.0, 20.0)], &[Layer::F_CU, Layer::B_CU]).contains("next to each other"));
    let mut thin = board(4, BONE, "");
    thin.thickness = 400_000;
    assert!(says(&thin, &[at(20.0, 0.0), at(40.0, 20.0)], &inner).contains("about 0.6 mm"));
    assert!(across(&Flex::of(&b), at(10.0, 10.0), None, &Way::default()).is_none(), "that is rigid");
}

#[test]
fn a_bend_goes_straight_across() {
    let mut b = bone("");
    bent(&mut b, 30.0, Way::default());
    let flex = Flex::of(&b);
    let bend = &flex.bends[0];
    // Ten times 0.141 mm, rounded up.
    assert_eq!((bend.radius, bend.name().as_str()), (1_500_000, "Bend 1"));
    assert_eq!(b.zones.iter().filter(|z| z.name == "Bend 1: 90° up, radius 1.5 mm").count(), 1);
    // A quarter of a circle through the middle of the sheet.
    let long = std::f64::consts::FRAC_PI_2 * 1.5705;
    assert!((f64::from(bend.width) * 1e-6 - long).abs() < 1e-3, "{}", bend.width);
    assert_eq!((bend.line[0].x, bend.line[1].x), (30 * MM, 30 * MM));
    let mut ends = [bend.line[0].y, bend.line[1].y];
    ends.sort_unstable();
    assert_eq!(ends, [parse_mm("4.5").unwrap(), parse_mm("15.5").unwrap()]);
    assert_eq!(kinds(&b), []);
}

#[test]
fn a_board_folds_to_a_right_angle() {
    let mut b = bone("");
    bent(&mut b, 30.0, Way { radius: Some(2 * MM), ..Way::default() });
    let flex = Flex::of(&b);
    let mut fold = Fold::new(&flex, Pt::default());
    assert_eq!((fold.pieces.len(), fold.strips.len()), (2, 1));
    let left = fold.pieces.iter().position(|p| p.area.contains(at(5.0, 5.0))).unwrap();
    fold.hold(left);
    let middle = fold.strips[0].middle;
    let long = fold.strips[0].length;
    let folded = fold.stand(&|_| 1.0);
    let right = 1 - left;
    assert_eq!(folded[left], Motion::NONE);
    // The far end stands up, with the outside of the bend at 2 mm and half the sheet.
    let end = folded[right].point([60.0, -10.0, middle]);
    let start = 30.0 - long / 2.0;
    let round = 2.0705;
    assert!(is_near(end, [start + round, -10.0, middle + round + 60.0 - (30.0 + long / 2.0)]), "{end:?}");
    // The front looks back at what is held.
    assert!(is_near(folded[right].direction([0.0, 0.0, 1.0]), [-1.0, 0.0, 0.0]));

    // Half way it is at 45 degrees, and flat it is flat.
    let half = fold.stand(&|_| 0.5)[right].direction([1.0, 0.0, 0.0]);
    assert!(is_near(half, [0.5_f64.sqrt(), 0.0, 0.5_f64.sqrt()]));
    let p = [51.0, -3.0, 0.4];
    assert!(is_near(fold.stand(&|_| 0.0)[right].point(p), p));

    // Held at the other end it is the same shape: the distance between two corners stays.
    let far = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt();
    let one = far(folded[left].point([0.0, 0.0, 0.8]), folded[right].point([60.0, -20.0, 0.8]));
    fold.hold(right);
    let other = fold.stand(&|_| 1.0);
    let two = far(other[left].point([0.0, 0.0, 0.8]), other[right].point([60.0, -20.0, 0.8]));
    assert!((one - two).abs() < 1e-6, "{one} {two}");

    // What sits in the middle of the bend goes half way with it.
    let on = fold.motion_at(&other, &|_| 1.0, at(30.0, 10.0));
    let tilt = on.direction([0.0, 0.0, 1.0]);
    assert!((tilt[2] - 0.5_f64.sqrt()).abs() < 1e-3, "{tilt:?}");
}

#[test]
fn down_goes_down_and_bends_add_up() {
    let mut b = board(4, "(gr_rect (start 0 0) (end 100 20) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\"))", "");
    let plan = add_area(&b, &[at(20.0, 0.0), at(80.0, 20.0)], &usual_layers(&b));
    doit(&mut b, plan);
    for x in [35.0, 65.0] {
        bent(&mut b, x, Way { angle: -90.0, radius: Some(2 * MM), moves: false });
    }
    let flex = Flex::of(&b);
    let mut fold = Fold::new(&flex, Pt::default());
    let left = fold.pieces.iter().position(|p| p.area.contains(at(5.0, 5.0))).unwrap();
    let right = fold.pieces.iter().position(|p| p.area.contains(at(95.0, 5.0))).unwrap();
    assert_eq!(fold.pieces.iter().filter(|p| p.is_rigid).count(), 2);
    fold.hold(left);
    let folded = fold.stand(&|_| 1.0);
    // It lies upside down below the other end.
    assert!(is_near(folded[right].direction([0.0, 0.0, 1.0]), [0.0, 0.0, -1.0]));
    let end = folded[right].point([100.0, 0.0, 0.0]);
    assert!(end[2] < -20.0 && end[0] < 20.0, "{end:?}");
    // Only the first bend.
    let first = fold.stand(&|i| if i == 0 { 1.0 } else { 0.0 });
    assert!(is_near(first[right].direction([1.0, 0.0, 0.0]), [0.0, 0.0, -1.0]));
    assert_eq!(kinds(&b), []);
}

#[test]
fn a_strip_follows_what_its_name_says() {
    let mut b = bone("");
    bent(&mut b, 30.0, Way::default());
    let node = Flex::of(&b).bends[0].node;
    let line = Flex::of(&b).bends[0].line;
    // As someone would do it in KiCad, with a bend that is wider than it is long.
    b.edit("Name", |e| {
        e.change(node, |doc| {
            let name = doc.find(node, "name").and_then(|n| doc.arg(n, 0)).unwrap();
            doc.set_str(name, "Bend 1: 180° down, radius 4 mm");
        })
    })
    .unwrap();
    assert!(is_unsettled(&b));
    assert_eq!(kinds(&b), [Kind::Unsettled]);
    let plan = repair(&b, &check(&b)[0].repair.clone().unwrap());
    doit(&mut b, plan);
    let flex = Flex::of(&b);
    assert_eq!(flex.bends[0].line, line);
    assert_eq!((flex.bends[0].way.angle, flex.bends[0].drawn.len()), (-180.0, 4));
    let wide = std::f64::consts::PI * 4.0705;
    assert!((f64::from(flex.bends[0].width) * 1e-6 - wide).abs() < 1e-3);
    assert_eq!(kinds(&b), []);

    // A copy gets a number of its own.
    let node = flex.bends[0].node;
    b.edit("Copy", |e| {
        e.duplicate(&[node])?;
        ecad_flex::settle(e)
    })
    .unwrap();
    let numbers: Vec<u32> = Flex::of(&b).bends.iter().map(|b| b.number).collect();
    assert_eq!(numbers, [1, 2]);
    assert!(kinds(&b).contains(&Kind::Overlap));
    // A flexible area that is gone takes its strips along.
    let area = Flex::of(&b).areas[0].node.unwrap();
    b.edit("Delete", |e| {
        e.delete(&[area])?;
        ecad_flex::settle(e)
    })
    .unwrap();
    assert!(Flex::of(&b).edges.is_empty());
    assert!(kinds(&b).iter().all(|k| *k == Kind::Rigid), "{:?}", kinds(&b));
}

#[test]
fn finds_bends_that_break() {
    let mut b = bone("");
    let way = |radius: &str, moves| Way { angle: 90.0, radius: parse_mm(radius), moves };
    bent(&mut b, 30.0, way("0.5", false));
    let found = check(&b);
    assert_eq!((found[0].kind, found[0].severity), (Kind::Radius, Severity::Error));
    assert!(found[0].text.contains("0.5 mm") && found[0].text.contains("1.5 mm or more"), "{}", found[0].text);
    let set = |b: &mut Board, to: Way| {
        let flex = Flex::of(b);
        let plan = set_bend(&flex, &flex.bends[0], to);
        doit(b, Ok(plan));
    };
    set(&mut b, way("1", false));
    assert_eq!((check(&b)[0].kind, check(&b)[0].severity), (Kind::Radius, Severity::Warning));
    set(&mut b, way("2", false));
    assert_eq!(kinds(&b), []);
    // What moves needs far more room than there is here.
    set(&mut b, way("2", true));
    assert_eq!(kinds(&b), [Kind::Radius]);
    let plan = repair(&b, check(&b)[0].repair.as_ref().unwrap());
    doit(&mut b, plan);
    assert_eq!(kinds(&b), [Kind::Rigid]);
    assert!(check(&b)[0].text.contains("into what is not flexible"));
}

#[test]
fn finds_bends_that_do_not_reach() {
    let mut b = bone("");
    let plan = add_bend(&b, [at(30.0, 3.0), at(30.0, 12.0)], Way::default());
    doit(&mut b, plan);
    assert_eq!(kinds(&b), [Kind::NotAcross]);
    let plan = repair(&b, check(&b)[0].repair.as_ref().unwrap());
    doit(&mut b, plan);
    assert_eq!(kinds(&b), []);
    assert!(add_bend(&b, [at(5.0, 0.0), at(5.0, 20.0)], Way::default()).is_err(), "that is rigid");
}

#[test]
fn two_arms_have_to_fold_alike() {
    // A frame: two rigid ends with an arm above and one below.
    let edge = "(gr_rect (start 0 0) (end 60 30) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\")) \
                (gr_rect (start 20 10) (end 40 20) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\"))";
    let mut b = board(4, edge, "");
    for y in [0.0, 20.0] {
        let plan = add_area(&b, &[at(20.0, y), at(40.0, y + 10.0)], &usual_layers(&b));
        doit(&mut b, plan);
    }
    let up = Way { radius: Some(2 * MM), ..Way::default() };
    let line = |b: &Board, y: f64| across(&Flex::of(b), at(30.0, y), None, &up).unwrap();
    let plan = add_bend(&b, line(&b, 5.0), up);
    doit(&mut b, plan);
    assert_eq!(kinds(&b), [Kind::NotAcross], "the other arm holds it");
    let plan = add_bend(&b, line(&b, 25.0), up);
    doit(&mut b, plan);
    assert_eq!(kinds(&b), []);
    let flex = Flex::of(&b);
    let plan = set_bend(&flex, &flex.bends[1], Way { angle: 60.0, ..up });
    doit(&mut b, Ok(plan));
    assert_eq!(kinds(&b), [Kind::Ring]);
}

#[test]
fn finds_holes_that_crack() {
    let via = |x: f64, y: f64| format!("(via (at {x} {y}) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 2))");
    let mut b = bone(&(via(18.9, 10.0) + &via(18.0, 10.0) + &via(32.6, 8.0) + &via(36.5, 8.0)));
    bent(&mut b, 30.0, Way::default());
    let found = check(&b);
    let of = |k: Kind| found.iter().filter(|f| f.kind == k).map(|f| (f.text.clone(), f.is_forbidden, f.nodes.len())).collect::<Vec<_>>();
    assert_eq!(of(Kind::HoleAtEdge), [("A via of GND is less than 1.27 mm from where Flex 1 begins, where the plating of holes cracks".to_owned(), true, 1)]);
    assert_eq!(of(Kind::HoleAtBend), [("A via of GND is less than 1.5 mm from Bend 1, where holes crack".to_owned(), false, 1)]);
}

#[test]
fn finds_tracks_that_tear() {
    let track = |a: &str, b: &str, layer: &str| format!("(segment (start {a}) (end {b}) (width 0.2) (layer \"{layer}\") (net 1))");
    let straight = track("10 8", "50 8", "In1.Cu") + &track("10 12", "50 12", "In2.Cu");
    let mut b = bone(&straight);
    bent(&mut b, 30.0, Way::default());
    assert_eq!(kinds(&b), []);
    let slant = track("10 8", "29.9 8", "In1.Cu") + &track("29.9 8", "33 11", "In1.Cu") + &track("33 11", "50 11", "In1.Cu");
    let mut b = bone(&slant);
    bent(&mut b, 30.0, Way::default());
    let found = check(&b);
    assert_eq!((found.len(), found[0].kind, found[0].nodes.len()), (1, Kind::Slant, 1));
    assert!(found[0].text.starts_with("Tracks of A go over Bend 1 at a slant"));

    // Right above each other only matters where it moves.
    let above = track("10 10", "50 10", "In1.Cu") + &track("10 10.05", "50 10.05", "In2.Cu");
    let mut b = bone(&above);
    bent(&mut b, 30.0, Way::default());
    assert_eq!(kinds(&b), []);
    let mut b = bone(&above);
    bent(&mut b, 30.0, Way { radius: Some(5 * MM), moves: true, ..Way::default() });
    assert_eq!(kinds(&b), [Kind::Radius, Kind::Stacked]);
}

/// A part with two pads, 4 mm apart.
fn part(name: &str, x: f64, y: f64, side: &str) -> String {
    let pad = |n: u32, dx: f64| format!("(pad \"{n}\" smd rect (at {dx} 0) (size 1 1) (layers \"{side}.Cu\" \"{side}.Mask\"))");
    format!(
        "(footprint \"a:b\" (layer \"{side}.Cu\") (at {x} {y}) (property \"Reference\" \"{name}\" (at 0 0) (layer \"{side}.SilkS\")) {}{})",
        pad(1, -2.0),
        pad(2, 2.0)
    )
}

#[test]
fn a_board_can_be_flexible_all_over() {
    let edge = "(gr_rect (start 0 0) (end 60 10) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\"))";
    let mut b = board(2, edge, &(part("R1", 10.0, 5.0, "F") + &part("R2", 14.0, 5.0, "F") + &part("R3", 50.0, 5.0, "F")));
    let plan = make_whole(&b, FILMS[1]);
    doit(&mut b, Ok(plan));
    let flex = Flex::of(&b);
    assert!(flex.is_whole && flex.areas[0].node.is_none());
    // 2 × 18 + 25 µm and 2 × 27.5 µm of film.
    assert_eq!((b.thickness, flex.areas[0].layup.as_ref().unwrap().thickness), (116_000, 116_000));
    let found = check(&b);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].text, "R1, R2 and R3 are on film without a stiffener. The joints crack when it bends");
    let plan = repair(&b, found[0].repair.as_ref().unwrap());
    doit(&mut b, plan);
    let flex = Flex::of(&b);
    // Two parts next to each other share one.
    assert_eq!(flex.stiffeners.len(), 2);
    assert!(flex.stiffeners.iter().all(|s| s.side == Layer::B_CU && s.material == Material::Fr4));
    assert_eq!(kinds(&b), []);

    bent_at(&mut b, at(30.0, 5.0), Way { moves: true, ..Way::default() });
    // 150 times 0.116 mm.
    assert_eq!(Flex::of(&b).bends[0].radius, 18 * MM);
    assert_eq!(kinds(&b), [Kind::Stiffener], "28 mm are curved, up to the first one");
}

#[test]
fn stiffeners_must_not_be_in_the_way() {
    let edge = "(gr_rect (start 0 0) (end 60 10) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\"))";
    let mut b = board(2, edge, &(part("R1", 10.0, 5.0, "F").replacen("(pad", "(fp_rect (start -3 -2) (end 3 2) (stroke (width 0.1) (type solid)) (fill no) (layer \"F.Fab\")) (pad", 1) + &part("J1", 50.0, 5.0, "B")));
    let plan = make_whole(&b, FILMS[1]);
    doit(&mut b, Ok(plan));
    let plan = stiffen(&b, 0);
    doit(&mut b, plan);
    // Without a courtyard it goes by the drawn body, which is 6 mm wide here and 2 mm more with its rim.
    let size = Flex::of(&b).stiffeners[0].drawn.bounds().size();
    assert_eq!(size, (i64::from(8 * MM), i64::from(6 * MM)));
    let plan = add_stiffener(&b, &[at(45.0, 0.0), at(60.0, 10.0)], Layer::B_CU, Material::Steel, 200_000);
    doit(&mut b, plan);
    let found = check(&b);
    assert_eq!(found.iter().filter(|f| f.text == "Stiffener 2 covers pads of J1 on the back").count(), 1, "{found:?}");
    bent_at(&mut b, at(44.0, 5.0), Way { radius: parse_mm("1.2"), ..Way::default() });
    let found = check(&b);
    assert!(found.iter().any(|f| f.text.starts_with("Stiffener 2 is less than 0.5 mm from Bend 1")), "{found:?}");
}

#[test]
fn film_tears_at_sharp_corners() {
    let l = "(gr_poly (pts (xy 0 0) (xy 60 0) (xy 60 10) (xy 10 10) (xy 10 40) (xy 0 40)) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\"))";
    let mut b = board(2, l, "");
    let plan = make_whole(&b, FILMS[0]);
    doit(&mut b, Ok(plan));
    let found = check(&b);
    assert_eq!((found.len(), found[0].kind, found[0].at), (1, Kind::Corner, at(10.0, 10.0)));
    // A plate over the corner holds it.
    let plan = add_stiffener(&b, &[at(5.0, 5.0), at(15.0, 15.0)], Layer::F_CU, Material::Polyimide, 200_000);
    doit(&mut b, plan);
    assert_eq!(kinds(&b), []);
    // Where a rigid part begins there is nothing to tear.
    assert_eq!(kinds(&bone("")), []);
}

#[test]
fn a_rigid_board_has_nothing_to_say() {
    let b = board(4, BONE, "");
    assert!(Flex::of(&b).is_none() && check(&b).is_empty() && !is_unsettled(&b));
    let set = PolySet::new();
    assert!(set.is_empty());
}

#[test]
fn an_area_in_the_middle_has_a_ring_around_it() {
    let edge = "(gr_rect (start 0 0) (end 60 40) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\"))";
    let mut b = board(6, edge, "");
    let plan = add_area(&b, &[at(20.0, 10.0), at(40.0, 30.0)], &usual_layers(&b));
    doit(&mut b, plan);
    let flex = Flex::of(&b);
    assert_eq!(flex.edges.len(), 2);
    let inside = flex.edges.iter().any(|e| e.drawn.contains(at(30.0, 20.0)));
    assert!(!inside);
    assert!(across(&flex, at(30.0, 20.0), None, &Way::default()).is_none(), "it is held all around");
}

#[test]
fn a_board_without_an_outline_is_told_so() {
    let mut b = board(2, "", &part("R1", 10.0, 5.0, "F"));
    let plan = make_whole(&b, FILMS[1]);
    doit(&mut b, Ok(plan));
    let found = check(&b);
    assert_eq!((found.len(), found[0].severity), (1, Severity::Warning));
    assert!(found[0].text.starts_with("The board has no closed outline yet"), "{}", found[0].text);
}
