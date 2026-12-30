//! Drawing footprints by hand.

use ecad_board::PadKind;
use ecad_draft::{FootprintDraft, Join, Mounting, NewDrawing, Order, PadChange, ROOM};
use ecad_geom::{Pt, pt};
use ecad_library::{Libraries, Places};
use ecad_sexpr::{NodeId, Style};

const MM: i32 = 1_000_000;

fn libraries() -> Libraries {
    Libraries::with(&Places { built_in: true, ..Places::default() })
}

fn built_in(id: &str) -> FootprintDraft {
    FootprintDraft::read(&libraries().footprint(id).unwrap().doc.write(Style::Normal)).unwrap()
}

fn at(x: f64, y: f64) -> Pt {
    pt((x * 1e6).round() as i32, (y * 1e6).round() as i32)
}

fn numbers(f: &FootprintDraft) -> Vec<(String, Pt)> {
    f.pads().into_iter().map(|p| (p.number, p.at)).collect()
}

fn bad(f: &FootprintDraft) -> Vec<String> {
    f.mistakes().into_iter().filter(|m| m.is_bad).map(|m| m.text).collect()
}

/// A chip with four legs, from nothing.
fn chip() -> FootprintDraft {
    let mut f = FootprintDraft::new("Chip");
    let size = Some(at(1.5, 0.6));
    let first = f.add_pad(&PadChange { at: Some(at(-2.7, -0.635)), size, ..PadChange::default() }).unwrap();
    let second = f.repeat(&[first], 1, at(0.0, 1.27), 1).unwrap();
    f.repeat(&[first, second[0]], 1, at(5.4, 0.0), 2).unwrap();
    let all: Vec<NodeId> = f.pads().iter().map(|p| p.node).collect();
    f.count(&all, "1", Order::Around).unwrap();
    f.add(&NewDrawing::Rect(at(-2.0, -1.5), at(2.0, 1.5)), "F.Fab", 100_000).unwrap();
    f.draw_room(ROOM).unwrap();
    f
}

#[test]
fn a_chip_is_drawn_from_nothing() {
    let mut f = chip();
    let all = numbers(&f);
    let place = |n: &str| all.iter().find(|p| p.0 == n).unwrap().1;
    assert_eq!(["1", "2", "3", "4"].map(place), [
        at(-2.7, -0.635),
        at(-2.7, 0.635),
        at(2.7, 0.635),
        at(2.7, -0.635)
    ]);
    assert_eq!(f.mistakes(), []);
    let room = f.drawn().into_iter().find(|d| d.layer == "F.CrtYd").unwrap();
    // The pen of the body is 0.1 mm.
    assert_eq!(room.points, [at(-3.7, -1.8), at(3.7, 1.8)]);
    // Drawn again it takes the place of the old one.
    f.draw_room(ROOM * 2).unwrap();
    assert_eq!(f.drawn().iter().filter(|d| d.layer == "F.CrtYd").count(), 1);
    assert_eq!(f.next_number(), "5");
    assert_eq!(f.draft.undo().as_deref(), Some("Draw the free room"));
    assert_eq!(f.missing(["1", "4", "5"]), ["5"]);
}

#[test]
fn a_pad_becomes_another_kind_and_back() {
    let mut f = FootprintDraft::new("X");
    let node = f.add_pad(&PadChange::default()).unwrap();
    let before = f.draft.write();
    let kind = |k| PadChange { kind: Some(k), ..PadChange::default() };
    f.change(&[node], &kind(PadKind::ThroughHole)).unwrap();
    let p = f.pad(node).unwrap();
    assert_eq!((p.hole, p.layers), (Some(at(0.5, 0.5)), vec!["*.Cu".to_owned(), "*.Mask".to_owned()]));
    f.change(&[node], &kind(PadKind::Mechanical)).unwrap();
    let p = f.pad(node).unwrap();
    assert_eq!((&*p.number, &*p.shape, p.size), ("", "circle", at(0.5, 0.5)));
    f.change(&[node], &kind(PadKind::Smd)).unwrap();
    assert!(f.pad(node).unwrap().has_paste() && f.pad(node).unwrap().hole.is_none());
    let back = PadChange { is_back: Some(true), has_paste: Some(false), ..PadChange::default() };
    f.change(&[node], &back).unwrap();
    assert_eq!(f.pad(node).unwrap().layers, ["B.Cu", "B.Mask"]);
    while f.draft.write() != before {
        f.draft.undo();
    }
    assert_eq!(f.draft.write(), before);
}

#[test]
fn what_can_not_be_made_is_said() {
    let mut f = chip();
    let node = f.numbered("1")[0].node;
    let through = PadChange { kind: Some(PadKind::ThroughHole), ..PadChange::default() };
    f.change(&[node], &through).unwrap();
    f.change(&[node], &PadChange { hole: Some(at(0.9, 0.9)), ..PadChange::default() }).unwrap();
    assert_eq!(bad(&f), ["The hole of pad 1 breaks out of the pad, so no copper is left around it"]);
    f.change(&[node], &PadChange { size: Some(at(1.5, 1.2)), ..PadChange::default() }).unwrap();
    assert_eq!(bad(&f), Vec::<String>::new());
    f.change(&[node], &PadChange { at: Some(at(-2.7, 0.0)), ..PadChange::default() }).unwrap();
    assert_eq!(f.mistakes()[0].text, "The pads 1 and 2 touch");
    let wrong = |f: &mut FootprintDraft, c: PadChange| f.change(&[node], &c).unwrap_err().0;
    let size = PadChange { size: Some(at(0.0, 1.0)), ..PadChange::default() };
    assert_eq!(wrong(&mut f, size), "A pad needs a width and a height");
    let shape = PadChange { shape: Some("star".into()), ..PadChange::default() };
    assert!(wrong(&mut f, shape).contains("no form of a pad"));
}

#[test]
fn round_pads_have_one_size() {
    let mut f = FootprintDraft::new("X");
    let kind = PadChange { kind: Some(PadKind::ThroughHole), ..PadChange::default() };
    let node = f.add_pad(&kind).unwrap();
    assert_eq!(f.mounting(), Mounting::Through);
    f.change(&[node], &PadChange { size: Some(at(2.0, 1.7)), ..PadChange::default() }).unwrap();
    assert_eq!(f.pad(node).unwrap().size, at(2.0, 2.0));
    let oval = PadChange { shape: Some("oval".into()), size: Some(at(2.0, 3.0)), hole: Some(at(1.0, 2.0)), ..kind };
    f.change(&[node], &oval).unwrap();
    assert!(f.draft.write().contains("(drill oval 1 2)"));
    let more = PadChange {
        mask_margin: Some(Some(50_000)),
        paste_margin: Some(Some(-100_000)),
        join: Some(Join::Solid),
        angle: Some(-90.0),
        ..PadChange::default()
    };
    f.change(&[node], &more).unwrap();
    let p = f.pad(node).unwrap();
    assert_eq!((p.mask_margin, p.paste_margin, p.join, p.angle), (Some(50_000), Some(-100_000), Join::Solid, 270.0));
    let less = PadChange { mask_margin: Some(None), join: Some(Join::Usual), ..PadChange::default() };
    f.change(&[node], &less).unwrap();
    let p = f.pad(node).unwrap();
    assert_eq!((p.mask_margin, p.join), (None, Join::Usual));
}

#[test]
fn drawings_join_a_pad() {
    let mut f = FootprintDraft::new("X");
    let pad = f.add_pad(&PadChange { at: Some(at(1.0, 0.0)), angle: Some(90.0), ..PadChange::default() }).unwrap();
    let area = f.add(&NewDrawing::Poly(vec![at(1.0, 0.0), at(3.0, 0.0), at(3.0, 1.0)]), "F.Cu", 0).unwrap();
    let wide = f.picture().unwrap().bounds(pad).union(f.picture().unwrap().bounds(area));
    f.join(&[area, pad]).unwrap();
    assert_eq!((f.pad(pad).unwrap().shape, f.drawn().iter().filter(|d| d.layer == "F.Cu").count()), ("custom".into(), 0));
    let now = f.picture().unwrap().bounds(pad);
    let near = |a: Pt, b: Pt| (a.x - b.x).abs() < 3_000 && (a.y - b.y).abs() < 3_000;
    assert!(near(now.min, wide.min) && near(now.max, wide.max), "{now:?} {wide:?}");
    f.mirror(&[pad], Some(0)).unwrap();
    let there = f.picture().unwrap().bounds(pad);
    assert!(near(there.min, pt(-now.max.x, now.min.y)), "{now:?} {there:?}");
}

#[test]
fn words_and_lines_are_changed() {
    let mut f = chip();
    let text = f.add(&NewDrawing::Text(at(0.0, 0.0), "+".into()), "F.SilkS", 0).unwrap();
    f.set_words(text, Some("K"), Some(2 * MM)).unwrap();
    f.redraw(&[text], Some("B.SilkS"), None, None).unwrap();
    let d = f.drawn().into_iter().find(|d| d.node == text).unwrap();
    assert_eq!((d.text.as_deref(), d.height, d.width, &*d.layer), (Some("K"), 2 * MM, 300_000, "B.SilkS"));
    assert!(f.draft.write().contains("(justify mirror)"));
    let value = f.drawn().into_iter().find(|d| d.field.as_deref() == Some("Value")).unwrap();
    assert!(f.remove(&[value.node]).is_err());
    f.hide(&[value.node], true).unwrap();
    assert!(f.drawn().into_iter().find(|d| d.node == value.node).unwrap().is_hidden);
    f.rename("Other").unwrap();
    let value = f.drawn().into_iter().find(|d| d.node == value.node).unwrap();
    assert_eq!((f.name(), value.text), ("Other".into(), Some("Other".into())));
    let line = f.add(&NewDrawing::Circle(at(0.0, 0.0), at(1.0, 0.0)), "F.SilkS", 120_000).unwrap();
    f.move_point(line, 0, at(1.0, 1.0)).unwrap();
    f.redraw(&[line], None, Some(200_000), Some(true)).unwrap();
    let d = f.drawn().into_iter().find(|d| d.node == line).unwrap();
    assert_eq!((d.points, d.width, d.is_filled), (vec![at(1.0, 1.0), at(2.0, 1.0)], 200_000, true));
}

#[test]
fn a_part_of_the_library_is_changed() {
    let mut f = built_in("Package_SO:SOIC-8_3.9x4.9mm_P1.27mm");
    let before = f.draft.write();
    assert_eq!((f.pads().len(), bad(&f)), (8, Vec::new()));
    let all: Vec<NodeId> = f.pads().iter().map(|p| p.node).chain(f.drawn().iter().map(|d| d.node)).collect();
    f.shift(&all, at(1.5, -2.0)).unwrap();
    f.centre().unwrap();
    assert_eq!(numbers(&f)[0].1, numbers(&FootprintDraft::read(&before).unwrap())[0].1);
    (0..4).for_each(|_| f.turn(&all).unwrap());
    let there = |f: &FootprintDraft| f.pads().iter().map(|p| (p.at, p.angle)).collect::<Vec<_>>();
    assert_eq!(there(&f), there(&FootprintDraft::read(&before).unwrap()));
    while f.draft.undo().is_some() {}
    assert_eq!(f.draft.write(), before);
}

/// All of KiCad's footprints: they can be opened and drawn, nothing is lost when they are written, and
/// what this says is wrong with them. `cargo test --release -p ecad-draft -- --ignored --nocapture`
#[test]
#[ignore = "takes a minute"]
fn all_of_kicad() {
    use rayon::prelude::*;
    let all = libraries();
    let names: Vec<String> = all
        .footprints
        .iter()
        .flat_map(|l| l.footprint_names().unwrap().into_iter().map(|n| format!("{}:{n}", l.name)))
        .collect();
    let look = |id: &String| -> Vec<String> {
        let text = all.footprint(id).unwrap().doc.write(Style::Normal);
        let mut f = match FootprintDraft::read(&text) {
            Ok(f) => f,
            Err(e) => return vec![format!("unread {id}: {e}")],
        };
        let mut out = Vec::new();
        if f.draft.write() != text {
            out.push(format!("rewritten {id}"));
        }
        let things: Vec<NodeId> = f.pads().iter().map(|p| p.node).chain(f.drawn().iter().map(|d| d.node)).collect();
        let first = f.draft.write();
        f.shift(&things, at(1.0, 2.0)).unwrap();
        f.shift(&things, at(-1.0, -2.0)).unwrap();
        if f.draft.write() != first {
            out.push(format!("moved {id}"));
        }
        out.extend(f.mistakes().into_iter().map(|m| format!("{} {id}: {}", if m.is_bad { "bad" } else { "look" }, m.text)));
        out
    };
    let mut out: Vec<String> = names.par_iter().flat_map_iter(look).collect();
    out.sort();
    out.iter().for_each(|l| println!("{l}"));
    println!("{} footprints", names.len());
    let bad = out.iter().filter(|l| !l.starts_with("look")).count();
    assert!(bad < names.len() / 200, "{bad} of {}", names.len());
}
