use ecad_board::Board;
use ecad_library::Places;
use ecad_solid::Fineness;
use ecad_space::{Finder, Shelf, Space};
use ecad_step::{Options, Written, write};

/// 40 by 20 mm with rounded corners, a round opening, a slot of a pad and a via.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "x")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  SETUP
  (net 0 "")
  (gr_line (start 102 100) (end 138 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_arc (start 138 100) (mid 139.414214 100.585786) (end 140 102) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 140 102) (end 140 120) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 140 120) (end 100 120) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 100 120) (end 100 102) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_arc (start 100 102) (mid 100.585786 100.585786) (end 102 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (gr_circle (center 110 110) (end 113 110) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
  (footprint "Resistor_SMD:R_0805_2012Metric" (layer "F.Cu") (at 125 105 90)
    (property "Reference" "R1" (at 0 0) (layer "F.Fab")) (property "Value" "10 kΩ" (at 0 0) (layer "F.Fab"))
    (pad "1" smd rect (at -1 0 90) (size 1 1.4) (layers "F.Cu"))
    (pad "2" smd rect (at 1 0 90) (size 1 1.4) (layers "F.Cu"))
    (model "${KICAD9_3DMODEL_DIR}/Resistor_SMD.3dshapes/R_0805_2012Metric.step"
      (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0))))
  (footprint "x:Slot" (layer "B.Cu") (at 130 115)
    (property "Reference" "J1" (at 0 0) (layer "B.Fab"))
    (pad "1" thru_hole oval (at 0 0) (size 5 3) (drill oval 3 1) (layers "*.Cu")))
  (via (at 120 115) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 0)))"#;

fn board(setup: &str) -> Board {
    Board::parse(BOARD.replace("SETUP", setup)).unwrap()
}

fn written(board: &Board, o: Options) -> (Written, Space) {
    let mut finder = Finder::new(Places::default());
    let space = Space::new(board, &mut finder);
    let mut shelf = Shelf::new(None, ecad_compute::Compute::new(Default::default()), || {});
    shelf.fetch(board, &space);
    shelf.finish();
    (write(board, &space, &shelf, "a", "2026-12-28T10:00:00", o), space)
}

fn count(text: &str, what: &str) -> usize {
    text.matches(what).count()
}

/// Volume by the triangles that the kernel cuts it into. Which side is outside is told by the normals.
fn volume(solid: &ecad_solid::Solid) -> f64 {
    let mut sum = 0.0;
    for p in &solid.pieces {
        for t in &p.triangles {
            let [a, b, c] = t.map(|i| p.points[i as usize].map(f64::from));
            let (u, v) = ([0, 1, 2].map(|i| b[i] - a[i]), [0, 1, 2].map(|i| c[i] - a[i]));
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let dot = |p: [f64; 3], q: [f64; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
            sum += dot(a, n) * dot(n, p.normals[t[0] as usize].map(f64::from)).signum();
        }
    }
    sum / 6.0
}

#[test]
fn the_board_is_exact() {
    let board = board("");
    let (w, _) = written(&board, Options { parts: false, ..Options::default() });
    assert!(w.has_outline && !w.from_origin && w.parts == 0);
    // Two corners, the opening, and the two ends of the slot. The via is left out.
    assert_eq!(count(&w.text, "=CYLINDRICAL_SURFACE("), 5);
    // Above, below, four sides and two of the slot.
    assert_eq!(count(&w.text, "=PLANE("), 8);
    let solid = ecad_solid::read("a.step", w.text.as_bytes(), Fineness { distance: 0.001, angle: 0.05 }).unwrap();
    assert!(solid.warnings.is_empty(), "{:?}", solid.warnings);
    assert_eq!(solid.bounds(), Some([[-20.0, -10.0, -0.8], [20.0, 10.0, 0.8]]));
    let pi = std::f64::consts::PI;
    let area = 800.0 - 2.0 * (4.0 - pi) - 9.0 * pi - (2.0 + pi / 4.0);
    assert!((volume(&solid) / 1.6 - area).abs() < 0.05, "{} {area}", volume(&solid) / 1.6);

    let (w, _) = written(&board, Options { parts: false, vias: true, ..Options::default() });
    assert_eq!(count(&w.text, "=CYLINDRICAL_SURFACE("), 6);
}

#[test]
fn parts_stand_where_they_belong() {
    let board = board("(setup (aux_axis_origin 100 120))");
    let (w, space) = written(&board, Options::default());
    assert!(w.from_origin && w.parts >= 1, "{:?}", w.says());
    assert!(w.text.contains("'R1 10 k\\X2\\03A9\\X0\\'"));
    let solid = ecad_solid::read("a.step", w.text.as_bytes(), Fineness::default()).unwrap();
    assert!(solid.warnings.is_empty(), "{:?}", solid.warnings);
    let [min, max] = solid.bounds().unwrap();
    assert_eq!([min[0], min[1], max[0], max[1]], [0.0, 0.0, 40.0, 20.0]);
    // The resistor stands on the board, turned by a quarter.
    let above: Vec<[f32; 3]> = solid.pieces.iter().flat_map(|p| &p.points).filter(|p| p[2] > 0.85 && p[0] < 28.0).copied().collect();
    let reach = |k: usize| above.iter().map(|p| p[k]).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let ((x0, x1), (y0, y1)) = (reach(0), reach(1));
    assert!((x0 + x1 - 50.0).abs() < 0.1 && (y0 + y1 - 30.0).abs() < 0.1, "{x0} {x1} {y0} {y1}");
    assert!(y1 - y0 > 1.8 && x1 - x0 < 1.6 && max[2] < 0.8 + space.stack.thickness);
}

/// Two boards over each other, and a body that belongs to none.
#[test]
fn several_boards_stand_in_one_file() {
    let b = board("");
    let space = Space::new(&b, &mut Finder::new(Places::default()));
    let mut shelf = Shelf::new(None, ecad_compute::Compute::new(Default::default()), || {});
    shelf.fetch(&b, &space);
    shelf.finish();
    let member = |name, z| ecad_step::Member { name, board: &b, space: &space, shelf: &shelf, place: ecad_space::Place::shift([0.0, 0.0, z]) };
    let alone = ecad_solid::read("a.step", written(&b, Options::default()).0.text.as_bytes(), Fineness::default()).unwrap();
    let out = ecad_step::write_all(&[member("low", 0.0), member("high", 12.0)], &[], "both", "2026-12-28T10:00:00", Options::default());
    assert_eq!(out.parts, 4);
    let both = ecad_solid::read("a.step", out.text.as_bytes(), Fineness::default()).unwrap();
    let ([a, b], [c, d]) = (alone.bounds().unwrap(), both.bounds().unwrap());
    assert!((a[2] - c[2]).abs() < 0.01 && (b[2] + 12.0 - d[2]).abs() < 0.01, "{:?} {:?}", [a, b], [c, d]);
    // Only of the boards, as the bodies that are made for parts are open below.
    let bare = Options { parts: false, ..Options::default() };
    let read = |text: &str| volume(&ecad_solid::read("a.step", text.as_bytes(), Fineness::default()).unwrap());
    let two = ecad_step::write_all(&[member("low", 0.0), member("high", 12.0)], &[], "both", "2026-12-28T10:00:00", bare);
    let (one, two) = (read(&written(&board(""), bare).0.text), read(&two.text));
    assert!((two - 2.0 * one).abs() < 1e-3 * one, "{one} {two}");
}

/// 60 × 10 mm of film that is bent by 90° in the middle.
fn film() -> Board {
    let text = "(kicad_pcb (version 20241229) (general (thickness 0.2)) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) \
        (25 \"Edge.Cuts\" user)) (setup (stackup (layer \"F.Cu\" (type \"copper\") (thickness 0.018)) \
        (layer \"dielectric 1\" (type \"core\") (thickness 0.164) (material \"Polyimide\")) (layer \"B.Cu\" (type \"copper\") \
        (thickness 0.018)))) (net 0 \"\") \
        (gr_rect (start 0 0) (end 60 10) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\")))";
    let mut board = Board::parse(text.to_owned()).unwrap();
    let line = [ecad_geom::pt(30_000_000, 0), ecad_geom::pt(30_000_000, 10_000_000)];
    let way = ecad_flex::Way { angle: 90.0, radius: Some(2_000_000), moves: false };
    let plan = ecad_flex::add_bend(&board, line, way).unwrap();
    board.edit(plan.label, |e| plan.apply(e)).unwrap();
    board
}

#[test]
fn a_bend_is_round_and_as_long_as_the_film() {
    let board = film();
    let fine = Fineness { distance: 0.0005, angle: 0.03 };
    let folded = |fold: f64| {
        let (w, _) = written(&board, Options { parts: false, fold, ..Options::default() });
        let solid = ecad_solid::read("a.step", w.text.as_bytes(), fine).unwrap();
        assert!(solid.warnings.is_empty(), "{:?}", solid.warnings);
        (w, solid)
    };
    let (flat, flat_solid) = folded(0.0);
    assert_eq!((flat.bends, count(&flat.text, "=CYLINDRICAL_SURFACE(")), (0, 0));
    let (bent, solid) = folded(1.0);
    // The inside and the outside.
    assert_eq!((bent.bends, count(&bent.text, "=CYLINDRICAL_SURFACE(")), (1, 2));
    // The film in the middle keeps its length, so there is as much of it as before.
    let (a, b) = (volume(&flat_solid), volume(&solid));
    assert!((a - b).abs() / a < 1e-4, "{a} {b}");
    // The bend is one body also when it is flat: two halves and what is between them.
    assert_eq!([&flat, &bent].map(|w| count(&w.text, "=MANIFOLD_SOLID_BREP(")), [3, 3]);
    // One half lies, the other one stands.
    let [min, max] = solid.bounds().unwrap();
    let [low, high] = flat_solid.bounds().unwrap();
    let thick = f64::from(high[2] - low[2]);
    let round = 2.0 + thick / 2.0;
    let up = 30.0 - round * std::f64::consts::FRAC_PI_4 + round + thick / 2.0;
    assert!((f64::from(max[2] - min[2]) - up).abs() < 0.01, "{} {up}", max[2] - min[2]);
    // Half way it is lower.
    let (_, half) = folded(0.5);
    assert!(half.bounds().unwrap()[1][2] < max[2] - 5.0);
}
