//! The first switch-on of a real board, step by step.

use crate::person::Person;
use ecad_app::document::Document;
use ecad_app::input::Key;
use ecad_bench::Act;
use ecad_board::Board;

/// 5 V, a resistor of 1 kΩ and one of 1 kΩ to ground: 2.5 V in between.
fn board() -> Board {
    let part = |lib: &str, name: &str, value: &str, x: f64, nets: [&str; 2]| {
        let pad = |n: usize, y: f64| {
            let net = nets[n - 1];
            format!(r#"(pad "{n}" smd rect (at 0 {y}) (size 2 2) (layers "F.Cu" "F.Mask") (net "{net}") (pinfunction "{n}") (pintype "passive"))"#)
        };
        format!(
            r#"(footprint "{lib}" (layer "F.Cu") (at {x} 10) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS"))
            (property "Value" "{value}" (at 0 0) (layer "F.Fab")) {}{})"#,
            pad(1, -1.5),
            pad(2, 1.5)
        )
    };
    let text = format!(
        r#"(kicad_pcb (version 20260206) (generator "test") (general (thickness 1.6))
        (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
        (gr_rect (start 0 0) (end 60 20) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
        {}{}{}{}{})"#,
        part("Connector_JST:JST_XH_1x02", "J1", "Power", 5.0, ["+5V", "GND"]),
        part("Capacitor_SMD:C_0805", "C1", "10uF 16V", 15.0, ["+5V", "GND"]),
        part("Resistor_SMD:R_0805", "R1", "1k", 25.0, ["+5V", "HALF"]),
        part("Resistor_SMD:R_0805", "R2", "1k", 35.0, ["HALF", "GND"]),
        part("Capacitor_SMD:C_0805", "C2", "100nF", 45.0, ["HALF", "GND"]),
    );
    Board::parse(&text).unwrap()
}

fn person() -> Person {
    let mut p = Person::at(Document::new("a.kicad_pcb".into(), board()));
    p.does(ecad_app::input::Event::Mods(ecad_app::input::Mods { shift: true, ..Default::default() }));
    p.presses(Key::F(10));
    p.does(ecad_app::input::Event::Mods(Default::default()));
    for _ in 0..20_000 {
        p.wait(0.01);
        if !p.app.switch_on.is_busy() {
            p.wait(0.5);
            return p;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the steps are never worked out");
}

/// Goes on until the voltage of a net is asked for.
fn goes_to(p: &mut Person, net: &str) {
    p.clicks_button("Begin");
    for _ in 0..30 {
        p.wait(0.5);
        let now = p.app.switch_on.measures().map(|n| p.doc().board.nets[n.0 as usize].clone());
        let step = p.app.switch_on.now().expect("a step");
        let (act, range) = (step.act, step.range);
        if act == Act::Volts && now.as_deref() == Some(net) {
            return;
        }
        match act {
            Act::Volts => {
                let (low, high) = range.unwrap();
                p.types(&format!("{}", (low + high) / 2.0));
                p.presses(Key::Enter);
                p.wait(0.1);
                p.clicks_button("Next step");
            }
            Act::Ohms => p.clicks_button("It does"),
            Act::Feed => p.clicks_button("It has power"),
            _ => p.clicks_button("All is right"),
        }
    }
    panic!("{net} is never asked for");
}

#[test]
fn a_wrong_voltage_names_the_part() {
    let mut p = person();
    let first = p.app.switch_on.first().expect("it has a supply");
    assert!(!first.is_stopped);
    goes_to(&mut p, "HALF");
    // Both tips are where the text says.
    let tips = p.app.switch_on.tips().expect("a place to measure");
    assert_eq!(p.doc().board.nets[p.doc().board.footprints[tips.black.part as usize].pads[tips.black.pad as usize].net.0 as usize], "GND");
    // Digits are no commands here, and a comma is as good as a point.
    p.types("4,9");
    p.presses(Key::Enter);
    p.wait(0.2);
    let verdict = p.app.switch_on.verdict(p.doc());
    let first = p.app.switch_on.first().unwrap();
    let says: Vec<&str> = verdict.suspects.iter().map(|s| first.cases.all[s.case].says.as_str()).collect();
    assert!(says.iter().any(|s| s.contains("R2")) && !says.iter().any(|s| s.contains("C1")), "{says:?}");
    // Once it is repaired, it goes on.
    let was = p.app.switch_on.now().unwrap().title.clone();
    p.clicks_button("Repaired, go on");
    p.wait(0.2);
    assert_ne!(p.app.switch_on.now().unwrap().title, was);
}

#[test]
fn readings_stay_when_the_board_changes() {
    let mut p = person();
    goes_to(&mut p, "HALF");
    p.types("2500mV");
    p.presses(Key::Enter);
    p.wait(0.2);
    assert!(p.app.switch_on.verdict(p.doc()).wrong.is_empty());
    assert_eq!(p.app.switch_on.read_at("HALF"), Some(2.5));
    // Closed and opened again, all is still there.
    p.app.run(ecad_app::app::Command::FirstOn);
    p.wait(0.3);
    p.app.run(ecad_app::app::Command::FirstOn);
    p.wait(0.3);
    assert_eq!(p.app.switch_on.read_at("HALF"), Some(2.5));
}
