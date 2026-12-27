//! Room for the vias between the two sides. A small part right behind the pin that it is connected to has
//! the shortest way there is, but none that can be made, as its pad is where the via would have to go.
//! And behind a chip with a field of pins, parts belong behind those that need no via of their own.
//! Beside that, the room that weak signals need around the coils of converters.

use crate::problem::{Part, PinShape, Problem, Pull};
use ecad_congest::Layout;
use ecad_geom::{MM, Nm, Pt, Rect};
use ecad_roles::{BondKind, Kind};

/// What it costs, in millimetres of track, if two pads of a net cover each other.
const BEHIND: f64 = 15.0;
/// The same for a pad that covers a pin of another signal. That one has other ways out.
const IN_THE_WAY: f64 = 5.0;
/// Nets with more pins than this are supplies. One via serves many of their pins, so there is choice.
const MANY: usize = 12;
/// Chips with fewer pins have them at their sides, where tracks get out without a via.
const FIELD: usize = 40;

/// What it costs if a part with a weak signal touches the coil of a converter that is not its own. It falls to
/// nothing over so many millimetres, on both sides of the board, as the field goes through it.
const LOUD: f64 = 12.0;
const QUIET: f64 = 5.5;

/// Two parts that can be on different sides, and pads of theirs that keep vias from having room.
#[derive(Clone, Debug)]
pub struct Through {
    pub parts: [u32; 2],
    pub kind: Way,
}

#[derive(Clone, Debug)]
pub enum Way {
    /// A pad of each, as places in [`Part::pads`], that are connected.
    Pair([u32; 2]),
    /// Pins of the first part that carry signals. The second one is a small part.
    Field(Vec<u32>),
    /// The first part carries a weak signal, and the second one is a coil that is switched.
    Quiet,
}

/// Parts with weak signals and the coils that do not belong to them. A regulator listens beside its own coil,
/// there is no other way.
pub(crate) fn quiet(parts: &[Part], pulls: &[Pull]) -> Vec<Through> {
    let of = |kinds: &'static [BondKind]| pulls.iter().filter(move |p| kinds.contains(&p.kind)).map(|p| p.parts);
    let mut weak: Vec<[u32; 2]> = of(&[BondKind::Clock, BondKind::Sensitive]).collect();
    weak.sort_unstable();
    weak.dedup_by_key(|w| w[0]);
    let mut coils: Vec<[u32; 2]> = of(&[BondKind::Switching]).collect();
    coils.sort_unstable();
    coils.dedup_by_key(|c| c[0]);
    let pairs = weak.iter().flat_map(|w| coils.iter().filter(|c| c[1] != w[1] && c[0] != w[0]).map(|c| [w[0], c[0]]));
    let pairs = pairs.filter(|p| p.iter().any(|&i| !parts[i as usize].is_fixed));
    pairs.map(|parts| Through { parts, kind: Way::Quiet }).collect()
}

/// `pins_of`: the pins of each net, and `owner` the part of each pin and its place there.
pub(crate) fn throughs(parts: &[Part], layout: &Layout, pins_of: &[Vec<u32>], owner: &[(u32, u32)]) -> Vec<Through> {
    let can_face = |a: usize, b: usize| {
        let sides = |p: &Part| [0, 1].map(|side| p.stands_on() == side || p.flip.is_some());
        let (a, b) = (&parts[a], &parts[b]);
        let (sa, sb) = (sides(a), sides(b));
        !(a.is_fixed && b.is_fixed) && ((sa[0] && sb[1]) || (sa[1] && sb[0]))
    };
    let is_on_one_side = |pin: u32| layout.pins[pin as usize].layers.count_ones() == 1;
    let is_signal = |all: &&Vec<u32>| (2..=MANY).contains(&all.len());
    let mut out = Vec::new();
    let mut signals = vec![Vec::new(); parts.len()];
    for all in pins_of.iter().filter(is_signal) {
        for (k, &a) in all.iter().enumerate().filter(|(_, a)| is_on_one_side(**a)) {
            let (a_part, a_pin) = owner[a as usize];
            signals[a_part as usize].push(a_pin);
            for &b in all[k + 1..].iter().filter(|&&b| is_on_one_side(b)) {
                let (b_part, b_pin) = owner[b as usize];
                if a_part != b_part && can_face(a_part as usize, b_part as usize) {
                    out.push(Through { parts: [a_part, b_part], kind: Way::Pair([a_pin, b_pin]) });
                }
            }
        }
    }
    for (chip, pins) in signals.into_iter().enumerate() {
        if !is_dense(&parts[chip]) {
            continue;
        }
        // The two rows at each side get out between the others on their own side of the board.
        let r = parts[chip].shapes[0].copper;
        let pitch = (r.size().0 as f64 * r.size().1 as f64 / parts[chip].pads.len() as f64).sqrt();
        let is_inside = |p: &u32| from_side(parts[chip].shapes[0].pins[*p as usize].at, &r) > 1.8 * pitch;
        let pins: Vec<u32> = pins.into_iter().filter(is_inside).collect();
        if pins.is_empty() {
            continue;
        }
        let small = |&i: &usize| i != chip && parts[i].kind.is_passive() && (1..=4).contains(&parts[i].pads.len()) && can_face(chip, i);
        out.extend((0..parts.len()).filter(small).map(|i| Through { parts: [chip as u32, i as u32], kind: Way::Field(pins.clone()) }));
    }
    out
}

/// How far a point is from the nearest side of a box.
fn from_side(at: Pt, r: &Rect) -> f64 {
    let near = [at.x - r.min.x, r.max.x - at.x, at.y - r.min.y, r.max.y - at.y];
    f64::from(near.into_iter().min().unwrap_or(0))
}

/// Whether a chip has so many pins, and in rows behind each other, that tracks need all the room around it.
pub(crate) fn is_dense(p: &Part) -> bool {
    p.kind == Kind::Chip && p.pads.len() >= FIELD && has_field(p)
}

/// Whether many pins of a chip are far from its sides.
pub(crate) fn has_field(p: &Part) -> bool {
    let (pins, r) = (&p.shapes[0].pins, p.shapes[0].copper);
    let deep = r.size().0.min(r.size().1) as f64 / 5.0;
    let is_inside = |q: &&PinShape| from_side(q.at, &r) > deep;
    pins.iter().filter(is_inside).count() * 5 > pins.len()
}

/// How far the edges of two pads on different sides are apart, or nothing if they share a side.
fn gap(a: &PinShape, b: &PinShape, by: Pt) -> Option<f64> {
    let far = |by: Nm, halves: Nm| f64::from((by.abs() - halves).max(0));
    let d = a.at - b.at + by;
    (a.layers & b.layers == 0).then(|| far(d.x, a.half.0 + b.half.0).hypot(far(d.y, a.half.1 + b.half.1)))
}

impl Through {
    /// What it costs with the two parts at these places.
    pub(crate) fn cost(&self, problem: &Problem, at: [crate::Place; 2]) -> f64 {
        let [a, b] = [0, 1].map(|k| problem.shape(self.parts[k] as usize, at[k]));
        let (by, via) = (at[0].at - at[1].at, f64::from(problem.via_size));
        match &self.kind {
            Way::Quiet => {
                let far = |a_min: Nm, a_max: Nm, b_min: Nm, b_max: Nm| f64::from((b_min - a_max).max(a_min - b_max).max(0)) / f64::from(MM);
                let (p, q) = (a.copper, b.copper);
                let gap = far(p.min.x + by.x, p.max.x + by.x, q.min.x, q.max.x).hypot(far(p.min.y + by.y, p.max.y + by.y, q.min.y, q.max.y));
                LOUD * (1.0 - gap / QUIET).max(0.0)
            }
            Way::Pair([p, q]) => {
                let gap = gap(&a.pins[*p as usize], &b.pins[*q as usize], by);
                gap.map_or(0.0, |g| BEHIND * (1.0 - g / via).max(0.0))
            }
            Way::Field(pins) => {
                let d = at[0].at - at[1].at;
                let is_far = i64::from(d.x.abs().max(d.y.abs())) > a.copper.size().0.max(a.copper.size().1);
                if is_far || a.pins[pins[0] as usize].layers & b.pins[0].layers != 0 {
                    return 0.0;
                }
                let net = |k: usize, pin: usize| problem.layout.pins[problem.parts[self.parts[k] as usize].first_pin as usize + pin].net;
                let of = |(k, q): (usize, &PinShape)| {
                    let own = net(1, k);
                    // Pins stand far enough apart for one pad to cover one or two of them.
                    let costs = pins.iter().map(|&p| match gap(&a.pins[p as usize], q, by) {
                        Some(g) if g < via / 2.0 && net(0, p as usize) != own => IN_THE_WAY * (1.0 - 2.0 * g / via),
                        _ => 0.0,
                    });
                    costs.sum::<f64>()
                };
                b.pins.iter().enumerate().map(of).sum()
            }
        }
    }
}
