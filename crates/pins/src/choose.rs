//! Which pin is best for each net: the one from where the tracks are short and don't cross.

use crate::skill::{Family, number, port};
use crate::uses::{Job, Processor};
use ecad_board::{Board, NetId};
use ecad_geom::{Nm, Pt, Rect, pt};
use ecad_schematic::Nets;
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// So many nanometres of track is a crossing worth, which costs two vias and room on another layer.
const CROSSING: f64 = 5e6;
/// What a changed pin has to bring at least.
const MOVED: f64 = 1.5e6;
const ROUNDS: usize = 60_000;
const STARTS: u64 = 4;

/// How far the nets of a processor have to go, as straight lines.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Reach {
    pub length: Nm,
    pub crossings: usize,
}

/// A net that has to get to the processor.
struct Way {
    /// Place among the pins of the processor.
    pin: usize,
    ends: Vec<Pt>,
    /// Pins it can be on, itself among them.
    can: Vec<usize>,
}

pub struct Choice {
    /// Pins that change, from and to.
    pub moves: Vec<(usize, usize)>,
    /// The interface that a line belongs to afterwards, by the pin it was on, if that is another one.
    pub renamed: BTreeMap<usize, String>,
    /// The straight way of each net that counts: its pin, and the line now and afterwards.
    pub lines: Vec<(usize, [Pt; 2], [Pt; 2])>,
    /// Pins whose nets have tracks.
    pub routed: Vec<usize>,
    pub before: Reach,
    pub after: Reach,
}

struct Field<'a> {
    own: &'a Processor,
    at: Vec<Option<Pt>>,
    body: Rect,
    ways: Vec<Way>,
}

/// The same instance of an interface, on a chip where they are alike.
type Name = String;

struct State {
    /// The pin of each way, and the way on each pin.
    on: Vec<usize>,
    of: Vec<Option<usize>>,
    /// What each interface is called now, by its first name.
    names: BTreeMap<Name, Name>,
    cost: f64,
}

fn crosses(a: [Pt; 2], b: [Pt; 2]) -> bool {
    let side = |p: Pt, q: Pt, r: Pt| {
        let (u, v) = (q - p, r - p);
        (i128::from(u.x) * i128::from(v.y) - i128::from(u.y) * i128::from(v.x)).signum()
    };
    side(a[0], a[1], b[0]) * side(a[0], a[1], b[1]) < 0 && side(b[0], b[1], a[0]) * side(b[0], b[1], a[1]) < 0
}

/// How much of a line lies in a box.
fn inside(r: Rect, [a, b]: [Pt; 2]) -> f64 {
    let (mut from, mut to) = (0.0f64, 1.0f64);
    let d = b - a;
    for (start, way, low, high) in [(a.x, d.x, r.min.x, r.max.x), (a.y, d.y, r.min.y, r.max.y)] {
        if low >= high || (way == 0 && !(low..=high).contains(&start)) {
            return 0.0;
        }
        if way != 0 {
            let [s, e] = [low, high].map(|v| f64::from(v - start) / f64::from(way));
            (from, to) = (from.max(s.min(e)), to.min(s.max(e)));
        }
    }
    (to - from).max(0.0) * a.distance(b)
}

impl Field<'_> {
    fn line(&self, way: usize, pin: usize) -> Option<[Pt; 2]> {
        let at = self.at[pin]?;
        let end = self.ways[way].ends.iter().min_by_key(|e| e.distance_sq(at))?;
        Some([at, *end])
    }

    /// What one way costs by itself. Below the chip there is no room for a track to come out.
    fn alone(&self, way: usize, pin: usize) -> f64 {
        let moved = if pin == self.ways[way].pin { 0.0 } else { MOVED };
        self.line(way, pin).map_or(0.0, |l| l[0].distance(l[1]) + inside(self.body, l)) + moved
    }

    fn crossings(&self, on: &[usize], way: usize, but: &[usize]) -> usize {
        let Some(own) = self.line(way, on[way]) else { return 0 };
        let others = (0..on.len()).filter(|o| *o != way && !but.contains(o));
        others.filter(|&o| self.line(o, on[o]).is_some_and(|l| crosses(own, l))).count()
    }

    fn cost(&self, on: &[usize]) -> f64 {
        let alone: f64 = on.iter().enumerate().map(|(w, p)| self.alone(w, *p)).sum();
        alone + self.reach(on).crossings as f64 * CROSSING
    }

    fn reach(&self, on: &[usize]) -> Reach {
        let length: f64 = (0..on.len()).filter_map(|w| self.line(w, on[w])).map(|l| l[0].distance(l[1])).sum();
        let twice: usize = (0..on.len()).map(|w| self.crossings(on, w, &[])).sum();
        Reach { length: length as Nm, crossings: twice / 2 }
    }

    /// What these ways cost where they are now.
    fn part(&self, on: &[usize], ways: &[usize]) -> f64 {
        let each = ways.iter().enumerate().map(|(i, &w)| {
            self.alone(w, on[w]) + self.crossings(on, w, &ways[..i]) as f64 * CROSSING
        });
        each.sum()
    }

    fn name_of(&self, way: usize) -> Option<(ecad_helper::join::Bus, &str, ecad_helper::join::Line)> {
        match &self.own.pins[self.ways[way].pin].job {
            Job::Line { bus, which: Some(w), line } => Some((*bus, w, *line)),
            _ => None,
        }
    }

    fn fits(&self, names: &BTreeMap<Name, Name>, way: usize, pin: usize) -> bool {
        if pin == self.ways[way].pin && self.name_of(way).is_none_or(|(_, w, _)| names.get(w).is_none_or(|n| n == w)) {
            return true;
        }
        if !self.ways[way].can.contains(&pin) {
            return false;
        }
        let Some((bus, which, line)) = self.name_of(way) else { return true };
        let which = names.get(which).map_or(which, String::as_str);
        self.own.pins[pin].skill.roles.iter().any(|r| (r.bus, r.which.as_str(), r.line) == (bus, which, line))
    }

    /// Of some things, a chip has one for several pins.
    fn is_allowed(&self, on: &[usize]) -> bool {
        let name = |w: usize| self.own.pins[on[w]].name.to_uppercase();
        let is = |w: usize, job: &Job| self.own.pins[self.ways[w].pin].job == *job;
        let mut seen = BTreeSet::new();
        // Two that shared one from the start are none of our business.
        let is_moved = |w: usize| on[w] != self.ways[w].pin;
        let mut all: Vec<usize> = (0..on.len()).collect();
        all.sort_by_key(|w| is_moved(*w));
        all.into_iter().all(|w| {
            let key = match self.own.family {
                Family::Stm32 if is(w, &Job::Wakes) => port(&name(w)).map(|p| p.1),
                Family::Rp if is(w, &Job::Pulses) => number(&name(w)).map(|n| n % 16),
                _ => None,
            };
            key.is_none_or(|k| seen.insert(k) || !is_moved(w))
        })
    }
}

/// Numbers that look random and are the same each time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }

    fn share(&mut self) -> f64 {
        self.below(1 << 30) as f64 / (1u64 << 30) as f64
    }
}

/// Finds better pins. `None` if the board does not have the processor.
pub fn choose(own: &Processor, nets: &Nets, board: &Board, routed_too: bool) -> Option<Choice> {
    let chip = board.footprint(&own.reference)?;
    let pad_of = |f: &ecad_board::Footprint, number: &str| {
        let mut all = f.pads.iter().filter(|p| p.number == number);
        all.next().map(|p| (p.position, p.net))
    };
    let pads: Vec<Option<(Pt, NetId)>> = own.pins.iter().map(|p| pad_of(chip, &p.pad)).collect();
    let around = Rect::of(chip.pads.iter().map(|p| p.position));
    // Pads stand in the way at the edge, so only what goes below the middle counts.
    let shy = pt(((around.max.x - around.min.x) / 5).min(2_000_000), ((around.max.y - around.min.y) / 5).min(2_000_000));
    let body = Rect { min: around.min + shy, max: around.max - shy };
    let has_track: HashSet<NetId> = board.tracks.iter().map(|t| t.net).chain(board.vias.iter().map(|v| v.net)).collect();

    let is_routed = |i: usize| pads[i].is_some_and(|p| p.1 != NetId::NONE && has_track.contains(&p.1));
    let routed: Vec<usize> = (0..pads.len()).filter(|i| is_routed(*i)).collect();
    let is_movable = |i: usize| {
        let job = &own.pins[i].job;
        !matches!(job, Job::Kept { .. } | Job::Open) && pads[i].is_some() && (routed_too || !is_routed(i))
    };
    let mut ways = Vec::new();
    for (i, pin) in own.pins.iter().enumerate() {
        let Some(net) = pin.net.filter(|_| pin.job != Job::Open) else { continue };
        // Supplies are everywhere and cross nothing.
        if matches!(&pin.job, Job::Kept { why, .. } if why == "supply") {
            continue;
        }
        let others = nets.all[net].nodes.iter().filter(|n| n.reference != own.reference);
        let ends: Vec<Pt> =
            others.filter_map(|n| Some(pad_of(board.footprint(&n.reference)?, &n.pin)?.0)).collect();
        if ends.is_empty() {
            continue;
        }
        let mut can = vec![i];
        if is_movable(i) {
            can.extend((0..own.pins.len()).filter(|&j| {
                let to = &own.pins[j];
                let is_usable = matches!(to.job, Job::Open) || is_movable(j);
                j != i && is_usable && pads[j].is_some() && to.sheet == pin.sheet && suits(&pin.job, own.family, j, own)
            }));
        }
        ways.push(Way { pin: i, ends, can });
    }
    let field = Field { own, at: pads.iter().map(|p| p.map(|p| p.0)).collect(), body, ways };
    let start: Vec<usize> = field.ways.iter().map(|w| w.pin).collect();
    let movable: Vec<usize> = (0..field.ways.len()).filter(|w| field.ways[*w].can.len() > 1).collect();
    let before = field.reach(&start);
    let lines = |on: &[usize]| {
        let of = |w: usize| Some((start[w], field.line(w, start[w])?, field.line(w, on[w])?));
        (0..on.len()).filter_map(of).collect::<Vec<_>>()
    };
    let none =
        Choice { moves: Vec::new(), renamed: BTreeMap::new(), lines: lines(&start), routed: routed.clone(), before, after: before };
    if movable.is_empty() {
        return Some(none);
    }
    let first = field.cost(&start);
    let mut best: (f64, Vec<usize>, BTreeMap<Name, Name>) = (first, start.clone(), BTreeMap::new());
    for seed in 1..=STARTS {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut of = vec![None; own.pins.len()];
        start.iter().enumerate().for_each(|(w, p)| of[*p] = Some(w));
        let mut now = State { on: start.clone(), of, names: BTreeMap::new(), cost: first };
        for round in 0..ROUNDS {
            let heat = 8e6 * (1.0 - round as f64 / ROUNDS as f64).powi(2) + 1.0;
            let Some(next) = step(&field, &movable, &now, &mut dice) else { continue };
            if next.cost <= now.cost || dice.share() < ((now.cost - next.cost) / heat).exp() {
                now = next;
                if now.cost < best.0 - 1.0 {
                    best = (now.cost, now.on.clone(), now.names.clone());
                }
            }
        }
    }
    // Moves that bring nothing by themselves go back, or the program changes for no reason.
    let (_, mut on, names) = best;
    loop {
        let cost = field.cost(&on);
        let back = movable.iter().copied().find(|&w| {
            let home = start[w];
            on[w] != home && !on.contains(&home) && field.fits(&names, w, home) && {
                let mut other = on.clone();
                other[w] = home;
                field.is_allowed(&other) && field.cost(&other) <= cost
            }
        });
        let Some(w) = back else { break };
        on[w] = start[w];
    }
    let after = field.reach(&on);
    let moves = start.iter().zip(&on).filter(|(a, b)| a != b).map(|(a, b)| (*a, *b)).collect();
    let mut renamed = BTreeMap::new();
    for (w, &at) in start.iter().enumerate() {
        if let Some((_, which, _)) = field.name_of(w)
            && let Some(new) = names.get(which).filter(|n| *n != which)
        {
            renamed.insert(at, new.clone());
        }
    }
    Some(Choice { moves, renamed, lines: lines(&on), routed, before, after })
}

/// Whether a pin can do a job. Lines of interfaces are looked at again once it is known which one.
fn suits(job: &Job, family: Family, to: usize, own: &Processor) -> bool {
    let pin = &own.pins[to];
    let skill = &pin.skill;
    match job {
        Job::Open | Job::Kept { .. } => false,
        Job::Plain | Job::Wakes => skill.free,
        Job::Pulses => skill.quick && skill.pulses,
        Job::Analog(unit) => {
            skill.analog.as_ref() == Some(unit) && (skill.free || family == Family::Esp32)
        }
        Job::Function(f) => skill.free && skill.functions.iter().any(|g| g.eq_ignore_ascii_case(f)),
        Job::Line { which: None, .. } => skill.any,
        Job::Line { bus, which: Some(w), line } => {
            let is_alike = family == Family::Rp;
            skill.free && skill.roles.iter().any(|r| (r.bus, r.line) == (*bus, *line) && (is_alike || r.which == *w))
        }
    }
}

/// One change at random, if it is allowed.
fn step(field: &Field, movable: &[usize], now: &State, dice: &mut Dice) -> Option<State> {
    let way = movable[dice.below(movable.len())];
    // Another one of the same interfaces takes over all lines at once.
    if field.own.family == Family::Rp && dice.below(12) == 0
        && let Some((bus, which, _)) = field.name_of(way)
    {
        return rename(field, now, bus, which, dice);
    }
    let can = &field.ways[way].can;
    let to = can[dice.below(can.len())];
    let from = now.on[way];
    if to == from || !field.fits(&now.names, way, to) {
        return None;
    }
    let other = now.of[to];
    if let Some(o) = other
        && !field.fits(&now.names, o, from)
    {
        return None;
    }
    let ways: Vec<usize> = [Some(way), other].into_iter().flatten().collect();
    let old = field.part(&now.on, &ways);
    let mut on = now.on.clone();
    let mut of = now.of.clone();
    (on[way], of[to], of[from]) = (to, Some(way), other);
    if let Some(o) = other {
        on[o] = from;
    }
    if !field.is_allowed(&on) {
        return None;
    }
    let cost = now.cost - old + field.part(&on, &ways);
    Some(State { on, of, names: now.names.clone(), cost })
}

fn rename(field: &Field, now: &State, bus: ecad_helper::join::Bus, which: &str, dice: &mut Dice) -> Option<State> {
    let all = || (0..field.ways.len()).filter_map(|w| Some((w, field.name_of(w)?)));
    let ways: Vec<usize> = all().filter(|(_, n)| (n.0, n.1) == (bus, which)).map(|n| n.0).collect();
    // All of its lines have to be able to move.
    if ways.iter().any(|w| field.ways[*w].can.len() < 2) {
        return None;
    }
    let current = now.names.get(which).map_or(which, String::as_str);
    let roles = field.own.pins.iter().flat_map(|p| &p.skill.roles).filter(|r| r.bus == bus);
    let names: BTreeSet<&str> = roles.map(|r| r.which.as_str()).collect();
    let is_used = |n: &str| {
        let others = all().filter(|(_, o)| o.0 == bus && o.1 != which);
        let mut taken = others.map(|(_, o)| now.names.get(o.1).map_or(o.1, String::as_str));
        n == current || taken.any(|t| t == n)
    };
    let new = names.into_iter().find(|n| !is_used(n))?.to_owned();
    let mut state = State { on: now.on.clone(), of: now.of.clone(), names: now.names.clone(), cost: 0.0 };
    state.names.insert(which.to_owned(), new);
    for w in &ways {
        state.of[state.on[*w]] = None;
    }
    for w in ways {
        let fit = field.ways[w].can.iter().copied().filter(|p| state.of[*p].is_none() && field.fits(&state.names, w, *p));
        let mut fit: Vec<usize> = fit.collect();
        fit.sort_by(|a, b| field.alone(w, *a).total_cmp(&field.alone(w, *b)));
        let to = *fit.get(dice.below(fit.len().min(2)))?;
        (state.on[w], state.of[to]) = (to, Some(w));
    }
    state.cost = field.cost(&state.on);
    field.is_allowed(&state.on).then_some(state)
}
