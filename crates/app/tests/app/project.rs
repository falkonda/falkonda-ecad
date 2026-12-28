//! With the schematic and the board of one project.

use crate::person::Person;
use ecad_app::document::{Document, Target};
use ecad_app::input::{Event, Key, Mods};
use ecad_app::question::Next;
use ecad_scene::Source;
use std::path::PathBuf;

fn footprint(name: &str, path: &str, x: f64, nets: [&str; 2]) -> String {
    let pad = |number: usize| {
        let (dx, net) = ([-1.0, 1.0][number - 1], nets[number - 1]);
        format!(
            r#"(pad "{number}" smd rect (at {dx} 0) (size 1 1) (layers "F.Cu") (net {}) (uuid "{name}p{number}"))"#,
            match net {
                "/IN" => r#"1 "/IN""#,
                _ => r#"2 "/Power/OUT""#,
            }
        )
    };
    format!(
        r#"(footprint "R" (layer "F.Cu") (uuid "{name}") (at {x} 20) (path "{path}")
  (property "Reference" "{name}" (at 0 -2) (layer "F.SilkS") (effects (font (size 1 1)))) {} {})"#,
        pad(1),
        pad(2),
    )
}

pub fn board() -> String {
    // One of them has lost its path.
    let parts = [
        footprint("R1", "/r1", 20.0, ["/IN", "/IN"]),
        footprint("R2", "/elsewhere", 40.0, ["/IN", "/Power/OUT"]),
        footprint("R3", "/s1/r3", 60.0, ["/Power/OUT", "/Power/OUT"]),
    ];
    format!(
        r#"(kicad_pcb (version 20240108) (generator "test")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "/IN") (net 2 "/Power/OUT")
  (gr_rect (start 0 0) (end 80 40) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge"))
  (segment (start 21 20) (end 39 20) (width 0.3) (layer "F.Cu") (net 1) (uuid "t1"))
  {})"#,
        parts.concat()
    )
}

impl Person {
    /// Opens the schematic and has the board ready.
    pub fn with_project(name: &str) -> (Person, PathBuf) {
        let (mut p, path) = Person::with_schematic(name);
        let path = path.with_extension("kicad_pcb");
        std::fs::write(&path, board()).unwrap();
        p.app.meet(Document::open(&path).unwrap());
        (p, path)
    }

    pub fn sees_board(&self) -> bool {
        !self.doc().is_schematic()
    }
}

#[test]
fn a_part_is_selected_on_both_sides() {
    let (mut p, _) = Person::with_project("both");
    // Large enough that nothing has to be brought closer.
    p.does(Event::Resize([1600, 1000]));
    p.wait(1.0);
    p.clicks(50.8, 50.8);
    assert_eq!(p.has(), ["Part  R1"]);
    p.presses(Key::Tab);
    assert!(p.sees_board());
    assert_eq!(p.has(), ["Part on the front  R1"]);
    // By its name, as the path leads nowhere.
    p.clicks(40.0, 20.0);
    assert_eq!(p.has(), ["Part on the front  R2"]);
    p.presses(Key::Tab);
    assert!(!p.sees_board());
    assert_eq!(p.has(), ["Part  R2"]);
}

#[test]
fn switching_goes_to_the_sheet_of_a_part() {
    let (mut p, _) = Person::with_project("sheet");
    p.presses(Key::Tab);
    p.wait(0.5);
    p.clicks(60.0, 20.0);
    p.presses(Key::Tab);
    assert_eq!((p.sheet(), p.has()), ("Power", vec!["Part  R3".to_owned()]));
}

#[test]
fn a_sheet_stands_for_its_parts() {
    let (mut p, _) = Person::with_project("parts");
    p.clicks(114.0, 53.0);
    p.presses(Key::Tab);
    assert_eq!(p.has(), ["Part on the front  R3"]);
}

#[test]
fn wires_and_tracks_stand_for_their_net() {
    let (mut p, _) = Person::with_project("nets");
    p.clicks(63.0, 50.8);
    p.presses(Key::Tab);
    assert_eq!(p.has(), ["Net  IN"]);
    p.presses(Key::Tab);
    assert_eq!(p.has(), ["Net  IN"]);
}

#[test]
fn each_side_keeps_its_view() {
    let (mut p, _) = Person::with_project("views");
    let page = p.app.camera.pose();
    p.presses(Key::Tab);
    p.wait(0.5);
    p.presses(Key::Letter('f'));
    assert!(p.app.camera.flipped());
    p.presses(Key::Tab);
    assert_eq!((p.app.camera.pose(), p.app.camera.flipped()), (page, false));
    p.presses(Key::Tab);
    assert!(p.app.camera.flipped());
}

#[test]
fn changes_on_the_other_side_are_not_lost() {
    let (mut p, path) = Person::with_project("save");
    p.presses(Key::Tab);
    p.wait(0.5);
    p.clicks(40.0, 20.0);
    p.drags([40.0, 20.0], [40.0, 30.0]);
    p.presses(Key::Tab);
    assert!(!p.doc().is_unsaved() && p.app.is_unsaved());
    p.app.leave(Next::Close);
    assert!(p.app.question.is_some());
    p.presses(Key::Escape);
    p.command('s');
    assert!(!p.app.is_unsaved());
    let saved = Document::open(&path).unwrap();
    let r2 = saved.board.footprint("R2").unwrap();
    assert_eq!(r2.transform.translate.y, 30_000_000);
}

/// Everything on the boards listed in the file `ECAD_PROJECTS`, to the schematic and back.
#[test]
#[ignore = "needs projects"]
fn there_and_back() {
    let list = std::fs::read_to_string(std::env::var("ECAD_PROJECTS").unwrap()).unwrap();
    for path in list.lines().map(PathBuf::from) {
        let mut p = Person::at(Document::open(&path).unwrap());
        p.app.meet(Document::open(&path.with_extension("kicad_sch")).unwrap());
        let doc = p.doc();
        let parts = (0..doc.board.footprints.len()).map(|f| Target::Part(f as u32));
        let pads = (0..doc.scene.items.len()).filter(|&i| {
            matches!(doc.scene.items[i].source, Source::Pad { .. })
                && !doc.net_name(doc.net_of(Target::Item(i as u32))).is_empty()
        });
        let all: Vec<_> = parts.chain(pads.map(|i| Target::Item(i as u32))).collect();
        let (mut lost, mut other) = (Vec::new(), Vec::new());
        for &t in &all {
            p.app.select(vec![t]);
            let name = p.doc().brief(t);
            p.presses(Key::Tab);
            let there = p.doc().selection.clone();
            if there.is_empty() {
                lost.push(name);
                p.presses(Key::Tab);
                continue;
            }
            p.presses(Key::Tab);
            if !p.doc().selection.contains(&t) {
                other.push(format!("{name} is {:?}", p.has()));
            }
        }
        println!(
            "{}: {} of {} lost {lost:?}, other {other:?}",
            path.display(),
            lost.len(),
            all.len()
        );
    }
}

#[test]
fn a_new_project_gets_a_folder_with_a_page_and_a_board() {
    let dir = std::env::temp_dir().join(format!("ecad-app-new-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut p = Person::at(Document::new("other.kicad_pcb".into(), {
        ecad_board::Board::parse(board()).unwrap()
    }));
    p.app.requests.clear();
    p.does(Event::Mods(Mods { command: true, ..Mods::default() }));
    p.presses(Key::Letter('n'));
    p.does(Event::Mods(Mods::default()));
    // Without a folder for boards the system asks where it goes.
    assert_eq!(p.app.requests, [ecad_app::app::Request::NameProject]);

    p.does(Event::Create(dir.join("Lamp v1.2")));
    while p.app.is_loading() || p.app.is_loading_other() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        p.wait(0.01);
    }
    let file = dir.join("Lamp v1.2").join("Lamp v1.2.kicad_sch");
    assert_eq!(p.doc().path, file);
    assert!(p.app.has_other_half() && !p.app.is_unsaved());
    p.presses(Key::Tab);
    assert!(p.sees_board());

    // A second one of that name does not touch the first.
    let before = std::fs::read(&file).unwrap();
    p.does(Event::Create(dir.join("Lamp v1.2.kicad_pro")));
    assert!(p.app.notice.as_ref().unwrap().error);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn enter_is_enough_for_a_new_board() {
    let dir = std::env::temp_dir().join(format!("ecad-app-name-{}", std::process::id()));
    let mut p = Person::at(Document::new("other.kicad_pcb".into(), {
        ecad_board::Board::parse(board()).unwrap()
    }));
    p.app.home = Some(dir.clone());
    let arrives = |p: &mut Person| {
        while p.app.is_loading() || p.app.is_loading_other() {
            std::thread::sleep(std::time::Duration::from_millis(1));
            p.wait(0.01);
        }
    };
    p.command('n');
    p.presses(Key::Enter);
    arrives(&mut p);
    assert_eq!(p.doc().path, dir.join("Board 1").join("Board 1.kicad_sch"));

    // The next one goes beside it. A name that is taken is not accepted.
    p.command('n');
    p.types("Board 1");
    p.presses(Key::Enter);
    assert!(!p.app.is_loading());
    p.presses(Key::Letter('a'));
    p.command('a');
    p.types("Lamp/2");
    p.presses(Key::Enter);
    assert!(!p.app.is_loading());
    p.command('a');
    p.types("Lamp");
    p.presses(Key::Enter);
    arrives(&mut p);
    assert_eq!(p.doc().path, dir.join("Lamp").join("Lamp.kicad_sch"));

    // The number that is free is offered, and Escape makes nothing.
    p.command('n');
    p.presses(Key::Escape);
    p.command('n');
    p.presses(Key::Enter);
    arrives(&mut p);
    assert_eq!(p.doc().path.file_stem().unwrap(), "Board 2");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_search_on_a_board_finds_sheets() {
    let (mut p, _) = Person::with_project("sheet-search");
    p.app.run(ecad_app::app::Command::Switch);
    p.wait(0.1);
    assert!(p.sees_board());
    p.command('k');
    p.types("power");
    // The sheet comes before the net on it.
    p.presses(Key::Enter);
    p.wait(0.1);
    assert!(!p.sees_board());
    assert_eq!(p.sheet(), "Power");
}

#[test]
fn jobs_of_the_board_can_be_asked_for_in_the_schematic() {
    use ecad_app::app::Command;
    let (mut p, _) = Person::with_project("board-jobs");
    p.does(Event::Resize([1600, 1000]));
    p.wait(1.0);
    assert!(!p.sees_board());
    assert!(!p.asks_for_files().is_empty());
    assert!(p.sees_board());
    // Right after a change they already speak of it.
    let on_board = |all: &[String]| all.iter().find(|d| d.contains("not on the board")).cloned();
    while p.app.guide.is_behind() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        p.wait(0.01);
    }
    p.presses(Key::Escape);
    let before = on_board(&p.asks_for_files());
    p.presses(Key::Escape);
    p.clicks(40.0, 20.0);
    assert_eq!(p.has(), ["Part on the front  R2"]);
    p.app.run(Command::Delete);
    let after = on_board(&p.asks_for_files());
    assert!(after.is_some() && after != before, "{before:?} {after:?}");

    // With nothing there, they say how to begin.
    let dir = std::env::temp_dir().join(format!("ecad-no-parts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (mut p, _) = Person::with_project("no-parts");
    p.does(Event::Create(dir.join("New")));
    while p.app.is_loading() || p.app.is_loading_other() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        p.wait(0.01);
    }
    for c in [Command::Number, Command::Tidy, Command::Usual, Command::Make, Command::Route] {
        p.app.notice = None;
        p.app.run(c);
        p.wait(0.1);
        let says = p.app.notice.as_ref().map(|n| n.text.clone()).unwrap_or_default();
        let begins = ["There are no parts yet", "The board is still empty"];
        assert!(begins.iter().any(|b| says.starts_with(b)), "{c:?}: {says}");
    }
    // The key for the running board asks for the same, not for a place for each part.
    p.app.notice = None;
    p.presses(Key::F(10));
    p.wait(0.1);
    let says = p.app.notice.as_ref().map(|n| n.text.clone()).unwrap_or_default();
    assert!(says.starts_with("The board is still empty"), "{says}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_command_of_the_other_side_says_where_it_works() {
    use ecad_app::app::Command;
    let (mut p, _) = Person::with_project("other-side");
    let says = |p: &mut Person, c: Command| {
        p.app.notice = None;
        p.app.run(c);
        p.app.notice.as_ref().map(|n| n.text.clone()).unwrap_or_default()
    };
    assert_eq!(says(&mut p, Command::Track), "“Lay a track” works on the board. Tab goes there");
    assert_eq!(says(&mut p, Command::ZoomToSelection), "Select something first");
    assert!(!p.sees_board());
    p.presses(Key::Tab);
    p.wait(0.1);
    p.app.notice = None;
    p.presses(Key::Letter('a'));
    let told = p.app.notice.as_ref().map(|n| n.text.as_str());
    assert_eq!(told, Some("“Place a part” works in the schematic. Tab goes there"));
    // Hidden lines are not forgotten.
    assert_eq!(says(&mut p, Command::Loose), "Open connections are hidden. K shows them again");
    assert_eq!(says(&mut p, Command::Loose), "Open connections are shown");
    p.does(Event::Paste(String::new()));
    let told = p.app.notice.as_ref().map(|n| n.text.as_str());
    assert_eq!(told, Some("Nothing to paste. Copy parts, wires or tracks first"));
}
