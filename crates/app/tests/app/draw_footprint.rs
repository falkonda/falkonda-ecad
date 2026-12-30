//! Footprints drawn and changed by hand.

use crate::person::Person;
use crate::update::{SMALL, library};
use ecad_app::app::Command;
use ecad_app::document::Target;
use ecad_app::facts::Unit;
use ecad_app::input::{Button, Event, Key};
use ecad_app::settings::Setting;

impl Person {
    fn clicks_on_footprint(&mut self, x: f64, y: f64) {
        self.drags_on_footprint([x, y], [x, y]);
    }

    fn drags_on_footprint(&mut self, from: [f64; 2], to: [f64; 2]) {
        for (i, [x, y]) in [from, to].into_iter().enumerate() {
            let at = self.app.place_on_footprint(x, y).unwrap();
            self.does(Event::Pointer(at));
            self.does(if i == 0 { Event::Press(Button::Left) } else { Event::Release(Button::Left) });
        }
    }

    fn fills(&mut self, field: &str, words: &str) {
        self.clicks_button(field);
        self.command('a');
        self.types(words);
        self.presses(Key::Enter);
    }

    fn pads(&self) -> Vec<(String, [f64; 2], [f64; 2])> {
        self.app.drawn_pads()
    }
}

/// A board with two parts that have `Parts:Small`, and the schematic beside it.
fn board(name: &str) -> (Person, std::path::PathBuf) {
    let (mut p, dir) = Person::with_schematic(name);
    p.app.own_parts = Some(dir.join("own"));
    library(&dir);
    for (x, y) in [(50.8, 50.8), (76.2, 50.8)] {
        p.clicks(x, y);
        let doc = p.app.doc.as_mut().unwrap();
        let all = doc.selection.clone();
        doc.set(&all, &Setting::Field("Footprint".into()), "Parts:Small", Unit::default()).unwrap();
    }
    p.presses(Key::F8);
    p.presses(Key::Enter);
    p.waits_until("the board is there", |p| !p.doc().is_schematic());
    p.wait(0.1);
    p.app.doc.as_mut().unwrap().selection = vec![Target::Part(0)];
    p.wait(0.1);
    (p, dir)
}

fn ids(p: &Person) -> Vec<String> {
    p.doc().board.footprints.iter().map(|f| f.lib_id.clone()).collect()
}

fn noted(p: &mut Person, id: &str) -> usize {
    p.app.run(Command::Switch);
    let page = p.doc().pages.as_ref().unwrap().page();
    let count = page.symbols.iter().filter(|s| s.field("Footprint") == Some(id)).count();
    p.app.run(Command::Switch);
    count
}

#[test]
fn a_part_of_the_board_gets_other_pads() {
    let (mut p, dir) = board("draw-pads");
    p.clicks_button("change footprint");
    p.wait(0.2);
    let before = p.pads();
    assert_eq!(before.len(), 2, "{:?}", p.app.wrong_with_footprint());

    // A number belongs to the pad that was chosen then, also if one clicks the next one at once.
    let [a, b] = [before[0].1, before[1].1];
    p.clicks_on_footprint(a[0], a[1]);
    p.clicks_button("pad width");
    p.command('a');
    p.types("0.7");
    p.clicks_on_footprint(b[0], b[1]);
    let widths = |p: &Person| p.pads().iter().map(|p| p.2[0]).collect::<Vec<_>>();
    assert_eq!(widths(&p), [0.7, before[1].2[0]]);
    p.command('z');
    assert_eq!(widths(&p), [before[0].2[0], before[1].2[0]]);
    p.command('y');
    assert_eq!(widths(&p)[0], 0.7);

    // Dragged, on the grid.
    p.drags_on_footprint(b, [b[0] + 0.5, b[1]]);
    assert!((p.pads()[1].1[0] - b[0] - 0.5).abs() < 1e-6, "{:?}", p.pads());

    p.command('s');
    assert!(p.app.wrong_with_footprint().is_none(), "it closes");
    assert_eq!(ids(&p), ["My_Parts:Small", "My_Parts:Small"]);
    let x: Vec<i32> = p.doc().board.footprints.iter().map(|f| f.pads[0].stack.on(ecad_board::Layer::F_CU).size.x).collect();
    assert_eq!(x, [700_000, 700_000]);
    let said = p.app.notice.as_ref().unwrap().text.clone();
    assert!(said.starts_with("My_Parts:Small is saved. ") && said.ends_with(" have it now"), "{said}");
    assert_eq!(noted(&mut p, "My_Parts:Small"), 2);
    p.command('z');
    assert_eq!(ids(&p), ["Parts:Small", "Parts:Small"]);
    assert_eq!(noted(&mut p, "My_Parts:Small"), 0, "the undo is for both");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_one_part_gets_other_pads_if_one_says_so() {
    let (mut p, dir) = board("draw-pads-one");
    p.app.run(Command::DrawFootprint);
    p.wait(0.1);
    let at = p.pads()[0].1;
    p.clicks_on_footprint(at[0], at[1]);
    p.fills("pad height", "0.9");
    p.clicks_button("footprint for all");
    p.command('s');
    let mut all = ids(&p);
    all.sort();
    assert_eq!(all, ["My_Parts:Small", "Parts:Small"]);
    assert_eq!(noted(&mut p, "My_Parts:Small"), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn from_the_schematic_both_halves_get_it() {
    let (mut p, dir) = board("draw-pads-page");
    p.app.run(Command::Switch);
    p.wait(0.2);
    p.clicks(50.8, 50.8);
    p.app.run(Command::DrawFootprint);
    p.wait(0.1);
    let at = p.pads()[0].1;
    p.clicks_on_footprint(at[0], at[1]);
    p.fills("pad height", "0.9");
    p.command('s');
    assert!(p.app.wrong_with_footprint().is_none());
    p.app.run(Command::Switch);
    assert_eq!(ids(&p), ["My_Parts:Small", "My_Parts:Small"]);
    assert_eq!(noted(&mut p, "My_Parts:Small"), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_new_footprint_is_drawn_from_nothing() {
    let (mut p, dir) = Person::with_schematic("draw-pads-new");
    p.app.own_parts = Some(dir.join("own"));
    p.app.run(Command::DrawFootprint);
    p.wait(0.1);
    p.clicks_button("Draw a new one");
    p.wait(0.1);
    p.command('a');
    p.types("ZQX-8");
    p.presses(Key::Enter);
    p.clicks_button("footprint Pad");
    p.clicks_on_footprint(-2.0, -1.9);
    p.clicks_button("footprint Choose");
    p.clicks_on_footprint(-2.0, -1.9);
    p.fills("pad width", "1.5");
    p.fills("pad height", "0.6");
    p.fills("copies", "3");
    p.fills("copies down", "1.27");
    p.clicks_button("make copies");
    let numbers = |p: &Person| p.pads().iter().map(|p| p.0.clone()).collect::<Vec<_>>();
    assert_eq!(numbers(&p), ["1", "2", "3", "4"]);
    let last = p.pads()[3].1;
    assert!((last[1] - 1.91).abs() < 1e-6 && last[0] == -2.0, "{last:?}");

    // The same again on the right, and then counted as a chip is.
    p.command('a');
    p.fills("copies", "1");
    p.fills("copies across", "4");
    p.fills("copies down", "0");
    p.clicks_button("make copies");
    assert_eq!(p.pads().len(), 8);
    p.command('a');
    p.clicks_button("count As a chip");
    let at = |p: &Person, n: &str| p.pads().into_iter().find(|p| p.0 == n).unwrap().1;
    assert!(at(&p, "4")[1] > at(&p, "1")[1] && at(&p, "5")[1] > at(&p, "8")[1]);
    assert_eq!([at(&p, "5")[0], at(&p, "8")[0]], [2.0, 2.0]);

    // Two pads on each other are said, and can be taken back.
    p.presses(Key::Escape);
    p.clicks_button("free room");
    assert_eq!(p.app.wrong_with_footprint().unwrap(), Vec::<String>::new());

    // It is not lost by Escape.
    for _ in 0..4 {
        p.presses(Key::Escape);
    }
    assert!(p.app.wrong_with_footprint().is_some());
    p.command('s');
    assert!(p.app.wrong_with_footprint().is_none());
    let file = std::fs::read_to_string(dir.join("own/My_Parts.pretty/ZQX-8.kicad_mod")).unwrap();
    assert_eq!(file.matches("(pad ").count(), 8);
    assert!(file.contains("F.CrtYd") && SMALL.contains("pad"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Without room for the picture the grid was looked for without end.
#[test]
fn a_window_without_room_for_the_picture_does_not_hang() {
    let (mut p, dir) = board("draw-pads-tiny");
    p.does(Event::Resize([20, 20]));
    p.app.run(Command::DrawFootprint);
    p.wait(0.1);
    for size in [[1, 1], [274, 100], [1200, 60], [1200, 800]] {
        p.does(Event::Resize(size));
        p.wait(0.05);
    }
    // With room again it shows all of it.
    let [a, b] = [0.0, 1.0].map(|x| p.app.place_on_footprint(x, 0.0).unwrap());
    assert!(b[0] - a[0] > 20.0, "{a:?} {b:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
