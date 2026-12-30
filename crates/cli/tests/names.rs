//! Which names are printed on a board, and that a person can say so for one part.

use ecad_board::Board;
use std::process::Command;

fn part(name: &str, lib: &str, at: &str, half: f64) -> String {
    format!(
        r#"(footprint "{lib}" (layer "F.Cu") (uuid "{name}") (at {at}) (attr smd)
  (property "Reference" "{name}" (at 0 -2 0) (layer "F.SilkS") (uuid "r{name}") (effects (font (size 1 1) (thickness 0.15))))
  (property "Value" "10k" (at 0 2 0) (layer "F.Fab") (uuid "v{name}") (effects (font (size 1 1) (thickness 0.15))))
  (fp_rect (start -{half} -0.7) (end {half} 0.7) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd") (uuid "c{name}"))
  (pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Mask") (uuid "a{name}"))
  (pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Mask") (uuid "b{name}")))"#
    )
}

#[test]
fn a_person_can_switch_every_name_on_and_off() {
    let at = std::env::temp_dir().join(format!("ecad-names-{}", std::process::id()));
    std::fs::create_dir_all(&at).unwrap();
    let file = at.join("a.kicad_pcb");
    // Eight rows of resistors without room for a name, and a plug at the side.
    let small = (0..64).map(|i| part(&format!("R{}", i + 1), "Resistor_SMD:R_0603", &format!("{} {}", 5 + i % 8 * 3, f64::from(5 + i / 8) * 1.45), 1.45));
    let all = small.chain([part("J1", "Connector_JST:JST_PH", "40 10", 1.45)]).collect::<String>();
    std::fs::write(&file, format!(
        r#"(kicad_pcb (version 20260710) (generator "x")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user) (31 "F.CrtYd" user) (35 "F.Fab" user))
(gr_rect (start 0 0) (end 50 25) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "e")) {all})"#
    )).unwrap();
    std::fs::write(file.with_extension("kicad_pro"), "{}").unwrap();
    let ecad = |words: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ecad")).arg("names").arg(&file).args(words).output().unwrap();
        let said = [out.stdout, out.stderr].map(|w| String::from_utf8(w).unwrap()).concat();
        assert!(out.status.success(), "{said}");
        said
    };
    let is_printed = |name: &str| {
        let board = Board::open(&file).unwrap();
        let f = board.footprint(name).unwrap();
        f.texts.iter().any(|t| t.text == name && t.visible && t.layer.name() == "F.SilkS")
    };

    // The small ones stay blank, the plug keeps its name.
    let said = ecad(&["print", "auto"]);
    assert!(said.contains("64 are left out"), "{said}");
    assert!(is_printed("J1") && !is_printed("R1") && !is_printed("R20"));
    // One of them is wanted, and stays when all are chosen again.
    ecad(&["R1", "always"]);
    ecad(&["J1", "never"]);
    assert!(is_printed("R1") && !is_printed("J1"));
    ecad(&["print"]);
    assert!(is_printed("R1") && !is_printed("J1") && !is_printed("R20"));
    // And back.
    ecad(&["J1", "auto"]);
    ecad(&["R1", "auto"]);
    ecad(&["print"]);
    assert!(is_printed("J1") && !is_printed("R1"));
    let _ = std::fs::remove_dir_all(&at);
}
