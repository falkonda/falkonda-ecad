//! A small project on its way from the first part to a board that is ready to check.

use ecad_board::Board;
use ecad_guide::{Act, Change, Level, Path, Stage, State, course};
use ecad_schematic::{Design, Nets, Page};

const SYMBOLS: &str = r##"
(symbol "Device:R" (property "Reference" "R" (at 0 0 0)) (property "Value" "R" (at 0 0 0))
  (symbol "R_1_1"
    (pin passive line (at 0 3.81 270) (length 1.27) (name "~") (number "1"))
    (pin passive line (at 0 -3.81 90) (length 1.27) (name "~") (number "2"))))
(symbol "Device:LED" (property "Reference" "D" (at 0 0 0)) (property "Value" "LED" (at 0 0 0))
  (symbol "LED_1_1"
    (pin passive line (at -3.81 0 0) (length 2.54) (name "K") (number "1"))
    (pin passive line (at 3.81 0 180) (length 2.54) (name "A") (number "2"))))
(symbol "Test:Chip" (property "Reference" "U" (at 0 0 0))
  (symbol "Chip_1_1" (pin power_in line (at 0 0 0) (length 0) (name "VCC") (number "1"))))
(symbol "Test:Pad" (property "Reference" "U" (at 0 0 0))
  (symbol "Pad_1_1"
    (pin power_in line (at 0 0 0) (length 0) (name "GND") (number "8"))
    (pin passive line (at 0 0 0) (length 0) (hide yes) (name "GND") (number "21"))))
(symbol "Test:Twin" (property "Reference" "U" (at 0 0 0))
  (symbol "Twin_1_1" (pin input line (at 0 0 0) (length 0) (name "+") (number "1")))
  (symbol "Twin_2_1" (pin power_in line (at 0 2.54 0) (length 0) (name "V+") (number "2"))))
(symbol "Test:Many" (property "Reference" "U" (at 0 0 0))
  (symbol "Many_1_1"
    (pin power_in line (at 0 0 0) (length 0) (name "VCC") (number "1"))
    (pin input line (at 0 -2.54 0) (length 0) (name "A") (number "2"))
    (pin input line (at 0 -5.08 0) (length 0) (name "B") (number "3"))
    (pin bidirectional line (at 0 -7.62 0) (length 0) (name "C") (number "4"))))
(symbol "Regulator_Linear:AMS1117-3.3" (property "Reference" "U" (at 0 0 0))
  (symbol "AMS1117-3.3_1_1"
    (pin power_in line (at 0 0 0) (length 0) (name "GND") (number "1"))
    (pin power_out line (at 0 -2.54 0) (length 0) (name "VO") (number "2"))
    (pin power_in line (at 0 -5.08 0) (length 0) (name "VI") (number "3"))))
(symbol "Interface_UART:MAX485E" (property "Reference" "U" (at 0 0 0))
  (symbol "MAX485E_1_1" (pin power_in line (at 0 0 0) (length 0) (name "VCC") (number "8"))))
(symbol "Sensor:BME280" (property "Reference" "U" (at 0 0 0))
  (symbol "BME280_1_1" (pin power_in line (at 0 0 0) (length 0) (name "VDD") (number "8"))))
(symbol "power:+BATT" (power) (property "Reference" "#PWR" (at 0 0 0)) (property "Value" "+BATT" (at 0 0 0))
  (symbol "+BATT_1_1" (pin power_in line (at 0 0 90) (length 0) (hide yes) (name "+BATT") (number "1"))))
(symbol "power:PWR_FLAG" (power) (property "Reference" "#FLG" (at 0 0 0)) (property "Value" "PWR_FLAG" (at 0 0 0))
  (symbol "PWR_FLAG_1_1" (pin power_out line (at 0 0 90) (length 0) (name "") (number "1"))))
(symbol "Connector:Conn_01x02_Pin" (property "Reference" "J" (at 0 0 0))
  (symbol "Conn_01x02_Pin_1_1"
    (pin passive line (at 5.08 0 180) (length 3.81) (name "Pin_1") (number "1"))
    (pin passive line (at 5.08 -2.54 180) (length 3.81) (name "Pin_2") (number "2"))))
"##;

/// A part whose pin 1 is at a place in millimetres.
fn part(id: &str, name: &str, value: &str, at: (f64, f64), footprint: &str) -> String {
    format!(
        r#"(symbol (lib_id "{id}") (at {} {} 0) (unit 1) (uuid "{name}")
  (property "Reference" "{name}" (at 0 0 0)) (property "Value" "{value}" (at 0 0 0))
  (property "Footprint" "{footprint}" (at 0 0 0))
  (instances (project "t" (path "/top" (reference "{name}") (unit 1)))))"#,
        at.0, at.1
    )
}

fn wire(points: [(f64, f64); 2]) -> String {
    let [a, b] = points;
    format!("(wire (pts (xy {} {}) (xy {} {})))", a.0, a.1, b.0, b.1)
}

fn design(items: &[String]) -> Design {
    let text = format!(
        "(kicad_sch (version 20231120) (generator \"t\") (uuid \"top\") (paper \"A4\")
         (lib_symbols {SYMBOLS}) {} (sheet_instances (path \"/\" (page \"1\"))))",
        items.join("\n")
    );
    Design::new("t.kicad_sch".as_ref(), Page::parse(text).unwrap())
}

const CONNECTOR: &str = "Connector:Conn_01x02_Pin";

/// Pins: J1 at 45.08/50 and 45.08/52.54, R1 at 60/46.19 and 60/53.81, D1 at 76.19/50 (K) and
/// 83.81/50 (A).
fn parts(footprint: &str) -> Vec<String> {
    vec![
        part(CONNECTOR, "J1", "5V", (40.0, 50.0), footprint),
        part("Device:R", "R1", "330", (60.0, 50.0), footprint),
        part("Device:LED", "D1", "red", (80.0, 50.0), footprint),
    ]
}

fn wires() -> Vec<String> {
    vec![
        wire([(45.08, 50.0), (60.0, 46.19)]),
        wire([(60.0, 53.81), (83.81, 50.0)]),
        wire([(76.19, 50.0), (45.08, 52.54)]),
    ]
}

fn path(design: &Design, board: Option<&Board>) -> Path {
    Path::of(Some((design, &Nets::new(design))), board)
}

#[test]
fn an_empty_project_starts_with_a_part() {
    let p = path(&design(&[]), None);
    assert_eq!((p.stage(), p.next().unwrap().act), (Some(Stage::Schematic), Act::PlacePart));
    assert_eq!(p.step(Stage::Parts).state, State::Ahead);
}

#[test]
fn open_pins_are_told_and_can_be_marked_with_one_click() {
    let mut d = design(&parts(""));
    let p = path(&d, None);
    let step = p.step(Stage::Schematic);
    assert_eq!((step.done, step.total, step.note()), (0, 6, "6 pins open".into()));
    let tip = step.tips.iter().find(|t| t.title == "Pin 1 (K) of D1 is open").unwrap();
    let Some(Change::Page(page, change)) = tip.fix.as_ref().map(|f| f.change.clone()) else {
        panic!("{tip:?}")
    };
    d.edit(page, "Mark as unused", |e| change(e)).unwrap();
    assert_eq!(path(&d, None).step(Stage::Schematic).done, 1);
}

#[test]
fn pins_that_a_chip_does_not_need_are_marked_in_one_go() {
    let mut d = design(&[part("Test:Many", "U1", "chip", (110.0, 50.0), "")]);
    let p = path(&d, None);
    let tips = &p.step(Stage::Schematic).tips;
    let all: Vec<_> = tips.iter().filter_map(|t| Some((&t.title, t.fix_all.as_ref()?))).collect();
    // Not the one that takes power.
    assert_eq!(all.len(), 3, "{tips:?}");
    assert_eq!(all[0].1.label, "Mark all 3 of U1");
    let Change::Page(page, change) = all[0].1.change.clone() else { panic!() };
    d.edit(page, "Mark", |e| change(e)).unwrap();
    let left = path(&d, None).step(Stage::Schematic).tips.clone();
    assert_eq!(left.iter().map(|t| &t.title[..]).collect::<Vec<_>>(), ["Pin 1 (VCC) of U1 is open"]);
}

#[test]
fn two_parts_of_one_name_and_missing_values_are_told() {
    let twice = |value| part("Device:R", "R1", value, (60.0, 50.0), "");
    let other = part("Device:R", "R1", "R", (90.0, 50.0), "");
    let d = design(&[twice("330"), other]);
    let p = path(&d, None);
    let tips = &p.step(Stage::Schematic).tips;
    let has = |key| tips.iter().any(|t| t.key == key);
    assert!(has("same-reference") && has("no-value"), "{tips:?}");
    // Nobody can buy a part without a value, so the page is not done.
    assert_eq!(p.step(Stage::Schematic).state, State::Open);
}

#[test]
fn a_course_follows_the_design() {
    let light = course("light").unwrap();
    let done = |items: &[String]| {
        let d = design(items);
        let nets = Nets::new(&d);
        let p = Path::of(Some((&d, &nets)), None);
        light.done(Some((&d, &nets)), &p)
    };
    assert!(done(&[]).iter().all(|d| !d));
    let mut all = parts("");
    assert_eq!(done(&all[1..2])[..3], [false, true, false]);
    assert_eq!(done(&all)[..6], [true, true, true, false, false, false]);
    all.push(wires()[0].clone());
    assert_eq!(done(&all)[3..6], [true, false, false]);
    all.extend_from_slice(&wires()[1..]);
    assert_eq!(done(&all)[..9], [true, true, true, true, true, true, true, true, false]);

    // The resistor may just as well be behind the LED.
    let mut other = parts("");
    other.push(wire([(45.08, 50.0), (83.81, 40.0)]));
    other.push(wire([(83.81, 40.0), (83.81, 50.0)]));
    other.push(wire([(76.19, 50.0), (60.0, 46.19)]));
    other.push(wire([(60.0, 53.81), (45.08, 52.54)]));
    assert!(done(&other)[..8].iter().all(|d| *d));

    // A wire that runs over the other pin of the LED closes no loop.
    let mut bridged = all;
    bridged.push(wire([(76.19, 50.0), (83.81, 50.0)]));
    assert_eq!(done(&bridged)[3..6], [true, true, false]);
    let p = path(&design(&bridged), None);
    let tips = &p.step(Stage::Schematic).tips;
    assert!(tips.iter().any(|t| t.title == "D1 is bridged"), "{tips:?}");
}

/// Three parts of two pads each, with the nets of the schematic.
fn board(places: [(f64, f64); 3], more: &str) -> Board {
    Board::parse(board_text(places, more)).unwrap()
}

fn board_text(places: [(f64, f64); 3], more: &str) -> String {
    let nets = [
        ["Net-(J1-Pin_1)", "Net-(D1-K)"],
        ["Net-(J1-Pin_1)", "Net-(D1-A)"],
        ["Net-(D1-K)", "Net-(D1-A)"],
    ];
    let one = |(i, name): (usize, &str)| {
        let (x, y) = places[i];
        let pad = |n: usize| {
            let dx = if n == 0 { -1.0 } else { 1.0 };
            format!(
                r#"(pad "{}" smd rect (at {dx} 0) (size 1 1) (layers "F.Cu") (net "{}"))"#,
                n + 1,
                nets[i][n]
            )
        };
        format!(
            r#"(footprint "t:t" (layer "F.Cu") (uuid "f{name}") (at {x} {y}) (path "/{name}")
  (property "Reference" "{name}" (at 0 0 0) (layer "F.SilkS"))
  (fp_rect (start -2 -1) (end 2 1) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd"))
  {} {})"#,
            pad(0),
            pad(1)
        )
    };
    let parts: Vec<String> = ["J1", "R1", "D1"].into_iter().enumerate().map(one).collect();
    format!(
        r#"(kicad_pcb (version 20250101) (generator "t")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (31 "F.CrtYd" user))
  {} {more})"#,
        parts.join("\n")
    )
}

const APART: [(f64, f64); 3] = [(10.0, 10.0), (20.0, 10.0), (30.0, 10.0)];

fn ready() -> Design {
    let mut all = parts("t:t");
    all.extend(wires());
    design(&all)
}

#[test]
fn a_board_gets_an_edge_and_tracks() {
    let d = ready();
    let mut b = board(APART, "");
    let p = path(&d, Some(&b));
    let states: Vec<State> = p.steps.iter().map(|s| s.state).collect();
    use State::*;
    assert_eq!(states, [Done, Done, Open, Open, Ahead, Ahead]);
    let edge = &p.step(Stage::Placement).tips[0];
    assert_eq!(edge.key, "no-edge");
    let Some(Change::Board(change)) = edge.fix.as_ref().map(|f| f.change.clone()) else {
        panic!("{edge:?}")
    };
    b.edit("Edge", |e| change(e)).unwrap();
    let p = path(&d, Some(&b));
    assert_eq!(p.step(Stage::Placement).state, Done, "{:?}", p.step(Stage::Placement));
    let tracks = p.step(Stage::Tracks);
    assert_eq!((tracks.done, tracks.total, tracks.note()), (0, 3, "3 to connect".into()));

    b.edit("Track", |e| {
        e.add(r#"(segment (start 9 10) (end 9 13) (width 0.2) (layer "F.Cu") (net "Net-(J1-Pin_1)"))"#)?;
        e.add(r#"(segment (start 9 13) (end 19 13) (width 0.2) (layer "F.Cu") (net "Net-(J1-Pin_1)"))"#)?;
        e.add(r#"(segment (start 19 13) (end 19 10) (width 0.2) (layer "F.Cu") (net "Net-(J1-Pin_1)"))"#)
    })
    .unwrap();
    assert_eq!(path(&d, Some(&b)).step(Stage::Tracks).done, 1);
}

#[test]
fn parts_that_overlap_or_lie_outside_are_told() {
    let edge = r#"(gr_rect (start 0 0) (end 25 20) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))"#;
    let placement = |places| {
        let p = path(&ready(), Some(&board(places, edge)));
        let s = p.step(Stage::Placement);
        let tips: Vec<_> = s.tips.iter().map(|t| (t.level, t.title.clone())).collect();
        (s.done, tips)
    };
    let (done, tips) = placement(APART);
    assert_eq!((done, tips), (2, vec![(Level::Problem, "D1 is not on the board yet".into())]));
    // Close is only advice, on top of each other is not.
    let (done, tips) = placement([(10.0, 10.0), (20.0, 10.0), (20.0, 11.5)]);
    assert_eq!((done, tips), (3, vec![(Level::Advice, "R1 and D1 overlap".into())]));
    let (done, tips) = placement([(10.0, 10.0), (20.0, 10.0), (20.0, 10.5)]);
    assert_eq!((done, tips), (1, vec![(Level::Problem, "R1 and D1 overlap".into())]));
}

#[test]
fn the_board_is_behind_once_wires_change() {
    let b = board(APART, "");
    assert_eq!(path(&ready(), Some(&b)).step(Stage::Parts).state, State::Done);
    let mut all = parts("t:t");
    // The LED is the other way round now.
    all.push(wire([(45.08, 50.0), (60.0, 46.19)]));
    all.push(wire([(60.0, 53.81), (76.19, 50.0)]));
    all.push(wire([(83.81, 50.0), (45.08, 52.54)]));
    let p = path(&design(&all), Some(&b));
    assert_eq!(p.step(Stage::Parts).tips[0].key, "behind");
    assert_eq!(p.next().unwrap().act, Act::UpdateBoard);
}

#[test]
fn checks_and_files_come_last() {
    let p = path(&design(&[]), None).checked(Vec::new(), 0);
    assert_eq!(p.step(Stage::Make).state, State::Ahead);
}

/// A chip with one supply pin at 110/50, and nothing else on its net but what the items add.
fn chip() -> String {
    part("Test:Chip", "U1", "guard", (110.0, 50.0), "")
}

#[test]
fn power_may_come_through_a_resistor_or_from_outside() {
    let feeds = |items: &[String]| {
        let tips = path(&design(items), None);
        !tips.steps.iter().flat_map(|s| &s.tips).any(|t| t.key == "no-supply")
    };
    // R1 from J1 to the chip. Its pins are at 60/46.19 and 60/53.81.
    let resistor = part("Device:R", "R1", "470", (60.0, 50.0), "");
    let jack = part(CONNECTOR, "J1", "Battery", (40.0, 50.0), "");
    let through = wire([(60.0, 53.81), (110.0, 50.0)]);
    let to_jack = wire([(45.08, 50.0), (60.0, 46.19)]);
    let named = part("power:+BATT", "#PWR1", "+BATT", (60.0, 46.19), "");
    let flag = part("power:PWR_FLAG", "#FLG1", "PWR_FLAG", (110.0, 50.0), "");
    let base = vec![chip(), resistor, through];
    let with = |more: &[&String]| {
        let more = more.iter().map(|&s| s.clone());
        base.iter().cloned().chain(more).collect::<Vec<_>>()
    };
    assert!(!feeds(&base));
    assert!(feeds(&with(&[&jack, &to_jack, &named])));
    // A line of a plug that is only pulled up feeds nobody.
    assert!(!feeds(&with(&[&jack, &to_jack])));
    assert!(feeds(&with(&[&flag])));
    // A second pin on top of the first, which symbols call passive, brings nothing in either.
    let mut twins = base.clone();
    twins[0] = part("Test:Pad", "U1", "guard", (110.0, 50.0), "");
    assert!(!feeds(&twins));
}

/// Chips have their ground on several pins that lie on each other. Joined to each other alone, they are open.
#[test]
fn ground_on_two_pins_of_one_chip_is_open_until_something_joins_it() {
    let is_open = |items: &[String]| {
        let tips = path(&design(items), None);
        tips.steps[0].tips.iter().any(|t| t.title == "Pin 8 (GND) of U1 is open")
    };
    let chip = part("Test:Pad", "U1", "chip", (110.0, 50.0), "");
    let p = path(&design(&[chip.clone()]), None);
    assert!(is_open(&[chip.clone()]), "{:?}", p.steps[0].tips.iter().map(|t| &t.title).collect::<Vec<_>>());
    let jack = part(CONNECTOR, "J1", "Battery", (40.0, 50.0), "");
    assert!(!is_open(&[chip, jack, wire([(45.08, 50.0), (110.0, 50.0)])]));
}

#[test]
fn the_board_is_behind_once_a_footprint_changes() {
    let b = board(APART, "");
    let mut all = parts("t:t");
    all[1] = part("Device:R", "R1", "470", (60.0, 50.0), "t:wide");
    all.extend(wires());
    let p = path(&design(&all), Some(&b));
    let tip = &p.step(Stage::Parts).tips[0];
    assert!(tip.says.starts_with("R1 has the footprint wide in the schematic, but still t on the board."), "{}", tip.says);
    assert_eq!(p.next().unwrap().act, Act::UpdateBoard);
    // A library by another name is no other footprint.
    all[1] = part("Device:R", "R1", "470", (60.0, 50.0), "mine:t");
    assert_eq!(path(&design(&all), Some(&b)).step(Stage::Parts).state, State::Done);
}

#[test]
fn the_board_is_behind_once_a_value_changes() {
    let value = r#"(property "Reference" "R1" (at 0 0 0) (layer "F.SilkS")) (property "Value" "330" (at 0 0 0) (layer "F.Fab"))"#;
    let text = board_text(APART, "");
    let text = text.replacen(r#"(property "Reference" "R1" (at 0 0 0) (layer "F.SilkS"))"#, value, 1);
    let b = Board::parse(text).unwrap();
    assert_eq!(path(&ready(), Some(&b)).step(Stage::Parts).state, State::Done);
    let mut all = parts("t:t");
    all[1] = part("Device:R", "R1", "1k", (60.0, 50.0), "t:t");
    all.extend(wires());
    let p = path(&design(&all), Some(&b));
    let tip = &p.step(Stage::Parts).tips[0];
    assert!(tip.says.starts_with("R1 is 1k in the schematic, but still 330 on the board."), "{}", tip.says);
    assert_eq!(p.next().unwrap().act, Act::UpdateBoard);
}

#[test]
fn a_chip_whose_power_pins_are_on_no_page_gets_them_with_one_click() {
    let mut d = design(&[part("Test:Twin", "U1", "twin", (110.0, 50.0), "")]);
    let find = |d: &Design| path(d, None).step(Stage::Schematic).tips.iter().find(|t| t.key == "power-unit").cloned();
    let tip = find(&d).unwrap();
    let Some(Change::Page(page, change)) = tip.fix.map(|f| f.change) else { panic!("no fix") };
    d.edit(page, "Add its power pins", |e| change(e)).unwrap();
    let units: Vec<(&str, u32)> = d.parts.iter().map(|p| (p.reference.as_str(), p.unit)).collect();
    assert_eq!(units, [("U1", 1), ("U1", 2)]);
    assert_ne!(d.symbol(&d.parts[0]).at, d.symbol(&d.parts[1]).at);
    assert!(find(&d).is_none());
}

#[test]
fn a_regulator_that_nothing_runs_from_is_told_and_what_it_can_feed() {
    let regulator = part("Regulator_Linear:AMS1117-3.3", "U1", "AMS1117-3.3", (60.0, 50.0), "");
    let told = |d: &Design, key: &str| {
        let all = path(d, None).steps.into_iter().flat_map(|s| s.tips);
        all.filter(|t| t.key == key).map(|t| format!("{}. {}", t.title, t.says)).collect::<Vec<_>>()
    };
    let is_fed_by_a_click = |d: &Design, at: (f64, f64)| {
        let pins = ecad_guide::unfed_pins(d, &Nets::new(d));
        pins.iter().any(|p| (f64::from(p.1.x) / 1e6, f64::from(p.1.y) / 1e6) == at)
    };
    // Alone it is only the first part.
    let alone = design(std::slice::from_ref(&regulator));
    assert!(told(&alone, "idle-regulator").is_empty());

    let sensor = part("Sensor:BME280", "U2", "BME280", (110.0, 52.54), "");
    let mut all = vec![regulator.clone(), sensor];
    let fits = design(&all);
    assert!(told(&fits, "idle-regulator")[0].contains("It makes 3.3 V, but no chip is connected"));
    assert!(is_fed_by_a_click(&fits, (110.0, 52.54)));
    all.push(wire([(60.0, 52.54), (110.0, 52.54)]));
    assert!(told(&design(&all), "idle-regulator").is_empty());

    let other = part("Interface_UART:MAX485E", "U2", "MAX485E", (110.0, 50.0), "");
    let apart = design(&[regulator, other]);
    assert!(!is_fed_by_a_click(&apart, (110.0, 50.0)));
    let idle = told(&apart, "idle-regulator");
    assert!(idle[0].contains("It makes 3.3 V, but U2 needs 4.75 to 5.25 V. Take a regulator"), "{idle:?}");
    // Its supply is not offered to be marked as unused.
    let pins = path(&apart, None).steps.into_iter().flat_map(|s| s.tips);
    let pin = pins.into_iter().find(|t| t.title.contains("(VCC) of U2")).unwrap();
    assert!(pin.says.contains("U2 needs 4.75 to 5.25 V, but U1 makes 3.3 V.") && pin.fix.is_none(), "{pin:?}");
}
