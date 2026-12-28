//! Symbols drawn and changed by hand.

use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::input::{Button, Event, Key};

impl Person {
    fn drags_pin(&mut self, number: &str, by: [f64; 2]) {
        let [x, y] = self.app.place_of_pin(number).unwrap();
        self.does(Event::Pointer([x, y]));
        self.does(Event::Press(Button::Left));
        self.does(Event::Pointer([x + by[0], y + by[1]]));
        self.does(Event::Release(Button::Left));
    }

    fn symbol_of(&self, reference: &str) -> String {
        let design = &self.doc().pages.as_ref().unwrap().design;
        let has = |s: &&ecad_schematic::Symbol| s.fields.iter().any(|f| f.name == "Reference" && f.value == reference);
        design.pages.iter().flat_map(|(_, p)| &p.symbols).find(has).unwrap().lib_id.clone()
    }

    fn name_of(&self, number: &str) -> String {
        self.app.drawn_pins().into_iter().find(|p| p.0 == number).unwrap().1
    }
}

#[test]
fn a_part_of_the_schematic_gets_another_symbol() {
    let (mut p, dir) = Person::with_schematic("draw-part");
    p.app.own_parts = Some(dir.join("own"));
    p.clicks(50.8, 50.8);
    let before = p.symbol_of("R1");
    p.clicks_button("change symbol");
    p.wait(0.2);
    assert_eq!(p.app.drawn_pins().len(), 2);

    // What is typed belongs to the pin that was chosen then, also if one clicks the next pin at once.
    p.drags_pin("1", [0.0, 0.0]);
    p.clicks_button("pin name");
    p.command('a');
    p.types("HOT");
    p.drags_pin("2", [0.0, 0.0]);
    assert_eq!([p.name_of("1"), p.name_of("2")].map(|n| n == "HOT"), [true, false]);
    p.command('z');
    assert_ne!(p.name_of("1"), "HOT");
    p.command('y');
    assert_eq!(p.name_of("1"), "HOT");

    p.command('s');
    assert!(p.app.wrong_with_symbol().is_none(), "it closes");
    let now = p.symbol_of("R1");
    assert!(now.starts_with("My_Parts:"), "{now}");
    p.command('z');
    assert_eq!(p.symbol_of("R1"), before);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn wires_never_end_in_the_open_by_a_new_symbol() {
    let (mut p, dir) = Person::with_schematic("draw-moved");
    p.app.own_parts = Some(dir.join("own"));
    p.clicks(50.8, 50.8);
    let before = p.symbol_of("R1");
    p.app.run(Command::DrawSymbol);
    p.wait(0.2);
    p.drags_pin("1", [90.0, 0.0]);
    p.command('s');
    assert!(p.app.wrong_with_symbol().is_none());
    assert_eq!(p.symbol_of("R1"), before);
    let words = p.app.notice.as_ref().unwrap().text.clone();
    assert!(words.contains("R1, R2, R3 keep the old symbol"), "{words}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_symbol_is_drawn_from_nothing() {
    let (mut p, dir) = Person::with_schematic("draw-new");
    p.app.own_parts = Some(dir.join("own"));
    p.app.run(Command::DrawSymbol);
    p.wait(0.1);
    p.clicks_button("Draw a new one");
    p.wait(0.1);
    p.command('a');
    p.types("ZQX99");
    p.presses(Key::Enter);
    p.clicks_button("draw Pin");
    let [x, y, w, h] = p.app.place_of_symbol().unwrap();
    for (i, name) in ["VIN", "GND"].into_iter().enumerate() {
        p.does(Event::Pointer([x + w * 0.2, y + h * (0.4 + 0.2 * i as f64)]));
        p.does(Event::Press(Button::Left));
        p.does(Event::Release(Button::Left));
        p.types(name);
        p.presses(Key::Enter);
    }
    assert_eq!(p.app.drawn_pins(), [("1".into(), "VIN".into()), ("2".into(), "GND".into())]);

    // Two pins can't have one number.
    p.clicks_button("pin number");
    p.command('a');
    p.types("1");
    p.presses(Key::Enter);
    assert_eq!(p.app.wrong_with_symbol().unwrap(), ["Pin 1 is there already, as VIN"]);
    assert_eq!(p.name_of("2"), "GND");

    // It is not lost by Escape.
    p.presses(Key::Escape);
    p.presses(Key::Escape);
    p.presses(Key::Escape);
    assert!(p.app.wrong_with_symbol().is_some());
    p.command('s');
    assert!(p.app.wrong_with_symbol().is_none());
    let text = std::fs::read_dir(dir.join("own")).unwrap().count();
    assert!(text > 0);
    std::fs::remove_dir_all(dir).unwrap();
}
