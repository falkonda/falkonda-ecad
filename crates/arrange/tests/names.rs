//! Which names of parts are printed, and where.

use ecad_arrange::names::{Need, Told, Which, is_named, obey, print_names, said};
use ecad_arrange::title::print_title;
use ecad_board::{Board, Layer};
use ecad_shape::item;

const NAME: &str = r#"(layer "F.SilkS")"#;

fn part(name: &str, (x, y): (f64, f64), half: f64, more: &str, layer: &str) -> String {
    let pad = |n: u32, x: f64| format!(r#"(pad "{n}" smd rect (at {x} 0) (size 0.6 0.6) (layers "F.Cu" "F.Mask") (net "{name}-{n}"))"#);
    format!(
        r#"(footprint "x:y" (layer "F.Cu") (at {x} {y})
        (property "Reference" "{name}" (at 0 0) {layer} (effects (font (size 1 1) (thickness 0.15)))) {more}
        (fp_rect (start -{half} -{half}) (end {half} {half}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.Fab")) {}{})"#,
        pad(1, 0.3 - half), pad(2, half - 0.3),
    )
}

/// A chip and a plug, and a field of resistors this far apart.
fn board(step: f64, more: &str) -> Board {
    let mut all = part("U1", (6.0, 6.0), 2.5, "", NAME) + &part("J1", (6.0, 20.0), 2.5, "", NAME);
    for i in 0..25 {
        let at = (16.0 + step * f64::from(i % 5), 5.0 + step * f64::from(i / 5));
        all += &part(&format!("R{}", i + 1), at, 0.8, if i == 12 { more } else { "" }, NAME);
    }
    parse(&all, "")
}

fn parse(all: &str, head: &str) -> Board {
    Board::parse(format!(
        r#"(kicad_pcb (version 20240108) (generator "x") {head} (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (44 "Edge.Cuts" user) (49 "F.Fab" user))
        (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts")) {all})"#
    )).unwrap()
}

fn printed(b: &Board) -> Vec<&str> {
    b.footprints.iter().filter(|f| is_named(f)).map(|f| f.reference()).collect()
}

fn choose(b: &mut Board, which: Which) -> Told {
    let all = b.footprints.iter().map(|f| f.node).collect();
    b.edit("Names", |e| print_names(e, &all, which, None)).unwrap()
}

#[test]
fn small_parts_that_crowd_go_without_a_name() {
    let mut b = board(1.9, "");
    let told = choose(&mut b, Which::Auto);
    assert_eq!(printed(&b), ["U1", "J1"]);
    assert_eq!((told.printed, told.left_out.len(), told.no_room.len()), (2, 25, 0));
    // The file still has them, for the drawing and for whoever wants them back.
    assert_eq!(b.footprints[2].reference(), "R1");
    b.undo();
    assert_eq!(printed(&b).len(), 27);
}

#[test]
fn where_there_is_room_all_have_one() {
    let mut b = board(4.5, "");
    assert_eq!(choose(&mut b, Which::Auto).printed, 27);
    // Off the pads, and off each other.
    let rooms: Vec<_> = b.footprints.iter().map(|f| {
        let t = f.texts.iter().find(|t| t.field.as_deref() == Some("Reference")).unwrap();
        item::text(t, &t.text, 10_000).bounds()
    }).collect();
    for (i, a) in rooms.iter().enumerate() {
        assert!(!rooms[i + 1..].iter().any(|r| r.touches(a)));
        assert!(!b.footprints.iter().flat_map(|f| &f.pads).any(|p| a.contains(p.position)));
    }
}

#[test]
fn a_person_decides_for_all_and_for_one() {
    let mut b = board(4.5, "");
    choose(&mut b, Which::Larger);
    assert_eq!(printed(&b), ["U1", "J1"]);
    choose(&mut b, Which::None);
    assert!(printed(&b).is_empty());
    choose(&mut b, Which::All);
    assert_eq!(printed(&b).len(), 27);

    let mut b = board(1.9, r#"(property "Print name" "always" (at 0 0) (layer "F.Fab") (hide yes))"#);
    choose(&mut b, Which::Auto);
    assert_eq!(printed(&b), ["U1", "J1", "R13"]);
    choose(&mut b, Which::None);
    assert_eq!(printed(&b), ["R13"]);
    let mut b = board(4.5, r#"(property "Print name" "never" (at 0 0) (layer "F.Fab") (hide yes))"#);
    choose(&mut b, Which::All);
    assert!(printed(&b).len() == 26 && !printed(&b).contains(&"R13"));
    assert_eq!(b.footprints[14].reference(), "R13");
    assert_eq!((said(&b.footprints[14]), Need::of(&b.footprints[14])), (Some(false), Need::Nobody));
}

#[test]
fn what_the_schematic_asks_for_comes_with_an_update() {
    let hidden = r#"(layer "F.SilkS") (hide yes)"#;
    let mut b = parse(&(part("R1", (10.0, 10.0), 0.8, "", hidden) + &part("R2", (20.0, 10.0), 0.8, "", NAME) + &part("R3", (30.0, 10.0), 0.8, "", hidden)), "");
    let [first, second] = [b.footprints[0].node, b.footprints[1].node];
    b.edit("Say", |e| {
        e.set_field(first, "Print name", "always")?;
        e.set_field(second, "Print name", "never")
    }).unwrap();
    b.edit_along("Names", obey).unwrap();
    assert_eq!(printed(&b), ["R1"]);
    b.undo();
    assert_eq!(printed(&b), ["R2"]);
}

#[test]
fn a_name_on_another_layer_is_brought_to_the_print() {
    let mut b = parse(&part("U1", (10.0, 10.0), 2.5, "", r#"(layer "F.Fab")"#), "");
    assert!(printed(&b).is_empty());
    choose(&mut b, Which::Auto);
    assert_eq!(printed(&b), ["U1"]);
}

#[test]
fn names_keep_off_vias() {
    let part = part("U1", (20.0, 15.0), 2.0, "", NAME);
    let vias: String = (0..40).flat_map(|x| [11.6, 18.4].map(|y| format!(r#"(via (at {} {y}) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu"))"#, 0.5 + f64::from(x)))).collect();
    let mut b = parse(&(part + &vias), "");
    choose(&mut b, Which::Auto);
    let t = b.footprints[0].texts.iter().find(|t| t.field.as_deref() == Some("Reference")).unwrap();
    let room = item::text(t, &t.text, 10_000).bounds();
    assert!(t.visible && !b.vias.iter().any(|v| room.grown(300_000).contains(v.position)));
}

#[test]
fn the_board_says_which_one_it_is() {
    let one = part("U1", (6.0, 6.0), 2.5, "", NAME);
    let mut b = parse(&one, r#"(title_block (title "Clock") (rev "2"))"#);
    assert!(print_title(&mut b).unwrap());
    let texts: Vec<&str> = b.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, ["${TITLE}  Rev ${REVISION}"]);
    assert_eq!(b.texts[0].layer, Layer::F_SILK);
    // Once is enough.
    assert!(print_title(&mut b).unwrap());
    assert_eq!(b.texts.len(), 1);
    // Without a name there is nothing to print.
    assert!(!print_title(&mut parse(&one, "")).unwrap());
}

#[test]
fn other_words_stay_where_a_person_put_them() {
    // The value is printed beside the plug, right on a via, and the name is hidden.
    let value = r#"(property "Value" "USB" (at 0 -4 0) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))"#;
    let part = part("J1", (20.0, 15.0), 2.0, value, r#"(layer "F.SilkS") (hide yes)"#);
    let mut b = parse(&(part + r#"(via (at 20 11) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu"))"#), "");
    let place = |b: &Board| b.footprints[0].texts.iter().find(|t| t.text == "USB").map(|t| (t.position, t.angle.0)).unwrap();
    let before = place(&b);
    choose(&mut b, Which::Auto);
    assert_eq!((printed(&b), place(&b)), (vec!["J1"], before));
    // Of a new part nobody has put it there.
    let new = [b.footprints[0].node].into();
    b.edit("Names", |e| print_names(e, &new, Which::Auto, Some(&new))).unwrap();
    assert_ne!(place(&b), before);
}

#[test]
fn names_keep_off_what_is_drawn_on_the_board() {
    // A frame close around the chip, whose name has to go outside or into the corner.
    let part = part("U1", (20.0, 15.0), 2.0, "", NAME);
    let frame = r#"(gr_rect (start 17.2 12.2) (end 22.8 17.8) (stroke (width 0.2) (type solid)) (fill no) (layer "F.SilkS"))"#;
    let mut b = parse(&(part + frame), "");
    choose(&mut b, Which::Auto);
    let t = b.footprints[0].texts.iter().find(|t| t.field.as_deref() == Some("Reference")).unwrap();
    let room = item::text(t, &t.text, 10_000).bounds();
    assert!(t.visible);
    let is_apart = |lo: i32, hi: i32, at: i32| hi < at - 100_000 || lo > at + 100_000;
    let (x, y) = ([17_200_000, 22_800_000], [12_200_000, 17_800_000]);
    let is_beside = room.max.y < y[0] || room.min.y > y[1] || room.max.x < x[0] || room.min.x > x[1];
    assert!(is_beside || x.iter().all(|&x| is_apart(room.min.x, room.max.x, x)) && y.iter().all(|&y| is_apart(room.min.y, room.max.y, y)));
}

#[test]
fn a_name_that_only_fits_under_a_chip_is_left_out() {
    // Copper on all sides of a diode, but for the chip beside it.
    let make = |more: &str| {
        let walls = [("J1", 2.0, 21.0, 14.0, 11.6), ("J2", 18.0, 21.0, 14.0, 11.6), ("J3", 10.0, 21.8, 3.0, 10.2)];
        let walls: String = walls.map(|(name, x, y, w, h)| format!(
            r#"(footprint "x:y" (layer "F.Cu") (at {x} {y}) (property "Reference" "{name}" (at 0 0) (layer "F.SilkS") (hide yes) (effects (font (size 1 1) (thickness 0.15))))
            (pad "1" smd rect (at 0 0) (size {w} {h}) (layers "F.Cu" "F.Mask") (net "{name}")))"#)).concat();
        parse(&(walls + &part("D1", (10.0, 15.8), 0.7, more, r#"(layer "F.SilkS") (hide yes)"#) + &part("U1", (10.0, 10.0), 5.0, "", NAME)), "")
    };
    let mut b = make("");
    let told = choose(&mut b, Which::Auto);
    assert!(!printed(&b).contains(&"D1"), "{:?}", printed(&b));
    assert_eq!(told.no_room.iter().filter(|n| b.footprints.iter().any(|f| f.node == **n && f.reference() == "D1")).count(), 1);
    // Who wants it has it anyway.
    let mut b = make(r#"(property "Print name" "always" (at 0 0) (layer "F.Fab") (hide yes))"#);
    choose(&mut b, Which::Auto);
    assert!(printed(&b).contains(&"D1"));
}
