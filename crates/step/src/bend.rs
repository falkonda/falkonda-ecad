//! The curved part of a folded board: true cylinders if it is a plain strip.

use crate::file::{File, Id, P3, cross};
use crate::plate::{Circle, Piece, solid};
use ecad_flex::{Motion, Strip};
use ecad_geom::Pt;

/// So far may a corner be off, in mm.
const NEAR: f64 = 0.002;

/// A strip that is as wide everywhere, and where it is.
pub struct Curved {
    pub item: Id,
    pub place: Motion,
}

/// Bends a strip as far as `how` says, from 0 to 1. `None` if its edges are not straight along the bend and across it,
/// or if it is folded so sharply that nothing is left of its inside.
pub fn curved(f: &mut File, s: &Strip, base: &Motion, thickness: f64, how: f64, origin: Pt) -> Option<Curved> {
    let angle = s.angle * how;
    let radius = s.length / angle.abs();
    let half = thickness / 2.0;
    if angle.abs() < 1e-3 || radius <= half + NEAR {
        return None;
    }
    let [low, high] = s.span(origin, NEAR)?;
    // In the plane across the bend: x is the way that the strip goes at first, and y is up. The board is on the
    // left all the way around.
    let up = angle.signum();
    let center = [0.0, up * radius];
    let at = |r: f64, turn: f64| [r * turn.sin(), up * (radius - r * turn.cos())];
    let (outer, inner, end) = (radius + half, radius - half, angle.abs());
    let arc = |r: f64, turn: f64, left: bool| Piece::Arc(at(r, turn), Circle { center, radius: r }, left);
    let ring = if up > 0.0 {
        vec![arc(outer, 0.0, true), Piece::Line(at(outer, end)), arc(inner, end, false), Piece::Line(at(inner, 0.0))]
    } else {
        vec![arc(outer, end, true), Piece::Line(at(outer, 0.0)), arc(inner, 0.0, false), Piece::Line(at(inner, end))]
    };
    let item = solid(f, &[ring], (high - low) / 2.0, "Bend");
    let (start, way) = s.begin();
    let (x, y): (P3, P3) = ([way[0], way[1], 0.0], [0.0, 0.0, 1.0]);
    let aside = [-way[1], way[0]];
    let middle = (low + high) / 2.0;
    let own = Motion { axes: [x, y, cross(x, y)], shift: [start[0] + aside[0] * middle, start[1] + aside[1] * middle, s.middle] };
    Some(Curved { item, place: base.after(&own) })
}
