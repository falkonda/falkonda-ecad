//! The page with the parts to buy.

use crate::add_parts::notice;
use crate::person::Person;
use ecad_app::app::{Command, Request};
use ecad_app::document::Document;
use ecad_app::input::{Event, Key, Mods};
use std::path::PathBuf;

const LCSC: &str = "LCSC Part Number,Manufacture Part Number,Manufacturer,Stock,Unit Price($)\n\
    C1,RC0402FR-0710KL,YAGEO,120344,0.0021\nC2,ELSE,YAGEO,10,1\n";
const MOUSER: &str = "Mouser Part Number,Manufacturer Part Number,Availability,Unit Price (USD)\n\
    603-RC0402FR-0710KL,RC0402FR-0710KL,2 In Stock,0.001\n";

/// Three resistors of 10k in 0402, on two sheets, without an order number.
fn without_numbers(name: &str) -> (Person, PathBuf) {
    let (_, dir) = Person::with_schematic(name);
    for file in ["test.kicad_sch", "power.kicad_sch"] {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        let text = text.replace("\"MPN\" \"RC0402\"", "\"Footprint\" \"Resistor_SMD:R_0402_1005Metric\"");
        std::fs::write(dir.join(file), text).unwrap();
    }
    let mut p = Person::at(Document::open(&dir.join("test.kicad_sch")).unwrap());
    p.app.own_parts = Some(dir.join("own"));
    (p, dir)
}

fn numbers(p: &Person) -> Vec<Option<String>> {
    let design = &p.doc().pages.as_ref().unwrap().design;
    let of = |part| design.symbol(part).fields.iter().find(|f| f.name == "MPN").map(|f| f.value.to_string());
    design.parts.iter().map(of).collect()
}

#[test]
fn parts_get_numbers_and_prices_and_a_list() {
    let (mut p, dir) = without_numbers("buy");
    p.app.run(Command::Buy);
    p.wait(0.05);
    assert_eq!(p.app.shown_parts_to_buy().unwrap(), [("10k".to_owned(), 3, None)]);
    // One press gives all plain parts their number, in the schematic.
    p.clicks_button("fill numbers");
    let number = "RC0402FR-0710KL".to_owned();
    assert_eq!(numbers(&p), vec![Some(number.clone()); 3]);
    assert_eq!(p.app.shown_parts_to_buy().unwrap(), [(number.clone(), 3, None)]);

    // The files that shops give are dropped on the window.
    for (name, text) in [("lcsc.csv", LCSC), ("mouser.csv", MOUSER)] {
        std::fs::write(dir.join(name), text).unwrap();
        p.does(Event::File(dir.join(name)));
        p.wait(0.05);
    }
    let best = |p: &Person| p.app.shown_parts_to_buy().unwrap().remove(0);
    let (_, count, at) = best(&p);
    let (shop, sum) = at.unwrap();
    assert_eq!((count, &*shop), (3, "LCSC"), "Mouser is cheaper, but has only 2");
    assert!((sum - 0.0063).abs() < 1e-9, "{sum}");

    // For two boards, of which one is at home already.
    p.clicks_button("how many boards");
    p.does(Event::Mods(Mods { command: true, ..Mods::default() }));
    p.presses(Key::Letter('a'));
    p.does(Event::Mods(Mods::default()));
    p.types("2");
    p.clicks_button("at home 0");
    p.types("3");
    p.presses(Key::Enter);
    assert_eq!(best(&p).1, 3);
    // What the person takes counts, also if it is not enough.
    p.clicks_button("offer 1");
    assert_eq!(best(&p).2.unwrap().0, "Mouser");

    p.clicks_button("save order");
    let asks = |r: &Request| matches!(r, Request::NameOrder(name) if name == "test");
    assert!(p.app.requests.iter().any(asks));
    p.does(Event::SaveOrder(dir.join("order")));
    let list = std::fs::read_to_string(dir.join("order.csv")).unwrap();
    assert!(list.contains("RC0402FR-0710KL") && list.contains('3'), "{list}");

    // All of it is there the next time.
    p.clicks_button("Done");
    assert!(p.app.shown_parts_to_buy().is_none());
    p.app.run(Command::Buy);
    p.wait(0.05);
    assert_eq!(best(&p).1, 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_number_is_typed_and_a_part_left_out() {
    let (mut p, dir) = without_numbers("buy-type");
    p.app.run(Command::Buy);
    p.wait(0.05);
    p.clicks_button("order number");
    p.types("ERJ-2RKF1002X");
    p.presses(Key::Enter);
    p.wait(0.05);
    assert_eq!(numbers(&p), vec![Some("ERJ-2RKF1002X".to_owned()); 3]);
    // A list that knows none of the parts says so.
    std::fs::write(dir.join("lcsc.csv"), LCSC).unwrap();
    p.does(Event::File(dir.join("lcsc.csv")));
    assert!(notice(&p).contains("none of its parts"), "{}", notice(&p));

    p.clicks_button("leave out");
    assert!(p.app.shown_parts_to_buy().unwrap().is_empty());
    p.presses(Key::Escape);
    assert!(!p.app.in_window());
    p.command('z');
    p.app.run(Command::Buy);
    p.wait(0.05);
    assert_eq!(p.app.shown_parts_to_buy().unwrap().len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Nothing goes out by itself, and no shop is asked before there is an account.
#[test]
fn no_shop_is_asked_by_itself() {
    let (mut p, dir) = without_numbers("buy-quiet");
    p.app.run(Command::Buy);
    p.wait(0.05);
    p.clicks_button("shops");
    p.clicks_button("get key TME");
    let opens = |r: &Request| matches!(r, Request::Show(page) if page.to_string_lossy().contains("tme.eu"));
    assert!(p.app.requests.iter().any(opens));
    p.presses(Key::Escape);
    p.presses(Key::Escape);
    assert!(!p.app.in_window() && !p.app.is_asking_shops());
    std::fs::remove_dir_all(dir).unwrap();
}

/// From a selected chip to another one in its place.
#[test]
fn another_part_takes_the_place() {
    let dir = std::env::temp_dir().join(format!("ecad-instead-app-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let own = ecad_library::Places { built_in: true, ..Default::default() };
    let symbol = ecad_library::Libraries::with(&own).symbol("Regulator_Linear:AMS1117-3.3").unwrap();
    let mut page = ecad_schematic::Page::parse(r#"(kicad_sch (version 20250114) (uuid "top") (paper "A4"))"#).unwrap();
    page.edit("Place", |e| {
        let at = ecad_geom::pt(100_000_000, 80_000_000);
        let node = e.add_symbol(&symbol.doc, "Regulator_Linear:AMS1117-3.3", at, 1)?;
        e.set_field(node, "MPN", "AMS1117-3.3")
    })
    .unwrap();
    std::fs::write(dir.join("a.kicad_sch"), page.doc.write(ecad_sexpr::Style::Normal).replace("U?", "U1")).unwrap();
    let mut p = Person::at(Document::open(&dir.join("a.kicad_sch")).unwrap());
    p.app.own_parts = Some(dir.join("own"));
    p.clicks(100.0, 78.5);
    p.clicks_button("other parts");
    let found = (0..600).find_map(|_| {
        p.wait(0.05);
        std::thread::sleep(std::time::Duration::from_millis(50));
        p.app.shown_stand_ins()
    });
    let found = found.expect("the libraries are read");
    assert!(found.len() > 3 && found[0].1, "{found:?}");
    p.clicks_button("take part 0");
    p.wait(0.05);
    let field = |p: &Person, name: &str| {
        let design = &p.doc().pages.as_ref().unwrap().design;
        design.symbol(&design.parts[0]).field(name).map(str::to_owned)
    };
    assert_eq!(field(&p, "Value").as_ref(), Some(&found[0].0));
    assert_eq!(field(&p, "MPN"), None);
    assert!(notice(&p).contains("U1 is"), "{}", notice(&p));
    p.presses(Key::Escape);
    p.command('z');
    assert_eq!(field(&p, "Value").as_deref(), Some("AMS1117-3.3"));
    std::fs::remove_dir_all(dir).unwrap();
}
