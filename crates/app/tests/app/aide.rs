//! An AI program works on what is open, and a person watches it.

use crate::person::Person;
use ecad_app::app::{Command, Request};
use ecad_app::input::{Button, Event};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, PipeWriter, Write, pipe};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// An AI program at the other end, as real ones talk.
struct Ai {
    to: PipeWriter,
    from: Receiver<Value>,
    folder: PathBuf,
}

impl Drop for Ai {
    fn drop(&mut self) {
        // Only an empty one goes.
        let _ = std::fs::remove_dir(&self.folder);
    }
}

impl Ai {
    fn comes(folder: PathBuf, name: &str) -> Ai {
        let ((theirs, mut to), (from, ours)) = (pipe().unwrap(), pipe().unwrap());
        let doors = folder.clone();
        std::thread::spawn(move || {
            let _ = ecad_link::bridge::run_over(&doors, BufReader::new(theirs), ours);
        });
        let (send, answers) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(from).lines().map_while(Result::ok) {
                let answer: Value = serde_json::from_str(&line).unwrap();
                if send.send(answer["result"].clone()).is_err() {
                    break;
                }
            }
        });
        let hello = json!({"clientInfo": {"name": name}});
        writeln!(to, "{}", json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": hello})).unwrap();
        answers.recv().unwrap();
        Ai { to, from: answers, folder }
    }

    fn begins(&mut self, tool: &str, arguments: Value) {
        let params = json!({"name": tool, "arguments": arguments});
        writeln!(self.to, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params})).unwrap();
    }

    /// The answer, and whether it is a good one.
    fn hears(&mut self, p: &mut Person) -> (bool, String) {
        for _ in 0..20_000 {
            if let Ok(a) = self.from.try_recv() {
                let content = &a["content"][0];
                let words = content["text"].as_str().or(content["mimeType"].as_str());
                return (a["isError"] != json!(true), words.unwrap_or_default().to_owned());
            }
            std::thread::sleep(Duration::from_millis(1));
            p.wait(0.01);
        }
        panic!("no answer came");
    }

    fn asks(&mut self, p: &mut Person, tool: &str, arguments: Value) -> (bool, String) {
        self.begins(tool, arguments);
        self.hears(p)
    }

    fn runs(&mut self, p: &mut Person, says: &str, script: &str) -> (bool, String) {
        self.asks(p, "run", json!({"on": "board", "says": says, "script": script}))
    }
}

impl Person {
    /// Opens the door in a folder that no other test uses.
    fn lets_ai_in(&mut self, test: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("ecad-aide-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        self.app.aide.folder = Some(folder.clone());
        self.app.aide.server = vec!["ecad".to_owned(), "serve".to_owned()];
        self.app.run(Command::Aide);
        self.clicks_button("Let an AI in");
        self.wait(0.05);
        assert!(self.app.aide.has_door());
        folder
    }

    /// Lets one in that has asked for something small.
    fn works_with_ai(&mut self, test: &str) -> Ai {
        let folder = self.lets_ai_in(test);
        let mut ai = Ai::comes(folder, "Tester");
        ai.begins("look", json!({}));
        self.waits_until("an AI asks", |p| p.app.aide.asks().is_some());
        self.clicks_button("Allow");
        let (is_good, said) = ai.hears(self);
        assert!(is_good, "{said}");
        ai
    }

    fn place_of(&self, reference: &str) -> [f64; 2] {
        let parts = &self.doc().board.footprints;
        let at = parts.iter().find(|f| f.reference() == reference).unwrap().transform.translate;
        [f64::from(at.x) / 1e6, f64::from(at.y) / 1e6]
    }

    fn steps(&self) -> Vec<(String, bool)> {
        self.app.aide.told(&self.app)
    }
}

const MOVE: &str = "part(\"R1\").move(1,0)";

#[test]
fn nobody_comes_in_without_being_let() {
    let mut p = Person::new();
    let folder = std::env::temp_dir().join(format!("ecad-aide-shut-{}", std::process::id()));
    p.app.aide.folder = Some(folder.clone());
    p.app.run(Command::Aide);
    p.wait(0.1);
    assert!(!p.app.aide.has_door() && !folder.exists());
    let mut ai = Ai::comes(folder, "Tester");
    let (is_good, said) = ai.asks(&mut p, "look", json!({}));
    assert!(!is_good && said.contains("Let an AI in"), "{said}");
}

#[test]
fn who_is_refused_sees_and_changes_nothing() {
    let mut p = Person::new();
    let folder = p.lets_ai_in("refused");
    let mut ai = Ai::comes(folder.clone(), "Tester");
    ai.begins("look", json!({}));
    p.waits_until("an AI asks", |p| p.app.aide.asks() == Some("Tester"));
    p.clicks_button("No");
    for (tool, on) in [("look", "board"), ("picture", "board")] {
        let (is_good, said) = if tool == "look" { ai.hears(&mut p) } else { ai.asks(&mut p, tool, json!({"on": on})) };
        assert!(!is_good && said.contains("did not let you"), "{said}");
    }
    let (is_good, _) = ai.runs(&mut p, "Move it", MOVE);
    assert!(!is_good);
    assert_eq!(p.place_of("R1"), [10.0, 10.0]);
    // Another one is asked about on its own, and hears it when nobody answers.
    let mut other = Ai::comes(folder, "Other");
    other.begins("look", json!({}));
    p.waits_until("an AI asks", |p| p.app.aide.asks() == Some("Other"));
    let (is_good, said) = other.hears(&mut p);
    assert!(!is_good && said.contains("'Allow'"), "{said}");
}

#[test]
fn a_step_of_an_ai_is_seen_and_can_be_taken_back() {
    let mut p = Person::new();
    let mut ai = p.works_with_ai("step");
    let pose = p.app.camera.pose();
    let (is_good, said) = ai.runs(&mut p, "Move R1 away from the plug", MOVE);
    assert!(is_good && said.contains("changed: 1 part"), "{said}");
    assert_eq!(p.place_of("R1"), [11.0, 10.0]);
    assert_eq!(p.steps(), [("Move R1 away from the plug".to_owned(), true)]);
    // The view stays where the person has it.
    assert!(p.app.camera.pose() == pose);
    assert!(p.app.is_unsaved());

    // The person takes it back, and the AI hears of that.
    p.command('z');
    assert_eq!(p.place_of("R1"), [10.0, 10.0]);
    assert!(!p.steps()[0].1);
    let (_, said) = ai.asks(&mut p, "look", json!({}));
    assert!(said.contains("took back your step: Move R1"), "{said}");
    let (_, said) = ai.asks(&mut p, "look", json!({}));
    assert!(!said.contains("took back"), "{said}");
    p.command('y');
    assert!(p.steps()[0].1);

    // The AI does it over instead of adding to it.
    let edits = json!([{"old": "move(1,0)", "new": "move(3,0)"}]);
    let (is_good, said) = ai.asks(&mut p, "edit", json!({"edits": edits}));
    assert!(is_good, "{said}");
    assert_eq!(p.place_of("R1"), [13.0, 10.0]);
    assert_eq!(p.steps().len(), 1);
    let (is_good, said) = ai.asks(&mut p, "undo", json!({}));
    assert!(is_good, "{said}");
    assert_eq!(p.place_of("R1"), [10.0, 10.0]);
    assert!(!p.doc().can_undo());
}

#[test]
fn a_mistake_changes_nothing_and_can_be_mended() {
    let mut p = Person::new();
    let mut ai = p.works_with_ai("mistake");
    let (is_good, said) = ai.runs(&mut p, "Move", "part(\"R1\").move(1,0)\npart(\"R9\").move(1,0)");
    assert!(!is_good && said.contains("line 2") && said.contains("nothing was changed"), "{said}");
    assert_eq!((p.place_of("R1"), p.steps().len()), ([10.0, 10.0], 0));
    let (is_good, said) = ai.asks(&mut p, "edit", json!({"edits": [{"old": "R9", "new": "R1"}]}));
    assert!(is_good, "{said}");
    assert_eq!(p.place_of("R1"), [12.0, 10.0]);
}

#[test]
fn what_the_person_does_comes_first() {
    let mut p = Person::new();
    let mut ai = p.works_with_ai("first");
    // While a part is held by hand, nothing changes under it.
    let r1 = p.place_of("R1");
    p.clicks(r1[0] - 2.0, r1[1]);
    p.wait(1.0);
    p.points(r1[0] - 2.0, r1[1]);
    p.does(Event::Press(Button::Left));
    p.points(r1[0], r1[1] + 3.0);
    ai.begins("run", json!({"on": "board", "says": "Lock R2", "script": "part(\"R2\").move(0,1)"}));
    let r2 = p.place_of("R2");
    p.wait(0.5);
    assert_eq!((p.place_of("R2"), p.steps().len()), (r2, 0));
    p.does(Event::Release(Button::Left));
    let (is_good, said) = ai.hears(&mut p);
    assert!(is_good, "{said}");
    assert_eq!(p.place_of("R2"), [r2[0], r2[1] - 1.0]);
    assert_ne!(p.place_of("R1"), r1);
    let (_, said) = ai.asks(&mut p, "look", json!({}));
    assert!(!said.contains("took back"), "{said}");
}

#[test]
fn it_can_be_stopped_and_goes_on() {
    let mut p = Person::new();
    let mut ai = p.works_with_ai("stopped");
    p.clicks_button("Stop");
    let (is_good, said) = ai.runs(&mut p, "Move", MOVE);
    assert!(!is_good && said.contains("stopped you"), "{said}");
    // It may still look.
    assert!(ai.asks(&mut p, "look", json!({})).1.contains("The person stopped you"));
    p.clicks_button("Go on");
    assert!(ai.runs(&mut p, "Move", MOVE).0);
    p.clicks_button("no ai");
    p.wait(0.05);
    assert!(!p.app.aide.has_door());
    assert!(!ai.runs(&mut p, "Move", MOVE).0);
    assert_eq!(p.place_of("R1"), [11.0, 10.0]);
}

#[test]
fn each_step_can_wait_for_an_ok() {
    let mut p = Person::new();
    let mut ai = p.works_with_ai("ok");
    p.clicks_button("ai asks first");
    let (_, said) = ai.runs(&mut p, "Move", MOVE);
    assert!(said.contains("decides whether it stays"), "{said}");
    ai.begins("run", json!({"on": "board", "says": "Again", "script": MOVE}));
    p.wait(1.0);
    assert_eq!(p.place_of("R1"), [11.0, 10.0]);
    p.clicks_button("Take back");
    let (is_good, said) = ai.hears(&mut p);
    assert!(is_good && said.contains("took back your step: Move"), "{said}");
    assert_eq!(p.place_of("R1"), [11.0, 10.0]);
    p.clicks_button("Keep");
    assert_eq!(p.steps().last().unwrap(), &("Again".to_owned(), true));
}

#[test]
fn own_changes_go_only_after_a_warning() {
    let mut p = Person::new();
    let mut ai = p.works_with_ai("own");
    ai.runs(&mut p, "Move", MOVE);
    let r2 = p.app.doc.as_ref().unwrap().board.footprints[1].node;
    p.app.doc.as_mut().unwrap().change("Lock", |e| e.set_locked(r2, true).map(|()| None)).unwrap();
    p.wait(0.05);
    let (_, said) = ai.asks(&mut p, "look", json!({}));
    assert!(said.contains("also changed by the person"), "{said}");
    let (is_good, _) = ai.asks(&mut p, "undo", json!({}));
    assert!(!is_good);
    p.clicks_step(1);
    p.clicks_button("take ai step back");
    assert_eq!(p.place_of("R1"), [11.0, 10.0]);
    p.clicks_button("take ai step back");
    assert_eq!(p.place_of("R1"), [10.0, 10.0]);
    assert!(!p.doc().board.footprints[1].locked);
}

#[test]
fn the_view_follows_only_if_wished_and_until_it_is_moved() {
    let mut p = Person::new();
    let mut ai = p.works_with_ai("follow");
    // Far away from the part.
    let away = |p: &mut Person| {
        // The middle of the board's room, wherever the view is.
        p.does(Event::Pointer([750.0, 300.0]));
        for _ in 0..12 {
            p.does(Event::Wheel(1.0));
        }
        p.wait(0.5);
    };
    away(&mut p);
    let pose = p.app.camera.pose();
    ai.runs(&mut p, "Move", MOVE);
    p.wait(0.5);
    assert!(p.app.camera.pose() == pose);
    p.clicks_button("follow the ai");
    p.wait(1.0);
    assert!(p.app.camera.pose() != pose);
    let pose = p.app.camera.pose();
    ai.runs(&mut p, "Move the other", "part(\"R2\").move(0,1)");
    p.wait(1.0);
    assert!(p.app.camera.pose() != pose, "it still follows");
    ai.runs(&mut p, "Move", MOVE);
    p.wait(1.0);
    // Far to the side, as it may be as near as it gets already.
    p.does(Event::Pointer([750.0, 300.0]));
    p.does(Event::Scroll([3000.0, 0.0]));
    p.wait(0.5);
    let pose = p.app.camera.pose();
    ai.runs(&mut p, "Move", MOVE);
    p.wait(1.0);
    assert!(p.app.camera.pose() == pose);
}

#[test]
fn it_works_on_schematics_and_draws_what_it_sees() {
    let (mut p, dir) = Person::with_schematic("aide");
    let mut ai = p.works_with_ai("sheets");
    let (_, said) = ai.asks(&mut p, "look", json!({}));
    assert!(said.contains("schematic: 3 parts"), "{said}");
    let script = "for q in parts(\"R*\"): q.value(\"1k\")";
    let (is_good, said) = ai.asks(&mut p, "run", json!({"on": "schematic", "says": "Smaller resistors", "script": script}));
    assert!(is_good && said.contains("changed: "), "{said}");
    let values = |p: &Person| -> Vec<String> {
        p.doc().pages.as_ref().unwrap().design.parts.iter().map(|q| q.value.clone()).collect()
    };
    assert_eq!(values(&p), ["1k"; 3]);
    let (is_good, said) = ai.asks(&mut p, "picture", json!({"on": "schematic"}));
    assert_eq!((is_good, &*said), (true, "image/png"));
    // Whatever is asked for, the window stays.
    for width in [0.0, -5.0, 1e-9, 1e300] {
        for x in [0.0, -1e300, 1e12] {
            ai.asks(&mut p, "picture", json!({"on": "schematic", "x": x, "y": x, "width": width}));
        }
    }
    let (is_good, said) = ai.asks(&mut p, "save", json!({}));
    assert!(is_good && said == "saved", "{said}");
    assert!(std::fs::read_to_string(dir.join("power.kicad_sch")).unwrap().contains("\"1k\""));
    assert!(ai.asks(&mut p, "undo", json!({})).0);
    assert_eq!(values(&p), ["10k"; 3]);
    let (is_good, said) = ai.runs(&mut p, "Move", MOVE);
    assert!(!is_good && said.contains("no board yet"), "{said}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_setup_can_be_copied() {
    let mut p = Person::new();
    p.lets_ai_in("setup");
    p.clicks_button("copy ai setup");
    let is_setup = |r: &Request| matches!(r, Request::Copy(t) if t.contains("mcpServers") && t.contains("serve"));
    assert!(p.app.requests.iter().any(is_setup));
    // It stays so for the next time.
    assert!(p.app.requests.contains(&Request::Prefs) && p.app.prefs.lets_ai_in);
}

impl Person {
    fn clicks_step(&mut self, id: u64) {
        self.wait(0.05);
        let place = self.app.ui.place(ecad_app::ui::id(("steps of the ai", id))).expect("the step is listed");
        self.does(Event::Pointer([place.x + place.w / 2.0, place.y + place.h / 2.0].map(f64::from)));
        self.does(Event::Press(Button::Left));
        self.does(Event::Release(Button::Left));
    }
}
