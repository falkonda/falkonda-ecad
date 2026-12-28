//! Parts that get more than they are made for.

mod common;

use common::{board, part, two};
use ecad_bench::{Bench, By, Settings, Strain, What, Work};
use ecad_board::Board;
use ecad_intent::Intent;
use ecad_roles::Roles;
use ecad_rules::{NoShapes, Rules};

/// What each part has to bear, the notes, and how many capacitors need which voltage.
type Found = (Vec<(String, Strain)>, Vec<String>, Vec<(f64, usize)>);

fn found(board: &Board) -> Found {
    let roles = Roles::of(board);
    let intent = Intent::of(board, &roles, &Rules::load(board, &NoShapes));
    let bench = Bench::new(board, &roles, &intent, &Settings::default());
    let mut states = vec![bench.run(Work::Normal).unwrap(), bench.run(Work::Most).unwrap()];
    states.extend(bench.extremes().unwrap());
    let states: Vec<_> = states.iter().collect();
    let strains = bench.strains(&states);
    let notes = bench.strain_notes(&strains).into_iter().map(|n| n.text).collect();
    let choices = bench.choices(&states).into_iter().map(|c| (c.volts, c.parts.len())).collect();
    (strains.into_iter().map(|s| (roles.parts[s.part as usize].reference.clone(), s)).collect(), notes, choices)
}

fn of<'a>(all: &'a [(String, Strain)], name: &str, what: What) -> &'a Strain {
    let own = all.iter().find(|s| s.0 == name && s.1.what == what);
    &own.unwrap_or_else(|| panic!("{name} has no {what:?} in {all:?}")).1
}

fn plug(volts: &str) -> String {
    two("Connector_BarrelJack:BarrelJack", "J1", volts, &format!("+{volts}"), "GND")
}

fn load(net: &str) -> String {
    two("Resistor_SMD:R_1206_3216Metric", "R9", "10k", net, "GND")
}

#[test]
fn a_capacitor_for_too_little() {
    let cap = |name: &str, value: &str| two("Capacitor_SMD:C_0805_2012Metric", name, value, "+24V", "GND");
    let board = board(&[
        plug("24V"),
        load("+24V"),
        cap("C1", "10uF 16V"),
        cap("C2", "100n/25V"),
        cap("C3", "1u 50V X7R"),
        cap("C4", "10u"),
        cap("C5", "GRM21BR61C106KE15L 10uF"),
    ]);
    let (all, notes, choices) = found(&board);
    assert_eq!(all[0].0, "C1", "{all:?}");
    let first = of(&all, "C1", What::Volts);
    assert!((first.is - 24.0).abs() < 0.1 && first.limit == 16.0 && first.by == By::Drawing);
    assert_eq!(of(&all, "C5", What::Volts).limit, 16.0);
    assert_eq!(of(&all, "C3", What::Volts).limit, 50.0);
    assert!(notes.iter().any(|n| n.starts_with("C1 (10uF 16V) has 24 V across it")), "{notes:?}");
    // One that bears it with nothing to spare is only close.
    assert!(notes.iter().any(|n| n.starts_with("Close to") && n.contains("C2 (24 V of 25 V")), "{notes:?}");
    assert!(notes.iter().all(|n| !n.contains("C3")));
    // 36 V would do, and 50 V is what is sold.
    assert_eq!(choices, [(50.0, 1)]);
}

#[test]
fn an_electrolytic_capacitor_the_wrong_way_round() {
    let can = |name: &str, a: &str, b: &str| two("Capacitor_THT:CP_Radial_D8.0mm_P3.50mm", name, "100uF 35V", a, b);
    let (_, notes, _) = found(&board(&[plug("12V"), load("+12V"), can("C1", "+12V", "GND"), can("C2", "GND", "+12V")]));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with("C2 (100uF 35V) is the wrong way round"), "{notes:?}");
}

/// The usual switch for a load, with the gate pulled all the way to ground.
fn switch(volts: &str, transistor: &str) -> Board {
    let plus = format!("+{volts}");
    board(&[
        plug(volts),
        part(
            "Package_TO_SOT_SMD:SOT-23",
            "Q1",
            transistor,
            &[("1", "/GATE", "G", "input"), ("2", &plus, "S", "passive"), ("3", "/OUT", "D", "passive")],
        ),
        two("Resistor_SMD:R_0603_1608Metric", "R1", "1k", "/GATE", "GND"),
        load("/OUT"),
    ])
}

#[test]
fn a_gate_with_too_much() {
    // An AO3415 bears 8 V at its gate and 20 V in all, an AO3401A 12 V and 30 V.
    let (all, notes, _) = found(&switch("12V", "AO3415"));
    assert!((of(&all, "Q1", What::Gate).is - 12.0).abs() < 0.1);
    assert!(notes.iter().any(|n| n.starts_with("Q1 (AO3415) gets 12 V between its gate")), "{notes:?}");
    let (_, notes, _) = found(&switch("5V", "AO3415"));
    assert_eq!(notes, [] as [&str; 0]);
}

#[test]
fn a_full_battery_counts() {
    // Four cells have 14.8 V most of the time, and 16.8 V when they are full.
    let board = board(&[
        two("Connector_JST:JST_VH", "BT1", "4S LiPo 14.8V", "+BATT", "GND"),
        two("Capacitor_SMD:C_1210_3225Metric", "C1", "22uF 16V", "+BATT", "GND"),
        part(
            "Package_SO:SOIC-8",
            "U1",
            "MP1584",
            &[("1", "+BATT", "VIN", "power_in"), ("2", "GND", "GND", "power_in"), ("3", "+12V", "VOUT", "power_out")],
        ),
        load("+12V"),
    ]);
    let (all, notes, _) = found(&board);
    let own = of(&all, "C1", What::Volts);
    assert!((own.is - 16.8).abs() < 0.1, "{own:?}");
    assert!(notes.iter().any(|n| n.starts_with("C1 (22uF 16V) has 16.8 V across it")), "{notes:?}");
}

#[test]
fn a_thin_plug_and_a_small_diode() {
    let board = board(&[
        two("Connector_JST:JST_SH_SM02B", "J1", "12V", "+12V", "GND"),
        two("Diode_SMD:D_SMA", "D1", "SS14", "/IN", "+12V"),
        two("Resistor_THT:R_Axial_Power", "R1", "5", "/IN", "GND"),
    ]);
    let (all, notes, _) = found(&board);
    // 2.3 A through contacts for 1 A and a diode for 1 A.
    let own = of(&all, "J1", What::Contact);
    assert!((2.0..2.5).contains(&own.is) && own.limit == 1.0, "{own:?}");
    assert!(notes.iter().any(|n| n.contains("contact of J1")), "{notes:?}");
    assert!(notes.iter().any(|n| n.starts_with("D1 (SS14) carries 2.")), "{notes:?}");
}

#[test]
fn a_pin_above_the_supply() {
    let board = board(&[
        two("Connector_BarrelJack:BarrelJack", "J1", "5V", "+5V", "GND"),
        part(
            "Package_TO_SOT_SMD:SOT-223-3",
            "U2",
            "AMS1117-3.3",
            &[("1", "GND", "GND", "power_in"), ("2", "+3V3", "VO", "power_out"), ("3", "+5V", "VI", "power_in")],
        ),
        part(
            "RF_Module:ESP32-WROOM-32",
            "U1",
            "ESP32-WROOM-32",
            &[
                ("1", "GND", "GND", "power_in"),
                ("2", "+3V3", "VDD", "power_in"),
                ("3", "/ECHO", "IO2", "bidirectional"),
                ("4", "/KEY", "IO4", "bidirectional"),
            ],
        ),
        two("Resistor_SMD:R_0603_1608Metric", "R1", "10k", "+5V", "/ECHO"),
        two("Resistor_SMD:R_0603_1608Metric", "R2", "10k", "+3V3", "/KEY"),
    ]);
    let (_, notes, _) = found(&board);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].starts_with("Pin 3 of U1 (ESP32-WROOM-32) gets 5 V, and bears about 3.6 V"), "{notes:?}");
}
