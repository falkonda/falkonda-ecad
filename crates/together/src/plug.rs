//! Which way a plug opens, and where its pins are as one sees them who looks into it.

use crate::body::Body;
use ecad_space::vector::{V, add, cross, dot, middle, mul, sub};
use ecad_product::family::{Half, family, half, pitch};
use ecad_product::{Part, is_contact};
use ecad_space::Place;

/// The opening of a plug, in the coordinates of its board.
#[derive(Clone, PartialEq, Debug)]
pub struct Mouth {
    /// In the middle of its pins, on the board, or as high as the middle of the opening if that looks to the side.
    pub at: V,
    /// To the right, up and towards the one who looks into it.
    pub axes: [V; 3],
    /// The numbers of its pins, with their places to the right and up from the middle.
    pub pins: Vec<(String, [f32; 2])>,
    /// How far the opening is from `at`, or, for pins, the body that they stand in.
    pub depth: f32,
    /// How far the whole plug reaches from `at`.
    pub reach: f32,
    pub is_sideways: bool,
    pub half: Half,
    /// Nothing says for sure how large it is.
    pub is_guess: bool,
}

/// Pins of usual headers reach so far out of their body, in millimetres.
const PINS: f32 = 6.0;

/// Whether it opens to the side and not away from the board.
fn is_sideways(body: &Body, footprint: usize, pads: V, room: V) -> bool {
    let f = &body.board.footprints[footprint];
    let name = f.lib_id.to_uppercase();
    if ["VERTICAL", "STRAIGHT"].iter().any(|w| name.contains(w)) {
        return false;
    }
    if ["HORIZONTAL", "ANGLED", "RIGHTANGLE", "RIGHT_ANGLE", "SIDEENTRY"].iter().any(|w| name.contains(w)) {
        return true;
    }
    // Its body is beside its pins and reaches the edge of the board.
    let way = sub(room, pads);
    let [min, max] = body.space.body.bounds;
    let Some(own) = body.room(footprint) else { return false };
    let place = footprint_place(body, footprint);
    let [a, b] = ecad_space::vector::moved(&place, own);
    let (x, y) = (way[0], way[1]);
    let (axis, step) = if x.abs() > y.abs() { (0, x) } else { (1, y) };
    let is_beside = step.abs() > 0.15 * (b[axis] - a[axis]);
    let is_at_edge = if step > 0.0 { b[axis] > max[axis] - 1.0 } else { a[axis] < min[axis] + 1.0 };
    is_beside && is_at_edge
}

/// From the coordinates of a footprint to those of its board.
fn footprint_place(body: &Body, footprint: usize) -> Place {
    let part = body.space.parts.iter().find(|p| p.footprint as usize == footprint);
    if let Some(p) = part {
        return p.room.place;
    }
    // It has no body, so it doesn't matter how it is turned.
    let f = &body.board.footprints[footprint];
    let [x, y] = body.space.at(f.transform.translate);
    if Body::is_behind(f) {
        return Place::shift([x, y, -body.half()]).after(&Place::turn(0, 180.0));
    }
    Place::shift([x, y, body.half()])
}

/// The opening of a plug. `is_behind` tells that its pins are used on the other side of the board than the drawing
/// says, as with headers whose pins go through a shield. `None` if it has no pins.
pub fn mouth(body: &Body, part: &Part, is_behind: bool) -> Option<Mouth> {
    let footprint = body.footprint(&part.reference)?;
    let f = &body.board.footprints[footprint];
    let is_back = Body::is_behind(f) != is_behind;
    let up: V = [0.0, 0.0, if is_back { -1.0 } else { 1.0 }];
    let face = up[2] * body.half();
    let mut pads: Vec<(String, V)> = Vec::new();
    for p in f.pads.iter().filter(|p| is_contact(&p.number)) {
        if !pads.iter().any(|o| o.0 == p.number) {
            let [x, y] = body.space.at(p.position);
            pads.push((p.number.clone(), [x, y, face]));
        }
    }
    if pads.is_empty() {
        return None;
    }
    let room = body.room(footprint);
    let place = footprint_place(body, footprint);
    // The middle between the outermost ones, also where a row is not full.
    let around = pads.iter().fold(ecad_space::vector::NOWHERE, |r, p| ecad_space::vector::with(r, p.1));
    let at = mul(add(around[0], around[1]), 0.5);
    let half = half(part);
    let stacks = family(part).is_some_and(|f| f.stacks);
    let pitch = pitch(part).unwrap_or(2.54) as f32;
    let tall = room.map_or(3.0, |r| r[1][2].max(0.5));
    let is_guess = room.is_none() || body.is_guess(footprint);

    let room_at = room.map(|r| place.point(mul(add(r[0], r[1]), 0.5)));
    let sideways = room_at.filter(|r| !is_behind && is_sideways(body, footprint, at, *r));
    let Some(room_at) = sideways else {
        // Seen from outside: x runs to the right on the front, and to the left on the back.
        let axes = [[up[2], 0.0, 0.0], [0.0, 1.0, 0.0], up];
        let depth = if stacks && half == Half::Pins && pitch >= 1.0 { pitch.min(tall) } else { tall };
        return Some(Mouth { pins: seen(&pads, at, &axes), at, axes, depth, reach: tall, is_sideways: false, half, is_guess });
    };
    // Straight along one of the axes of the footprint.
    let way = sub(room_at, middle(pads.iter().map(|p| p.1)));
    let ways = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0]].map(|w| place.direction(w));
    let out = ways.into_iter().max_by(|a, b| dot(*a, way).total_cmp(&dot(*b, way)))?;
    let axes = [cross(up, out), up, out];
    let own = ecad_space::vector::moved(&place, room?);
    let far = (0..8).map(|i| dot(sub(std::array::from_fn(|k| own[i >> k & 1][k]), at), out));
    let reach = far.fold(0.0, f32::max);
    let depth = if stacks && half == Half::Pins { (reach - PINS).max(0.5) } else { reach };
    // Pins further from the edge are bent over the others, and so higher.
    let pins = pads.iter().map(|(n, p)| (n.clone(), [dot(sub(*p, at), axes[0]), -dot(sub(*p, at), out)])).collect();
    let at = add(at, mul(up, tall / 2.0));
    Some(Mouth { pins, at, axes, depth, reach, is_sideways: true, half, is_guess: true })
}

fn seen(pads: &[(String, V)], at: V, axes: &[V; 3]) -> Vec<(String, [f32; 2])> {
    pads.iter().map(|(n, p)| (n.clone(), [dot(sub(*p, at), axes[0]), dot(sub(*p, at), axes[1])])).collect()
}

impl Mouth {
    /// Where a pin is, on the plane of the opening.
    pub fn pin(&self, number: &str) -> Option<V> {
        let (_, [a, b]) = self.pins.iter().find(|p| p.0 == number)?;
        let on = add(add(self.at, mul(self.axes[0], *a)), mul(self.axes[1], *b));
        Some(add(on, mul(self.axes[2], self.depth)))
    }

    /// The same plug on a board that was put somewhere.
    pub fn moved(&self, place: &Place) -> Mouth {
        Mouth { at: place.point(self.at), axes: self.axes.map(|a| place.direction(a)), ..self.clone() }
    }
}
