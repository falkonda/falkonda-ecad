//! Asks for what is missing around chips on a page made here, and draws it.

use ecad_helper::view::{Kind, View};
use ecad_helper::{Advice, End, Helper, add, text};
use ecad_schematic::{Design, Nets, Page};
use std::collections::BTreeSet;
use std::path::Path;

const F: &str = "(effects (font (size 1.27 1.27)))";

/// Pins on the left side, 2.54 mm apart.
fn symbol(name: &str, pins: &[(&str, &str)]) -> String {
    let mut out = format!(
        "(symbol \"T:{name}\" (symbol \"{name}_0_1\" (rectangle (start -10.16 2.54) (end 10.16 -30.48) (stroke (width 0.254) (type default)) (fill (type background)))) (symbol \"{name}_1_1\" "
    );
    for (i, (kind, pin)) in pins.iter().enumerate() {
        let y = -2.54 * i as f64;
        out += &format!(
            "(pin {kind} line (at -12.7 {y} 0) (length 2.54) (name \"{pin}\" {F}) (number \"{}\" {F}))",
            i + 1
        );
    }
    out + "))"
}

fn design(extra: &str) -> Design {
    with_chip("CHIP9000", extra, &[
            ("power_in", "VDD"),
            ("input", "~{RESET}"),
            ("bidirectional", "SDA"),
            ("bidirectional", "SCL"),
            ("input", "XIN"),
            ("output", "XOUT"),
            ("input", "GPIO7"),
            ("power_in", "GND"),
    ])
}

fn with_chip(name: &str, extra: &str, pins: &[(&str, &str)]) -> Design {
    let chip = symbol(name, pins);
    let text = format!(
        r#"(kicad_sch (version 20250114) (generator "eeschema") (uuid "10000000-0000-0000-0000-000000000000") (paper "A4")
 (lib_symbols {chip})
 (symbol (lib_id "T:{name}") (at 127 88.9 0) (unit 1) (in_bom yes) (on_board yes) (dnp no) (uuid "30000000-0000-0000-0000-000000000001")
  (property "Reference" "U1" (at 127 83.82 0) {F}) (property "Value" "{name}" (at 127 121.92 0) {F})
  (instances (project "" (path "/10000000-0000-0000-0000-000000000000" (reference "U1") (unit 1)))))
 {extra})"#
    );
    Design::new(Path::new("t.kicad_sch"), Page::parse(text).unwrap())
}

fn missing(d: &Design) -> Vec<Advice> {
    Helper::built_in().missing(d, &Nets::new(d), None)
}

fn has(all: &[Advice], kind: Kind, pin: &str, end: &End) -> bool {
    all.iter().any(|a| a.kind == kind && a.name == pin && a.end == *end)
}

/// What is on each net, by reference and pin.
fn nets(d: &Design) -> Vec<BTreeSet<String>> {
    Nets::new(d)
        .all
        .iter()
        .map(|n| n.nodes.iter().map(|n| format!("{}.{}", n.reference, n.pin)).collect())
        .collect()
}

#[test]
fn a_chip_that_was_just_placed_gets_what_it_needs() {
    let mut d = design("");
    let all = missing(&d);
    assert!(has(&all, Kind::Capacitor, "VDD", &End::Ground), "{all:?}");
    assert!(has(&all, Kind::Resistor, "~{RESET}", &End::Supply(Some("1".to_owned()))), "{all:?}");
    assert!(has(&all, Kind::Resistor, "SDA", &End::Supply(Some("1".to_owned()))), "{all:?}");
    assert!(has(&all, Kind::Crystal, "XIN", &End::Pin("6".to_owned())), "{all:?}");
    // A crystal comes with both of its capacitors.
    assert!(has(&all, Kind::Capacitor, "XIN", &End::Ground), "{all:?}");
    assert!(has(&all, Kind::Capacitor, "XOUT", &End::Ground), "{all:?}");
    let loads = all.iter().filter(|a| a.kind == Kind::Capacitor && a.name.starts_with('X'));
    assert_eq!(loads.map(|a| a.value_text()).collect::<BTreeSet<_>>().len(), 1);
    assert!(!all.iter().any(|a| a.name == "GPIO7"), "{all:?}");
    // Nobody knows this chip, so nobody knows its crystal.
    let crystal = all.iter().find(|a| a.kind == Kind::Crystal).unwrap();
    assert!(crystal.value.is_none() && crystal.ask);
    for a in &all {
        assert!(!a.why.is_empty() && !a.source().is_empty());
    }

    let before = d.pages[0].1.doc.write(Default::default()).to_string();
    let added = add(&mut d, &all).unwrap();
    // Only the engineer knows where a signal goes on.
    let by_hand: Vec<usize> = (0..all.len()).filter(|i| all[*i].end == End::Signal).collect();
    assert_eq!(added.left.iter().map(|l| l.0).collect::<Vec<_>>(), by_hand);
    assert_eq!(
        added.parts.len(),
        all.iter().filter(|a| a.end != End::Signal).map(|a| a.count).sum::<usize>()
    );
    let now = nets(&d);
    // Every new part is connected at both ends.
    for part in &added.parts {
        for pin in ["1", "2"] {
            let net = now.iter().find(|n| n.contains(&format!("{part}.{pin}"))).unwrap();
            assert!(net.len() > 1 || net.is_empty(), "{part}.{pin} is alone");
        }
    }
    let supply = now.iter().find(|n| n.contains("U1.1")).unwrap();
    let data = now.iter().find(|n| n.contains("U1.3")).unwrap();
    assert!(
        supply.iter().chain(data).filter(|p| p.starts_with('R')).count() >= 2,
        "{supply:?} {data:?}"
    );
    // Asked again, there is nothing left, and it is one step to undo.
    assert!(missing(&d).iter().all(|a| a.end == End::Signal), "{:?}", missing(&d));
    d.undo().unwrap();
    assert_eq!(d.pages[0].1.doc.write(Default::default()), before);
}

#[test]
fn what_is_crossed_out_stays_alone() {
    // SDA and SCL are at 93.98 and 96.52.
    let crosses = "(no_connect (at 114.3 93.98) (uuid \"40000000-0000-0000-0000-000000000001\"))
        (no_connect (at 114.3 96.52) (uuid \"40000000-0000-0000-0000-000000000002\"))";
    let all = missing(&design(crosses));
    assert!(!all.is_empty());
    assert!(!all.iter().any(|a| a.name == "SDA" || a.name == "SCL"), "{all:?}");
}

#[test]
fn the_table_reads_as_it_was_written() {
    let helper = Helper::built_in();
    let written = text::write(&helper.table, &helper.weights);
    assert_eq!(written, include_str!("../data/around.txt"));
    let (table, weights) = text::read(&written).unwrap();
    assert!(table == helper.table && weights == helper.weights);
}

#[test]
fn a_bare_chip_is_seen_as_one() {
    let d = design("");
    let view = View::of(&d, &Nets::new(&d));
    assert_eq!(view.chips.len(), 1);
    assert_eq!(view.supplies()[0].len(), 1);
}

#[test]
fn some_parts_never_belong_on_a_pin() {
    let on = |d: &Design, kind: Kind, pin: &str| missing(d).iter().any(|a| a.kind == kind && a.name == pin);
    let pins = |mate| [("output", "OUT0"), ("output", mate), ("power_in", "VDD"), ("power_in", "GND")];
    let clock = with_chip("CLOCK9000", "", &pins("\x7e{OUT0}"));
    assert!(!on(&clock, Kind::Resistor, "OUT0"), "half of a pair needs no resistor of its own");

    let pins = [("power_in", "VIN"), ("power_out", "VOUT"), ("input", "FB"), ("power_in", "GND"), ("passive", "MGTRREF")];
    let far = |name: &str| -> Vec<End> {
        let design = with_chip(name, "", &pins);
        missing(&design).into_iter().filter(|a| a.name == "FB" && a.kind == Kind::Resistor).map(|a| a.end).collect()
    };
    assert_eq!(far("LTM4699"), [End::Ground], "the upper half is inside");
    assert!(far("REG9000").len() > 1);
    assert!(!on(&with_chip("REG9000", "", &pins), Kind::Capacitor, "MGTRREF"));
}

/// Where a pin of the first part ends.
fn end_of(d: &Design, number: &str) -> (usize, ecad_geom::Pt) {
    (0, d.pins(&d.parts[0]).find(|p| p.pin.number == number).unwrap().at)
}

#[test]
fn a_connector_brings_the_power_in() {
    let mut d = design("");
    // First what belongs around the chip, so that the supply has a name.
    let all = missing(&d);
    add(&mut d, &all).unwrap();
    let before = d.pages[0].1.doc.write(Default::default()).to_string();
    let pins = [end_of(&d, "1"), end_of(&d, "8")];
    let added = ecad_helper::feed::feed(&mut d, &pins).unwrap();
    assert_eq!(added.part.as_deref(), Some("J1"));
    let now = nets(&d);
    let has = |a: &str, b: &str| now.iter().any(|n| n.contains(a) && n.contains(b));
    assert!(has("J1.1", "U1.1") && has("J1.2", "U1.8") && !has("J1.1", "J1.2"), "{now:?}");
    d.undo().unwrap();
    assert_eq!(d.pages[0].1.doc.write(Default::default()), before);
    // Without a pin there is nothing to do.
    assert_eq!(ecad_helper::feed::feed(&mut d, &[]).unwrap(), Default::default());
}

#[test]
fn pins_that_are_still_open_get_power_too() {
    let mut d = design("");
    let pins = [end_of(&d, "1"), end_of(&d, "8")];
    let ground = ecad_helper::feed::feed(&mut d, &pins[1..]).unwrap();
    // Ground alone needs no connector.
    assert_eq!((ground.part, ground.is_grounded), (None, true));
    d.undo().unwrap();
    let added = ecad_helper::feed::feed(&mut d, &pins).unwrap();
    assert_eq!((added.part.as_deref(), added.is_grounded), (Some("J1"), true));
    let now = nets(&d);
    let has = |a: &str, b: &str| now.iter().any(|n| n.contains(a) && n.contains(b));
    assert!(has("J1.1", "U1.1") && has("J1.2", "U1.8") && !has("J1.1", "J1.2"), "{now:?}");
}

#[test]
fn a_processor_has_one_supply_with_a_capacitor_at_each_pin() {
    let pins = [("power_in", "VCC"), ("power_in", "AVCC"), ("input", "XTAL1"), ("output", "XTAL2"), ("power_in", "GND")];
    let plain = with_chip("ATMEGA9000", "", &pins);
    let text = plain.pages[0].1.doc.write(Default::default()).replace("\"T:", "\"MCU_T:");
    let mut d = Design::new(Path::new("t.kicad_sch"), Page::parse(text).unwrap());
    let all = missing(&d);
    let small = all.iter().filter(|a| a.kind == Kind::Capacitor && a.name.ends_with("VCC") && a.value < Some(1e-6));
    assert_eq!(small.map(|a| a.count).sum::<usize>(), 2, "{all:?}");
    let crystal = all.iter().find(|a| a.kind == Kind::Crystal);
    assert!(crystal.is_none_or(|a| a.value == Some(16e6)), "{all:?}");
    add(&mut d, &all).unwrap();
    let now = nets(&d);
    let has = |a: &str, b: &str| now.iter().any(|n| n.contains(a) && n.contains(b));
    assert!(has("U1.1", "U1.2") && !has("U1.1", "U1.5"), "{now:?}");
    assert!(!missing(&d).iter().any(|a| a.kind == Kind::Capacitor && a.name.ends_with("VCC")), "asked once");
}

#[test]
fn vss_beside_gnd_is_the_supply_for_the_logic() {
    let pins = [("power_in", "Vs"), ("power_in", "Vss"), ("input", "IN1"), ("output", "OUT1"), ("power_in", "GND")];
    let mut d = with_chip("L298N", "", &pins);
    let all = missing(&d);
    assert!(!all.iter().any(|a| a.kind == Kind::Resistor && (a.name == "IN1" || a.name == "OUT1")), "{all:?}");
    add(&mut d, &all).unwrap();
    let pins = [end_of(&d, "1"), end_of(&d, "2"), end_of(&d, "5")];
    ecad_helper::feed::feed(&mut d, &pins).unwrap();
    let now = nets(&d);
    let has = |a: &str, b: &str| now.iter().any(|n| n.contains(a) && n.contains(b));
    assert!(!has("U1.2", "U1.5") && !has("U1.1", "U1.2"), "{now:?}");
    assert!((1..=3).all(|p| now.iter().any(|n| n.contains(format!("J1.{p}").as_str()) && n.len() > 1)), "{now:?}");
    // Where there is a VDD, it is the ground that it always was.
    let d = with_chip("CHIP9000", "", &[("power_in", "VDD"), ("power_in", "VSS"), ("power_in", "GND")]);
    assert!(View::of(&d, &Nets::new(&d)).chips[0].pins[1].is_ground());
}
