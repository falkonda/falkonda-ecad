//! Which names are printed on the board: for all parts, and for one alone.

use crate::keep::finished;
use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Target;
use ecad_app::input::Key;
use ecad_arrange::names::{self, FIELD, Which};

fn printed(p: &Person) -> Vec<String> {
    let all = p.doc().board.footprints.iter().filter(|f| names::is_named(f));
    let mut all: Vec<String> = all.map(|f| f.reference().to_owned()).collect();
    all.sort();
    all
}

fn picks(p: &mut Person, name: &str) {
    let i = p.doc().board.footprints.iter().position(|f| f.reference() == name).unwrap();
    p.app.select(vec![Target::Part(i as u32)]);
    p.wait(0.1);
}

fn notice(p: &Person) -> &str {
    p.app.notice.as_ref().map_or("", |n| &n.text)
}

/// What the symbol of a part says.
fn noted(p: &mut Person, name: &str) -> Option<String> {
    p.app.run(Command::Switch);
    let pages = p.doc().pages.as_ref().unwrap();
    let part = pages.design.parts.iter().find(|p| p.reference == name).unwrap();
    let text = pages.design.symbol(part).field(FIELD).map(str::to_owned);
    p.app.run(Command::Switch);
    text
}

fn chooses(p: &mut Person, button: &str) {
    p.clicks_button(&format!("printed names {button}"));
    p.waits_until("there are places", |p| !p.app.is_choosing_names());
    p.wait(0.1);
    p.clicks_button("Print these");
    p.wait(0.1);
}

#[test]
fn one_choice_for_the_whole_board() {
    let (mut p, dir) = finished("printed-all");
    let all = printed(&p);
    assert!(!all.is_empty());
    p.command('s');
    p.wait(0.2);

    p.app.run(Command::Names);
    p.wait(0.1);
    chooses(&mut p, "None");
    assert!(printed(&p).is_empty(), "{:?}", printed(&p));
    assert_eq!(names::wanted(&p.doc().board), Which::None);
    p.command('z');
    assert_eq!(printed(&p), all);

    // It goes on with what was chosen last, and closes without a change.
    p.app.run(Command::Names);
    p.wait(0.1);
    chooses(&mut p, "All");
    assert_eq!(printed(&p), all);
    assert_eq!(names::wanted(&p.doc().board), Which::All);
    p.app.run(Command::Names);
    p.wait(0.1);
    p.presses(Key::Escape);
    p.wait(0.1);
    assert!(p.app.place_of_button("printed names All").is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn one_part_has_its_own_answer_in_both_halves() {
    let (mut p, dir) = finished("printed-one");
    let all = printed(&p);
    assert!(all.contains(&"R1".to_owned()));
    picks(&mut p, "R1");
    assert!(p.app.set_printed("never"));
    assert!(!printed(&p).contains(&"R1".to_owned()));
    assert_eq!(noted(&mut p, "R1").as_deref(), Some("never"));
    p.command('z');
    assert_eq!((printed(&p), noted(&mut p, "R1")), (all.clone(), None));
    p.command('y');
    assert_eq!(noted(&mut p, "R1").as_deref(), Some("never"));
    // Back to automatic takes the field away in both.
    picks(&mut p, "R1");
    assert!(p.app.set_printed("automatic"));
    assert_eq!((printed(&p), noted(&mut p, "R1")), (all.clone(), None));

    // Said on the page, it comes to the board with the update.
    p.app.run(Command::Switch);
    let i = p.doc().pages.as_ref().unwrap().design.parts.iter().position(|p| p.reference == "R1").unwrap();
    p.app.select(vec![Target::Part(i as u32)]);
    assert!(p.app.set_printed("never"), "{}", notice(&p));
    p.presses(Key::F8);
    p.wait(0.1);
    if p.app.review.is_some() {
        p.presses(Key::Enter);
        p.wait(0.1);
    }
    assert!(!p.doc().is_schematic());
    assert!(!printed(&p).contains(&"R1".to_owned()));
    std::fs::remove_dir_all(dir).unwrap();
}
