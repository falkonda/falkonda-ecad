//! Chips beside a regulator, as they come from the libraries.

use ecad_geom::pt;
use ecad_helper::feed::{Fed, feed};
use ecad_helper::rail::{Runs, words};
use ecad_helper::{Helper, add};
use ecad_schematic::{Design, Nets, Page, PinKind, Renumber};
use std::path::Path;

fn empty() -> Design {
    let text = r#"(kicad_sch (version 20250114) (generator "ecad") (uuid "10000000-0000-0000-0000-000000000000") (paper "A3") (lib_symbols))"#;
    Design::new(Path::new("t.kicad_sch"), Page::parse(text.to_owned()).unwrap())
}

fn place(d: &mut Design, id: &str, x: f64) {
    let doc = ecad_library::Libraries::for_project(".".as_ref()).symbol(id).unwrap().doc;
    d.edit_all("Add", |all| {
        let node = all.page(0).add_symbol(&doc, id, pt((x * 1.27e6) as i32, 127_000_000), 1)?;
        all.number_symbols(0, &[node], Renumber::New)?;
        ecad_scene::place_fields(all, 0, &[node], false)
    })
    .unwrap();
}

/// Puts a part on the page and draws what it needs, as a beginner does.
fn put(d: &mut Design, id: &str, x: f64) -> Vec<Runs> {
    place(d, id, x);
    let nets = Nets::new(d);
    let part = d.parts.len() - 1;
    let needs = Helper::built_in().missing(d, &nets, Some(&[part]));
    let likely: Vec<_> = needs.into_iter().filter(|a| a.is_likely()).collect();
    add(d, &likely).unwrap().runs
}

/// Connects every supply pin that nothing feeds.
fn connect(d: &mut Design) -> Fed {
    let nets = Nets::new(d);
    let gives = |n: &ecad_schematic::Node| n.kind == PinKind::PowerOut || n.reference.starts_with('J');
    let bare = nets.all.iter().filter(|n| !n.nodes.iter().any(gives));
    let takers = bare.filter_map(|n| n.nodes.iter().find(|n| n.kind == PinKind::PowerIn));
    let at = |n: &ecad_schematic::Node| {
        let part = d.parts.iter().find(|p| p.reference == n.reference)?;
        d.pins(part).find(|p| p.pin.number == n.pin).map(|p| (part.sheet, p.at))
    };
    let pins: Vec<_> = takers.filter_map(at).collect();
    feed(d, &pins).unwrap()
}

/// Whether two pins, by the name of the pin, are on one net.
fn joined(d: &Design, a: (&str, &str), b: (&str, &str)) -> bool {
    let has = |n: &ecad_schematic::Net, p: (&str, &str)| n.nodes.iter().any(|n| (&*n.reference, &*n.name) == p);
    Nets::new(d).all.iter().any(|n| has(n, a) && has(n, b))
}

const FIT: [(&str, &str, &str, &str); 14] = [
    ("Regulator_Linear:AMS1117-3.3", "VO", "MCU_Microchip_ATtiny:ATtiny85-20S", "VCC"),
    ("Regulator_Linear:AMS1117-3.3", "VO", "MCU_ST_STM32F1:STM32F103C8Tx", "VDD"),
    ("Regulator_Linear:AMS1117-3.3", "VO", "MCU_RaspberryPi:RP2040", "IOVDD"),
    ("Regulator_Linear:AMS1117-3.3", "VO", "RF_Module:ESP32-WROOM-32E", "VDD"),
    ("Regulator_Linear:AMS1117-3.3", "VO", "RF_Module:ESP32-C3-WROOM-02", "3V3"),
    ("Regulator_Linear:AMS1117-3.3", "VO", "Sensor:BME280", "VDD"),
    ("Regulator_Linear:AMS1117-3.3", "VO", "Memory_Flash:W25Q32JVSS", "VCC"),
    ("Regulator_Linear:AP2112K-3.3", "VOUT", "Memory_EEPROM:24LC256", "VCC"),
    ("Regulator_Linear:L7805", "OUT", "MCU_Microchip_ATmega:ATmega328P-A", "VCC"),
    ("Regulator_Linear:L7805", "OUT", "74xx:74HC595", "VCC"),
    ("Regulator_Linear:L7805", "OUT", "Timer:NE555D", "VCC"),
    ("Regulator_Linear:L7805", "OUT", "Interface_UART:MAX485E", "VCC"),
    ("Regulator_Linear:L7812", "OUT", "Timer:NE555D", "VCC"),
    ("Regulator_Linear:MCP1700x-330xxTT", "VO", "Interface_Expansion:MCP23017x-x-SO", "V_{DD}"),
];

#[test]
fn a_chip_runs_from_the_regulator_beside_it() {
    let mut bad = Vec::new();
    for (regulator, out, chip, supply) in FIT {
        for is_first in [true, false] {
            let mut d = empty();
            let (from, to) = if is_first { ("U1", "U2") } else { ("U2", "U1") };
            let mut runs = put(&mut d, if is_first { regulator } else { chip }, 80.0);
            runs.extend(put(&mut d, if is_first { chip } else { regulator }, 170.0));
            let fed = connect(&mut d);
            runs.extend(fed.runs.clone());
            let ok = joined(&d, (from, out), (to, supply));
            let connector = Nets::new(&d).all.iter().any(|n| {
                n.nodes.iter().any(|p| p.reference == "J1") && n.nodes.iter().any(|p| p.reference == to && p.name == supply)
            });
            let said = runs.iter().any(|r| (&*r.chip, &*r.from) == (to, from));
            if !ok || connector || !said || fed.part.is_none() {
                bad.push(format!("{regulator} {chip} first={is_first} joined={ok} connector={connector} said={said} {fed:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn parts_close_together_are_joined_or_it_is_told() {
    let mut bad = Vec::new();
    for (chip, supply) in [("Sensor:BME280", "VDD"), ("MCU_Microchip_ATtiny:ATtiny85-20S", "VCC"), ("74xx:74HC595", "VCC")] {
        for apart in [18, 20, 22, 24, 28, 32, 40] {
            for is_first in [true, false] {
                let regulator = "Regulator_Linear:AMS1117-3.3";
                let (one, two) = if is_first { (regulator, chip) } else { (chip, regulator) };
                let (from, to) = if is_first { ("U1", "U2") } else { ("U2", "U1") };
                // The regulator is at the left, as in most drawings.
                let (left, right) = (100.0, 100.0 + f64::from(apart));
                let mut d = empty();
                put(&mut d, one, if is_first { left } else { right });
                put(&mut d, two, if is_first { right } else { left });
                let fed = connect(&mut d);
                // Where the names of one lie on the wires of the other there is no room, and that is said.
                let is_told = apart <= 22 && fed.notes.iter().any(|n| n.contains("Move them apart"));
                if !joined(&d, (from, "VO"), (to, supply)) && !is_told {
                    bad.push(format!("{chip} {apart} first={is_first}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_voltage_that_does_not_fit_is_never_joined() {
    let all = [
        ("Regulator_Linear:L7805", "OUT", "RF_Module:ESP32-WROOM-32E", "VDD", "needs 3 to 3.6 V, but U1 makes 5 V"),
        ("Regulator_Linear:L7805", "OUT", "MCU_ST_STM32F1:STM32F103C8Tx", "VDD", "needs 2 to 3.6 V"),
        ("Regulator_Linear:L7812", "OUT", "MCU_Microchip_ATtiny:ATtiny85-20S", "VCC", "but U1 makes 12 V"),
        ("Regulator_Linear:AMS1117-3.3", "VO", "Interface_UART:MAX485E", "VCC", "needs 4.75 to 5.25 V"),
        ("Regulator_Linear:AMS1117-3.3", "VO", "Amplifier_Audio:LM386", "VDD", "The datasheet of U2 says"),
    ];
    for (regulator, out, chip, supply, why) in all {
        let mut d = empty();
        assert_eq!(put(&mut d, regulator, 80.0), []);
        assert_eq!(put(&mut d, chip, 170.0), [], "{chip}");
        let fed = connect(&mut d);
        assert!(!joined(&d, ("U1", out), ("U2", supply)), "{chip}");
        assert!(fed.part.is_some() && fed.runs.is_empty(), "{chip}: {fed:?}");
        assert!(fed.notes.iter().any(|n| n.contains(why)), "{chip}: {:?}", fed.notes);
    }
}

#[test]
fn several_chips_share_a_regulator() {
    let mut d = empty();
    put(&mut d, "Regulator_Linear:AMS1117-3.3", 60.0);
    put(&mut d, "MCU_ST_STM32F1:STM32F103C8Tx", 120.0);
    put(&mut d, "Sensor:BME280", 190.0);
    connect(&mut d);
    assert!(joined(&d, ("U1", "VO"), ("U2", "VDD")) && joined(&d, ("U1", "VO"), ("U3", "VDD")));
    let net = Nets::new(&d).all.iter().find(|n| n.nodes.iter().any(|n| n.name == "VO")).unwrap().name.clone();
    assert_eq!(net, "+3V3");
}

#[test]
fn the_words_name_every_chip_once() {
    let runs = |chip: &str| Runs { chip: chip.to_owned(), from: "U1".to_owned(), volts: 3.3, or: Vec::new() };
    assert_eq!(words(&[]), "");
    assert_eq!(words(&[runs("U2"), runs("U2")]), "U2 runs from U1 (3.3 V)");
    assert_eq!(words(&[runs("U2"), runs("U3")]), "U2 and U3 run from U1 (3.3 V)");
}

#[test]
fn of_two_regulators_the_right_one_is_taken() {
    let (five, three) = ("Regulator_Linear:L7805", "Regulator_Linear:AMS1117-3.3");
    // In any order: the 3.3 V one runs from the 5 V one, and each chip from what it takes.
    for order in [[five, three], [three, five]] {
        let mut d = empty();
        put(&mut d, order[0], 50.0);
        put(&mut d, order[1], 85.0);
        let (u5, u3) = if order[0] == five { ("U1", "U2") } else { ("U2", "U1") };
        put(&mut d, "Interface_UART:MAX485E", 130.0);
        put(&mut d, "RF_Module:ESP32-C3-WROOM-02", 180.0);
        let runs = put(&mut d, "MCU_Microchip_ATtiny:ATtiny85-20S", 240.0);
        let fed = connect(&mut d);
        assert!(joined(&d, (u5, "OUT"), ("U3", "VCC")), "{order:?}");
        assert!(joined(&d, (u3, "VO"), ("U4", "3V3")), "{order:?}");
        assert!(joined(&d, (u5, "OUT"), (u3, "VI")), "{order:?} {fed:?}");
        // Both fit and both feed one chip, so the lower one.
        assert!(joined(&d, (u3, "VO"), ("U5", "VCC")), "{order:?}");
        assert_eq!(words(&runs), format!("U5 runs from {u3} (3.3 V), though {u5} (5 V) fits too"));
        // Only what the first one takes comes in at the connector.
        assert!(joined(&d, (u5, "IN"), ("J1", "Pin_1")) && joined(&d, ("U3", "GND"), ("J1", "Pin_2")), "{order:?}");
    }
}

#[test]
fn a_chip_runs_from_what_most_others_run_from() {
    let mut d = empty();
    put(&mut d, "Regulator_Linear:L7805", 50.0);
    put(&mut d, "Regulator_Linear:AMS1117-3.3", 85.0);
    put(&mut d, "Interface_UART:MAX485E", 130.0);
    put(&mut d, "74xx:74HC595", 180.0);
    put(&mut d, "MCU_Microchip_ATmega:ATmega328P-A", 240.0);
    assert!(joined(&d, ("U1", "OUT"), ("U4", "VCC")) && joined(&d, ("U1", "OUT"), ("U5", "VCC")));
}

#[test]
fn a_processor_gets_the_memory_for_its_program() {
    for before in [&[][..], &["Regulator_Linear:AMS1117-3.3"][..]] {
        for has_parts in [true, false] {
            let mut d = empty();
            for id in before {
                put(&mut d, id, 50.0);
            }
            if has_parts {
                put(&mut d, "MCU_RaspberryPi:RP2040", 150.0);
            } else {
                place(&mut d, "MCU_RaspberryPi:RP2040", 150.0);
            }
            let old = d.pages[0].1.doc.write(Default::default()).to_string();
            let part = d.parts.iter().position(|p| p.value.starts_with("RP2040")).unwrap();
            let chip = d.parts[part].reference.clone();
            let memory = ecad_helper::memory::add_memory(&mut d, part).unwrap();
            for (a, b) in [
                ("QSPI_SCLK", "CLK"),
                ("QSPI_SD0", "DI/IO_{0}"),
                ("QSPI_SD1", "DO/IO_{1}"),
                ("QSPI_SD2", "~{WP}/IO_{2}"),
                ("QSPI_SD3", "~{HOLD}/~{RESET}/IO_{3}"),
                ("~{QSPI_SS}", "~{CS}"),
                ("IOVDD", "VCC"),
            ] {
                let names: Vec<String> = Nets::new(&d).all.iter().flat_map(|n| &n.nodes).filter(|n| n.reference == memory).map(|n| n.name.clone()).collect();
                assert!(joined(&d, (&chip, a), (&memory, b)), "{before:?} {has_parts} {a} {b} {names:?}");
            }
            assert_eq!(joined(&d, ("U1", "VO"), (&memory, "VCC")), !before.is_empty());
            // One step to undo.
            d.undo().unwrap();
            assert_eq!(d.pages[0].1.doc.write(Default::default()), old);
        }
    }
}
