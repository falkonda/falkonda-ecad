//! From a schematic to a finished board without drawing anything on it.

use crate::person::Person;
use ecad_app::app::Command;
use ecad_board::Layer;
use ecad_guide::{Stage, State};
use std::time::Duration;

impl Person {
    pub fn waits_until(&mut self, what: &str, is_so: impl Fn(&Person) -> bool) {
        for _ in 0..60_000 {
            if is_so(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
            self.wait(0.01);
        }
        panic!("never: {what}");
    }
}

const PAIR: &str = r#"(kicad_pcb (version 20260206) (generator "x") (general (thickness 1.6))
    (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
    (footprint "R:R" (layer "F.Cu") (at 10 30) (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
        (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "B")))
    (footprint "R:R" (layer "F.Cu") (at 90 30) (property "Reference" "R2" (at 0 0) (layer "F.SilkS"))
        (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "B"))))"#;

#[test]
fn parts_are_placed_and_one_undo_takes_it_back() {
    use ecad_app::{document::Document, input::Key};
    let board = ecad_board::Board::parse(PAIR).unwrap();
    let mut p = Person::at(Document::new("pair.kicad_pcb".into(), board));
    p.waits_for_the_path();
    assert_eq!(p.app.guide.path().unwrap().step(Stage::Placement).state, State::Open);
    let apart = |p: &Person| {
        let f = &p.doc().board.footprints;
        f[0].transform.translate.distance(f[1].transform.translate)
    };
    let before = apart(&p);
    p.app.run(Command::Arrange);
    p.waits_until("the parts are placed", |p| apart(p) < before / 4.0);
    p.waits_for_the_path();
    assert_eq!(p.app.guide.path().unwrap().step(Stage::Placement).state, State::Done);

    // No track comes along, also not once the router knows how good each layout is.
    p.waits_until("all is known", |p| p.app.layouts_wait() == Some((false, true)));
    assert!(p.doc().board.tracks.is_empty());

    // Another layout takes the place of the first, and is one step as well.
    p.app.choose_layout(1);
    assert!(apart(&p) < before / 4.0);
    assert!(p.doc().board.tracks.is_empty());

    // Routing lays the tracks and moves no part.
    let places = |p: &Person| {
        let all = p.doc().board.footprints.iter();
        all.map(|f| (f.transform.translate, f.side)).collect::<Vec<_>>()
    };
    let placed = places(&p);
    p.app.run(Command::Route);
    p.waits_until("the tracks are there", |p| p.doc().board.tracks.len() > 1);
    assert_eq!(places(&p), placed);
    // They can be taken off again, once the search is over.
    p.clicks_button("with tracks");
    p.waits_until("they are gone", |p| p.doc().board.tracks.is_empty());
    assert_eq!(places(&p), placed);
    p.clicks_button("Route: lay the tracks");
    p.waits_until("the tracks are back", |p| p.doc().board.tracks.len() > 1);
    p.command('z');
    assert_eq!(apart(&p), before);
    assert_eq!(p.doc().board.tracks.len(), 0);
    p.presses(Key::Escape);
}

/// Ground belongs to the tracks: it comes whether the parts were placed by the app or by hand.
#[test]
fn a_new_board_gets_ground_with_its_tracks() {
    use ecad_app::document::Document;
    let part = |i: i32, a: &str, b: &str| {
        format!(
            r#"(footprint "R:R" (layer "F.Cu") (at {} 30) (property "Reference" "R{i}" (at 0 0) (layer "F.SilkS"))
            (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "{a}")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "{b}")))"#,
            10 * i
        )
    };
    let parts = part(1, "A", "GND") + &part(2, "A", "GND") + &part(3, "A", "GND");
    let end = PAIR.find("(footprint").unwrap();
    let text = format!("{}{parts})", &PAIR[..end]);
    let board = ecad_board::Board::parse(&text).unwrap();
    let mut p = Person::at(Document::new("ground.kicad_pcb".into(), board));
    p.app.run(Command::Arrange);
    p.waits_until("it is placed", |p| !p.doc().board.shapes.is_empty());
    p.waits_until("all is known", |p| p.app.layouts_wait() == Some((false, true)));
    assert!(p.doc().board.zones.is_empty() && p.doc().board.tracks.is_empty());
    let is_routed = |p: &Person| {
        let board = &p.doc().board;
        !board.tracks.is_empty() && board.zones.iter().any(|z| !z.fills.is_empty())
    };
    p.app.run(Command::Route);
    p.waits_until("it is routed", is_routed);
    assert_eq!(p.doc().board.zones.len(), 2, "on both sides");
    p.command('z');
    let board = &p.doc().board;
    assert!(board.zones.is_empty() && board.tracks.is_empty() && board.shapes.is_empty());

    // The same with an edge and places that a person gave it.
    let edge = r#"(gr_rect (start 0 10) (end 60 50) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))"#;
    let own = format!("{}{edge})", &text[..text.len() - 1]);
    let board = ecad_board::Board::parse(&own).unwrap();
    let mut p = Person::at(Document::new("by-hand.kicad_pcb".into(), board));
    p.app.run(Command::Route);
    p.waits_until("it is routed", is_routed);
    assert_eq!(p.doc().board.zones.len(), 2);
    p.command('z');
    assert!(p.doc().board.zones.is_empty() && p.doc().board.tracks.is_empty());
}

#[test]
fn a_board_with_tracks_stays_until_another_is_picked() {
    use ecad_app::document::Document;
    let edge = r#"(gr_rect (start 0 0) (end 100 60) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))"#;
    let track = r#"(segment (start 9 30) (end 89 30) (width 0.2) (layer "B.Cu") (net "A") (uuid "00000000-0000-0000-0000-000000000001"))"#;
    let text = format!("{}{edge}{track})", &PAIR[..PAIR.len() - 1]);
    let board = ecad_board::Board::parse(&text).unwrap();
    let mut p = Person::at(Document::new("mine.kicad_pcb".into(), board));
    let text = |p: &Person| p.doc().board.doc.write(Default::default());
    let mine = text(&p);
    p.app.run(Command::Arrange);
    p.waits_until("all is known", |p| p.app.layouts_wait() == Some((true, true)));
    assert_eq!(text(&p), mine);
    // First come layouts within its edge, and then a much smaller board.
    let sizes = p.app.layout_sizes();
    assert_eq!(sizes[0], "100 × 60 mm");
    let last = sizes.last().unwrap();
    assert!(!last.starts_with("100"), "{sizes:?}");
    p.app.choose_layout(sizes.len() - 1);
    let width = ecad_shape::closed::board_area(&p.doc().board, 10_000).area.bounds().size().0;
    assert!(width < 40_000_000, "{width}");
    assert_eq!(p.doc().board.shapes.len(), 1, "the old edge is gone");
    p.app.keep_own_layout();
    assert_eq!(text(&p), mine);

    p.app.choose_layout(0);
    assert_eq!(p.app.layouts_wait(), Some((false, true)));
    assert_ne!(text(&p), mine);
    p.app.keep_own_layout();
    assert_eq!(p.app.layouts_wait(), Some((true, true)));
    assert_eq!(text(&p), mine);

    // An undo is the same, and the layouts are still there.
    p.app.choose_layout(1);
    p.command('z');
    p.wait(0.1);
    assert_eq!(p.app.layouts_wait(), Some((true, true)));
    assert_eq!(text(&p), mine);
}

/// A part that came from the schematic later still stands beside the board. That one is nothing to stay
/// with, and if it is too small for all, one that is large enough takes its place.
#[test]
fn a_board_that_lacks_a_part_gives_way() {
    use ecad_app::document::Document;
    let edge = r#"(gr_rect (start 7.6 28.8) (end 12.4 31.2) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))"#;
    let track = r#"(segment (start 9 30) (end 10 30) (width 0.2) (layer "B.Cu") (net "A") (uuid "00000000-0000-0000-0000-000000000001"))"#;
    let text = format!("{}{edge}{track})", &PAIR[..PAIR.len() - 1]);
    let board = ecad_board::Board::parse(&text).unwrap();
    let mut p = Person::at(Document::new("small.kicad_pcb".into(), board));
    p.app.run(Command::Arrange);
    p.waits_until("all is known", |p| p.app.layouts_wait() == Some((false, true)));
    let area = ecad_shape::closed::board_area(&p.doc().board, 10_000).area;
    let pads = p.doc().board.footprints.iter().flat_map(|f| &f.pads);
    assert!(pads.into_iter().all(|q| area.contains(q.position)), "{:?}", p.app.layout_words());
    assert!(area.bounds().size().1 > 2_400_000, "{:?}", p.app.layout_words());

    // The old one is one click away, and in view.
    p.command('z');
    p.wait(2.0);
    assert_eq!(p.app.layouts_wait(), Some((true, true)));
    let at = p.app.camera.to_screen([10e6, 30e6]);
    let [w, h] = p.app.camera.size();
    assert!(at[0] > 0.0 && at[0] < w && at[1] > 0.0 && at[1] < h, "{at:?}");
}

/// The first layouts are there soon, and smaller ones follow. What somebody picks meanwhile stays.
#[test]
fn a_new_board_gets_smaller_while_one_looks() {
    use ecad_app::document::Document;
    // Without printed names, which would decide how small it gets.
    let parts: String = (0..40)
        .map(|i| {
            format!(
                r#"(footprint "R:R" (layer "F.Cu") (at {} 30) (property "Reference" "R{i}" (at 0 0) (layer "F.Fab"))
                (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "N{i}")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "N{}")))"#,
                10 * i,
                (i + 1) % 40
            )
        })
        .collect();
    let end = PAIR.find("(footprint").unwrap();
    let text = format!("{}{parts})", &PAIR[..end]);
    let new = || {
        let board = ecad_board::Board::parse(&text).unwrap();
        let mut p = Person::at(Document::new("ring.kicad_pcb".into(), board));
        p.app.run(Command::Arrange);
        p.waits_until("it is placed", |p| !p.doc().board.shapes.is_empty());
        p
    };
    let area = |p: &Person| {
        let edge = ecad_shape::closed::board_area(&p.doc().board, 10_000);
        edge.area.area() / 1e12
    };
    let mut p = new();
    let first = area(&p);
    let said = std::cell::RefCell::new(Vec::<String>::new());
    p.waits_until("all is known", |p| {
        let is_known = p.app.layouts_wait() == Some((false, true));
        assert_eq!(is_known, p.app.layouts_finished(), "it says that it is finished only then");
        said.borrow_mut().extend(p.app.layouts_search().map(|w| w[0].clone()));
        is_known
    });
    let said = said.into_inner();
    assert!(!said.iter().any(|s| s.contains('%')), "{said:?}");
    assert!(said.iter().any(|s| s == "Try 2 of at most 24: a smaller board"), "{said:?}");
    // The search with parts on the back counts on.
    let tries: Vec<u32> = said.iter().filter_map(|s| s.split(' ').nth(1)?.parse().ok()).collect();
    assert!(tries.is_sorted() && tries.last() > Some(&6), "{:?}", tries.last());
    assert!(area(&p) < 0.9 * first, "{first} {}", area(&p));
    // One with parts on the back is smaller still. It is there to pick, and goes away with "Top only".
    let on_back = |p: &Person| p.doc().board.footprints.iter().filter(|f| f.side == Layer::B_CU).count();
    let words = p.app.layout_words();
    let small = words.iter().position(|w| w.contains("on the back")).expect("one with parts on the back");
    assert!(small > 0 && on_back(&p) == 0, "{words:?}");
    let front = area(&p);
    p.app.choose_layout(small);
    p.wait(0.3);
    assert!(on_back(&p) > 0 && area(&p) <= 0.86 * front, "{front} {}", area(&p));
    p.app.show_front_only(true);
    p.wait(0.3);
    assert!(on_back(&p) == 0 && p.app.place_of_layout(small).is_none());

    let mut p = new();
    p.app.choose_layout(1);
    let picked = p.doc().board.doc.write(Default::default());
    p.waits_until("all is known", |p| p.app.layouts_wait().is_some_and(|l| l.1));
    assert_eq!(p.doc().board.doc.write(Default::default()), picked);
}
