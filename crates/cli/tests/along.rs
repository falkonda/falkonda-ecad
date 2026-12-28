//! Lays tracks along a rough line from the command line.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two parts with six pads each, of which the first is ground.
fn board() -> String {
    let pads: String = (0..6)
        .map(|i| {
            let net = if i == 0 { "GND".to_owned() } else { format!("D{i}") };
            format!(r#"(pad "{}" smd rect (at 0 {i}) (size 1.5 0.5) (layers "F.Cu") (net "{net}"))"#, i + 1)
        })
        .collect();
    let part = |name: &str, x: i32| {
        format!(r#"(footprint "S" (layer "F.Cu") (at {x} 15) (property "Reference" "{name}" (at 0 -2) (layer "F.SilkS")) {pads})"#)
    };
    format!(
        r#"(kicad_pcb (version 20260710) (generator "x")
        (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (5 "F.SilkS" user))
        (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
        {} {})"#,
        part("U1", 10),
        part("J1", 50)
    )
}

fn along(board: &Path, words: &[&str]) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ecad"));
    let out = command.arg("along").arg(board).args(words).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[test]
fn a_bus_goes_along_a_line() {
    let folder = Folder(std::env::temp_dir().join(format!("ecad-cli-along-{}", std::process::id())));
    std::fs::create_dir_all(&folder.0).unwrap();
    let file = folder.0.join("board.kicad_pcb");
    std::fs::write(&file, board()).unwrap();
    let read = || ecad_board::Board::open(&file).unwrap();

    for (words, says) in [
        (&["U1"][..], "where the line starts and ends"),
        (&["U1", "U7"], "no part U7"),
        (&["U1", "30,5"], "end at another part"),
        (&["U1", "20,5", "U1"], "another part"),
        (&["10,1", "20,1"], "start at a part or a pad"),
        (&["U1.2", "J1", "--far"], "what is --far"),
    ] {
        let (is_done, said) = along(&file, words);
        assert!(!is_done && said.contains(says), "{words:?}: {said}");
    }
    // Only one pad.
    let (is_done, said) = along(&file, &["U1.2", "20,5", "J1", "--try"]);
    assert!(is_done && said.contains("1 of 1 tracks laid along the line: D1"), "{said}");
    assert!(read().tracks.is_empty());

    // All of them, over the back in the middle.
    let (is_done, said) = along(&file, &["U1", "20,5", "via", "40,5", "via", "J1"]);
    assert!(is_done && said.contains("5 of 5 tracks") && said.contains("wrote"), "{said}");
    assert!(said.contains("left out") && said.contains("GND"), "{said}");
    let after = read();
    assert_eq!(after.vias.len(), 10);
    let top = after.tracks.iter().map(|t| t.start.y.min(t.end.y)).min().unwrap();
    assert!(top < 8_000_000, "{top}");
    let found = ecad_drc::check(after, true).findings;
    let bad = [ecad_drc::Kind::Clearance, ecad_drc::Kind::ShortingItems, ecad_drc::Kind::HoleClearance, ecad_drc::Kind::TracksCrossing];
    assert!(found.iter().all(|f| !bad.contains(&f.kind)), "{found:?}");
}
