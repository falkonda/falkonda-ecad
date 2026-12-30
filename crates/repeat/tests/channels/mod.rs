//! A board with several equal channels, each a chip, a resistor and a capacitor on a sheet of its own.

use ecad_board::{Board, Footprint};

/// Where the parts of a channel are, seen from its place: chip, resistor, capacitor.
pub const NEAT: [(f64, f64, f64); 3] = [(0.0, 0.0, 0.0), (-5.0, -1.0, 0.0), (5.0, -1.0, 90.0)];
/// Not placed yet.
pub const HEAP: [(f64, f64, f64); 3] = [(0.0, 0.0, 0.0), (1.5, 4.0, 0.0), (3.5, 6.0, 0.0)];

pub struct Channel {
    pub at: (f64, f64),
    pub parts: [(f64, f64, f64); 3],
    pub has_tracks: bool,
}

pub fn neat(x: f64, y: f64) -> Channel {
    Channel { at: (x, y), parts: NEAT, has_tracks: true }
}

pub fn heap(x: f64, y: f64) -> Channel {
    Channel { at: (x, y), parts: HEAP, has_tracks: false }
}

fn part(name: &str, kind: &str, path: &str, sheet: &str, at: (f64, f64, f64), pads: &[(f64, f64, &str)]) -> String {
    let (x, y, turn) = at;
    let pads: String = pads.iter().enumerate().map(|(i, (px, py, net))| {
        format!(r#"(pad "{}" smd rect (at {px} {py} {turn}) (size 0.8 0.8) (layers "F.Cu") (net "{net}"))"#, i + 1)
    }).collect();
    let (w, h) = if kind == "Chip" { (3.0, 2.0) } else { (1.6, 0.8) };
    format!(
        r#"(footprint "Test:{kind}" (layer "F.Cu") (at {x} {y} {turn}) (path "{path}") (sheetname "{sheet}")
        (property "Reference" "{name}" (at 0 -2 {turn}) (layer "F.SilkS")) (property "Value" "{kind}" (at 0 0 {turn}) (layer "F.Fab"))
        (fp_rect (start -{w} -{h}) (end {w} {h}) (stroke (width 0.05) (type solid)) (fill no) (layer "F.CrtYd")) {pads})"#
    )
}

/// The channels, called `CH1` and so on. The board has an edge if `size` says how large it is.
pub fn board(channels: &[Channel], size: Option<(f64, f64)>) -> Board {
    let mut text = String::new();
    for (i, c) in channels.iter().enumerate() {
        let n = i + 1;
        let (sheet, name) = (format!("/{n:08}-0000-0000-0000-000000000000"), format!("/CH{n}/"));
        let (a, b, input) = (format!("/CH{n}/A"), format!("/CH{n}/B"), format!("IN{n}"));
        let at = |k: usize| (c.at.0 + c.parts[k].0, c.at.1 + c.parts[k].1, c.parts[k].2);
        let id = |k: usize| format!("{sheet}/aaaaaaaa-0000-0000-0000-{k:012}");
        text += &part(&format!("U{n}"), "Chip", &id(1), &name, at(0), &[(-2.0, -1.0, &a), (2.0, -1.0, &b), (-2.0, 1.0, "GND"), (2.0, 1.0, "+5V")]);
        text += &part(&format!("R{n}"), "R", &id(2), &name, at(1), &[(-1.0, 0.0, &input), (1.0, 0.0, &a)]);
        text += &part(&format!("C{n}"), "C", &id(3), &name, at(2), &[(-1.0, 0.0, "GND"), (1.0, 0.0, &b)]);
        if c.has_tracks {
            let line = |from: (f64, f64), to: (f64, f64), net: &str| {
                let p = |p: (f64, f64)| format!("{} {}", c.at.0 + p.0, c.at.1 + p.1);
                format!(r#"(segment (start {}) (end {}) (width 0.25) (layer "F.Cu") (net "{net}"))"#, p(from), p(to))
            };
            text += &line((-4.0, -1.0), (-2.0, -1.0), &a);
            text += &line((2.0, -1.0), (4.0, -1.0), &b);
            text += &line((4.0, -1.0), (5.0, -2.0), &b);
        }
    }
    let edge = size.map(|(w, h)| format!(r#"(gr_rect (start 0 0) (end {w} {h}) (stroke (width 0.05) (type solid)) (fill no) (layer "Edge.Cuts"))"#));
    Board::parse(format!(
        r#"(kicad_pcb (version 20260206) (generator "x") (general (thickness 1.6))
        (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user)) {}{text})"#,
        edge.unwrap_or_default(),
    )).unwrap()
}

pub fn named<'a>(board: &'a Board, name: &str) -> &'a Footprint {
    board.footprints.iter().find(|f| f.reference() == name).unwrap()
}

/// How far a part is from another one, in mm, and how much it is turned.
pub fn from(board: &Board, one: &str, other: &str) -> (f64, f64, f64) {
    let (a, b) = (named(board, one).transform, named(board, other).transform);
    let mm = |v: i32| (v as f64 / 1e3).round() / 1e3;
    (mm(b.translate.x - a.translate.x), mm(b.translate.y - a.translate.y), (b.rotate.0 - a.rotate.0).rem_euclid(360.0))
}
