//! Finds the cheapest way for one connection through the grid.

use crate::chain::Closed;
use crate::grid::{BLOCKED, FREE, Maps, STEP_BITS, STEPS};
use ecad_geom::Vec2;
use crate::guide::Guide;
use crate::joined::ByNode;
use crate::own::Own;
use crate::plane::Islands;
use crate::price::{Group, Prices};

/// What things cost, in steps of the grid.
#[derive(Clone, Debug)]
pub struct Costs {
    pub via: f32,
    /// For each layer, a step across, down, and diagonally.
    pub layers: Vec<[f32; 3]>,
    /// How much worse each net in the way makes a point. Infinite if nets must not be crossed.
    pub conflict: f32,
    /// How much worse than the usual via those are that do not go through the board. Infinite if none may be used.
    pub short: f32,
}

impl Costs {
    /// How much worse a kind of via is: the usual one, the small one, and those that do not go through the board.
    #[inline]
    pub fn of_kind(&self, kind: usize) -> f32 {
        [1.0, SMALL_VIA].get(kind).copied().unwrap_or(self.short)
    }
}

/// Where a search may start or end, with what it costs to get there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Port {
    /// Counts through all layers.
    pub node: u32,
    pub cost: f32,
    /// For a pair, on which side its positive line is, seen from the pads there.
    pub side: bool,
    /// The directions of [`STEPS`] that tracks may leave to, a bit for each.
    pub leaves: u8,
}

impl Port {
    /// All directions.
    pub const ANY: u8 = u8::MAX;

    /// Those that do not go against a direction.
    pub fn along(way: Vec2) -> u8 {
        let goes = |&(x, y): &(i32, i32)| way.dot(Vec2::new(x as f64, y as f64)) > -0.01 * way.length();
        STEPS.iter().enumerate().filter(|(_, s)| goes(s)).fold(0, |all, (d, _)| all | 1 << d)
    }

    /// Whether a way that ends with a step into a direction, if it is one, may end here.
    fn takes(&self, how: u32) -> bool {
        how >= 8 || self.leaves >> ((how + 4) % 8) & 1 == 1
    }
}

/// The part of the grid to look at: first column and row, and the ones after the last. It starts
/// with a whole [`SQUARE`](crate::grid::SQUARE).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Window {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    /// From start to end. Two nodes at the same point on different layers are a via.
    pub nodes: Vec<u32>,
    pub cost: f32,
    /// For a pair, which of the starts and ends it uses. More than one may be at the same node.
    pub ports: Option<[usize; 2]>,
}

#[derive(Clone, Copy, Debug)]
struct Node {
    cost: f32,
    /// The search it was reached in, and in the lowest bits how: a step in one of eight
    /// directions, [`START`], or a via from level `how - VIA`.
    mark: u32,
}

/// Nodes as whole numbers. The system gives room that is all zero only once it is written to, so that
/// searches of a whole board take no more than they look at.
#[derive(Default)]
struct Nodes(Vec<u64>);

impl Nodes {
    #[inline]
    fn get(&self, i: usize) -> Node {
        Node { cost: f32::from_bits((self.0[i] >> 32) as u32), mark: self.0[i] as u32 }
    }

    #[inline]
    fn set(&mut self, i: usize, n: Node) {
        self.0[i] = (n.cost.to_bits() as u64) << 32 | n.mark as u64;
    }

    /// Makes room for so many, all from no search, if there is not enough.
    fn reserve(&mut self, count: usize) {
        if self.0.len() < count {
            // The old room is given back first.
            let more = count.max(self.0.len() * 3 / 2);
            self.0 = Vec::new();
            self.0 = vec![0; more];
        }
    }
}

/// Of a mark, how a node was reached, whether it is done, and where the number of the search starts.
const HOW: u32 = 0xff;
const DONE: u32 = 1 << 8;
const ROUND: u32 = 9;
const START: u32 = 8;
const VIA: u32 = 16;
/// In the queue, stands for all vias from a node.
const VIAS: u32 = 1 << 31;
/// Extra cost for turning by 0, 45, 90, 135 and 180 degrees.
const TURN: [f32; 5] = [0.0, 0.2, 1.5, 8.0, f32::INFINITY];
/// The same for pairs that turn at their vias.
const TURN_AT_VIAS: [f32; 5] = [0.0, 0.5, 3.0, 12.0, 20.0];

/// How much further the rough look goes each time that a search gets to where it ended, as a factor
/// and in steps.
const MORE: (f32, f32) = (1.02, 2.0);
/// No board has more kinds of vias.
const KINDS: usize = 16;
/// How much worse a small via is than the usual one.
pub const SMALL_VIA: f32 = 1.3;
/// The same for a via that does not go through the board: each step more at the factory makes the whole board
/// dearer, so they are only for places where no other one fits.
pub const SHORT_VIA: f32 = 3.0;
/// The same on a board that is too full for vias that all go through it. The factory's extra steps are paid once then,
/// however many there are, and two of them take less room than one that is in the way on all layers.
pub const SHORT_VIA_IF_FULL: f32 = 0.6;
/// How much worse a via in a small pad is: it has to be filled and capped.
pub const VIA_IN_PAD: f32 = 2.5;

/// The nodes where a search ends, and what each costs. They are few, so a bit for each node tells right away that most
/// are none.
#[derive(Default)]
struct Ends {
    bits: Vec<u64>,
    costs: ByNode<f32>,
}

impl Ends {
    /// Forgets those of the last search, for one with so many nodes.
    fn clear(&mut self, count: usize) {
        self.costs.keys().for_each(|&i| self.bits[i as usize / 64] = 0);
        self.costs.clear();
        if self.bits.len() < count.div_ceil(64) {
            self.bits.resize(count.div_ceil(64), 0);
        }
    }

    fn set(&mut self, i: usize, cost: f32) {
        self.bits[i / 64] |= 1 << (i % 64);
        self.costs.insert(i as u32, cost);
    }

    #[inline]
    fn get(&self, i: usize) -> Option<f32> {
        if self.bits[i / 64] >> (i % 64) & 1 == 1 { self.costs.get(&(i as u32)).copied() } else { None }
    }
}

/// Room for searches, kept from one to the next.
#[derive(Default)]
pub struct Scratch {
    nodes: Nodes,
    ends: Ends,
    /// For each place and each group of vias, the least cost with which vias from there were looked at, and in which search.
    hubs: Vec<(u32, f32)>,
    heap: Queue,
    pub guide: Guide,
    round: u32,
    /// How many points were looked at so far.
    pub visited: u64,
}

/// Gives the least first, or nearly: things are sorted into buckets by cost. What is added while it
/// is running should not cost less than what came out last, or else it comes next.
pub struct Queue {
    buckets: Vec<Vec<(f32, u32)>>,
    /// The bucket that is being emptied, and the cost that it starts with.
    now: usize,
    floor: f32,
    /// What costs more than the last bucket has.
    far: Vec<(f32, u32)>,
    left: usize,
}

impl Default for Queue {
    fn default() -> Queue {
        Queue { buckets: vec![Vec::new(); Queue::COUNT], now: 0, floor: 0.0, far: Vec::new(), left: 0 }
    }
}

impl Queue {
    const COUNT: usize = 1024;
    /// How much of the cost goes into one bucket.
    const WIDTH: f32 = 0.25;

    pub fn clear(&mut self) {
        if self.left > 0 {
            self.buckets.iter_mut().for_each(Vec::clear);
        }
        self.far.clear();
        (self.now, self.floor, self.left) = (0, 0.0, 0);
    }

    #[inline]
    pub fn push(&mut self, item: (f32, u32)) {
        let i = ((item.0 - self.floor) * (1.0 / Queue::WIDTH)) as usize;
        if i >= Queue::COUNT {
            self.far.push(item);
            return;
        }
        self.left += 1;
        self.buckets[i.max(self.now)].push(item);
    }

    /// Gives everything in it another cost.
    fn change(&mut self, cost: impl Fn((f32, u32)) -> f32) {
        let mut all = std::mem::take(&mut self.far);
        self.buckets.iter_mut().for_each(|b| all.append(b));
        all.iter_mut().for_each(|item| item.0 = cost(*item));
        (self.now, self.left, self.far) = (0, 0, all);
    }

    fn extend(&mut self, items: Option<(f32, u32)>) {
        items.into_iter().for_each(|i| self.push(i));
    }

    #[inline]
    pub fn pop(&mut self) -> Option<(f32, u32)> {
        if self.left == 0 {
            // Starts again with what was too far away.
            if self.far.is_empty() {
                return None;
            }
            self.now = 0;
            self.floor = self.far.iter().fold(f32::INFINITY, |m, i| m.min(i.0));
            for item in std::mem::take(&mut self.far) {
                self.push(item);
            }
        }
        while self.buckets[self.now].is_empty() {
            self.now += 1;
        }
        self.left -= 1;
        self.buckets[self.now].pop()
    }
}

/// The cells of a map as one net sees them, to which its own copper is no obstacle.
#[derive(Clone, Copy)]
struct View<'a> {
    cells: &'a [u32],
    own: &'a Own,
    /// Where the bits of the map start in `own`.
    bits: usize,
    net: u32,
    conflict: f32,
}

impl<'a> View<'a> {
    fn of_tracks(q: &Query<'a>, map: u16, layer: usize) -> View<'a> {
        let bits = q.own.of_tracks(q.maps.number_of(map as usize, layer));
        View { cells: q.maps.on(map as usize, layer), own: q.own, bits, net: q.net, conflict: q.costs.conflict }
    }

    /// The factor for a track of the net through a cell, or infinity.
    #[inline]
    fn factor(&self, i: usize) -> f32 {
        let cell = self.cells[i];
        let owner = cell & BLOCKED;
        if owner != FREE && owner != self.net {
            return f32::INFINITY;
        }
        let others = self.own.others(cell, self.bits + i);
        if others == 0 { 1.0 } else { 1.0 + self.conflict * others as f32 }
    }

    /// Whether something that does not move is in the way of a step between two cells that are free.
    #[inline]
    fn is_shut(&self, here: usize, there: usize, d: usize) -> bool {
        self.cells[if d < 4 { here } else { there }] & 1 << (STEP_BITS + (d as u32 & 3)) != 0
    }
}

/// The factor for a step of a net between two neighbours on a layer, and whether the track has to be thin.
/// `d` is the direction in [`STEPS`].
#[inline]
fn step_factor((wide, neck): &(View<'_>, View<'_>), thinner: f32, here: usize, there: usize, d: usize) -> (f32, bool) {
    let mut f = f32::INFINITY;
    // Where it comes from there may only have been room for a thin track.
    if !wide.is_shut(here, there, d) {
        f = wide.factor(there).max(wide.factor(here));
    }
    if f > thinner && !neck.is_shut(here, there, d) {
        let thin = thinner * neck.factor(there);
        if thin < f {
            return (thin, true);
        }
    }
    (f, false)
}

#[derive(Clone, Copy)]
pub struct Query<'a> {
    pub maps: &'a Maps,
    pub own: &'a Own,
    pub net: u32,
    pub class: usize,
    pub costs: &'a Costs,
    pub prices: &'a Prices,
    pub starts: &'a [Port],
    pub ends: &'a [Port],
    pub window: Window,
    /// Own vias. Others must not be too close to them.
    pub vias: &'a [u32],
    pub via_distance: f64,
    pub planes: Option<Planes<'a>>,
    /// Whether this is for two lines side by side, which cannot easily turn at vias. They must not
    /// cross, so the positive one leaves on one side and arrives on the other, seen from the pads
    /// there, or they change sides at a via. For that, there is a copy of all layers for each side at
    /// the start, and two more for what comes after a via.
    pub is_pair: bool,
    /// Layers that must not be used.
    pub barred: u32,
    pub no_vias: bool,
    /// Where the net has copper of its own that a way must not touch.
    pub closed: Option<&'a Closed>,
}

/// The copper of a net's planes, and which pieces of it are a start or an end.
#[derive(Clone, Copy)]
pub struct Planes<'a> {
    pub islands: &'a Islands,
    pub starts: &'a [bool],
    pub ends: &'a [bool],
}

impl Query<'_> {
    /// How its tracks see each layer, wide and thin.
    fn views(&self) -> Vec<(View<'_>, View<'_>)> {
        let (wide, neck) = self.maps.of_net[self.net as usize];
        (0..self.maps.grid.layers).map(|l| (View::of_tracks(self, wide, l), View::of_tracks(self, neck, l))).collect()
    }

    /// Of the usual and the small vias, and those that do not go through the board. Pairs only have the first two.
    fn via_views(&self) -> Vec<(View<'_>, u32)> {
        let kinds = if self.is_pair || self.costs.short == f32::INFINITY { 2 } else { usize::MAX };
        let view = |(k, &map): (usize, &u16)| {
            let map = &self.maps.vias[map as usize];
            (View { cells: &map.cells, own: self.own, bits: self.own.of_vias(k), net: self.net, conflict: self.costs.conflict }, map.layers)
        };
        self.maps.via_of[self.class].iter().enumerate().take(kinds).map(view).collect()
    }

    /// The factor for a via between two layers, and which kind it has to be.
    #[inline]
    fn via_factor(&self, views: &[(View<'_>, u32)], at: usize, layers: [usize; 2]) -> (f32, u8) {
        let mut best = (f32::INFINITY, 0);
        for (k, (view, joins)) in views.iter().enumerate() {
            let own = self.costs.of_kind(k);
            if best.0 <= own {
                continue;
            }
            if layers.iter().all(|l| joins >> l & 1 == 1) {
                let f = own * view.factor(at);
                if f < best.0 {
                    best = (f, k as u8);
                }
            }
        }
        best
    }

    /// For each step of a way, 1 where the track has to be thin, and the kind of each via.
    pub fn thin_steps(&self, nodes: &[u32]) -> Vec<u8> {
        let grid = &self.maps.grid;
        let (views, vias) = (self.views(), self.via_views());
        let thin = nodes.windows(2).map(|w| {
            let (a, b) = (w[0] as usize, w[1] as usize);
            if a / grid.sheet != b / grid.sheet {
                return self.via_factor(&vias, a % grid.sheet, [a / grid.sheet, b / grid.sheet]).1;
            }
            let place = |i: usize| ((i % grid.sheet % grid.columns) as i32, (i % grid.sheet / grid.columns) as i32);
            let ((ax, ay), (bx, by)) = (place(a), place(b));
            let d = STEPS.iter().position(|&s| s == (bx - ax, by - ay));
            d.is_some_and(|d| step_factor(&views[a / grid.sheet], self.maps.narrow[self.net as usize], a % grid.sheet, b % grid.sheet, d).1) as u8
        });
        thin.collect()
    }

    pub fn run(&self, s: &mut Scratch) -> Option<Way> {
        // Where nets must not cross, a way that is still not found after a long time is not worth it.
        const LONG: u64 = 400_000;
        // Where they may, there nearly always is one. Only pairs would have to cross others where they can't, and one that is not found
        // after this has none.
        const LONGEST: u64 = 4_000_000;
        let most = match self.costs.conflict.is_finite() {
            false => LONG,
            true if self.is_pair => LONGEST,
            true => u64::MAX,
        };
        let mut guide = std::mem::take(&mut s.guide);
        let way = if guide.find(self) { self.search(s, Some(&mut guide), most) } else { None };
        s.guide = guide;
        way
    }

    /// Whether not more than so many points can be reached from one of the sides, and the other
    /// side is not among them.
    pub fn is_shut_in(&self, s: &mut Scratch, few: u64) -> bool {
        let planes = self.planes.map(|p| Planes { starts: p.ends, ends: p.starts, ..p });
        let turned = Query { starts: self.ends, ends: self.starts, planes, ..*self };
        // A side with whole planes has more points than that anyway.
        let has_planes = |q: &Query<'_>| q.planes.is_some_and(|p| p.starts.contains(&true));
        [&turned, self].into_iter().filter(|q| !has_planes(q)).any(|q| {
            let before = s.visited;
            q.search(s, None, few).is_none() && s.visited - before < few
        })
    }

    /// For the log: how much can be reached from the starts.
    pub fn reach(&self, s: &mut Scratch) -> String {
        let before = s.visited;
        self.search(s, None, u64::MAX);
        let (grid, w) = (&self.maps.grid, self.window.x1 - self.window.x0);
        let h = self.window.y1 - self.window.y0;
        let mut out = format!("{} points", s.visited - before);
        for layer in 0..grid.layers {
            let mut b = ecad_geom::Rect::EMPTY;
            let mut count = 0;
            for i in 0..w * h {
                if s.nodes.get(layer * w * h + i).mark >> ROUND == s.round {
                    b = b.union(ecad_geom::Rect::of([grid.point((i / w + self.window.y0) * grid.columns + i % w + self.window.x0).round()]));
                    count += 1;
                }
            }
            if count > 0 {
                out += &format!("; layer {layer}: {count} from ({:.1}, {:.1}) to ({:.1}, {:.1})", b.min.x as f64 / 1e6, b.min.y as f64 / 1e6, b.max.x as f64 / 1e6, b.max.y as f64 / 1e6);
            }
        }
        out
    }

    /// Gives up after so many points.
    fn search(&self, s: &mut Scratch, mut guide: Option<&mut Guide>, most: u64) -> Option<Way> {
        let last = s.visited.saturating_add(most);
        // After so many points any good way will do, and those that got far come first: what a way cost so far only counts so
        // much then. Few searches get there, but on large boards they would take most of the time.
        const CONTENT: [(u64, f32); 3] = [(50_000, 0.95), (250_000, 0.85), (1_000_000, 0.6)];
        let first = s.visited;
        let mut content = CONTENT.iter().peekable();
        let mut past = 1.0;
        let (maps, grid) = (self.maps, &self.maps.grid);
        let Window { x0, y0, x1, y1 } = self.window;
        let (w, h) = (x1 - x0, y1 - y0);
        let copies = if self.is_pair { 4 } else { 1 };
        let single = w * h * grid.layers;
        let size = copies * single;
        s.nodes.reserve(size);
        s.ends.clear(size);
        let groups = self.groups();
        if s.hubs.len() < w * h * groups.len() {
            s.hubs.resize(w * h * groups.len(), (0, 0.0));
        }
        s.round += 1;
        if s.round >= u32::MAX >> ROUND {
            s.nodes = Nodes::default();
            s.nodes.reserve(size);
            s.hubs.fill((0, 0.0));
            s.round = 1;
        }
        let round = s.round;
        s.heap.clear();
        let local = |node: u32| -> Option<usize> {
            let node = node as usize;
            let (layer, i) = (node / grid.sheet, node % grid.sheet);
            let (x, y) = (i % grid.columns, i / grid.columns);
            let is_in = (x0..x1).contains(&x) && (y0..y1).contains(&y);
            is_in.then(|| (layer * h + y - y0) * w + x - x0)
        };
        for e in self.ends {
            let Some(i) = local(e.node) else { continue };
            if !self.is_pair {
                s.ends.set(i, e.cost);
                continue;
            }
            let (same, other) = (e.side as usize, !e.side as usize);
            // Changing sides is not nice.
            for (copy, cost) in [(other, e.cost), (other + 2, e.cost), (same + 2, e.cost + self.costs.via)] {
                if s.ends.get(i + copy * single).is_none_or(|old| cost < old) {
                    s.ends.set(i + copy * single, cost);
                }
            }
        }
        /// What it still costs to get to the end from a point of the window.
        fn guess(guide: &Option<&mut Guide>, layer: usize, x: usize, y: usize) -> f32 {
            guide.as_ref().map_or(0.0, |g| g.left(layer, x, y))
        }
        let start = |s: &mut Scratch, guide: &Option<&mut Guide>, node: u32, cost: f32, side: bool| {
            let Some(i) = local(node) else { return true };
            let (layer, x, y) = (i / (w * h), i % w, i / w % h);
            if guide.as_ref().is_some_and(|g| g.is_far(layer, x, y)) {
                return false;
            }
            let i = if self.is_pair { i + side as usize * single } else { i };
            let node = s.nodes.get(i);
            if node.mark >> ROUND != round || cost < node.cost {
                s.nodes.set(i, Node { cost, mark: round << ROUND | START });
                s.heap.push((cost + guess(guide, layer, x, y), i as u32));
            }
            true
        };
        // Those that are much further away than others can wait.
        let mut waiting: Vec<&Port> = self.starts.iter().filter(|p| !start(s, &guide, p.node, p.cost, p.side)).collect();

        if let Some(planes) = self.planes.as_ref().filter(|_| guide.is_none()) {
            for (layer, y, from, to) in planes.islands.runs(planes.starts, [y0, y1]) {
                (from..to).for_each(|x| _ = start(s, &guide, (layer * grid.sheet + y * grid.columns + x) as u32, 0.0, false));
            }
        }
        // The squares of the guide with starts on planes that are among the starts here.
        let mut squares = 0;
        let start_on_planes = |s: &mut Scratch, guide: &Option<&mut Guide>, squares: &mut usize| {
            let (Some(g), Some(planes)) = (guide, &self.planes) else { return };
            for &square in &g.on_planes[*squares..] {
                grid.in_square(square as usize, |cell| {
                    if planes.islands.at_cell(grid, cell).is_some_and(|k| planes.starts[k as usize]) {
                        start(s, guide, cell as u32, 0.0, false);
                    }
                });
            }
            *squares = g.on_planes.len();
        };
        start_on_planes(s, &guide, &mut squares);

        let views = self.views();
        let vias = self.via_views();
        let thinner = self.maps.narrow[self.net as usize];
        let is_hub = self.is_hub(&vias);
        let mut best = (f32::INFINITY, u32::MAX);
        let mut is_extended = false;
        loop {
            let next = s.heap.pop();
            let total = next.map_or(f32::INFINITY, |n| n.0);
            if let Some(g) = guide.as_mut().filter(|g| g.front < f32::INFINITY && total.min(best.0) > g.front) {
                // What is known about the rest of the way ends here.
                s.heap.extend(next);
                let to = if total < f32::INFINITY { total } else { g.front };
                g.extend(self, to * MORE.0 + MORE.1);
                is_extended = true;
                waiting.retain(|p| !start(s, &guide, p.node, p.cost, p.side));
                start_on_planes(s, &guide, &mut squares);
                continue;
            }
            let Some((total, i)) = next else { break };
            if total >= best.0 || s.visited >= last || past < 1.0 && best.0 < f32::INFINITY {
                break;
            }
            if let Some((_, now)) = content.next_if(|c| s.visited - first >= c.0 && guide.is_some()) {
                s.heap.push((total, i));
                let nodes = &s.nodes;
                s.heap.change(|(total, i)| total - (past - now) * nodes.get((i & !VIAS) as usize).cost);
                past = *now;
                continue;
            }
            if i & VIAS != 0 {
                self.look_at_vias(s, &guide, (total, (i & !VIAS) as usize), &vias, &views, past);
                continue;
            }
            let i = i as usize;
            let node = s.nodes.get(i);
            if node.mark & DONE != 0 {
                continue;
            }
            if is_extended {
                // It may be further than was known.
                let now = past * node.cost + guess(&guide, i / (w * h) % grid.layers, i % w, i / w % h);
                if now > total + 0.5 {
                    s.heap.push((now, i as u32));
                    continue;
                }
            }
            s.nodes.set(i, Node { mark: node.mark | DONE, ..node });
            s.visited += 1;
            if let Some(end) = s.ends.get(i) {
                let (level, at) = (i / (w * h), i % (w * h));
                let here = (level % grid.layers * grid.sheet + (at / w + y0) * grid.columns + at % w + x0) as u32;
                let cost = node.cost + if self.is_pair { self.cheapest_end(here, level / grid.layers, node.mark & HOW).0 } else { end };
                if cost < best.0 {
                    best = (cost, i as u32);
                }
            }
            let (level, lx, ly) = (i / (w * h), i % w, i / w % h);
            let layer = level % grid.layers;
            let (x, y) = (lx + x0, ly + y0);
            if let Some(planes) = &self.planes
                && planes.islands.at(layer, x, y).is_some_and(|i| planes.ends[i as usize])
                && node.cost < best.0
            {
                best = (node.cost, i as u32);
            }
            let (here, views) = (y * grid.columns + x, &views[layer]);
            let how = node.mark & HOW;
            let costs = &self.costs.layers[layer];
            let before_via = if self.is_pair && how >= VIA { s.nodes.get(i % (w * h) + (how - VIA) as usize * w * h).mark & HOW } else { START };
            let steps = if self.barred >> layer & 1 == 1 { &[][..] } else { &STEPS[..] };
            let leaves = if self.is_pair && how == START { self.cheapest_start((layer * grid.sheet + here) as u32, level / grid.layers).map_or(Port::ANY, |i| self.starts[i].leaves) } else { Port::ANY };
            for (d, &(dx, dy)) in steps.iter().enumerate() {
                let turn = if how < 8 {
                    let t = (d as i32 - how as i32).unsigned_abs() as usize;
                    TURN[t.min(8 - t)]
                } else if before_via < 8 {
                    let t = (d as i32 - before_via as i32).unsigned_abs() as usize;
                    TURN_AT_VIAS[t.min(8 - t)]
                } else {
                    0.0
                };
                if turn == f32::INFINITY || leaves >> d & 1 == 0 {
                    continue;
                }
                let (nx, ny) = (lx as i32 + dx, ly as i32 + dy);
                if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                    continue;
                }
                let n = (level * h + ny as usize) * w + nx as usize;
                let old = s.nodes.get(n);
                if old.mark >> ROUND == round && (old.mark & DONE != 0 || old.cost <= node.cost) {
                    continue;
                }
                let there = (here as i64 + dy as i64 * grid.columns as i64 + dx as i64) as usize;
                if self.closed.is_some_and(|c| c.has_track(layer * grid.sheet + there)) {
                    continue;
                }
                let (f, _) = step_factor(views, thinner, here, there, d);
                if f == f32::INFINITY {
                    continue;
                }
                let history = maps.history[maps.history_at(layer, (nx as usize) + x0, (ny as usize) + y0)];
                let axis = [0, 2, 1, 2][d & 3];
                let long = if axis == 2 { std::f32::consts::SQRT_2 } else { 1.0 };
                let cost = node.cost + long * costs[axis] * f * (1.0 + history) + turn;
                if old.mark >> ROUND != round || cost < old.cost {
                    s.nodes.set(n, Node { cost, mark: round << ROUND | d as u32 });
                    s.heap.push((past * cost + guess(&guide, layer, nx as usize, ny as usize), n as u32));
                }
            }
            // Vias next to each other on the same way make no sense. And if they were looked at from
            // another layer that is cheaper to get to, the other layers are reached already.
            if how < VIA && !self.no_vias {
                if is_hub {
                    let hub = &mut s.hubs[ly * w + lx];
                    if hub.0 == round && hub.1 <= node.cost {
                        continue;
                    }
                    *hub = (round, node.cost);
                } else if !self.is_pair {
                    let hubs = &s.hubs[(ly * w + lx) * groups.len()..][..groups.len()];
                    let is_worth_it = |(g, hub): (&Group, &(u32, f32))| g.layers >> layer & 1 == 1 && (hub.0 != round || hub.1 > node.cost);
                    if !groups.iter().zip(hubs).any(is_worth_it) {
                        continue;
                    }
                }
                // Most are never worth a look, so for now it only notes the least that they may cost.
                let least = guide.as_ref().map_or(0.0, |g| g.least(lx, ly));
                s.heap.push((past * node.cost + self.costs.via + least, i as u32 | VIAS));
            }
        }
        if best.1 == u32::MAX {
            return None;
        }
        let mut nodes = Vec::new();
        let mut i = best.1 as usize;
        loop {
            let (layer, lx, ly) = (i / (w * h) % grid.layers, i % w, i / w % h);
            nodes.push((layer * grid.sheet + (ly + y0) * grid.columns + lx + x0) as u32);
            match s.nodes.get(i).mark & HOW {
                START => break,
                how if how >= VIA => i = i % (w * h) + (how - VIA) as usize * w * h,
                how => {
                    let (dx, dy) = STEPS[how as usize];
                    i = (i as i64 - dx as i64 - dy as i64 * w as i64) as usize;
                }
            }
        }
        nodes.reverse();
        let copies = [i, best.1 as usize].map(|i| i / single);
        let how = s.nodes.get(best.1 as usize).mark & HOW;
        let ports = self.is_pair.then(|| [self.cheapest_start(nodes[0], copies[0]).unwrap_or(0), self.cheapest_end(nodes[nodes.len() - 1], copies[1], how).1]);
        Some(Way { nodes, cost: best.0, ports })
    }

    /// Which start of a pair a way in a copy of the layers has at a node.
    fn cheapest_start(&self, node: u32, copy: usize) -> Option<usize> {
        let here = |i: &usize| self.starts[*i].node == node && self.starts[*i].side as usize == copy;
        (0..self.starts.len()).filter(here).min_by(|&a, &b| self.starts[a].cost.total_cmp(&self.starts[b].cost))
    }

    /// The same for its end, and what that costs. It got there by `how`.
    fn cheapest_end(&self, node: u32, copy: usize, how: u32) -> (f32, usize) {
        let cost = |p: &Port| match (p.side as usize == copy & 1, copy & 2 != 0) {
            (false, _) => p.cost,
            (true, true) => p.cost + self.costs.via,
            (true, false) => f32::INFINITY,
        };
        let here = self.ends.iter().enumerate().filter(|(_, p)| p.node == node && p.takes(how));
        here.map(|(i, p)| (cost(p), i)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or((f32::INFINITY, 0))
    }

    /// The vias that it may use, by the layers that they join.
    fn groups(&self) -> &[Group] {
        let all = self.prices.groups_of(self.class);
        if self.is_pair || self.costs.short == f32::INFINITY { &all[..1] } else { all }
    }

    /// Whether all layers can be reached from any other at a place. Then only the one that is cheapest to get to
    /// needs a look.
    fn is_hub(&self, vias: &[(View<'_>, u32)]) -> bool {
        !self.is_pair && vias.len() == 2
    }

    /// Goes on from a node to the other layers. Those from where it is much further than the search has come in all, `total`,
    /// have to wait: most are never needed, and writing them down takes longer than anything else on boards with many layers.
    fn look_at_vias(&self, s: &mut Scratch, guide: &Option<&mut Guide>, (total, i): (f32, usize), vias: &[(View<'_>, u32)], views: &[(View<'_>, View<'_>)], past: f32) {
        /// So much further than the search has come is still soon: at the first look, and when it comes back.
        const SOON: (f32, f32) = (2.0, 16.0);
        let (maps, grid, round) = (self.maps, &self.maps.grid, s.round);
        let Window { x0, y0, x1, y1 } = self.window;
        let (w, h) = (x1 - x0, y1 - y0);
        let (level, lx, ly) = (i / (w * h), i % w, i / w % h);
        let (layer, copy) = (level % grid.layers, level / grid.layers);
        let node = s.nodes.get(i);
        let is_hub = self.is_hub(vias);
        if is_hub && s.hubs[ly * w + lx].1 < node.cost {
            return;
        }
        let (x, y) = (lx + x0, ly + y0);
        let at = y * grid.columns + x;
        if self.closed.is_some_and(|c| c.has_via(at)) {
            return;
        }
        let history = maps.history[maps.history_at(grid.layers, x, y)];
        let is_in_pad = maps.is_in_pad(at);
        // Those that go on from this layer, the best first: how good they are, what is spent with them, and what they join.
        let mut kinds = [(f32::INFINITY, f32::INFINITY, 0); KINDS];
        let mut count = 0;
        let groups = self.groups();
        let hubs = (ly * w + lx) * groups.len();
        // Where a cheaper way came along on another layer, its vias are better.
        let is_beaten = |joins: u32| !self.is_pair && !is_hub && groups.iter().zip(&s.hubs[hubs..]).any(|(g, hub)| g.layers == joins && hub.0 == round && hub.1 < node.cost);
        for (k, (view, joins)) in vias.iter().enumerate().filter(|v| v.1.1 >> layer & 1 == 1 && !is_beaten(v.1.1)).take(KINDS) {
            let f = self.costs.of_kind(k) * view.factor(at);
            if f < f32::INFINITY {
                // A short one is filled anyway.
                let in_pad = if is_in_pad && k < 2 { VIA_IN_PAD } else { 1.0 };
                let cost = node.cost + (self.costs.via + (f - 1.0) * self.costs.via.max(4.0)) * (1.0 + history) * in_pad;
                let place = kinds[..count].iter().position(|o| f < o.0).unwrap_or(count);
                kinds[place..=count].rotate_right(1);
                kinds[place] = (f, cost, *joins);
                count += 1;
            }
        }
        let kinds = &kinds[..count];
        let cheapest = kinds.iter().map(|k| k.1).fold(f32::INFINITY, f32::min);
        if cheapest == f32::INFINITY {
            return;
        }
        let least = guide.as_ref().map_or(0.0, |g| g.least(lx, ly));
        let is_again = total > past * node.cost + self.costs.via + least + 0.5;
        let enough = total + if is_again { SOON.1 } else { SOON.0 };
        let mut later = f32::INFINITY;
        if past * cheapest + least > enough {
            s.heap.push((past * cheapest + least, i as u32 | VIAS));
            return;
        }
        let after = if self.is_pair { copy | 2 } else { copy };
        let mut may = None;
        for l in (0..grid.layers).filter(|&l| l != layer && (self.barred >> l & 1 == 0 || is_in_pad)) {
            let Some(&(_, cost, _)) = kinds.iter().find(|k| k.2 >> l & 1 == 1) else { continue };
            let all = past * cost + guide.as_ref().map_or(0.0, |g| g.left(l, lx, ly));
            if all > enough {
                later = later.min(all);
                continue;
            }
            let n = i % (w * h) + (l + after * grid.layers) * w * h;
            let old = s.nodes.get(n);
            if old.mark >> ROUND == round && old.cost <= cost {
                continue;
            }
            let owner = views[l].1.cells[at] & BLOCKED;
            if owner != FREE && owner != self.net {
                continue;
            }
            // This takes longer than all else, so it waits until there is something to go on to.
            let is_apart = || self.keeps_from_own_vias(maps.via_of[self.class][0] as usize, at) && (is_hub || !self.has_via_near(&s.nodes, i, (w, h)));
            if may.is_none() {
                may = Some(is_apart());
                if may == Some(true) && !self.is_pair && !is_hub {
                    for (g, hub) in groups.iter().zip(&mut s.hubs[hubs..]) {
                        if kinds.iter().any(|k| k.2 == g.layers) {
                            *hub = (round, node.cost);
                        }
                    }
                }
            }
            if may == Some(false) {
                return;
            }
            s.nodes.set(n, Node { cost, mark: round << ROUND | (VIA + level as u32) });
            s.heap.push((all, n as u32));
        }
        if later < f32::INFINITY {
            s.heap.push((later, i as u32 | VIAS));
        }
    }

    /// Whether the way to a node has a via that is too close to it for another one.
    fn has_via_near(&self, nodes: &Nodes, node: usize, (w, h): (usize, usize)) -> bool {
        let step = self.maps.grid.step;
        let far = (self.via_distance / step).ceil() as usize;
        let mut i = node;
        for _ in 0..2 * far {
            let how = nodes.get(i).mark & HOW;
            if how >= VIA {
                let (dx, dy) = ((i % w).abs_diff(node % w) as f64, (i / w % h).abs_diff(node / w % h) as f64);
                return dx.hypot(dy) * step < self.via_distance + step;
            }
            if how == START {
                return false;
            }
            let (dx, dy) = STEPS[how as usize];
            i = (i as i64 - dx as i64 - dy as i64 * w as i64) as usize;
        }
        false
    }

    /// Whether a new via is far enough from the net's other vias. Using one again is fine.
    fn keeps_from_own_vias(&self, map: usize, at: usize) -> bool {
        let p = self.maps.via_place(map, at);
        let is_far = |d: ecad_geom::Vec2| d.x * d.x + d.y * d.y >= self.via_distance * self.via_distance;
        self.vias.iter().all(|&v| v as usize == at || is_far(self.maps.via_place(map, v as usize) - p))
    }
}
