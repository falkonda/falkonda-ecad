//! What a person wants of the tracks that are laid by themselves.

use crate::auto::BOARD;
use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Document;
use ecad_app::input::{Event, Key};
use ecad_autoroute::wishes::Wishes;
use std::path::PathBuf;

/// A board on the disk with the panel open, and its folder.
fn person(name: &str) -> (Person, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ecad-wanted-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.kicad_pcb"), BOARD).unwrap();
    let mut p = Person::at(Document::open(&dir.join("a.kicad_pcb")).unwrap());
    p.app.run(Command::Wanted);
    p.wait(0.3);
    (p, dir)
}

/// The nets that have tracks.
fn laid(p: &Person) -> Vec<String> {
    let board = &p.doc().board;
    let mut out: Vec<_> =
        board.tracks.iter().map(|t| board.nets[t.net.0 as usize].clone()).collect();
    out.sort();
    out.dedup();
    out
}

#[test]
fn a_net_that_is_left_to_the_person_gets_no_tracks() {
    let (mut p, dir) = person("skip");
    // The right pad of the left part, and then the third tick for it.
    p.clicks(15.0, 10.0);
    p.wait(0.1);
    assert_eq!(p.app.wishes(), &Wishes::default());
    p.clicks_button("Leave them to me");
    p.wait(0.1);
    let wished = Wishes { skip: vec!["/A".into()], ..Wishes::default() };
    assert_eq!(p.app.wishes(), &wished);

    p.app.run(Command::Route);
    p.waits_for_tracks();
    assert_eq!(laid(&p), ["GND"]);

    // It is kept beside the board, where KiCad keeps it too, and is there the next time.
    let kept = std::fs::read_to_string(dir.join("a.kicad_pro")).unwrap();
    assert!(kept.contains("ROUTE_SKIP"), "{kept}");
    let mut again = Person::at(Document::open(&dir.join("a.kicad_pcb")).unwrap());
    assert_eq!(again.app.wishes(), &wished);
    // Wanting nothing any more leaves nothing behind.
    again.app.wish(Wishes::default());
    let kept = std::fs::read_to_string(dir.join("a.kicad_pro")).unwrap();
    assert!(!kept.contains("ROUTE_"), "{kept}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn wishes_of_a_board_without_a_file_wait_until_it_is_saved() {
    let board = ecad_board::Board::parse(BOARD).unwrap();
    let mut p = Person::at(Document::new("nowhere/a.kicad_pcb".into(), board));
    p.app.run(Command::Wanted);
    let wished = Wishes { skip: vec!["GND".into()], ..Wishes::default() };
    p.app.wish(wished.clone());
    // Opened again, it is still what was asked for.
    p.app.run(Command::Wanted);
    p.app.run(Command::Wanted);
    p.wait(0.1);
    assert_eq!(p.app.wishes(), &wished);
    p.app.run(Command::Route);
    p.waits_for_tracks();
    assert_eq!(laid(&p), ["/A"]);
}

#[test]
fn a_typed_width_is_for_the_nets_that_are_selected() {
    let (mut p, dir) = person("width");
    p.clicks(15.0, 10.0);
    p.clicks_button("wished width");
    p.types("0,6");
    p.presses(Key::Enter);
    p.wait(0.1);
    let wished = Wishes { widths: vec![("/A".into(), 0.6)], ..Wishes::default() };
    assert_eq!(p.app.wishes(), &wished);
    p.app.run(Command::Route);
    p.waits_for_tracks();
    let board = &p.doc().board;
    let of_a = board.tracks.iter().filter(|t| board.nets[t.net.0 as usize] == "/A");
    let widest = of_a.map(|t| t.width).max();
    assert_eq!(widest, Some(600_000));

    // An empty field goes back to the usual, also when one clicks on something else.
    p.clicks(15.0, 10.0);
    p.clicks_button("wished width");
    p.command('a');
    p.presses(Key::Backspace);
    p.clicks(5.0, 5.0);
    p.wait(0.1);
    assert_eq!(p.app.wishes(), &Wishes::default());
    // What is no width changes nothing.
    p.clicks(15.0, 10.0);
    p.clicks_button("wished width");
    p.types("wide");
    p.presses(Key::Enter);
    assert_eq!(p.app.wishes(), &Wishes::default());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn ground_areas_can_be_left_without_vias_of_their_own() {
    let (mut p, dir) = person("ground");
    p.does(Event::Pointer([200.0, 500.0]));
    p.does(Event::Wheel(-50.0));
    p.wait(0.5);
    p.clicks_button("ground vias");
    p.wait(0.1);
    assert!(p.app.wishes().no_ground_vias);
    p.wait(0.5);
    p.clicks_button("ground vias");
    p.wait(0.1);
    assert_eq!(p.app.wishes(), &Wishes::default());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn supplies_can_be_left_without_areas_of_copper() {
    let (mut p, dir) = person("supply-areas");
    p.does(Event::Pointer([200.0, 500.0]));
    p.does(Event::Wheel(-50.0));
    p.wait(0.5);
    p.clicks_button("supply areas");
    p.wait(0.1);
    assert!(p.app.wishes().no_supply_areas);
    p.wait(0.5);
    p.clicks_button("supply areas");
    p.wait(0.1);
    assert_eq!(p.app.wishes(), &Wishes::default());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_pair_may_go_apart_and_lengths_may_stay() {
    let dir = std::env::temp_dir().join(format!("ecad-wanted-pair-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // The first net gets a partner.
    let board = BOARD.replace("\"/A\"", "\"/D_P\"").replace("\"GND\"", "\"/D_N\"");
    std::fs::write(dir.join("a.kicad_pcb"), board).unwrap();
    let mut p = Person::at(Document::open(&dir.join("a.kicad_pcb")).unwrap());
    p.app.run(Command::Wanted);
    p.wait(0.3);
    p.clicks(15.0, 10.0);
    p.wait(0.1);
    p.clicks_button("apart");
    p.wait(0.1);
    assert_eq!(p.app.wishes().apart, ["/D_N", "/D_P"]);
    p.clicks_button("apart");
    p.wait(0.1);
    assert_eq!(p.app.wishes(), &Wishes::default());
    p.app.wish(Wishes { no_lengths: true, ..Wishes::default() });
    let kept = std::fs::read_to_string(dir.join("a.kicad_pro")).unwrap();
    assert!(kept.contains("ROUTE_LENGTHS"), "{kept}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// The board with two layers more. `outside` is what lies between the outer ones and the next, in mm.
fn four_layers(name: &str, outside: f64) -> (Person, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ecad-wanted-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ply = |i: u32, kind: &str, high: f64| {
        format!("(layer \"dielectric {i}\" (type \"{kind}\") (thickness {high}))")
    };
    let copper = |name: &str| format!("(layer \"{name}\" (type \"copper\") (thickness 0.035))");
    let stack = [
        copper("F.Cu"),
        ply(1, "prepreg", outside),
        copper("In1.Cu"),
        ply(2, "core", 1.6 - 0.14 - 2.0 * outside),
        copper("In2.Cu"),
        ply(3, "prepreg", outside),
        copper("B.Cu"),
    ];
    let inner = r#"(4 "In1.Cu" power) (6 "In2.Cu" signal) (2 "B.Cu" signal)"#;
    assert!(BOARD.contains(r#"(2 "B.Cu" signal)"#));
    let board = BOARD.replacen(r#"(2 "B.Cu" signal)"#, inner, 1);
    let end = board.find("(net 0").or(board.find("(footprint")).unwrap();
    let setup = format!("(general (thickness 1.6)) (setup (stackup {})) ", stack.concat());
    std::fs::write(dir.join("a.kicad_pcb"), format!("{}{setup}{}", &board[..end], &board[end..])).unwrap();
    let mut p = Person::at(Document::open(&dir.join("a.kicad_pcb")).unwrap());
    p.app.ask_for_short_vias();
    p.app.run(Command::Wanted);
    p.wait(0.3);
    (p, dir)
}

fn scroll_down(p: &mut Person) {
    p.does(Event::Pointer([200.0, 500.0]));
    p.does(Event::Wheel(-50.0));
    p.wait(0.6);
}

#[test]
fn short_vias_only_where_and_as_often_as_wanted() {
    let (mut p, dir) = four_layers("short", 0.0994);
    scroll_down(&mut p);
    p.clicks_button("short vias Never");
    p.wait(0.1);
    assert!(p.app.wishes().short_vias.never);
    scroll_down(&mut p);
    p.clicks_button("short vias Where they help");
    p.wait(0.1);
    assert_eq!(p.app.wishes(), &Wishes::default());
    scroll_down(&mut p);
    p.clicks_button("fewer short vias");
    p.wait(0.1);
    assert_eq!(p.app.wishes().short_vias.most, Some(2));

    // An area that is drawn.
    p.clicks_button("area for short vias");
    p.wait(0.1);
    p.drags([20.0, 5.0], [30.0, 15.0]);
    p.wait(0.1);
    let areas = p.app.wishes().short_vias.areas.clone();
    assert_eq!(areas.len(), 1);
    assert_eq!(areas[0].size(), (10_000_000, 10_000_000));
    let kept = std::fs::read_to_string(dir.join("a.kicad_pro")).unwrap();
    assert!(kept.contains("most 2; in 20 5 30 15"), "{kept}");
    // Nothing went onto the board, and the tool is away.
    assert!(!p.doc().is_unsaved());
    scroll_down(&mut p);
    p.clicks_button("no short vias here 0");
    p.wait(0.1);
    assert!(p.app.wishes().short_vias.areas.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

/// A pad in a ring of another net, with a sheet of a third on the back: only a via that ends inside gets out.
#[test]
fn the_same_board_with_normal_vias_is_one_click_away() {
    let (p, dir) = four_layers("normal", 0.0994);
    drop(p);
    let text = std::fs::read_to_string(dir.join("a.kicad_pcb")).unwrap();
    let pad = |name: &str, net: &str, [x, y, w, h]: [f64; 4], layer: &str| {
        format!(
            r#"(footprint "P" (layer "{layer}") (uuid "{name}") (at {x} {y})
            (pad "1" smd rect (at 0 0) (size {w} {h}) (layers "{layer}") (net "{net}") (uuid "p{name}")))"#
        )
    };
    let pads = [
        pad("r1", "RING", [20.0, 14.0, 4.0, 1.0], "F.Cu"),
        pad("r2", "RING", [20.0, 17.0, 4.0, 1.0], "F.Cu"),
        pad("r3", "RING", [18.5, 15.5, 1.0, 3.0], "F.Cu"),
        pad("r4", "RING", [21.5, 15.5, 1.0, 3.0], "F.Cu"),
        pad("a", "SHUT", [20.0, 15.5, 0.6, 0.6], "F.Cu"),
        pad("b", "SHUT", [16.0, 15.5, 1.0, 1.0], "F.Cu"),
        pad("c", "SHEET", [20.0, 15.5, 6.0, 6.0], "B.Cu"),
    ];
    let end = text.trim_end().len() - 1;
    std::fs::write(dir.join("b.kicad_pcb"), format!("{}{})", &text[..end], pads.concat())).unwrap();
    let mut p = Person::at(Document::open(&dir.join("b.kicad_pcb")).unwrap());
    let inside = |p: &Person| p.doc().board.vias.iter().filter(|v| v.kind != ecad_board::ViaKind::Through).count();
    p.app.run(Command::Route);
    p.waits_for_tracks();
    let (some, says) = (inside(&p), p.app.auto.outcome.as_ref().unwrap().short_vias.as_ref().unwrap().says.clone());
    assert!(some > 0 && says.contains("In small numbers"), "{says}");
    p.clicks_button("normal vias");
    p.waits_for_tracks();
    assert_eq!(inside(&p), 0);
    // One step back is the board before, and the wishes of the project are as they were.
    assert_eq!(p.app.wishes(), &Wishes::default());
    p.app.run(Command::Undo);
    assert_eq!(inside(&p), some);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_board_with_thick_sheets_can_be_built_for_a_laser() {
    let (mut p, dir) = four_layers("thick", 0.2104);
    assert!(ecad_stackup::short_vias(&p.doc().board).is_empty());
    scroll_down(&mut p);
    p.clicks_button("thin sheets");
    p.wait(0.1);
    assert_eq!(ecad_stackup::short_vias(&p.doc().board).len(), 3);
    p.app.run(Command::Undo);
    assert!(ecad_stackup::short_vias(&p.doc().board).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_track_goes_to_the_next_layer_for_tracks() {
    let (mut p, dir) = four_layers("by-hand", 0.0994);
    p.app.run(Command::Wanted);
    p.app.run(Command::Track);
    p.clicks_button("To the next layer");
    p.clicks(15.0, 10.0);
    p.waits_for_the_router();
    p.points(18.0, 14.0);
    p.presses(Key::Letter('v'));
    p.waits_for_the_router();
    p.clicks(18.0, 14.0);
    p.waits_for_the_router();
    p.points(22.0, 14.0);
    p.presses(Key::Escape);
    p.waits_for_the_router();
    let vias: Vec<_> = p.doc().board.vias.iter().map(|v| (v.kind, v.top, v.bottom)).collect();
    // The plane in between is no layer for tracks.
    let inner = ecad_board::Layer::inner(2).unwrap();
    assert_eq!(vias, [(ecad_board::ViaKind::Blind, ecad_board::Layer::F_CU, inner)]);
    std::fs::remove_dir_all(dir).unwrap();
}
