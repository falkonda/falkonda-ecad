//! How far voltages can be off, against what one can work out by hand.

mod common;

use common::{board, part, two};
use ecad_bench::{Bench, Settings, Spread, Spreads, Work};
use ecad_board::Board;
use ecad_intent::Intent;
use ecad_roles::Roles;
use ecad_rules::{NoShapes, Rules};

/// What was found, with the names of nets and parts, and the notes.
fn found(board: &Board, most: usize) -> (Vec<(String, Vec<String>, Spread)>, Spreads, Vec<String>) {
    let roles = Roles::of(board);
    let intent = Intent::of(board, &roles, &Rules::load(board, &NoShapes));
    let bench = Bench::new(board, &roles, &intent, &Settings::default());
    let all = bench.spreads(&bench.run(Work::Normal).unwrap(), most).unwrap();
    let name = |p: &(Option<u32>, f64)| p.0.map_or("outside".into(), |p| roles.parts[p as usize].reference.clone());
    let nets = all.nets.iter().map(|s| {
        (board.nets[s.net.0 as usize].clone(), s.by.iter().map(name).collect(), s.clone())
    });
    (nets.collect(), all.clone(), bench.spread_notes(&all).into_iter().map(|n| n.text).collect())
}

fn of<'a>(all: &'a [(String, Vec<String>, Spread)], net: &str) -> &'a Spread {
    &all.iter().find(|s| s.0 == net).unwrap_or_else(|| panic!("no {net} in {all:?}")).2
}

fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() <= by * b.abs(), "{a} instead of {b}");
}

fn resistor(name: &str, value: &str, a: &str, b: &str) -> String {
    two("Resistor_SMD:R_0402_1005Metric", name, value, a, b)
}

fn plug(volts: &str) -> String {
    two("Connector_BarrelJack:BarrelJack", "J1", volts, &format!("+{volts}"), "GND")
}

/// A divider that a chip measures.
fn divider(upper: &str, lower: &str) -> Board {
    board(&[
        plug("12V"),
        resistor("R1", upper, "+12V", "/SENSE"),
        resistor("R2", lower, "/SENSE", "GND"),
        part("Package_SO:SOIC-8", "U1", "XYZ", &[("1", "/SENSE", "IN1", "input"), ("2", "GND", "GND", "power_in")]),
    ])
}

/// Numbers from -1 to 1, all as likely.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

#[test]
fn a_divider_is_off_as_its_formula_says() {
    let (all, spreads, _) = found(&divider("30k 1%", "10k 5%"), 100);
    let sense = of(&all, "/SENSE");
    near(sense.volts, 3.0, 1e-3);
    // The share of the lower one is 1/4, so each changes the voltage by 3/4 of its own tolerance, and what
    // comes in by all of it.
    let (a, b, c) = (3.0 * 0.75 * 0.01, 3.0 * 0.75 * 0.05, 3.0 * 0.05);
    near(sense.worst, a + b + c, 0.05);
    // With so few causes it can as well be the worst.
    near(sense.likely, (3.0 * (a * a + b * b + c * c)).sqrt().min(a + b + c), 0.05);
    assert_eq!(all.iter().find(|s| s.0 == "/SENSE").unwrap().1, ["outside", "R2", "R1"]);
    // Only what comes in isn't told.
    assert_eq!((spreads.guessed, spreads.left_out), (1, 0));
    assert!(!sense.is_supply);
}

#[test]
fn boards_made_by_chance_stay_within_it() {
    let (all, ..) = found(&divider("30k 1%", "10k 5%"), 100);
    let sense = of(&all, "/SENSE");
    let mut dice = Dice(7);
    let mut off: Vec<f64> = (0..200_000)
        .map(|_| {
            let volts = 12.0 * (1.0 + 0.05 * dice.roll());
            let (a, b) = (30e3 * (1.0 + 0.01 * dice.roll()), 10e3 * (1.0 + 0.05 * dice.roll()));
            (volts * b / (a + b) - 3.0).abs()
        })
        .collect();
    off.sort_by(f64::total_cmp);
    let share = |limit: f64| off.partition_point(|v| *v <= limit) as f64 / off.len() as f64;
    assert!(share(sense.likely) > 0.995, "{}", share(sense.likely));
    assert!(share(0.8 * sense.likely) < 0.99, "it tells too much");
    assert!(off[off.len() - 1] < 1.03 * sense.worst);
}

/// A regulator whose resistors set its voltage.
fn regulator(name: &str, upper: &str, lower: &str, more: &[String]) -> Board {
    let chip = part(
        "Package_SO:SOIC-8",
        "U2",
        name,
        &[
            ("2", "+12V", "IN", "power_in"),
            ("3", "Net-(U2-SW)", "SW", "output"),
            ("4", "GND", "GND", "power_in"),
            ("5", "Net-(U2-FB)", "FB", "input"),
        ],
    );
    let mut parts = vec![
        plug("12V"),
        chip,
        two("Inductor_SMD:L_0630", "L1", "10uH", "Net-(U2-SW)", "+3V3"),
        resistor("R2", upper, "+3V3", "Net-(U2-FB)"),
        resistor("R3", lower, "Net-(U2-FB)", "GND"),
        two("Resistor_SMD:R_1206_3216Metric", "R9", "1k", "+3V3", "GND"),
        two("Capacitor_SMD:C_0805_2012Metric", "C1", "22uF", "+3V3", "GND"),
    ];
    parts.extend_from_slice(more);
    board(&parts)
}

#[test]
fn a_regulator_is_off_by_its_reference_and_its_resistors() {
    let (all, _, notes) = found(&regulator("MP2307", "26k1 1%", "10k 1%", &[]), 100);
    let out = of(&all, "+3V3");
    let volts = 0.925 * 3.61;
    near(out.volts, volts, 0.01);
    // Each resistor counts by the share of the upper one.
    let by = volts * 0.01 * 2.61 / 3.61;
    // Nothing here tells how good its reference is: 2 %.
    let own = volts * 0.02;
    near(out.worst, 2.0 * by + own, 0.1);
    near(out.likely, (3.0 * (2.0 * by * by + own * own)).sqrt().min(2.0 * by + own), 0.1);
    assert!(out.is_supply && notes.is_empty(), "{notes:?}");
}

#[test]
fn a_reference_is_as_good_as_its_data_sheet_says() {
    // 0.788 to 0.812 V, with 0.8 V in the middle.
    let (all, spreads, _) = found(&regulator("NCP1597A", "30k 0%", "10k 0%", &[]), 100);
    let out = of(&all, "+3V3");
    near(out.volts, 3.2, 0.01);
    near(out.worst, 3.2 * 0.015, 0.05);
    // What comes in, and the load.
    assert_eq!(spreads.guessed, 2, "{spreads:?}");
}

#[test]
fn coarse_resistors_are_told() {
    let (all, _, notes) = found(&regulator("MP2307", "26k1 10%", "10k 10%", &[]), 100);
    assert!(of(&all, "+3V3").likely > 0.35);
    let note = notes.iter().find(|n| n.starts_with("+3V3 can be anywhere from 2.")).expect("a note");
    assert!(note.contains("R2 (") && note.contains("R3 (") && !note.contains("U2"), "{note}");
}

#[test]
fn less_time_looks_at_fewer_parts() {
    let (all, spreads, _) = found(&divider("30k 1%", "10k 5%"), 1);
    assert_eq!(spreads.left_out, 2);
    // What comes in is looked at first.
    near(of(&all, "/SENSE").worst, 0.15, 0.05);
}

#[test]
fn a_board_with_exact_parts_is_not_off() {
    // A battery isn't off, it gets empty.
    let cell = two("Battery:BatteryHolder_Keystone_1042_1x18650", "BT1", "18650", "+BATT", "GND");
    let (all, ..) = found(&board(&[cell, resistor("R1", "1k 0%", "+BATT", "GND")]), 100);
    assert!(all.is_empty(), "{all:?}");
}
#[test]
fn many_small_causes_hardly_ever_add_up() {
    // Eight resistors one after the other, of which the chip sees half.
    let mut parts = vec![plug("12V")];
    let net = |i: usize| match i {
        0 => "+12V".to_owned(),
        8 => "GND".to_owned(),
        i => format!("/N{i}"),
    };
    parts.extend((0..8).map(|i| resistor(&format!("R{i}"), "10k 5%", &net(i), &net(i + 1))));
    parts.push(part("Package_SO:SOIC-8", "U1", "XYZ", &[("1", "/N4", "IN1", "input"), ("2", "GND", "GND", "power_in")]));
    let (all, ..) = found(&board(&parts), 100);
    let middle = of(&all, "/N4");
    // Each moves the half by an eighth of half its tolerance.
    let (each, outside) = (12.0 / 16.0 * 0.05, 6.0 * 0.05);
    near(middle.worst, 8.0 * each + outside, 0.05);
    near(middle.likely, (3.0 * (8.0 * each * each + outside * outside)).sqrt(), 0.05);
}

#[test]
fn a_knob_makes_up_for_it() {
    let knob = part(
        "Potentiometer_THT:Potentiometer_Bourns_3296W",
        "RV1",
        "2k",
        &[("1", "/A", "1", "passive"), ("2", "Net-(U2-FB)", "2", "passive"), ("3", "/B", "3", "passive")],
    );
    let chip = [("2", "+12V", "IN", "power_in"), ("3", "Net-(U2-SW)", "SW", "output"), ("4", "GND", "GND", "power_in"), ("5", "Net-(U2-FB)", "FB", "input")];
    let board = board(&[
        plug("12V"),
        part("Package_SO:SOIC-8", "U2", "MP2307", &chip),
        two("Inductor_SMD:L_0630", "L1", "10uH", "Net-(U2-SW)", "VOUT"),
        two("Capacitor_SMD:C_0805_2012Metric", "C1", "22uF", "VOUT", "GND"),
        resistor("R2", "22k 10%", "VOUT", "/A"),
        knob,
        resistor("R3", "10k 10%", "/B", "GND"),
    ]);
    let (all, _, notes) = found(&board, 100);
    // RV1 is the sixth part.
    assert_eq!(of(&all, "VOUT").knob, Some(5), "{all:?}");
    assert!(notes.is_empty(), "{notes:?}");
}
