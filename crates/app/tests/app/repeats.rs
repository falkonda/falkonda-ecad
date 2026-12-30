//! Circuits that are there several times get the layout of the finished one.

#[path = "../../../repeat/tests/channels/mod.rs"]
mod channels;
#[path = "../../../blocks/tests/ring/mod.rs"]
mod ring;

use crate::person::Person;
use channels::{from, heap, neat};
use ecad_app::app::Command;
use ecad_app::document::Document;
use ecad_app::input::{Event, Key, Mods};
use ecad_board::Board;

impl Person {
    /// Clicks a part, and says whether the button is there.
    fn is_offered(&mut self, x: f64, y: f64) -> bool {
        self.presses(Key::Escape);
        self.clicks(x, y);
        self.wait(0.05);
        self.waits_until("they are compared", |p| !p.app.is_looking_for_alike());
        self.wait(0.05);
        self.app.place_of_button("lay out others").is_some()
    }

    fn waits_for_the_others(&mut self) {
        self.waits_until("the others are laid out", |p| !p.app.is_repeating());
    }

    fn last_words(&self) -> &str {
        self.app.notice.as_ref().map_or("", |n| &n.text)
    }

    fn board(&self) -> &Board {
        &self.doc().board
    }
}

fn with_channels(name: &str) -> (Person, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("ecad-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("channels.kicad_pcb");
    let board = channels::board(&[neat(15.0, 10.0), heap(15.0, 60.0), heap(40.0, 60.0)], Some((80.0, 50.0)));
    std::fs::write(&path, board.doc.write(Default::default())).unwrap();
    (Person::at(Document::open(&path).unwrap()), dir)
}

#[test]
fn a_button_lays_the_others_out_alike() {
    let (mut p, dir) = with_channels("others");
    // Of a circuit without tracks there is nothing to take over.
    assert!(!p.is_offered(15.0, 60.0));
    assert_eq!(p.has(), ["Part on the front  U2"]);
    assert!(p.is_offered(15.0, 10.0));
    p.clicks_button("lay out others");
    p.waits_for_the_others();
    assert_eq!(p.last_words(), "CH2 and CH3 are laid out like CH1. Ctrl Z takes it back");
    for part in ["R", "C"] {
        let wanted = from(p.board(), "U1", &format!("{part}1"));
        assert_eq!(from(p.board(), "U2", &format!("{part}2")), wanted);
        assert_eq!(from(p.board(), "U3", &format!("{part}3")), wanted);
    }
    assert_eq!(p.board().tracks.len(), 9);
    // They are selected, to be moved on together. Once all are alike there is no button.
    assert!(p.has().iter().any(|t| t.ends_with("U3")));
    assert!(!p.is_offered(15.0, 10.0));
    p.command('z');
    assert_eq!(p.board().tracks.len(), 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn it_is_told_why_nothing_happens() {
    let (mut p, dir) = with_channels("others-none");
    p.app.run(Command::Repeat);
    assert_eq!(p.last_words(), "Select a part of the circuit that is finished first");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_block_used_again_comes_with_its_layout() {
    let dir = std::env::temp_dir().join(format!("ecad-ring-{}", std::process::id()));
    ring::project(&dir);
    let mut p = Person::at(Document::open(&dir.join("p.kicad_sch")).unwrap());
    p.does(Event::Mods(Mods { shift: true, ..Mods::default() }));
    p.presses(Key::F8);
    p.does(Event::Mods(Mods::default()));
    p.waits_until("it is made", |p| !p.doc().is_schematic() && !p.app.is_making_whole());
    let tracks = p.board().tracks.len();
    assert!(p.board().footprints.len() == 4 && tracks > 0);

    p.presses(Key::Tab);
    p.presses(Key::Escape);
    p.clicks(60.0, 60.0);
    assert_eq!(p.has(), ["Sheet  Ring"]);
    p.command('d');
    p.presses(Key::F8);
    p.wait(0.05);
    assert!(p.app.review.is_none() && p.sees_board(), "{}", p.last_words());
    assert_eq!(p.board().footprints.len(), 8);
    assert_eq!(p.board().tracks.len(), 2 * tracks);
    assert!(p.last_words().starts_with("Ring 2 is laid out like Ring"), "{}", p.last_words());
    for i in 2..=4 {
        assert_eq!(from(p.board(), "R5", &format!("R{}", i + 4)), from(p.board(), "R1", &format!("R{i}")));
    }
    // One step takes the parts back, with all that came along.
    p.command('z');
    assert_eq!((p.board().footprints.len(), p.board().tracks.len()), (4, tracks));
    std::fs::remove_dir_all(dir).unwrap();
}
