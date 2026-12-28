//! What is different since another state is told in words and shown on the design.

use crate::person::Person;
use ecad_app::app::{Command, Request};
use ecad_app::document::Document;
use ecad_app::input::Event;
use ecad_earlier::Store;
use std::path::PathBuf;

const PAIR: &str = r#"(kicad_pcb (version 20260206) (generator "x") (general (thickness 1.6))
    (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
    (gr_rect (start 0 0) (end 100 60) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "e"))
    (footprint "R:R" (layer "F.Cu") (uuid "a") (at 10 30) (property "Reference" "R1" (at 0 0) (layer "F.SilkS")) (property "Value" "10k" (at 0 0) (layer "F.SilkS"))
        (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "B")))
    (footprint "R:R" (layer "F.Cu") (uuid "b") (at 90 30) (property "Reference" "R2" (at 0 0) (layer "F.SilkS")) (property "Value" "10k" (at 0 0) (layer "F.SilkS"))
        (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "B"))))"#;

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ecad-differs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

impl Person {
    fn said(&self) -> Vec<String> {
        let all = self.app.differences().unwrap_or_default();
        all.iter().map(|c| format!("{}: {}", c.name, c.words)).collect()
    }
}

#[test]
fn the_list_follows_each_change_since_the_last_save() {
    let folder = folder("follows");
    let path = folder.join("pair.kicad_pcb");
    std::fs::write(&path, PAIR).unwrap();
    let mut p = Person::at(Document::open(&path).unwrap());
    p.app.store = Some(Store::at(folder.join("kept")));
    p.app.run(Command::Differs);
    // Nothing is kept yet, so there is only another file to take.
    p.waits_until("one can choose", |p| p.app.place_of_button("compare with a file").is_some());
    assert!(p.app.differences().is_none());
    p.clicks_button("compare with a file");
    assert!(p.app.requests.iter().any(|r| matches!(r, Request::ChooseOther)));
    let other = folder.join("other.kicad_pcb");
    std::fs::write(&other, PAIR.replacen("10k", "4k7", 1)).unwrap();
    p.does(Event::File(other));
    p.waits_until("it is compared", |p| p.app.differences().is_some());
    assert_eq!(p.said(), ["R1: Value 4k7 → 10k"]);
    assert_eq!(p.doc().path, path);

    // A change of now is in the list at once, and gone again with undo.
    let part = p.app.doc.as_ref().unwrap().board.footprints.iter().position(|f| f.reference() == "R2").unwrap();
    p.app.select(vec![ecad_app::document::Target::Part(part as u32)]);
    p.app.run(Command::Turn);
    p.waits_until("the change is seen", |p| p.said().len() == 2);
    p.command('z');
    p.waits_until("it is gone again", |p| p.said().len() == 1);

    // Click one, and the view goes there.
    let before = p.app.camera.pose();
    p.app.show_difference(0);
    p.wait(1.0);
    assert!(p.app.camera.pose() != before);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn it_starts_with_the_last_save() {
    let folder = folder("saved");
    let path = folder.join("pair.kicad_pcb");
    std::fs::write(&path, PAIR).unwrap();
    let mut p = Person::at(Document::open(&path).unwrap());
    p.app.store = Some(Store::at(folder.join("kept")));
    p.app.select(vec![ecad_app::document::Target::Part(0)]);
    p.app.run(Command::Turn);
    p.app.run(Command::Differs);
    p.waits_until("it is compared", |p| p.app.differences().is_some());
    assert_eq!(p.said(), ["R1: Turned by 90° counter-clockwise"]);
    // Saved, so that it now is the version from before that one starts with.
    p.command('s');
    p.app.run(Command::Differs);
    p.app.run(Command::Differs);
    p.waits_until("it is compared", |p| p.app.differences().is_some());
    assert_eq!(p.said().len(), 1);
    let _ = std::fs::remove_dir_all(folder);
}
