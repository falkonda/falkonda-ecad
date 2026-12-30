//! The table of a schematic with a sheet below.

use ecad_schematic::Design;
use ecad_table::{Change, FITTED, Table, apply, check, groups, short};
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
    let dir = std::env::temp_dir().join(format!("ecad-table-{name}-{}", std::process::id()));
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

fn table(design: &Design, together: bool) -> Table {
    ecad_table::table(design, &groups(design, together))
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|n| (*n).to_owned()).collect()
}

fn change(all: &[&str], column: &str, text: &str) -> Change {
    Change { names: names(all), column: column.to_owned(), text: text.to_owned() }
}

#[test]
fn parts_that_are_alike_share_a_line_and_change_together() {
    let (mut design, dir) = design("together");
    let t = table(&design, true);
    assert_eq!(t.columns, ["Value", "Footprint", FITTED]);
    assert_eq!(t.rows.len(), 1);
    assert_eq!(t.rows[0].names, names(&["R1", "R2", "R3"]));
    assert_eq!(t.rows[0].cells[0].as_deref(), Some("10k"));
    let all = [
        change(&["R1", "R3", "R9"], "Value", "12k"),
        change(&["R2"], "Value", "10k"),
        change(&["R3"], "MPN", "RC0402"),
        change(&["R2"], FITTED, "no"),
    ];
    let checked = check(&design, &all);
    assert_eq!(checked.unknown, ["R9"]);
    assert!(checked.clash.is_empty());
    let new = checked.changes;
    let two = check(&design, &[change(&["R1"], "Value", "1k"), change(&["R1"], "Value", "2k")]);
    assert_eq!(two.clash, ["R1"]);
    assert_eq!(new.len(), 3);
    apply(&mut design, &new).unwrap();
    let t = table(&design, true);
    assert_eq!(t.columns, ["Value", "Footprint", FITTED, "MPN"]);
    assert_eq!(t.rows.iter().map(|r| short(&r.names)).collect::<Vec<_>>(), ["R1, R3", "R2"]);
    // Only one of the two has a number.
    assert_eq!(t.rows[0].cells[3], None);
    assert_eq!(t.rows[1].cells[2].as_deref(), Some("no"));
    // Without its text the field goes away again.
    apply(&mut design, &[change(&["R3"], "MPN", "")]).unwrap();
    assert_eq!(table(&design, true).columns.len(), 3);
    design.undo();
    design.undo();
    assert_eq!(table(&design, true).rows.len(), 1);
    assert_eq!(table(&design, false).rows.len(), 3);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn names_in_a_row_are_said_short() {
    assert_eq!(short(&names(&["R1", "R2", "R3", "R4", "R7", "R9", "R10"])), "R1 to R4, R7, R9, R10");
    assert_eq!(short(&names(&["J1", "JP2", "X?"])), "J1, JP2, X?");
}
