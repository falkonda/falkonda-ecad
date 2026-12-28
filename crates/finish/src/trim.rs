//! Lines printed across the edge of the board, as many connectors and radio modules have them. A
//! factory cuts them off anyway, and checks call them mistakes, so they end before the edge.

use crate::doubts::CURVES;
use ecad_board::{Board, EditError, Layer, LayerSet};
use ecad_edit::values::{point, set_point, set_value};
use ecad_geom::{Chain, Geometry, Nm, Pt, format_mm};
use ecad_poly::{Corners, PolySet};
use ecad_sexpr::NodeId;
use ecad_shape::closed::board_area;
use std::collections::HashSet;

/// Between the end of a line and the edge.
const GAP: Nm = 50_000;
/// A shape of which less is left says nothing any more.
const LEAST: f64 = 0.25;
/// Lines are looked at in steps of this.
const STEP: f64 = 50_000.0;

/// A place on a line, at this share of its length.
fn along(a: Pt, b: Pt, t: f64) -> Pt {
    let one = |a: Nm, b: Nm| a + ((b - a) as f64 * t).round() as Nm;
    Pt { x: one(a.x, b.x), y: one(a.y, b.y) }
}

/// The longest part of a line that keeps this far inside, as shares of its length. `None` if it all
/// does, or if it is all outside `wide`, where it does not touch the edge.
fn inside([area, wide]: &[PolySet; 2], [a, b]: [Pt; 2]) -> Option<Option<[f64; 2]>> {
    let at = |t: f64| along(a, b, t);
    let steps = (a.distance(b) / STEP).ceil().max(1.0) as usize;
    let share = |i: usize| i as f64 / steps as f64;
    let is_in: Vec<bool> = (0..=steps).map(|i| area.contains(at(share(i)))).collect();
    if is_in.iter().all(|i| *i) || !(0..=steps).any(|i| wide.contains(at(share(i)))) {
        return None;
    }
    // Where it goes out between a place inside and one outside.
    let end = |mut good: f64, mut bad: f64| {
        for _ in 0..12 {
            let middle = (good + bad) / 2.0;
            if area.contains(at(middle)) { good = middle } else { bad = middle }
        }
        good
    };
    let mut best: Option<[f64; 2]> = None;
    let mut i = 0;
    while i <= steps {
        if !is_in[i] {
            i += 1;
            continue;
        }
        let from = i;
        while i < steps && is_in[i + 1] {
            i += 1;
        }
        let first = if from == 0 { 0.0 } else { end(share(from), share(from - 1)) };
        let last = if i == steps { 1.0 } else { end(share(i), share(i + 1)) };
        if best.is_none_or(|b| last - first > b[1] - b[0]) {
            best = Some([first, last]);
        }
        i += 1;
    }
    Some(best.filter(|[from, to]| (to - from) * a.distance(b) >= STEP))
}

/// What stays of a filled shape that comes too near to the edge, or `None` if all of it does. Empty if hardly
/// anything is left.
fn cut([area, wide]: &[PolySet; 2], shape: &Chain) -> Option<Vec<Pt>> {
    let mut whole = PolySet::new();
    whole.push(shape.flat(f64::from(CURVES)));
    let (mut left, mut near) = (whole.clone(), whole.clone());
    left.intersect(area);
    near.intersect(wide);
    if near.is_empty() || left.area() > whole.area() * 0.999 {
        return None;
    }
    let size = |r: &[Pt]| ecad_poly::ring_area(r).abs();
    let largest = left.rings().max_by(|a, b| size(a).total_cmp(&size(b)));
    Some(largest.filter(|r| size(r) > whole.area() * LEAST).map_or(Vec::new(), |r| r.to_vec()))
}

/// Ends the printed lines and shapes of these parts before the edge of the board. Says how many it changed.
pub fn trim_print(board: &mut Board, parts: &HashSet<NodeId>) -> Result<usize, EditError> {
    let closed = board_area(board, CURVES);
    if !closed.is_good {
        return Ok(0);
    }
    let edge = board.shapes.iter().filter(|s| s.layers.contains(Layer::EDGE)).map(|s| s.width).max();
    let printed = LayerSet::of(&[Layer::F_SILK, Layer::B_SILK]);
    let mut areas: Vec<(Nm, [PolySet; 2])> = Vec::new();
    let mut cuts: Vec<(NodeId, Option<[f64; 2]>)> = Vec::new();
    let mut shapes: Vec<(NodeId, Vec<Pt>)> = Vec::new();
    for f in board.footprints.iter().filter(|f| parts.contains(&f.node) && !f.locked) {
        for s in f.shapes.iter().filter(|s| !(s.layers & printed).is_empty()) {
            if !matches!(s.geometry, Geometry::Line(..) | Geometry::Polygon(_)) {
                continue;
            }
            let margin = (s.width + edge.unwrap_or(0)) / 2 + GAP;
            let area = match areas.iter().position(|a| a.0 == margin) {
                Some(i) => &areas[i].1,
                None => {
                    let grown = |by: Nm| {
                        let mut area = closed.area.clone();
                        area.inflate(by, Corners::RoundAll, CURVES);
                        area
                    };
                    areas.push((margin, [grown(-margin), grown(margin)]));
                    &areas[areas.len() - 1].1
                }
            };
            match &s.geometry {
                Geometry::Line(a, b) => cuts.extend(inside(area, [*a, *b]).map(|to| (s.node, to))),
                Geometry::Polygon(chain) => {
                    let own = |ring: Vec<Pt>| ring.into_iter().map(|p| f.transform.invert(p)).collect();
                    shapes.extend(cut(area, chain).map(|ring| (s.node, own(ring))));
                }
                _ => {}
            }
        }
    }
    if cuts.is_empty() && shapes.is_empty() {
        return Ok(0);
    }
    board.edit("Cut print at the edge", |e| {
        for (node, to) in &cuts {
            let Some([from, to]) = *to else {
                e.delete(&[*node])?;
                continue;
            };
            e.change(*node, |doc| {
                let (Some(start), Some(end)) = (doc.find(*node, "start"), doc.find(*node, "end")) else { return };
                let (a, b) = (point(doc, start), point(doc, end));
                set_point(doc, start, along(a, b, from));
                set_point(doc, end, along(a, b, to));
            })?;
        }
        for (node, ring) in &shapes {
            if ring.is_empty() {
                e.delete(&[*node])?;
                continue;
            }
            let points: Vec<String> =
                ring.iter().map(|p| format!("(xy {} {})", format_mm(p.x), format_mm(p.y))).collect();
            let mut done = Ok(());
            e.change(*node, |doc| done = set_value(doc, *node, "pts", &points.join(" ")))?;
            done?;
        }
        Ok(())
    })?;
    Ok(cuts.len() + shapes.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of a connector at the edge end inside the board, and what was all inside stays.
    #[test]
    fn print_ends_before_the_edge() {
        let line = |x1: f64, y1: f64, x2: f64, y2: f64| {
            format!(r#"(fp_line (start {x1} {y1}) (end {x2} {y2}) (stroke (width 0.12) (type solid)) (layer "F.SilkS"))"#)
        };
        // The part is turned by 90 degrees and stands at 10, 10, so that its x goes up the board.
        let lines = line(-2.0, 0.0, 2.0, 0.0) + &line(-2.0, 1.0, 30.0, 1.0) + &line(11.0, 0.0, 11.0, 5.0) + &line(10.05, 0.0, 10.05, 5.0);
        let text = format!(
            r#"(kicad_pcb (version 20260206) (generator "test") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
            (gr_rect (start 0 0) (end 40 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
            (footprint "C:C" (layer "F.Cu") (at 10 10 90) (property "Reference" "J1" (at 0 0) (layer "F.Fab")) {lines}))"#
        );
        let mut board = Board::parse(text).unwrap();
        let before: Vec<Geometry> = board.footprints[0].shapes.iter().map(|s| s.geometry.clone()).collect();
        let all = board.footprints.iter().map(|f| f.node).collect();
        // One goes through the edge, and one runs along it just outside. The one far outside is no matter.
        assert_eq!(trim_print(&mut board, &all).unwrap(), 2);
        let after: Vec<Geometry> = board.footprints[0].shapes.iter().map(|s| s.geometry.clone()).collect();
        assert_eq!(after.len(), 3);
        assert_eq!((&after[0], &after[2]), (&before[0], &before[2]));
        let Geometry::Line(a, b) = after[1] else { panic!() };
        assert_eq!((a.x, a.y, b.x), (11_000_000, 12_000_000, 11_000_000));
        assert!((150_000..170_000).contains(&b.y), "{b:?}");
        assert_eq!(trim_print(&mut board, &all).unwrap(), 0);
    }

    /// Such as the triangle at the first pin of a radio module that hangs over the edge.
    #[test]
    fn filled_shapes_end_there_too() {
        let shape = |x: f64, y: f64| {
            let y2 = y + 1.0;
            let x2 = x + 1.0;
            format!(r#"(fp_poly (pts (xy {x} {y}) (xy {x2} {y}) (xy {x2} {y2}) (xy {x} {y2})) (stroke (width 0.1) (type solid)) (fill yes) (layer "F.SilkS"))"#)
        };
        // Half in, hardly in, all in, and far out.
        let shapes = shape(-10.5, 0.0) + &shape(-10.8, 3.0) + &shape(0.0, 0.0) + &shape(-20.0, 0.0);
        let text = format!(
            r#"(kicad_pcb (version 20260206) (generator "test") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user) (25 "Edge.Cuts" user))
            (gr_rect (start 0 0) (end 40 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts"))
            (footprint "C:C" (layer "F.Cu") (at 10 10) (property "Reference" "U1" (at 0 0) (layer "F.Fab")) {shapes}))"#
        );
        let mut board = Board::parse(text).unwrap();
        let all = board.footprints.iter().map(|f| f.node).collect();
        assert_eq!(trim_print(&mut board, &all).unwrap(), 2);
        let left: Vec<Nm> = board.footprints[0]
            .shapes
            .iter()
            .filter_map(|s| match &s.geometry {
                Geometry::Polygon(c) => c.flat(1000.0).iter().map(|p| p.x).min(),
                _ => None,
            })
            .collect();
        assert_eq!(left, [150_000, 10_000_000, -10_000_000]);
        assert_eq!(trim_print(&mut board, &all).unwrap(), 0);
    }
}
