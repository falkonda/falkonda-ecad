//! Choosing parts from the libraries and putting them on a page.

use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::input::{Event, Key};
use std::path::Path;
use std::time::Duration;

const LIBRARY: &str = r##"(kicad_symbol_lib (version 20231120) (generator "test")
  (symbol "Bar" (pin_names (offset 0) hide) (in_bom yes) (on_board yes)
    (property "Reference" "R" (at 0 2.54 0) (effects (font (size 1.27 1.27))))
    (property "Value" "Bar" (at 0 -2.54 0) (effects (font (size 1.27 1.27))))
    (property "Description" "A quizzical resistor" (at 0 0 0) (effects (font (size 1.27 1.27)) hide))
    (symbol "Bar_1_1"
      (pin passive line (at -3.81 0 0) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27)))))
      (pin passive line (at 3.81 0 180) (length 1.27) (name "~" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))
  (symbol "Twins" (in_bom yes) (on_board yes)
    (property "Reference" "U" (at 0 2.54 0) (effects (font (size 1.27 1.27))))
    (property "Value" "Twins" (at 0 -2.54 0) (effects (font (size 1.27 1.27))))
    (symbol "Twins_1_1"
      (pin input line (at -5.08 0 0) (length 2.54) (name "A" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27))))))
    (symbol "Twins_2_1"
      (pin input line (at -5.08 0 0) (length 2.54) (name "B" (effects (font (size 1.27 1.27)))) (number "2" (effects (font (size 1.27 1.27)))))))
  (symbol "EARTHX" (power) (pin_names (offset 0)) (in_bom yes) (on_board yes)
    (property "Reference" "#PWR" (at 0 -6.35 0) (effects (font (size 1.27 1.27)) hide))
    (property "Value" "EARTHX" (at 0 -3.81 0) (effects (font (size 1.27 1.27))))
    (symbol "EARTHX_1_1"
      (pin power_in line (at 0 0 270) (length 0) (name "~" (effects (font (size 1.27 1.27)))) (number "1" (effects (font (size 1.27 1.27))))))))"##;

fn library(dir: &Path) {
    std::fs::write(dir.join("Bench.kicad_sym"), LIBRARY).unwrap();
    let table = r#"(sym_lib_table (version 7)
  (lib (name "Bench")(type "KiCad")(uri "${KIPRJMOD}/Bench.kicad_sym")(options "")(descr "")))"#;
    std::fs::write(dir.join("sym-lib-table"), table).unwrap();
}

impl Person {
    fn chooses(&mut self, key: char, words: &str) {
        self.presses(Key::Letter(key));
        self.types(&key.to_string());
        while self.app.is_reading_libraries() {
            std::thread::sleep(Duration::from_millis(2));
            self.wait(0.01);
        }
        self.types(words);
    }

    /// References, values and units of what is on the page, in the order of the file.
    pub fn parts(&self) -> Vec<String> {
        let design = &self.doc().pages.as_ref().unwrap().design;
        let parts =
            design.parts.iter().map(|p| format!("{} {}", design.reference_with_unit(p), p.value));
        parts.collect()
    }
}

#[test]
fn a_size_gives_the_footprint_and_the_order_number() {
    let (mut p, dir) = Person::with_schematic("size");
    library(&dir);
    p.chooses('a', "4k7 0603 1%");
    let first = p.app.offered_parts().into_iter().next();
    // The design has a resistor already.
    assert_eq!(first.as_deref(), Some("R 4k7"));
    assert!(p.app.offered_parts().iter().all(|n| !n.contains("Heater") && !n.contains("Photo")));
    p.presses(Key::Enter);
    p.clicks(63.5, 120.65);
    let page = p.doc().pages.as_ref().unwrap().page();
    let new = page.symbols.last().unwrap();
    assert_eq!(new.field("Value"), Some("4k7"));
    assert_eq!(new.field("Footprint"), Some("Resistor_SMD:R_0603_1608Metric"));
    assert_eq!(new.field("MPN"), Some("RC0603FR-074K7L"));
    assert_eq!(new.field("Tolerance"), Some("1%"));
}

/// KiCad's library gives this chip with 16 pins a package with 14.
#[test]
fn pins_without_a_pad_are_told() {
    let (mut p, _) = Person::with_schematic("pads");
    for (name, pins) in [("MC3486N", &["15", "16"][..]), ("NE555P", &[])] {
        p.chooses('a', name);
        for _ in 0..200 {
            if p.app.pins_without_pad().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            p.wait(0.05);
        }
        assert_eq!(
            p.app.pins_without_pad().as_deref(),
            Some(&pins.iter().map(|p| p.to_string()).collect::<Vec<_>>()[..]),
            "{name}"
        );
        p.presses(Key::Escape);
    }
}

#[test]
fn a_part_is_found_by_its_use_and_put_into_a_wire() {
    let (mut p, dir) = Person::with_schematic("place");
    library(&dir);
    let before = p.parts();
    let wires = p.doc().pages.as_ref().unwrap().page().lines.len();
    p.chooses('a', "quizz 4k7");
    assert_eq!(p.app.offered_parts(), ["Bench:Bar 4k7"]);
    p.presses(Key::Enter);
    // It hangs on the pointer until it is put down, on the wire between R1 and R2.
    p.points(62.0, 51.0);
    p.wait(0.2);
    assert!(p.app.on_trial().is_some());
    assert_eq!(p.parts(), before);
    p.clicks(63.5, 50.8);
    let now = p.parts();
    assert_eq!(now.len(), before.len() + 1);
    assert!(now.contains(&"R4 4k7".to_owned()), "{now:?}");
    let page = p.doc().pages.as_ref().unwrap().page();
    assert_eq!(page.lines.len(), wires + 1);
    let r4 = page.symbols.last().unwrap();
    let ends_at = |x: f64| {
        let at = |l: &&ecad_schematic::Line| (l.from.x.max(l.to.x) as f64 / 1e6 - x).abs() < 0.01;
        page.lines.iter().find(at).is_some()
    };
    assert_eq!((r4.at.x, r4.at.y), (63_500_000, 50_800_000));
    assert!(ends_at(59.69), "the wire ends at the first pin");

    // Another one follows, until Escape.
    p.clicks(63.5, 120.65);
    assert!(p.parts().contains(&"R5 4k7".to_owned()));
    p.presses(Key::Escape);
    assert!(p.app.on_trial().is_none());
    p.command('z');
    p.command('z');
    assert_eq!(p.parts(), before);
}

#[test]
fn units_of_a_part_follow_each_other() {
    let (mut p, dir) = Person::with_schematic("units");
    library(&dir);
    let before = p.parts().len();
    p.chooses('a', "twins");
    p.presses(Key::Enter);
    for x in [50.8, 76.2, 101.6] {
        p.clicks(x, 127.0);
    }
    let mut now = p.parts();
    now.retain(|n| n.contains("Twins"));
    assert_eq!(now, ["U1A Twins", "U1B Twins", "U2A Twins"]);
    assert_eq!(p.parts().len(), before + 3);
    p.presses(Key::Escape);
    // Those that the design has come first.
    p.chooses('a', "");
    assert!(p.app.offered_parts().contains(&"Bench:Twins".to_owned()));
}

#[test]
fn power_jumps_to_a_pin_and_names_its_net() {
    let (mut p, dir) = Person::with_schematic("power");
    library(&dir);
    p.chooses('p', "earthx");
    assert_eq!(p.app.offered_parts(), ["Bench:EARTHX"]);
    p.presses(Key::Enter);
    // The left pin of R1 is at 45.72, 50.8.
    p.clicks(45.9, 51.0);
    p.presses(Key::Escape);
    let pages = p.doc().pages.as_ref().unwrap();
    let symbol = pages.page().symbols.last().unwrap();
    assert_eq!((symbol.at.x, symbol.at.y), (45_720_000, 50_800_000));
    assert!(p.parts().contains(&"#PWR01 EARTHX".to_owned()), "{:?}", p.parts());
    assert!(pages.nets.all.iter().any(|n| n.name == "EARTHX"));
}

#[test]
fn a_footprint_is_chosen_for_the_selected_parts() {
    let (mut p, dir) = Person::with_schematic("footprints");
    let folder = dir.join("Shapes.pretty");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, pads) in [("Zigzag_Two", 2), ("Zigzag_Three", 3)] {
        let pad = |i: i32| format!(r#"(pad "{i}" smd rect (at {i} 0) (size 1 1) (layers "F.Cu"))"#);
        let pads: String = (1..=pads).map(pad).collect();
        let text = format!(r#"(footprint "{name}" (version 20240108) (layer "F.Cu") {pads})"#);
        std::fs::write(folder.join(format!("{name}.kicad_mod")), text).unwrap();
    }
    let table = r#"(fp_lib_table (version 7)
  (lib (name "Shapes")(type "KiCad")(uri "${KIPRJMOD}/Shapes.pretty")(options "")(descr "")))"#;
    std::fs::write(dir.join("fp-lib-table"), table).unwrap();

    p.clicks(50.8, 50.8);
    p.app.run(Command::Footprint);
    while p.app.is_reading_libraries() {
        std::thread::sleep(Duration::from_millis(2));
        p.wait(0.01);
    }
    // R1 has two pins, so what has two pads comes first.
    p.types("zigzag");
    assert_eq!(p.app.offered_parts(), ["Shapes:Zigzag_Two", "Shapes:Zigzag_Three"]);
    p.presses(Key::Enter);
    let page = p.doc().pages.as_ref().unwrap().page();
    assert_eq!(page.symbols[0].field("Footprint"), Some("Shapes:Zigzag_Two"));
    assert_eq!(p.has(), ["Part  R1"]);
}

#[test]
fn names_go_beside_a_part_on_request_and_when_it_is_turned() {
    let (mut p, _) = Person::with_schematic("fields");
    let place = |p: &Person| {
        let page = p.doc().pages.as_ref().unwrap().page();
        let s = &page.symbols[0];
        let field = s.fields.iter().find(|f| f.name == "Reference").unwrap();
        (s.fields_placed, field.at)
    };
    p.clicks(50.8, 50.8);
    p.app.run(Command::Fields);
    let (placed, first) = place(&p);
    assert!(placed);
    assert_eq!(p.has(), ["Part  R1"]);
    p.app.run(Command::Turn);
    let (placed, turned) = place(&p);
    assert!(placed && first != turned);
    p.app.run(Command::Undo);
    assert_eq!(place(&p).1, first);
}

#[test]
fn enter_before_the_libraries_are_read_takes_what_they_have() {
    let (mut p, dir) = Person::with_schematic("hasty");
    library(&dir);
    p.presses(Key::Letter('a'));
    p.types("a");
    p.types("quizz 4k7");
    p.presses(Key::Enter);
    while p.app.is_choosing_part() {
        std::thread::sleep(Duration::from_millis(2));
        p.wait(0.01);
    }
    p.clicks(63.5, 120.65);
    assert!(p.parts().contains(&"R4 4k7".to_owned()), "{:?}", p.parts());
}

#[test]
fn the_last_choice_counts_while_the_libraries_are_read() {
    let (mut p, _) = Person::with_schematic("hasty");
    let before = p.parts().len();
    let reads = |p: &mut Person| {
        while p.app.is_reading_libraries() {
            std::thread::sleep(Duration::from_millis(2));
            p.wait(0.01);
        }
        p.wait(0.1);
    };
    let click = |p: &mut Person, part: &str| {
        let row = p.app.ui.place(ecad_app::ui::id(("usual part", part))).expect("its row");
        p.clicks_at(f64::from(row.x + 20.0), f64::from(row.y + 10.0));
    };
    p.wait(0.1);
    click(&mut p, "Device:R");
    click(&mut p, "Device:LED");
    reads(&mut p);
    p.clicks(120.0, 120.0);
    assert!(p.parts().iter().any(|p| p == "D1 LED"), "{:?}", p.parts());
    p.presses(Key::Escape);
    // Escape takes the choice back, however early it comes.
    click(&mut p, "Device:R");
    p.presses(Key::Escape);
    reads(&mut p);
    p.clicks(140.0, 120.0);
    assert_eq!(p.parts().len(), before + 1);
}

/// The part appears on the page, but the mouse is still on the list, so its next click is meant for the list.
#[test]
fn a_second_click_without_a_move_is_for_the_list() {
    use ecad_app::input::{Button, Event};
    let (mut p, _) = Person::with_schematic("still");
    let before = p.parts();
    p.wait(0.1);
    let at = |p: &Person, part: &str| {
        let row = p.app.ui.place(ecad_app::ui::id(("usual part", part))).expect("its row");
        [f64::from(row.x + 20.0), f64::from(row.y + 10.0)]
    };
    let reads = |p: &mut Person| {
        while p.app.is_reading_libraries() {
            std::thread::sleep(Duration::from_millis(2));
            p.wait(0.01);
        }
        p.wait(0.1);
    };
    // The libraries come between the press and the release on the second one.
    let [r, led] = ["Device:R", "Device:LED"].map(|part| at(&p, part));
    p.clicks_at(r[0], r[1]);
    p.does(Event::Pointer(led));
    p.does(Event::Press(Button::Left));
    reads(&mut p);
    p.does(Event::Release(Button::Left));
    // And twice at the same place puts nothing on the page.
    for _ in 0..2 {
        p.does(Event::Press(Button::Left));
        p.does(Event::Release(Button::Left));
        reads(&mut p);
    }
    assert_eq!(p.parts(), before);
    p.clicks(120.0, 120.0);
    assert!(p.parts().contains(&"D1 LED".to_owned()), "{:?}", p.parts());
    assert_eq!(p.parts().len(), before.len() + 1);
}

#[test]
fn a_click_on_the_page_is_kept_while_the_libraries_are_read() {
    let (mut p, _) = Person::with_schematic("early");
    let before = p.parts().len();
    p.wait(0.1);
    let row = p.app.ui.place(ecad_app::ui::id(("usual part", "Device:LED"))).expect("its row");
    p.clicks_at(f64::from(row.x + 20.0), f64::from(row.y + 10.0));
    assert!(p.app.is_reading_libraries());
    p.clicks(120.0, 120.0);
    p.clicks(140.0, 120.0);
    assert_eq!(p.parts().len(), before);
    while p.app.is_reading_libraries() {
        std::thread::sleep(Duration::from_millis(2));
        p.wait(0.01);
    }
    p.wait(0.1);
    let leds = p.parts().into_iter().filter(|p| p.ends_with("LED"));
    assert_eq!(leds.collect::<Vec<_>>(), ["D1 LED", "D2 LED"]);
}

/// A page that slid as a panel came moved the parts away from where the pointer was aimed.
#[test]
fn the_page_stays_where_it_is_once_a_part_is_placed() {
    let dir = std::env::temp_dir().join(format!("ecad-stays-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut p, _) = Person::with_project("stays");
    p.does(Event::Create(dir.join("New")));
    while p.app.is_loading() || p.app.is_loading_other() || p.app.is_reading_libraries() {
        std::thread::sleep(Duration::from_millis(2));
        p.wait(0.01);
    }
    let at = |p: &Person| p.app.camera.to_screen([100e6, 100e6]);
    let first = at(&p);
    p.app.run(Command::Panels);
    p.wait(0.5);
    assert_ne!(at(&p), first, "an untouched page makes room");
    p.app.run(Command::Panels);
    p.wait(0.5);
    p.chooses('a', "resistor");
    p.presses(Key::Enter);
    p.clicks(150.0, 100.0);
    p.presses(Key::Escape);
    assert_eq!(p.parts(), ["R1 R"]);
    let before = at(&p);
    p.app.run(Command::Panels);
    p.wait(0.5);
    assert_eq!(at(&p), before);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The places of what is shown were looked up in libraries that were not there any more, which ended the app.
#[test]
fn the_libraries_can_be_read_again_while_one_looks_for_a_part() {
    let (mut p, dir) = Person::with_schematic("reread");
    library(&dir);
    p.chooses('a', "bench");
    let before = p.app.offered_parts();
    assert!(before.contains(&"Bench:Twins".to_owned()), "{before:?}");
    p.app.run(Command::Reload);
    assert_eq!(p.app.offered_parts(), before);
    p.wait(0.5);
    p.presses(Key::Down);
    p.wait(0.1);
    let _ = std::fs::remove_dir_all(dir);
}

/// The libraries are forgotten at once, but the question about the changes leaves the list of parts open.
#[test]
fn a_file_that_is_read_again_does_not_take_the_list_of_parts_away() {
    let (mut p, dir) = Person::with_schematic("list-reload");
    library(&dir);
    p.chooses('a', "quizzical");
    p.presses(Key::Enter);
    p.clicks(63.5, 120.65);
    p.presses(Key::Escape);
    p.chooses('a', "twins");
    let offered = p.app.offered_parts();
    assert!(!offered.is_empty());
    p.app.run(Command::Reload);
    p.wait(0.05);
    assert!(p.app.is_choosing_part());
    assert_eq!(p.app.offered_parts(), offered);
    let _ = std::fs::remove_dir_all(dir);
}
