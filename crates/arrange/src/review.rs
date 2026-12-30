//! Judges the places of the parts on a finished board, as a senior engineer does who looks over it
//! before it is ordered. It does not matter who placed them, so ours can be held against boards of
//! people.
//!
//! Each [`Check`] looks at one habit of good boards. A case in it is a part or a group of parts, and is
//! worth between 0 and 1. The limits come from what chip makers write in their layout guides, and from
//! boards of professionals: where most of those do otherwise, a rule is no rule. Example `review` says
//! how those do.

use crate::Options;
use crate::frame::least_area;
use crate::plugged::{Misfit, Plugged, misfits, plugged};
use crate::problem::{PinShape, Place, Problem, shifted};
use crate::state::{State, middle};
use ecad_board::Board;
use ecad_geom::{MM, Pt, Rect};
use ecad_poly::{PolySet, edges};
use ecad_roles::{BondKind, Kind, NetKind, Roles};
use ecad_sexpr::NodeId;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Habit {
    /// Nothing is in the way of anything else, and all is on the board.
    Fits,
    /// What is plugged into rows of pins goes in, and nothing tall or used by people is under it.
    Modules,
    /// Parts with fast or weak currents are right at the pins that they serve.
    Helpers,
    /// What feeds and what listens is near what it is connected to.
    Strays,
    /// Sockets open to the outside, right at the edge.
    Openings,
    /// Other parts keep off the edge, where boards are broken apart and bent.
    EdgeRoom,
    /// Clocks and weak signals are away from coils that are switched.
    Quiet,
    /// Channels that people see or use look the same way.
    Channels,
    /// Knobs, buttons and sockets of one kind stand in rows.
    Rows,
    /// Parts with a plus or a first pin lie the same way.
    SameWay,
    /// Small parts are in line with their neighbours.
    InLine,
    /// The board is no larger than its parts, plugs and tracks need.
    Size,
}

impl Habit {
    pub const ALL: [Habit; 12] = [
        Habit::Fits, Habit::Modules, Habit::Helpers, Habit::Strays, Habit::Openings, Habit::EdgeRoom, Habit::Quiet,
        Habit::Channels, Habit::Rows, Habit::SameWay, Habit::InLine, Habit::Size,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Habit::Fits => "Nothing in the way",
            Habit::Modules => "Modules go in",
            Habit::Helpers => "Helpers at their pins",
            Habit::Strays => "Short ways",
            Habit::Openings => "Sockets at the edge",
            Habit::EdgeRoom => "Room at the edge",
            Habit::Quiet => "Weak signals in quiet",
            Habit::Channels => "Channels the same way",
            Habit::Rows => "Rows for hands",
            Habit::SameWay => "Marks the same way",
            Habit::InLine => "In line",
            Habit::Size => "No larger than needed",
        }
    }

    /// What it is good for, in a few words.
    pub fn why(self) -> &'static str {
        match self {
            Habit::Fits => "each part has its own room",
            Habit::Modules => "a module needs its pins where the board has them, and room under it",
            Habit::Helpers => "capacitors, crystals and the like work only right beside their chip",
            Habit::Strays => "small parts stand at what they are connected to",
            Habit::Openings => "a plug gets in from outside",
            Habit::EdgeRoom => "parts near the edge crack when boards are broken apart",
            Habit::Quiet => "switched coils disturb clocks and weak signals",
            Habit::Channels => "equal channels are used the same way",
            Habit::Rows => "knobs, buttons and sockets are easy to find",
            Habit::SameWay => "a part that is soldered in the wrong way round meets the eye",
            Habit::InLine => "a tidy board is easier to read, to build and to repair",
            Habit::Size => "people pay for the area of a board, and a small one fits into more cases",
        }
    }

    /// How much it counts: first whether the board works, then whether it is easy to use and to build,
    /// and then whether it looks neat.
    fn weight(self) -> f64 {
        match self {
            Habit::Fits | Habit::Modules | Habit::Helpers => 3.0,
            Habit::Strays | Habit::Openings | Habit::Quiet => 2.0,
            Habit::EdgeRoom | Habit::Channels | Habit::Rows | Habit::Size => 1.0,
            Habit::SameWay | Habit::InLine => 0.5,
        }
    }
}

/// Something that could be better.
#[derive(Clone, Debug)]
pub struct Remark {
    pub parts: Vec<NodeId>,
    /// From 0, as bad as it can be, to 1.
    pub good: f64,
    pub says: String,
}

#[derive(Clone, Debug)]
pub struct Check {
    pub habit: Habit,
    /// How many parts or groups were looked at.
    pub cases: usize,
    /// The mean of all cases, from 0 to 1.
    pub good: f64,
    /// Cases that are less than good, the worst first.
    pub remarks: Vec<Remark>,
}

#[derive(Clone, Debug, Default)]
pub struct Review {
    /// Only habits that there is something to say about.
    pub checks: Vec<Check>,
}

impl Review {
    /// All checks together, from 0 to 10.
    pub fn points(&self) -> f64 {
        let all: f64 = self.checks.iter().map(|c| c.habit.weight()).sum();
        let own: f64 = self.checks.iter().map(|c| c.habit.weight() * c.good).sum();
        if all > 0.0 { 10.0 * own / all } else { 10.0 }
    }

    /// What counts most, the worst first.
    pub fn worst(&self) -> impl Iterator<Item = &Remark> {
        let cost = |c: &Check, r: &Remark| c.habit.weight() * (1.0 - r.good) / (c.cases as f64).sqrt();
        let mut all: Vec<(f64, &Remark)> = self.checks.iter().flat_map(|c| c.remarks.iter().map(move |r| (cost(c, r), r))).collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        all.into_iter().map(|r| r.1)
    }

    pub fn of(&self, habit: Habit) -> Option<&Check> {
        self.checks.iter().find(|c| c.habit == habit)
    }
}

/// From the edge of one pad to that of the other, in millimetres, that is as good as it gets, and how many
/// millimetres are of no use any more.
fn limits(kind: BondKind) -> Option<(f64, f64)> {
    Some(match kind {
        BondKind::HotLoop => (2.0, 8.0),
        BondKind::Decoupling => (2.5, 10.0),
        BondKind::Switching => (4.0, 12.0),
        BondKind::Bridge => (4.0, 12.0),
        BondKind::Clock => (6.0, 20.0),
        BondKind::ClockLoad => (4.0, 12.0),
        BondKind::Sensitive => (5.0, 15.0),
        BondKind::Filter => (8.0, 25.0),
        BondKind::Protection => (5.0, 20.0),
        // On boards of professionals 2 to 5.
        BondKind::Series => (5.5, 20.0),
        // On boards of professionals mostly 3 to 11, as a large plug or fuse needs its room.
        BondKind::Entry => (10.0, 35.0),
        // Works from anywhere on its supply.
        BondKind::Bulk => return None,
    })
}

/// What a kind of helper is for, as the end of a sentence.
fn purpose(kind: BondKind) -> &'static str {
    match kind {
        BondKind::HotLoop => "switched current jumps through it",
        BondKind::Decoupling | BondKind::Bulk => "it steadies the supply there",
        BondKind::Switching => "the voltage between them jumps",
        BondKind::Bridge => "it works between two pins there",
        BondKind::Clock => "its signal is weak",
        BondKind::ClockLoad => "it belongs to the clock",
        BondKind::Sensitive => "the signal there is weak",
        BondKind::Filter => "it keeps noise away from there",
        BondKind::Protection => "surges come in there",
        BondKind::Series => "it stops echoes only right at the pin that drives",
        BondKind::Entry => "the power of that plug passes through it",
    }
}

/// How far a small part may be from the next one on its signals, in millimetres. On larger boards more is
/// fine: so much of the way across.
const STRAY: (f64, f64) = (12.0, 0.15);
/// How near an opening is to the edge.
const AT_EDGE: (f64, f64) = (1.5, 6.0);
/// Bodies keep this far from the edge, in millimetres, and at the other number they are at it.
const EDGE_ROOM: (f64, f64) = (1.0, 0.0);
/// Clocks and weak signals from coils of others.
const QUIET: (f64, f64) = (5.0, 1.0);
/// In line is what is not further off than this, and what is further apart are no neighbours.
const IN_LINE: f64 = 0.06;
const NEIGHBOUR: f64 = 6.0;

/// How much of a board the least one for its parts covers. Three of four boards of engineers have more than the first.
const COVERED: (f64, f64) = (0.4, 0.1);
/// Boards with fewer parts are often coils, antennas or adapters, where the copper decides how large they are.
const FEW: usize = 10;

/// 1 up to the first limit, and then down to 0 at the second one. That may also be the lower one.
fn graded(value: f64, (good, bad): (f64, f64)) -> f64 {
    ((bad - value) / (bad - good)).clamp(0.0, 1.0)
}

fn mm(v: i64) -> f64 {
    v as f64 / f64::from(MM)
}

/// Between the edges of two boxes, in millimetres.
fn gap(a: &Rect, b: &Rect) -> f64 {
    let along = |a: (i32, i32), b: (i32, i32)| (i64::from(b.0) - i64::from(a.1)).max(i64::from(a.0) - i64::from(b.1)).max(0);
    let (x, y) = (along((a.min.x, a.max.x), (b.min.x, b.max.x)), along((a.min.y, a.max.y), (b.min.y, b.max.y)));
    mm(x).hypot(mm(y))
}

/// From a box to the edge of the board, in millimetres. 0 if it reaches over it.
fn to_outline(r: &Rect, outline: &PolySet) -> f64 {
    let corners = [r.min, Pt { x: r.max.x, y: r.min.y }, r.max, Pt { x: r.min.x, y: r.max.y }];
    if corners.iter().any(|&c| !outline.contains(c)) {
        return 0.0;
    }
    let to_line = |p: Pt, a: Pt, b: Pt| {
        let (dx, dy) = (f64::from(b.x) - f64::from(a.x), f64::from(b.y) - f64::from(a.y));
        let (px, py) = (f64::from(p.x) - f64::from(a.x), f64::from(p.y) - f64::from(a.y));
        let t = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
        (px - t * dx).hypot(py - t * dy) / f64::from(MM)
    };
    let mut best = f64::INFINITY;
    for s in outline.rings().flat_map(|ring| edges(ring)) {
        // The nearest is a corner of one of them.
        for c in corners {
            best = best.min(to_line(c, s.a, s.b));
        }
        best = best.min(gap(r, &Rect { min: s.a, max: s.a }));
    }
    best
}

struct Judge<'a> {
    board: &'a Board,
    problem: &'a Problem,
    places: Vec<Place>,
    /// Around the body of each part, with its pads.
    bodies: Vec<Rect>,
    outline: Option<PolySet>,
    checks: Vec<Check>,
}

/// Judges a board. `roles` are best made with the schematic, see [`Roles::with_hints`].
pub fn review(board: &Board, roles: Roles) -> Review {
    let options = Options { keep_angles: true, move_connectors: true, ..Options::default() };
    let problem = Problem::new(board, roles, &options);
    let bodies = board.footprints.iter().map(|f| crate::labels::body(f).into_iter().fold(Rect::EMPTY, Rect::union));
    let outline = ecad_shape::closed::board_area(board, 10_000);
    let mut judge = Judge {
        board,
        problem: &problem,
        places: problem.parts.iter().map(|p| p.start).collect(),
        bodies: bodies.collect(),
        outline: outline.is_good.then_some(outline.area),
        checks: Vec::new(),
    };
    judge.fits();
    judge.modules();
    judge.helpers();
    judge.strays();
    judge.openings();
    judge.edge_room();
    judge.quiet();
    judge.channels();
    judge.rows();
    judge.same_way();
    judge.in_line();
    judge.size();
    Review { checks: judge.checks }
}

impl Judge<'_> {
    fn size(&mut self) {
        let Some(outline) = self.outline.as_ref().filter(|_| self.problem.parts.len() >= FEW) else { return };
        let area = outline.area() / f64::from(MM).powi(2);
        let covered = least_area(&self.problem.parts) / area.max(1.0);
        let good = graded(covered, COVERED);
        let says = format!("The board could be smaller: its parts need only about {:.0} % of it, unless a case decides its size", 100.0 * covered);
        self.add(Habit::Size, vec![Remark { parts: Vec::new(), good, says }]);
    }

    fn add(&mut self, habit: Habit, all: Vec<Remark>) {
        if all.is_empty() {
            return;
        }
        let (cases, good) = (all.len(), all.iter().map(|r| r.good).sum::<f64>() / all.len() as f64);
        let mut remarks: Vec<Remark> = all.into_iter().filter(|r| r.good < 0.99).collect();
        remarks.sort_by(|a, b| a.good.total_cmp(&b.good));
        self.checks.push(Check { habit, cases, good, remarks });
    }

    fn name(&self, part: u32) -> &str {
        &self.problem.parts[part as usize].reference
    }

    fn remark(&self, parts: &[u32], good: f64, says: impl FnOnce() -> String) -> Remark {
        let says = if good < 0.99 { says() } else { String::new() };
        Remark { parts: parts.iter().map(|&p| self.problem.parts[p as usize].node).collect(), good, says }
    }

    fn pin(&self, part: u32, pin: u32) -> Rect {
        let place = self.places[part as usize];
        let PinShape { at, half, .. } = self.problem.shape(part as usize, place).pins[pin as usize];
        let half = Pt { x: half.0, y: half.1 };
        shifted(&Rect { min: at - half, max: at + half }, place.at)
    }

    fn fits(&mut self) {
        let mut state = State::new(self.problem, self.places.clone());
        let mut all = Vec::new();
        for i in 0..self.places.len() {
            if self.problem.parts[i].shapes[0].extent.is_empty() {
                continue;
            }
            // The room for vias and names that we leave is a wish, so only bodies count here.
            let hits: Vec<u32> = state.in_the_way(i).into_iter().map(|j| j as u32).filter(|&j| {
                let same_side = self.board.footprints[i].side == self.board.footprints[j as usize].side;
                same_side && self.yards_meet(i, j as usize)
            }).collect();
            let good = if hits.is_empty() { 1.0 } else { 0.0 };
            all.push(self.remark(&[i as u32], good, || {
                let names: Vec<&str> = hits.iter().map(|&j| self.name(j)).collect();
                format!("{} is in the way of {}", self.name(i as u32), names.join(", "))
            }));
        }
        self.add(Habit::Fits, all);
    }

    fn modules(&mut self) {
        let found = plugged(self.board, &self.problem.roles);
        let nodes = |p: &Plugged| p.rows.iter().map(|&i| self.board.footprints[i].node).collect::<Vec<_>>();
        let good = |p: &Plugged| Remark { parts: nodes(p), good: 1.0, says: String::new() };
        let mut all: Vec<Remark> = found.iter().filter(|p| p.is_sure && p.is_there).map(good).collect();
        // That nobody said how large it is makes the places no worse.
        let wrong = misfits(self.board).into_iter().filter(|m| m.0 != Misfit::Guess);
        all.extend(wrong.map(|(_, b)| Remark { parts: vec![b.node], good: 0.0, says: b.text }));
        self.add(Habit::Modules, all);
    }

    /// Whether the bodies of two parts share area. Those of parts under a module or a shield do.
    fn yards_meet(&self, i: usize, j: usize) -> bool {
        let is_cover = |k: usize| {
            let kind = self.problem.parts[k].kind;
            matches!(kind, Kind::Shield | Kind::MountingHole) || self.problem.parts[k].ride.is_some()
        };
        // Some footprints draw a card or a whole board that others lie on.
        let (w, h) = self.problem.region.bounds.size();
        let is_large = |k: usize| {
            let (a, b) = self.bodies[k].size();
            a as f64 * b as f64 > 0.3 * w as f64 * h as f64
        };
        if is_cover(i) || is_cover(j) || is_large(i) || is_large(j) {
            return false;
        }
        let (a, b) = (self.bodies[i].grown(-MM / 20), self.bodies[j].grown(-MM / 20));
        a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
    }

    fn helpers(&mut self) {
        // The best of several capacitors that serve one pin decides, as the others may be larger ones.
        let mut nearest: BTreeMap<(u32, u32), (f64, BondKind, [u32; 2])> = BTreeMap::new();
        for p in &self.problem.pulls {
            if limits(p.kind).is_none() {
                continue;
            }
            let away = gap(&self.pin(p.parts[0], p.pins[0]), &self.pin(p.parts[1], p.pins[1]));
            let key = match p.kind {
                BondKind::Decoupling => (p.parts[1], p.pins[1]),
                // A loop is as good as its worst end.
                BondKind::HotLoop => (p.parts[0], p.pins[0]),
                _ => (p.parts[0], u32::MAX),
            };
            let new = (away, p.kind, p.parts);
            let own = nearest.entry(key).or_insert(new);
            if new.0 < own.0 {
                *own = new;
            }
        }
        let all = nearest.into_values().filter_map(|(away, kind, parts)| {
            let good = graded(away, limits(kind)?);
            Some(self.remark(&parts, good, || {
                format!("{} is {away:.1} mm from {}, though {}", self.name(parts[0]), self.name(parts[1]), purpose(kind))
            }))
        });
        self.add(Habit::Helpers, all.collect());
    }

    fn strays(&mut self) {
        let (w, h) = self.problem.region.bounds.size();
        let limit = STRAY.0.max(STRAY.1 * mm(w).hypot(mm(h)));
        let mut all = Vec::new();
        for (i, part) in self.problem.parts.iter().enumerate() {
            if part.pads.len() > 3 || !(part.kind.is_passive() || part.kind == Kind::Transistor) {
                continue;
            }
            let mut worst: Option<(f64, u32)> = None;
            for k in 0..part.pads.len() as u32 {
                let pin = &self.problem.layout.pins[(part.first_pin + k) as usize];
                let Some(net) = pin.net.filter(|&n| self.problem.roles.kind(ecad_board::NetId(n)) == NetKind::Signal) else { continue };
                let own = self.pin(i as u32, k);
                let others = self.problem.pins_of[net as usize].iter().map(|&p| self.problem.owner[p as usize]);
                let others = others.filter(|o| o.0 != i as u32).map(|(p, k)| (gap(&own, &self.pin(p, k)), p));
                let near = others.min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some(n) = near.filter(|n| worst.is_none_or(|w| n.0 > w.0)) {
                    worst = Some(n);
                }
            }
            if let Some((away, other)) = worst {
                all.push(self.remark(&[i as u32, other], graded(away, (limit, 3.0 * limit)), || {
                    format!("{} is {away:.0} mm from {}, the nearest part on one of its signals", self.name(i as u32), self.name(other))
                }));
            }
        }
        self.add(Habit::Strays, all);
    }

    fn openings(&mut self) {
        let mut all = Vec::new();
        for (i, p) in self.problem.parts.iter().enumerate() {
            let Some(edge) = p.edge.as_ref().filter(|e| e.is_facing) else { continue };
            let away = edge.away(&self.problem.region, self.places[i]);
            all.push(self.remark(&[i as u32], graded(away, AT_EDGE), || {
                format!("The opening of {} is not at the edge that it looks to", self.name(i as u32))
            }));
        }
        self.add(Habit::Openings, all);
    }

    fn edge_room(&mut self) {
        let Some(outline) = &self.outline else { return };
        let mut all = Vec::new();
        for (i, p) in self.problem.parts.iter().enumerate() {
            if crate::problem::may_touch_edge(p) || self.bodies[i].is_empty() {
                continue;
            }
            let away = to_outline(&self.bodies[i], outline);
            all.push(self.remark(&[i as u32], graded(away, EDGE_ROOM), || {
                format!("{} is only {away:.1} mm from the edge of the board", self.name(i as u32))
            }));
        }
        self.add(Habit::EdgeRoom, all);
    }

    fn quiet(&mut self) {
        let pulls = &self.problem.pulls;
        let of = |kind: BondKind| pulls.iter().filter(move |p| p.kind == kind);
        let coils: Vec<[u32; 2]> = of(BondKind::Switching).map(|p| p.parts).collect();
        let mut weak: BTreeMap<u32, u32> = of(BondKind::Clock).map(|p| (p.parts[0], p.parts[1])).collect();
        weak.extend(of(BondKind::Sensitive).map(|p| (p.parts[0], p.parts[1])));
        let mut all = Vec::new();
        for (part, chip) in weak {
            // A regulator listens beside its own coil, there is no other way.
            let others = coils.iter().filter(|c| c[1] != chip);
            let side = |i: u32| self.board.footprints[i as usize].side;
            let others = others.map(|c| (c[0], gap(&self.bodies[part as usize], &self.bodies[c[0] as usize]), side(c[0]) == side(part)));
            let Some((coil, away, _)) = others.min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
            all.push(self.remark(&[part, coil], graded(away, QUIET), || {
                format!("{} carries a weak signal, {away:.1} mm from the coil {}", self.name(part), self.name(coil))
            }));
        }
        self.add(Habit::Quiet, all);
    }

    fn channels(&mut self) {
        let mut all = Vec::new();
        for team in &self.problem.alike.teams {
            let hands = |c: &[u32]| c.iter().copied().filter(|&i| crate::alike::is_for_hands(&self.problem.parts[i as usize])).collect::<Vec<u32>>();
            let first = hands(&team.channels[0]);
            // Sockets may stand at different edges, and look off each.
            if first.is_empty() || !team.is_panel {
                continue;
            }
            // The direction that most of them have.
            for k in 0..first.len() {
                let of: Vec<u32> = team.channels.iter().map(|c| hands(c)[k]).collect();
                all.push(self.turned_alike(&of));
            }
        }
        self.add(Habit::Channels, all);
    }

    /// Whether parts of one kind lie the same way.
    fn turned_alike(&self, of: &[u32]) -> Remark {
        let mut ways: BTreeMap<(i32, bool), Vec<u32>> = BTreeMap::new();
        for &i in of {
            let f = &self.board.footprints[i as usize];
            ways.entry((f.transform.rotate.normalized().0.round() as i32, f.side == ecad_board::Layer::F_CU)).or_default().push(i);
        }
        let most = ways.values().map(Vec::len).max().unwrap_or(0);
        let good = if of.len() > 1 { (most - 1) as f64 / (of.len() - 1) as f64 } else { 1.0 };
        self.remark(of, good, || {
            let first = self.name(of[0]);
            format!("{first} and {} parts like it lie {} different ways", of.len() - 1, ways.len())
        })
    }

    fn rows(&mut self) {
        let mut kinds: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
        for (i, p) in self.problem.parts.iter().enumerate().filter(|(_, p)| crate::alike::is_for_hands(p)) {
            if p.edge.as_ref().is_none_or(|e| !e.is_facing) {
                kinds.entry(&self.board.footprints[i].lib_id).or_default().push(i as u32);
            }
        }
        let mut all = Vec::new();
        for of in kinds.into_values().filter(|of| of.len() > 2) {
            for &i in &of {
                let own = self.places[i as usize].at;
                let is_in_line = of.iter().any(|&j| {
                    let by = self.places[j as usize].at - own;
                    j != i && mm(i64::from(by.x.abs().min(by.y.abs()))) <= 2.0 * IN_LINE
                });
                all.push(self.remark(&[i], f64::from(u8::from(is_in_line)), || {
                    format!("{} is not in line with any part like it", self.name(i))
                }));
            }
        }
        self.add(Habit::Rows, all);
    }

    fn same_way(&mut self) {
        let mut kinds: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
        for (i, p) in self.problem.parts.iter().enumerate() {
            let f = &self.board.footprints[i];
            if crate::alike::is_marked(p, &f.lib_id) {
                kinds.entry(&f.lib_id).or_default().push(i as u32);
            }
        }
        let all: Vec<Remark> = kinds.into_values().filter(|of| of.len() > 2).map(|of| self.turned_alike(&of)).collect();
        self.add(Habit::SameWay, all);
    }

    fn in_line(&mut self) {
        let small: Vec<u32> = (0..self.places.len() as u32).filter(|&i| {
            let p = &self.problem.parts[i as usize];
            p.kind.is_passive() && p.pads.len() == 2
        }).collect();
        let side = |i: u32| self.board.footprints[i as usize].side;
        let mut all = Vec::new();
        for &i in &small {
            let own = middle(&self.bodies[i as usize]);
            let (mut has_neighbour, mut is_in_line) = (false, false);
            for &j in small.iter().filter(|&&j| j != i && side(j) == side(i)) {
                if gap(&self.bodies[i as usize], &self.bodies[j as usize]) < NEIGHBOUR {
                    has_neighbour = true;
                    let by = middle(&self.bodies[j as usize]) - own;
                    is_in_line |= mm(i64::from(by.x.abs().min(by.y.abs()))) <= IN_LINE;
                }
            }
            if has_neighbour {
                all.push(self.remark(&[i], f64::from(u8::from(is_in_line)), || {
                    format!("{} is not in line with its neighbours", self.name(i))
                }));
            }
        }
        self.add(Habit::InLine, all);
    }
}
