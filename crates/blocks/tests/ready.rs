use ecad_blocks::ready::{Ready, Supply, UsbC, Way, add, supply, usb_c};
use ecad_geom::pt;
use ecad_schematic::{Design, Item, Nets, Page, PinKind};
use std::collections::BTreeSet;
use std::path::Path;

fn empty() -> Design {
    let page = Page::parse(include_str!("empty.kicad_sch")).unwrap();
    Design::new(Path::new("/nowhere/top.kicad_sch"), page)
}

fn ask(low: f64, high: f64, output: f64, current: f64) -> Supply {
    Supply { input: (low, high), output, current, ambient: 40.0, way: Way::Any }
}

fn wish(way: Way, low: f64, high: f64, output: f64, current: f64) -> Supply {
    Supply { way, ..ask(low, high, output, current) }
}

/// The pins that are connected, each as `U1.3`.
fn nets(design: &Design) -> BTreeSet<Vec<String>> {
    let nets = Nets::new(design).all.into_iter().map(|n| {
        let mut pins: Vec<String> =
            n.nodes.iter().map(|n| format!("{}.{}", n.reference, n.pin)).collect();
        pins.sort();
        pins
    });
    nets.filter(|n| n.len() > 1).collect()
}

fn drawn(ready: &Ready) -> (Design, BTreeSet<Vec<String>>) {
    let mut design = empty();
    let (put, notes) = add(&mut design, 0, ready, None).unwrap();
    assert_eq!(put.parts.len(), notes.len());
    for n in &notes {
        let part = design.parts.iter().find(|p| p.reference == n.reference).unwrap();
        assert_eq!(part.value, n.value);
    }
    let nets = nets(&design);
    (design, nets)
}

fn expect(nets: &[&str]) -> BTreeSet<Vec<String>> {
    let sorted = |n: &&str| {
        let mut pins: Vec<String> = n.split(' ').map(str::to_owned).collect();
        pins.sort();
        pins
    };
    nets.iter().map(sorted).collect()
}

fn value<'a>(ready: &'a Ready, role: &str) -> &'a str {
    &ready.notes.iter().find(|n| n.role == role).unwrap().value
}

#[test]
fn usb_is_connected_right() {
    let (_, nets) = drawn(&usb_c(UsbC { data: true }));
    // The lines go on inside the protection, from 1 to 6 and from 3 to 4.
    let right = expect(&[
        "J1.A4 J1.A9 J1.B4 J1.B9 R1.1",
        "R1.2 C1.1 U1.5",
        "J1.A1 J1.A12 J1.B1 J1.B12 J1.SH C1.2 R2.2 R3.2 U1.2",
        "J1.B5 R2.1",
        "J1.A5 R3.1",
        "J1.A7 J1.B7 U1.1",
        "J1.A6 J1.B6 U1.3",
    ]);
    assert_eq!(nets, right);
    let (_, nets) = drawn(&usb_c(UsbC { data: false }));
    let right = expect(&[
        "J1.A9 J1.B9 R1.1",
        "R1.2 C1.1",
        "J1.A12 J1.B12 J1.SH C1.2 R2.2 R3.2",
        "J1.B5 R2.1",
        "J1.A5 R3.1",
    ]);
    assert_eq!(nets, right);
}

#[test]
fn a_cool_supply_is_linear() {
    let ready = supply(ask(5.0, 5.0, 3.3, 0.2)).unwrap();
    assert_eq!(value(&ready, "Regulator"), "AP2112K-3.3");
    let (_, nets) = drawn(&ready);
    assert_eq!(nets, expect(&["C1.1 U1.1 U1.3", "C2.1 U1.5", "C1.2 C2.2 U1.2"]));
}

#[test]
fn a_hot_one_switches() {
    // 1.75 V times 0.5 A would be 0.87 W, and 201 °C.
    let ready = supply(ask(5.0, 5.0, 3.3, 0.5)).unwrap();
    assert_eq!((value(&ready, "Regulator"), value(&ready, "Inductor")), ("AP63203WU", "3.9uH"));
    let (_, nets) = drawn(&ready);
    let right = expect(&[
        "C1.1 U1.2 U1.3",
        "C2.1 U1.6",
        "C2.2 L1.1 U1.5",
        "C3.1 C4.1 L1.2 U1.1",
        "C1.2 C3.2 C4.2 U1.4",
    ]);
    assert_eq!(nets, right);
}

#[test]
fn other_voltages_get_a_divider() {
    let ready = supply(ask(9.0, 15.0, 1.8, 1.5)).unwrap();
    assert_eq!((value(&ready, "Regulator"), value(&ready, "Inductor")), ("AP63200WU", "3.3uH"));
    let (_, nets) = drawn(&ready);
    let right = expect(&[
        "C1.1 U1.2 U1.3",
        "C2.1 U1.6",
        "C2.2 L1.1 U1.5",
        "C3.1 C4.1 C5.1 L1.2 R1.1",
        "C3.2 R1.2 R2.1 U1.1",
        "C1.2 C4.2 C5.2 R2.2 U1.4",
    ]);
    assert_eq!(nets, right);
}

#[test]
fn what_does_not_fit_is_refused_with_a_reason() {
    let why = |a| supply(a).unwrap_err();
    assert!(why(ask(3.0, 4.2, 3.3, 0.1)).contains("steps up"));
    assert!(why(ask(12.0, 50.0, 3.3, 1.0)).contains("its input must be 42 V or less"));
    assert!(why(ask(12.0, 12.0, 3.3, 6.5)).contains("5A at most"));
    assert!(why(ask(30.0, 32.0, 1.2, 1.0)).contains("ns"));
    assert!(why(ask(12.0, 12.0, 0.7, 1.0)).contains("known here for 0.8 to"));
    assert!(why(ask(28.0, 32.0, 25.0, 3.0)).contains("known here for 0.8 to 24 V"));
    assert!(why(ask(f64::NAN, 5.0, 3.3, 1.0)).contains("more than zero"));
    assert!(why(ask(12.0, 5.0, 3.3, 1.0)).contains("above"));
}

/// Two signs that ground has a source would be an error in the electrical check.
#[test]
fn ground_gets_one_source_and_all_is_one_step() {
    let mut design = empty();
    let ready = supply(ask(5.0, 5.0, 3.3, 0.2)).unwrap();
    let flags = |d: &Design| d.parts.iter().filter(|p| p.value == "PWR_FLAG").count();
    add(&mut design, 0, &ready, Some(pt(100_000_000, 100_000_000))).unwrap();
    assert_eq!(flags(&design), 1);
    let before = design.pages[0].1.doc.write(Default::default()).to_string();
    let (put, _) = add(&mut design, 0, &ready, None).unwrap();
    assert_eq!((flags(&design), design.sheets.len()), (1, 3));
    assert_eq!(put.parts, ["C3", "C4", "U2"]);
    design.undo().unwrap();
    assert_eq!(design.sheets.len(), 2);
    assert_eq!(design.pages[0].1.doc.write(Default::default()).to_string(), before);
}

fn chips(ready: &Ready) -> Vec<&str> {
    let all = ready.notes.iter().filter(|n| ["Regulator", "Inverter", "Converter"].contains(&n.role));
    all.map(|n| n.value.as_str()).collect()
}

#[test]
fn more_current_takes_a_stronger_one() {
    // Up to 6 A out of 5 V.
    let ready = supply(ask(4.5, 5.5, 1.2, 5.0)).unwrap();
    assert_eq!(chips(&ready), ["ISL8026"]);
    let right = expect(&[
        "C1.1 C2.1 U1.1 U1.2 U1.16 U1.4 U1.5 U1.6 U1.7 U1.8",
        "L1.1 U1.13 U1.14 U1.15",
        "C3.1 C4.1 C5.1 L1.2 R1.1",
        "C3.2 R1.2 R2.1 U1.9",
        "C1.2 C2.2 C4.2 C5.2 R2.2 U1.10 U1.11 U1.12 U1.17",
    ]);
    assert_eq!(drawn(&ready).1, right);

    let ready = supply(ask(9.0, 15.0, 5.0, 3.0)).unwrap();
    assert_eq!(chips(&ready), ["ISL85003"]);
    let right = expect(&[
        "C1.1 C2.1 U1.3 U1.9 U1.10",
        "C4.1 U1.1 U1.11",
        "C3.1 U1.12",
        "C3.2 L1.1 U1.7 U1.8",
        "C5.1 C6.1 C7.1 L1.2 R1.1",
        "C5.2 R1.2 R2.1 U1.4",
        "C1.2 C2.2 C4.2 C6.2 C7.2 R2.2 U1.5 U1.6 U1.13",
    ]);
    assert_eq!(drawn(&ready).1, right);

    // Up to 42 V, with a diode whose cathode is at the switch.
    let ready = supply(ask(12.0, 36.0, 5.0, 4.0)).unwrap();
    assert_eq!((chips(&ready), value(&ready, "Diode")), (vec!["SGM61450"], "60V 5A Schottky"));
    let right = expect(&[
        "C1.1 C2.1 C3.1 U1.2",
        "R1.1 U1.4",
        "C4.1 U1.1",
        "C4.2 D1.1 L1.1 U1.8",
        "C6.1 R2.1 U1.6",
        "C5.1 R2.2",
        "C7.1 C8.1 L1.2 R3.1",
        "R3.2 R4.1 U1.5",
        "C1.2 C2.2 C3.2 C5.2 C6.2 C7.2 C8.2 D1.2 R1.2 R4.2 U1.7 U1.9",
    ]);
    assert_eq!(drawn(&ready).1, right);
}

#[test]
fn quiet_ones_are_linear() {
    let ready = supply(wish(Way::Quiet, 5.0, 5.0, 3.3, 0.2)).unwrap();
    assert_eq!(chips(&ready), ["SGM2211-ADJ"]);
    let right = expect(&[
        "C1.1 U1.1 U1.3",
        "C2.1 R1.1 U1.5",
        "R1.2 R2.1 U1.4",
        "C1.2 C2.2 R2.2 U1.2",
    ]);
    assert_eq!(drawn(&ready).1, right);
    // At its own voltage a wire is enough.
    let ready = supply(wish(Way::Quiet, 3.0, 3.3, 1.2, 0.1)).unwrap();
    let right = expect(&["C1.1 U1.1 U1.3", "C2.1 U1.4 U1.5", "C1.2 C2.2 U1.2"]);
    assert_eq!(drawn(&ready).1, right);
    // Too hot: the way out is said too.
    let why = supply(wish(Way::Quiet, 12.0, 12.0, 3.3, 0.3)).unwrap_err();
    assert!(why.contains("°C: first make about 4.3 V with a switching supply"), "{why}");
    supply(wish(Way::Quiet, 4.3, 4.4, 3.3, 0.3)).unwrap();
}

#[test]
fn below_ground() {
    // Out of a negative voltage.
    let ready = supply(ask(-12.0, -12.0, -5.0, 0.05)).unwrap();
    assert_eq!((chips(&ready), &*ready.title), (vec!["SGM2209-ADJ"], "-5 V quiet supply"));
    let right = expect(&[
        "C1.1 U1.2 U1.3",
        "C2.1 R1.1 U1.5",
        "R1.2 R2.1 U1.4",
        "C1.2 C2.2 R2.2 U1.1",
    ]);
    assert_eq!(drawn(&ready).1, right);
    // A little current out of a positive one, turned over and made quiet.
    let ready = supply(ask(12.0, 12.0, -5.0, 0.03)).unwrap();
    assert_eq!(chips(&ready), ["SGM3209", "SGM2209-ADJ"]);
    let right = expect(&[
        "C1.1 C2.1 R1.1 U1.8",
        "R1.2 R2.1 U1.6",
        "C3.1 U1.2",
        "C3.2 U1.4",
        "C4.1 C5.1 U1.5 U2.2 U2.3",
        "C6.1 R3.1 U2.5",
        "R3.2 R4.1 U2.4",
        "C1.2 C2.2 C4.2 C5.2 C6.2 R2.2 R4.2 U1.3 U2.1",
    ]);
    assert_eq!(drawn(&ready).1, right);
    // More of it needs a module, whose output is tied to ground.
    let ready = supply(ask(12.0, 12.0, -5.0, 0.8)).unwrap();
    assert_eq!(chips(&ready), ["R-78B5.0-2.0"]);
    let right = expect(&["C1.1 U1.1", "C2.1 U1.2", "C1.2 C2.2 U1.3"]);
    let (mut design, nets) = drawn(&ready);
    assert_eq!(nets, right);
    // Ground has one source, also when something else was one before.
    let sources = |d: &Design| {
        let ground = Nets::new(d).all.into_iter().find(|n| n.name == "GND").unwrap();
        ground.items.iter().filter(|(_, i)| is_source(d, i)).count()
    };
    assert_eq!(sources(&design), 1);
    add(&mut design, 0, &supply(ask(12.0, 12.0, -3.3, 0.8)).unwrap(), None).unwrap();
    assert_eq!(sources(&design), 1);

    let why = supply(ask(5.0, 5.0, -5.0, 0.05)).unwrap_err();
    assert!(why.contains("a small one:") && why.contains("a module:"), "{why}");
    assert!(supply(ask(-12.0, -12.0, 5.0, 0.1)).unwrap_err().contains("positive"));
    assert!(supply(ask(-4.0, -4.0, -5.0, 0.1)).unwrap_err().contains("further below"));
}

fn is_source(design: &Design, item: &Item) -> bool {
    let Item::Pin { part, pin } = *item else { return false };
    let pin = design.pin(&design.parts[part as usize], pin as usize);
    pin.is_some_and(|p| p.kind == PinKind::PowerOut)
}

#[test]
fn modules_have_three_pins() {
    let ready = supply(wish(Way::Module, 9.0, 24.0, 5.0, 0.8)).unwrap();
    assert_eq!(chips(&ready), ["R-78E5.0-1.0"]);
    assert_eq!(drawn(&ready).1, expect(&["C1.1 U1.1", "C2.1 U1.3", "C1.2 C2.2 U1.2"]));
    // The smallest that can do it.
    let chip = |low, high, volts, amps| {
        chips(&supply(wish(Way::Module, low, high, volts, amps)).unwrap())[0].to_owned()
    };
    assert_eq!(chip(7.0, 28.0, 5.0, 0.3), "R-78E5.0-0.5");
    assert_eq!(chip(12.0, 32.0, 5.0, 0.3), "R-78B5.0-2.0");
    let why = supply(wish(Way::Module, 12.0, 12.0, 4.0, 0.3)).unwrap_err();
    assert!(why.contains("1.2, 1.5, 1.8, 2.5, 3.3, 5, 9, 12, 15 V"), "{why}");
}
