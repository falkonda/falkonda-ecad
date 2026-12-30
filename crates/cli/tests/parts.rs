//! Adds, makes and finds parts from the command line.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What `ecad parts` prints, and what it says beside that.
fn parts(home: &Path, words: &[&str]) -> (bool, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ecad"));
    command.arg("parts").args(words).current_dir(home);
    // Where own parts are kept on each system.
    command.env("HOME", home).env("XDG_DATA_HOME", home).env("APPDATA", home);
    let out = command.output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.success(), text(&out.stdout), text(&out.stderr))
}

#[test]
fn a_part_from_a_datasheet_is_found_again() {
    let home = std::env::temp_dir().join(format!("ecad-cli-parts-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = Folder(home);
    let home = home.0.as_path();
    let table = "Pin\tName\tType\n1\tVIN\tP\n2\tGND\tP\n3\tFLUX\tI\n4\tOUT\tO\nEP\tGND\tP\n";
    std::fs::write(home.join("pins.txt"), table).unwrap();
    let made = [
        "make",
        "ZQX4711",
        "--pins",
        "pins.txt",
        "--description",
        "Flux gate",
        "--package",
        "WSON",
        "pins=4",
        "body=2x2",
        "lead=0.3",
        "width=0.25",
        "pitch=0.65",
        "pad=1x1.2",
        "height=0.8",
    ];
    let (ok, out, err) = parts(home, &made);
    assert!(ok && err.is_empty(), "{err}");
    assert!(out.starts_with("My_Parts:ZQX4711  with My_Parts:WSON-4-1EP_2x2mm"), "{out}");
    assert!(!out.contains("without"), "{out}");

    let (ok, out, _) = parts(home, &["find", "zqx4711"]);
    assert!(ok);
    assert_eq!(out, "My_Parts:ZQX4711\tFlux gate\n");
    // From inside the program.
    let (_, out, _) = parts(home, &["find", "ne555p"]);
    assert!(out.starts_with("Timer:NE555P\t"), "{out}");
    let (_, out, _) = parts(home, &["find", "--footprints", "soic-8_3.9x4.9"]);
    assert!(out.starts_with("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm\t"), "{out}");

    let (ok, _, err) = parts(home, &["make", "X", "--package", "QFN", "pins=50"]);
    assert!(!ok && err.starts_with("error: pins: Four equal sides"), "{err}");
    // Three pins, one of them alone at its side.
    let sizes = "pins=3 body=1.6x2.9 span=2.8 lead=0.3..0.6 width=0.3..0.5 pitch=0.95";
    let mut three = vec!["make", "X", "--package", "SOT-23"];
    three.extend(sizes.split(' '));
    let (ok, out, err) = parts(home, &three);
    assert!(ok && out.contains("SOT-23-3_1.6x2.9mm_P0.95mm"), "{out}{err}");
    let (ok, _, err) = parts(home, &["add", "pins.txt"]);
    assert!(!ok && err.contains("no part in it"), "{err}");
}

/// Plain parts get their order number in the schematic, a shop's file gives the prices, and what is at
/// home is not bought. No network is needed.
#[test]
fn what_to_buy_and_where() {
    let home = std::env::temp_dir().join(format!("ecad-cli-buy-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = Folder(home);
    let home = home.0.as_path();
    let one = |reference: &str, at: u32| {
        format!(
            r#"(symbol (lib_id "R") (at {at} 50 0) (unit 1) (in_bom yes) (on_board yes) (uuid "{reference}")
            (property "Reference" "{reference}" (at 0 0 0)) (property "Value" "4k7" (at 0 0 0))
            (property "Footprint" "Resistor_SMD:R_0603_1608Metric" (at 0 0 0))
            (instances (project "a" (path "/top" (reference "{reference}") (unit 1)))))"#
        )
    };
    let library = r#"(symbol "R" (in_bom yes) (on_board yes) (property "Reference" "R" (at 0 0 0))
        (symbol "R_1_1" (pin passive line (at 0 0 0) (length 2.54) (name "~") (number "1"))))"#;
    let page = format!(
        r#"(kicad_sch (version 20250114) (uuid "top") (paper "A4") (lib_symbols {library}) {} {})"#,
        one("R1", 50),
        one("R2", 70)
    );
    std::fs::write(home.join("a.kicad_sch"), page).unwrap();
    let list = "Manufacturer Part Number,Mouser Part Number,Availability,Unit Price (USD)\n\
        RC0603FR-074K7L,603-RC0603FR-074K7L,5000 In Stock,0.1\n";
    std::fs::write(home.join("mouser.csv"), list).unwrap();

    let (ok, out, err) = parts(home, &["buy", "a.kicad_sch"]);
    assert!(!ok && out.contains("RC0603FR-074K7L fits"), "{out}{err}");
    let words = ["buy", "a.kicad_sch", "--fill", "--boards", "10", "--prices", "mouser.csv", "--list", "o.csv"];
    let (ok, out, err) = parts(home, &words);
    assert!(ok, "{out}{err}");
    assert!(out.contains("20 at Mouser (603-RC0603FR-074K7L), 0.1") && out.contains("Mouser: 2"), "{out}");
    let page = std::fs::read_to_string(home.join("a.kicad_sch")).unwrap();
    assert_eq!(page.matches("RC0603FR-074K7L").count(), 2);
    assert!(std::fs::read_to_string(home.join("o.csv")).unwrap().contains("20"));

    parts(home, &["have", "RC0603FR-074K7L", "15"]);
    let (_, out, _) = parts(home, &["buy", "a.kicad_sch", "--boards", "10"]);
    assert!(out.contains("at home: 15") && out.contains("5 at Mouser"), "{out}");
    let (ok, _, err) = parts(home, &["buy", "a.kicad_sch", "--ask"]);
    assert!(!ok && err.contains("no account"), "{err}");
}

/// The command says what is worse, and puts another part into the schematic.
#[test]
fn another_part_in_its_place() {
    let home = std::env::temp_dir().join(format!("ecad-cli-instead-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = Folder(home);
    let home = home.0.as_path();
    let (ok, out, err) = parts(home, &["instead", "AMS1117-3.3"]);
    assert!(ok, "{err}");
    assert!(out.contains("TLV1117-33") && out.contains("worse: 800 mA instead of 1 A"), "{out}");
    assert!(out.contains("Compare in the data sheets"), "{out}");
    let (ok, _, err) = parts(home, &["instead", "AMS1117-3.3", "--take", "AP1117-33"]);
    assert!(!ok && err.contains("name it"), "{err}");

    let field = |name: &str, value: &str| format!("(property \"{name}\" \"{value}\" (at 0 0 0))");
    let fields = [
        field("Reference", "U1"),
        field("Value", "AMS1117-3.3"),
        field("Footprint", "Package_TO_SOT_SMD:SOT-223-3_TabPin2"),
        field("MPN", "AMS1117-3.3"),
    ];
    let pin = |kind: &str, name: &str, number: u32| {
        format!("(pin {kind} line (at {} 0 0) (length 2.54) (name \"{name}\") (number \"{number}\"))", number * 10)
    };
    let pins = [pin("power_in", "GND", 1), pin("power_out", "VO", 2), pin("power_in", "VI", 3)].concat();
    let page = format!(
        r#"(kicad_sch (version 20250114) (uuid "top") (paper "A4")
        (lib_symbols (symbol "X" (in_bom yes) (on_board yes) (property "Reference" "U" (at 0 0 0)) (symbol "X_1_1" {pins})))
        (symbol (lib_id "X") (at 50 50 0) (unit 1) (in_bom yes) (on_board yes) (uuid "u") {}
        (instances (project "a" (path "/top" (reference "U1") (unit 1))))))"#,
        fields.concat()
    );
    std::fs::write(home.join("a.kicad_sch"), page).unwrap();
    let (ok, out, err) = parts(home, &["instead", "a.kicad_sch", "U1", "--take", "AP1117-33"]);
    assert!(ok && out.contains("U1 is AP1117-33 now"), "{out}{err}");
    let page = std::fs::read_to_string(home.join("a.kicad_sch")).unwrap();
    assert!(page.contains("\"Value\" \"AP1117-33\"") && !page.contains("MPN"), "{page}");
    // Its pins are drawn elsewhere, so the drawing stays, and the wires with it.
    assert!(page.contains("(lib_id \"X\")"), "{page}");
}

#[test]
fn a_symbol_changed_by_hand() {
    let home = std::env::temp_dir().join(format!("ecad-cli-edit-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = Folder(home);
    let home = home.0.as_path();
    let (ok, out, err) = parts(home, &["edit", "Regulator_Linear:AP2112K-3.3", "--pin", "3", "--name", "ON"]);
    assert!(ok, "{err}");
    assert!(out.contains("My_Parts:AP2112K-3.3"), "{out}");
    let (ok, out, err) = parts(home, &["edit", "My_Parts:AP2112K-3.3"]);
    assert!(ok, "{err}");
    let line = out.lines().find(|l| l.starts_with("3\t")).unwrap();
    assert!(line.contains("ON") && !line.contains("EN"), "{out}");
    // A number that is taken changes nothing.
    let (ok, _, err) = parts(home, &["edit", "My_Parts:AP2112K-3.3", "--pin", "3", "--number", "1"]);
    assert!(!ok && err.contains("Pin 1 is there already"), "{err}");
}

#[test]
fn a_footprint_drawn_by_hand() {
    let home = std::env::temp_dir().join(format!("ecad-cli-pads-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let home = Folder(home);
    let home = home.0.as_path();
    let row = "pads Hand8 --new --add-pad --size 1.5 0.6 --at -2.7 -1.905 --copies 3 0 1.27 --room";
    let (ok, out, err) = parts(home, &row.split(' ').collect::<Vec<_>>());
    assert!(ok && out.contains("My_Parts:Hand8"), "{out}{err}");
    let (ok, out, err) = parts(home, &["pads", "My_Parts:Hand8"]);
    assert!(ok, "{err}");
    let last = out.lines().find(|l| l.starts_with("4\t")).unwrap();
    assert!(last.contains("-2.7") && last.contains("1.905"), "{out}");

    // One of the library is copied, and what was not named stays.
    let one = "pads Package_SO:SOIC-8_3.9x4.9mm_P1.27mm --pad 1 --size 2.2 0.6 --rename Wide8";
    let (ok, out, err) = parts(home, &one.split(' ').collect::<Vec<_>>());
    assert!(ok && out.contains("My_Parts:Wide8"), "{out}{err}");
    let (_, out, _) = parts(home, &["pads", "My_Parts:Wide8"]);
    let size = |n: &str| out.lines().find(|l| l.starts_with(&format!("{n}\t"))).unwrap().contains("2.2");
    assert_eq!([size("1"), size("2")], [true, false], "{out}");

    // A pad that isn't there changes nothing.
    let (ok, _, err) = parts(home, &["pads", "My_Parts:Wide8", "--pad", "99", "--size", "1", "1"]);
    assert!(!ok && err.contains("99"), "{err}");
}
