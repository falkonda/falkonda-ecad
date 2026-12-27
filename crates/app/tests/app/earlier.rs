//! What was saved over is not lost.

use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Document;
use ecad_app::input::Key;
use ecad_earlier::Store;
use std::path::{Path, PathBuf};

const PAIR: &str = r#"(kicad_pcb (version 20260206) (generator "x") (general (thickness 1.6))
    (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
    (footprint "R:R" (layer "F.Cu") (at 10 30) (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
        (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "B")))
    (footprint "R:R" (layer "F.Cu") (at 90 30) (property "Reference" "R2" (at 0 0) (layer "F.SilkS"))
        (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "B"))))"#;

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ecad-before-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

impl Person {
    fn opens_the_versions(&mut self) -> usize {
        self.app.run(Command::Earlier);
        self.waits_until("they are listed", |p| p.app.earlier_versions().is_some());
        self.app.earlier_versions().unwrap()
    }

    fn notice(&self) -> &str {
        self.app.notice.as_ref().map_or("", |n| &n.text)
    }
}

fn texts(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn a_board_that_a_new_layout_replaced_comes_back() {
    let folder = folder("layout");
    let path = folder.join("pair.kicad_pcb");
    std::fs::write(&path, PAIR).unwrap();
    let mut p = Person::at(Document::open(&path).unwrap());
    p.app.store = Some(Store::at(folder.join("kept")));
    let far = |p: &Person| {
        let f = &p.doc().board.footprints;
        f[0].transform.translate.distance(f[1].transform.translate) > 50e6
    };
    assert_eq!(p.opens_the_versions(), 0);
    p.presses(Key::Escape);

    p.app.run(Command::Arrange);
    p.waits_until("the parts are placed", |p| !far(p));
    p.waits_until("all is known", |p| p.app.layouts_wait() == Some((false, true)));
    p.command('s');
    assert!(p.notice().contains("The board from before is under More"), "{}", p.notice());
    let placed = texts(&path);
    assert!(placed != PAIR);

    assert_eq!(p.opens_the_versions(), 1);
    p.wait(0.05);
    p.app.go_back_to(0);
    assert!(far(&p) && p.doc().is_unsaved());
    assert!(p.notice().starts_with("The board as it was less than a minute ago"), "{}", p.notice());
    // Nothing is written until somebody saves, and one undo leads back.
    assert_eq!(texts(&path), placed);
    p.command('z');
    assert!(!far(&p) && !p.doc().is_unsaved());
    p.app.run(Command::Redo);
    p.command('s');
    assert!(texts(&path) != placed);
    // The layout is not lost either.
    assert_eq!(p.opens_the_versions(), 2);
    p.app.go_back_to(0);
    assert!(!far(&p));
    let _ = std::fs::remove_dir_all(folder);
}

/// All files below a folder, to see what happened where nobody can look.
fn files_in(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    all.flat_map(|p| if p.is_dir() { files_in(&p) } else { vec![p] }).collect()
}

#[test]
fn small_changes_are_kept_without_words() {
    let folder = folder("small");
    let path = folder.join("pair.kicad_pcb");
    std::fs::write(&path, PAIR).unwrap();
    let mut p = Person::at(Document::open(&path).unwrap());
    p.app.store = Some(Store::at(folder.join("kept")));
    p.clicks(10.0, 30.0);
    p.presses(Key::Delete);
    p.command('s');
    assert_eq!(p.notice(), "Saved");
    let all = p.app.store.as_ref().unwrap().versions(&path);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].then().split(' ').next(), Some("Before:"));
    assert_eq!(all[0].read().unwrap()[0].1, PAIR);
    // Saved again without a change, what one has is not offered as an earlier version.
    p.command('s');
    assert_eq!(p.app.store.as_ref().unwrap().versions(&path).len(), 2);
    assert_eq!(p.opens_the_versions(), 1);
    p.app.go_back_to(0);
    assert_eq!(p.doc().board.footprints.len(), 2);
    // With changes that are not saved, it is.
    assert_eq!(p.opens_the_versions(), 2);
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn a_schematic_comes_back_and_what_was_there_stays_in_the_list() {
    let (mut p, folder) = Person::with_schematic("before");
    let path = p.doc().path.clone();
    p.app.store = Some(Store::at(folder.join("kept")));
    let symbols = |p: &Person| p.doc().pages.as_ref().unwrap().design.pages[0].1.symbols.len();
    let all = symbols(&p);
    p.clicks(76.2, 50.8);
    p.presses(Key::Delete);
    p.command('s');
    let one_less = symbols(&p);
    assert_eq!(one_less, all - 1);
    assert_eq!(p.opens_the_versions(), 1);
    p.app.go_back_to(0);
    p.wait(0.05);
    assert_eq!(symbols(&p), all);
    assert!(p.doc().is_unsaved());
    let store = p.app.store.clone().unwrap();
    let kept: Vec<_> = store.versions(&path).iter().map(|v| (v.then(), v.age())).collect();
    assert_eq!(kept.len(), 2, "{kept:?}, {}, {:?}", p.notice(), files_in(&folder.join("kept")));
    p.command('s');
    assert_eq!(p.app.question, None);
    assert!(!p.doc().is_unsaved(), "{}", p.notice());
    p.opens_the_versions();
    p.app.go_back_to(0);
    assert_eq!(symbols(&p), one_less);
    let _ = std::fs::remove_dir_all(folder);
}

/// A sheet from a folder beside the project, whose file somebody took away since.
#[test]
fn a_sheet_whose_file_is_gone_comes_back_too() {
    let (p, folder) = Person::with_schematic("gone");
    drop(p);
    let (inside, beside) = (folder.join("inside"), folder.join("beside"));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&beside).unwrap();
    let path = inside.join("test.kicad_sch");
    let top = texts(&folder.join("test.kicad_sch"));
    std::fs::write(&path, top.replace("\"power.kicad_sch\"", "\"../beside/power.kicad_sch\"")).unwrap();
    let sheet = beside.join("power.kicad_sch");
    std::fs::rename(folder.join("power.kicad_sch"), &sheet).unwrap();
    let mut p = Person::at(Document::open(&path).unwrap());
    p.app.store = Some(Store::at(folder.join("kept")));
    let design = |p: &Person| p.doc().pages.as_ref().unwrap().design.clone();
    assert_eq!(design(&p).pages.len(), 2);
    p.clicks(76.2, 50.8);
    p.presses(Key::Delete);
    p.command('s');
    std::fs::remove_file(&sheet).unwrap();

    assert_eq!(p.opens_the_versions(), 1);
    p.app.go_back_to(0);
    assert_eq!(design(&p).warnings, [""; 0]);
    assert_eq!(design(&p).pages.len(), 2);
    // Saving puts the file back.
    p.command('s');
    assert!(!p.doc().is_unsaved(), "{}", p.notice());
    assert!(sheet.is_file());
    let _ = std::fs::remove_dir_all(folder);
}
