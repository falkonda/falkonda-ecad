//! As a tab of another program, which has the logo, the start screen and the colours.

use crate::person::Person;
use ecad_app::app::Request;
use ecad_app::desk::Beside;
use ecad_app::input::{Event, Key};
use ecad_app::theme::Shade;
use std::path::PathBuf;

fn inside(name: &str) -> (Person, PathBuf) {
    let (mut p, path) = Person::with_schematic(name);
    p.app.inside = true;
    p.wait(0.05);
    p.app.requests.clear();
    (p, path)
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ecad inside {name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn another_design_goes_into_a_tab_of_its_own() {
    let (mut p, _) = inside("inside-other");
    let path = p.doc().path.clone();
    let name = p.doc().name();
    let other = PathBuf::from("/elsewhere/other.kicad_pcb");
    p.does(Event::File(other.clone()));
    let wanted = Request::Beside(Beside { path: other, is_new: false });
    assert_eq!(p.app.requests, [wanted]);
    // Nothing was lost, so nothing was asked.
    assert!(p.app.question.is_none() && !p.app.is_loading());
    assert_eq!(p.doc().name(), name);

    // Its own other half stays here.
    p.app.requests.clear();
    p.does(Event::File(path.with_extension("kicad_pro")));
    assert!(!p.app.requests.iter().any(|r| matches!(r, Request::Beside(_))));
}

#[test]
fn a_new_board_goes_into_a_tab_of_its_own() {
    let (mut p, _) = inside("inside-new");
    let folder = folder("new");
    p.does(Event::Create(folder.join("Lamp")));
    let schematic = folder.join("Lamp/Lamp.kicad_sch");
    assert!(schematic.is_file());
    assert_eq!(p.app.requests, [Request::Beside(Beside { path: schematic, is_new: true })]);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_start_is_that_of_the_program_around_it() {
    let (mut p, _) = inside("inside-start");
    p.app.run(ecad_app::app::Command::Start);
    assert_eq!(p.app.requests, [Request::Home]);
    p.wait(0.05);
    assert!(!p.app.is_at_start());
    assert!(p.app.place_of_button("start").is_none());
}

#[test]
fn colours_are_those_of_the_program_around_it() {
    let (mut p, _) = inside("inside-colours");
    let own = p.app.prefs.clone();
    p.app.wear_as(Shade::Light);
    p.app.run(ecad_app::app::Command::Colors);
    p.wait(0.05);
    // What is chosen here counts for the whole window, and is not kept as a preference.
    p.does(Event::Key(Key::Tab));
    p.app.requests.clear();
    p.app.choose_shade(Shade::Strong);
    assert!(p.app.requests.contains(&Request::Shade(Shade::Strong)));
    assert_eq!(p.app.prefs, own);
}
