//! The supplies of a large instrument: a socket with its voltage as its value, a transistor that works
//! as a diode, a module with several outputs, quiet regulators that one resistor sets, and chips
//! whose drawing says what they take.

mod common;

use common::{board, part, two};
use ecad_bench::{Bench, Settings, State, Work, pins};
use ecad_board::{Board, NetId};
use ecad_intent::Intent;
use ecad_roles::{Drawn, Roles};
use ecad_rules::{NoShapes, Rules};

fn chip(name: &str, value: &str, load: &str, supplies: &[&str]) -> String {
    let numbers: Vec<String> = (1..=supplies.len()).map(|n| n.to_string()).collect();
    let mut pads: Vec<_> =
        numbers.iter().zip(supplies).map(|(n, net)| (&**n, *net, "VDD", "power_in")).collect();
    pads.push(("99", "GND", "GND", "power_in"));
    let text = part("Package_BGA:BGA-100", name, value, &pads);
    let field = format!(r#"(property "Load" "{load}" (at 0 0) (layer "F.Fab")) (pad "1""#);
    text.replacen(r#"(pad "1""#, &field, 1)
}

fn instrument() -> Board {
    board(&[
        part(
            "Connector:Conn_1x02_P2.54mm",
            "J1",
            "12V 7A",
            &[("1", "Net-(F1-Pad1)", "Pin_1", "passive"), ("2", "GND", "Pin_2", "passive")],
        ),
        two("Fuse:Fuse_1812_4532Metric", "F1", "7A", "Net-(F1-Pad1)", "/IN_F"),
        part(
            "Package_TO_SOT_SMD:TDSON-8-1",
            "Q1",
            "CSD17311Q5",
            &[
                ("1", "/IN_F", "S", "passive"),
                ("4", "/GATE", "G", "input"),
                ("5", "+12V", "D", "passive"),
            ],
        ),
        part(
            "Package_TO_SOT_SMD:SOT-23-6",
            "U1",
            "LM74700QDBV",
            &[
                ("1", "/CAP", "VCAP", "output"),
                ("2", "GND", "GND", "power_in"),
                ("3", "/IN_F", "EN", "input"),
                ("4", "+12V", "CATHODE", "input"),
                ("5", "/GATE", "GATE", "output"),
                ("6", "/IN_F", "ANODE", "power_in"),
            ],
        ),
        part(
            "Package_BGA:BGA-209",
            "U2",
            "LTM4671",
            &[
                ("1", "+12V", "VIN", "power_in"),
                ("2", "GND", "GND", "power_in"),
                ("3", "+1V0", "VOUT0", "power_out"),
                ("4", "+3V3", "VOUT1", "power_out"),
            ],
        ),
        part(
            "Package_DFN_QFN:DFN-10-1EP_3x3mm_P0.5mm",
            "U3",
            "LT3045xDD",
            &[
                ("1", "+3V3", "IN", "power_in"),
                ("5", "+3V3", "EN/UV", "input"),
                ("7", "Net-(U3-SET)", "SET", "input"),
                ("8", "GND", "GND", "power_in"),
                ("9", "+1V8A", "OUTS", "input"),
                ("10", "+1V8A", "OUT", "power_out"),
            ],
        ),
        two("Resistor_SMD:R_0402_1005Metric", "R1", "18k", "Net-(U3-SET)", "GND"),
        two("Capacitor_SMD:C_0603_1608Metric", "C1", "4.7uF", "Net-(U3-SET)", "GND"),
        chip("U4", "XC7K160T-2FFG676C", "1V0=4A 9A 3V3=200mA", &["+1V0", "+1V0", "+3V3"]),
        chip("U5", "HMCAD1520", "0.36W", &["+1V8A", "+1V8A"]),
    ])
}

fn with(
    settings: &[(&str, f64)],
    look: impl FnOnce(&Bench, &dyn Fn(&str) -> NetId, &dyn Fn(&str) -> usize),
) {
    let board = instrument();
    let roles = Roles::with_pins(&board, &Drawn::default(), &pins(&board, None));
    let intent = Intent::of(&board, &roles, &Rules::load(&board, &NoShapes));
    let net = |name: &str| NetId(board.nets.iter().position(|n| n == name).unwrap() as u32);
    let part = |name: &str| roles.parts.iter().position(|p| p.reference == name).unwrap();
    let mut own = Settings::default();
    own.loads.extend(settings.iter().map(|&(name, amps)| (net(name), amps)));
    look(&Bench::new(&board, &roles, &intent, &own), &net, &part);
}

fn at(state: &State, net: NetId) -> f64 {
    state.volts[net.0 as usize]
}

#[test]
fn a_whole_instrument_without_setup() {
    with(&[], |bench, net, part| {
        assert_eq!(bench.inputs.len(), 1, "{:?}", bench.inputs);
        assert_eq!(bench.inputs[0].volts, 12.0);
        let normal = bench.run(Work::Normal).unwrap();
        let most = bench.run(Work::Most).unwrap();
        // 100 µA through 18 kΩ.
        assert!((at(&normal, net("+1V8A")) - 1.8).abs() < 0.01);
        assert!((at(&normal, net("+1V0")) - 1.0).abs() < 0.01);
        // 4 W and 0.66 W for the large chip, and what the converter with a chip behind it takes.
        let takes = |state: &State, name: &str| state.watts[part(name)];
        assert!((takes(&normal, "U4") - 4.66).abs() < 0.05, "{}", takes(&normal, "U4"));
        assert!((takes(&most, "U4") - 9.66).abs() < 0.2, "{} {}", takes(&most, "U4"), at(&most, net("+1V0")));
        assert!((takes(&normal, "U5") - 0.36).abs() < 0.01);
        // 0.2 A at 1.8 V, from 3.3 V.
        assert!((takes(&normal, "U3") - 0.3).abs() < 0.02, "{}", takes(&normal, "U3"));
        // An eighth on top of 5.3 W, and not the 6 W of a chip of its size at 12 V.
        assert!((0.6..0.95).contains(&takes(&normal, "U2")), "{}", takes(&normal, "U2"));
        // A diode would lose 0.3 W or more, and get 0.7 V too little through.
        assert!(takes(&normal, "Q1") < 0.01, "{}", takes(&normal, "Q1"));
        assert!(at(&normal, net("+12V")) > 11.8);
        assert!(bench.parts[part("U4")].says.contains("field Load"));
        assert!(!bench.supplies(&normal).iter().any(|s| s.net == net("Net-(U3-SET)")));
    });
}

#[test]
fn something_outside_takes_from_a_net() {
    with(&[("+3V3", 1.0)], |bench, net, _| {
        let normal = bench.run(Work::Normal).unwrap();
        let own = bench.supplies(&normal).into_iter().find(|s| s.net == net("+3V3")).unwrap();
        assert!((own.amps - 1.4).abs() < 0.02, "{}", own.amps);
        // No part takes it, so nobody can be named for it.
        let most = bench.run(Work::Most).unwrap();
        bench.notes(&normal, &most, None);
    });
}
