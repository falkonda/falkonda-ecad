//! What is where something else is already. The bodies themselves are compared, not the boxes around them.

use crate::body::Body;
use crate::stand::Stood;
use crate::vector::{NOWHERE, Room, V, cross, depth, dot, moved, shared, sub, with};
use ecad_product::{Finding, Level, Place as Spotted, Whole};
use ecad_space::Place;
use std::sync::Arc;

/// Less than this is no matter, in millimetres: parts are never that exact.
const LITTLE: f32 = 0.15;
/// No more than this many are told of one pair of boards.
const MOST: usize = 12;

type Triangle = [V; 3];

/// A part, or the board itself.
struct Thing<'a> {
    board: usize,
    /// `None` for the board.
    footprint: Option<usize>,
    body: &'a Body,
    place: Place,
    room: Room,
}

impl Thing<'_> {
    fn name(&self) -> Option<&str> {
        Some(self.body.board.footprints[self.footprint?].reference())
    }

    /// Its triangles that reach into a room.
    fn within(&self, room: Room) -> Vec<(Room, Triangle)> {
        let mut out = Vec::new();
        let mut take = |t: Triangle| {
            let around = t.iter().fold(NOWHERE, |r, p| with(r, *p));
            if depth(around, room) >= 0.0 {
                out.push((around, t));
            }
        };
        let Some(footprint) = self.footprint else {
            let (body, half) = (&self.body.space.body, self.body.half());
            for z in [half, -half] {
                for t in &body.face.triangles {
                    take(t.map(|i| self.place.point([body.face.points[i as usize][0], body.face.points[i as usize][1], z])));
                }
            }
            for t in &body.walls.triangles {
                take(t.map(|i| self.place.point(body.walls.points[i as usize])));
            }
            return out;
        };
        for p in self.body.space.parts.iter().filter(|p| p.footprint as usize == footprint) {
            let place = self.place.after(&p.place);
            if let Some(solid) = p.source.as_ref().and_then(|s| self.body.shelf.get(s)).flatten() {
                for piece in &solid.pieces {
                    for t in &piece.triangles {
                        take(t.map(|i| place.point(piece.points[i as usize])));
                    }
                }
                continue;
            }
            // Only a box is known of it.
            let place = self.place.after(&p.room.place);
            let corner = |i: usize| place.point(std::array::from_fn(|k| if i >> k & 1 == 0 { p.room.min[k] } else { p.room.max[k] }));
            for [a, b, c, d] in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
                take([a, b, c].map(corner));
                take([a, c, d].map(corner));
            }
        }
        out
    }

    /// Whether a point is in a hole of the board, where nothing is in the way.
    fn is_hole(&self, p: V) -> bool {
        let Some(back) = self.place.back().filter(|_| self.footprint.is_none()) else { return false };
        let [x, y, _] = back.point(p);
        self.body.space.body.holes.iter().any(|h| {
            let (dx, dy) = (x - h.middle[0], y - h.middle[1]);
            let arm = (f32::hypot(h.along[0], h.along[1]) - h.radius).max(0.0);
            let long = f32::hypot(h.along[0], h.along[1]).max(1e-6);
            let along = (dx * h.along[0] + dy * h.along[1]) / long;
            let near = along.clamp(-arm, arm);
            let (nx, ny) = (h.along[0] / long * near, h.along[1] / long * near);
            f32::hypot(dx - nx, dy - ny) <= h.radius + 0.05
        })
    }
}

/// A point that an edge of one triangle and the other triangle share.
fn meets(a: &Triangle, b: &Triangle) -> Option<V> {
    let through = |edges: &Triangle, face: &Triangle| {
        let (u, v) = (sub(face[1], face[0]), sub(face[2], face[0]));
        let n = cross(u, v);
        (0..3).find_map(|i| {
            let (p, q) = (edges[i], edges[(i + 1) % 3]);
            let (from, to) = (dot(n, sub(p, face[0])), dot(n, sub(q, face[0])));
            if from * to >= 0.0 {
                return None;
            }
            let k = from / (from - to);
            let at: V = std::array::from_fn(|c| p[c] + k * (q[c] - p[c]));
            let w = sub(at, face[0]);
            let (uu, uv, vv, wu, wv) = (dot(u, u), dot(u, v), dot(v, v), dot(w, u), dot(w, v));
            let size = uv * uv - uu * vv;
            let (s, t) = ((uv * wv - vv * wu) / size, (uv * wu - uu * wv) / size);
            (s >= 0.0 && t >= 0.0 && s + t <= 1.0).then_some(at)
        })
    };
    through(a, b).or_else(|| through(b, a))
}

/// How deep two things are in each other, or `None` if they are not.
fn clash(a: &Thing, b: &Thing) -> Option<f32> {
    let room = shared(a.room, b.room);
    if depth(a.room, b.room) < LITTLE {
        return None;
    }
    let (mut first, mut second) = (a.within(room), b.within(room));
    // One of them a little smaller, so that what only touches doesn't count.
    let small = |thing: &Thing, all: &mut Vec<(Room, Triangle)>| {
        let [min, max] = thing.room;
        for (around, t) in all.iter_mut() {
            for p in t.iter_mut() {
                for k in 0..3 {
                    let (middle, half) = ((min[k] + max[k]) / 2.0, (max[k] - min[k]) / 2.0);
                    p[k] = middle + (p[k] - middle) * ((half - LITTLE) / half.max(1e-6)).max(0.0);
                }
            }
            *around = t.iter().fold(NOWHERE, |r, p| with(r, *p));
        }
    };
    if a.footprint.is_some() { small(a, &mut first) } else { small(b, &mut second) }
    first.sort_by(|x, y| x.0[0][0].total_cmp(&y.0[0][0]));
    second.sort_by(|x, y| x.0[0][0].total_cmp(&y.0[0][0]));
    let widest = first.iter().map(|f| f.0[1][0] - f.0[0][0]).fold(0.0, f32::max);
    let mut start = 0;
    for (r, t) in &second {
        while first.get(start).is_some_and(|f| f.0[0][0] + widest < r[0][0]) {
            start += 1;
        }
        for (other, f) in first[start..].iter().take_while(|f| f.0[0][0] <= r[1][0]) {
            if depth(*other, *r) >= 0.0
                && let Some(at) = meets(f, t)
                && !a.is_hole(at)
                && !b.is_hole(at)
            {
                return Some(depth(a.room, b.room));
            }
        }
    }
    None
}

fn things<'a>(bodies: &'a [Option<Arc<Body>>], stood: &Stood) -> Vec<Vec<Thing<'a>>> {
    let one = |board: usize| {
        let (Some(body), Some(place)) = (bodies[board].as_deref(), stood.places[board]) else { return Vec::new() };
        let ([a, b], half) = (body.space.body.bounds, body.half());
        let flat = moved(&place, [[a[0], a[1], -half], [b[0], b[1], half]]);
        let mut out = vec![Thing { board, footprint: None, body, place, room: flat }];
        let mut last = None;
        for p in body.space.parts.iter().filter(|p| !p.is_left_out) {
            let footprint = p.footprint as usize;
            if last.replace(footprint) == Some(footprint) {
                continue;
            }
            if let Some(room) = body.room(footprint) {
                let room = moved(&place.after(&p.room.place), room);
                out.push(Thing { board, footprint: Some(footprint), body, place, room });
            }
        }
        out
    };
    (0..bodies.len()).map(one).collect()
}

/// Parts and boards that are in the same place as something of another board.
pub fn clashes(whole: &Whole, bodies: &[Option<Arc<Body>>], stood: &Stood) -> Vec<Finding> {
    let all = things(bodies, stood);
    // A plug may be in the one that it is joined to, and may touch its board.
    let plugs = |a: &Thing, b: &Thing| {
        whole.links.iter().zip(&stood.joints).any(|(l, joint)| {
            let (Some([x, y]), Some(_)) = (l.ends, joint) else { return false };
            let is = |t: &Thing, e: (usize, usize)| {
                t.board == e.0 && t.footprint.is_none_or(|_| whole.part(e).is_some_and(|p| Some(&*p.reference) == t.name()))
            };
            (a.footprint.is_some() || b.footprint.is_some()) && (is(a, x) && is(b, y) || is(a, y) && is(b, x))
        })
    };
    let mut out = Vec::new();
    for i in 0..all.len() {
        for k in i + 1..all.len() {
            let mut found: Vec<(f32, &Thing, &Thing)> = Vec::new();
            for a in &all[i] {
                for b in &all[k] {
                    if depth(a.room, b.room) >= LITTLE
                        && !plugs(a, b)
                        && let Some(deep) = clash(a, b)
                    {
                        found.push((deep, a, b));
                    }
                }
            }
            found.sort_by(|a, b| b.0.total_cmp(&a.0));
            let joint = whole.links.iter().zip(&stood.joints).position(|(l, joint)| {
                joint.is_some() && l.ends.is_some_and(|[a, b]| [a.0, b.0] == [i, k] || [a.0, b.0] == [k, i])
            });
            let more = found.len().saturating_sub(MOST);
            for (n, (deep, a, b)) in found.into_iter().take(MOST).enumerate() {
                let mut f = says(whole, stood, joint, deep, a, b);
                if n + 1 == MOST && more > 0 {
                    f.says = format!("{}, and {more} more like this between the two boards", f.says);
                }
                out.push(f);
            }
        }
    }
    out
}

fn says(whole: &Whole, stood: &Stood, joint: Option<usize>, deep: f32, a: &Thing, b: &Thing) -> Finding {
    let name = |t: &Thing| match t.name() {
        Some(part) => format!("{part} of {}", whole.name(t.board)),
        None => format!("the board {}", whole.name(t.board)),
    };
    // The one with a name of its own comes first.
    let (a, b) = if a.footprint.is_none() { (b, a) } else { (a, b) };
    let gap = joint.and_then(|j| stood.joints[j]).and_then(|j| Some((j.gap?, j.is_guess)));
    let is_guess = [a, b].iter().any(|t| t.footprint.is_some_and(|f| t.body.is_guess(f))) || gap.is_some_and(|g| g.1);
    let is_laid = joint.is_none() && [a, b].iter().any(|t| whole.product.boards[t.board].spot.is_none());
    let place = |t: &Thing| Some((t.board, Spotted::Part(t.name()?.to_owned())));
    let help = match gap {
        Some((gap, _)) => format!("The boards are {gap:.1} mm apart. Move one of the two, or take plugs that are at least {deep:.1} mm higher"),
        None if is_laid => "Say where the boards are in the case".to_owned(),
        None => format!("Move one of the two by {deep:.1} mm"),
    };
    let help = if is_guess { format!("{help}. Part of this is an estimate: a field Height on the part, or the distance of the boards, makes it sure") } else { help };
    let first = name(a);
    let first = first[..1].to_uppercase() + &first[1..];
    let key = format!("clash: {} – {}", name(a), name(b));
    Finding {
        level: if is_guess || is_laid { Level::Doubt } else { Level::Wrong },
        kind: "clash",
        link: joint,
        says: format!("{first} and {} are in the same place, {deep:.1} mm deep", name(b)),
        help,
        places: [a, b].into_iter().filter_map(place).collect(),
        wires: Vec::new(),
        fix: None,
        is_accepted: whole.product.accepted.contains(&key),
        key,
    }
}
