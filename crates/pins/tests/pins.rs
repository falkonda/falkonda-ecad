//! A processor whose nets were drawn on the wrong side of the chip. `GPIO0` to `GPIO23` go around it, six on each
//! side. Data and clock of a sensor above it are on the left, and so is a lamp from the right. The clock has its
//! name on a short wire, the lamp hangs right on its pin, and the last pin has a cross.

use ecad_board::Board;
use ecad_pins::{Wish, code, plan, processors};
use ecad_schematic::{Design, Nets, Page};
use std::path::Path;

fn design() -> Design {
    let text = include_str!("lamp/lamp.kicad_sch").to_owned();
    Design::new(Path::new("lamp.kicad_sch"), Page::parse(text).unwrap())
}

fn board(tracks: &str) -> Board {
    let text = include_str!("lamp/lamp.kicad_pcb").trim_end();
    Board::parse(format!("{} {tracks})", text.strip_suffix(')').unwrap())).unwrap()
}

fn joined(d: &Design, a: (&str, &str), b: (&str, &str)) -> bool {
    Nets::new(d).all.iter().any(|n| {
        let has = |p: (&str, &str)| n.nodes.iter().any(|n| (n.reference.as_str(), n.pin.as_str()) == p);
        has(a) && has(b)
    })
}

#[test]
fn nets_go_to_the_side_where_their_parts_are() {
    let (mut d, b) = (design(), board(""));
    assert_eq!(processors(&d, &Nets::new(&d)), ["U1"]);
    let found = plan(&d, &b, "U1", &Wish::default()).unwrap();
    assert_eq!(found.moves.len(), 3, "{:?} {:?}", found.moves, found.stays);
    assert!(found.after.length < found.before.length / 100 * 85, "{:?} {:?}", found.before, found.after);
    assert_eq!(found.after.crossings, 0);
    let to = |net: &str| found.moves.iter().find(|m| m.net == net).unwrap().to.1.clone();
    let number = |net: &str| to(net)[4..].parse::<u32>().unwrap();
    // The upper side has 18 to 23. Data is on even pins, the clock on odd ones, of the same interface.
    let (data, clock) = (number("SDA"), number("SCL"));
    assert!(data >= 18 && data % 2 == 0 && clock >= 18 && clock % 2 == 1, "{data} {clock}");
    assert_eq!(data / 2 % 2, clock / 2 % 2);
    assert!((12..18).contains(&number("D1-K")));

    found.apply(&mut d).unwrap();
    let pin = |net: &str| (number(net) + 1).to_string();
    assert!(joined(&d, ("U1", &pin("SDA")), ("U2", "1")));
    assert!(joined(&d, ("U1", &pin("SCL")), ("U2", "2")));
    assert!(joined(&d, ("U1", &pin("D1-K")), ("D1", "1")));
    assert!(!joined(&d, ("U1", "1"), ("U2", "1")) && !joined(&d, ("U1", "3"), ("D1", "1")));

    let files = code(&found);
    let c = &files[0].text;
    assert!(c.contains(&format!("#define PIN_SDA {data} /* pin {}, GPIO{data}, I2C", data + 1)), "{c}");
    assert!(files[1].text.contains(&format!("D1_K = {}", number("D1-K"))), "{}", files[1].text);
    // Nothing is left to do, and one step takes it back.
    assert_eq!(d.undo().map(|u| u.1).as_deref(), Some("Choose better pins"));
    assert!(joined(&d, ("U1", "1"), ("U2", "1")) && joined(&d, ("U1", "3"), ("D1", "1")));
}

#[test]
fn what_the_engineer_keeps_stays() {
    let wish = Wish { keep: ["3".to_owned()].into(), ..Wish::default() };
    let found = plan(&design(), &board(""), "U1", &wish).unwrap();
    assert!(found.moves.iter().all(|m| m.from.0 != "3"));
    assert!(found.stays.iter().any(|s| s.pin.0 == "3" && s.why.contains("you keep")));
}

#[test]
fn nets_with_tracks_stay_unless_asked() {
    let track = r#"(segment (start 45 47.5) (end 40 47.5) (width 0.2) (layer "F.Cu") (net 1))"#;
    let (d, b) = (design(), board(track));
    let found = plan(&d, &b, "U1", &Wish::default()).unwrap();
    assert!(found.stays.iter().any(|s| s.net == "SDA" && s.why == "has tracks already"), "{:?}", found.stays);
    // The clock can't go to another interface than its data.
    assert!(found.old_tracks(&b).is_empty());
    let wish = Wish { routed_too: true, ..Wish::default() };
    let found = plan(&d, &b, "U1", &wish).unwrap();
    assert_eq!((found.moves.len(), found.old_tracks(&b).len()), (3, 1));
}
