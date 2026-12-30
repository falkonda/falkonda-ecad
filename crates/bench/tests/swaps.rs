//! Hot swap controllers: the current goes through a shunt and a transistor beside the chip, which only
//! looks at the output.

mod common;

use common::{board, part, two};
use ecad_bench::{Bench, Settings, Work};
use ecad_board::{Board, NetId};
use ecad_intent::Intent;
use ecad_roles::Roles;
use ecad_rules::{NoShapes, Rules};

/// 24 V through a shunt of 5 mΩ with four pins and a transistor of 1.7 mΩ, to 470 µF. `start` is where the
/// pin that switches it on goes.
fn swap(name: &str, transistor: &str, start: &str) -> Board {
    board(&[
        two("Connector_BarrelJack:BarrelJack", "J1", "24V", "/IN", "GND"),
        part(
            "Resistor_SMD:R_Shunt_4026",
            "R1",
            "5m",
            &[
                ("1", "/IN", "", "passive"),
                ("2", "/FEEL_P", "", "passive"),
                ("3", "/FEEL_N", "", "passive"),
                ("4", "/DRAIN", "", "passive"),
            ],
        ),
        part(
            "Package_TO_SOT_SMD:Infineon_PG-HSOF-8-1",
            "Q1",
            transistor,
            &[
                ("1", "/GATE", "G", "input"),
                ("2", "/VMOT", "S", "passive"),
                ("3", "/DRAIN", "D", "passive"),
            ],
        ),
        part(
            "Package_SO:MSOP-10_3x3mm_P0.5mm",
            "U1",
            name,
            &[
                ("1", "/FEEL_N", "SENSE", "input"),
                ("2", "/FEEL_P", "VIN", "power_in"),
                ("3", start, "UVLO", "input"),
                ("5", "GND", "GND", "power_in"),
                ("6", "/TIMER", "TIMER", "passive"),
                ("9", "/VMOT", "OUT", "input"),
                ("10", "/GATE", "GATE", "output"),
            ],
        ),
        two("Resistor_SMD:R_0603", "R2", "100k", "/IN", "/START"),
        two("Resistor_SMD:R_0603", "R3", "10k", "/START", "GND"),
        two("Capacitor_SMD:C_0603", "C1", "100nF", "/TIMER", "GND"),
        two("Capacitor_THT:CP_Radial_D10", "C2", "470uF", "/VMOT", "GND"),
        two("Connector_JST:JST_XH", "J2", "Motor", "/VMOT", "GND"),
    ])
}

fn with(board: &Board, amps: f64, look: impl FnOnce(&Bench, &dyn Fn(&str) -> NetId, &dyn Fn(&str) -> usize)) {
    let roles = Roles::of(board);
    let intent = Intent::of(board, &roles, &Rules::load(board, &NoShapes));
    let net = |name: &str| NetId(board.nets.iter().position(|n| **n == *name).unwrap() as u32);
    let part = |name: &str| board.footprints.iter().position(|f| f.reference() == name).unwrap();
    let settings = Settings { loads: vec![(net("/VMOT"), amps)], ..Settings::default() };
    look(&Bench::new(board, &roles, &intent, &settings), &net, &part);
}

#[test]
fn the_current_goes_through_the_transistor() {
    // One by a name that isn't known: how it is wired tells it.
    for name in ["LM5069MM-2", "XY1234"] {
        with(&swap(name, "IPT017N10NM5LF2", "/START"), 5.0, |bench, net, part| {
            let state = bench.run(Work::Most).unwrap();
            let watts = |name: &str| state.watts[part(name)];
            let close = |a: f64, b: f64| assert!((a - b).abs() < 0.02 * b, "{name}: {a} instead of {b}");
            // By Ohm's law, at 5 A.
            close(watts("R1"), 25.0 * 5e-3);
            close(watts("Q1"), 25.0 * 1.7e-3);
            assert!(watts("U1") < 0.3, "{}", watts("U1"));
            let lost = state.volts[net("/IN").0 as usize] - state.volts[net("/VMOT").0 as usize];
            close(lost, 5.0 * 6.7e-3);
            let says = &bench.parts[part("U1")].says;
            assert_eq!(says, "holds Q1 on, and lets about 10 A through, by its shunt");
        });
    }
}

/// It fills the capacitors with a set current: 470 µF get to nine tenths of 24 V with 10 A in 1.02 ms, a
/// bit less with what the capacitor itself resists.
#[test]
fn it_limits_the_current_at_the_start() {
    with(&swap("LM5069MM-2", "IPT017N10NM5LF2", "/START"), 0.0, |bench, net, _| {
        let (rest, most) = (bench.run(Work::Normal).unwrap(), bench.run(Work::Most).unwrap());
        let story = bench.story(&rest, &most).unwrap();
        let load = story.courses.iter().find(|c| c.net == net("/VMOT")).unwrap();
        let up = load.up.unwrap();
        assert!((0.95e-3..1.05e-3).contains(&up), "{up}");
    });
}

#[test]
fn held_at_ground_it_is_off() {
    with(&swap("LM5069MM-2", "IPT017N10NM5LF2", "GND"), 1.0, |bench, net, part| {
        let state = bench.run(Work::Normal).unwrap();
        assert!(state.volts[net("/VMOT").0 as usize].abs() < 1.0);
        assert_eq!(bench.parts[part("U1")].says, "off, as its pin UVLO is at ground");
    });
}

/// A transistor of 99 mΩ with 40 A would make 158 W.
#[test]
fn no_number_is_told_that_nothing_reaches() {
    with(&swap("LM5069MM-2", "BSC990N10", "/START"), 40.0, |bench, _, part| {
        let (rest, most) = (bench.run(Work::Normal).unwrap(), bench.run(Work::Most).unwrap());
        let notes = bench.notes(&rest, &most, None);
        let own = notes.iter().find(|n| n.part == Some(part("Q1") as u32) && n.text.contains("warm")).unwrap();
        assert!(own.text.contains("over 300 °C") && own.text.contains("Nothing gets that hot"), "{}", own.text);
    });
}
