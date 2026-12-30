//! Several boards in one product.

use crate::person::Person;
use ecad_app::app::{App, Command};
use ecad_app::document::Document;
use ecad_app::input::{Event, Key};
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
    panic!("it takes too long");
}

fn clicks(p: &mut Person, button: &str) {
    p.wait(0.5);
    let at = p.app.place_of_button(button).unwrap_or_else(|| panic!("there is no button {button}"));
    p.clicks(at[0], at[1]);
    p.wait(0.5);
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
