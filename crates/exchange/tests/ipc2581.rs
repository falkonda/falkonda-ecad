use ecad_board::Board;
use ecad_fab::{Job, Stamp};
use std::collections::HashSet;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "x") (general (thickness 1.6))
  (title_block (title "Lamp") (date "2026-01-02") (rev "B") (company "A & B"))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (3 "B.Mask" user) (1 "F.Mask" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "B")
  (gr_rect (start 100 50) (end 140 80) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
  (footprint "R:R" (layer "F.Cu") (at 110 60 30)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd roundrect (at -1 0 30) (size 1 1.4) (layers "F.Cu" "F.Mask") (roundrect_rratio 0.2)
      (chamfer_ratio 0.3) (chamfer top_left) (net 1 "A"))
    (pad "2" smd rect (at 1 0 30) (size 1 1.4) (layers "F.Cu" "F.Mask") (net 2 "B")))
  (footprint "R:R" (layer "B.Cu") (at 130 60 30)
    (property "Reference" "R2" (at 0 0) (layer "B.SilkS"))
    (pad "1" smd roundrect (at -1 0 30) (size 1 1.4) (layers "B.Cu" "B.Mask") (roundrect_rratio 0.2)
      (chamfer_ratio 0.3) (chamfer bottom_left) (net 1 "A"))
    (pad "2" smd rect (at 1 0 30) (size 1 1.4) (layers "B.Cu" "B.Mask") (net 2 "B")))
  (footprint "H:H" (layer "F.Cu") (at 120 70)
    (property "Reference" "H1" (at 0 0) (layer "F.SilkS"))
    (pad "1" thru_hole circle (at 0 0) (size 2.6 2.6) (drill 2.2) (layers "*.Cu" "*.Mask") (net 1 "A"))
    (pad "1" connect circle (at 0 0) (size 3.8 3.8) (layers "F.Cu" "F.Mask") (net 1 "A")))
  (segment (start 111 60) (end 125 60) (width 0.25) (layer "F.Cu") (net 2))
  (via (at 125 60) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2)))"#;

fn written(text: &str) -> String {
    let mut board = Board::parse(text).unwrap();
    ecad_connect::settle_nets(&mut board);
    let stamp = Stamp::now();
    let file = ecad_exchange::ipc2581(&Job { board: &board, name: "lamp", stamp: &stamp });
    assert_eq!(file.name, "lamp-ipc2581.xml");
    file.text
}

/// What this attribute says wherever such an element has it.
fn all<'a>(text: &'a str, element: &str, attribute: &str) -> Vec<&'a str> {
    let (open, key) = (format!("<{element} "), format!(" {attribute}=\""));
    let heads = text.split(open.as_str()).skip(1).map(|r| r.split('>').next().unwrap());
    // The space in front of the first attribute went with the name.
    let from = |head: &'a str| {
        let at = if head.starts_with(&key[1..]) { key.len() - 1 } else { head.find(&key)? + key.len() };
        head[at..].split('"').next()
    };
    heads.filter_map(from).collect()
}

/// The text of the element whose head holds this.
fn element<'a>(text: &'a str, name: &str, has: &str) -> &'a str {
    let (open, close) = (format!("<{name} "), format!("</{name}>"));
    let mut found = text.split(open.as_str()).skip(1).map(|r| r.split(close.as_str()).next().unwrap());
    found.find(|e| e.split('>').next().unwrap().contains(has)).unwrap()
}

#[test]
fn every_element_is_closed() {
    let text = written(BOARD);
    let mut open = Vec::new();
    for tag in text.split('<').skip(1) {
        let tag = tag.split('>').next().unwrap();
        if let Some(name) = tag.strip_prefix('/') {
            assert_eq!(open.pop(), Some(name));
        } else if !tag.starts_with('?') && !tag.ends_with('/') {
            open.push(tag.split_whitespace().next().unwrap());
        }
    }
    assert!(open.is_empty(), "{open:?}");
    assert!(!text.contains("A & B"));
}

#[test]
fn whatever_is_named_is_there() {
    let text = written(BOARD);
    let set = |e, a| all(&text, e, a).into_iter().collect::<HashSet<_>>();
    let (shapes, packages, parts) = (set("EntryStandard", "id"), set("Package", "name"), set("Component", "refDes"));
    assert_eq!(parts, HashSet::from(["R1", "R2", "H1"]));
    assert!(set("StandardPrimitiveRef", "id").is_subset(&shapes));
    assert!(set("Component", "packageRef").is_subset(&packages));
    assert!(set("PinRef", "componentRef").is_subset(&parts));
    assert!(set("LayerFeature", "layerRef").is_subset(&set("Layer", "name")));
    assert_eq!(set("PhyNet", "name"), HashSet::from(["A", "B"]));
}

#[test]
fn equal_parts_on_both_sides_have_one_package() {
    let text = written(BOARD);
    assert_eq!(all(&text, "Package", "name"), ["R", "H"]);
    let back = element(&text, "Component", "refDes=\"R2\"");
    assert!(back.contains("mirror=\"true\""), "{back}");
    assert!(!element(&text, "Component", "refDes=\"R1\"").contains("mirror=\"true\""));
}

#[test]
fn pads_on_one_another_are_one_pin_of_the_largest_shape() {
    let text = written(BOARD);
    let hole = element(&text, "Package", "name=\"H\"");
    assert_eq!(all(hole, "Pin", "number"), ["1"]);
    assert_eq!(all(hole, "Pin", "type"), ["THRU"]);
    let shape = all(hole, "StandardPrimitiveRef", "id")[0];
    let entry = element(&text, "EntryStandard", &format!("id=\"{shape}\""));
    assert_eq!(all(entry, "Circle", "diameter"), ["3.8"]);
}
