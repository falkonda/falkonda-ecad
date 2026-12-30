//! The ways from two pads to a place where a pair starts side by side, while the pairs are planned.
//!
//! The lines themselves are routed later, like other tracks. But where a pair starts is only a good place
//! if there is room for both of these ways, so they are there from the beginning: others see that the room
//! is taken, and the pair starts elsewhere if others need it more.

use crate::grid::{BLOCKED, FREE, Maps, STEPS};
use crate::joined::ByNode;
use crate::pairs::{Gate, GateId};
use crate::search::Queue;
use crate::solid::side_to_side;
use crate::task::{Pin, SLACK, Task};
use crate::world::Piece;
use ecad_geom::{Rect, Vec2};
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::Arc;

/// The way of one line, as a net of its own takes it on the grid. All of it is as thin as the line may be.
#[derive(Clone, Debug)]
pub struct Lead {
    pub net: u32,
    pub nodes: Vec<u32>,
    /// What it costs, in nanometres.
    cost: f64,
}

/// The ways of both lines to a gate.
#[derive(Clone, Debug)]
pub struct Both {
    pub lines: Arc<[Lead; 2]>,
    /// How long they are, with what vias cost and how much they differ, in nanometres.
    pub long: f64,
    /// So much longer they are than if they were not in each other's way.
    pub more: f64,
}

/// For each gate where lines still have to be led to, the best ways if nothing else moves.
pub type Leads = HashMap<GateId, Both>;

/// What it costs more for a net, in steps, to be at a node, or with a via there. Infinite where it cannot be.
pub type Dear<'a> = &'a dyn Fn(u32, u32, bool) -> f32;

pub fn find(task: &Task, maps: &Maps) -> Leads {
    /// So many points are enough for the few millimetres that it is.
    const MOST: usize = 30_000;
    let gates = task.pins.iter().enumerate().flat_map(|(p, pin)| pin.gates.iter().enumerate().map(move |(i, g)| ((p as u32, i as u32), g)));
    let open: Vec<(GateId, &Gate)> = gates.filter(|(_, g)| g.is_open()).collect();
    // A pin has a hundred gates. How far it is to its pads from everywhere around them only has to be found once, and then each
    // of them finds its way there without a detour. All gates of a pin have the same pads.
    let mut one_each: Vec<(u32, &Gate)> = open.iter().map(|(id, g)| (id.0, *g)).collect();
    one_each.dedup_by_key(|o| o.0);
    let far = |(pin, g): (u32, &Gate)| Some((pin, Look::of_both(task, maps, g, pin, MOST)?.each_ref().map(Look::far)));
    let far: HashMap<u32, [Far; 2]> = one_each.into_par_iter().filter_map(far).collect();
    let found = |(id, g): (GateId, &Gate)| Some((id, both(task, maps, g, id.0, &|_, _, _| 0.0, MOST, far.get(&id.0))?));
    open.into_par_iter().filter_map(found).collect()
}

/// Looks for the ways of both lines to a gate of a pin, at so many points at most for each.
pub fn both(task: &Task, maps: &Maps, gate: &Gate, pin: u32, dear: Dear<'_>, most: usize, far: Option<&[Far; 2]>) -> Option<Both> {
    let [p, n] = Look::of_both(task, maps, gate, pin, most)?;
    let (far_p, far_n) = (far.map(|f| &f[0]), far.map(|f| &f[1]));
    // Where a line goes on, the other one has no room.
    let [end_p, end_n] = [&p, &n].map(|l| l.end());
    let (alone_p, alone_n) = (p.way(&[end_n], dear, far_p)?, n.way(&[end_p], dear, far_n)?);
    let cost = |both: &[Lead; 2]| both[0].cost + both[1].cost + (both[0].cost - both[1].cost).abs();
    let long = |both: &[Lead; 2]| {
        let [a, b] = [(&p, &both[0]), (&n, &both[1])].map(|(l, lead)| l.length_of(lead));
        a + b + (a - b).abs()
    };
    let with_end = |l: &Look, lead: &Lead| l.pieces(lead).chain([l.end()]).collect::<Vec<Piece>>();
    let (of_p, of_n) = (with_end(&p, &alone_p), with_end(&n, &alone_n));
    if of_p.iter().all(|a| of_n.iter().all(|b| p.is_clear(a, b))) {
        let lines = [alone_p, alone_n];
        return Some(Both { long: long(&lines), more: 0.0, lines: Arc::new(lines) });
    }
    let expected = long(&[alone_p.clone(), alone_n.clone()]);
    let first = n.way(&of_p, dear, far_n).map(|n| [alone_p, n]);
    let second = p.way(&of_n, dear, far_p).map(|p| [p, alone_n]);
    let best = first.into_iter().chain(second).min_by(|a, b| cost(a).total_cmp(&cost(b)))?;
    Some(Both { long: long(&best), more: (long(&best) - expected).max(0.0), lines: Arc::new(best) })
}

/// How far it is to a pad from the points around it, in steps, with vias and past all that does not move.
pub struct Far {
    /// The first and last column and row, and how many there are in the whole grid and on one layer of it.
    x: (usize, usize),
    y: (usize, usize),
    columns: usize,
    sheet: usize,
    steps: Vec<f32>,
}

impl Far {
    fn new(maps: &Maps, layers: usize, [x0, y0, x1, y1]: [usize; 4]) -> Far {
        Far { x: (x0, x1), y: (y0, y1), columns: maps.grid.columns, sheet: maps.grid.sheet, steps: vec![f32::INFINITY; layers * (x1 - x0) * (y1 - y0)] }
    }

    fn place(&self, node: u32) -> Option<usize> {
        let (layer, i) = (node as usize / self.sheet, node as usize % self.sheet);
        let (x, y) = (i % self.columns, i / self.columns);
        let is_in = (self.x.0..self.x.1).contains(&x) && (self.y.0..self.y.1).contains(&y);
        is_in.then(|| (layer * (self.y.1 - self.y.0) + y - self.y.0) * (self.x.1 - self.x.0) + x - self.x.0)
    }

    fn of(&self, node: u32) -> f64 {
        self.place(node).map_or(f64::INFINITY, |i| self.steps[i] as f64)
    }
}

/// Looks for the way of one line to a gate.
struct Look<'a> {
    task: &'a Task,
    maps: &'a Maps,
    gate: &'a Gate,
    pin: &'a Pin,
    net: u32,
    /// Which line it is.
    line: usize,
    /// The maps of the thinnest track and the smallest via.
    track: usize,
    via: usize,
    most: usize,
    /// The points near the gate where it may arrive.
    ends: Vec<u32>,
    /// The least and the most that a track, a via from a track and two vias of both lines are apart anywhere.
    gaps: [(f64, f64); 3],
}

impl<'a> Look<'a> {
    fn of_both(task: &'a Task, maps: &'a Maps, gate: &'a Gate, pin: u32, most: usize) -> Option<[Look<'a>; 2]> {
        let pair = &task.pairs[task.nets[task.pins[pin as usize].net as usize].of_pair?];
        let gaps = task.gaps_anywhere(pair.nets.map(|n| task.nets[n as usize].class));
        let look = [0, 1].map(|k| Look::new(task, maps, gate, pair.nets[k], k, most, gaps));
        let [Some(p), Some(n)] = look else { return None };
        Some([p, n])
    }

    fn new(task: &'a Task, maps: &'a Maps, gate: &'a Gate, net: u32, line: usize, most: usize, gaps: [(f64, f64); 3]) -> Option<Look<'a>> {
        let pin = task.pins.iter().find(|p| p.net == net && p.center == gate.pads[line])?;
        let class = task.nets[net as usize].class;
        let (track, via) = (maps.of_net[net as usize].1 as usize, maps.via_of[class][1] as usize);
        let mut out = Look { task, maps, gate, pin, net, line, track, via, most, ends: Vec::new(), gaps };
        let (grid, to) = (&maps.grid, out.end().a);
        let [x0, y0, x1, y1] = grid.around(&Rect::of([to.round()]), grid.step);
        let near = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (gate.layer * grid.sheet + y * grid.columns + x) as u32));
        out.ends = near.filter(|&n| out.is_free(n) && (out.place(n) - to).length() < 1.2 * grid.step).collect();
        Some(out)
    }

    /// What of the line is next to the other one before the gate, and right behind it.
    fn end(&self) -> Piece {
        /// Nobody knows yet where the pair goes on, but not so soon to the side, in nanometres.
        const FAR: f64 = 500_000.0;
        let from = self.gate.fans[self.line][self.gate.fans[self.line].len() - 1];
        let to = self.gate.at + self.gate.across.scaled(if self.line == 0 { 1.0 } else { -1.0 }) + self.gate.way.scaled(FAR);
        Piece { net: self.net, layers: 1 << self.gate.layer, a: from, b: to, half: self.gate.half, drill: 0.0 }
    }

    fn place(&self, node: u32) -> Vec2 {
        let sheet = self.maps.grid.sheet;
        self.maps.place(node as usize / sheet, node as usize % sheet)
    }

    fn is_free(&self, node: u32) -> bool {
        let owner = self.maps.cell(self.track, node as usize) & BLOCKED;
        owner == FREE || owner == self.net
    }

    fn step(&self, from: u32, to: u32) -> Piece {
        let sheet = self.maps.grid.sheet;
        let size = self.maps.vias[self.via].size;
        if from as usize / sheet != to as usize / sheet {
            let at = self.maps.via_place(self.via, from as usize % sheet);
            return Piece { net: self.net, layers: (1 << self.task.layers.len()) - 1, a: at, b: at, half: size.width / 2.0, drill: size.drill };
        }
        let layer = from as usize / sheet;
        Piece { net: self.net, layers: 1 << layer, a: self.place(from), b: self.place(to), half: self.maps.tracks[self.track].half[layer], drill: 0.0 }
    }

    fn pieces<'b>(&'b self, lead: &'b Lead) -> impl Iterator<Item = Piece> + 'b {
        // Steps into the same direction are one.
        let way = |s: &[u32]| s[1] as i64 - s[0] as i64;
        let steps = lead.nodes.windows(2).collect::<Vec<_>>();
        steps.chunk_by(|a, b| way(a) == way(b)).map(|s| self.step(s[0][0], s[s.len() - 1][1])).collect::<Vec<_>>().into_iter()
    }

    fn length_of(&self, lead: &Lead) -> f64 {
        let of = |p: Piece| if p.drill > 0.0 { self.task.via_price * 1e6 } else { (p.b - p.a).length() };
        self.pieces(lead).map(of).sum()
    }

    /// Whether two pieces of the two lines are far enough from each other.
    fn is_clear(&self, a: &Piece, b: &Piece) -> bool {
        let both_drilled = a.drill > 0.0 && b.drill > 0.0;
        if a.layers & b.layers == 0 && !both_drilled {
            return true;
        }
        let far = side_to_side(a.a, a.b, b.a, b.b);
        if both_drilled && far < (a.drill + b.drill) / 2.0 + self.task.hole_gap - SLACK {
            return false;
        }
        if a.layers & b.layers == 0 {
            return true;
        }
        let kind = if both_drilled { 2 } else if a.drill > 0.0 || b.drill > 0.0 { 1 } else { 0 };
        let between = far - a.half - b.half + SLACK;
        let (least, most) = self.gaps[kind];
        // Which areas they are in takes long to find out.
        between >= most || between >= least && {
            let gap = self.task.gap_of(a, b);
            between >= [gap.track, gap.via, gap.vias][kind]
        }
    }

    /// Whether a point is on the pad.
    fn is_there(&self, node: u32) -> bool {
        let (at, goal) = (self.place(node), self.pin.center);
        (at - goal).length() <= self.size() && self.pin.on(node as usize / self.maps.grid.sheet).is_some_and(|s| s.distance(at, 1.0) == 0.0)
    }

    /// Half of the size of the pad, from corner to corner.
    fn size(&self) -> f64 {
        self.pin.copper.iter().map(|c| c.1.bounds.size()).map(|s| f64::hypot(s.0 as f64, s.1 as f64) / 2.0).fold(0.0, f64::max)
    }

    /// Whether the smallest via has room.
    fn takes_via(&self, i: usize) -> bool {
        let owner = self.maps.of_via(self.via)[i] & BLOCKED;
        !self.task.nets[self.net as usize].no_vias && (owner == FREE || owner == self.net)
    }

    /// The points next to one on its layer.
    fn beside(&self, node: u32) -> impl Iterator<Item = (u32, f64)> + '_ {
        let grid = &self.maps.grid;
        let (layer, i) = (node as usize / grid.sheet, node as usize % grid.sheet);
        let (x, y) = ((i % grid.columns) as i32, (i / grid.columns) as i32);
        let is_in = |x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < grid.columns && (y as usize) < grid.rows;
        let all = STEPS.iter().map(move |(dx, dy)| (x + dx, y + dy, grid.step * f64::hypot(*dx as f64, *dy as f64)));
        all.filter(move |&(x, y, _)| is_in(x, y)).map(move |(x, y, far)| ((layer * grid.sheet + y as usize * grid.columns + x as usize) as u32, far))
    }

    /// How far it is to the pad from all points around it, if nothing else has to be kept clear of.
    fn far(&self) -> Far {
        /// Gates are not further from the pads than this, in nanometres, with some room for detours.
        const AROUND: f64 = 6_000_000.0;
        let grid = &self.maps.grid;
        let layers = self.task.layers.len();
        let mut far = Far::new(self.maps, layers, grid.around(&Rect::of([self.pin.center.round()]), self.size() + AROUND));
        let mut queue = Queue::default();
        let reach = |far: &mut Far, queue: &mut Queue, node: u32, cost: f32| {
            if let Some(i) = far.place(node).filter(|&i| cost < far.steps[i]) {
                far.steps[i] = cost;
                queue.push((cost, node));
            }
        };
        let [x0, y0, x1, y1] = grid.around(&Rect::of([self.pin.center.round()]), self.size() + grid.step);
        let near = (0..layers).flat_map(|l| (y0..y1).flat_map(move |y| (x0..x1).map(move |x| (l * grid.sheet + y * grid.columns + x) as u32)));
        near.filter(|&n| self.is_free(n) && self.is_there(n)).for_each(|n| reach(&mut far, &mut queue, n, 0.0));
        let barred = self.task.nets[self.net as usize].barred;
        let via = (self.task.via_price * 1e6 / grid.step) as f32;
        while let Some((cost, n)) = queue.pop() {
            if far.place(n).is_none_or(|i| cost > far.steps[i]) {
                continue;
            }
            let (layer, i) = (n as usize / grid.sheet, n as usize % grid.sheet);
            if barred >> layer & 1 == 0 {
                // It also looks at points where only a via has room, which others may come from.
                let beside = self.beside(n).filter(|&(n, _)| self.is_free(n) || self.takes_via(n as usize % grid.sheet));
                beside.for_each(|(to, more)| reach(&mut far, &mut queue, to, cost + (more / grid.step) as f32));
            }
            if self.takes_via(i) {
                (0..layers).for_each(|l| reach(&mut far, &mut queue, (l * grid.sheet + i) as u32, cost + via));
            }
        }
        far
    }

    /// The best way that keeps clear of pieces of the other line.
    fn way(&self, others: &[Piece], dear: Dear<'_>, far: Option<&Far>) -> Option<Lead> {
        let (grid, task) = (&self.maps.grid, self.task);
        let (sheet, layers) = (grid.sheet, task.layers.len());
        let net = &task.nets[self.net as usize];
        let is_clear = |p: Piece| others.iter().all(|o| self.is_clear(&p, o));
        // It looks from the gate towards the pad.
        let goal = self.pin.center;
        let size = self.size();
        let left = |n: u32| match far {
            Some(far) => far.of(n) * grid.step,
            None => ((self.place(n) - goal).length() - size).max(0.0),
        };
        let mut best: ByNode<(f64, u32)> = ByNode::default();
        let mut heap = BinaryHeap::new();
        for &n in self.ends.iter().filter(|&&n| left(n) < f64::INFINITY && is_clear(self.step(n, n))) {
            let far = (self.place(n) - self.end().a).length();
            best.insert(n, (far, n));
            heap.push((Reverse((far + left(n)) as u64), n));
        }
        let mut seen = 0;
        while let Some((Reverse(cost), n)) = heap.pop() {
            let long = best[&n].0;
            if cost as f64 > long + left(n) + 1.0 {
                continue;
            }
            seen += 1;
            if self.is_there(n) {
                let mut nodes = vec![n];
                while let Some(&(_, before)) = best.get(&nodes[nodes.len() - 1]).filter(|b| b.1 != nodes[nodes.len() - 1]) {
                    nodes.push(before);
                }
                return Some(Lead { net: self.net, nodes, cost: long });
            }
            if seen > self.most {
                return None;
            }
            let (layer, i) = (n as usize / sheet, n as usize % sheet);
            let go = |best: &mut ByNode<(f64, u32)>, heap: &mut BinaryHeap<(Reverse<u64>, u32)>, to: u32, more: f64| {
                let long = long + more + grid.step * dear(self.net, to, to as usize / sheet != layer) as f64;
                if (long + left(to)).is_finite() && best.get(&to).is_none_or(|b| long + 1.0 < b.0) {
                    best.insert(to, (long, n));
                    heap.push((Reverse((long + left(to)) as u64), to));
                }
            };
            if net.barred >> layer & 1 == 0 {
                for (to, more) in self.beside(n) {
                    // Most points have been reached from elsewhere already.
                    let is_better = best.get(&to).is_none_or(|b| long + more + 1.0 < b.0);
                    if is_better && self.is_free(to) && is_clear(self.step(n, to)) {
                        go(&mut best, &mut heap, to, more);
                    }
                }
            }
            if self.takes_via(i) && is_clear(self.step(n, ((layer + 1) % layers.max(2) * sheet + i) as u32)) {
                (0..layers).filter(|&l| l != layer).for_each(|l| go(&mut best, &mut heap, (l * sheet + i) as u32, task.via_price * 1e6));
            }
        }
        None
    }
}
