use ecad_board::{Board, Layer};
use ecad_fab::{GerberOptions, Job, Stamp, gerbers};
use ecad_flex::{Material, Plan, Way, add_area, add_bend, add_stiffener, usual_layers};
use ecad_geom::{Pt, pt};

const RIGID: &str = "(kicad_pcb (version 20241229) (general (thickness 1.6)) (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" signal) \
    (6 \"In2.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (net 0 \"\") \
    (gr_rect (start 0 0) (end 60 20) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\")))";

fn mm(x: i32, y: i32) -> Pt {
    pt(x * 1_000_000, y * 1_000_000)
}

fn take(board: &mut Board, plan: Result<Plan, String>) {
    let plan = plan.unwrap();
    board.edit(plan.label, |e| plan.apply(e)).unwrap();
}

fn files(board: &Board) -> Vec<ecad_fab::File> {
    let stamp = Stamp { program: "x".into(), version: "1".into(), time: "2026-12-30T10:00:00".into() };
    gerbers(&Job { board, name: "a", stamp: &stamp }, &GerberOptions::to_make())
}

#[test]
fn what_bends_has_files_of_its_own() {
    let mut board = Board::parse(RIGID.to_owned()).unwrap();
    let before = files(&board).len();
    let plan = add_area(&board, &[mm(20, 0), mm(40, 0), mm(40, 20), mm(20, 20)], &usual_layers(&board));
    take(&mut board, plan);
    let plan = add_bend(&board, [mm(30, 0), mm(30, 20)], Way { angle: 90.0, radius: Some(3_000_000), moves: false });
    take(&mut board, plan);
    for y in [2, 12] {
        let corners = [mm(21, y), mm(23, y), mm(23, y + 4), mm(21, y + 4)];
        let plan = add_stiffener(&board, &corners, Layer::B_CU, Material::Polyimide, 200_000);
        take(&mut board, plan);
    }
    let files = files(&board);
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    let own = ["a-Flexible.gbr", "a-Bends.gbr", "a-Stiffener_Back_Polyimide_0.2mm.gbr"];
    assert_eq!(files.len(), before + 3, "{names:?}");
    let text = |name: &str| &files.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{name} in {names:?}")).text;
    // Filled areas, one for the neck and one for each plate. Bends are lines.
    assert_eq!(own.map(|n| text(n).matches("G36*").count()), [1, 0, 2]);
    assert!(text(own[1]).contains("X30000000Y0D02*") || text(own[1]).contains("X30000000Y-20000000D02*"), "{}", text(own[1]));
    let list = &files.last().unwrap().text;
    for (name, function) in own.iter().zip(["Other,Flexible parts", "Other,Bend lines", "Other,Stiffener Back Polyimide 0.2 mm"]) {
        assert!(text(name).contains(&format!("%TF.FileFunction,{function}*%")), "{function}");
        assert!(list.contains(name) && list.contains(function), "{list}");
    }
}
