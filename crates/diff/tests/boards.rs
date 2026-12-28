//! Changes that a person makes to a board and a schematic, and what is said about them.

use ecad_board::Board;
use ecad_diff::{Change, Did, State, between, boards, summary};
use std::path::{Path, PathBuf};
use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20260206) (generator "test") (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user)) (setup)
  (gr_rect (start 100 100) (end 150 130) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "e1"))
  (gr_text "v1" (at 120 128 0) (layer "F.SilkS") (uuid "t1") (effects (font (size 1 1) (thickness 0.15))))
  (footprint "R:R_0402" (layer "F.Cu") (uuid "f1") (at 110 110)
    (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS")) (property "Value" "10k" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -0.5 0) (size 0.5 0.5) (layers "F.Cu") (net "SDA"))
    (pad "2" smd rect (at 0.5 0) (size 0.5 0.5) (layers "F.Cu") (net "GND")))
  (footprint "R:R_0402" (layer "F.Cu") (uuid "f2") (at 130 110)
    (property "Reference" "R2" (at 0 0 0) (layer "F.SilkS")) (property "Value" "10k" (at 0 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -0.5 0) (size 0.5 0.5) (layers "F.Cu") (net "SDA"))
    (pad "2" smd rect (at 0.5 0) (size 0.5 0.5) (layers "F.Cu") (net "GND")))
  (segment (start 110.5 110) (end 129.5 110) (width 0.2) (layer "F.Cu") (net "SDA") (uuid "s1"))
  (via (at 120 115) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "GND") (uuid "v1")))"#;

fn said(old: &str, new: &str) -> Vec<String> {
    let all = boards(&Board::parse(old).unwrap(), &Board::parse(new).unwrap());
    all.iter().map(|c: &Change| format!("{}: {}: {}", c.kind.name(), c.name, c.words)).collect()
}

#[test]
fn the_same_board_has_no_difference() {
    let none: [&str; 0] = [];
    assert_eq!(said(BOARD, BOARD), none);
    // New ids, as after importing it once more, and a track in two pieces.
    let mut again = BOARD.replace("(uuid \"f", "(uuid \"g").replace("(uuid \"t", "(uuid \"u").replace("(uuid \"s", "(uuid \"r");
    let two = r#"(segment (start 110.5 110) (end 118 110) (width 0.2) (layer "F.Cu") (net "SDA") (uuid "x1"))
  (segment (start 129.5 110) (end 118 110) (width 0.2) (layer "F.Cu") (net "SDA") (uuid "x2"))"#;
    let start = again.find("(segment").unwrap();
    let end = start + again[start..].find('\n').unwrap();
    again.replace_range(start..end, two);
    assert_eq!(said(BOARD, &again), none);
}

#[test]
fn each_change_is_said_in_words() {
    let new = BOARD
        .replacen("\"10k\"", "\"4k7\"", 1)
        .replace("(at 130 110)", "(at 133 114 90)")
        .replace("(end 150 130)", "(end 140 130)")
        .replace("\"v1\" (at", "\"v2\" (at")
        .replace("(width 0.2)", "(width 0.3)");
    assert_eq!(
        said(BOARD, &new),
        [
            "Parts: R1: Value 10k → 4k7",
            "Parts: R2: Moved by 5 mm. Turned by 90° counter-clockwise",
            "Tracks: SDA: Width 0.2 → 0.3 mm",
            "Edge of the board: Edge: 50 × 30 mm → 40 × 30 mm",
            "Texts and drawings: “v2”: Was “v1”",
        ]
    );
}

#[test]
fn a_net_with_another_name_is_one_change() {
    assert_eq!(said(BOARD, &BOARD.replace("\"SDA\"", "\"DATA\"")), ["Connections: DATA: Was called SDA"]);
    let end = BOARD.rfind("(net \"SDA\")").unwrap();
    let pad = BOARD[..end].rfind("(net \"SDA\")").unwrap();
    let mut open = BOARD.to_owned();
    open.replace_range(pad..pad + 11, "");
    assert_eq!(said(BOARD, &open), ["Connections: R2.1: Open now, was on SDA"]);
}

#[test]
fn what_came_and_went() {
    let start = BOARD.find("  (footprint \"R:R_0402\" (layer \"F.Cu\") (uuid \"f2\")").unwrap();
    let end = BOARD.find("  (segment").unwrap();
    let mut less = BOARD.to_owned();
    less.replace_range(start..end, "");
    let all = boards(&Board::parse(BOARD).unwrap(), &Board::parse(less.as_str()).unwrap());
    assert_eq!((all.len(), all[0].did, all[0].name.as_str()), (1, Did::Removed, "R2"));
    assert_eq!((all[0].old.len(), all[0].new.len()), (1, 0));
    assert_eq!(summary(&all), "1 part");
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ecad-diff-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_commit_of_git_can_be_compared() {
    let dir = folder("git");
    let git = |words: &[&str]| {
        let own = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
        let done = Command::new("git").arg("-C").arg(&dir).args(own).args(words).output();
        done.is_ok_and(|d| d.status.success())
    };
    if !git(&["init", "-q"]) {
        // There is no git here.
        return;
    }
    let file = dir.join("a.kicad_pcb");
    let project = |gap: &str| format!(r#"{{"net_settings": {{"classes": [{{"name": "Default", "clearance": {gap}}}]}}}}"#);
    std::fs::write(&file, BOARD).unwrap();
    std::fs::write(dir.join("a.kicad_pro"), project("0.2")).unwrap();
    assert!(git(&["add", "."]) && git(&["commit", "-q", "-m", "First"]));
    std::fs::write(&file, BOARD.replacen("\"10k\"", "\"4k7\"", 1)).unwrap();
    std::fs::write(dir.join("a.kicad_pro"), project("0.15")).unwrap();
    let all = between(&State::of_git(&file, "HEAD").unwrap(), &State::open(&file).unwrap()).unwrap();
    let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["R1", "Net class Default"]);
    let known = ecad_diff::commits(&file, 5);
    assert_eq!((known.len(), known[0].title.as_str()), (1, "First"));
    assert!(State::of_git(&file, "--output=x").is_err());
    assert!(State::of_git(Path::new(&dir.join("b.kicad_pcb")), "HEAD").is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_name_that_was_moved_is_told() {
    let new = BOARD.replacen("\"R1\" (at 0 0 0)", "\"R1\" (at 0 -1.5 0)", 1);
    assert_eq!(said(BOARD, &new), ["Parts: R1: Its printed name is at another place"]);
}
