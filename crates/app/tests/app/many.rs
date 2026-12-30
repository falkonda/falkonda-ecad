//! Several boards on one sheet.

use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Document;
use ecad_app::input::Key;
use ecad_board::Board;
use std::path::Path;
use std::time::Duration;

fn waits(p: &mut Person, until: impl Fn(&Person) -> bool) {
    for _ in 0..20_000 {
        if until(p) {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
        p.wait(0.01);
    }
    panic!("it takes too long");
}

#[test]
fn a_sheet_is_chosen_changed_and_written() {
    let folder = std::env::temp_dir().join(format!("ecad-many-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let course = Path::new(env!("CARGO_MANIFEST_DIR")).join("courses/blinker.kicad_pcb");
    let mut p = Person::at(Document::new(folder.join("a.kicad_pcb"), Board::open(&course).unwrap()));
    p.app.run(Command::Many);
    waits(&mut p, |p| p.app.sheet_of_many().is_some());
    let count = |p: &Person| p.app.sheet_of_many().unwrap().unwrap().plan.count();
    assert_eq!(count(&p), 30);
    p.presses(Key::Enter);
    waits(&mut p, |p| p.app.has_written_many());
    let made = folder.join("fabrication-panel");
    for name in ["a-panel-gerber.zip", "a-panel.kicad_pcb", "a-panel-all-pos.csv"] {
        assert!(made.join(name).exists(), "{name}");
    }
    let sheet = Board::open(&made.join("a-panel.kicad_pcb")).unwrap();
    assert!(sheet.footprints.iter().any(|f| f.reference() == "30-U1"));
    let list = std::fs::read_to_string(made.join("a-panel-all-pos.csv")).unwrap();
    assert!(list.contains("30-R1") && !list.contains("FID"), "{list}");
    p.presses(Key::Enter);
    assert!(p.app.sheet_of_many().is_none());
    std::fs::remove_dir_all(&folder).unwrap();
}
