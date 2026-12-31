//! A look at a search from its end, on all points and with all that is in the way. Pads of a dense plug or chip are
//! often easy to get close to and hard to reach: a search from the other side then looks at everything that is as
//! close, up to the whole board, before it pays for the last bit. From the end, that bit is found after few points.

use crate::grid::{BLOCKED, FREE, STEPS};
use crate::search::{MAX_KINDS, Nodes, Query, Queue, VIA_IN_PAD, View, step_factor};

/// Room for such looks, kept from one search to the next.
#[derive(Default)]
pub struct Pocket {
    nodes: Nodes,
    /// The last search in which vias were looked at from each place, for each side that a pair may be on.
    hubs: Vec<u32>,
    heap: Queue,
    round: u32,
    /// Whether it knows anything about this search.
    pub is_on: bool,
    /// From all points that it did not get to it costs at least this.
    least: f32,
    /// The least that a step costs.
    step: f32,
    /// The columns and rows around all points that it got to, with the next ones.
    x: (usize, usize),
    y: (usize, usize),
    /// How many points were looked at in this search.
    pub visited: u64,
}

const DONE: u32 = 1;

impl Pocket {
    /// Forgets the last search.
    pub fn clear(&mut self) {
        self.is_on = false;
        self.visited = 0;
    }

    /// Gives the room for points back.
    pub fn give_back(&mut self) {
        self.nodes = Nodes::default();
    }

    /// Begins at the ends: points of the window on all copies of the layers, `size` in all, and what they cost.
    pub fn begin(&mut self, q: &Query<'_>, size: usize, ends: impl Iterator<Item = (usize, f32)>) {
        let w = q.window;
        let place = (w.x1 - w.x0) * (w.y1 - w.y0);
        self.nodes.reserve(size);
        if self.hubs.len() < 2 * place {
            self.hubs.resize(2 * place, 0);
        }
        self.round += 1;
        if self.round >= u32::MAX >> 1 {
            self.nodes = Nodes::default();
            self.nodes.reserve(size);
            self.hubs.fill(0);
            self.round = 1;
        }
        self.heap.clear();
        self.is_on = true;
        self.least = 0.0;
        self.step = q.costs.layers.iter().flatten().fold(f32::INFINITY, |m, c| m.min(*c));
        (self.x, self.y) = ((usize::MAX, 0), (usize::MAX, 0));
        for (i, cost) in ends {
            self.reach(i, cost);
        }
    }

    #[inline]
    fn reach(&mut self, i: usize, cost: f32) {
        let (old, mark) = self.nodes.pair(i);
        if mark >> 1 != self.round || mark & DONE == 0 && cost < old {
            self.nodes.set_pair(i, (cost, self.round << 1));
            self.heap.push((cost, i as u32));
        }
    }

    /// What it costs at least from a point to the end. `i` counts through the whole window, where `x` and `y` are its
    /// column and row.
    #[inline]
    pub fn left(&self, i: usize, x: usize, y: usize) -> f32 {
        let (cost, mark) = self.nodes.pair(i);
        if mark >> 1 == self.round && mark & DONE == DONE {
            return cost;
        }
        self.least + self.step * self.beside(x, y)
    }

    /// The same for all layers together, where it only knows it from outside.
    #[inline]
    pub fn least(&self, x: usize, y: usize) -> f32 {
        let far = self.beside(x, y);
        if far > 0.0 { self.least + self.step * far } else { 0.0 }
    }

    /// How many steps it is to the points that it got to.
    #[inline]
    fn beside(&self, x: usize, y: usize) -> f32 {
        let off = |(from, to): (usize, usize), at: usize| (from.saturating_sub(at)).max(at.saturating_sub(to)) as f32;
        let (dx, dy) = (off(self.x, x), off(self.y, y));
        dx.max(dy) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dy)
    }

    /// Looks at so many points in all. The pairs of [`View`]s are those of the layers, then come those of the vias.
    pub fn extend(&mut self, q: &Query<'_>, views: &[(View<'_>, View<'_>)], vias: &[(View<'_>, u32)], to: u64) {
        let (maps, grid) = (q.maps, &q.maps.grid);
        let (w, h) = (q.window.x1 - q.window.x0, q.window.y1 - q.window.y0);
        let thinner = maps.narrow[q.net as usize];
        let all = (1u32 << grid.layers) - 1;
        while self.visited < to {
            let Some((cost, i)) = self.heap.pop() else {
                self.least = f32::INFINITY;
                return;
            };
            let i = i as usize;
            let (now, mark) = self.nodes.pair(i);
            if mark & DONE == DONE || now < cost {
                continue;
            }
            self.nodes.set_pair(i, (cost, mark | DONE));
            self.visited += 1;
            // Things come out of the queue nearly in order.
            self.least = self.least.max(cost - Queue::WIDTH);
            let (level, lx, ly) = (i / (w * h), i % w, i / w % h);
            self.x = (self.x.0.min(lx.saturating_sub(1)), self.x.1.max(lx + 1));
            self.y = (self.y.0.min(ly.saturating_sub(1)), self.y.1.max(ly + 1));
            let (layer, copy) = (level % grid.layers, level / grid.layers);
            let (x, y) = (lx + q.window.x0, ly + q.window.y0);
            let at = y * grid.columns + x;
            // Steps that lead here.
            if q.barred >> layer & 1 == 0 && !q.closed.is_some_and(|c| c.has_track(layer * grid.sheet + at)) {
                let history = 1.0 + maps.history[maps.history_at(layer, x, y)];
                let costs = &q.costs.layers[layer];
                for (d, &(dx, dy)) in STEPS.iter().enumerate() {
                    let (px, py) = (lx as i32 - dx, ly as i32 - dy);
                    if px < 0 || py < 0 || px as usize >= w || py as usize >= h {
                        continue;
                    }
                    let from = (at as i64 - dy as i64 * grid.columns as i64 - dx as i64) as usize;
                    let (f, _) = step_factor(&views[layer], thinner, from, at, d);
                    if f < f32::INFINITY {
                        let axis = [0, 2, 1, 2][d & 3];
                        let long = if axis == 2 { std::f32::consts::SQRT_2 } else { 1.0 };
                        self.reach((level * h + py as usize) * w + px as usize, cost + long * costs[axis] * f * history);
                    }
                }
            }
            // Vias that lead here. After one, a pair is on another copy of its side.
            if q.no_vias || q.is_pair && copy < 2 || q.closed.is_some_and(|c| c.has_via(at)) {
                continue;
            }
            let is_in_pad = maps.is_in_pad(at);
            let owner = views[layer].1.cells[at] & BLOCKED;
            if q.barred >> layer & 1 == 1 && !is_in_pad || owner != FREE && owner != q.net {
                continue;
            }
            let side = copy & 1;
            let hub = (side * h + ly) * w + lx;
            let is_known = self.hubs[hub] == self.round;
            let history = 1.0 + maps.history[maps.history_at(grid.layers, x, y)];
            for (k, (view, joins)) in vias.iter().enumerate().filter(|v| v.1.1 >> layer & 1 == 1).take(MAX_KINDS) {
                // One from here through the whole board costs no less than from where it got first.
                if is_known && joins & all == all {
                    continue;
                }
                let f = q.costs.of_kind(k) * view.factor(at);
                if f == f32::INFINITY {
                    continue;
                }
                let in_pad = if is_in_pad && k < 2 { VIA_IN_PAD } else { 1.0 };
                let cost = cost + (q.costs.via + (f - 1.0) * q.costs.via.max(4.0)) * history * in_pad;
                for l in (0..grid.layers).filter(|&l| l != layer && joins >> l & 1 == 1) {
                    self.reach(((l + copy * grid.layers) * h + ly) * w + lx, cost);
                    if q.is_pair {
                        self.reach(((l + side * grid.layers) * h + ly) * w + lx, cost);
                    }
                }
            }
            self.hubs[hub] = self.round;
        }
    }
}
