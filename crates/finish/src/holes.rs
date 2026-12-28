//! Small holes that carry heat away below a chip. Many footprints have them at 0.2 mm, which a factory
//! drills for more money or not at all, and which the usual rules of a board forbid.

use ecad_board::{Board, EditError, Layer, PadKind};
use ecad_geom::{Nm, format_mm};
use ecad_rules::Rules;
use ecad_sexpr::NodeId;
use ecad_shape::Places;
use std::collections::HashSet;

/// Makes the holes below the chips among these parts as large as the rules ask for, where their copper is wide
/// enough for that. Says how many it changed. Pins that something goes through keep theirs.
pub fn widen_holes(board: &mut Board, parts: &HashSet<NodeId>) -> Result<usize, EditError> {
    let (least, ring) = {
        let rules = Rules::load(board, &Places::new(board));
        (rules.settings.setup.hole_size, rules.settings.setup.annular_width)
    };
    let mut small: Vec<(NodeId, Nm)> = Vec::new();
    for f in board.footprints.iter().filter(|f| parts.contains(&f.node) && !f.locked) {
        for p in f.pads.iter().filter(|p| p.kind == PadKind::ThroughHole) {
            let Some(drill) = p.drill.filter(|d| !d.slot && d.size.x < least) else { continue };
            let below = f.pads.iter().any(|q| q.kind == PadKind::Smd && q.number == p.number);
            let size = p.stack.on(Layer::F_CU).size;
            if below && drill.size.x > 0 && size.x.min(size.y) >= least + 2 * ring {
                small.push((p.node, least));
            }
        }
    }
    if small.is_empty() {
        return Ok(0);
    }
    board.edit("Widen small holes", |e| {
        for (node, to) in &small {
            e.change(*node, |doc| {
                if let Some(at) = doc.find(*node, "drill").and_then(|d| doc.arg(d, 0)) {
                    doc.set_atom(at, &format_mm(*to));
                }
            })?;
        }
        Ok(())
    })?;
    Ok(small.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holes_below_a_chip_are_as_large_as_the_rules_ask() {
        let hole = |number: &str, x: f64, size: f64| {
            format!(r#"(pad "{number}" thru_hole circle (at {x} 0) (size {size} {size}) (drill 0.2) (layers "*.Cu"))"#)
        };
        // The second is too narrow for it, and the third is a pin.
        let pads = hole("9", 0.0, 0.6) + &hole("9", 1.0, 0.4) + &hole("1", 5.0, 0.6);
        let text = format!(
            r#"(kicad_pcb (version 20260206) (generator "test") (layers (0 "F.Cu" signal) (2 "B.Cu" signal))
            (footprint "C:C" (layer "F.Cu") (at 10 10) (property "Reference" "U1" (at 0 0) (layer "F.Fab"))
             (pad "9" smd rect (at 0 0) (size 3 3) (layers "F.Cu")) {pads}))"#
        );
        let mut board = Board::parse(text).unwrap();
        let all = board.footprints.iter().map(|f| f.node).collect();
        assert_eq!(widen_holes(&mut board, &all).unwrap(), 1);
        let holes: Vec<Nm> = board.footprints[0].pads.iter().filter_map(|p| Some(p.drill?.size.x)).collect();
        assert_eq!(holes, [300_000, 200_000, 200_000]);
        assert_eq!(widen_holes(&mut board, &all).unwrap(), 0);
    }
}
