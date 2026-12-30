//! The bare board as an exact solid: flat faces, and true cylinders for round edges and holes.

use crate::file::{File, Id, P3};
use ecad_board::{Board, Geometry, Layer};
use ecad_geom::{Pt, Rect};
use ecad_poly::angle::rotated;
use ecad_space::{Hole, Space};

/// So far may a corner be from the circle that it belongs to, in mm.
const NEAR: f64 = 0.012;

type P2 = [f64; 2];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Circle {
    pub center: P2,
    pub radius: f64,
}

/// One piece of a closed line. The next one begins where it ends.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Piece {
    Line(P2),
    /// Starts here, and goes around the centre to the left or to the right.
    Arc(P2, Circle, bool),
    /// All the way around.
    Whole(Circle, bool),
}

impl Piece {
    fn start(&self) -> P2 {
        match self {
            Piece::Line(p) | Piece::Arc(p, ..) => *p,
            Piece::Whole(c, _) => [c.center[0] + c.radius, c.center[1]],
        }
    }
}

/// Finds the curves again that a line of straight pieces was made from.
pub fn pieces(ring: &[P2], circles: &[Circle]) -> Vec<Piece> {
    let n = ring.len();
    let on = |i: usize| {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        circles.iter().position(|c| {
            let off = |p: P2| ((p[0] - c.center[0]).hypot(p[1] - c.center[1]) - c.radius).abs();
            let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            // A straight cut across the circle has its middle far inside.
            off(a) < NEAR && off(b) < NEAR && off(middle) < 2.0 * NEAR
        })
    };
    let own: Vec<Option<usize>> = (0..n).map(on).collect();
    let left = |a: P2, b: P2, c: &Circle| {
        let (u, v) = ([a[0] - c.center[0], a[1] - c.center[1]], [b[0] - c.center[0], b[1] - c.center[1]]);
        u[0] * v[1] - u[1] * v[0] > 0.0
    };
    if let Some(c) = own[0].filter(|_| own.iter().all(|o| *o == own[0])) {
        return vec![Piece::Whole(circles[c], left(ring[0], ring[1], &circles[c]))];
    }
    // Begins where one curve ends, so that none is cut in two.
    let begin = (0..n).find(|&i| own[i].is_none() || own[i] != own[(i + n - 1) % n]).unwrap_or(0);
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let at = (begin + i) % n;
        let mut length = 1;
        while own[at].is_some() && i + length < n && own[(at + length) % n] == own[at] {
            length += 1;
        }
        let (a, b) = (ring[at], ring[(at + length) % n]);
        out.push(match own[at].map(|c| &circles[c]) {
            // Two corners may lie on a circle by chance.
            Some(c) if length > 1 => {
                let way = left(a, ring[(at + 1) % n], c);
                arc(a, b, c, way).map_or(Piece::Line(a), |c| Piece::Arc(a, c, way))
            }
            _ => Piece::Line(a),
        });
        i += length;
    }
    out
}

/// The circle through both ends that is nearest to the given one.
fn arc(a: P2, b: P2, c: &Circle, left: bool) -> Option<Circle> {
    let angle = |p: P2| (p[1] - c.center[1]).atan2(p[0] - c.center[0]);
    let turn = if left { angle(b) - angle(a) } else { angle(a) - angle(b) };
    let turn = turn.rem_euclid(std::f64::consts::TAU) * if left { 0.5 } else { -0.5 };
    let (sin, cos) = (angle(a) + turn).sin_cos();
    let m = [c.center[0] + c.radius * cos, c.center[1] + c.radius * sin];
    let (p, q) = ([a[0] - m[0], a[1] - m[1]], [b[0] - m[0], b[1] - m[1]]);
    let det = 2.0 * (p[0] * q[1] - p[1] * q[0]);
    if det.abs() < 1e-12 {
        return None;
    }
    let (pp, qq) = (p[0] * p[0] + p[1] * p[1], q[0] * q[0] + q[1] * q[1]);
    let x = (q[1] * pp - p[1] * qq) / det;
    let y = (p[0] * qq - q[0] * pp) / det;
    Some(Circle { center: [m[0] + x, m[1] + y], radius: x.hypot(y) })
}

/// The circles that parts of the board's edge lie on.
fn circles(board: &Board, holes: &[Hole], at: impl Fn(P2) -> P2) -> Vec<Circle> {
    let mut out = Vec::new();
    let mut add = |x: f64, y: f64, r: f64| {
        let c = Circle { center: at([x, y]), radius: r * 1e-6 };
        if c.radius > 0.0 && !out.contains(&c) {
            out.push(c);
        }
    };
    let shapes = board.shapes.iter().chain(board.footprints.iter().flat_map(|f| &f.shapes));
    for s in shapes.filter(|s| s.layers.contains(Layer::EDGE)) {
        match &s.geometry {
            Geometry::Circle { center, radius } => add(center.x as f64, center.y as f64, *radius as f64),
            Geometry::Arc(a) => {
                if let Some(c) = a.circle() {
                    add(c.center.x, c.center.y, c.radius);
                }
            }
            Geometry::Rect { a, b, radius, angle } if *radius > 0 => {
                let r = Rect::of([*a, *b]);
                let d = *radius;
                for x in [r.min.x + d, r.max.x - d] {
                    for y in [r.min.y + d, r.max.y - d] {
                        let p = rotated(Pt { x, y } - *a, angle.0) + *a;
                        add(p.x as f64, p.y as f64, d as f64);
                    }
                }
            }
            _ => {}
        }
    }
    for h in holes.iter().filter(|h| h.in_outline) {
        out.extend(ends(h).map(|center| Circle { center, radius: f64::from(h.radius) }));
    }
    out
}

/// The middles of the two round ends. The same twice if it is a round hole.
fn ends(h: &Hole) -> [P2; 2] {
    let (m, a) = (h.middle.map(f64::from), h.along.map(f64::from));
    let (length, radius) = (a[0].hypot(a[1]), f64::from(h.radius));
    let part = if length - radius > 1e-4 { (length - radius) / length } else { 0.0 };
    [[m[0] + a[0] * part, m[1] + a[1] * part], [m[0] - a[0] * part, m[1] - a[1] * part]]
}

/// The edge of a hole, to the right around it so that the board is on the left.
fn hole(h: &Hole) -> Vec<Piece> {
    let radius = f64::from(h.radius);
    let [a, b] = ends(h);
    if a == b {
        return vec![Piece::Whole(Circle { center: a, radius }, false)];
    }
    let (x, y) = (a[0] - b[0], a[1] - b[1]);
    let k = radius / x.hypot(y);
    // To the left of the way from b to a.
    let side = [-y * k, x * k];
    let off = |p: P2, s: f64| [p[0] + s * side[0], p[1] + s * side[1]];
    vec![
        Piece::Line(off(b, 1.0)),
        Piece::Arc(off(a, 1.0), Circle { center: a, radius }, false),
        Piece::Line(off(a, -1.0)),
        Piece::Arc(off(b, -1.0), Circle { center: b, radius }, false),
    ]
}

/// The solids of the board. Usually it is one.
pub fn solids(f: &mut File, board: &Board, space: &Space, with_vias: bool) -> Vec<Id> {
    let zero = space.origin;
    let flat = |p: P2| [(p[0] - zero.x as f64) * 1e-6, (zero.y as f64 - p[1]) * 1e-6];
    let body = &space.body;
    let circles = circles(board, &body.holes, flat);
    let half = f64::from(body.thickness) / 2.0;
    let drilled = body.holes.iter().filter(|h| !h.in_outline && h.opens == [true; 2]);
    let drilled: Vec<&Hole> = drilled.filter(|h| with_vias || !h.is_via).collect();
    let mut out = Vec::new();
    for p in &body.area.polygons {
        let mut rings: Vec<Vec<Piece>> = Vec::new();
        for (i, ring) in p.rings().enumerate() {
            // y goes the other way here, and the board has to be on the left.
            let mut points: Vec<P2> = ring.iter().map(|p| flat([p.x as f64, p.y as f64])).collect();
            points.dedup();
            if points.len() < 3 {
                continue;
            }
            if (area(&points) > 0.0) != (i == 0) {
                points.reverse();
            }
            rings.push(pieces(&points, &circles));
        }
        let inside = drilled.iter().filter(|h| {
            let [x, y] = h.middle.map(|v| (f64::from(v) * 1e6).round() as i32);
            p.contains(Pt { x: zero.x + x, y: zero.y - y })
        });
        rings.extend(inside.map(|h| hole(h)));
        if !rings.is_empty() {
            out.push(solid(f, &rings, half, "Board"));
        }
    }
    out
}

fn area(ring: &[P2]) -> f64 {
    let next = ring.iter().cycle().skip(1);
    ring.iter().zip(next).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum::<f64>() / 2.0
}

/// Goes straight up from `-half` to `half` over an area.
pub fn solid(f: &mut File, rings: &[Vec<Piece>], half: f64, name: &str) -> Id {
    let mut faces = Vec::new();
    let mut caps: [Vec<Id>; 2] = Default::default();
    for ring in rings {
        let at = |p: P2, z: f64| -> P3 { [p[0], p[1], z] };
        let levels = [-half, half];
        let starts: Vec<P2> = ring.iter().map(Piece::start).collect();
        let corners: Vec<[Id; 2]> = starts.iter().map(|p| levels.map(|z| f.vertex(at(*p, z)))).collect();
        let upright: Vec<Id> =
            starts.iter().zip(&corners).map(|(p, c)| f.straight(*c, levels.map(|z| at(*p, z)))).collect();
        // Each with whether it runs along the ring.
        let mut along: [Vec<(Id, bool)>; 2] = Default::default();
        for (i, piece) in ring.iter().enumerate() {
            let next = (i + 1) % ring.len();
            let [low, high] = [0, 1].map(|side| {
                let (ends, z) = ([corners[i][side], corners[next][side]], levels[side]);
                match piece {
                    Piece::Line(_) => (f.straight(ends, [at(starts[i], z), at(starts[next], z)]), true),
                    Piece::Arc(_, c, left) => (f.round(ends, at(c.center, z), c.radius, *left), true),
                    Piece::Whole(c, left) => (f.round(ends, at(c.center, z), c.radius, true), *left),
                }
            });
            let around = f.ring(&[low, (upright[next], true), (high.0, !high.1), (upright[i], false)]);
            faces.push(match piece {
                Piece::Line(a) => {
                    let b = starts[next];
                    f.flat(at(*a, -half), [b[1] - a[1], a[0] - b[0], 0.0], &[around])
                }
                Piece::Arc(_, c, left) | Piece::Whole(c, left) => {
                    f.wall(at(c.center, -half), c.radius, *left, around)
                }
            });
            along[0].push(low);
            along[1].push(high);
        }
        let below: Vec<_> = along[0].iter().rev().map(|(e, way)| (*e, !way)).collect();
        caps[0].push(f.ring(&below));
        caps[1].push(f.ring(&along[1]));
    }
    faces.push(f.flat([0.0, 0.0, -half], [0.0, 0.0, -1.0], &caps[0]));
    faces.push(f.flat([0.0, 0.0, half], [0.0, 0.0, 1.0], &caps[1]));
    let shell = f.add(&format!("CLOSED_SHELL('',({}))", crate::file::refs(faces)));
    f.add(&format!("MANIFOLD_SOLID_BREP('{name}',#{shell})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_curves_again() {
        let c = Circle { center: [0.0, 0.0], radius: 2.0 };
        let on = |k: usize| {
            let (sin, cos) = (k as f64 * std::f64::consts::PI / 16.0).sin_cos();
            [2.0 * cos, 2.0 * sin]
        };
        let ring: Vec<P2> = (0..32).map(on).collect();
        assert_eq!(pieces(&ring, &[c]), [Piece::Whole(c, true)]);
        let back: Vec<P2> = ring.iter().rev().copied().collect();
        assert_eq!(pieces(&back, &[c]), [Piece::Whole(c, false)]);
        // A quarter with the corner between its ends, begun in the middle of the curve.
        let mut quarter: Vec<P2> = (4..=8).map(on).collect();
        quarter.push([0.0, 0.0]);
        quarter.extend((0..4).map(on));
        let found = pieces(&quarter, &[c]);
        assert_eq!(found.len(), 3, "{found:?}");
        let arcs: Vec<_> = found.iter().filter(|p| matches!(p, Piece::Arc(..))).collect();
        let [Piece::Arc(a, circle, true)] = arcs.as_slice() else { panic!("{found:?}") };
        assert_eq!(*a, on(0));
        assert!((circle.radius - 2.0).abs() < 1e-9 && circle.center[0].abs() < 1e-9);
        // Nothing is made up.
        assert!(pieces(&quarter, &[]).iter().all(|p| matches!(p, Piece::Line(_))));
    }
}
