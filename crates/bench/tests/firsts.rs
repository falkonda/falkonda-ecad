//! The first switch-on, and what is said to be broken on boards that are.

mod common;

use common::{board, part, two};
use ecad_bench::{Act, Bench, Case, Fault, First, Settings, Verdict, Work};
use ecad_board::{Board, NetId};
use ecad_heat::Body;
use ecad_intent::Intent;
use ecad_roles::Roles;
use ecad_rules::{NoShapes, Rules};

fn resistor(name: &str, value: &str, a: &str, b: &str) -> String {
    two("Resistor_SMD:R_0402_1005Metric", name, value, a, b)
}

fn outlined(parts: &[String]) -> Board {
    let edge = r#"(gr_rect (start 0 0) (end 60 40) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))"#;
    let mut all = parts.to_vec();
    all.push(edge.to_owned());
    board(&all)
}

/// 12 V through a fuse and a diode to a regulator that resistors set, with a light behind it.
fn parts() -> Vec<String> {
    let chip = [("2", "/IN", "IN", "power_in"), ("3", "Net-(U2-SW)", "SW", "output"), ("4", "GND", "GND", "power_in"), ("5", "Net-(U2-FB)", "FB", "input"), ("6", "/EN", "EN", "input")];
    vec![
        two("Connector_BarrelJack:BarrelJack", "J1", "12V", "+12V", "GND"),
        two("Fuse:Fuse_1206_3216Metric", "F1", "1A", "+12V", "/FUSED"),
        // A diode has its cathode at pin 1.
        two("Diode_SMD:D_SMA", "D1", "SS34", "/IN", "/FUSED"),
        two("Capacitor_SMD:C_0805_2012Metric", "C2", "10uF 25V", "/IN", "GND"),
        part("Package_SO:SOIC-8", "U2", "MP2307", &chip),
        resistor("R1", "100k", "/IN", "/EN"),
        two("Inductor_SMD:L_0630", "L1", "10uH", "Net-(U2-SW)", "VOUT"),
        resistor("R2", "26k1 1%", "VOUT", "Net-(U2-FB)"),
        resistor("R3", "10k 1%", "Net-(U2-FB)", "GND"),
        two("Capacitor_SMD:C_0805_2012Metric", "C1", "22uF 10V", "VOUT", "GND"),
        resistor("R4", "1k", "VOUT", "/LIGHT"),
        two("LED_SMD:LED_0603", "D2", "GREEN", "GND", "/LIGHT"),
    ]
}

fn first(board: &Board) -> First {
    let roles = Roles::of(board);
    let intent = Intent::of(board, &roles, &Rules::load(board, &NoShapes));
    let bench = Bench::new(board, &roles, &intent, &Settings::default());
    bench.first(&bench.run_all(&Body::new(board).unwrap()).unwrap()).unwrap()
}

fn net(board: &Board, name: &str) -> NetId {
    NetId(board.nets.iter().position(|n| n == name).unwrap() as u32)
}

/// What is told for these readings: the first few suspects.
fn told(board: &Board, first: &First, read: &[(&str, f64)]) -> (Verdict, Vec<Case>) {
    let read: Vec<(NetId, f64)> = read.iter().map(|r| (net(board, r.0), r.1)).collect();
    let verdict = first.judge(&read);
    let cases = verdict.suspects.iter().map(|s| first.cases.all[s.case].clone()).collect();
    (verdict, cases)
}

/// By the order of `parts`.
const F1: u32 = 1;
const D1: u32 = 2;
const U2: u32 = 4;
const R2: u32 = 7;
const R3: u32 = 8;

#[test]
fn power_comes_after_ohms_and_supplies_in_their_order() {
    let board = outlined(&parts());
    let first = first(&board);
    let acts: Vec<Act> = first.steps.iter().map(|s| s.act).collect();
    let mut sorted = acts.clone();
    sorted.dedup();
    assert_eq!(sorted, [Act::Look, Act::Ohms, Act::Feed, Act::Volts, Act::Warm], "{:#?}", first.steps);
    let volts: Vec<&str> = first.steps.iter().filter(|s| s.act == Act::Volts).map(|s| board.nets[s.net.unwrap().0 as usize].as_str()).collect();
    let place = |n: &str| volts.iter().position(|v| *v == n).unwrap_or_else(|| panic!("no {n} in {volts:?}"));
    assert!(place("+12V") < place("VOUT"));
    let out = first.steps.iter().find(|s| s.act == Act::Volts && s.net == Some(net(&board, "VOUT"))).unwrap();
    let (low, high) = out.range.unwrap();
    // 0.925 V times 3.61.
    assert!(low < 3.34 && high > 3.34 && high - low < 0.4, "{low} {high}");
    // Both tips are at the capacitor.
    let tips = out.tips.unwrap();
    assert!(tips.red.part == 9 && tips.black.part == 9, "{tips:?}");
    assert!(!first.is_stopped);
    // It never promises anything.
    let all = format!("{:?}", first).to_lowercase();
    assert!(!all.contains("is safe") && all.contains("no list finds every mistake"));
}

#[test]
fn a_right_board_has_no_suspects() {
    let board = outlined(&parts());
    let first = first(&board);
    let (verdict, _) = told(&board, &first, &[("+12V", 12.0), ("VOUT", 3.36)]);
    assert_eq!(verdict, Verdict::default());
}

/// The voltages of a board that is built wrong, from its own simulation.
fn built(change: impl Fn(&mut Vec<String>)) -> (Board, Vec<f64>) {
    let mut all = parts();
    change(&mut all);
    let board = outlined(&all);
    let roles = Roles::of(&board);
    let intent = Intent::of(&board, &roles, &Rules::load(&board, &NoShapes));
    let volts = Bench::new(&board, &roles, &intent, &Settings::default()).run(Work::Normal).unwrap().volts;
    (board, volts)
}

#[test]
fn finds_what_is_broken() {
    let board = outlined(&parts());
    let first = first(&board);
    // Without the lower resistor the regulator holds its output at its reference.
    let (_, cases) = told(&board, &first, &[("+12V", 12.0), ("VOUT", 0.93)]);
    assert!(cases[..2].iter().any(|c| c.fault == Fault::Open(R3)), "{cases:#?}");
    // Without the upper one nothing holds it back.
    let (_, cases) = told(&board, &first, &[("+12V", 12.0), ("VOUT", 11.0)]);
    assert!(cases[..2].iter().any(|c| c.fault == Fault::Open(R2)), "{:?}", cases.iter().map(|c| &c.says).collect::<Vec<_>>());
    // Both in each other's place: 0.925 V times 1.383.
    let (_, cases) = told(&board, &first, &[("+12V", 12.0), ("VOUT", 1.28)]);
    assert_eq!(cases[0].fault, Fault::Swapped(R2, R3), "{:?}", cases.iter().map(|c| &c.says).collect::<Vec<_>>());
    // Nothing behind the plug: the next place to measure tells the fuse from the regulator.
    let (verdict, cases) = told(&board, &first, &[("+12V", 12.0), ("VOUT", 0.0)]);
    let has = |f: Fault| cases.iter().any(|c| c.fault == f);
    assert!(has(Fault::Open(F1)) && has(Fault::Reversed(D1)) && has(Fault::Dead(U2)), "{cases:#?}");
    let next = verdict.next.expect("a place");
    assert!(["/FUSED", "/IN"].contains(&&*board.nets[next.0 as usize]), "{}", board.nets[next.0 as usize]);
    let (_, cases) = told(&board, &first, &[("+12V", 12.0), ("VOUT", 0.0), ("/FUSED", 12.0), ("/IN", 11.7)]);
    let has = |f: Fault| cases.iter().any(|c| c.fault == f);
    assert!(has(Fault::Dead(U2)) && !has(Fault::Open(F1)) && !has(Fault::Reversed(D1)), "{cases:#?}");
}

#[test]
fn finds_what_is_built_wrong() {
    // These boards are really built that way, and measured by a simulation of their own.
    let right = outlined(&parts());
    let first = first(&right);
    let wrong: [(u32, Fault, String); 2] = [
        (R3, Fault::Wrong(R3, 0.1), resistor("R3", "1k 1%", "Net-(U2-FB)", "GND")),
        (R2, Fault::Wrong(R2, 0.1), resistor("R2", "2k61 1%", "VOUT", "Net-(U2-FB)")),
    ];
    for (place, fault, text) in wrong {
        let (board, volts) = built(|all| all[place as usize] = text.clone());
        let read: Vec<(&str, f64)> = ["+12V", "/FUSED", "/IN", "VOUT"].map(|n| (n, volts[net(&board, n).0 as usize])).to_vec();
        let (verdict, cases) = told(&right, &first, &read);
        assert!(!verdict.wrong.is_empty(), "{read:?}");
        let place = cases.iter().position(|c| c.fault == fault);
        assert!(place.is_some_and(|p| p < 4), "{fault:?} is {place:?} for {read:?}: {:?}", cases.iter().map(|c| &c.says).collect::<Vec<_>>());
    }
}

#[test]
fn stops_before_the_mains() {
    let mut all = parts();
    all[0] = two("TerminalBlock:TerminalBlock_1x02", "J1", "230VAC", "AC_L", "AC_N");
    all.push(two("Connector_BarrelJack:BarrelJack", "J2", "12V", "+12V", "GND"));
    let first = first(&outlined(&all));
    assert!(first.is_stopped && first.cautions[0].contains("can kill"));
    assert!(first.steps.iter().all(|s| matches!(s.act, Act::Look | Act::Ohms)), "{:#?}", first.steps);
    assert!(first.cases.all.is_empty());
}

#[test]
fn a_battery_comes_last() {
    let mut all = parts();
    all[0] = two("Battery:BatteryHolder_Keystone_1042_1x18650", "BT1", "18650", "+12V", "GND");
    let first = first(&outlined(&all));
    assert!(first.cautions.iter().any(|c| c.contains("lithium") && c.contains("BT1")), "{:?}", first.cautions);
}

#[test]
fn what_is_plugged_on_top_comes_later() {
    let mut all = parts();
    // A small supply from another board, for a chip of its own.
    all.push(two("Connector_JST:JST_XH_1x02", "J2", "Sensor", "+5V", "GND"));
    all.push(resistor("R8", "100k", "+5V", "GND"));
    all.push(two("Capacitor_SMD:C_0805_2012Metric", "C8", "1uF", "+5V", "GND"));
    let board = outlined(&all);
    let first = first(&board);
    let on = net(&board, "+5V");
    assert!(first.steps.iter().all(|s| s.net != Some(on)), "{:#?}", first.steps);
    assert!(first.cautions.iter().any(|c| c.contains("comes later: +5V")), "{:?}", first.cautions);
    assert!(first.cases.volts[on.0 as usize].abs() < 0.01);
}
