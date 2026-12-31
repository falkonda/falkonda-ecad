//! What is on a board against what factories make.

use ecad_board::{BLANK, Board, Layer};
use ecad_finish::{About, Suits, doubts, suits};

/// A board of 40 x `wide` mm with two pads joined by a track, and `more`.
fn board(wide: f64, track: f64, more: &str) -> Board {
    let body = format!(
        r#"(net 0 "") (net 1 "A") (net 2 "B")
        (gr_rect (start 0 0) (end 40 {wide}) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "e"))
        (footprint "x:pin" (layer "F.Cu") (uuid "a") (at 10 10)
          (pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu") (net 1 "A")))
        (footprint "x:pin" (layer "F.Cu") (uuid "b") (at 30 10)
          (pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu") (net 1 "A")))
        (segment (start 10 10) (end 30 10) (width {track}) (layer "F.Cu") (net 1) (uuid "t"))
        {more})"#
    );
    Board::parse(&(BLANK.trim_end().strip_suffix(')').unwrap().to_owned() + &body)).unwrap()
}

fn of(name: &str, all: &[Suits]) -> Suits {
    all.iter().find(|s| s.factory.name == name).unwrap().clone()
}

fn words(points: &[ecad_finish::Point]) -> Vec<&str> {
    points.iter().map(|p| p.text.as_str()).collect()
}

#[test]
fn an_ordinary_board_is_made_by_all_without_extra_cost() {
    for s in suits(&board(20.0, 0.25, "")).unwrap() {
        assert!(s.can(), "{s:?}");
        assert_eq!(words(&s.dearer), [""; 0]);
        assert_eq!(s.word(), "can make it");
    }
}

#[test]
fn a_thin_track_is_outside_of_some_and_dearer_at_others() {
    let b = board(20.0, 0.13, "");
    let all = suits(&b).unwrap();
    let osh = of("OSH Park", &all);
    assert_eq!(words(&osh.no), ["1 track of 0.13 mm. Its limit is 0.1524 mm"]);
    assert_eq!(osh.no[0].nodes, [b.tracks[0].node]);
    assert_eq!(osh.word(), "outside its limits");
    let aisler = of("AISLER", &all);
    assert!(aisler.can());
    assert_eq!(words(&aisler.dearer), ["1 track of 0.13 mm. It costs nothing extra from 0.2 mm"]);
    assert_eq!(of("JLCPCB", &all).word(), "can make it");
}

#[test]
fn looks_at_copper_and_not_at_the_rules_of_the_board() {
    // Two tracks 0.11 mm apart, and one 0.2 mm from the edge.
    let close = r#"(segment (start 5 15) (end 35 15) (width 0.2) (layer "B.Cu") (net 1) (uuid "p"))
        (segment (start 5 15.31) (end 35 15.31) (width 0.2) (layer "B.Cu") (net 2) (uuid "q"))
        (segment (start 5 19.68) (end 35 19.68) (width 0.2) (layer "B.Cu") (net 2) (uuid "r"))"#;
    let all = suits(&board(20.0, 0.25, close)).unwrap();
    assert_eq!(words(&of("JLCPCB", &all).no), [""; 0]);
    let pcbway = of("PCBWay", &all);
    let [edge] = &pcbway.no[..] else { panic!("{pcbway:?}") };
    assert!(edge.text.starts_with("1 piece of copper 0.") && edge.text.ends_with("Its limit is 0.25 mm"), "{edge:?}");
    let osh = of("OSH Park", &all);
    assert!(words(&osh.no).contains(&"1 gap of 0.11 mm between copper. Its limit is 0.1524 mm"), "{osh:?}");
}

#[test]
fn small_vias_and_large_boards_cost_more() {
    let vias = r#"(via (at 20 5) (size 0.4) (drill 0.2) (layers "F.Cu" "B.Cu") (net 1) (uuid "v"))
        (via (at 25 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "w"))"#;
    let all = suits(&board(900.0, 0.25, vias)).unwrap();
    let jlc = of("JLCPCB", &all);
    assert_eq!(words(&jlc.no), ["The board is 900 × 40 mm. The largest is 670 × 600 mm"]);
    assert!(jlc.dearer[0].text.starts_with("1 via is narrower than 0.45 mm"), "{jlc:?}");
    // 0.1 mm of copper around the hole is enough for one and not for the other.
    let pcbway = words(&of("PCBWay", &all).no).concat();
    assert_eq!(pcbway, "1 hole with only 0.1 mm of copper around it. Its limit is 0.15 mm");
}

#[test]
fn parts_on_both_sides_and_vias_that_end_inside() {
    let part = |at: &str, side: &str| {
        format!(r#"(footprint "x:two" (layer "{side}.Cu") (uuid "p{at}") (at {at}) (attr smd)
          (pad "1" smd rect (at 0 0) (size 1 1) (layers "{side}.Cu") (net 0 "")))"#)
    };
    let more = part("15 15", "F") + &part("18 15", "F") + &part("22 15", "B");
    let all = suits(&board(20.0, 0.25, &more)).unwrap();
    for s in &all {
        assert_eq!(s.dearer.len(), 1, "{s:?}");
        assert!(s.dearer[0].text.starts_with("1 part is soldered on the back"), "{s:?}");
        assert_eq!(s.dearer[0].nodes.len(), 1);
    }

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../scene/tests/everything.kicad_pcb");
    let all = suits(&Board::open(path.as_ref()).unwrap()).unwrap();
    assert!(words(&of("OSH Park", &all).no)[0].contains("only vias that go through"));
    assert!(words(&of("JLCPCB", &all).dearer)[0].starts_with("1 via ends inside the board"));
}

#[test]
fn film_has_limits_of_its_own() {
    let film = "(setup (stackup (layer \"F.Cu\" (type \"copper\") (thickness 0.012)) (layer \"dielectric 1\" (type \"core\") \
        (thickness 0.025) (material \"Polyimide\")) (layer \"B.Cu\" (type \"copper\") (thickness 0.012)))";
    let of = |b: &Board, name: &str| suits(b).unwrap().into_iter().find(|s| s.factory.name == name).unwrap();
    // 0.08 mm is too thin for a rigid board, but not for film with copper of 12 µm.
    assert!(!of(&board(20.0, 0.08, ""), "JLCPCB").can());
    let text = board(20.0, 0.08, "").doc.write(ecad_sexpr::Style::Normal);
    let mut b = Board::parse(text.replacen("(setup", film, 1)).unwrap();
    assert!(of(&b, "JLCPCB").no.iter().all(|p| !p.text.contains("track")), "{:?}", of(&b, "JLCPCB").no);
    assert!(of(&b, "AISLER").is_unknown);
    let corners = [(2, 2), (6, 2), (6, 6), (2, 6)].map(|(x, y)| ecad_geom::pt(x * 1_000_000, y * 1_000_000));
    let plan = ecad_flex::add_stiffener(&b, &corners, Layer::B_CU, ecad_flex::Material::Fr4, 500_000).unwrap();
    b.edit(plan.label, |e| plan.apply(e)).unwrap();
    let has = |name: &str, what: &str| of(&b, name).no.iter().any(|p| p.text.contains(what));
    assert!(has("JLCPCB", "Stiffener 1 is 0.5 mm thick. Of FR4 it has 0.1, 0.2, 0.4"), "{:?}", of(&b, "JLCPCB").no);
    assert!(has("OSH Park", "It glues on no plates") && !has("PCBWay", "Stiffener"));
}

#[test]
fn a_bend_that_cracks_is_told_before_the_files_are_made() {
    let film = "(setup (stackup (layer \"F.Cu\" (type \"copper\") (thickness 0.012)) (layer \"dielectric 1\" (type \"core\") \
        (thickness 0.025) (material \"Polyimide\")) (layer \"B.Cu\" (type \"copper\") (thickness 0.012)))";
    let text = board(20.0, 0.25, "").doc.write(ecad_sexpr::Style::Normal);
    let told = |radius: i32| -> Vec<String> {
        let mut b = Board::parse(text.replacen("(setup", film, 1)).unwrap();
        let line = [(20, -1), (20, 21)].map(|(x, y)| ecad_geom::pt(x * 1_000_000, y * 1_000_000));
        let plan = ecad_flex::add_bend(&b, line, ecad_flex::Way { angle: 90.0, radius: Some(radius), moves: false }).unwrap();
        b.edit(plan.label, |e| plan.apply(e)).unwrap();
        doubts(&b, false).into_iter().filter(|d| d.about == About::Bends).map(|d| d.text).collect()
    };
    assert_eq!(told(1_000_000), [""; 0]);
    let all = told(200_000);
    assert!(all.len() == 1 && all[0].starts_with("Bend 1 is too sharp: its radius is 0.2 mm"), "{all:?}");
}
