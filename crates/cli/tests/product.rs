//! Two small boards and the command `ecad product`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A board with one plug of four pins on these nets.
fn board(path: &Path, nets: [&str; 4]) {
    let names: String = nets.iter().enumerate().map(|(i, n)| format!("(net {} \"{n}\")", i + 1)).collect();
    let pads: String = nets
        .iter()
        .enumerate()
        .map(|(i, n)| format!("(pad \"{0}\" thru_hole circle (at {1} 0) (size 1.2 1.2) (drill 0.75) (layers \"*.Cu\" \"*.Mask\") (net {0} \"{n}\"))", i + 1, 2 * i))
        .collect();
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6)) (paper \"A4\")
        (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user) (3 \"B.Mask\" user) (25 \"Edge.Cuts\" user))
        (net 0 \"\") {names}
        (footprint \"Connector_JST:JST_PH_B4B-PH-K_1x04_P2.00mm_Vertical\" (layer \"F.Cu\") (at 10 10)
          (property \"Reference\" \"J1\" (at 0 0 0) (layer \"F.Cu\")) (property \"Value\" \"Plug\" (at 0 0 0) (layer \"F.Cu\")) {pads})
        (gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\")))"
    );
    std::fs::write(path, text).unwrap();
}

fn ecad(words: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_ecad")).arg("product").args(words).output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("ecad-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn from_two_boards_to_a_cable() {
    let folder = folder("product");
    let at = |name: &str| folder.join(name).to_string_lossy().into_owned();
    board(&folder.join("main.kicad_pcb"), ["GND", "+3V3", "SDA", "SCL"]);
    board(&folder.join("eye.kicad_pcb"), ["GND", "+3V3", "SDA", "SCL"]);
    board(&folder.join("fan.kicad_pcb"), ["+3V3", "GND", "SCL", "SDA"]);
    let file = at("robot.ecad_product");
    let (is_fine, says) = ecad(&[&file, "new", &at("main.kicad_pro"), &at("eye.kicad_pro")]);
    assert!(is_fine && says.contains("joined main.J1 – eye.J1  cable of 200 mm"), "{says}");
    let (is_fine, says) = ecad(&[&file]);
    assert!(is_fine && says.contains("nothing wrong between the boards"), "{says}");
    // The other board has its pins in another order: that is told, and the cable puts it right.
    assert!(ecad(&[&file, "add", &at("fan.kicad_pro"), "--name", "Fan"]).0);
    let (_, says) = ecad(&[&file, "join", "main.J1", "Fan.J1", "--cable", "300"]);
    assert!(says.contains("wrong:"), "{says}");
    let (is_fine, says) = ecad(&[&file, "--json"]);
    assert!(!is_fine && says.contains("\"can_fix\":true"), "{says}");
    let (_, says) = ecad(&[&file, "fix"]);
    assert!(says.contains("crossed the wires"), "{says}");
    let (is_fine, says) = ecad(&[&file]);
    assert!(is_fine && !says.contains("wrong:"), "{says}");
    let (_, says) = ecad(&[&file, "pins", "Fan.J1"]);
    assert!(says.contains("PHR-4") && says.contains("SPH-002T-P0.5S"), "{says}");
    let (_, says) = ecad(&[&file, "follow", "SDA"]);
    assert!(says.contains("SDA of main") && says.contains("SDA of Fan"), "{says}");
    // A note can be said to be fine.
    let (_, says) = ecad(&[&file, "accept", "1"]);
    assert!(says.contains("eye is not connected"), "{says}");
    assert!(ecad(&[&file]).1.contains("1 said to be fine"));
    let (_, says) = ecad(&[&file, "make", &at("out")]);
    assert!(says.contains("wrote"), "{says}");
    for made in ["out/parts.csv", "out/cables.csv", "out/cable-parts.csv", "out/main", "out/Fan"] {
        assert!(folder.join(made).exists(), "{made}");
    }
    // All of them in space: beside each other by themselves, and in each other if somebody says so.
    let (is_fine, says) = ecad(&[&file, "together"]);
    assert!(is_fine && says.contains("nothing is in the way"), "{says}");
    assert!(ecad(&[&file, "put", "main", "0,0,0"]).0 && ecad(&[&file, "put", "Fan", "5,0,1", "--turn", "90"]).0);
    let (is_fine, says) = ecad(&[&file, "together"]);
    assert!(!is_fine && says.contains("in the same place"), "{says}");
    assert!(ecad(&[&file, "put", "Fan", "free"]).0 && !ecad(&[&file, "put", "Fan", "5,0"]).0);
    let (_, says) = ecad(&[&file, "step", &at("robot.step")]);
    assert!(says.contains("3 boards") && says.contains("1 cables"), "{says}");
    assert!(folder.join("robot.step").exists());
    assert!(!ecad(&[&file, "join", "main.J9", "Fan.J1"]).0);
    assert!(!ecad(&[&at("main.kicad_pcb")]).0);
    // A new board for the plug that is free now.
    assert!(!ecad(&[&file, "begin", "tail", "main.J1"]).0, "it is joined already");
    let (is_fine, says) = ecad(&[&file, "begin", "tail", "eye.J1"]);
    assert!(is_fine && folder.join("tail/tail.kicad_sch").exists(), "{says}");
    let (_, says) = ecad(&[&file, "pins", "tail.J1"]);
    assert!(says.contains("SDA"), "{says}");
    assert!(ecad(&[&file, "cut", "Fan.J1"]).0 && ecad(&[&file, "remove", "Fan"]).0);
    std::fs::remove_dir_all(&folder).unwrap();
}
