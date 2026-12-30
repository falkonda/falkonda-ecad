use ecad_board::Board;
use ecad_drawing::{Drawing, drawings};

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "x") (general (thickness 1.6))
  (title_block (title "Lamp") (date "2026-01-02") (rev "B") (company "Example"))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (35 "F.Fab" user))
  (setup (stackup
    (layer "F.Mask" (type "Top Solder Mask") (color "Green") (thickness 0.01))
    (layer "F.Cu" (type "copper") (thickness 0.035))
    (layer "dielectric 1" (type "core") (thickness 1.51) (material "FR4") (epsilon_r 4.5))
    (layer "B.Cu" (type "copper") (thickness 0.035))
    (copper_finish "ENIG") (dielectric_constraints no)))
  (net 0 "") (net 1 "A")
  (gr_rect (start 100 50) (end 140 80) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
  (footprint "MountingHole:MountingHole_3.2mm_M3" (layer "F.Cu") (at 105 75)
    (property "Reference" "H1" (at 0 0) (layer "F.Fab"))
    (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask")))
  (footprint "R:R" (layer "F.Cu") (at 120 60)
    (property "Reference" "R1" (at 0 0) (layer "F.Fab"))
    (fp_rect (start -1 -0.6) (end 1 0.6) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab"))
    (pad "1" smd rect (at -1 0) (size 1 1.4) (layers "F.Cu") (net 1 "A"))
    (pad "2" smd rect (at 1 0) (size 1 1.4) (layers "F.Cu")))
  (footprint "R:R" (layer "B.Cu") (at 130 60) (attr smd dnp)
    (property "Reference" "R2" (at 0 0) (layer "B.Fab"))
    (pad "1" smd rect (at -1 0) (size 1 1.4) (layers "B.Cu"))
    (pad "2" smd rect (at 1 0) (size 1 1.4) (layers "B.Cu")))
  (segment (start 119 60) (end 125 60) (width 0.25) (layer "F.Cu") (net 1))
  (via (at 125 60) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1)))"#;

fn all(text: &str) -> Vec<Drawing> {
    drawings(&Board::parse(text).unwrap(), "a", "2026-12-28")
}

/// Also across the ends of lines.
fn has(d: &Drawing, text: &str) -> bool {
    d.texts().collect::<Vec<_>>().join(" ").contains(text)
}

#[test]
fn says_what_the_factory_needs() {
    let all = all(BOARD);
    assert_eq!(all.len(), 3);
    let d = &all[0];
    let missing: Vec<&str> = ["Lamp", "Example", "2026-01-02", "40", "30", "FR4 core", "4.5", "1.51", "ENIG", "A1", "3.2", "Mounting holes and pins", "0.25", "1 / 3"]
        .into_iter()
        .filter(|t| !has(d, t))
        .collect();
    assert!(missing.is_empty(), "{missing:?} in {:?}", d.texts().collect::<Vec<_>>());
    assert!(!has(d, "free to be chosen"));
    // The hole is 5 mm from the left and from below.
    assert_eq!(d.texts().filter(|t| *t == "5").count(), 2);
}

#[test]
fn shows_each_part_on_its_side() {
    let all = all(BOARD);
    assert!(has(&all[1], "R1") && !has(&all[1], "R2") && !has(&all[1], "Crossed out"));
    assert!(has(&all[2], "Crossed out, not fitted: R2") && !has(&all[2], "R1"));
    assert!(all.iter().all(|d| d.svg().contains("<svg")));
    assert!(ecad_drawing::as_pdf(&all).starts_with(b"%PDF"));
}

#[test]
fn draws_a_board_that_is_not_done() {
    let bare = r#"(kicad_pcb (version 20241229) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal)))"#;
    let all = all(bare);
    assert_eq!(all.len(), 1);
    assert!(has(&all[0], "The outline is not closed yet") && has(&all[0], "free to be chosen"));
}

/// Two rigid ends with a neck of film between them.
fn neck() -> Board {
    let text = "(kicad_pcb (version 20241229) (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" signal) \
        (6 \"In2.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (stackup \
        (layer \"F.Cu\" (type \"copper\") (thickness 0.035)) (layer \"dielectric 1\" (type \"prepreg\") (thickness 0.7) (material \"FR4\")) \
        (layer \"In1.Cu\" (type \"copper\") (thickness 0.018)) (layer \"dielectric 2\" (type \"core\") (thickness 0.05) (material \"Polyimide\")) \
        (layer \"In2.Cu\" (type \"copper\") (thickness 0.018)) (layer \"dielectric 3\" (type \"prepreg\") (thickness 0.7) (material \"FR4\")) \
        (layer \"B.Cu\" (type \"copper\") (thickness 0.035)))) (net 0 \"\") \
        (gr_rect (start 0 0) (end 60 20) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\")))";
    let mut board = Board::parse(text.to_owned()).unwrap();
    let mm = |x: i32, y: i32| ecad_geom::pt(x * 1_000_000, y * 1_000_000);
    let corners = [mm(20, 0), mm(40, 0), mm(40, 20), mm(20, 20)];
    let mut take = |plan: Result<ecad_flex::Plan, String>, board: &mut Board| {
        let plan = plan.unwrap();
        board.edit(plan.label, |e| plan.apply(e)).unwrap();
    };
    let plan = ecad_flex::add_area(&board, &corners, &ecad_flex::usual_layers(&board));
    take(plan, &mut board);
    let way = ecad_flex::Way { angle: 90.0, radius: Some(3_000_000), moves: false };
    let plan = ecad_flex::add_bend(&board, [mm(30, 0), mm(30, 20)], way);
    take(plan, &mut board);
    board
}

#[test]
fn a_board_that_bends_has_a_sheet_for_that() {
    let all = drawings(&neck(), "a", "2026-12-28");
    assert_eq!(all.len(), 2);
    let d = &all[1];
    let wanted = ["Flex 1, from the front", "In1.Cu", "Polyimide", "Coverlay", "Bend 1", "90°", "front", "once", "30, 0", "30, 20", "2 / 2"];
    let missing: Vec<&str> = wanted.into_iter().filter(|t| !has(d, t)).collect();
    assert!(missing.is_empty(), "{missing:?} in {:?}", d.texts().collect::<Vec<_>>());
    // What ends at the film is not among its layers.
    assert!(!has(d, "FR4") && !has(d, "F.Cu"));
}
