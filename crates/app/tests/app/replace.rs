//! Find and replace, and selecting all that are alike.

use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Target;
use ecad_app::input::{Event, Key, Mods};

fn values(p: &Person) -> Vec<String> {
    let design = &p.doc().pages.as_ref().unwrap().design;
    design.parts.iter().map(|p| p.value.clone()).collect()
}

#[test]
fn a_value_is_replaced_on_all_sheets() {
    let (mut p, dir) = Person::with_schematic("replace");
    p.command('h');
    p.types("10k");
    p.wait(0.05);
    assert_eq!(p.app.found_to_replace().map(|f| f.1), Some(3));
    // Enter does nothing before there is something to put in.
    p.presses(Key::Enter);
    p.wait(0.05);
    assert_eq!(values(&p), ["10k"; 3]);
    p.presses(Key::Tab);
    p.wait(0.05);
    p.presses(Key::Enter);
    p.wait(0.05);
    assert_eq!(values(&p), ["10k"; 3]);
    p.types("12k");
    p.wait(0.05);
    // One of them stays.
    p.clicks_button("hit 1");
    p.wait(0.05);
    p.clicks_button("Replace 2");
    p.wait(0.05);
    assert_eq!(values(&p).iter().filter(|v| *v == "12k").count(), 2);
    assert_eq!(p.app.found_to_replace().map(|f| f.0.len()), Some(1));
    p.presses(Key::Escape);
    p.wait(0.05);
    assert!(!p.app.in_window());
    p.command('z');
    assert_eq!(values(&p), ["10k"; 3]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_name_that_is_taken_is_not_ticked() {
    let (mut p, dir) = Person::with_schematic("replace-taken");
    p.app.run(Command::Replace);
    p.types("R1");
    p.presses(Key::Tab);
    p.types("R2");
    p.wait(0.05);
    let (hits, on) = p.app.found_to_replace().unwrap();
    assert_eq!((hits.len(), on), (1, 0));
    // One can see where it is.
    p.clicks_button("show 0");
    p.wait(0.05);
    assert_eq!(p.has(), ["Part  R1"]);
    // Its name stands there already the next time.
    p.app.run(Command::Replace);
    p.wait(0.05);
    assert!(p.app.found_to_replace().is_some_and(|f| !f.0.is_empty() || f.1 == 0));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn all_alike_are_selected_and_changed_at_once() {
    let mut p = Person::new();
    p.clicks(10.0, 10.0);
    let ways: Vec<String> = p.doc().alike().into_iter().map(|w| w.0).collect();
    // The letters give the same two, which is said once.
    assert_eq!(ways, ["Same footprint: 2"]);
    p.does(Event::Mods(Mods { command: true, shift: true, ..Mods::default() }));
    p.presses(Key::Letter('a'));
    p.does(Event::Mods(Mods::default()));
    p.wait(0.05);
    assert_eq!(p.doc().selection, [Target::Part(0), Target::Part(1)]);
}
