//! The whole way from a schematic to a finished board and back, by clicks on what one sees. After each
//! click the app does what the button says, or says why not.

use crate::person::Person;
use crate::update::with_signal;
use ecad_app::app::Command;
use ecad_app::document::Document;
use ecad_app::input::{Button, Event, Key};
use ecad_app::jobs::{Does, Job};
use ecad_geom::Pt;
use std::path::Path;

fn copper(p: &Person) -> usize {
    p.doc().board.layers.iter().filter(|l| l.layer.is_copper()).count()
}

fn places(p: &Person) -> Vec<Pt> {
    p.doc().board.footprints.iter().map(|f| f.transform.translate).collect()
}

impl Person {
    fn clicks_there(&mut self, at: [f64; 2]) {
        self.does(Event::Pointer(at));
        self.does(Event::Press(Button::Left));
        self.does(Event::Release(Button::Left));
    }

    /// Opens the list of a job and clicks on a line of it.
    fn picks(&mut self, job: Job, does: Does) {
        self.app.open_job(Some(job));
        self.wait(0.05);
        let at = self.app.place_of_line(does).unwrap_or_else(|| panic!("{does:?} is not in the list"));
        self.clicks_there(at);
    }

    fn takes_layers(&mut self, n: usize) {
        self.clicks_button(&format!("layers {n}"));
        self.wait(0.05);
        assert_eq!(self.app.layers_now(), Some(n), "the number of layers answers at once");
    }

    fn waits_for_it(&mut self) {
        self.waits_until("all is done", |p| p.app.works_on().is_none());
    }
}

#[test]
fn from_the_schematic_to_the_board_and_back() {
    let (mut p, dir) = with_signal("workflow", "IN");
    p.waits_for_the_path();
    p.picks(Job::Place, Does::PlaceAll);
    p.waits_until("the parts are placed", |p| !p.doc().is_schematic() && p.app.layouts_there().is_some());
    p.waits_until("the layers are known", |p| p.app.layers_offered().is_some());

    // Another number while the router still tries the layouts, and once more while it places.
    p.takes_layers(4);
    assert_eq!(p.app.works_on(), Some("placing"));
    p.takes_layers(6);
    p.takes_layers(4);
    p.waits_for_it();
    assert_eq!(copper(&p), 4);
    assert!(p.app.layouts_there().is_some_and(|l| l.0 > 1) && p.doc().board.tracks.is_empty());

    // Another layout, and then all anew.
    let first = places(&p);
    // The list is drawn once more, now that the router is done.
    p.wait(0.05);
    let at = p.app.place_of_layout(1).expect("there is a second one");
    p.clicks_there(at);
    p.wait(0.2);
    assert!(places(&p) != first && p.app.layouts_there().is_some_and(|l| l.1 == 1));
    let second = places(&p);
    p.picks(Job::Place, Does::PlaceAll);
    p.wait(0.05);
    assert_eq!(p.app.works_on(), Some("placing"));
    p.waits_for_it();
    assert!(places(&p) != second && copper(&p) == 4);
    // One undo goes back to the layout before.
    let third = places(&p);
    p.command('z');
    p.wait(0.1);
    assert_eq!(places(&p), second);
    p.command('y');
    p.wait(0.1);
    assert_eq!(places(&p), third);

    // The tracks.
    p.picks(Job::Route, Does::Run(Command::Route));
    p.wait(0.05);
    p.waits_for_it();
    assert!(!p.doc().board.tracks.is_empty() && places(&p) == third);

    // Other layers after that: placed and routed again, without another click.
    p.takes_layers(2);
    p.waits_for_it();
    assert_eq!(copper(&p), 2);
    assert!(!p.doc().board.tracks.is_empty());
    p.command('z');
    p.wait(0.1);
    // Placing and routing may be two steps.
    if copper(&p) == 2 {
        p.command('z');
        p.wait(0.1);
    }
    assert_eq!((copper(&p), places(&p)), (4, third));
    assert!(!p.doc().board.tracks.is_empty());

    // Placing a board that has tracks of ours begins anew as well.
    p.picks(Job::Place, Does::PlaceAll);
    p.waits_for_it();
    assert_eq!(copper(&p), 4);

    // "Done" puts the list of layouts away, and nothing else.
    if p.app.layouts_there().is_some() {
        p.clicks_button("layout done");
        p.wait(0.1);
        assert!(p.app.layouts_there().is_none() && p.app.layers_offered().is_some());
    }
    p.takes_layers(2);
    p.waits_for_it();
    assert_eq!(copper(&p), 2);

    // After work by hand other layers move nothing, and placing still works.
    let part = p.doc().board.footprints[0].transform.translate;
    p.clicks(f64::from(part.x) * 1e-6, f64::from(part.y) * 1e-6);
    p.presses(Key::Letter('r'));
    p.presses(Key::Escape);
    p.wait(0.5);
    let own = places(&p);
    p.takes_layers(4);
    p.waits_for_it();
    assert_eq!((copper(&p), places(&p)), (4, own));
    assert!(p.app.notice.as_ref().is_some_and(|n| n.text.starts_with("4 copper layers now")));
    p.picks(Job::Place, Does::PlaceAll);
    p.wait(0.05);
    assert_eq!(p.app.works_on(), Some("placing"));
    p.waits_for_it();
    let _ = std::fs::remove_dir_all(dir);
}

/// Clicks around without a plan. Nothing may get stuck, and each click has to be answered.
fn wanders(p: &mut Person, seed: u64, steps: usize) -> Vec<String> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut random = |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as usize % n
    };
    let mut wrong = Vec::new();
    let mut done: Vec<String> = Vec::new();
    for _ in 0..steps {
        p.app.notice = None;
        let before = (p.doc().board.clone(), p.app.works_on());
        let step = match random(12) {
            0..=2 => {
                let n = 2 + 2 * random(3);
                p.wait(0.05);
                if p.app.place_of_button(&format!("layers {n}")).is_none() {
                    wrong.push(format!("no choice of layers after {done:?}"));
                    break;
                }
                p.clicks_button(&format!("layers {n}"));
                p.wait(0.1);
                if p.app.layers_now() != Some(n) {
                    wrong.push(format!("{n} layers are not taken after {done:?}"));
                }
                format!("{n} layers")
            }
            3 | 4 => {
                p.picks(Job::Place, Does::PlaceAll);
                p.wait(0.1);
                if p.app.works_on().is_none() && p.app.notice.is_none() && p.app.layouts_there().is_none() {
                    wrong.push(format!("Place does nothing after {done:?}"));
                }
                "Place".to_owned()
            }
            5 | 6 => {
                p.picks(Job::Route, Does::Run(Command::Route));
                p.wait(0.1);
                let is_same = std::sync::Arc::ptr_eq(&before.0, &p.doc().board);
                if is_same && p.app.works_on() == before.1 && p.app.notice.is_none() {
                    wrong.push(format!("Route does nothing after {done:?}"));
                }
                "Route".to_owned()
            }
            7 | 8 => {
                p.wait(0.05);
                let i = random(3);
                if let Some(at) = p.app.place_of_layout(i) {
                    p.clicks_there(at);
                    p.wait(0.05);
                    if p.app.layouts_there().is_none_or(|l| l.1 != i) {
                        wrong.push(format!("layout {i} is not taken after {done:?}"));
                    }
                    format!("layout {i}")
                } else {
                    continue;
                }
            }
            9 => {
                p.command('z');
                "Undo".to_owned()
            }
            10 => {
                p.command('y');
                "Redo".to_owned()
            }
            _ => {
                let part = p.doc().board.footprints[random(3)].transform.translate;
                p.clicks(f64::from(part.x) * 1e-6, f64::from(part.y) * 1e-6);
                p.presses(Key::Letter('r'));
                p.presses(Key::Escape);
                "turn a part".to_owned()
            }
        };
        done.push(step);
        // Now and then it is left alone until it is done.
        if random(3) > 0 {
            let from = std::time::Instant::now();
            while let Some(what) = p.app.works_on() {
                std::thread::sleep(std::time::Duration::from_millis(1));
                p.wait(0.01);
                if from.elapsed().as_secs() > 300 {
                    wrong.push(format!("{what} never ends after {done:?}"));
                    return wrong;
                }
            }
        }
    }
    wrong
}

#[test]
fn nothing_gets_stuck_whatever_one_clicks() {
    let (mut p, dir) = with_signal("wander", "IN");
    p.app.run(Command::Arrange);
    p.waits_until("the parts are placed", |p| !p.doc().is_schematic() && p.app.layers_offered().is_some());
    p.waits_for_it();
    let mut wrong = Vec::new();
    for seed in 1..=6 {
        wrong.extend(wanders(&mut p, seed, 25));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The same on a board of one's own: `ECAD_WANDER=board.kicad_pcb`, with a seed and a number of steps.
#[test]
#[ignore = "needs a board"]
fn on_any_board() {
    let words = std::env::var("ECAD_WANDER").unwrap();
    let mut words = words.split_whitespace();
    let mut p = Person::at(Document::open(Path::new(words.next().unwrap())).unwrap());
    let mut number = |or: u64| words.next().map_or(or, |w| w.parse().unwrap());
    let (seed, steps) = (number(1), number(30) as usize);
    p.waits_until("the layers are known", |p| p.app.layers_offered().is_some());
    let wrong = wanders(&mut p, seed, steps);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_single_part_is_not_offered_twice_in_the_same_place() {
    let part = r#"(kicad_pcb (version 20241229) (generator "test") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (1 "F.Mask" user) (25 "Edge.Cuts" user))
  (net 0 "")
  (footprint "Lib:R" (layer "F.Cu") (uuid "a") (at 10 10) (attr smd)
    (property "Reference" "R1" (at 0 -1.65) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
    (pad "1" smd rect (at -0.9 0) (size 1 1.4) (layers "F.Cu" "F.Mask"))
    (pad "2" smd rect (at 0.9 0) (size 1 1.4) (layers "F.Cu" "F.Mask"))))"#;
    let board = ecad_board::Board::parse(part.to_owned()).unwrap();
    let mut p = Person::at(Document::new("one.kicad_pcb".into(), board));
    p.app.run(Command::Arrange);
    p.waits_until("the part is placed", |p| p.app.layouts_there().is_some());
    p.waits_for_it();
    p.wait(0.05);
    let all = p.app.layouts_there().unwrap().0;
    let seen = (0..all).filter(|i| p.app.place_of_layout(*i).is_some()).count();
    // Lying and standing. Turned by half a turn or put elsewhere by a hair, nobody sees another one.
    assert!((1..=2).contains(&seen), "{seen} of {all}");
}
