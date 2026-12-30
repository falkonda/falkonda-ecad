//! Sizes, notes and keep-out areas that are written on a board.

use ecad_board::{Board, DimensionKind, Layer};
use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20260710) (generator "x")
(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (17 "Dwgs.User" user) (25 "Edge.Cuts" user))
(footprint "H" (layer "F.Cu") (uuid "h") (at 5 25)
  (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask") (uuid "p")))
(gr_rect (start 0 0) (end 50 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "d")))"#;

#[test]
fn a_board_gets_its_sizes_and_areas_to_keep_free() {
    let at = std::env::temp_dir().join(format!("ecad-sizes-{}", std::process::id()));
    std::fs::create_dir_all(&at).unwrap();
    let file = at.join("a.kicad_pcb");
    std::fs::write(&file, BOARD).unwrap();
    let ecad = |words: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ecad"));
        let out = command.arg(words[0]).arg(&file).args(&words[1..]).output().unwrap();
        let said = [out.stdout, out.stderr].map(|w| String::from_utf8(w).unwrap()).concat();
        (out.status.success(), said)
    };
    let read = || Board::open(&file).unwrap();

    // Width, height, and the hole from the lower left corner. Once is enough.
    let (done, said) = ecad(&["measure"]);
    assert!(done && ["50 mm", "30 mm", "5 mm"].iter().all(|s| said.lines().any(|l| l == *s)), "{said}");
    assert_eq!(read().dimensions.len(), 4);
    assert!(ecad(&["measure"]).1.contains("already"));
    assert_eq!(read().dimensions.len(), 4);

    let (done, said) = ecad(&["measure", "--note", "5,25", "20,20", "M3", "--units", "inch"]);
    assert!(done, "{said}");
    let note = read().dimensions.pop().unwrap();
    assert!(matches!(note.kind, DimensionKind::Leader { .. }));
    assert_eq!(note.format.instead.as_deref(), Some("M3"));

    let (done, said) = ecad(&["keep-out", "10,10", "20,20", "--no", "tracks,parts", "--layer", "B.Cu"]);
    assert!(done, "{said}");
    let area = read().zones.pop().unwrap();
    let no = area.keepout.unwrap();
    assert_eq!([no.tracks, no.vias, no.copper, no.pads, no.footprints], [true, false, false, false, true]);
    assert!(area.layers.iter().eq([Layer::B_CU]));
    assert!(ecad(&["keep-out"]).1.contains("tracks, parts"));
    assert!(!ecad(&["keep-out", "10,10", "20,20", "--no", "fun"]).0);
    let _ = std::fs::remove_dir_all(&at);
}
