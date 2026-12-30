//! A board that bends, made with the command `ecad flex`.

use std::path::Path;
use std::process::Command;

fn ecad(words: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_ecad")).args(words).output().unwrap();
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
}

/// Two ends of 20 × 20 mm with a neck of 20 × 10 mm between, and a plug on each.
fn board(path: &Path, inner: &str) {
    let part = |name: &str, x: u32| {
        let pad = |n: u32| {
            format!("(pad \"{n}\" smd rect (at 0 {}) (size 1.5 0.6) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\") (net {n} \"N{n}\"))", n * 2 - 5)
        };
        let pads: String = (1..=4).map(pad).collect();
        format!(
            "(footprint \"a:plug\" (layer \"F.Cu\") (at {x} 10) (attr smd) (property \"Reference\" \"{name}\" (at 0 -5 0) (layer \"F.SilkS\")) \
             (fp_rect (start -1.5 -4) (end 1.5 4) (stroke (width 0.05) (type solid)) (fill no) (layer \"F.CrtYd\")) {pads})"
        )
    };
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\") \
         (layers (0 \"F.Cu\" signal) {inner}(2 \"B.Cu\" signal) (13 \"F.Paste\" user) (15 \"B.Paste\" user) (5 \"F.SilkS\" user) (7 \"B.SilkS\" user) \
         (1 \"F.Mask\" user) (3 \"B.Mask\" user) (25 \"Edge.Cuts\" user) (31 \"F.CrtYd\" user) (29 \"B.CrtYd\" user)) \
         (setup (pad_to_mask_clearance 0)) (net 0 \"\") (net 1 \"N1\") (net 2 \"N2\") (net 3 \"N3\") (net 4 \"N4\") {}{} \
         (gr_poly (pts (xy 0 0) (xy 20 0) (xy 20 5) (xy 40 5) (xy 40 0) (xy 60 0) (xy 60 20) (xy 40 20) (xy 40 15) (xy 20 15) (xy 20 20) (xy 0 20)) \
         (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\")))",
        part("J1", 8),
        part("J2", 52)
    );
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_rigid_board_gets_a_neck_that_bends() {
    let folder = std::env::temp_dir().join(format!("ecad-flex-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("neck.kicad_pcb").to_string_lossy().into_owned();
    board(Path::new(&file), "(4 \"In1.Cu\" signal) (6 \"In2.Cu\" signal) ");
    let flex = |words: &[&str]| ecad(&[&["flex", &file], words].concat());
    assert!(flex(&[]).1.contains("This board is rigid"));
    let (is_fine, says) = flex(&["area", "20,0", "40,20"]);
    assert!(is_fine && says.contains("Flex 1\tIn1.Cu In2.Cu go on, 0.141 mm thick, good for bends of 1.5 mm and more"), "{says}");
    let (is_fine, says) = flex(&["bend", "30,10", "--down", "--radius", "0.5"]);
    assert!(is_fine && says.contains("Bend 1\t90° down, radius 0.5 mm") && says.contains("1 error: Bend 1 is too sharp"), "{says}");
    // It is told by the design rule check too, and counts there.
    let (is_fine, says) = ecad(&["drc", &file, "--no-schematic"]);
    assert!(!is_fine && says.contains("[bend_too_sharp]"), "{says}");
    let (is_fine, says) = flex(&["fix"]);
    assert!(is_fine && says.contains("Bend it wider") && says.contains("radius 1.5 mm, takes 2.47 mm of the board"), "{says}");
    let (is_fine, says) = flex(&["change", "bend 1", "--angle", "45", "--up"]);
    assert!(is_fine && says.contains("45° up, radius 1.5 mm"), "{says}");
    let (is_fine, says) = flex(&["--json"]);
    assert!(is_fine && says.contains("\"good_radius\": 1.5") && says.contains("\"findings\": []"), "{says}");
    // The autorouter goes through on the layers that are there, and keeps its vias away.
    let (_, says) = ecad(&["autoroute", &file]);
    let (is_fine, all) = ecad(&["drc", &file, "--no-schematic", "--errors"]);
    assert!(is_fine, "{says}{all}");
    assert!(flex(&[]).0);
    assert!(!flex(&["bend", "10,10"]).0, "that is rigid");
    assert!(!flex(&["remove", "Bend 7"]).0);
    let (is_fine, says) = flex(&["remove", "Bend 1"]);
    assert!(is_fine && !says.contains("Bend 1"), "{says}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_whole_board_of_film_gets_stiffeners() {
    let folder = std::env::temp_dir().join(format!("ecad-film-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("film.kicad_pcb").to_string_lossy().into_owned();
    board(Path::new(&file), "");
    let flex = |words: &[&str]| ecad(&[&["flex", &file], words].concat());
    let (is_fine, says) = flex(&["area", "20,0", "40,20"]);
    assert!(!is_fine && says.contains("give it four layers"), "{says}");
    let (is_fine, says) = flex(&["whole", "--thickness", "0.12"]);
    assert!(is_fine && says.contains("0.116 mm thick, 18 µm of copper") && says.contains("J1 and J2 are on film without a stiffener"), "{says}");
    let (is_fine, says) = flex(&["stiffener", "J1"]);
    assert!(is_fine && says.contains("Stiffener 1\tFR4 0.4 mm on the back") && says.contains("J2 is on film"), "{says}");
    let (is_fine, says) = flex(&["fix"]);
    assert!(is_fine && says.contains("Stiffener 2"), "{says}");
    let (is_fine, says) = flex(&["change", "Stiffener 2", "--of", "steel", "--thickness", "0.2"]);
    assert!(is_fine && says.contains("steel 0.2 mm"), "{says}");
    std::fs::remove_dir_all(folder).unwrap();
}
