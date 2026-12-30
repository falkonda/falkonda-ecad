//! Rows of pins that hold one module that is plugged in, such as an ESP32 board on two headers.

use ecad_arrange::plugged::{ALONE, Apart, FIELD, Known, Misfit, misfits, plugged};
use ecad_arrange::review::{Habit, review};
use ecad_arrange::{Options, Proposal, arrange, broken, wish};
use ecad_board::{Board, Footprint};
use ecad_geom::MM;
use ecad_roles::Roles;

/// The nets of the two rows of an ESP32 board, from the end with the antenna on.
const LEFT: [&str; 19] = [
    "+3V3", "EN", "", "", "IO34", "IO35", "IO32", "IO33", "IO25", "IO26", "IO27", "", "", "GND", "", "", "", "", "+5V",
];
const RIGHT: [&str; 19] = [
    "GND", "IO23", "IO22", "", "", "IO21", "GND", "IO19", "IO18", "IO5", "IO17", "IO16", "IO4", "", "", "", "", "", "",
];

struct Part<'a> {
    name: &'a str,
    value: &'a str,
    kind: &'a str,
    /// From one pin to the next.
    pitch: f64,
    nets: &'a [&'a str],
    at: (f64, f64, f64),
}

fn part(p: &Part) -> String {
    let (x, y, turn) = p.at;
    let is_flat = p.kind.contains("_SMD");
    let pads: String = p.nets.iter().enumerate().map(|(i, net)| {
        let along = p.pitch * i as f64;
        let hole = if is_flat { r#"smd rect (at {} 0 {}) (size 0.6 0.6) (layers "F.Cu")"# } else { r#"thru_hole circle (at 0 {} {}) (size 1.7 1.7) (drill 1) (layers "*.Cu")"# };
        let hole = hole.replacen("{}", &along.to_string(), 1).replacen("{}", &turn.to_string(), 1);
        format!(r#"(pad "{}" {hole} (net "{net}"))"#, i + 1)
    }).collect();
    let long = p.pitch * (p.nets.len() - 1) as f64;
    let (w, h) = if is_flat { (long + 0.6, 0.6) } else { (1.8, long + 1.8) };
    let from = if is_flat { (-0.6, -0.6) } else { (-1.8, -1.8) };
    format!(
        r#"(footprint "{}" (layer "F.Cu") (at {x} {y} {turn}) (property "Reference" "{}" (at 0 0) (layer "F.SilkS")) (property "Value" "{}" (at 0 0) (layer "F.Fab"))
        (fp_rect (start {} {}) (end {w} {h}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {pads})"#,
        p.kind, p.name, p.value, from.0, from.1,
    )
}

const SOCKET: &str = "Connector_PinSocket_2.54mm:PinSocket_1x19_P2.54mm_Vertical";
const PLUG: &str = "Connector_JST:JST_XH_B4B-XH-A_1x04_P2.50mm_Vertical";

/// Two rows, plugs, and a resistor. The rows are where `places` says, or all in a heap.
fn carrier(rows: [(&str, &str); 2], places: Option<[(f64, f64, f64); 2]>, plug: (f64, f64, f64)) -> Board {
    let is_heap = places.is_none();
    let at = |place: (f64, f64, f64)| if is_heap { (0.0, 0.0, 0.0) } else { place };
    let [a, b] = places.unwrap_or_default();
    let plugs = [
        ("J1", ["GND", "+3V3", "IO22", "IO21"], plug), ("J2", ["GND", "+3V3", "IO32", "IO33"], (62.0, 6.0, 0.0)),
        ("J3", ["GND", "+5V", "IO18", "IO19"], (62.0, 24.0, 0.0)),
    ];
    let mut text = String::new();
    for ((name, value), nets, place) in [(rows[0], &LEFT, a), (rows[1], &RIGHT, b)] {
        text += &part(&Part { name, value, kind: SOCKET, pitch: 2.54, nets, at: at(place) });
    }
    for (name, nets, place) in plugs {
        text += &part(&Part { name, value: name, kind: PLUG, pitch: 2.5, nets: &nets, at: at(place) });
    }
    text += &part(&Part { name: "R1", value: "4k7", kind: "Resistor_SMD:R_0603", pitch: 1.6, nets: &["IO21", "+3V3"], at: at((62.0, 40.0, 0.0)) });
    let edge = r#"(gr_rect (start 0 0) (end 80 60) (stroke (width 0.05) (type solid)) (fill no) (layer "Edge.Cuts"))"#;
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (general (thickness 1.6)) (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) {}{text})"#,
        if is_heap { "" } else { edge },
    )).unwrap()
}

fn with_field(mut board: Board, name: &str, field: &str, text: &str) -> Board {
    let node = of(&board, name).node;
    board.edit("Say it", |e| e.set_field(node, field, text)).unwrap();
    board
}

fn of<'a>(board: &'a Board, name: &str) -> &'a Footprint {
    board.footprints.iter().find(|f| f.reference() == name).unwrap()
}

fn placed(board: &mut Board, options: &Options) -> Proposal {
    let best = arrange(board, Roles::of(board), options, &|_| true).remove(0);
    board.edit("Place", |e| best.apply(e)).unwrap();
    best
}

/// Between two rows, in millimetres: across, and how far their first pins are from being level.
fn apart(board: &Board, a: &str, b: &str) -> (f64, f64) {
    let ends = |name: &str| {
        let f = of(board, name);
        [f.pads[0].position, f.pads[f.pads.len() - 1].position]
    };
    let ([a, end], [b, other]) = (ends(a), ends(b));
    let mm = |v: i32| f64::from(v) / f64::from(MM);
    let (along, by) = (end - a, b - a);
    assert_eq!(((end - a).x, (end - a).y), ((other - b).x, (other - b).y), "one is turned against the other");
    if along.x == 0 { (mm(by.x).abs(), mm(by.y)) } else { (mm(by.y).abs(), mm(by.x)) }
}

fn quick() -> Options {
    Options { count: 1, effort: 0.3, ..Options::default() }
}

fn whys(board: &Board) -> Vec<Misfit> {
    misfits(board).into_iter().map(|m| m.why).collect()
}

const NAMES: [(&str, &str); 2] = [("U1A", "ESP32"), ("U1B", "ESP32")];
/// A drawn board, with its rows right, one below the other.
const RIGHT_PLACES: [(f64, f64, f64); 2] = [(5.0, 32.0, 90.0), (5.0, 57.4, 90.0)];
const ELSEWHERE: (f64, f64, f64) = (70.0, 6.0, 0.0);

#[test]
fn a_new_board_keeps_the_rows_of_a_module_apart() {
    // The name says how far, or only what is usual.
    for (value, wanted, known) in [("ESP32-DevKitC-V4", 25.4, Known::Kind), ("ESP32", 25.4, Known::Guess), ("RP2040 Pico", 17.78, Known::Guess)] {
        let mut board = carrier([("U1A", value), ("U1B", value)], None, ELSEWHERE);
        assert_eq!(plugged(&board, &Roles::of(&board))[0].known, known, "{value}");
        let best = placed(&mut board, &quick());
        assert!(best.no_room.is_empty());
        let (across, along) = apart(&board, "U1A", "U1B");
        assert!((across - wanted).abs() < 0.001 && along == 0.0, "{value}: {across} {along}");
        // Nothing but a guess is left to say, so no plug is under it.
        let is_guess = known == Known::Guess;
        assert_eq!(whys(&board), if is_guess { vec![Misfit::Guess] } else { vec![] }, "{:?}", broken(&board));
        assert_eq!(of(&board, "U1B").field(FIELD).map(str::to_owned), is_guess.then(|| format!("{wanted} mm from U1A, a guess")));
        let why = &best.moves.iter().find(|m| m.reference == "U1B").unwrap().reason;
        assert_eq!(why, "where the pins of the module are that it holds together with U1A");
        if is_guess {
            let board = with_field(board, "U1B", FIELD, &format!("{wanted} from u1a"));
            assert_eq!(whys(&board), []);
        }
    }
}

#[test]
fn what_somebody_measured_counts() {
    let board = carrier([("U1A", "ESP32-DevKitC"), ("U1B", "ESP32-DevKitC")], None, ELSEWHERE);
    let mut board = with_field(board, "U1B", FIELD, "22.86 mm from U1A");
    placed(&mut board, &quick());
    assert!((apart(&board, "U1A", "U1B").0 - 22.86).abs() < 0.001);
    assert_eq!(broken(&board), []);
}

#[test]
fn the_pins_say_which_row_is_which() {
    // Plain headers, of which only the nets tell what goes there. The antenna is at pin 1, IO34 on the left.
    let mut board = carrier([("J8", "Conn_01x19"), ("J9", "Conn_01x19")], None, ELSEWHERE);
    placed(&mut board, &quick());
    assert_eq!(whys(&board), [Misfit::Guess]);
    let [left, right] = ["J8", "J9"].map(|n| of(&board, n).pads[0].position);
    let end = of(&board, "J8").pads[18].position;
    let (down, over) = (end - left, right - left);
    // Seen from above with the antenna at the top, the other row is on the right. Y goes down.
    assert!(i64::from(down.x) * i64::from(over.y) - i64::from(down.y) * i64::from(over.x) < 0);
    // The other way round it fits nowhere, though the distance is right.
    let [a, b] = RIGHT_PLACES;
    let board = carrier(NAMES, Some([a, b]), ELSEWHERE);
    let mirrored = carrier(NAMES, Some([b, a]), ELSEWHERE);
    let all = [whys(&board), whys(&mirrored)];
    assert!(all.contains(&vec![]) && all.contains(&vec![Misfit::Rows]), "{all:?}");
}

/// Issue 390.
#[test]
fn a_board_that_the_module_does_not_fit_is_told_and_repaired() {
    let mut board = carrier(NAMES, Some([(5.0, 30.0, 90.0), (6.5, 56.2, 90.0)]), (20.0, 38.0, 0.0));
    let told = misfits(&board);
    let [from, to] = told[0].line.unwrap();
    assert!((from.distance(to) / f64::from(MM) - 26.2).abs() < 0.001);
    assert_eq!(told[0].text, "U1A and U1B hold one module, which does not fit there: they are 26.2 mm apart and not level with each other");
    assert!(review(&board, Roles::of(&board)).of(Habit::Modules).unwrap().good < 0.1);
    let best = placed(&mut board, &quick());
    assert!(best.no_room.is_empty());
    assert_eq!(apart(&board, "U1A", "U1B"), (25.4, 0.0));
    assert_eq!(whys(&board), [Misfit::Guess]);
    assert_eq!(review(&board, Roles::of(&board)).of(Habit::Modules).unwrap().good, 1.0);
}

#[test]
fn nothing_that_people_reach_is_under_a_module() {
    let [a, b] = RIGHT_PLACES;
    let places = if whys(&carrier(NAMES, Some([a, b]), ELSEWHERE)).is_empty() { [a, b] } else { [b, a] };
    let board = carrier(NAMES, Some(places), (20.0, 40.0, 0.0));
    let told = misfits(&board);
    assert_eq!(told.len(), 1);
    assert_eq!((told[0].why, told[0].text.as_str()), (Misfit::Under, "J1 is under the module on U1A and U1B, where nobody can reach it"));
    // A person may want it there, and flat parts do no harm.
    assert_eq!(broken(&with_field(board.clone(), "J1", wish::FIELD, "at 20 40")), []);
    let mut flat = board.clone();
    let [plug, small] = ["J1", "R1"].map(|n| of(&board, n));
    let (by, back) = (plug.transform.translate - small.transform.translate, small.transform.translate - plug.transform.translate);
    let (plug, small) = (plug.node, small.node);
    flat.edit("Swap", |e| e.translate(&[small], by).and_then(|_| e.translate(&[plug], back))).unwrap();
    assert_eq!(broken(&flat), []);
    // The rows stay, and the plug goes.
    let mut board = board;
    placed(&mut board, &quick());
    assert_eq!(broken(&board), []);
    // Placed alone, it does not go back there.
    let only = [of(&board, "J1").node].into_iter().collect();
    placed(&mut board, &Options { only: Some(only), ..quick() });
    assert_eq!(broken(&board), []);
}

#[test]
fn other_rows_hold_no_module() {
    let none = |board: &Board| plugged(board, &Roles::of(board)).is_empty();
    // Letters behind the number of a plug say only that they belong together.
    let plugs = carrier([("J8A", "Conn"), ("J8B", "Conn")], None, ELSEWHERE);
    assert!(plugged(&plugs, &Roles::of(&plugs)).iter().all(|p| p.known == Known::Guess));
    // Plugs for cables, and resistors in a row.
    for (a, b, value, kind) in [
        ("J8", "J9", "Pico-Lock 1x19", "Connector_Molex:Molex_Pico-Lock_1x19"), ("J8", "J9", "Nano-Fit", "Connector_Molex:Molex_Nano-Fit_1x19"),
        ("RN1A", "RN1B", "10k", "Resistor_THT:R_Array_SIP19"),
    ] {
        let rows = [(a, &LEFT, 5.0), (b, &LEFT, 40.0)];
        let text: String = rows.iter().map(|(name, nets, x)| part(&Part { name, value, kind, pitch: 2.54, nets: *nets, at: (*x, 5.0, 0.0) })).collect();
        let board = Board::parse(format!(r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal)) {text})"#)).unwrap();
        assert!(none(&board), "{value}");
    }
    // Copies of one circuit, where every part has a letter.
    let mut text = String::new();
    for (i, side) in ["A", "B"].into_iter().enumerate() {
        let nets: Vec<String> = (0..19).map(|n| format!("{side}{n}")).collect();
        let nets: Vec<&str> = nets.iter().map(String::as_str).collect();
        let at = (10.0 + 30.0 * i as f64, 5.0, 0.0);
        text += &part(&Part { name: &format!("U1{side}"), value: "Bus", kind: SOCKET, pitch: 2.54, nets: &nets, at });
        for r in 1..=4 {
            let name = format!("R{r}{side}");
            text += &part(&Part { name: &name, value: "1k", kind: "Resistor_SMD:R_0603", pitch: 1.6, nets: &nets[r..r + 2], at: (at.0 + 5.0, 5.0 * r as f64, 0.0) });
        }
    }
    let copies = Board::parse(format!(r#"(kicad_pcb (version 20260206) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal)) {text})"#)).unwrap();
    assert_eq!(whys(&copies), []);
    // And somebody can say so.
    let wrong = carrier(NAMES, Some([(5.0, 30.0, 90.0), (6.5, 56.2, 90.0)]), ELSEWHERE);
    let said = with_field(wrong, "U1B", FIELD, ALONE);
    assert!(none(&said) && broken(&said).is_empty());
}

#[test]
fn reads_how_far_apart_rows_are() {
    let read = |t: &str| t.parse::<Apart>().map(|a| a.to_string());
    assert_eq!(read("25.4 from u1a").unwrap(), "25.4 mm from U1A");
    assert_eq!(read("22.86mm from J2, a guess").unwrap(), "22.86 mm from J2, a guess");
    assert_eq!(read("17.78 mm").unwrap(), "17.78 mm");
    for bad in ["", "far from U1A", "25.4 from", "0.1 from U1A", "25.4 near U1A"] {
        assert!(read(bad).is_err(), "{bad}");
    }
    let board = with_field(carrier(NAMES, Some(RIGHT_PLACES), ELSEWHERE), "U1B", FIELD, "some mm");
    assert!(broken(&board).iter().any(|b| b.text.starts_with("The field Rows apart of U1B cannot be read")));
}
