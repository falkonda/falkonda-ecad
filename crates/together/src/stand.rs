//! Finds a place for each board. Boards whose plugs sit in each other have only one; the others are laid beside
//! them, on the side of the plug that their cable goes to, unless somebody has said where they are.

use crate::body::Body;
use crate::plug::{Mouth, mouth};
use ecad_space::vector::{NOWHERE, Room, V, add, both, depth, dot, length, moved, mul, sub};
use ecad_product::family::{Half, family};
use ecad_product::meet::Fit;
use ecad_product::{By, Finding, Level, Place as Spotted, Spot, Whole};
use ecad_space::Place;
use std::sync::Arc;

/// Room between boards that only a cable joins, in millimetres.
const APART: f32 = 25.0;
/// Pins may be this far beside each other and still go in, in millimetres.
const LOOSE: f32 = 0.35;

/// How one plug sits in the other.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Joint {
    /// Between the two boards, from face to face. `None` if the boards don't lie over each other.
    pub gap: Option<f32>,
    /// That comes from usual sizes and not from the parts themselves or from somebody.
    pub is_guess: bool,
}

/// Where everything is.
#[derive(Clone, Debug, Default)]
pub struct Stood {
    /// From the coordinates of each board to those of the product. `None` for one that is no board yet.
    pub places: Vec<Option<Place>>,
    /// Boards with the same number are plugged together and move as one.
    pub groups: Vec<usize>,
    /// For each link that is no cable.
    pub joints: Vec<Option<Joint>>,
    /// The openings of both plugs of each link, on their boards in the product.
    pub mouths: Vec<Option<[Mouth; 2]>>,
    /// Plugs that can't all be in each other at once.
    pub findings: Vec<Finding>,
}

fn finding(whole: &Whole, level: Level, kind: &'static str, link: usize, says: String, help: String) -> Finding {
    let key = format!("{kind}: {}", whole.product.links[link].title());
    let is_accepted = whole.product.accepted.contains(&key);
    let ends = whole.links[link].ends;
    let places = ends.into_iter().flatten().filter_map(|(b, p)| Some((b, Spotted::Part(whole.part((b, p))?.reference.clone()))));
    Finding { level, kind, link: Some(link), says, help, places: places.collect(), wires: Vec::new(), fix: None, key, is_accepted }
}

/// The place of a board whose plug `b` sits in `a`, for a first board that lies at zero.
fn mate(a: &Mouth, b: &Mouth, pairs: &[[String; 2]], gap: f32) -> Place {
    let find = |m: &Mouth, n: &str| m.pins.iter().find(|p| p.0 == n).map(|p| p.1);
    // Who looks into `a` sees the pins of `b` from behind, and so in a mirror.
    let met: Vec<([f32; 2], [f32; 2])> =
        pairs.iter().filter_map(|[x, y]| Some((find(a, x)?, find(b, y).map(|[u, v]| [-u, v])?))).collect();
    let count = met.len().max(1) as f32;
    let mean = |pick: &dyn Fn(&([f32; 2], [f32; 2])) -> [f32; 2]| {
        met.iter().map(pick).fold([0.0; 2], |s, p| [s[0] + p[0] / count, s[1] + p[1] / count])
    };
    let (p0, q0) = (mean(&|m| m.0), mean(&|m| m.1));
    let (mut c, mut s) = (0.0, 0.0);
    for (p, q) in &met {
        let (p, q) = ([p[0] - p0[0], p[1] - p0[1]], [q[0] - q0[0], q[1] - q0[1]]);
        c += p[0] * q[0] + p[1] * q[1];
        s += p[1] * q[0] - p[0] * q[1];
    }
    let size = f32::hypot(c, s);
    let (mut c, mut s) = if size > 1e-6 { (c / size, s / size) } else { (1.0, 0.0) };
    // Plugs lie straight to each other. That keeps small errors of the pads out.
    for (x, y) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
        if f32::hypot(c - x, s - y) < 0.05 {
            (c, s) = (x, y);
        }
    }
    let [u, v, out] = a.axes;
    let plane = |x: f32, y: f32| add(mul(u, x), mul(v, y));
    // Where the three axes of `b` end up.
    let to = [plane(-c, -s), plane(-s, c), mul(out, -1.0)];
    // A turn that brings the axes of `b` there: first into its own frame, then out of the new one.
    let turn = |p: V| (0..3).fold([0.0; 3], |sum, i| add(sum, mul(to[i], dot(p, b.axes[i]))));
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(turn);
    let turned = Place { axes, origin: [0.0; 3] };
    let q = [c * q0[0] - s * q0[1], s * q0[0] + c * q0[1]];
    let at = add(add(a.at, plane(p0[0] - q[0], p0[1] - q[1])), mul(out, gap));
    Place { origin: sub(at, turned.point(b.at)), ..turned }
}

/// The place that somebody has given a board.
fn spotted(spot: &Spot) -> Place {
    let turn = Place::turn(2, spot.turn);
    let turn = if spot.is_over { turn.after(&Place::turn(1, 180.0)) } else { turn };
    Place::shift(spot.at.map(|v| v as f32)).after(&turn)
}

/// The other way round: what somebody would have said for this place. `None` if the board stands on its edge.
pub fn spot_of(place: &Place) -> Option<Spot> {
    let [x, _, z] = place.axes;
    if z[2].abs() < 0.999 {
        return None;
    }
    let is_over = z[2] < 0.0;
    let way = if is_over { [-x[0], -x[1]] } else { [x[0], x[1]] };
    let near = |v: f32| (f64::from(v) * 100.0).round() / 100.0;
    let turn = (f64::from(way[1].atan2(way[0]).to_degrees()) * 10.0).round() / 10.0;
    Some(Spot { at: place.origin.map(near), turn: turn.rem_euclid(360.0), is_over })
}

fn is_through(p: &ecad_product::Part) -> bool {
    p.stands.as_ref().is_some_and(|s| s.pads.iter().any(|p| p.is_through))
}

struct Stand<'a, 'b> {
    whole: &'b Whole<'a>,
    bodies: &'b [Option<Arc<Body>>],
    /// The plugs of each link, each on its board alone.
    mouths: Vec<Option<[Mouth; 2]>>,
    out: Stood,
}

/// Finds a place for each board of a product. `bodies` are in the order of its boards.
pub fn stand(whole: &Whole, bodies: &[Option<Arc<Body>>]) -> Stood {
    let count = whole.product.boards.len();
    let mut s = Stand {
        whole,
        bodies,
        mouths: Vec::new(),
        out: Stood { places: vec![None; count], groups: (0..count).collect(), ..Stood::default() },
    };
    s.mouths = (0..whole.links.len()).map(|i| s.look(i)).collect();
    s.out.joints = (0..whole.links.len()).map(|i| s.joint(i)).collect();
    s.plug();
    s.lay();
    s.check();
    let place = |b: usize| s.out.places[b];
    let moved = |i: usize| {
        let ends = whole.links[i].ends?;
        let [a, b] = s.mouths[i].as_ref()?;
        Some([a.moved(&place(ends[0].0)?), b.moved(&place(ends[1].0)?)])
    };
    s.out.mouths = (0..whole.links.len()).map(moved).collect();
    s.out
}

impl Stand<'_, '_> {
    fn body(&self, board: usize) -> Option<&Body> {
        self.bodies.get(board)?.as_deref()
    }

    fn look(&self, link: usize) -> Option<[Mouth; 2]> {
        let seen = &self.whole.links[link];
        let [a, b] = seen.ends?;
        let (pa, pb) = (self.whole.part(a)?, self.whole.part(b)?);
        // One of the two is soldered to the other side of its board. Only pins through it allow that.
        let is_behind = matches!(seen.fit, Some(Fit::Behind(_)));
        let second = is_behind && is_through(pb);
        Some([mouth(self.body(a.0)?, pa, is_behind && !second)?, mouth(self.body(b.0)?, pb, second)?])
    }

    /// The same with the plug at end `k` soldered to the other side than the file says, if its pins allow that.
    fn look_behind(&self, link: usize, k: usize) -> Option<[Mouth; 2]> {
        let seen = &self.whole.links[link];
        let ends = seen.ends?;
        if matches!(seen.fit, Some(Fit::Behind(_))) || !is_through(self.whole.part(ends[k])?) {
            return None;
        }
        let one = |i: usize| mouth(self.body(ends[i].0)?, self.whole.part(ends[i])?, i == k);
        Some([one(0)?, one(1)?])
    }

    fn joint(&self, link: usize) -> Option<Joint> {
        let own = &self.whole.product.links[link];
        if own.by != By::Plugged {
            return None;
        }
        let [a, b] = self.mouths[link].as_ref()?;
        let is_flat = !a.is_sideways && !b.is_sideways;
        if let Some(gap) = own.gap_mm {
            return Some(Joint { gap: is_flat.then_some(gap as f32), is_guess: false });
        }
        Some(Joint { gap: is_flat.then(|| self.usual(link)).flatten(), is_guess: a.is_guess || b.is_guess })
    }

    /// From the middle of one plug to that of the other, straight out.
    fn usual(&self, link: usize) -> Option<f32> {
        let [a, b] = self.mouths[link].as_ref()?;
        let part = self.whole.links[link].ends.and_then(|e| self.whole.part(e[0]));
        let is_small = part.and_then(family).is_some_and(|f| f.stacks && f.name != "pin header");
        // The halves of small plugs vanish in each other. Of a header only the pins do.
        let is_either = a.half == Half::Either && b.half == Half::Either;
        Some(if is_small || is_either { a.reach.max(b.reach) } else { a.depth + b.depth })
    }

    /// Puts boards together that are plugged into each other, from the largest of each group on.
    fn plug(&mut self) {
        let count = self.bodies.len();
        let area = |b: usize| self.body(b).map_or(0.0, |b| {
            let [min, max] = b.space.body.bounds;
            (max[0] - min[0]) * (max[1] - min[1])
        });
        let mut order: Vec<usize> = (0..count).filter(|b| self.bodies[*b].is_some()).collect();
        order.sort_by(|a, b| area(*b).total_cmp(&area(*a)));
        for first in order {
            if self.out.places[first].is_some() {
                continue;
            }
            self.out.places[first] = Some(Place::default());
            let mut own = vec![first];
            let mut next = 0;
            while let Some(&board) = own.get(next) {
                next += 1;
                for link in 0..self.whole.links.len() {
                    let (Some(ends), Some(_)) = (self.whole.links[link].ends, self.out.joints[link]) else { continue };
                    let Some(k) = ends.iter().position(|e| e.0 == board) else { continue };
                    let other = ends[1 - k].0;
                    if self.out.places[other].is_some() {
                        continue;
                    }
                    let Some(place) = self.beside(link, k) else { continue };
                    self.out.places[other] = self.out.places[board].map(|p| p.after(&place));
                    self.out.groups[other] = self.out.groups[board];
                    own.push(other);
                }
            }
            // Where somebody put one of them, all of them go.
            let spot = own.iter().find_map(|b| Some((*b, self.whole.product.boards[*b].spot?)));
            if let Some((board, spot)) = spot
                && let Some(back) = self.out.places[board].and_then(|p| p.back())
            {
                let shift = spotted(&spot).after(&back);
                for b in own {
                    self.out.places[b] = self.out.places[b].map(|p| shift.after(&p));
                }
            }
        }
    }

    /// The place of the board at the other end of a link, if end `k` lies at zero.
    fn beside(&self, link: usize, k: usize) -> Option<Place> {
        self.beside_by(self.mouths[link].as_ref()?, link, k)
    }

    fn beside_by(&self, mouths: &[Mouth; 2], link: usize, k: usize) -> Option<Place> {
        let gap = self.whole.product.links[link].gap_mm.map(|g| g as f32).or_else(|| self.usual(link))?;
        let pairs = self.whole.links[link].wires.iter().map(|w| w.numbers.clone());
        let pairs: Vec<_> = pairs.map(|[a, b]| if k == 0 { [a, b] } else { [b, a] }).collect();
        Some(mate(&mouths[k], &mouths[1 - k], &pairs, gap))
    }

    fn around(&self, group: usize) -> Room {
        let own = (0..self.bodies.len()).filter(|b| self.out.groups[*b] == group);
        own.filter_map(|b| Some(moved(&self.out.places[b]?, self.body(b)?.bounds()))).fold(NOWHERE, both)
    }

    /// Lays groups that nobody has put anywhere beside those that are there.
    fn lay(&mut self) {
        let size = |r: Room| (r[1][0] - r[0][0]) * (r[1][1] - r[0][1]);
        let mut left: Vec<usize> = (0..self.bodies.len()).filter(|b| self.out.groups[*b] == *b && self.bodies[*b].is_some()).collect();
        left.sort_by(|a, b| size(self.around(*b)).total_cmp(&size(self.around(*a))));
        let has_spot = |g: &usize| (0..self.bodies.len()).any(|b| self.out.groups[b] == *g && self.whole.product.boards[b].spot.is_some());
        let mut there: Vec<usize> = left.extract_if(.., |g| has_spot(g)).collect();
        // The largest lies at zero, also if somebody has put only the others somewhere.
        let is_first = |g: &usize| there.iter().all(|t| size(self.around(*t)) < size(self.around(*g)));
        if left.first().is_some_and(is_first) {
            there.push(left.remove(0));
        }
        while !left.is_empty() {
            // Those with a cable to what is there come first.
            let cable = |g: usize| {
                (0..self.whole.links.len()).find_map(|i| {
                    let [a, b] = self.whole.links[i].ends?;
                    self.mouths[i].as_ref()?;
                    let of = |e: (usize, usize)| self.out.groups[e.0];
                    if of(a) == g && there.contains(&of(b)) { Some((i, 1)) } else if of(b) == g && there.contains(&of(a)) { Some((i, 0)) } else { None }
                })
            };
            let next = left.iter().position(|g| cable(*g).is_some()).unwrap_or(0);
            let group = left.remove(next);
            let shift = match cable(group) {
                Some((link, k)) => self.towards(link, k, group, &there),
                None => {
                    let (all, own) = (there.iter().map(|g| self.around(*g)).fold(NOWHERE, both), self.around(group));
                    Some(Place::shift([all[1][0] + APART - own[0][0], -own[0][1] + all[0][1], 0.0]))
                }
            };
            if let Some(shift) = shift {
                for b in (0..self.bodies.len()).filter(|b| self.out.groups[*b] == group) {
                    self.out.places[b] = self.out.places[b].map(|p| shift.after(&p));
                }
            }
            there.push(group);
        }
    }

    /// Where a group goes that a cable joins to end `k` of a link: beside that board, turned so that the cable is short.
    fn towards(&self, link: usize, k: usize, group: usize, there: &[usize]) -> Option<Place> {
        let ends = self.whole.links[link].ends?;
        let mouths = self.mouths[link].as_ref()?;
        let from = mouths[k].moved(&self.out.places[ends[k].0]?);
        let to = mouths[1 - k].moved(&self.out.places[ends[1 - k].0]?);
        let near = self.around(self.out.groups[ends[k].0]);
        let taken: Vec<Room> = there.iter().map(|g| self.around(*g)).collect();
        let own = self.around(group);
        let length_mm = self.whole.product.links[link].cable().map_or(200.0, |c| c.length_mm as f32);
        let apart = APART.min(0.4 * length_mm).max(3.0);
        // The side that the plug is at, by how near it is to the edge.
        let mut best: Option<(f32, Place)> = None;
        for quarter in 0..4 {
            let turn = Place::turn(2, 90.0 * f64::from(quarter));
            let (room, plug) = (moved(&turn, own), turn.point(to.at));
            for (axis, up) in [(0, true), (0, false), (1, true), (1, false)] {
                let other = 1 - axis;
                let mut shift = [0.0; 3];
                shift[axis] = if up { near[1][axis] + apart - room[0][axis] } else { near[0][axis] - apart - room[1][axis] };
                shift[other] = from.at[other] - plug[other];
                // Past what is in the way there.
                for _ in 0..taken.len() {
                    let at = moved(&Place::shift(shift), room);
                    let Some(t) = taken.iter().find(|t| depth(at, **t) > -apart * 0.5) else { break };
                    shift[axis] += if up { t[1][axis] + apart - at[0][axis] } else { t[0][axis] - apart - at[1][axis] };
                }
                let place = Place::shift(shift).after(&turn);
                let opens = turn.direction(to.axes[2]);
                let plug = place.point(to.at);
                // A plug that looks to the side should look at the other one.
                let way = sub(plug, from.at);
                let turned = |out: V, way: V| 40.0 * (1.0 - dot(out, way) / length(way).max(1.0));
                let mut cost = length(way) + 0.01 * f32::from(quarter as u8);
                if from.is_sideways {
                    cost += turned(from.axes[2], way);
                }
                if to.is_sideways {
                    cost += turned(opens, mul(way, -1.0));
                }
                if best.as_ref().is_none_or(|b| cost < b.0) {
                    best = Some((cost, place));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// How far the pins of the second plug are from where they had to be, if its board lies at `is`: beside, and
    /// straight out.
    fn away(&self, mouths: &[Mouth; 2], link: usize, is: &Place) -> Option<(f32, f32)> {
        let right = self.beside_by(mouths, link, 0)?;
        let [first, second] = mouths;
        let (mut aside, mut out) = (0.0f32, 0.0f32);
        for p in second.pins.iter().filter_map(|p| second.pin(&p.0)) {
            let d = sub(is.point(p), right.point(p));
            let straight = dot(d, first.axes[2]);
            aside = aside.max(length(sub(d, mul(first.axes[2], straight))));
            out = if straight.abs() > out.abs() { straight } else { out };
        }
        Some((aside, out))
    }

    /// Plugs that hold the same two boards have to fit all at once.
    fn check(&mut self) {
        for link in 0..self.whole.links.len() {
            let (Some(ends), Some(joint)) = (self.whole.links[link].ends, self.out.joints[link]) else { continue };
            let (Some(a), Some(b)) = (self.out.places[ends[0].0], self.out.places[ends[1].0]) else { continue };
            let Some(back) = a.back() else { continue };
            let is = back.after(&b);
            let Some((aside, out)) = self.mouths[link].as_ref().and_then(|m| self.away(m, link, &is)) else { continue };
            let title = |i: usize| self.whole.product.links[link].ends[i].to_string();
            if aside > LOOSE || out.abs() > 0.5 {
                // A plug with one row of pins goes in from both sides of its board.
                let behind = (0..2).find_map(|k| {
                    let mouths = self.look_behind(link, k)?;
                    let (aside, out) = self.away(&mouths, link, &is)?;
                    (aside <= LOOSE && out.abs() <= 0.5).then_some((k, mouths))
                });
                if let Some((k, mouths)) = behind {
                    let says = format!("{} has to be soldered to the other side of its board than the file says", title(k));
                    let help = "The other plugs hold the boards that way round. Put it on the other side in the file too, so that the factory does it right".to_owned();
                    self.out.findings.push(finding(self.whole, Level::Note, "soldered-behind", link, says, help));
                    self.mouths[link] = Some(mouths);
                    continue;
                }
            }
            if aside > LOOSE {
                let level = Level::Wrong;
                let says = format!("{} does not go into {}: with the other plugs in, it is {aside:.1} mm beside it", title(1), title(0));
                let help = format!("Move one of the two plugs by {aside:.1} mm, or join them by a cable");
                self.out.findings.push(finding(self.whole, level, "beside", link, says, help));
            } else if out.abs() > 0.5 {
                let level = if joint.is_guess { Level::Doubt } else { Level::Wrong };
                let says = format!("{} and {} hold the boards {:.1} mm {} than the other plugs do", title(0), title(1), out.abs(), if out > 0.0 { "closer together" } else { "further apart" });
                let help = "Choose plugs of the same height, or say how far apart the boards are".to_owned();
                self.out.findings.push(finding(self.whole, level, "height", link, says, help));
            }
        }
    }
}
