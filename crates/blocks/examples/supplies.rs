//! Puts one of each kind of supply on a new design, to look at and to check in KiCad:
//! `supplies FOLDER EMPTY.kicad_sch`.

use ecad_blocks::ready::{Supply, Way, add, supply};
use ecad_schematic::{Design, Page};
use std::path::Path;

const ALL: &[(f64, f64, f64, f64, Way)] = &[
    (5.0, 5.0, 3.3, 0.2, Way::Any),
    (9.0, 15.0, 1.8, 1.5, Way::Any),
    (4.5, 5.5, 1.2, 5.0, Way::Any),
    (9.0, 15.0, 5.0, 3.0, Way::Any),
    (12.0, 24.0, 5.0, 4.0, Way::Any),
    (20.0, 36.0, 12.0, 2.5, Way::Any),
    (5.0, 5.0, 3.3, 0.2, Way::Quiet),
    (3.0, 3.3, 1.2, 0.1, Way::Quiet),
    (-12.0, -12.0, -5.0, 0.05, Way::Quiet),
    (12.0, 12.0, -5.0, 0.03, Way::Any),
    (5.0, 5.0, -3.3, 0.02, Way::Quiet),
    (12.0, 12.0, -5.0, 0.8, Way::Any),
    (9.0, 24.0, 5.0, 0.8, Way::Module),
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = Path::new(&args[0]);
    let page = Page::parse(std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let mut design = Design::new(&folder.join("supplies.kicad_sch"), page);
    for (low, high, output, current, way) in ALL.iter().copied() {
        let ask = Supply { input: (low, high), output, current, ambient: 40.0, way };
        match supply(ask) {
            Ok(ready) => {
                println!("{}", ready.summary);
                for n in &ready.notes {
                    println!("    {}: {} ({})", n.role, n.value, n.why);
                }
                ready.check.iter().for_each(|c| println!("    ? {c}"));
                add(&mut design, 0, &ready, None).unwrap();
            }
            Err(why) => println!("{ask:?}: {why}"),
        }
    }
    for (i, (path, page)) in design.pages.iter().enumerate() {
        if design.is_used(i) {
            std::fs::write(path, page.doc.write(Default::default()).to_string()).unwrap();
        }
    }
}
