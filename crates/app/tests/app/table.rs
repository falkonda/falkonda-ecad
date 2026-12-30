//! The table of all parts.

use crate::person::Person;
use ecad_app::app::{Command, Request};
use ecad_app::input::{Event, Key, Mods};

fn lines(p: &Person) -> Vec<(String, String)> {
    let all = p.app.part_table().unwrap();
    all.iter().map(|(n, c)| (n.join(" "), c[0].clone().unwrap_or("?".into()))).collect()
}

fn line(names: &str, value: &str) -> (String, String) {
    (names.to_owned(), value.to_owned())
}

#[test]
fn one_types_in_the_table_and_all_sheets_follow() {
    let (mut p, dir) = Person::with_schematic("table");
    p.app.run(Command::Table);
    p.wait(0.05);
    let first = lines(&p);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].1, "10k");
    // A line for each, and two of them get another value at once.
    p.clicks_button("together");
    p.wait(0.05);
    assert_eq!(lines(&p).len(), 3);
    p.does(Event::Mods(Mods { shift: true, ..Mods::default() }));
    p.presses(Key::Down);
    p.does(Event::Mods(Mods::default()));
    p.types("4k7");
    p.presses(Key::Enter);
    p.wait(0.05);
    let now: Vec<String> = lines(&p).into_iter().map(|l| l.1).collect();
    assert_eq!(now, ["4k7", "4k7", "10k"]);
    p.command('z');
    p.wait(0.05);
    assert!(lines(&p).iter().all(|l| l.1 == "10k"));
    // Nothing more was changed here, so nothing older is taken back.
    p.command('z');
    p.wait(0.05);
    assert!(p.app.in_window());
    p.presses(Key::Escape);
    p.wait(0.05);
    assert!(!p.app.in_window());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_spreadsheet_can_be_pasted_and_opened() {
    let (mut p, dir) = Person::with_schematic("table-csv");
    p.app.run(Command::Table);
    p.wait(0.05);
    p.clicks_button("together");
    p.wait(0.05);
    let names: Vec<String> = lines(&p).into_iter().map(|l| l.0).collect();
    p.command('v');
    assert!(p.app.requests.contains(&Request::Paste));
    p.does(Event::Paste("1k\n2k\r\n3k\r\n".into()));
    p.wait(0.05);
    assert_eq!(lines(&p), [line(&names[0], "1k"), line(&names[1], "2k"), line(&names[2], "3k")]);
    let file = dir.join("parts.csv");
    p.does(Event::SaveTable(file.clone()));
    let words = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, words.replace("2k", "22k")).unwrap();
    p.does(Event::File(file));
    p.wait(0.05);
    assert_eq!(lines(&p)[1].1, "22k");
    // Only what has these words.
    p.command('f');
    p.types("22");
    p.wait(0.05);
    assert_eq!(lines(&p), [line(&names[1], "22k")]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_column_stays_once_it_has_words() {
    let (mut p, dir) = Person::with_schematic("table-column");
    p.app.run(Command::Table);
    p.wait(0.05);
    let before = p.app.part_table().unwrap()[0].1.len();
    p.clicks_button("new column");
    p.wait(0.05);
    p.types("Bin");
    p.presses(Key::Enter);
    p.wait(0.05);
    p.types("RC0603");
    p.presses(Key::Enter);
    p.wait(0.05);
    let table = p.app.part_table().unwrap();
    assert_eq!(table[0].1.len(), before + 1);
    assert!(table[0].1.contains(&Some("RC0603".to_owned())));
    let design = &p.doc().pages.as_ref().unwrap().design;
    let has = |i: usize| design.symbol(&design.parts[i]).fields.iter().any(|f| f.name == "Bin" && f.value == "RC0603");
    assert!((0..3).all(has));
    std::fs::remove_dir_all(dir).unwrap();
}
