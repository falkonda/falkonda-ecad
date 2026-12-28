//! Changing symbols by hand.

use ecad_draft::{NewShape, PinChange, SymbolDraft, Words};
use ecad_geom::{Pt, pt};
use ecad_package::{Pin, Side, Symbol};

const MM: i32 = 1_000_000;

fn made(names: &[&str]) -> SymbolDraft {
    let pin = |(i, n): (usize, &&str)| Pin::new(&(i + 1).to_string(), n);
    let pins = names.iter().enumerate().map(pin).collect();
    let text = Symbol { name: "ABC1".into(), pins, ..Symbol::default() }.make().unwrap().text;
    SymbolDraft::read(&text, None).unwrap()
}

fn chip() -> SymbolDraft {
    made(&["VIN", "GND", "EN", "FB", "SW"])
}

fn named(name: &str) -> PinChange {
    PinChange { name: Some(name.to_owned()), ..PinChange::default() }
}

#[test]
fn a_pin_is_changed_and_brought_back() {
    let mut s = chip();
    let before = s.draft.write();
    let en = s.numbered("3").unwrap();
    let change = PinChange { kind: Some("power in".into()), look: Some("inverted".into()), ..named("~{SHDN}") };
    s.change(&[en.node], &change).unwrap();
    let pin = s.numbered("3").unwrap();
    assert_eq!((&*pin.name, &*pin.kind, &*pin.look), ("~{SHDN}", "power_in", "inverted"));
    assert_eq!((pin.at, pin.side), (en.at, en.side));
    assert!(s.draft.is_changed());
    let after = s.draft.write();
    assert_eq!(s.draft.undo().as_deref(), Some("Change a pin"));
    assert!(s.draft.write() == before && !s.draft.is_changed());
    s.draft.redo().unwrap();
    assert_eq!(s.draft.write(), after);

    // Wrong things are refused with a reason, and leave no trace.
    let number = |n: &str| PinChange { number: Some(n.into()), ..PinChange::default() };
    assert_eq!(s.change(&[pin.node], &number("4")).unwrap_err().0, "Pin 4 is there already, as FB");
    let odd = PinChange { kind: Some("sideways".into()), ..PinChange::default() };
    assert!(s.change(&[pin.node], &odd).unwrap_err().0.contains("no kind of pin"));
    assert_eq!(s.draft.write(), after);
    s.change(&[pin.node], &number("9")).unwrap();
    assert!(s.numbered("9").is_some() && s.numbered("3").is_none());
}

#[test]
fn a_pin_goes_to_another_side_and_the_box_grows() {
    let mut s = chip();
    let height = |s: &SymbolDraft| {
        let b = s.marks().into_iter().find(|m| m.what == "rectangle").unwrap();
        (b.points[0].y - b.points[1].y).abs()
    };
    let first = height(&s);
    let mut names = Vec::new();
    for i in 0..12 {
        let change = PinChange { side: Some(Side::Left), ..named(&format!("IN{i}")) };
        names.push(s.add_pin(1, &change).unwrap());
    }
    assert!(height(&s) > first);
    assert!(s.mistakes().is_empty(), "{:?}", s.mistakes());
    // All stand at the edge of the box.
    let body = s.marks().into_iter().find(|m| m.what == "rectangle").unwrap();
    let (low, high) = (body.points[0].y.min(body.points[1].y), body.points[0].y.max(body.points[1].y));
    let left = body.points[0].x.min(body.points[1].x);
    for pin in s.pins() {
        let at = pin.inner();
        match pin.side {
            Side::Left => assert!(at.x == left && at.y > low && at.y < high, "{pin:?}"),
            Side::Bottom => assert_eq!(at.y, high),
            Side::Top => assert_eq!(at.y, low),
            Side::Right => assert!(at.y > low && at.y < high),
        }
    }
    let sw = s.numbered("5").unwrap();
    for side in [Side::Right, Side::Top] {
        s.change(&[sw.node], &PinChange { side: Some(side), ..PinChange::default() }).unwrap();
        assert_eq!(s.pin(sw.node).unwrap().side, side);
    }
    assert!(s.mistakes().is_empty(), "{:?}", s.mistakes());
    // One step each, however much moved.
    for _ in 0..14 {
        s.draft.undo().unwrap();
    }
    assert!(!s.draft.can_undo() && !s.draft.is_changed());
}

#[test]
fn what_is_dragged_is_one_step() {
    let mut s = chip();
    let before = s.draft.write();
    let en = s.numbered("3").unwrap();
    for i in 0..5 {
        s.shift(&[en.node], pt(0, 1_270_000)).unwrap();
        if i > 0 {
            s.draft.join();
        }
    }
    assert_eq!(s.pin(en.node).unwrap().at, en.at + pt(0, 5 * 1_270_000));
    s.draft.undo().unwrap();
    assert_eq!(s.draft.write(), before);
    assert!(!s.draft.can_undo());
    // Saved in between, one can go back to exactly that.
    s.shift(&[en.node], pt(0, 1_270_000)).unwrap();
    s.draft.was_saved();
    s.shift(&[en.node], pt(0, 1_270_000)).unwrap();
    s.draft.join();
    s.draft.undo().unwrap();
    assert!(!s.draft.is_changed());
    s.draft.undo().unwrap();
    assert!(s.draft.is_changed());
    s.shift(&[en.node], pt(1_270_000, 0)).unwrap();
    s.draft.undo().unwrap();
    assert!(s.draft.is_changed(), "what was saved is on a way that is gone");
}

#[test]
fn shapes_are_drawn_and_moved() {
    let mut s = chip();
    let at = |x: i32, y: i32| pt(x * MM, y * MM);
    let shapes = [
        NewShape::Rectangle(at(0, 0), at(2, 3)),
        NewShape::Circle(at(1, 1), at(1, 3)),
        NewShape::Arc(at(0, 0), at(1, -1), at(2, 0)),
        NewShape::Line(vec![at(0, 0), at(1, 1), at(2, 0)]),
        NewShape::Text(at(1, 2), "a \"b\"".into()),
    ];
    let nodes: Vec<_> = shapes.iter().map(|n| s.add_shape(1, n).unwrap()).collect();
    let text = s.draft.write();
    let mut s = SymbolDraft::read(&text, Some("ABC1")).unwrap();
    let marks = s.marks();
    let mark = |what: &str| marks.iter().rfind(|m| m.what == what).unwrap();
    assert_eq!(mark("rectangle").points, [at(0, 0), at(2, 3)]);
    assert_eq!(mark("circle").points, [at(1, 1), at(3, 1)]);
    assert_eq!(mark("arc").points, [at(0, 0), at(1, -1), at(2, 0)]);
    assert_eq!(mark("text").text.as_deref(), Some("a \"b\""));
    s.shift(&marks.iter().map(|m| m.node).collect::<Vec<_>>(), at(1, 1)).unwrap();
    assert_eq!(s.marks().iter().rfind(|m| m.what == "polyline").unwrap().points, [at(1, 1), at(2, 2), at(3, 1)]);
    s.move_point(mark("polyline").node, 1, at(5, 5)).unwrap();
    assert_eq!(s.marks().iter().rfind(|m| m.what == "polyline").unwrap().points[1], at(5, 5));
    s.remove(&[mark("text").node]).unwrap();
    assert!(!s.marks().iter().any(|m| m.what == "text"));
    assert_eq!(nodes.len(), 5);
    assert!(s.add_shape(1, &NewShape::Rectangle(at(0, 0), at(0, 3))).is_err());
}

#[test]
fn four_quarters_are_a_whole_turn() {
    let mut s = chip();
    let all: Vec<_> = s.pins().iter().map(|p| p.node).chain(s.marks().iter().map(|m| m.node)).collect();
    let places = |s: &SymbolDraft| -> Vec<(Pt, Side)> { s.pins().iter().map(|p| (p.at, p.side)).collect() };
    let first = places(&s);
    s.turn(&all).unwrap();
    assert_ne!(places(&s), first);
    let body = s.marks().into_iter().find(|m| m.what == "rectangle").unwrap();
    let on = |p: &ecad_draft::SymbolPin| {
        let i = p.inner();
        body.points.iter().any(|b| b.x == i.x || b.y == i.y)
    };
    assert!(s.pins().iter().all(on), "the pins still meet the box");
    assert!(s.mistakes().is_empty());
}

#[test]
fn it_is_renamed_and_arranged() {
    let mut s = chip();
    s.set_text("Datasheet", "https://example.com/a.pdf").unwrap();
    s.set_text("Maker's own", "x").unwrap();
    s.rename("ABC2/X").unwrap();
    assert_eq!((s.text("Value"), s.text("Maker's own")), ("ABC2/X".into(), "x".into()));
    let a = s.numbered("1").unwrap();
    let b = s.numbered("2").unwrap();
    s.swap(a.node, b.node).unwrap();
    assert_eq!(s.numbered("2").unwrap().name, "VIN");
    s.shift(&[a.node, b.node], pt(MM / 3, 0)).unwrap();
    assert_eq!(s.mistakes().iter().filter(|m| m.is_bad).count(), 2);
    let odd = PinChange { look: Some("clock".into()), kind: Some("free".into()), ..PinChange::default() };
    s.change(&[s.numbered("4").unwrap().node], &odd).unwrap();
    s.arrange().unwrap();
    assert!(s.mistakes().is_empty(), "{:?}", s.mistakes());
    let fb = s.numbered("4").unwrap();
    assert_eq!((&*fb.look, &*fb.kind), ("clock", "free"));
    assert_eq!(s.text("Datasheet"), "https://example.com/a.pdf");
    // The program itself still reads it.
    let text = s.draft.write();
    let library = ecad_library::SymbolLibrary::parse("A", "".as_ref(), text).unwrap();
    assert_eq!(library.names().count(), 1);
}

/// Reading a symbol and changing nothing leaves all as it was, also for symbols that others drew.
#[test]
fn many_symbols_of_others_can_be_changed() {
    let places = ecad_library::Places { built_in: true, ..ecad_library::Places::default() };
    let all = ecad_library::Libraries::with(&places);
    let mut count = 0;
    for library in all.symbols.iter().filter(|l| ["Device", "74xx", "Amplifier_Operational"].contains(&&*l.name)) {
        for (name, _) in library.symbol_infos().unwrap() {
            let symbol = library.symbol(&name).unwrap();
            let Ok(mut s) = SymbolDraft::read(&symbol.doc.write(ecad_sexpr::Style::Normal), None) else { continue };
            let before = s.draft.write();
            let nodes: Vec<_> = s.pins().iter().map(|p| p.node).chain(s.marks().iter().map(|m| m.node)).collect();
            let marks = s.marks();
            s.shift(&nodes, pt(2_540_000, -1_270_000)).unwrap();
            s.shift(&nodes, pt(-2_540_000, 1_270_000)).unwrap();
            assert_eq!(s.marks(), marks, "{name}");
            s.draft.undo().unwrap();
            s.draft.undo().unwrap();
            assert_eq!(s.draft.write(), before, "{name}");
            let bad: Vec<_> = s.mistakes().into_iter().filter(|m| m.is_bad).collect();
            assert!(bad.is_empty(), "{name}: {bad:?}");
            count += 1;
        }
    }
    assert!(count > 1000, "{count}");
}

#[test]
fn names_and_numbers_are_shown_and_hidden() {
    let text = "(kicad_symbol_lib (symbol \"A{slash}B\" (pin_names (offset 0) hide) (symbol \"A{slash}B_1_1\")))";
    let mut s = SymbolDraft::read(text, None).unwrap();
    assert_eq!(s.title(), "A/B");
    assert_eq!([Words::Names, Words::Numbers].map(|w| s.shows(w)), [false, true]);
    s.show(Words::Names, true).unwrap();
    s.show(Words::Numbers, false).unwrap();
    assert_eq!([Words::Names, Words::Numbers].map(|w| s.shows(w)), [true, false]);
    let again = SymbolDraft::read(&s.draft.write(), None).unwrap();
    assert_eq!([Words::Names, Words::Numbers].map(|w| again.shows(w)), [true, false]);
    s.draft.undo();
    s.draft.undo();
    assert!(!s.shows(Words::Names) && !s.draft.is_changed());
}
