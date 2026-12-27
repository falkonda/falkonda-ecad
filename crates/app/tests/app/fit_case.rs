//! The board follows its case: size, height and the places of its plugs.

use crate::keep::{finished, noted, place, said};
use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Document;
use ecad_app::fit_case::{Order, Plug};
use ecad_board::Board;
use ecad_outline::find;

const HAND: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND")
  (gr_rect (start 0 0) (end 60 40) (stroke (width 0.05)) (layer "Edge.Cuts"))
  (segment (start 20 20) (end 25 20) (width 0.2) (layer "F.Cu") (net 1))
  (footprint "R" (layer "F.Cu") (at 20 20)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND")))
  (footprint "R" (layer "F.Cu") (at 40 20)
    (property "Reference" "R2" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND"))))"#;

pub(crate) fn hand() -> Person {
    Person::at(Document::new("board.kicad_pcb".into(), Board::parse(HAND).unwrap()))
}

fn shape(p: &Person) -> Option<String> {
    find(&p.doc().board)?.form.map(|f| f.to_string())
}

fn order(size: Option<[f64; 2]>, places: &[(&str, &str)]) -> Order {
    let plug =
        |(r, w): &(&str, &str)| Plug { part: r.to_string(), to: w.parse().unwrap(), by: None };
    let plugs = places.iter().map(plug).collect();
    Order { size, plugs, ..Order::default() }
}

#[test]
fn a_board_made_by_hand_only_changes_where_it_has_to() {
    let mut p = hand();
    let before = place(&p, "R2");
    p.app.fit_case(order(Some([50.0, 36.0]), &[("R1", "at 10 10")]));
    assert_eq!(shape(&p).as_deref(), Some("50x36"));
    // The middle stays, so the board is from 5 to 55 and from 2 to 38.
    p.waits_until("it is there", |p| place(p, "R1").0 == ecad_geom::pt(15_000_000, 12_000_000));
    assert_eq!(place(&p, "R2"), before);
    // The way back ends where it began.
    for _ in 0..4 {
        p.app.run(Command::Undo);
    }
    assert_eq!(shape(&p).as_deref(), Some("60x40"));
    assert_eq!((place(&p, "R1").0, said(&p, "R1")), (ecad_geom::pt(20_000_000, 20_000_000), None));
}

#[test]
fn what_fits_already_stays() {
    let mut p = hand();
    p.app.fit_case(order(Some([60.0, 40.0]), &[]));
    assert!(!p.doc().is_unsaved());
    assert_eq!(p.app.notice.as_ref().unwrap().text, "The board fits its case already");
    p.app.fit_case(order(None, &[("X9", "left edge")]));
    assert!(!p.doc().is_unsaved());
    assert_eq!(p.app.notice.as_ref().unwrap().text, "X9 is not on this board any more");
}

#[test]
fn a_board_we_made_is_made_anew_for_its_case() {
    let (mut p, dir) = finished("fit-case");
    p.app.fit_case(Order {
        tall: [Some(12.0), None],
        ..order(Some([45.0, 35.0]), &[("R1", "at 8 9")])
    });
    p.waits_until("it is made", |p| !p.app.is_making_whole());
    p.wait(0.1);
    assert_eq!(shape(&p).as_deref(), Some("45x35"));
    let edge = find(&p.doc().board).unwrap().bounds;
    assert_eq!(place(&p, "R1").0, edge.min + ecad_geom::pt(8_000_000, 9_000_000));
    assert_eq!(noted(&mut p, "R1").as_deref(), Some("at 8 9"));
    let project = std::fs::read_to_string(p.doc().path.with_extension("kicad_pro")).unwrap();
    assert!(project.contains(r#""MAX_HEIGHT_FRONT": "12""#), "{project}");
    std::fs::remove_dir_all(dir).unwrap();
}

const PLUG: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user) (47 "F.CrtYd" user))
  (net 0 "") (net 1 "GND")
  (gr_rect (start 0 0) (end 60 40) (stroke (width 0.05)) (layer "Edge.Cuts"))
  (segment (start 20 36) (end 20 25) (width 0.2) (layer "F.Cu") (net 1))
  (segment (start 20 25) (end 40 20) (width 0.2) (layer "F.Cu") (net 1))
  (footprint "MountingHole:MountingHole_3.2mm_M3" (layer "F.Cu") (at 56 36)
    (property "Reference" "H1" (at 0 0) (layer "F.SilkS"))
    (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask")))
  (footprint "Connector_USB:USB" (layer "F.Cu") (at 20 36)
    (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
    (fp_rect (start -4 -3) (end 4 4) (stroke (width 0.05)) (layer "F.CrtYd"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND")))
  (footprint "R" (layer "F.Cu") (at 40 20)
    (property "Reference" "R2" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND"))))"#;

#[test]
fn holes_and_plugs_stay_at_their_edge_and_tracks_go_along() {
    let mut p = Person::at(Document::new("board.kicad_pcb".into(), Board::parse(PLUG).unwrap()));
    let at = |p: &Person, name| {
        let (at, _) = place(p, name);
        (f64::from(at.x) / 1e6, f64::from(at.y) / 1e6)
    };
    // From -10 to 70 and from -5 to 45, and the plug goes 5 mm to the right.
    let to = "bottom edge 35".parse().unwrap();
    let plug = Plug { part: "J1".into(), to, by: Some(5.0) };
    p.app.fit_case(Order { size: Some([80.0, 50.0]), plugs: vec![plug], ..Order::default() });
    assert_eq!(
        (at(&p, "H1"), at(&p, "J1"), at(&p, "R2")),
        ((66.0, 41.0), (25.0, 41.0), (40.0, 20.0))
    );
    assert_eq!(said(&p, "J1").as_deref(), Some("bottom edge 35"));
    assert!(p.app.works_on().is_none());
    // The track still ends on it.
    let ends = p.doc().board.tracks.iter().flat_map(|t| [t.start, t.end]);
    assert!(ends.clone().any(|e| e == place(&p, "J1").0), "{:?}", ends.collect::<Vec<_>>());
    // All of it is one step.
    p.app.run(Command::Undo);
    assert_eq!(
        (at(&p, "H1"), at(&p, "J1"), shape(&p).as_deref()),
        ((56.0, 36.0), (20.0, 36.0), Some("60x40"))
    );
}
