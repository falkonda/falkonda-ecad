//! Finds a way for a line through whatever is in the way, on a fine grid.
//!
//! Walking around things one after the other, as KiCad does, gets stuck where they stand close
//! together. This looks at all ways at once, so it finds one if there is one that is not
//! narrower than the grid, and otherwise knows how near it gets.

use crate::chain::Chain;
use crate::dir::{CornerMode, Dir, Turn, is_one_of};
use crate::guide::{Guide, Squares};
use crate::item::{Item, Kinds};
use crate::line::Line;
use crate::seg::distance_sq;
use crate::world::{Filter, ItemId, NodeId, Search, World};
use ecad_geom::{Nm, Pt, Rect, pt};
use ecad_poly::Segment;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::Arc;

/// Where a way may start or end.
#[derive(Clone, Copy, Debug)]
pub struct Port {
    pub at: Pt,
    /// The direction in which it is left, also at the end of the way.
    pub dir: Dir,
    /// How much worse than others, as a length. The largest number closes it.
    pub cost: i64,
}

#[derive(Clone, Debug)]
pub struct Path {
    pub start: usize,
    /// None if it gets to none of them.
    pub end: Option<usize>,
    pub chain: Chain,
    /// With all that made places more expensive.
    pub cost: u32,
}

/// The ways between places next to each other are smooth: they turn by 45 degrees at most.
const SMOOTH: u8 = Turn::Obtuse as u8 | Turn::Straight as u8;
/// How far from a port the grid is joined, in steps.
const REACH: i32 = 2;
const DIRS: usize = 8;
const NOWHERE: u32 = u32::MAX;

/// What the grid is like.
#[derive(Clone, Copy, Debug)]
pub struct Fineness {
    /// Its steps are not finer than this.
    pub finest: Nm,
    /// A side has at most so many steps.
    pub most: Nm,
    /// It covers at least so much around the places that it is for, or half of the way between
    /// them if that is more.
    pub margin: Nm,
    /// Turns are at least so far apart.
    pub run: Nm,
}

pub struct Maze<'a> {
    world: &'a World<'a>,
    node: NodeId,
    search: Search<'a>,
    /// Has the net, the layer and the width.
    line: &'a Line,
    origin: Pt,
    step: Nm,
    across: i32,
    down: i32,
    blocked: Vec<bool>,
    /// How much more each place costs, if anything is there that would rather not be.
    extra: Vec<u32>,
    /// The same for a second try if there is no way with those.
    second: Vec<u32>,
    /// How many steps it goes straight on after a turn, level and diagonal.
    runs: [i32; 2],
}

/// The places that things cover, with the distance that is kept from them.
pub type Known = HashMap<(ItemId, Nm), Arc<Vec<u32>>>;

/// The ways from ports to the grid, on both sides.
pub struct Links {
    from: Vec<Link>,
    into: Vec<Link>,
    is_near_end: Vec<bool>,
    ends: Vec<Pt>,
    /// How far it is from each place to the ends, at least. Empty if nobody has looked.
    left: Vec<u32>,
}

/// From a port to a place of the grid.
struct Link {
    port: usize,
    cell: usize,
    /// The direction at the grid, away from the port.
    dir: Dir,
    chain: Chain,
    cost: u32,
}

/// Where a line can be, without what lies there.
struct Room<'a> {
    squares: Squares,
    blocked: &'a [bool],
}

impl Room<'_> {
    /// What the way to the ends costs at least from each place, without the turns. A search that
    /// knows this looks at little else than the way it takes. None if there is no way at all.
    fn left_to_end(&self, links: &Links, extra: &[u32]) -> Option<Vec<u32>> {
        let Squares { step, across, down, .. } = self.squares;
        let is_inside = |x: i32, y: i32| (0..across).contains(&x) && (0..down).contains(&y);
        let cell_at = |x: i32, y: i32| is_inside(x, y).then_some((y * across + x) as usize);
        let mut left = vec![u32::MAX; self.blocked.len()];
        let mut open = BinaryHeap::new();
        for link in &links.into {
            if link.cost < left[link.cell] {
                left[link.cell] = link.cost;
                open.push(Reverse((link.cost, link.cell)));
            }
        }
        // Once all starts are known, the rest costs no less than the last one of them.
        let mut starts: Vec<usize> = links.from.iter().map(|l| l.cell).collect();
        starts.sort_unstable();
        starts.dedup();
        let mut most = u32::MAX;
        while let Some(Reverse((cost, cell))) = open.pop() {
            if cost == left[cell]
                && let Ok(i) = starts.binary_search(&cell)
            {
                starts.remove(i);
                if starts.is_empty() {
                    most = cost;
                    break;
                }
            }
            // What it costs to come here.
            let here = extra.get(cell).copied().unwrap_or(0);
            if cost > left[cell] || here == u32::MAX {
                continue;
            }
            let (x, y) = (cell as i32 % across, cell as i32 / across);
            for dir in 0..DIRS {
                let v = Dir::numbered(dir).vector();
                let Some(next) = cell_at(x + v.x, y + v.y).filter(|&c| !self.blocked[c]) else {
                    continue;
                };
                let step = step as u32;
                let long = if dir % 2 == 1 { step * 1415 / 1000 } else { step };
                let cost = cost.saturating_add(long).saturating_add(here);
                if cost < left[next] {
                    left[next] = cost;
                    open.push(Reverse((cost, next)));
                }
            }
        }
        let is_linked = links.from.iter().any(|l| left[l.cell] < u32::MAX);
        if most < u32::MAX {
            left.iter_mut().for_each(|l| *l = (*l).min(most));
        }
        is_linked.then_some(left)
    }
}

impl<'a> Maze<'a> {
    /// The grid covers all of these places and some room around them.
    pub fn new(
        world: &'a World<'a>,
        node: NodeId,
        search: Search<'a>,
        line: &'a Line,
        places: impl Iterator<Item = Pt>,
        fineness: Fineness,
    ) -> Maze<'a> {
        let mut maze = Maze::around(world, node, search, line, places, fineness, 2);
        maze.blocked = vec![false; maze.size()];
        maze.block();
        maze
    }

    /// The same with no more room around the places than the margin, and without marking what is in
    /// the way.
    pub fn close_around(
        world: &'a World<'a>,
        node: NodeId,
        search: Search<'a>,
        line: &'a Line,
        places: impl Iterator<Item = Pt>,
        fineness: Fineness,
    ) -> Maze<'a> {
        let mut maze = Maze::around(world, node, search, line, places, fineness, Nm::MAX);
        maze.blocked = vec![false; maze.size()];
        maze
    }

    /// The room around the places is at least their size divided by `part`.
    fn around(
        world: &'a World<'a>,
        node: NodeId,
        search: Search<'a>,
        line: &'a Line,
        places: impl Iterator<Item = Pt>,
        fineness: Fineness,
        part: Nm,
    ) -> Maze<'a> {
        let run = fineness.run;
        let mut places = places.peekable();
        let first = places.peek().copied().unwrap_or(pt(0, 0));
        let area = places.fold(Rect { min: first, max: first }, |r, p| Rect {
            min: pt(r.min.x.min(p.x), r.min.y.min(p.y)),
            max: pt(r.max.x.max(p.x), r.max.y.max(p.y)),
        });
        let size = area.max - area.min;
        let margin = (size.x.max(size.y) / part).max(fineness.margin);
        let size = pt(size.x + 2 * margin, size.y + 2 * margin);
        let step = fineness.finest.max(size.x.max(size.y) / fineness.most).max(1);
        // The first place is on the grid, so that narrow ways straight ahead are not missed.
        let before = |from: Nm, first: Nm| first - (first - from + margin) / step * step;
        let origin = pt(before(area.min.x, first.x), before(area.min.y, first.y));
        Maze {
            world,
            node,
            search,
            line,
            origin,
            step,
            across: size.x / step + 1,
            down: size.y / step + 1,
            blocked: Vec::new(),
            extra: Vec::new(),
            second: Vec::new(),
            runs: [run / step + 1, run * 10 / 14 / step + 1],
        }
    }

    /// Marks all places where the line can't be.
    fn block(&mut self) {
        let mut known = HashMap::new();
        for (cells, _) in self.in_way(self.search, &|_| false, &mut known) {
            cells.iter().for_each(|&c| self.blocked[c as usize] = true);
        }
    }

    /// Marks the places where the line can't be, and gives a price to those where something is that
    /// is `loose`. `counts` tells what is looked at, and `known` keeps what each thing covers, for lines of the same width on this grid.
    pub fn block_or_price(
        &mut self,
        counts: Filter<'_>,
        loose: &dyn Fn(ItemId) -> bool,
        price: u32,
        known: &mut Known,
    ) -> Vec<u32> {
        let search = Search { filter: Some(counts), ..Search::any(Kinds::ANY) };
        let mut prices = vec![0; self.size()];
        for (cells, is_loose) in self.in_way(search, loose, known) {
            for &c in cells.iter() {
                if is_loose { prices[c as usize] = price } else { self.blocked[c as usize] = true }
            }
        }
        prices
    }

    /// The places that each thing in the way covers.
    fn in_way(
        &self,
        search: Search<'_>,
        loose: &dyn Fn(ItemId) -> bool,
        known: &mut Known,
    ) -> Vec<(Arc<Vec<u32>>, bool)> {
        let to = self.place((self.across * self.down - 1) as usize);
        let middle = self.origin.y + (to.y - self.origin.y) / 2;
        let row = Segment { a: pt(self.origin.x, middle), b: pt(to.x, middle) };
        let layer = self.line.layer();
        let all = Item::segment(row, to.y - self.origin.y, self.line.net, layer);
        // Between two places, a line gets nearer to a corner than at the places.
        let extra = self.step * 3 / 10 + 1;
        let search = Search { limit: None, ..search };
        let mut out = Vec::new();
        for hit in self.world.hits(self.node, &(&all).into(), &search) {
            let is_loose = loose(hit.item);
            if let Some(cells) = known.get(&(hit.item, hit.clearance)) {
                out.push((cells.clone(), is_loose));
                continue;
            }
            let mut cells = Vec::new();
            let hull = self.world.hull(hit.item, hit.clearance + extra, self.line.width, layer);
            let r = hull.bounds();
            let cell = |v: Nm, from: Nm, count: i32| ((v - from) / self.step).clamp(0, count - 1);
            let columns = cell(r.min.x, self.origin.x, self.across)
                ..=cell(r.max.x, self.origin.x, self.across);
            for y in
                cell(r.min.y, self.origin.y, self.down)..=cell(r.max.y, self.origin.y, self.down)
            {
                for x in columns.clone() {
                    let i = (y * self.across + x) as usize;
                    if hull.contains(self.place(i)) {
                        cells.push(i as u32);
                    }
                }
            }
            let cells = Arc::new(cells);
            known.insert((hit.item, hit.clearance), cells.clone());
            out.push((cells, is_loose));
        }
        out
    }

    /// Makes places cost more, one number for each. The largest number closes them.
    pub fn set_extra(&mut self, extra: &[u32]) {
        self.extra.clear();
        self.extra.extend_from_slice(extra);
    }

    /// The places of the grid nearest to a track, in order.
    pub fn beside(&self, side: &Segment) -> Vec<usize> {
        let by = side.b - side.a;
        let steps = (by.x.abs().max(by.y.abs()) / self.step).max(1);
        let cells = (0..=steps).filter_map(|i| {
            let part = |v: Nm| (v as i64 * i as i64 / steps as i64) as Nm;
            let p = side.a + pt(part(by.x), part(by.y)) - self.origin;
            let near = |v: Nm| (v + self.step / 2).div_euclid(self.step);
            self.cell(near(p.x), near(p.y))
        });
        let mut cells: Vec<usize> = cells.collect();
        cells.dedup();
        cells
    }

    /// As [`Maze::find_between`], where each start costs so much more. Only ways that cost no more
    /// than `most`.
    pub fn find_from(&self, links: &Links, more: &[u32], to: Pt, most: u32) -> Option<Path> {
        self.find_with(links, to, &self.extra, &links.left, more, most)
    }

    /// Keeps ways near to what a person has drawn.
    pub fn follow(&mut self, guide: &Guide) {
        let guide = guide.for_width(self.line.width);
        [self.extra, self.second] = guide.extra(self.squares());
    }

    pub fn squares(&self) -> Squares {
        Squares { origin: self.origin, step: self.step, across: self.across, down: self.down }
    }

    pub fn size(&self) -> usize {
        (self.across * self.down) as usize
    }

    pub fn step(&self) -> Nm {
        self.step
    }

    /// The places nearer than this to a line.
    pub fn near(&self, chain: &Chain, reach: Nm) -> Vec<usize> {
        let mut out = Vec::new();
        for side in chain.iter() {
            let (a, b) = (side.a - self.origin, side.b - self.origin);
            let range = |a: Nm, b: Nm, count: i32| {
                let first = (a.min(b) - reach).div_euclid(self.step).max(0);
                first..=((a.max(b) + reach).div_euclid(self.step)).min(count - 1)
            };
            for y in range(a.y, b.y, self.down) {
                for x in range(a.x, b.x, self.across) {
                    let cell = (y * self.across + x) as usize;
                    if side.distance_to(self.place(cell)) < reach {
                        out.push(cell);
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The places that a line goes over. The ends of a way are beside the grid, and have none.
    pub fn along(&self, chain: &Chain) -> Vec<usize> {
        let mut out = Vec::new();
        for side in chain.iter() {
            let by = side.b - side.a;
            let steps = (by.x.abs().max(by.y.abs()) / self.step).max(1);
            for i in 0..=steps {
                let part = |v: Nm| (v as i64 * i as i64 / steps as i64) as Nm;
                let p = side.a + pt(part(by.x), part(by.y)) - self.origin;
                let near = |v: Nm| (v + self.step / 2).div_euclid(self.step);
                let cell = self.cell(near(p.x), near(p.y));
                out.extend(cell.filter(|&c| side.distance_to(self.place(c)) <= 2));
            }
        }
        out.dedup();
        out
    }

    fn place(&self, cell: usize) -> Pt {
        let (x, y) = (cell as i32 % self.across, cell as i32 / self.across);
        pt(self.origin.x + x * self.step, self.origin.y + y * self.step)
    }

    fn cell(&self, x: i32, y: i32) -> Option<usize> {
        let is_inside = (0..self.across).contains(&x) && (0..self.down).contains(&y);
        is_inside.then_some((y * self.across + x) as usize)
    }

    /// The free place nearest to a point.
    pub fn nearest_free(&self, to: Pt) -> Option<Pt> {
        let free = (0..self.blocked.len()).filter(|&i| !self.blocked[i]);
        free.map(|i| self.place(i)).min_by_key(|&p| distance_sq(p, to))
    }

    fn is_free(&self, chain: &Chain) -> bool {
        self.world.line_hit(self.node, &self.line.along(chain.clone()), &self.search).is_none()
    }

    /// Whether nothing at all is near a short line, which is quick to tell.
    fn is_open(&self, chain: &Chain) -> bool {
        let r = chain.bounds();
        let cell = |v: Nm, from: Nm| (v - from).div_euclid(self.step);
        let columns = cell(r.min.x, self.origin.x)..=cell(r.max.x, self.origin.x) + 1;
        (cell(r.min.y, self.origin.y)..=cell(r.max.y, self.origin.y) + 1)
            .all(|y| columns.clone().all(|x| self.cell(x, y).is_some_and(|c| !self.blocked[c])))
    }

    /// The short ways from a port to the grid.
    fn links(&self, port: usize, from: &Port, turn_cost: i64, out: &mut Vec<Link>) {
        let near = from.at - self.origin;
        let (x, y) = (near.x / self.step, near.y / self.step);
        for cell in (-REACH..=REACH + 1)
            .flat_map(|dy| (-REACH..=REACH + 1).map(move |dx| (dx, dy)))
            .filter_map(|(dx, dy)| self.cell(x + dx, y + dy))
            .filter(|&cell| !self.blocked[cell])
        {
            let to = self.place(cell);
            for diagonal in [false, true] {
                let chain = if to == from.at {
                    [to].into_iter().collect()
                } else {
                    Dir::NONE.trace(from.at, to, diagonal, CornerMode::Mitered45)
                };
                let mut dir = from.dir;
                let mut turns = 0;
                let is_smooth = chain.iter().all(|side| {
                    let next = Dir::along(&side);
                    let is_smooth = !dir.is_some() || is_one_of(dir.turn(next), SMOOTH);
                    turns += i64::from(dir.is_some() && dir != next);
                    dir = next;
                    is_smooth
                });
                // It goes on as it started, so turns don't follow each other too closely.
                let goes_on = !from.dir.is_some() || dir == from.dir;
                if !is_smooth || !goes_on || (chain.sides() > 0 && !self.is_open(&chain) && !self.is_free(&chain)) {
                    continue;
                }
                let cost = (from.cost + chain.length() + turns * turn_cost) as u32;
                out.push(Link { port, cell, dir, chain, cost });
                if chain_is_straight(from.at, to) {
                    break;
                }
            }
        }
    }

    /// The best way from one of the starts to one of the ends. If there is none, the one that
    /// ends as near as possible to `to`.
    pub fn find(&self, starts: &[Port], ends: &[Port], to: Pt) -> Option<Path> {
        self.find_between(&self.links_between(starts, ends), to)
    }

    fn links_between(&self, starts: &[Port], ends: &[Port]) -> Links {
        let (from, mut into) = (self.links_from(starts), self.links_from(ends));
        into.sort_by_key(|link| link.cell);
        let mut is_near_end = vec![false; self.blocked.len()];
        into.iter().for_each(|link| is_near_end[link.cell] = true);
        let ends = ends.iter().map(|end| end.at).collect();
        Links { from, into, is_near_end, ends, left: Vec::new() }
    }

    /// Prepares for looking many times for ways between the same places, while the costs change:
    /// for each of the mazes from its starts to its ends. None if there is no way at all for one.
    /// `extra` is what each place always costs more, if not empty.
    pub fn prepare(mazes: &[Maze], ports: &[[Vec<Port>; 2]], extra: &[u32]) -> Option<Vec<Links>> {
        Maze::prepare_each(mazes, ports, extra).into_iter().collect()
    }

    /// The same with None for those that have no way.
    pub fn prepare_each(mazes: &[Maze], ports: &[[Vec<Port>; 2]], extra: &[u32]) -> Vec<Option<Links>> {
        let links = mazes.iter().zip(ports).map(|(m, [from, into])| m.links_between(from, into));
        let all: Vec<(Room, Links)> = mazes.iter().map(Maze::room).zip(links).collect();
        let whole = all.into_par_iter().map(|(room, mut links)| {
            links.left = room.left_to_end(&links, extra)?;
            Some(links)
        });
        whole.collect()
    }

    fn room(&self) -> Room<'_> {
        Room { squares: self.squares(), blocked: &self.blocked }
    }

    /// As [`Maze::find`], but between places that were prepared.
    pub fn find_between(&self, links: &Links, to: Pt) -> Option<Path> {
        if self.second.is_empty() {
            return self.find_with(links, to, &self.extra, &links.left, &[], u32::MAX);
        }
        // Along a drawn line there is a way to the end or none.
        [&self.extra, &self.second].into_iter().find_map(|extra| {
            let left = self.room().left_to_end(links, extra)?;
            self.find_with(links, to, extra, &left, &[], u32::MAX).filter(|path| path.end.is_some())
        })
    }

    fn find_with(&self, links: &Links, to: Pt, extra: &[u32], known: &[u32], more: &[u32], most: u32) -> Option<Path> {
        let turn_cost = self.turn_cost();
        let Links { from, into, is_near_end, .. } = links;

        let goal = links.ends.iter().copied().fold(None, |r: Option<Rect>, p| {
            let r = r.unwrap_or(Rect { min: p, max: p });
            Some(Rect {
                min: pt(r.min.x.min(p.x), r.min.y.min(p.y)),
                max: pt(r.max.x.max(p.x), r.max.y.max(p.y)),
            })
        });
        let left = |cell: usize| {
            if let Some(&left) = known.get(cell) {
                return left;
            }
            let (Some(r), p) = (goal, self.place(cell)) else { return 0 };
            let x = (r.min.x - p.x).max(p.x - r.max.x).max(0) as i64;
            let y = (r.min.y - p.y).max(p.y - r.max.y).max(0) as i64;
            // The diagonal is a little shorter than it is, so this is never too long.
            (x.max(y) + x.min(y) * 41 / 100) as u32
        };
        let mut flood = Flood::new(self, from, &left, extra, more);
        let mut nearest: Option<(i64, usize)> = None;
        let mut found: Option<(u32, usize, usize)> = None;
        while let Some((sum, cost, state)) = flood.next() {
            if sum > most || found.is_some_and(|f| f.0 <= sum) {
                break;
            }
            let (cell, dir) = (state / DIRS, state % DIRS);
            let here = self.place(cell);
            let off = distance_sq(here, to);
            if nearest.is_none_or(|n| off < n.0) {
                nearest = Some((off, state));
            }
            if is_near_end[cell] {
                let first = into.partition_point(|link| link.cell < cell);
                for (i, link) in into.iter().enumerate().skip(first) {
                    if link.cell != cell {
                        break;
                    }
                    // The link is left in its own direction, which is against ours.
                    let turn = Dir::numbered(dir).turn(link.dir.opposite());
                    // If the link has turns itself, there would be too many of them.
                    let fits = if link.chain.sides() > 1 { Turn::Straight as u8 } else { SMOOTH };
                    let is_smooth = !link.dir.is_some() || is_one_of(turn, fits);
                    let more = if turn == Turn::Obtuse { turn_cost as u32 } else { 0 };
                    let sum = cost + link.cost + more;
                    if is_smooth && found.is_none_or(|f| sum < f.0) {
                        found = Some((sum, state, i));
                    }
                }
            }
            flood.go_on(cost, state);
        }
        let (state, last) = match found {
            Some((_, state, link)) => (state, Some(&into[link])),
            None => (nearest?.1, None),
        };
        let (start, mut chain) = flood.way_to(state);
        if let Some(last) = last {
            chain.append(&last.chain.reversed());
        }
        chain.simplify(0);
        Some(Path { start, end: last.map(|l| l.port), chain, cost: found.map_or(u32::MAX, |f| f.0) })
    }

    /// Whether the line can be at a place and go straight on for a while.
    fn has_room(&self, cell: usize, dir: usize, run: Nm) -> bool {
        let v = Dir::numbered(dir).vector();
        let (x, y) = (cell as i32 % self.across, cell as i32 / self.across);
        let run = if dir % 2 == 1 { run * 10 / 14 } else { run };
        let cell = |i: i32| self.cell(x + i * v.x, y + i * v.y);
        (0..=run / self.step + 1).all(|i| cell(i).is_some_and(|cell| !self.blocked[cell]))
    }

    /// The first place straight on from the one that the grid is for where the line has room.
    pub fn first_room(&self, from: Pt, dir: Dir, run: Nm) -> Option<Pt> {
        let (number, v, off) = (dir.number()?, dir.vector(), from - self.origin);
        let (x, y) = (off.x / self.step, off.y / self.step);
        let mut cells = (0..).map_while(|i| self.cell(x + i * v.x, y + i * v.y));
        cells.find(|&cell| self.has_room(cell, number, run)).map(|cell| self.place(cell))
    }

    /// The shortest ways from the ports to where a wider line has room too, and can go straight on
    /// for a while: one for each direction. `wide` is the same grid for that line. None is much
    /// longer than the first one.
    pub fn exits(&self, starts: &[Port], wide: &Maze, run: Nm) -> Vec<Path> {
        const LONGER: u32 = 3;
        let from = self.links_from(starts);
        let mut flood = Flood::new(self, &from, &|_| 0, &self.extra, &[]);
        let mut found = Vec::new();
        let mut is_known = [false; DIRS];
        let mut most = u32::MAX;
        while let Some((_, cost, state)) = flood.next().filter(|f| f.1 <= most) {
            let (cell, dir) = (state / DIRS, state % DIRS);
            if !is_known[dir] && wide.has_room(cell, dir, run) {
                is_known[dir] = true;
                most = most.min(cost.saturating_mul(LONGER));
                let (start, mut chain) = flood.way_to(state);
                chain.simplify(0);
                found.push(Path { start, end: None, chain, cost });
            }
            flood.go_on(cost, state);
        }
        found
    }

    fn turn_cost(&self) -> i64 {
        self.line.width as i64 / 2
    }

    fn links_from(&self, ports: &[Port]) -> Vec<Link> {
        let mut from = Vec::new();
        let open = ports.iter().enumerate().filter(|(_, p)| p.cost < i64::MAX);
        open.for_each(|(i, p)| self.links(i, p, self.turn_cost(), &mut from));
        from
    }
}

/// All places that a line can get to from some ports, the nearest first. A state is a place with
/// the direction in which the line gets there.
struct Flood<'a> {
    maze: &'a Maze<'a>,
    from: &'a [Link],
    /// How far it is from a place to the goal, at least.
    left: &'a dyn Fn(usize) -> u32,
    extra: &'a [u32],
    best: Vec<u32>,
    /// The state before, or the link that leads there.
    before: Vec<u32>,
    /// With the least length of the whole way, and the cost so far.
    open: BinaryHeap<Reverse<(u32, u32, usize)>>,
}

impl<'a> Flood<'a> {
    fn new(
        maze: &'a Maze<'a>,
        from: &'a [Link],
        left: &'a dyn Fn(usize) -> u32,
        extra: &'a [u32],
        more: &[u32],
    ) -> Flood<'a> {
        let count = maze.blocked.len() * DIRS;
        let (best, before) = (vec![u32::MAX; count], vec![NOWHERE; count]);
        let mut flood = Flood { maze, from, left, extra, best, before, open: BinaryHeap::new() };
        for (i, link) in from.iter().enumerate() {
            let cost = link.cost.saturating_add(more.get(link.port).copied().unwrap_or(0));
            // A port right on the grid may have no direction yet.
            for dir in (0..DIRS).filter(|&d| link.dir.number().is_none_or(|own| own == d)) {
                flood.offer(link.cell * DIRS + dir, cost, (count + i) as u32);
            }
        }
        flood
    }

    fn offer(&mut self, state: usize, cost: u32, before: u32) {
        if cost < self.best[state] {
            self.best[state] = cost;
            self.before[state] = before;
            self.open.push(Reverse((cost.saturating_add((self.left)(state / DIRS)), cost, state)));
        }
    }

    fn next(&mut self) -> Option<(u32, u32, usize)> {
        while let Some(Reverse(next)) = self.open.pop() {
            if next.1 <= self.best[next.2] {
                return Some(next);
            }
        }
        None
    }

    fn go_on(&mut self, cost: u32, state: usize) {
        let maze = self.maze;
        let (cell, dir) = (state / DIRS, state % DIRS);
        let (x, y) = (cell as i32 % maze.across, cell as i32 / maze.across);
        let link = self.from.get((self.before[state] as usize).wrapping_sub(self.best.len()));
        let has_turned = link.is_some_and(|link| link.chain.sides() > 1);
        for turn in [0, 1, DIRS - 1].into_iter().take(if has_turned { 1 } else { 3 }) {
            let next = (dir + turn) % DIRS;
            let is_diagonal = next % 2 == 1;
            let v = Dir::numbered(next).vector();
            // After a turn it goes straight on for a while.
            let steps = if turn == 0 { 1 } else { maze.runs[is_diagonal as usize] };
            let cell = |i: i32| maze.cell(x + i * v.x, y + i * v.y).filter(|&c| !maze.blocked[c]);
            let mut extra = 0;
            let there = (1..=steps).map(cell).try_fold(0, |_, c| {
                let more = c.and_then(|c| self.extra.get(c)).copied().unwrap_or(0);
                extra = more.saturating_add(extra);
                c
            });
            let Some(there) = there else { continue };
            let step = maze.step as i64;
            let long = steps as i64 * if is_diagonal { step * 1415 / 1000 } else { step };
            let more = long + if turn == 0 { 0 } else { maze.turn_cost() };
            self.offer(
                there * DIRS + next,
                cost.saturating_add(more as u32).saturating_add(extra),
                state as u32,
            );
        }
    }

    /// The port that the way to a state starts from, and that way.
    fn way_to(&self, mut state: usize) -> (usize, Chain) {
        let mut points = vec![self.maze.place(state / DIRS)];
        let first = loop {
            let last = self.before[state] as usize;
            if last >= self.best.len() {
                break &self.from[last - self.best.len()];
            }
            state = last;
            points.push(self.maze.place(state / DIRS));
        };
        let mut chain = first.chain.clone();
        points.into_iter().rev().for_each(|p| chain.push(p));
        (first.port, chain)
    }
}

/// Whether both ways of leading a line from one point to the other are the same.
fn chain_is_straight(a: Pt, b: Pt) -> bool {
    let off = b - a;
    off.x == 0 || off.y == 0 || off.x.abs() == off.y.abs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::{Layers, Net, Thing};
    use crate::world::{ROOT, Rules};
    use ecad_shape::Shape;

    const MM: Nm = 1_000_000;

    struct OneGap;

    impl Rules for OneGap {
        fn clearance(&self, _: &Thing, _: &Thing, _: bool) -> Nm {
            MM / 5
        }
    }

    /// The way from the left to the right of a wall with holes at these heights.
    fn through(holes: &[Nm]) -> Path {
        let mut world = World::new(Box::new(OneGap), MM / 5);
        for y in (-30..=30).filter(|y| !holes.contains(y)) {
            let center = pt(5 * MM, y * MM);
            let shape = Shape::Circle { center, radius: MM / 2 };
            world.add(ROOT, Item::solid(center, shape, Net::new(2), Layers::one(0)));
        }
        let line =
            Line { width: MM / 4, net: Net::new(1), layers: Layers::one(0), ..Line::default() };
        let east = Dir::of(pt(1, 0));
        let start = Port { at: pt(0, 0), dir: east, cost: 0 };
        let end = Port { at: pt(10 * MM, 0), dir: east.opposite(), cost: 0 };
        let places = [start.at, end.at].into_iter();
        let search = Search::any(Kinds::ANY);
        let fineness = Fineness { finest: MM / 20, most: 160, margin: 2 * MM, run: MM / 4 };
        let maze = Maze::new(&world, ROOT, search, &line, places, fineness);
        let path = maze.find(&[start], &[end], end.at).unwrap();
        assert!(maze.is_free(&path.chain), "{:?}", path.chain);
        path
    }

    #[test]
    fn finds_the_nearest_hole() {
        let path = through(&[-3, 5]);
        assert_eq!(path.end, Some(0));
        let ends = (path.chain.first(), path.chain.last());
        assert_eq!(ends, (pt(0, 0), pt(10 * MM, 0)));
        assert_eq!(path.chain.bounds().max.y, 0);
        // It would be 12.5 mm with nothing but the hole.
        assert!(path.chain.length() < 13 * MM as i64, "{:?}", path.chain);
        // It turns by 45 degrees at most.
        let dirs: Vec<Dir> = path.chain.iter().map(|s| Dir::along(&s)).collect();
        assert!(dirs.windows(2).all(|w| w[0].is_obtuse(w[1])), "{dirs:?}");
    }

    #[test]
    fn tells_how_near_it_gets() {
        let path = through(&[]);
        assert_eq!(path.end, None);
        let last = path.chain.last();
        assert!(last.x > 4 * MM && last.x < 5 * MM && last.y.abs() < MM, "{last:?}");
    }
}
