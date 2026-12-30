//! Draws the cables: each wire from its pin to its pin, in the colour that people expect.

use crate::plug::Mouth;
use crate::stand::Stood;
use ecad_space::vector::{V, add, cross, length, mul, normal, sub};
use ecad_product::{Whole, family};
use ecad_roles::NetKind;
use ecad_solid::{Material, Piece, Solid};

/// The sides of a wire.
const SIDES: usize = 10;
const STEPS: usize = 40;
const COLORS: [[f32; 3]; 6] =
    [[0.93, 0.78, 0.16], [0.20, 0.58, 0.33], [0.20, 0.42, 0.75], [0.90, 0.90, 0.88], [0.88, 0.47, 0.14], [0.50, 0.34, 0.62]];

/// The way of a wire that is this long, if it has to be longer than the straight way at all.
fn way(ends: [V; 2], outs: [V; 2], length_mm: f32) -> Vec<V> {
    let curve = |pull: f32| -> Vec<V> {
        let [a, b] = ends;
        let (c, d) = (add(a, mul(outs[0], pull)), add(b, mul(outs[1], pull)));
        (0..=STEPS)
            .map(|i| {
                let t = i as f32 / STEPS as f32;
                let k = [(1.0 - t).powi(3), 3.0 * t * (1.0 - t).powi(2), 3.0 * t * t * (1.0 - t), t.powi(3)];
                [a, b, c, d].iter().zip([k[0], k[3], k[1], k[2]]).fold([0.0; 3], |s, (p, k)| add(s, mul(*p, k)))
            })
            .collect()
    };
    let long = |all: &[V]| all.windows(2).map(|w| length(sub(w[1], w[0]))).sum::<f32>();
    let straight = length(sub(ends[1], ends[0]));
    // Not more of a loop than one likes to look at.
    let most = (2.0 * straight).max(60.0);
    let (mut low, mut high) = (2.0, most);
    for _ in 0..20 {
        let pull = (low + high) / 2.0;
        if long(&curve(pull)) < length_mm { low = pull } else { high = pull }
    }
    curve(low)
}

fn tube(points: &[V], radius: f32, color: [f32; 3]) -> Piece {
    let material = Material { color, opacity: 1.0, metal: false, roughness: 0.45 };
    let mut out = Piece { material, ..Piece::default() };
    let along = |i: usize| normal(sub(points[(i + 1).min(points.len() - 1)], points[i.saturating_sub(1)]));
    let first = along(0);
    let mut side = normal(cross(first, if first[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] }));
    for (i, p) in points.iter().enumerate() {
        let t = along(i);
        // The side turns with the wire and never twists.
        let up = normal(cross(t, side));
        side = cross(up, t);
        for k in 0..SIDES {
            let (sin, cos) = (std::f32::consts::TAU * k as f32 / SIDES as f32).sin_cos();
            let n = add(mul(side, cos), mul(up, sin));
            out.points.push(add(*p, mul(n, radius)));
            out.normals.push(n);
        }
        if i > 0 {
            let (a, b) = (((i - 1) * SIDES) as u32, (i * SIDES) as u32);
            for k in 0..SIDES as u32 {
                let l = (k + 1) % SIDES as u32;
                out.triangles.extend([[a + k, a + l, b + l], [a + k, b + l, b + k]]);
            }
        }
    }
    // Both ends are closed, so that it is a body.
    for (i, sign) in [(0, -1.0), (points.len() - 1, 1.0)] {
        let first = out.points.len() as u32;
        let ring = i * SIDES;
        for k in ring..ring + SIDES {
            let p = out.points[k];
            out.points.push(p);
            out.normals.push(mul(along(i), sign));
        }
        for k in 1..SIDES as u32 - 1 {
            let t = [first, first + k, first + k + 1];
            out.triangles.push(if sign > 0.0 { t } else { [t[0], t[2], t[1]] });
        }
    }
    out
}

/// All cables of a product as they hang between the boards, with their names.
pub fn cables(whole: &Whole, stood: &Stood) -> Vec<(String, Solid)> {
    let mut all = Vec::new();
    for (i, link) in whole.product.links.iter().enumerate() {
        let (Some(cable), Some(mouths)) = (link.cable(), stood.mouths.get(i).and_then(Option::as_ref)) else { continue };
        let mut out = Solid::default();
        let seen = &whole.links[i];
        let pitch = |m: &Mouth| {
            let at: Vec<[f32; 2]> = m.pins.iter().map(|p| p.1).collect();
            let far = |a: &[f32; 2], b: &[f32; 2]| f32::hypot(a[0] - b[0], a[1] - b[1]);
            let all = at.iter().enumerate().flat_map(|(k, a)| at[..k].iter().map(move |b| far(a, b)));
            all.filter(|d| *d > 0.05).fold(2.5, f32::min)
        };
        let copper = cable.wire_mm2.unwrap_or(family::WIRES[1].0) as f32;
        // The copper with its insulation, but no thicker than the plug leaves room for.
        let radius = ((copper / std::f32::consts::PI).sqrt() * 1.12 + 0.3).min(0.46 * mouths.iter().map(pitch).fold(9.0, f32::min));
        let mut next = 0;
        for w in &seen.wires {
            let ends = [mouths[0].pin(&w.numbers[0]), mouths[1].pin(&w.numbers[1])];
            let [Some(a), Some(b)] = ends else { continue };
            let nets = whole.nets_of(seen, w);
            let kind = nets.iter().flatten().filter_map(|n| whole.net(*n)).map(|n| n.kind).find(|k| *k != NetKind::Signal);
            let color = match kind {
                Some(NetKind::Ground) => [0.07, 0.07, 0.08],
                Some(NetKind::Supply) => [0.80, 0.12, 0.10],
                _ => {
                    next += 1;
                    COLORS[(next - 1) % COLORS.len()]
                }
            };
            let outs = [mouths[0].axes[2], mouths[1].axes[2]];
            out.pieces.push(tube(&way([a, b], outs, cable.length_mm as f32), radius, color));
        }
        all.push((format!("Cable {}", link.title()), out));
    }
    all
}
