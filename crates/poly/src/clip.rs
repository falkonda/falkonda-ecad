// Made from KiCad's source and changed, 2026. Copyright The KiCad Developers, GPL-3.0-or-later; see NOTICES.txt.
//! Joining, cutting and growing, on top of Clipper2, the library KiCad uses.

use crate::fracture::split_at_bridges;
use crate::{PolySet, Polygon, Ring, ring_area, segments_for};
use clipper2_rust::core::{FillRule, Path64, Paths64, Point64};
use clipper2_rust::engine::ClipType;
use clipper2_rust::engine_public::{Clipper64, PolyTree64};
use clipper2_rust::offset::{ClipperOffset, EndType, JoinType};
use ecad_geom::{Nm, Pt, pt};
use std::f64::consts::PI;

/// What growing does to corners.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Corners {
    /// Corners stay, even as long spikes.
    AllowAcute,
    /// Very sharp corners are cut off, others stay.
    ChamferAcute,
    /// As [`Corners::ChamferAcute`]: KiCad treats the two alike.
    RoundAcute,
    ChamferAll,
    RoundAll,
    /// Round, and never further inside the circle than `max_error` and [`SPARE`]. With
    /// [`Corners::RoundAll`] it can be more, as the number of sides is rounded.
    RoundOutside,
}

/// What a round corner may lose beyond `max_error`: most of the 500 nm that KiCad adds around
/// copper. The rest is for points that are rounded to whole nanometres.
const SPARE: f64 = 490.0;

/// How many sides a round corner gets, all the way round.
fn sides(radius: Nm, corners: Corners, max_error: Nm) -> i32 {
    let sides = segments_for(radius, max_error, 360.0).max(6);
    let is_short = corners == Corners::RoundOutside && lost(radius, sides) > max_error as f64 + SPARE;
    sides + i32::from(is_short)
}

/// How far the middle of a side is inside the circle.
fn lost(radius: Nm, sides: i32) -> f64 {
    radius as f64 * (1.0 - (PI / sides as f64).cos())
}

fn path(ring: &[Pt], clockwise: bool) -> Path64 {
    let points = ring.iter().map(|p| Point64::new(p.x as i64, p.y as i64));
    if (ring_area(ring) >= 0.0) == clockwise { points.collect() } else { points.rev().collect() }
}

fn ring(path: &Path64) -> Ring {
    let mut ring: Ring = path.iter().map(|p| pt(p.x as Nm, p.y as Nm)).collect();
    ring.dedup();
    ring
}

fn polygon_paths(p: &Polygon) -> Paths64 {
    p.rings().enumerate().map(|(i, r)| path(r, i == 0)).collect()
}

fn paths(set: &PolySet) -> Paths64 {
    // Small rings are quick for Clipper, so looking for bridges would not pay off.
    const LARGE: usize = 1024;
    let mut out = Vec::new();
    for p in &set.polygons {
        if p.holes.is_empty()
            && p.outline.len() >= LARGE
            && let Some(rings) = split_at_bridges(&p.outline)
        {
            let flip = ring_area(&p.outline) < 0.0;
            out.extend(rings.iter().map(|r| path(r, (ring_area(r) >= 0.0) != flip)));
        } else {
            out.extend(polygon_paths(p));
        }
    }
    out
}

fn import(tree: &PolyTree64) -> PolySet {
    let mut set = PolySet::new();
    for &node in tree.root().children() {
        import_polygon(tree, node, &mut set);
    }
    set
}

/// Polygons that lie in a hole come before the one with the hole.
fn import_polygon(tree: &PolyTree64, node: usize, set: &mut PolySet) {
    let mut polygon = Polygon::new(ring(tree.nodes[node].polygon()));
    for &hole in tree.nodes[node].children() {
        polygon.holes.push(ring(tree.nodes[hole].polygon()));
        for &inner in tree.nodes[hole].children() {
            import_polygon(tree, inner, set);
        }
    }
    set.polygons.push(polygon);
}

impl PolySet {
    fn combine(&mut self, how: ClipType, other: &PolySet) {
        let mut clipper = Clipper64::new();
        clipper.add_subject(&paths(self));
        clipper.add_clip(&paths(other));
        let mut tree = PolyTree64::new();
        clipper.execute_tree(how, FillRule::NonZero, &mut tree, &mut Paths64::new());
        *self = import(&tree);
    }

    pub fn union(&mut self, other: &PolySet) {
        self.combine(ClipType::Union, other);
    }

    pub fn subtract(&mut self, other: &PolySet) {
        self.combine(ClipType::Difference, other);
    }

    pub fn intersect(&mut self, other: &PolySet) {
        self.combine(ClipType::Intersection, other);
    }

    pub fn xor(&mut self, other: &PolySet) {
        self.combine(ClipType::Xor, other);
    }

    /// Joins polygons that touch or overlap, and splits those that cross themselves.
    pub fn simplify(&mut self) {
        self.split_waists();
        self.combine(ClipType::Union, &PolySet::new());
    }

    /// Grows the set by `amount`, or shrinks it when negative. Round corners stay within
    /// `max_error` of the true ones.
    pub fn inflate(&mut self, amount: Nm, corners: Corners, max_error: Nm) {
        *self = import(&self.offset(amount, corners, max_error));
    }

    /// [`PolySet::inflate`], and joins what then touches.
    pub fn inflate_joined(&mut self, amount: Nm, corners: Corners, max_error: Nm) {
        let mut grown = Paths64::new();
        self.offsetter(amount, corners, max_error).execute(amount as f64, &mut grown);
        let mut clipper = Clipper64::new();
        clipper.set_preserve_collinear(false);
        clipper.add_subject(&grown);
        let mut tree = PolyTree64::new();
        clipper.execute_tree(ClipType::Union, FillRule::Positive, &mut tree, &mut Paths64::new());
        *self = import(&tree);
    }

    fn offset(&self, amount: Nm, corners: Corners, max_error: Nm) -> PolyTree64 {
        let mut tree = PolyTree64::new();
        self.offsetter(amount, corners, max_error).execute_tree(amount as f64, &mut tree);
        tree
    }

    fn offsetter(&self, amount: Nm, corners: Corners, max_error: Nm) -> ClipperOffset {
        let (join, miter_limit) = match corners {
            Corners::AllowAcute => (JoinType::Miter, 10.0),
            Corners::ChamferAcute | Corners::RoundAcute => (JoinType::Miter, 2.0),
            Corners::ChamferAll => (JoinType::Square, 2.0),
            Corners::RoundAll | Corners::RoundOutside => (JoinType::Round, 2.0),
        };
        let mut offset = ClipperOffset::new_default();
        for p in &self.polygons {
            offset.add_paths(&polygon_paths(p), join, EndType::Polygon);
        }
        let size = amount.saturating_abs();
        offset.set_arc_tolerance(lost(size, sides(size, corners, max_error)));
        offset.set_miter_limit(miter_limit);
        // Outlines run one way and holes the other, so nothing is ever inside a negative time.
        offset.set_non_negative_input(true);
        offset
    }

    /// [`PolySet::inflate`] for polygons whose holes are cut open.
    pub fn inflate_fractured(&mut self, amount: Nm, corners: Corners, max_error: Nm) {
        self.unfracture();
        self.inflate(amount, corners, max_error);
        self.fracture();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How near the grown outline of a triangle comes to it.
    fn nearest(amount: Nm, corners: Corners, max_error: Nm) -> f64 {
        let far = pt(3_000_000, 0);
        let mut set = PolySet::from(vec![pt(0, 0), far, pt(3_000_000, 2_000_000)]);
        set.inflate(amount, corners, max_error);
        let ring = &set.polygons[0].outline;
        let sides = ring.iter().zip(ring.iter().cycle().skip(1));
        let middles = sides.map(|(a, b)| (*a + *b).vec().scaled(0.5) - far.vec());
        middles.filter(|m| m.x >= 0.0 && m.y <= 0.0).map(|m| m.length()).fold(f64::MAX, f64::min)
    }

    #[test]
    fn round_corners_keep_the_gap() {
        // KiCad's number of sides is too low here, by 80 nm.
        assert!(nearest(310_500, Corners::RoundAll, 10_000) < 299_930.0);
        for max_error in [2_000, 5_000, 10_000, 25_000] {
            for gap in (50_000..1_500_000).step_by(1_700) {
                let near = nearest(gap + 500 + max_error, Corners::RoundOutside, max_error);
                assert!(near >= gap as f64, "{near} instead of {gap}");
            }
        }
    }
}
