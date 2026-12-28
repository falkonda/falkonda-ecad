//! The page with the rules of a board.

use crate::auto::BOARD;
use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Document;
use ecad_app::input::Key;
use ecad_finish::{ALL_NETS, Limit, Size, Sizes};
use std::path::PathBuf;

/// A board on the disk with the page open, and its folder.
fn person(name: &str) -> (Person, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ecad-ruled-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.kicad_pcb"), BOARD).unwrap();
    let mut p = Person::at(Document::open(&dir.join("a.kicad_pcb")).unwrap());
    p.app.run(Command::Rules);
    p.wait(0.3);
    (p, dir)
}

fn sizes(p: &Person) -> Sizes {
    Sizes::of(&p.doc().board).unwrap()
}

fn types_into(p: &mut Person, field: &str, text: &str) {
    p.clicks_button(field);
    // What stood there goes.
    (0..12).for_each(|_| p.presses(Key::Backspace));
    p.types(text);
    p.presses(Key::Enter);
    p.wait(0.1);
}

/// The widths of the tracks of a net.
fn widths(p: &Person, net: &str) -> Vec<i32> {
    let board = &p.doc().board;
    let own = board.tracks.iter().filter(|t| board.nets[t.net.0 as usize] == net);
    own.map(|t| t.width).collect()
}

#[test]
fn a_typed_width_holds_for_new_tracks_and_can_be_undone() {
    let (mut p, dir) = person("width");
    types_into(&mut p, "rule track", "0,5");
    assert_eq!(sizes(&p).get(ALL_NETS, Size::Track), 0.5);
    assert!(p.doc().is_unsaved());
    p.app.run(Command::Undo);
    p.wait(0.1);
    assert_eq!(sizes(&p).get(ALL_NETS, Size::Track), 0.2);
    p.app.run(Command::Redo);
    p.wait(0.1);
    p.app.run(Command::Route);
    p.waits_for_tracks();
    let all = widths(&p, "/A");
    assert!(!all.is_empty() && all.iter().all(|w| *w == 500_000), "{all:?}");

    // It is in the project once the board is saved, and there the next time.
    assert!(!dir.join("a.kicad_pro").exists());
    p.app.run(Command::Save);
    p.wait(0.2);
    let again = Person::at(Document::open(&dir.join("a.kicad_pcb")).unwrap());
    assert_eq!(sizes(&again).get(ALL_NETS, Size::Track), 0.5);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_makes_no_sense_changes_nothing() {
    let (mut p, dir) = person("wrong");
    types_into(&mut p, "rule via", "0.1");
    types_into(&mut p, "rule gap", "wide");
    assert_eq!(sizes(&p).get(ALL_NETS, Size::Via), 0.6);
    assert!(!p.doc().is_unsaved());
    // Escape leaves it as it was.
    p.clicks_button("rule gap");
    p.types("9");
    p.presses(Key::Escape);
    p.wait(0.1);
    assert!(!p.doc().is_unsaved());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_net_class_for_what_is_selected() {
    let (mut p, dir) = person("class");
    p.clicks(15.0, 10.0);
    p.wait(0.1);
    p.clicks_button("rules Net classes");
    p.wait(0.1);
    p.clicks_button("new class");
    p.wait(0.1);
    // Its name can be typed at once.
    (0..12).for_each(|_| p.presses(Key::Backspace));
    p.types("Motor");
    p.presses(Key::Enter);
    p.wait(0.1);
    let own = sizes(&p).classes();
    assert_eq!((own[0].name.as_str(), &own[0].nets[..]), ("Motor", &["/A".to_owned()][..]));
    types_into(&mut p, "class track", "0.8");
    p.app.run(Command::Route);
    p.waits_for_tracks();
    assert!(widths(&p, "/A").contains(&800_000) && !widths(&p, "GND").contains(&800_000));
    p.clicks_button("remove class");
    p.wait(0.1);
    assert!(sizes(&p).classes().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_limits_of_a_factory_with_one_click() {
    let (mut p, dir) = person("factory");
    types_into(&mut p, "rule track", "0.05");
    p.clicks_button("factory JLCPCB");
    p.wait(0.1);
    let now = sizes(&p);
    assert_eq!((now.get(ALL_NETS, Size::Track), now.limit(Limit::Edge)), (0.1, 0.2));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_gets_there_from_the_wishes_and_back() {
    let (mut p, dir) = person("ways");
    p.clicks_button("rules to wishes");
    p.wait(0.1);
    assert_eq!(p.app.beside(), [Command::Wanted]);
    p.clicks_button("wishes to rules");
    p.wait(0.1);
    assert_eq!(p.app.beside(), [Command::Rules]);
    std::fs::remove_dir_all(dir).unwrap();
}
