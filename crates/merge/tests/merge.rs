//! Two people change the same board, and both get what they did.

use ecad_merge::{Merged, Winner, merge};

const BASE: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
  (footprint "R:R" (layer "F.Cu") (uuid "f1") (at 10 10)
    (property "Reference" "R1" (at 0 0)) (property "Value" "10k" (at 0 0))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net "A")) (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net "B")))
  (footprint "R:R" (layer "F.Cu") (uuid "f2") (at 20 10)
    (property "Reference" "R2" (at 0 0)) (property "Value" "10k" (at 0 0)))
  (segment (start 11 10) (end 19 10) (width 0.2) (layer "F.Cu") (net "B") (uuid "s1"))
  (segment (start 0 0) (end 5 0) (width 0.2) (layer "F.Cu") (net "A") (uuid "s2"))
  (group "g" (uuid "g1") (members "f1" "f2")))"#;

fn board(mine: &str, theirs: &str) -> Merged {
    merge("a.kicad_pcb", BASE, mine, theirs, Winner::Mine).unwrap()
}

/// Without layout, to look for pieces.
fn flat(m: &Merged) -> String {
    m.text.split_whitespace().collect::<Vec<_>>().join(" ").replace(" )", ")")
}

fn clashes(m: &Merged) -> Vec<String> {
    m.clashes.iter().map(|c| format!("{}: {} or {}", c.what, c.mine, c.theirs)).collect()
}

#[test]
fn both_changes_to_the_same_part_are_there() {
    let mine = BASE.replacen("10k", "4k7", 1);
    let theirs = BASE.replace("(uuid \"f1\") (at 10 10)", "(uuid \"f1\") (at 12 13 90)");
    let m = board(&mine, &theirs);
    let text = flat(&m);
    assert!(text.contains("(at 12 13 90)") && text.contains("\"4k7\""), "{text}");
    assert!(m.clashes.is_empty() && m.is_mixed);
    // The same from the other side.
    let other = board(&theirs, &mine);
    assert_eq!(flat(&other), text);
}

#[test]
fn one_side_alone_is_taken_as_it_is() {
    let theirs = BASE.replacen("10k", "4k7", 1);
    assert_eq!(board(BASE, &theirs).text, theirs);
    assert_eq!(board(&theirs, BASE).text, theirs);
    assert!(!board(&theirs, &theirs).is_mixed);
}

#[test]
fn what_is_new_and_what_is_gone_on_each_side() {
    let new = r#"(segment (start 1 1) (end 2 2) (width 0.3) (layer "F.Cu") (net "A") (uuid "n1"))"#;
    let mine = BASE.replace("(segment (start 0 0) (end 5 0) (width 0.2) (layer \"F.Cu\") (net \"A\") (uuid \"s2\"))", "");
    let theirs = BASE.replace("(group", &format!("{new}\n(group")).replace("\"f1\" \"f2\")", "\"f1\" \"f2\" \"n1\")");
    let m = board(&mine, &theirs);
    let text = flat(&m);
    assert!(!text.contains("\"s2\"") && text.contains("\"n1\"") && text.contains("\"s1\""));
    assert!(text.contains("(members \"f1\" \"f2\" \"n1\")"), "{text}");
    assert!(m.clashes.is_empty());
}

#[test]
fn what_both_changed_is_told_and_one_wins() {
    let mine = BASE.replacen("10k", "4k7", 1).replace("(end 19 10)", "(end 18 10)");
    let theirs = BASE.replacen("10k", "22k", 1).replace("(start 11 10)", "(start 12 10)");
    let m = board(&mine, &theirs);
    assert_eq!(clashes(&m), ["R1: Value: 4k7 or 22k", "a track of B: changed or changed otherwise"]);
    assert!(flat(&m).contains("\"4k7\"") && flat(&m).contains("(start 11 10) (end 18 10)"));
    let m = merge("a.kicad_pcb", BASE, &mine, &theirs, Winner::Theirs).unwrap();
    assert!(flat(&m).contains("\"22k\"") && flat(&m).contains("(start 12 10) (end 19 10)"));
}

#[test]
fn a_part_that_one_took_out_and_the_other_changed() {
    let start = BASE.find("(footprint \"R:R\" (layer \"F.Cu\") (uuid \"f2\")").unwrap();
    let end = BASE.find("(segment").unwrap();
    let mut mine = BASE.to_owned();
    mine.replace_range(start..end, "");
    let theirs = BASE.replace("(at 20 10)", "(at 25 10)");
    let m = board(&mine, &theirs);
    assert_eq!(clashes(&m), ["R2: taken out or R:R"]);
    assert!(!flat(&m).contains("\"f2\") (at"));
    let other = board(&theirs, &mine);
    assert_eq!(clashes(&other), ["R2: R:R or taken out"]);
    assert!(flat(&other).contains("(at 25 10)"));
}

#[test]
fn a_name_given_twice_is_told() {
    let part = |id: &str| format!("(footprint \"C:C\" (layer \"F.Cu\") (uuid \"{id}\") (at 1 1) (property \"Reference\" \"C1\" (at 0 0)))\n(group");
    let m = board(&BASE.replace("(group", &part("m")), &BASE.replace("(group", &part("t")));
    assert_eq!(m.twice, ["C1"]);
    assert!(m.clashes.is_empty());
}

#[test]
fn nets_with_numbers_go_by_their_names() {
    let base = r#"(kicad_pcb (version 20240108) (net 0 "") (net 1 "A") (net 2 "B")
        (segment (start 0 0) (end 1 0) (width 0.2) (layer "F.Cu") (net 2) (uuid "s")))"#;
    let mine = base.replace("(net 2 \"B\")", "(net 2 \"NEW\") (net 3 \"B\")").replace("(net 2) (uuid", "(net 3) (uuid");
    let theirs = base.replace("(net 2 \"B\")", "(net 2 \"B\") (net 3 \"C\")").replace(
        "(uuid \"s\"))",
        "(uuid \"s\")) (via (at 0 0) (size 1) (drill 0.5) (layers \"F.Cu\" \"B.Cu\") (net 3) (uuid \"v\"))",
    );
    let m = merge("a.kicad_pcb", base, &mine, &theirs, Winner::Mine).unwrap();
    let text = flat(&m);
    assert!(m.clashes.is_empty(), "{:?}", m.clashes);
    assert!(text.contains("(net 4 \"C\")") && text.contains("(net 4) (uuid \"v\")") && text.contains("(net 3) (uuid \"s\")"), "{text}");
}

#[test]
fn projects_go_by_their_names() {
    let project = |gap: &str, class: &str| {
        format!(r#"{{"board": {{"rules": {{"min_clearance": {gap}}}}}, "net_settings": {{"classes": [{{"name": "Default", "clearance": 0.2}}{class}]}}}}"#)
    };
    let base = project("0.1", "");
    let mine = project("0.15", r#", {"name": "Motor", "clearance": 0.4}"#);
    let theirs = project("0.1", r#", {"name": "Fast", "clearance": 0.3}"#);
    let m = merge("a.kicad_pro", &base, &mine, &theirs, Winner::Mine).unwrap();
    assert!(["Default", "Motor", "Fast", "0.15"].iter().all(|w| m.text.contains(w)), "{}", m.text);
    assert!(m.clashes.is_empty());
    let m = merge("a.kicad_pro", &base, &mine, &project("0.12", ""), Winner::Mine).unwrap();
    assert_eq!(clashes(&m), ["board, rules, min clearance: 0.15 or 0.12"]);
}

#[test]
fn both_made_the_file() {
    let m = merge("a.kicad_pcb", "", BASE, &BASE.replacen("10k", "22k", 1), Winner::Mine).unwrap();
    assert_eq!(clashes(&m).len(), 1);
    assert!(merge("a.kicad_pcb", BASE, "(kicad_pcb", &BASE.replace("10k", "1"), Winner::Mine).is_err());
}

#[test]
fn parts_of_old_boards_have_their_names_too() {
    let base = BASE.replace("property \"Reference\"", "fp_text reference").replace("property \"Value\"", "fp_text value");
    let m = board(&base.replacen("10k", "4k7", 1), &base.replacen("10k", "22k", 1));
    let told: Vec<_> = m.clashes.iter().map(|c| c.what.as_str()).collect();
    assert_eq!(told, ["R1: Value"]);
}
