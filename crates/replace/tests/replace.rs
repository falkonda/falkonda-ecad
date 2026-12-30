//! Words in a schematic with a sheet below, and on a board.

use ecad_board::Board;
use ecad_replace::{Hit, Kind, Trouble, Wish, board_texts, change_design, in_board, in_design};
use ecad_schematic::{Design, Nets};
use std::path::PathBuf;

const HEAD: &str = r#"(kicad_sch (version 20231120) (generator "test") (paper "A4")
  (lib_symbols
    (symbol "R" (in_bom yes) (on_board yes)
      (property "Reference" "R" (at 0 0 0)) (property "Value" "R" (at 0 0 0))
      (symbol "R_1_1"
        (pin passive line (at -5.08 0 0) (length 2.54) (name "~") (number "1"))
        (pin passive line (at 5.08 0 180) (length 2.54) (name "~") (number "2")))))"#;

fn part(name: &str, path: &str, x: f64, y: f64) -> String {
    format!(
        r#"(symbol (lib_id "R") (at {x} {y} 0) (unit 1) (in_bom yes) (on_board yes) (uuid "{name}")
    (property "Reference" "{name}" (at {x} {y} 0)) (property "Value" "10k" (at {x} {y} 0))
    (property "Footprint" "Resistor_SMD:R_0402_1005Metric" (at {x} {y} 0))
    (instances (project "test" (path "{path}" (reference "{name}") (unit 1)))))"#
    )
}

fn design(name: &str) -> (Design, PathBuf) {
    let dir = std::env::temp_dir().join(format!("ecad-replace-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let top = format!(
        r#"{HEAD} (uuid "top") {} {}
  (label "SDA" (at 55.88 50.8 0) (uuid "l1")) (label "SCL" (at 45.72 50.8 0) (uuid "l2"))
  (text "SDA goes to the sensor" (at 20 20 0) (uuid "t"))
  (sheet (at 101.6 40.64) (size 25.4 25.4) (uuid "s1")
    (property "Sheetname" "Sensor" (at 101.6 40 0)) (property "Sheetfile" "below.kicad_sch" (at 101.6 67 0))
    (pin "SDA" input (at 101.6 50.8 180) (uuid "p1")) (instances (project "test" (path "/top" (page "2")))))
  (label "SDA" (at 101.6 50.8 0) (uuid "l3")))"#,
        part("R1", "/top", 50.8, 50.8),
        part("R2", "/top", 50.8, 70.0),
    );
    let below = format!(
        r#"{HEAD} (uuid "below") {}
  (hierarchical_label "SDA" (shape input) (at 45.72 101.6 180) (uuid "h1")))"#,
        part("R3", "/top/s1", 50.8, 101.6)
    );
    std::fs::write(dir.join("test.kicad_sch"), top).unwrap();
    std::fs::write(dir.join("below.kicad_sch"), below).unwrap();
    (Design::load(&dir.join("test.kicad_sch")).unwrap(), dir)
}

fn wish(what: &str, with: &str) -> Wish {
    Wish { what: what.to_owned(), with: with.to_owned(), ..Wish::default() }
}

fn of(hits: &[Hit], kind: Kind) -> Vec<(&str, &str)> {
    hits.iter().filter(|h| h.kind == kind).map(|h| (&*h.before, &*h.after)).collect()
}

#[test]
fn a_net_is_renamed_on_all_sheets_and_stays_one() {
    let (mut design, dir) = design("net");
    let size = |d: &Design, name: &str| Nets::new(d).find(name).map(|n| n.nodes.len());
    assert_eq!(size(&design, "/SDA"), Some(2));
    let hits = in_design(&design, &wish("sda", "I2C_SDA"));
    assert_eq!(of(&hits, Kind::Net), [("SDA", "I2C_SDA"); 4]);
    assert_eq!(of(&hits, Kind::Text), [("SDA goes to the sensor", "I2C_SDA goes to the sensor")]);
    assert!(hits.iter().all(|h| h.trouble.is_none()), "{hits:?}");
    let nets: Vec<&Hit> = hits.iter().filter(|h| h.kind == Kind::Net).collect();
    change_design(&mut design, nets).unwrap();
    assert_eq!((size(&design, "/SDA"), size(&design, "/I2C_SDA")), (None, Some(2)));
    // The words of the text were not asked for. One undo takes all back.
    assert_eq!(in_design(&design, &wish("SDA goes", "x")).len(), 1);
    design.undo();
    assert_eq!(size(&design, "/SDA"), Some(2));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn it_tells_what_would_be_joined_or_taken() {
    let (design, dir) = design("trouble");
    let hits = in_design(&design, &wish("SCL", "SDA"));
    assert_eq!(hits.iter().map(|h| h.trouble).collect::<Vec<_>>(), [Some(Trouble::Joins)]);
    let hits = in_design(&design, &wish("R1", "R2"));
    assert_eq!(hits.iter().map(|h| h.trouble).collect::<Vec<_>>(), [Some(Trouble::Taken)]);
    let hits = in_design(&design, &wish("SCL", ""));
    assert_eq!(hits[0].trouble, Some(Trouble::Empty));
    // Two names at once that change places are no trouble, but two that become one are.
    let hits = in_design(&design, &Wish { case: true, ..wish("R", "C") });
    assert_eq!(of(&hits, Kind::Name), [("R1", "C1"), ("R2", "C2"), ("R3", "C3")]);
    assert!(hits.iter().all(|h| h.trouble.is_none()));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn footprints_and_names_change_too() {
    let (mut design, dir) = design("fields");
    let hits = in_design(&design, &wish("R_0402_1005", "R_0603_1608"));
    assert_eq!(of(&hits, Kind::Field).len(), 3);
    assert_eq!(hits[0].of, "R1 Footprint");
    change_design(&mut design, &hits).unwrap();
    let hits = in_design(&design, &Wish { whole: true, ..wish("R3", "R30") });
    change_design(&mut design, &hits).unwrap();
    let names: Vec<&str> = design.parts.iter().map(|p| &*p.reference).collect();
    assert_eq!(names, ["R1", "R2", "R30"]);
    assert_eq!(in_design(&design, &wish("0603", "x")).len(), 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn capital_letters_and_whole_words() {
    let one = |w: Wish, s: &str| w.replaced(s);
    assert_eq!(one(wish("vcc", "VDD"), "VCC and Vcc").as_deref(), Some("VDD and VDD"));
    assert_eq!(one(Wish { case: true, ..wish("vcc", "VDD") }, "VCC"), None);
    assert_eq!(one(Wish { whole: true, ..wish("vcc", "VDD") }, "VCC1"), None);
    assert_eq!(one(wish("", "x"), "VCC"), None);
}

#[test]
fn a_board_alone_has_its_parts_too() {
    let text = r#"(kicad_pcb (version 20240108) (generator "test") (layers (0 "F.Cu" signal) (37 "F.SilkS" user))
  (footprint "R" (layer "F.Cu") (at 10 10) (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "10k" (at 0 3) (layer "F.SilkS")))
  (gr_text "Rev 1" (at 5 5) (layer "F.SilkS") (uuid "t")))"#;
    let mut board = Board::parse(text).unwrap();
    assert_eq!(in_board(&board, &wish("10k", "12k"), false).len(), 0);
    assert_eq!(in_board(&board, &wish("10k", "12k"), true).len(), 1);
    let hits = in_board(&board, &wish("rev 1", "Rev 2"), false);
    let new = board_texts(&hits);
    board.edit("x", |e| new.iter().try_for_each(|(n, t)| e.set_text(*n, t))).unwrap();
    assert_eq!(board.texts[0].text, "Rev 2");
}
