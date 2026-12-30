//! The name of a new board and its revision, printed where there is room. Boards of two revisions look alike, and
//! only this says which one lies on the table.

use crate::art::{Free, Print};
use crate::labels::{LINES, SMALL, vias};
use crate::problem::{BACK, FRONT};
use crate::loose::is_title;
use ecad_board::{Board, EditError, HAlign, Layer, Text, VAlign};
use ecad_edit::values::quoted;
use ecad_geom::{Angle, Nm, Pt, format_mm, pt};
use ecad_shape::item;
use std::collections::HashSet;

/// How high the letters are, the best first.
const SIZES: [Nm; 3] = [1_500_000, 1_000_000, SMALL];
const SILK: [Layer; 2] = [Layer::F_SILK, Layer::B_SILK];
/// A longer name takes more room than it is worth.
const LONGEST: usize = 40;

/// What is printed, as it stands in the file and as people read it. It follows the board's own title and revision,
/// so that a later revision does not carry the number of this one.
fn words(board: &Board) -> Option<(String, String)> {
    let of = |name: &str| board.title_block.iter().find(|(n, _)| n == name).map(|(_, v)| v.trim().to_owned()).filter(|v| !v.is_empty());
    let project = || board.project.variable("PROJECTNAME").map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
    let (mut text, mut read) = match of("TITLE") {
        Some(title) => ("${TITLE}".to_owned(), title),
        None => ("${PROJECTNAME}".to_owned(), project()?),
    };
    if let Some(revision) = of("REVISION") {
        // "Rev B" and "Rev 2", but "v1.2" says it by itself.
        let is_bare = revision.starts_with(|c: char| c.is_ascii_digit()) || revision.len() == 1;
        let before = if is_bare { "  Rev " } else { "  " };
        text += &format!("{before}${{REVISION}}");
        read += &format!("{before}{revision}");
    }
    (read.chars().count() <= LONGEST).then_some((text, read))
}

/// Prints the name of the board and its revision where nothing else is, unless something like that is printed
/// already. Says whether there is one now.
pub fn print_title(board: &mut Board) -> Result<bool, EditError> {
    let is_there = |t: &Text| t.visible && SILK.contains(&t.layer) && is_title(board, &t.text);
    if board.texts.iter().any(is_there) {
        return Ok(true);
    }
    let Some((text, read)) = words(board) else { return Ok(false) };
    let Some(mut free) = Free::new(board, &HashSet::new()) else { return Ok(false) };
    for (side, room) in vias(board) {
        free.take(&Print::plain(room, side));
    }
    let place = |side: usize| SIZES.into_iter().find_map(|size| [0.0, 90.0].into_iter().find_map(|angle| {
        let room = item::text(&letters(board, side, size, angle), &read, 5_000).bounds();
        free.place(&[Print::plain(room, side)], None).map(|at| (side, size, angle, at))
    }));
    let Some((side, size, angle, at)) = place(FRONT).or_else(|| place(BACK)) else { return Ok(false) };
    board.edit("Print the name of the board", |e| e.add(&written(&text, side, size, angle, at)).map(|_| ()))?;
    Ok(true)
}

/// Letters around the origin.
fn letters(board: &Board, side: usize, size: Nm, angle: f64) -> Text {
    Text {
        node: board.doc.root(),
        field: None,
        text: String::new(),
        position: pt(0, 0),
        angle: Angle(angle),
        keep_upright: false,
        layer: SILK[side],
        visible: true,
        knockout: false,
        size: pt(size, size),
        thickness: Some(thick(size)),
        bold: false,
        italic: false,
        mirror: side == BACK,
        h_align: HAlign::Center,
        v_align: VAlign::Center,
        line_spacing: 1.0,
        font: None,
        drawn: Vec::new(),
    }
}

fn thick(size: Nm) -> Nm {
    (f64::from(size) * LINES) as Nm
}

fn written(text: &str, side: usize, size: Nm, angle: f64, at: Pt) -> String {
    let [x, y, size, thick] = [at.x, at.y, size, thick(size)].map(format_mm);
    let (layer, mirrored) = if side == BACK { ("B.SilkS", " (justify mirror)") } else { ("F.SilkS", "") };
    format!("(gr_text {} (at {x} {y} {angle}) (layer \"{layer}\") (effects (font (size {size} {size}) (thickness {thick})){mirrored}))", quoted(text))
}
