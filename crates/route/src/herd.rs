//! Leads all tracks at one side of a part to it again at once, after it moved.
//!
//! One after the other, the first ones shut the way for the last ones, which then need vias. Here
//! each track may keep as much of itself as it likes and leaves the rest. Where two of them want
//! the same place, it gets more expensive for both with each round, as in [`crate::together`],
//! until one of them turns off earlier or later. So a bus stays a bus.

use crate::chain::Chain;
use crate::dir::Dir;
use crate::item::Kinds;
use crate::line::Line;
use crate::maze::{Fineness, Known, Maze, Port};
use crate::mend::VIA;
use crate::seg::distance;
use crate::together::are_apart;
use crate::world::{Filter, ItemId, NodeId, Search, World};
use ecad_geom::{Nm, Pt, pt};
use std::time::Instant;

/// A track that has to get to another place with its last end.
pub struct Tail<'a> {
    /// How it was.
    pub line: &'a Line,
    pub to: Pt,
    /// Tells what it can't get past.
    pub fixed: Filter<'a>,
    /// Tells what matters at all.
    pub counts: Filter<'a>,
    /// Tells which of the things in the way can make way.
    pub loose: &'a dyn Fn(ItemId) -> bool,
}

pub struct Herd<'a> {
    pub world: &'a World<'a>,
    pub node: NodeId,
    /// All as wide and on the same layer.
    pub tails: Vec<Tail<'a>>,
    /// How far apart their middles are.
    pub pitch: Nm,
    /// So much of each may change, from its last end on.
    pub reach: i64,
    pub until: Instant,
}

/// The old track, and the places where it can be left.
struct Stem {
    chain: Chain,
    /// The points of it that are ports, by number.
    cuts: Vec<usize>,
    /// The places of the grid beside it in order, each with the first cut that comes after it.
    cells: Vec<(usize, usize)>,
}

/// A way that a track takes: from this cut on along that chain.
struct Way {
    cut: usize,
    path: Chain,
    whole: Chain,
    /// The places that are too near to it, and those that are so for sure.
    near: Vec<usize>,
    tight: Vec<usize>,
}

const ROUNDS: usize = 20;
/// So many rounds may pass in which nothing gets better.
const PATIENT: usize = 4;
/// How much more a step costs where something has to make way.
const OVER: u32 = 3;
/// What is kept of a track costs so much of its length, so that as much as possible stays.
const KEPT: i64 = 90;
/// With a longer way than this around the others, one on another layer is better.
const DETOUR: u32 = 2 * VIA as u32;
const MOST_EXTRA: u32 = 20_000_000;

impl Herd<'_> {
    /// The new ways, whole from the first end on. Those that find none, or none beside the others,
    /// are left out.
    pub fn find(&self) -> Vec<Option<Chain>> {
        const FINE: Nm = 4;
        const MOST: Nm = 500;
        let count = self.tails.len();
        let none = || vec![None; count];
        let finest = (self.pitch / FINE).max(1);
        let mut stems: Vec<Stem> = self.tails.iter().map(|t| self.stem(t, finest)).collect();
        let ports: Vec<[Vec<Port>; 2]> =
            stems.iter().zip(&self.tails).map(|(s, t)| [starts(s), self.ends(t)]).collect();
        let all: Vec<Pt> = ports.iter().flatten().flatten().map(|p| p.at).collect();
        let width = self.tails[0].line.width;
        let margin = 8 * self.pitch;
        let fineness = Fineness { finest, most: MOST, margin, run: width / 2 };
        let mut known = Known::new();
        let (mut mazes, mut over): (Vec<Maze>, Vec<Vec<u32>>) = (Vec::new(), Vec::new());
        for t in &self.tails {
            // Ports are only joined to the grid past what is fixed.
            let search = Search { filter: Some(t.fixed), ..Search::any(Kinds::ANY) };
            let places = all.iter().copied();
            let mut maze = Maze::close_around(self.world, self.node, search, t.line, places, fineness);
            let price = OVER * maze.step() as u32;
            over.push(maze.block_or_price(t.counts, t.loose, price, &mut known));
            mazes.push(maze);
        }
        let step = mazes[0].step();
        let links: Vec<_> = Maze::prepare_each(&mazes, &ports, &[]);
        for (stem, maze) in stems.iter_mut().zip(&mazes) {
            let mut next = 0;
            for i in 0..stem.chain.sides() {
                while next < stem.cuts.len() && stem.cuts[next] <= i {
                    next += 1;
                }
                if next == stem.cuts.len() {
                    break;
                }
                stem.cells.extend(maze.beside(&stem.chain.side(i)).into_iter().map(|c| (c, next)));
            }
        }

        let size = mazes[0].size();
        // How many ways each place is too close to, and how often it was fought for.
        let (mut taken, mut tight) = (vec![0u32; size], vec![0u32; size]);
        let mut history = vec![0u32; size];
        let mut extra = vec![0u32; size];
        let mut ways: Vec<Option<Way>> = (0..count).map(|_| None).collect();
        // Tracks of the same net may touch.
        let net = |i: usize| self.tails[i].line.net;
        let count_in = |ways: &[Option<Way>], i: usize, taken: &mut [u32], tight: &mut [u32], is_in: bool| {
            for way in ways.iter().enumerate().filter(|(k, _)| net(*k) == net(i)).filter_map(|(_, w)| w.as_ref()) {
                let by = |t: &mut u32| if is_in { *t += 1 } else { *t -= 1 };
                way.near.iter().for_each(|&c| by(&mut taken[c]));
                way.tight.iter().for_each(|&c| by(&mut tight[c]));
            }
        };
        let (mut least, mut stuck) = (usize::MAX, 0);
        let mut most = vec![u32::MAX; count];
        'rounds: for round in 0..ROUNDS {
            let price = if round == 0 { 0 } else { (i64::from(step) * (1 << round.min(6)) / 4) as u32 };
            let mut has_changed = false;
            for i in (0..count).filter(|&i| links[i].is_some()) {
                count_in(&ways, i, &mut taken, &mut tight, false);
                let is_fine = |w: &Way| {
                    mazes[i].along(&w.path).into_iter().all(|c| taken[c] == 0)
                        && stems[i].cells.iter().all(|&(c, cut)| cut > w.cut || tight[c] == 0)
                };
                if !ways[i].as_ref().is_some_and(is_fine) {
                    if Instant::now() > self.until {
                        ways[i] = None;
                        break 'rounds;
                    }
                    let cost = |t: u32, h: u32| {
                        if t == 0 { h } else { t.saturating_mul(price).saturating_add(h) }.min(MOST_EXTRA)
                    };
                    for ((e, &t), &h) in extra.iter_mut().zip(&taken).zip(&history) {
                        *e = cost(t, h);
                    }
                    extra.iter_mut().zip(&over[i]).for_each(|(e, o)| *e = e.saturating_add(*o));
                    mazes[i].set_extra(&extra);
                    let mut more = vec![0u32; stems[i].cuts.len()];
                    for &(c, cut) in stems[i].cells.iter().filter(|(c, _)| tight[*c] > 0) {
                        more[cut] = more[cut].saturating_add(cost(tight[c], 0));
                    }
                    for k in 1..more.len() {
                        more[k] = more[k].saturating_add(more[k - 1]).min(MOST_EXTRA);
                    }
                    let to = self.tails[i].to;
                    let path = links[i].as_ref().and_then(|l| mazes[i].find_from(l, &more, to, most[i]));
                    let path = path.filter(|p| p.end.is_some());
                    if round == 0 && let Some(path) = &path {
                        most[i] = path.cost.saturating_add(DETOUR);
                    }
                    ways[i] = path.map(|path| {
                        let mut whole = stems[i].chain.slice(0, stems[i].cuts[path.start]);
                        let mut chain = path.chain;
                        // From where it comes to the pad straight on.
                        chain.push(self.tails[i].to);
                        whole.append(&chain);
                        whole.simplify(0);
                        Way {
                            cut: path.start,
                            near: mazes[i].near(&whole, self.pitch - 20),
                            tight: mazes[i].near(&chain, self.pitch - step * 3 / 4),
                            path: chain,
                            whole,
                        }
                    });
                    has_changed = true;
                }
                count_in(&ways, i, &mut taken, &mut tight, true);
            }
            if !has_changed {
                break;
            }
            let mut fights = 0;
            for (i, way) in ways.iter().enumerate() {
                let Some(way) = way else { continue };
                count_in(&ways, i, &mut taken, &mut tight, false);
                for c in mazes[i].along(&way.path).into_iter().filter(|&c| taken[c] > 0) {
                    history[c] = (history[c] + (step / 2) as u32).min(MOST_EXTRA);
                    fights += 1;
                }
                count_in(&ways, i, &mut taken, &mut tight, true);
            }
            // Some fights have no end, such as at pads that stand too close.
            stuck = if fights < least { 0 } else { stuck + 1 };
            least = least.min(fights);
            if stuck == PATIENT {
                break;
            }
        }
        // Whoever is in the way of the most others goes.
        let mut out = none();
        for (out, way) in out.iter_mut().zip(ways) {
            *out = way.map(|w| w.whole).filter(|w| w.self_crossing().is_none());
        }
        loop {
            let clashes = |i: usize| {
                let Some(own) = &out[i] else { return 0 };
                let others = out.iter().enumerate().filter(|(k, _)| net(*k) != net(i));
                others.filter(|(k, o)| {
                    o.as_ref().is_some_and(|o| !are_apart(own, o, self.pitch - 20) && !self.were_near(i, *k, own, o))
                }).count()
            };
            let worst = (0..count).map(|i| (clashes(i), i)).max().filter(|w| w.0 > 0);
            let Some((_, i)) = worst else { return out };
            out[i] = None;
        }
    }

    /// Whether two of them are no closer than they were at the start.
    fn were_near(&self, a: usize, b: usize, new_a: &Chain, new_b: &Chain) -> bool {
        let least = |a: &Chain, b: &Chain| {
            use crate::seg::Line as _;
            let all = a.iter().flat_map(|s| b.iter().map(move |t| t.distance_between(&s)));
            all.min().unwrap_or(Nm::MAX)
        };
        let old = least(&self.tails[a].line.chain, &self.tails[b].line.chain);
        old < self.pitch - 20 && least(new_a, new_b) >= old
    }

    /// The pad, and places straight on from it. Between pads that stand close together only those
    /// are sure to be free.
    fn ends(&self, tail: &Tail) -> Vec<Port> {
        const FAR: [Nm; 5] = [1, 2, 3, 5, 8];
        let search = Search { filter: Some(tail.fixed), ..Search::any(Kinds::ANY) };
        let mut out = vec![Port { at: tail.to, dir: Dir::NONE, cost: 0 }];
        for dir in Dir::all() {
            for far in FAR {
                let long = far * self.pitch / 2;
                let v = dir.vector();
                let at = tail.to + pt(v.x * long, v.y * long);
                let line = tail.line.along([tail.to, at].into_iter().collect());
                if self.world.line_hit(self.node, &line, &search).is_some() {
                    break;
                }
                out.push(Port { at, dir, cost: i64::from(distance(tail.to, at)) });
            }
        }
        out
    }

    /// Cuts a track where it can be left: at its corners and at places in between.
    fn stem(&self, tail: &Tail, step: Nm) -> Stem {
        let old = &tail.line.chain;
        // Only the part that is still free can stay.
        let search = Search { filter: Some(tail.fixed), ..Search::any(Kinds::ANY) };
        let is_free = |i: usize| {
            let line = tail.line.along(old.slice(i, i + 1));
            self.world.line_hit(self.node, &line, &search).is_none()
        };
        let sides = (0..old.sides()).take_while(|&i| is_free(i)).count();
        let blocked = (sides < old.sides()).then(|| old.side(sides));
        let long = old.length();
        let (mut chain, mut cuts, mut before) = (Chain::default(), Vec::new(), 0i64);
        let every = 4 * step;
        let is_kept = |at: i64| long - at <= self.reach;
        if is_kept(0) || old.sides() == 0 {
            cuts.push(0);
        }
        if old.arcs().is_empty() {
            chain.push(old.first());
            for i in 0..sides + usize::from(blocked.is_some()) {
                let side = old.side(i);
                let n = distance(side.a, side.b) / every;
                for k in 1..=n {
                    let part = |v: Nm| (i64::from(v) * i64::from(k) / i64::from(n + 1)) as Nm;
                    let by = side.b - side.a;
                    let p = side.a + pt(part(by.x), part(by.y));
                    // Off the direction of the track there would be a small step.
                    let p = side.a + straightened(p - side.a, by);
                    if !is_kept(before + i64::from(distance(side.a, p))) {
                        continue;
                    }
                    if i == sides {
                        let line = tail.line.along([side.a, p].into_iter().collect());
                        if self.world.line_hit(self.node, &line, &search).is_some() {
                            break;
                        }
                    }
                    chain.push_always(p);
                    cuts.push(chain.len() - 1);
                }
                if i == sides {
                    break;
                }
                before += i64::from(distance(side.a, side.b));
                chain.push_always(side.b);
                if is_kept(before) {
                    cuts.push(chain.len() - 1);
                }
            }
        } else {
            chain = old.slice(0, sides);
            for i in 1..=sides {
                before += i64::from(distance(old.side(i - 1).a, old.side(i - 1).b));
                if is_kept(before) && !(old.is_arc_side(i - 1) && !old.is_arc_end(i)) {
                    cuts.push(i);
                }
            }
        }
        cuts.dedup();
        Stem { chain, cuts, cells: Vec::new() }
    }
}

/// A point on a line from zero, exactly on it if that goes level or diagonal.
fn straightened(p: Pt, by: Pt) -> Pt {
    if by.x.abs() == by.y.abs() { pt(p.x, p.x.abs() * by.y.signum()) } else { p }
}

fn starts(stem: &Stem) -> Vec<Port> {
    let mut kept = 0i64;
    let mut last = 0;
    let from = stem.cuts.iter().map(|&cut| {
        while last < cut {
            let side = stem.chain.side(last);
            kept += i64::from(distance(side.a, side.b));
            last += 1;
        }
        let dir = if cut == 0 { Dir::NONE } else { Dir::along(&stem.chain.side(cut - 1)) };
        (cut, kept, Port { at: stem.chain.points()[cut], dir, cost: 0 })
    });
    let mut from: Vec<(usize, i64, Port)> = from.collect();
    let first = from.first().map_or(0, |f| f.1);
    from.iter_mut().for_each(|f| f.2.cost = (f.1 - first) * KEPT / 100);
    from.into_iter().map(|f| f.2).collect()
}
