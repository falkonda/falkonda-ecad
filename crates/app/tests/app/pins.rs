//! Better pins for the processor, on the board and in the schematic at once.

use crate::person::Person;
use ecad_app::app::Command;
use ecad_app::document::Document;
use ecad_app::input::Key;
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
fn better_pins_go_to_schematic_board_and_program() {
    let folder = std::env::temp_dir().join(format!("ecad-pins-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../pins/tests/lamp");
    for name in ["lamp.kicad_sch", "lamp.kicad_pcb"] {
        std::fs::copy(from.join(name), folder.join(name)).unwrap();
    }
    let mut p = Person::at(Document::open(&folder.join("lamp.kicad_pcb")).unwrap());
    p.app.run(Command::Pins);
    waits(&mut p, |p| p.app.better_pins().is_some());
    let count = |p: &Person| p.app.better_pins().unwrap().unwrap().moves.len();
    assert_eq!(count(&p), 3);
    let net = |p: &Person, pad: &str| {
        let board = &p.doc().board;
        let chip = board.footprint("U1").unwrap();
        let net = chip.pads.iter().find(|p| p.number == pad).unwrap().net;
        board.nets[net.0 as usize].clone()
    };
    assert_eq!(net(&p, "1"), "/SDA");
    let to = p.app.better_pins().unwrap().unwrap().moves.iter().find(|m| m.net == "SDA").unwrap().to.0.clone();
    p.presses(Key::Enter);
    waits(&mut p, |p| p.app.better_pins().is_some_and(|b| b.unwrap().moves.is_empty()));
    assert_eq!(net(&p, &to), "/SDA");
    assert_ne!(net(&p, "1"), "/SDA");
    // The next thing to do is to tell the program.
    p.presses(Key::Enter);
    p.wait(0.1);
    let text = std::fs::read_to_string(folder.join("program-pins/pins.h")).unwrap();
    assert!(text.contains("#define PIN_SDA "), "{text}");
    p.presses(Key::Enter);
    assert!(p.app.better_pins().is_none());
    std::fs::remove_dir_all(&folder).unwrap();
}
