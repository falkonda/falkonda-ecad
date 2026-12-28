//! Changing footprints by hand.

use ecad_draft::{FootShape, FootprintDraft, PadChange, PadKind};
use ecad_geom::{Pt, pt};
use ecad_library::pack::of_kicad;

const MM: i32 = 1_000_000;
const EMPTY: &str = "(footprint \"New\" (layer \"F.Cu\") (property \"Reference\" \"REF**\" (at 0 -3) (layer \"F.SilkS\")))";

fn at(x: f64, y: f64) -> Pt {
    pt((x * f64::from(MM)) as i32, (y * f64::from(MM)) as i32)
}

fn row() -> FootprintDraft {
    let mut f = FootprintDraft::read(EMPTY).unwrap();
    let first = PadChange { size: Some(at(1.5, 0.6)), at: Some(at(-2.5, -1.905)), ..PadChange::default() };
    let first = f.add_pad(&first).unwrap();
    f.row(first, 3, at(0.0, 1.27)).unwrap();
    f
}

fn texts(f: &FootprintDraft) -> Vec<String> {
    f.mistakes().into_iter().map(|m| m.text).collect()
}

#[test]
fn a_row_of_pads_counts_on() {
    let mut f = row();
    let pads = f.pads();
    let numbers: Vec<&str> = pads.iter().map(|p| p.number.as_str()).collect();
    assert_eq!(numbers, ["1", "2", "3", "4"]);
    assert_eq!(pads[3].at, at(-2.5, 1.905));
    assert_eq!(pads[3].layers, ["F.Cu", "F.Mask", "F.Paste"]);
    let again = FootprintDraft::read(&f.draft.write()).unwrap();
    assert_eq!(again.pads().len(), 4);
    // A row is one step.
    f.draft.undo();
    assert_eq!(f.pads().len(), 1);
    f.draft.undo();
    assert!(!f.draft.is_changed());
}

#[test]
fn a_row_never_gives_a_number_twice() {
    let mut f = row();
    let first = f.pads()[0].node;
    assert_eq!(f.row(first, 2, at(1.0, 0.0)).unwrap_err().0, "Pad 2 is there already");
    assert_eq!(f.pads().len(), 4);
}

#[test]
fn from_one_side_to_a_hole_and_back() {
    let mut f = row();
    let pad = f.pads()[1].node;
    f.change(&[pad], &PadChange { kind: Some(PadKind::Through), ..PadChange::default() }).unwrap();
    let p = f.pads()[1].clone();
    assert_eq!((p.drill, p.layers), (Some(at(0.36, 0.36)), vec!["*.Cu".to_owned(), "*.Mask".to_owned()]));
    f.change(&[pad], &PadChange { drill: Some(at(0.4, 0.9)), size: Some(at(1.0, 1.5)), ..PadChange::default() }).unwrap();
    assert!(f.draft.write().contains("oval 0.4 0.9"));
    f.change(&[pad], &PadChange { kind: Some(PadKind::Surface), is_back: Some(true), ..PadChange::default() }).unwrap();
    let p = &f.pads()[1];
    assert!(p.drill.is_none() && p.is_back() && !f.draft.write().contains("drill"));
    // Pads on two sides can lie on each other.
    let other = f.pads()[0].at;
    f.change(&[pad], &PadChange { at: Some(other), ..PadChange::default() }).unwrap();
    assert!(!texts(&f).iter().any(|t| t.contains("touch")));
}

#[test]
fn a_hole_keeps_how_far_its_copper_is_off() {
    let text = r#"(footprint "A" (pad "1" thru_hole rect (at 0 0) (size 2 2) (drill 0.8 (offset 0.3 0)) (layers "*.Cu" "*.Mask")))"#;
    let mut f = FootprintDraft::read(text).unwrap();
    let pad = f.pads()[0].node;
    f.change(&[pad], &PadChange { drill: Some(at(1.0, 1.0)), ..PadChange::default() }).unwrap();
    let text = f.draft.write().split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(text.contains("(drill 1 (offset 0.3 0)"), "{text}");
}

#[test]
fn mistakes_are_seen() {
    let mut f = row();
    let node = |f: &FootprintDraft, i: usize| f.pads()[i].node;
    assert_eq!(texts(&f), ["Nothing says yet how much room the part needs"]);
    f.courtyard().unwrap();
    assert_eq!(texts(&f), [""; 0]);
    let court = f.marks().into_iter().find(|m| m.layer == "F.CrtYd").unwrap();
    assert_eq!(court.points, [at(-3.5, -2.46), at(-1.5, 2.46)]);

    let close = PadChange { at: Some(at(-2.5, -1.905 + 0.65)), ..PadChange::default() };
    f.change(&[node(&f, 1)], &close).unwrap();
    assert_eq!(texts(&f), ["The pads 1 and 2 are only 0.05 mm apart, which not every factory can make"]);
    let over = PadChange { at: Some(at(-2.5, -1.5)), ..PadChange::default() };
    f.change(&[node(&f, 1)], &over).unwrap();
    assert_eq!(texts(&f), ["The pads 1 and 2 touch"]);
    // Pads with one number are one contact.
    f.change(&[node(&f, 1)], &PadChange { number: Some("1".into()), ..PadChange::default() }).unwrap();
    assert_eq!(texts(&f), [""; 0]);
    f.add_shape("F.SilkS", 120_000, &FootShape::Line(at(-4.0, 1.9), at(0.0, 1.9))).unwrap();
    assert_eq!(texts(&f), ["A printed line lies on pad 4"]);
    let wide = PadChange { kind: Some(PadKind::Through), drill: Some(at(0.6, 0.6)), ..PadChange::default() };
    f.change(&[node(&f, 0)], &wide).unwrap();
    assert!(texts(&f).contains(&"The hole of pad 1 leaves no copper around it".to_owned()));
}

#[test]
fn a_turned_pad_is_where_it_is_drawn() {
    let mut f = row();
    let all: Vec<_> = f.pads().iter().map(|p| p.node).collect();
    let before = f.draft.write();
    f.turn(&all).unwrap();
    let pads = f.pads();
    // The first one was at the top. To the left it is at the left then.
    assert!(pads[0].at.x < pads[3].at.x && pads[0].at.y == pads[3].at.y);
    let wide = pads[0].outline().iter().map(|c| c[0]).fold(f64::MIN, f64::max) - f64::from(pads[0].at.x);
    assert!((wide - 300_000.0).abs() < 1.0, "{wide}");
    assert_eq!(texts(&f), ["Nothing says yet how much room the part needs"]);
    (0..3).for_each(|_| f.turn(&all).unwrap());
    let there: Vec<Pt> = f.pads().iter().map(|p| p.at).collect();
    assert_eq!(there, row().pads().iter().map(|p| p.at).collect::<Vec<_>>());
    (0..4).for_each(|_| drop(f.draft.undo()));
    assert_eq!(f.draft.write(), before);
}

#[test]
fn the_number_of_the_part_stays() {
    let mut f = row();
    let words = f.marks().into_iter().find(|m| m.is_needed).unwrap();
    assert!(f.remove(&[words.node]).is_err());
    f.shift(&[words.node], at(0.0, -1.0)).unwrap();
    assert_eq!(f.marks().into_iter().find(|m| m.is_needed).unwrap().points, [at(0.0, -4.0)]);
}

/// Real footprints: nothing is lost, and what the makers of the library drew is not called wrong.
#[test]
fn footprints_of_kicad_stay_as_they_are() {
    let pack = of_kicad();
    let (mut count, mut wrong) = (0, Vec::new());
    for library in &pack.footprints {
        for part in library.parts.iter().step_by(17) {
            let text = pack.text(part).unwrap();
            let mut f = FootprintDraft::read(&text).unwrap();
            let before = f.draft.write();
            let all: Vec<_> = f.pads().iter().map(|p| p.node).chain(f.marks().iter().map(|m| m.node)).collect();
            assert!(!all.is_empty(), "{}", part.name);
            f.shift(&all, at(1.0, 2.0)).unwrap();
            f.shift(&all, at(-1.0, -2.0)).unwrap();
            assert_eq!(FootprintDraft::read(&before).unwrap().pads().len(), f.pads().len(), "{}", part.name);
            f.draft.undo();
            f.draft.undo();
            assert_eq!(f.draft.write(), before, "{}", part.name);
            count += 1;
            let bad = f.mistakes().into_iter().find(|m| m.is_bad && !m.at.is_empty());
            wrong.extend(bad.map(|m| format!("{}: {}", part.name, m.text)));
        }
    }
    assert!(count > 800, "{count}");
    assert!(wrong.len() * 200 < count, "{} of {count}: {wrong:#?}", wrong.len());
}
