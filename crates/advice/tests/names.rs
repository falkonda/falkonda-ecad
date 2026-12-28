//! Names of parts that nobody finds once the board is soldered.

use ecad_board::Board;
use ecad_roles::Roles;

/// Two resistors, a button and a test point, with the name of the first resistor and of the test point as asked.
fn board(name_of_r1: &str, name_of_tp1: &str) -> Board {
    let part = |name: &str, lib: &str, at: &str, half: f64, reach: f64, label: &str| {
        let pad = |number: &str, x: f64| format!(r#"(pad "{number}" smd rect (at {x} 0) (size 0.8 0.8) (layers "F.Cu") (net "{name}-{number}"))"#);
        format!(r#"(footprint "{lib}" (layer "F.Cu") (at {at})
            (property "Reference" "{name}" (at {label} 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
            (fp_rect (start -{half} -{half}) (end {half} {half}) (stroke (width 0.1) (type solid)) (fill no) (layer "F.Fab")) {}{})"#, pad("1", -reach), pad("2", reach))
    };
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 50 40) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {}{}{}{})"#,
        part("R1", "Resistor_SMD:R_0603", "10 10", 0.8, 0.8, name_of_r1), part("R2", "Resistor_SMD:R_0603", "40 30", 0.8, 0.8, "0 -2"),
        part("SW1", "Button_Switch_SMD:SW_Push", "16 10", 3.0, 3.0, "0 -4.5"), part("TP1", "TestPoint:TestPoint_Pad_D1.5mm", "30 30", 0.7, 0.2, name_of_tp1),
    )).unwrap()
}

fn titles(board: &Board) -> Vec<String> {
    let all = ecad_advice::names(board, &Roles::of(board));
    all.into_iter().filter(|t| t.key == "name-unseen").map(|t| t.title).collect()
}

#[test]
fn names_beside_their_parts_are_fine() {
    assert!(titles(&board("0 -2", "0 -2")).is_empty());
    // Far away, but nothing else is there.
    assert!(titles(&board("0 -2", "0 6")).is_empty());
}

#[test]
fn a_name_under_a_button_is_told_and_repaired() {
    let mut board = board("6 0", "0 -2");
    let tip = ecad_advice::names(&board, &Roles::of(&board)).into_iter().find(|t| t.key == "name-unseen").expect("no tip");
    assert_eq!(tip.title, "The name R1 lies under SW1");
    let ecad_guide::Change::Board(change) = tip.fix.expect("no fix").change else { panic!("not of a board") };
    board.edit("Fix", |e| change(e)).unwrap();
    assert!(titles(&board).is_empty());
}

#[test]
fn the_name_of_a_test_point_beside_another_part_is_told() {
    assert_eq!(titles(&board("0 -2", "9 1")), ["The name TP1 is far from its part"]);
}
