//! Several boards in one product.

use crate::person::Person;
use ecad_app::app::{App, Command};
use ecad_app::document::Document;
use ecad_app::input::{Button, Event, Key};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A board with one plug of four pins on these nets.
fn board(path: &Path, nets: [&str; 4]) {
    let names: String = nets.iter().enumerate().map(|(i, n)| format!("(net {} \"{n}\")", i + 1)).collect();
    let pad = |i: usize, n: &str| format!("(pad \"{i}\" thru_hole circle (at {} 0) (size 1.2 1.2) (drill 0.75) (layers \"*.Cu\" \"*.Mask\") (net {i} \"{n}\"))", 2 * i);
    let pads: String = nets.iter().enumerate().map(|(i, n)| pad(i + 1, n)).collect();
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6)) (paper \"A4\")
        (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user) (3 \"B.Mask\" user) (25 \"Edge.Cuts\" user))
        (net 0 \"\") {names}
        (footprint \"Connector_JST:JST_PH_B4B-PH-K_1x04_P2.00mm_Vertical\" (layer \"F.Cu\") (at 10 10)
          (property \"Reference\" \"J1\" (at 0 0 0) (layer \"F.Cu\")) (property \"Value\" \"Plug\" (at 0 0 0) (layer \"F.Cu\")) {pads})
        (gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\")))"
    );
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::write(path.with_extension("kicad_pro"), "{}").unwrap();
}

fn waits(p: &mut Person, until: impl Fn(&App) -> bool) {
    for _ in 0..20_000 {
        if until(&p.app) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
        p.wait(0.01);
    }
    panic!("it takes too long: {:#?}", p.app.shown_product());
}

fn clicks(p: &mut Person, button: &str) {
    p.wait(0.5);
    p.clicks_button(button);
    p.wait(0.5);
}

/// From one place on screen to another.
fn drags(p: &mut Person, from: [f64; 2], to: [f64; 2]) {
    p.does(Event::Pointer(from));
    p.does(Event::Press(Button::Left));
    p.does(Event::Pointer(to));
    p.does(Event::Release(Button::Left));
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ecad-app-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn boards_are_added_joined_and_put_right() {
    let folder = folder("product");
    let main = folder.join("main/main.kicad_pcb");
    board(&main, ["GND", "+3V3", "SDA", "SCL"]);
    board(&folder.join("eye/eye.kicad_pcb"), ["GND", "+3V3", "SDA", "SCL"]);
    board(&folder.join("fan/fan.kicad_pcb"), ["+3V3", "GND", "SCL", "SDA"]);
    let mut p = Person::at(Document::open(&main).unwrap());
    p.app.run(Command::Product);
    p.wait(0.2);
    // The boards beside it are offered. What clearly belongs together is joined at once.
    clicks(&mut p, "add eye");
    waits(&mut p, |a| a.shown_product().is_some_and(|s| s.0.links.len() == 1));
    let file = folder.join(format!("{}.ecad_product", folder.file_name().unwrap().to_string_lossy()));
    assert!(file.is_file(), "it lies above all of its boards");
    assert!(p.app.shown_product().unwrap().1.is_empty());
    // Undone, it stays apart.
    p.wait(0.5);
    clicks(&mut p, "Undo in the product");
    assert!(p.app.shown_product().unwrap().0.links.is_empty());
    clicks(&mut p, "add fan");
    waits(&mut p, |a| a.shown_product().is_some_and(|s| s.0.boards.len() == 3));
    if let Some(i) = p.app.shown_product().unwrap().0.links.iter().position(|l| l.ends[0].board == "main") {
        panic!("{i} was joined again");
    }
    // By hand, plug by plug, to one with its pins in another order.
    clicks(&mut p, "plug main.J1");
    clicks(&mut p, "plug fan.J1");
    let (product, found) = p.app.shown_product().unwrap();
    assert_eq!(product.links.last().unwrap().title(), "main.J1 – fan.J1");
    assert!(product.links.last().unwrap().pins.is_some() && found.iter().all(|f| f.fix.is_none()), "the wires are crossed at once: {found:#?}");
    clicks(&mut p, "pins by number");
    let found = p.app.shown_product().unwrap().1;
    let wrong = found.iter().find(|f| f.fix.is_some()).expect("the order is wrong").key.clone();
    clicks(&mut p, &format!("fix {wrong}"));
    let (product, found) = p.app.shown_product().unwrap();
    assert!(product.links.last().unwrap().pins.is_some());
    assert!(found.iter().all(|f| f.fix.is_none()), "{found:#?}");
    // What was done is in the file.
    let kept = ecad_product::Product::open(&file).unwrap();
    assert_eq!(&kept, p.app.shown_product().unwrap().0);
    let label = if p.app.place_of_button("Make all files").is_some() { "Make all files" } else { "Make them anyway" };
    clicks(&mut p, label);
    waits(&mut p, |a| a.made_product().is_some());
    assert!(p.app.made_product().unwrap().join("cables.csv").is_file());
    // Escape goes back step by step, first from the connection to all of them.
    p.presses(Key::Escape);
    assert!(p.app.shown_product().is_some());
    p.presses(Key::Escape);
    assert!(p.app.shown_product().is_none());
    // Another board of it can be opened from there.
    p.app.run(Command::Product);
    waits(&mut p, |a| a.shown_product().is_some());
    clicks(&mut p, "Open fan");
    waits(&mut p, |a| !a.is_loading() && a.doc.as_ref().is_some_and(|d| d.name().starts_with("fan")));
    // The file itself opens the page, too.
    p.app.update([Event::File(file)], 100.0);
    assert!(p.app.in_window());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn all_boards_stand_in_3d_and_can_be_put_elsewhere() {
    let folder = folder("in-case");
    let main = folder.join("main/main.kicad_pcb");
    board(&main, ["GND", "+3V3", "SDA", "SCL"]);
    board(&folder.join("eye/eye.kicad_pcb"), ["GND", "+3V3", "SDA", "SCL"]);
    let mut p = Person::at(Document::open(&main).unwrap());
    p.app.run(Command::Product);
    p.wait(0.2);
    clicks(&mut p, "add eye");
    waits(&mut p, |a| a.shown_product().is_some_and(|s| s.0.links.len() == 1));
    clicks(&mut p, "the product as In 3D");
    waits(&mut p, |a| a.board_in_case(1).is_some());
    p.wait(0.5);
    let spot = |p: &Person, b: usize| p.app.shown_product().and_then(|s| s.0.boards[b].spot);
    // Not on the board first: that only turns the view.
    let at = |p: &Person| p.app.board_in_case(1).unwrap().map(f64::from);
    let k = p.app.ui.scale as f64;
    let before = at(&p);
    drags(&mut p, [before[0] * k, before[1] * k], [before[0] * k + 60.0, before[1] * k]);
    p.wait(0.5);
    assert_eq!(spot(&p, 1), None);
    assert_ne!(at(&p), before, "it turned");
    // Chosen, it goes where the pointer goes. The other one stays where it was.
    let from = at(&p).map(|v| v * k);
    drags(&mut p, from, from);
    p.wait(0.5);
    drags(&mut p, from, [from[0] + 80.0, from[1] + 10.0]);
    waits(&mut p, |a| a.shown_product().is_some_and(|s| s.0.boards[1].spot.is_some()));
    let to = at(&p).map(|v| v * k);
    assert!((to[0] - from[0] - 80.0).abs() < 25.0, "{from:?} {to:?}");
    assert!(spot(&p, 0).is_some());
    let height = spot(&p, 1).unwrap().at[2];
    clicks(&mut p, "more Height");
    waits(&mut p, |a| a.shown_product().is_some());
    assert_eq!(spot(&p, 1).unwrap().at[2], height + 1.0);
    clicks(&mut p, "turn over");
    waits(&mut p, |a| a.shown_product().is_some());
    assert!(spot(&p, 1).unwrap().is_over);
    clicks(&mut p, "Save the product as STEP");
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    let file = folder.join(format!("{name}.step"));
    waits(&mut p, |_| file.is_file());
    p.wait(0.5);
    clicks(&mut p, "find its place");
    waits(&mut p, |a| a.shown_product().is_some());
    assert_eq!(spot(&p, 1), None);
    // What was done is in the file.
    let kept = ecad_product::Product::open(&folder.join(format!("{name}.ecad_product"))).unwrap();
    assert_eq!(kept.boards[1].spot, None);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_new_board_begins_at_a_plug() {
    let folder = folder("begins");
    let main = folder.join("main/main.kicad_pcb");
    board(&main, ["GND", "+3V3", "TX", "RX"]);
    let mut p = Person::at(Document::open(&main).unwrap());
    p.app.run(Command::Product);
    p.wait(0.2);
    clicks(&mut p, "plug main.J1");
    clicks(&mut p, "begin a board");
    // The name is picked, so that typing takes its place.
    p.types("gps");
    clicks(&mut p, "begin it");
    waits(&mut p, |a| a.shown_product().is_some_and(|s| s.0.links.len() == 1));
    let (product, found) = p.app.shown_product().unwrap();
    assert_eq!(product.links[0].title(), "main.J1 – gps.J1");
    assert!(found.iter().all(|f| f.level != ecad_product::Level::Wrong), "{found:#?}");
    let page = ecad_schematic::Design::load(&folder.join("gps/gps.kicad_sch")).unwrap();
    assert!(page.parts.iter().any(|p| p.reference == "J1"));
    clicks(&mut p, "open the new board");
    waits(&mut p, |a| !a.is_loading() && a.doc.as_ref().is_some_and(|d| d.name().starts_with("gps")));
    std::fs::remove_dir_all(&folder).unwrap();
}
