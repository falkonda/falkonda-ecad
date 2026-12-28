//! Copies of a board on one sheet.

use ecad_board::{BLANK, Board, Layer};
use ecad_geom::{MM, Nm};
use ecad_panel::{Cut, Panel, Wish, panel, settings};
use ecad_shape::closed::board_area;
use std::collections::HashSet;

/// Two pads and a track between them on an outline, and `more`.
fn board(edge: &str, more: &str) -> Board {
    let body = format!(
        r#"(net 1 "VCC") (net 2 "GND") {edge}
        (footprint "x:pin" (layer "F.Cu") (uuid "a") (at 10 10) (attr through_hole)
          (property "Reference" "J1" (at 0 -3 0) (layer "F.SilkS") (uuid "a1") (effects (font (size 1 1) (thickness 0.15))))
          (pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu") (net 1 "VCC") (uuid "a2")))
        (footprint "x:pin" (layer "F.Cu") (uuid "b") (at 30 10) (attr through_hole)
          (property "Reference" "J2" (at 0 -3 0) (layer "F.SilkS") (uuid "b1") (effects (font (size 1 1) (thickness 0.15))))
          (pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu") (net 1 "VCC") (uuid "b2")))
        (segment (start 10 10) (end 30 10) (width 0.5) (layer "F.Cu") (net 1) (uuid "t"))
        {more})"#
    );
    Board::parse(BLANK.trim_end().strip_suffix(')').unwrap().to_owned() + &body).unwrap()
}

const BOX: &str = r#"(gr_rect (start 0 0) (end 40 20) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "e"))"#;

fn is_whole(p: &Panel) {
    let area = board_area(&p.board, 5_000);
    assert!(area.is_good, "{:?}", area.faults);
    assert_eq!(area.area.polygons.len(), 1, "all hangs together");
    let (w, h) = area.area.bounds().size();
    assert_eq!((w, h), (i64::from(p.plan.size().x), i64::from(p.plan.size().y)));
}

#[test]
fn a_plain_board_gets_grooves_and_strips() {
    let p = panel(&board(BOX, ""), &Wish::default()).unwrap();
    assert_eq!((p.plan.across, p.plan.down, p.plan.cut), (2, 5, Cut::Score));
    assert_eq!((p.plan.size().x, p.plan.size().y), (80 * MM + 10 * MM, 100 * MM));
    is_whole(&p);
    // Between the boards, and between them and the strips along the longer sides.
    assert_eq!(p.plan.scores.len(), 3 + 4);
    for [a, b] in &p.plan.scores {
        let b_ = p.plan.bounds;
        let is_across = a.x == b_.min.x && b.x == b_.max.x || a.y == b_.min.y && b.y == b_.max.y;
        assert!(is_across, "grooves go from edge to edge");
    }
    assert_eq!((p.plan.marks.len(), p.plan.pins.len()), (3, 4));

    // For the factory they lie on the layer of the edge, in the file on that of comments.
    let on = |b: &Board, l: Layer| b.shapes.iter().filter(|s| s.layers.contains(l)).count();
    assert_eq!((on(&p.board, Layer::CMTS), on(&p.board, Layer::EDGE)), (7, 1));
    let milled = ecad_panel::for_the_mill(&p.board).unwrap();
    assert_eq!((on(&milled, Layer::CMTS), on(&milled, Layer::EDGE)), (0, 8));
    assert!(ecad_panel::for_the_mill(&board(BOX, "")).is_none());
}

#[test]
fn copies_have_names_and_nets_of_their_own_but_the_same_print() {
    let b = board(BOX, "");
    let p = panel(&b, &Wish { across: Some(2), down: Some(1), ..Wish::default() }).unwrap();
    let names: HashSet<&str> = p.board.footprints.iter().map(|f| f.reference()).collect();
    for name in ["1-J1", "1-J2", "2-J1", "2-J2"] {
        assert!(names.contains(name), "{names:?}");
    }
    let printed = |b: &Board, f: usize| {
        let of = &b.footprints[f];
        let t = of.texts.iter().find(|t| t.visible && t.layer == Layer::F_SILK).unwrap();
        (t.text.clone(), t.position, t.size)
    };
    assert_eq!(printed(&p.board, 0), printed(&b, 0));
    assert_eq!(p.board.tracks.len(), 2);
    let nets: Vec<&str> = p.board.tracks.iter().map(|t| p.board.nets[t.net.0 as usize].as_str()).collect();
    assert_eq!(nets, ["1-VCC", "2-VCC"]);
    let by = p.board.tracks[1].start - p.board.tracks[0].start;
    assert_eq!(by, p.plan.shifts[1]);
    assert!(!p.board.nets.iter().any(|n| n == "VCC"), "{:?}", p.board.nets);
    // It can be saved and read again.
    let again = Board::parse(p.board.doc.write(ecad_sexpr::Style::Normal)).unwrap();
    assert_eq!(again.footprints.len(), p.board.footprints.len());
    let ids: HashSet<String> = again.footprints.iter().filter_map(|f| ecad_edit::id(&again.doc, f.node)).collect();
    assert_eq!(ids.len(), again.footprints.len(), "no two things have the same id");
}

#[test]
fn a_round_board_hangs_on_bridges() {
    let round = r#"(gr_circle (center 20 10) (end 20 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "e"))"#;
    let p = panel(&board(round, ""), &Wish::default()).unwrap();
    assert_eq!(p.plan.cut, Cut::Tabs);
    assert!(p.says[1].contains("not a plain rectangle"), "{:?}", p.says);
    is_whole(&p);
    assert!(p.plan.tabs.iter().all(|t| t.holes.len() == 5 || t.holes.len() == 10));
    // The boards themselves lose nothing.
    let one = board_area(&board(round, ""), 5_000).area.area();
    for by in &p.plan.shifts {
        let mut own = board_area(&board(round, ""), 5_000).area;
        own.shift(*by);
        own.intersect(&p.plan.sheet);
        assert!((own.area() / one - 1.0).abs() < 1e-3);
    }
}

#[test]
fn bridges_keep_away_from_parts_and_copper() {
    // A plug that stands out over the right edge by 3 mm.
    let plug = r#"(footprint "x:plug" (layer "F.Cu") (uuid "p") (at 38 10)
        (fp_rect (start -4 -4) (end 5 4) (stroke (width 0.1) (type solid)) (fill none) (layer "F.Fab") (uuid "p1"))
        (pad "1" smd rect (at -3 0) (size 1 1) (layers "F.Cu") (uuid "p2")))"#;
    let p = panel(&board(BOX, plug), &Wish { across: Some(2), down: Some(2), ..Wish::default() }).unwrap();
    assert_eq!(p.plan.cut, Cut::Tabs);
    is_whole(&p);
    let gap = p.plan.shifts[1].x - 40 * MM;
    assert_eq!(gap, 4 * MM, "3 mm of the plug and 1 mm of air");
    assert!(p.says.iter().any(|s| s.contains("stand out")), "{:?}", p.says);
    for t in p.plan.tabs.iter().filter(|t| t.from.y == t.to.y && t.from.x > 0) {
        let y = t.from.y.rem_euclid(p.plan.shifts[2].y);
        assert!(!(4 * MM..16 * MM).contains(&y), "a bridge lies below the plug at {y}");
    }
}

#[test]
fn what_a_person_wants_counts() {
    let b = board(BOX, "");
    let wish = Wish { across: Some(3), down: Some(1), cut: Some(Cut::Tabs), rails: Some(false) };
    let p = panel(&b, &wish).unwrap();
    assert_eq!((p.plan.across, p.plan.down, p.plan.cut, p.plan.has_rails), (3, 1, Cut::Tabs, false));
    assert_eq!((p.plan.marks.len(), p.plan.pins.len()), (0, 0));
    assert_eq!(p.plan.size().x, 3 * 40 * MM + 2 * 2 * MM);
    is_whole(&p);

    // One board alone, only for the strips.
    let one = panel(&b, &Wish { across: Some(1), down: Some(1), ..Wish::default() }).unwrap();
    assert_eq!(one.plan.count(), 1);
    is_whole(&one);

    assert!(panel(&b, &Wish { across: Some(1000), down: Some(1000), ..Wish::default() }).is_err());
    assert!(panel(&board("", ""), &Wish::default()).unwrap_err().contains("outline"));
}

#[test]
fn holes_in_the_board_stay_open() {
    let hole = r#"(gr_circle (center 20 15) (end 20 16) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "h"))"#;
    for cut in [Cut::Score, Cut::Tabs] {
        let p = panel(&board(BOX, hole), &Wish { cut: Some(cut), ..Wish::default() }).unwrap();
        is_whole(&p);
        let small = |r: &&ecad_poly::Ring| ecad_poly::ring_area(r).abs() < 4.0 * f64::from(MM as Nm).powi(2);
        assert_eq!(p.plan.sheet.rings().filter(small).count(), p.plan.count(), "{cut:?}");
    }
}

#[test]
fn rules_for_a_net_hold_on_each_copy() {
    let text = r#"{ "net_settings": { "classes": [{ "name": "Default" }],
        "netclass_patterns": [{ "netclass": "Wide", "pattern": "+5V" }],
        "netclass_assignments": { "GND": ["Wide"] } }, "mine": 1 }"#;
    let now: serde_json::Value = serde_json::from_str(&settings(text, 2).unwrap()).unwrap();
    let patterns = now["net_settings"]["netclass_patterns"].as_array().unwrap();
    let patterns: Vec<&str> = patterns.iter().map(|p| p["pattern"].as_str().unwrap()).collect();
    assert_eq!(patterns, ["1-+5V", "2-+5V"]);
    assert_eq!(now["net_settings"]["netclass_assignments"]["2-GND"][0], "Wide");
    assert_eq!(now["mine"], 1);
}
