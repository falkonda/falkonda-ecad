//! Where copies of a circuit go: where they stand already if that does, else in line with the finished one, else
//! where there is room and the way to the rest of the board is short.

use crate::bits::{Bits, CELL, GROWTH, squares};
use crate::exact::{Fixed, Laying, Own, Piece};
use crate::lay::{Motion, Nets};
use crate::take::{Layout, MAX_ERROR, room};
use crate::wiring::{Circuit, Wiring};
use ecad_board::{Board, Footprint, Layer, NetId, Pad, PadKind};
use ecad_geom::{Angle, MM, Nm, Pt, Rect, pt};
use ecad_poly::{Corners, PolySet};
use ecad_roles::{Kind, NetKind};
use ecad_rules::{Item, Rules};
use ecad_sexpr::NodeId;
use ecad_shape::closed::board_area;
use ecad_shape::Places;
use ecad_shape::item::{Outlines, hole, pad_copper, ring_of};
use rayon::prelude::*;
use std::collections::{BTreeMap, HashSet};

/// Where copies are wanted.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Wish {
    /// Where they stand if they fit there, else where it is best.
    #[default]
    Best,
    /// Beside the finished one.
    Row,
    /// Below or above it.
    Column,
    /// Where their main part stands now, whatever is there.
    Here,
    /// Beside the board, each by itself, as somebody else finds places for them.
    Beside,
}

/// What there is of the copies now.
pub(crate) struct Old {
    /// The tracks and vias of each, and what is drawn there, which will be gone.
    pub copper: Vec<HashSet<NodeId>>,
    /// Whether each of them is laid out and connected, so that it is better left alone than moved elsewhere.
    pub is_done: Vec<bool>,
    /// The copper of the finished circuit, if that is on the same board.
    pub finished: HashSet<NodeId>,
    /// How far from the finished circuit others stand that lie like it and are not among the copies.
    pub row: Vec<Pt>,
}

/// Why a copy went where it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    /// Its main part stayed.
    Here,
    /// That is so many millimetres from where it stood.
    Near(f64),
    /// In line with the others.
    InLine,
    /// Where there was room.
    Free,
    /// There is no room on the board, so it is beside it.
    Beside,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spot {
    pub motion: Motion,
    pub place: Place,
}

/// How far a copy may be moved from where a person put it, in squares.
const NEAR: i32 = 10 * MM / CELL;

/// The same for one that is finished in its own way: farther off, more of its connections break than it is worth.
const NEAR_DONE: i32 = 2 * MM / CELL;
/// Tracks need this much between them.
const CLEARANCE: Nm = 200_000;
/// And this from a hole without copper.
const HOLE: Nm = 250_000;
/// A connector this near to the edge belongs there.
const AT_EDGE: Nm = MM;
/// How far from the board something goes that has no room on it.
const BESIDE: Nm = 10 * MM;
/// So long is a row of them where no board says how wide it is.
const ROW: Nm = 200 * MM;
/// What a track of others costs that has to go, for each square of it, in millimetres.
const IN_THE_WAY: f64 = 0.5;
/// What it costs that a copy lies another way than the others, by quarters.
const TURNED: [f64; 4] = [0.0, 25.0, 15.0, 25.0];
/// And that it is not in line with any other.
const AWRY: f64 = 10.0;

fn grown(area: &PolySet, by: Nm) -> PolySet {
    let mut out = area.clone();
    out.inflate(by, Corners::RoundAll, MAX_ERROR);
    out
}

fn moved(area: &PolySet, m: &Motion) -> PolySet {
    let mut out = area.clone();
    out.map(|p| m.point(p));
    out
}

fn bits(areas: &[PolySet]) -> Bits {
    let mut out = Bits::new(areas.iter().fold(Rect::EMPTY, |r, a| r.union(a.bounds())));
    areas.iter().for_each(|a| out.add(a));
    out
}

/// The room of a part on the front and the back. Pins that go through take some on both.
fn sides(f: &Footprint) -> [PolySet; 2] {
    let mut out = room(f);
    let other = usize::from(f.side != Layer::B_CU);
    let layer = [Layer::F_CU, Layer::B_CU][other];
    for p in f.pads.iter().filter(|p| p.drill.is_some() || p.layers.contains(layer)) {
        for s in pad_copper(p, p.stack.on(layer), MAX_ERROR) {
            out[other].append(crate::take::rectangle(s.bounds()));
        }
    }
    out
}

/// Everything but the board, and the same with the rim that copper keeps free. `None` without an outline.
fn outside(board: &Board, area: &PolySet, bounds: Rect) -> Option<(Bits, Bits)> {
    if area.is_empty() {
        return None;
    }
    let rules = Rules::load(board, &Places::new(board));
    // Copper is laid with some room around it already.
    let rim = (rules.settings.setup.edge_clearance - CLEARANCE).max(0);
    let without = |area: &PolySet| {
        let mut inside = Bits::new(bounds);
        inside.add(area);
        inside.invert();
        inside
    };
    Some((without(area), without(&if rim > 0 { grown(area, -rim) } else { area.clone() })))
}

/// The room around the hole of a pad that has no copper.
fn bare_hole(pad: &Pad, f: &Footprint, grow: Nm) -> Option<PolySet> {
    let (line, width) = hole(Item::Pad(f, pad)).filter(|_| pad.kind == PadKind::Mechanical)?;
    let width = width + 2 * grow;
    let around = Rect::of([line.a, line.b]).grown(width / 2);
    Some(crate::take::rectangle(around))
}

/// What is on the board already.
struct Floor {
    /// Room that parts take, on the front and the back.
    parts: [Bits; 2],
    /// Everything but the board, for parts and for copper.
    outside: Option<(Bits, Bits)>,
    /// Where no copper of others may be, and where there are tracks that could go.
    copper: BTreeMap<Layer, (Bits, Bits)>,
    area: PolySet,
    bounds: Rect,
}

impl Floor {
    fn new(board: &Board, stays: &HashSet<usize>, old: &HashSet<NodeId>, finished: &HashSet<NodeId>, margin: Nm) -> Floor {
        let closed = board_area(board, MAX_ERROR);
        let area = if closed.is_good { closed.area } else { PolySet::default() };
        let parts = board.footprints.iter().enumerate().filter(|(i, _)| stays.contains(i)).map(|(_, f)| f);
        let rooms: Vec<[PolySet; 2]> = parts.clone().map(sides).collect();
        let all = rooms.iter().flatten().fold(area.bounds(), |r, a| r.union(a.bounds()));
        let bounds = if area.is_empty() { all.grown(margin) } else { all.union(area.bounds()).grown(10 * CELL) };
        let mut taken = [Bits::new(bounds), Bits::new(bounds)];
        for r in &rooms {
            for (side, a) in r.iter().enumerate().filter(|(_, a)| !a.is_empty()) {
                taken[side].add(&grown(a, GROWTH));
            }
        }
        let outside = outside(board, &area, bounds);
        let mut copper: BTreeMap<Layer, (Bits, Bits)> = BTreeMap::new();
        let outlines = Outlines::without_rules(board, MAX_ERROR);
        let holes: Vec<PolySet> = parts.clone().flat_map(|f| f.pads.iter().filter_map(|p| bare_hole(p, f, HOLE))).collect();
        let stays: HashSet<_> = parts.map(|f| f.node).collect();
        for layer in board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()) {
            let (mut hard, mut soft) = (Bits::new(bounds), Bits::new(bounds));
            holes.iter().for_each(|h| hard.add(h));
            for item in outlines.on(layer).filter(|i| i.node().is_none_or(|n| !old.contains(&n))) {
                let to = match item {
                    Item::Pad(f, _) if stays.contains(&f.node) => &mut hard,
                    Item::Track(t) => if t.locked || finished.contains(&t.node) { &mut hard } else { &mut soft },
                    Item::Via(v) => if v.locked || finished.contains(&v.node) { &mut hard } else { &mut soft },
                    // What is drawn in copper stays.
                    _ => match crate::exact::drawn(&outlines, item, layer) {
                        Some((f, _)) if f.is_none_or(|f| stays.contains(&f.node)) => &mut hard,
                        _ => continue,
                    },
                };
                to.add(&outlines.polygons(item, layer, GROWTH, ecad_poly::Fit::Outside));
            }
            copper.insert(layer, (hard, soft));
        }
        for z in &board.zones {
            let (Some(keepout), Some(ring)) = (z.keepout, z.outline.first().map(ring_of)) else { continue };
            for l in z.layers.iter() {
                if let Some((hard, _)) = copper.get_mut(&l).filter(|_| keepout.tracks || keepout.vias) {
                    hard.add_rings(&[&ring]);
                }
                if keepout.footprints && (l == Layer::F_CU || l == Layer::B_CU) {
                    taken[usize::from(l == Layer::B_CU)].add_rings(&[&ring]);
                }
            }
        }
        Floor { parts: taken, outside, copper, area, bounds }
    }

    /// Nothing else may be where a copy is now.
    fn put(&mut self, stamp: &Stamp, dx: i32, dy: i32) {
        for (own, new) in self.parts.iter_mut().zip(&stamp.parts) {
            own.join(new, dx, dy);
        }
        for (layer, new) in &stamp.copper {
            if let Some((hard, _)) = self.copper.get_mut(layer) {
                hard.join(new, dx, dy);
            }
        }
    }
}

/// The circuit as it lies after a motion.
struct Stamp {
    motion: Motion,
    parts: [Bits; 2],
    /// What has to be on the board.
    inside: Bits,
    /// Connectors at the edge with what is around them, and other parts that stand over it: how much of that
    /// lies outside where the circuit is finished. The first have to be at the edge again.
    edge: Vec<(Bits, u32, bool)>,
    /// All copper, and how much of it is outside or in the rim where the circuit is finished.
    all: (Bits, u32),
    copper: BTreeMap<Layer, Bits>,
}

/// The shapes of a circuit where it is finished.
struct Shapes {
    parts: Vec<[PolySet; 2]>,
    /// For each part that is at the edge how many squares of it are outside there, and whether it belongs there.
    at_edge: Vec<Option<(u32, bool)>>,
    copper: Vec<(Layer, PolySet)>,
    /// How many squares of the copper are nearer to the edge than they should.
    out: u32,
}

impl Shapes {
    fn new(from: &Wiring, layout: &Layout) -> Shapes {
        let board = from.board;
        let closed = board_area(board, MAX_ERROR);
        let area = if closed.is_good { closed.area } else { PolySet::default() };
        let outside = outside(board, &area, area.bounds().grown(20 * MM));
        let parts: Vec<[PolySet; 2]> = layout.parts.iter().map(|&p| sides(&board.footprints[p])).collect();
        let at_edge = layout.parts.iter().zip(&parts).map(|(&p, r)| {
            let is_edgy = matches!(from.roles.parts[p].kind, Kind::Connector | Kind::Switch | Kind::Led);
            let (own, around) = (bits(r), bits(&r.clone().map(|a| grown(&a, AT_EDGE))));
            let out = |b: &Bits| outside.as_ref().map_or(0, |o| o.0.shared(b, 0, 0));
            // Beside the board nothing is at its edge.
            match (out(&own), out(&around)) {
                (own_out, _) if 2 * own_out > own.count() => None,
                (_, out) if is_edgy && out > 0 => Some((out, true)),
                (out, _) => (out > 0).then_some((out, false)),
            }
        }).collect();
        let outlines = Outlines::without_rules(board, MAX_ERROR);
        let wanted: HashSet<_> = layout.runs.iter().flat_map(|r| &r.copper).map(|c| c.node).collect();
        let mut copper = Vec::new();
        for item in board.tracks.iter().map(Item::Track).chain(board.vias.iter().map(Item::Via)) {
            if item.node().is_some_and(|n| wanted.contains(&n)) {
                for l in item.layers(board).iter().filter(|l| l.is_copper()) {
                    copper.push((l, outlines.polygons(item, l, CLEARANCE, ecad_poly::Fit::Outside)));
                }
            }
        }
        for &p in &layout.parts {
            for pad in &board.footprints[p].pads {
                for l in pad.layers.iter().filter(|l| l.is_copper()) {
                    copper.push((l, outlines.polygons(Item::Pad(&board.footprints[p], pad), l, CLEARANCE, ecad_poly::Fit::Outside)));
                }
                if let Some(h) = bare_hole(pad, &board.footprints[p], HOLE) {
                    copper.extend(board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).map(|l| (l, h.clone())));
                }
            }
        }
        let all = bits(&copper.iter().map(|c| c.1.clone()).collect::<Vec<_>>());
        // Beside the board it is not nearer to the edge than it should.
        let out = outside.as_ref().map_or(0, |o| o.1.shared(&all, 0, 0));
        Shapes { parts, at_edge, copper, out: if 2 * out > all.count() { 0 } else { out } }
    }

    fn stamp(&self, to: &Board, motion: Motion) -> Stamp {
        let mut parts: [Vec<PolySet>; 2] = Default::default();
        let (mut inside, mut edge) = (Vec::new(), Vec::new());
        for (rooms, at_edge) in self.parts.iter().zip(&self.at_edge) {
            for (side, area) in rooms.iter().enumerate().filter(|(_, a)| !a.is_empty()) {
                parts[side ^ usize::from(motion.is_flipped)].push(moved(&grown(area, GROWTH), &motion));
            }
            let all = rooms.clone().map(|a| moved(&a, &motion));
            match at_edge {
                Some((out, true)) => edge.push((bits(&all.map(|a| grown(&a, AT_EDGE))), *out, true)),
                Some((out, false)) => edge.push((bits(&all), *out, false)),
                None => inside.extend(all),
            }
        }
        let mut copper: BTreeMap<Layer, Vec<PolySet>> = BTreeMap::new();
        let mut all = Vec::new();
        for (layer, area) in &self.copper {
            let layer = if motion.is_flipped { to.opposite(*layer) } else { *layer };
            let area = moved(area, &motion);
            all.push(area.clone());
            copper.entry(layer).or_default().push(area);
        }
        Stamp {
            motion,
            parts: parts.map(|p| bits(&p)),
            inside: bits(&inside),
            edge,
            all: (bits(&all), self.out),
            copper: copper.into_iter().map(|(l, a)| (l, bits(&a))).collect(),
        }
    }
}

impl Stamp {
    /// Whether there is room for the parts here.
    fn stands(&self, floor: &Floor, dx: i32, dy: i32) -> bool {
        if self.parts.iter().zip(&floor.parts).any(|(own, taken)| taken.meets(own, dx, dy)) {
            return false;
        }
        if let Some((outside, _)) = &floor.outside {
            let is_at_edge = |(area, out, belongs): &(Bits, u32, bool)| {
                let new = outside.shared(area, dx, dy);
                new <= out + 4 + out / 7 && (!belongs || new + 4 + out / 7 >= *out)
            };
            if outside.meets(&self.inside, dx, dy) || self.is_off(floor, dx, dy) || !self.edge.iter().all(is_at_edge) {
                return false;
            }
        }
        true
    }

    /// What tracks have to go if it is laid here, or `None` if it does not fit.
    fn fits(&self, floor: &Floor, dx: i32, dy: i32) -> Option<f64> {
        if !self.stands(floor, dx, dy) {
            return None;
        }
        if let Some((_, rim)) = &floor.outside {
            let (all, out) = &self.all;
            let is_too_near = if *out == 0 { rim.meets(all, dx, dy) } else { rim.shared(all, dx, dy) > out + 4 + out / 7 };
            if is_too_near {
                return None;
            }
        }
        let mut gone = 0;
        for (layer, own) in &self.copper {
            let Some((hard, soft)) = floor.copper.get(layer) else { continue };
            if hard.meets(own, dx, dy) {
                return None;
            }
            gone += soft.shared(own, dx, dy);
        }
        Some(f64::from(gone) * IN_THE_WAY)
    }

    /// Whether some of it is not even near the board.
    fn is_off(&self, floor: &Floor, dx: i32, dy: i32) -> bool {
        let b = &self.inside;
        let (x, y) = (b.x + dx, b.y + dy);
        let (min, _) = (squares(floor.bounds.min), ());
        let max = squares(floor.bounds.max);
        b.width > 0 && (x < min.0 || y < min.1 || x + b.width as i32 > max.0 || y + b.height as i32 > max.1)
    }

    /// The way that is so many squares further.
    fn at(&self, dx: i32, dy: i32) -> Motion {
        Motion { to: self.motion.to + pt(dx * CELL, dy * CELL), ..self.motion }
    }
}

/// The wires that lead out of a copy: a pad where the circuit is finished, and where that net is outside.
struct Wires(Vec<(Pt, Vec<Pt>)>);

impl Wires {
    fn of(from: &Wiring, layout: &Layout, to: &Wiring, copy: &Circuit, stays: &HashSet<usize>) -> Wires {
        let mut nets: BTreeMap<NetId, (Vec<Pt>, Vec<Pt>)> = BTreeMap::new();
        for (&p, t) in layout.parts.iter().zip(&copy.parts) {
            let Some(t) = *t else { continue };
            for (k, pad) in to.roles.parts[t].pads.iter().enumerate() {
                if to.roles.kind(pad.net) != NetKind::Signal || pad.net == NetId::NONE {
                    continue;
                }
                let all = &to.roles.nets[pad.net.0 as usize].pads;
                let there: Vec<Pt> = all.iter().filter(|r| stays.contains(&(r.part as usize)))
                    .map(|r| to.board.footprints[r.part as usize].pads[r.pad as usize].position).collect();
                // The same pad of the finished one, which lies the same way.
                let f = &from.board.footprints[p];
                let own = f.pads.iter().filter(|o| o.number == pad.number).nth(0).or_else(|| f.pads.get(k));
                if let Some(own) = own.filter(|_| !there.is_empty()) {
                    let net = nets.entry(pad.net).or_insert_with(|| (Vec::new(), there));
                    net.0.push(own.position);
                }
            }
        }
        // One way for each net: from its first pad.
        Wires(nets.into_values().map(|(own, there)| (own[0], there)).collect())
    }

    fn cost(&self, m: &Motion) -> f64 {
        let far = |(own, there): &(Pt, Vec<Pt>)| {
            let own = m.point(*own);
            there.iter().map(|&p| own.distance(p)).fold(f64::INFINITY, f64::min)
        };
        self.0.iter().map(far).sum::<f64>() / f64::from(MM)
    }
}

/// The part of a circuit that the others follow: a locked one, or that with the most pads.
fn main_slot(to: &Board, copy: &Circuit) -> Option<usize> {
    let slots = copy.parts.iter().enumerate().filter_map(|(s, t)| Some((s, &to.footprints[(*t)?])));
    slots.max_by_key(|(s, f)| (f.locked, f.pads.len(), std::cmp::Reverse(*s))).map(|(s, _)| s)
}

/// The part whose place says where a copy stands, and whether that is on the board. It is the one that most others
/// agree with, so that a few which lie elsewhere come to the rest. Locked parts say it before all others.
fn standing(from: &Board, layout: &Layout, to: &Board, copy: &Circuit, area: &PolySet) -> Option<(usize, bool)> {
    let main = main_slot(to, copy)?;
    let pair = |s: usize| Some((&from.footprints[layout.parts[s]], &to.footprints[copy.parts[s]?]));
    let is_there = |s: usize| area.is_empty() || pair(s).is_some_and(|(_, t)| area.contains(t.transform.translate));
    if pair(main).is_some_and(|(_, t)| t.locked) {
        return Some((main, is_there(main)));
    }
    let all: Vec<usize> = (0..copy.parts.len()).filter(|&s| copy.parts[s].is_some() && is_there(s)).collect();
    // Large parts count for more.
    let votes = |s: usize| -> usize {
        let Some((f, t)) = pair(s) else { return 0 };
        let m = Motion::between(f, t);
        all.iter().filter_map(|&o| pair(o)).filter(|(f, t)| m.fits(f, t)).map(|(_, t)| t.pads.len()).sum()
    };
    match all.iter().map(|&s| (votes(s), s == main, std::cmp::Reverse(s))).max() {
        Some((.., std::cmp::Reverse(s))) => Some((s, true)),
        None => Some((main, false)),
    }
}

/// Whether the parts of a copy lie to each other as those of the finished circuit do.
pub fn is_alike(from: &Board, layout: &Layout, to: &Board, copy: &Circuit) -> bool {
    lies_like(from, &layout.parts, to, copy)
}

pub(crate) fn lies_like(from: &Board, parts: &[usize], to: &Board, copy: &Circuit) -> bool {
    let Some(main) = main_slot(to, copy) else { return false };
    let pair = |s: usize| Some((&from.footprints[parts[s]], &to.footprints[copy.parts[s]?]));
    let Some((f, t)) = pair(main) else { return false };
    let m = Motion::between(f, t);
    (0..copy.parts.len()).filter_map(pair).all(|(f, t)| m.fits(f, t))
}

/// Finds a place for each of these copies, or says in words why a copy has none.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spots(from: &Wiring, layout: &Layout, own: &Own, to: &Wiring, copies: &[&Circuit], nets: &[Nets], wish: Wish, old: &Old) -> Vec<Result<Spot, String>> {
    let shapes = Shapes::new(from, layout);
    let mut out: Vec<Option<Result<Spot, String>>> = vec![None; copies.len()];
    // A copy that is left alone is in the way of the others, so it begins anew without it.
    loop {
        let left: Vec<usize> = (0..copies.len()).filter(|&c| out[c].is_none()).collect();
        let some: Vec<&Circuit> = left.iter().map(|&c| copies[c]).collect();
        let copper = left.iter().flat_map(|&c| &old.copper[c]).copied().collect();
        let is_done: Vec<bool> = left.iter().map(|&c| old.is_done[c]).collect();
        let at = |c: usize, m: &Motion| own.at(m, Laying { from, layout, to, copy: copies[left[c]], nets: &nets[left[c]] });
        let found = some_spots(from, layout, &shapes, &at, to, &some, wish, &copper, old, &is_done);
        let is_last = found.iter().all(Result::is_ok);
        for (&c, new) in left.iter().zip(found) {
            if is_last || new.is_err() {
                out[c] = Some(new);
            }
        }
        if is_last {
            return out.into_iter().flatten().collect();
        }
    }
}

/// The copper of a copy, by its place in the list, as it lies after a motion.
type At<'a> = &'a (dyn Fn(usize, &Motion) -> Vec<Piece> + Sync);

#[allow(clippy::too_many_arguments)]
fn some_spots(
    from: &Wiring, layout: &Layout, shapes: &Shapes, at: At, to: &Wiring, copies: &[&Circuit], wish: Wish,
    copper: &HashSet<NodeId>, old: &Old, is_done: &[bool],
) -> Vec<Result<Spot, String>> {
    let finished = &old.finished;
    if copies.is_empty() {
        return Vec::new();
    }
    let is_same = std::ptr::eq(from.board, to.board);
    let goes: HashSet<usize> = copies.iter().flat_map(|c| c.all()).collect();
    let stays: HashSet<usize> = (0..to.board.footprints.len()).filter(|i| !goes.contains(i)).collect();
    let anchor = main_slot(from.board, &Circuit { name: String::new(), parts: layout.parts.iter().map(|&p| Some(p)).collect(), is_sheet: false });
    let anchor = from.board.footprints[layout.parts[anchor.unwrap_or(0)]].transform.translate;
    let base = Motion { from: anchor, is_flipped: false, turn: Angle::ZERO, to: anchor };
    let first = shapes.stamp(to.board, base);
    let size = {
        let all = first.parts.iter().filter(|b| b.width > 0).fold((0, 0), |s, b| (b.width.max(s.0), b.height.max(s.1)));
        all.0.max(all.1) as Nm * CELL
    };
    let mut floor = Floor::new(to.board, &stays, copper, finished, size.saturating_mul(copies.len() as Nm + 1).min(400 * MM));
    let mut out: Vec<Option<Result<Spot, String>>> = vec![None; copies.len()];

    let mut fixed = Fixed::new(to.board, &stays, |n, is_locked| copper.contains(&n) || !is_locked && !finished.contains(&n));
    let mut is_placed = vec![false; copies.len()];

    // First those that stay, as the others keep off them.
    let alike: Vec<bool> = copies.iter().map(|c| is_alike(from.board, layout, to.board, c)).collect();
    let mut order: Vec<usize> = (0..copies.len()).collect();
    order.sort_by_key(|&c| !alike[c]);
    for c in order {
        let copy = copies[c];
        let Some((main, is_on_board)) = standing(from.board, layout, to.board, copy, &floor.area) else {
            out[c] = Some(Err("it has no parts here".into()));
            continue;
        };
        let pair = |s: usize| Some((&from.board.footprints[layout.parts[s]], &to.board.footprints[copy.parts[s]?]));
        let Some((f, t)) = pair(main) else { continue };
        let motion = Motion::between(f, t);
        let mut locked = (0..copy.parts.len()).filter_map(pair).filter(|(_, t)| t.locked);
        if let Some((_, other)) = locked.clone().find(|(f, t)| !motion.fits(f, t)) {
            out[c] = Some(Err(format!("{} and {} are locked where they do not fit together", t.reference(), other.reference())));
            continue;
        }
        let is_held = locked.next().is_some();
        let has_place = wish != Wish::Beside && match floor.area.is_empty() {
            false => is_on_board,
            true => alike[c],
        };
        is_placed[c] = has_place;
        let stamp = shapes.stamp(to.board, motion);
        let spot = |place| Some(Ok(Spot { motion, place }));
        // One that is laid out like this already stays, however narrow it is there.
        let is_free = || alike[c] || stamp.stands(&floor, 0, 0) && fixed.is_clear(&at(c, &motion));
        if wish == Wish::Here || (is_held || wish == Wish::Best && has_place) && is_free() {
            floor.put(&stamp, 0, 0);
            fixed.put(at(c, &motion));
            out[c] = spot(Place::Here);
        } else if is_held {
            out[c] = Some(Err(format!("{} is locked where there is no room for the rest", t.reference())));
        } else if wish == Wish::Best && has_place {
            let most = if is_done[c] { NEAR_DONE } else { NEAR };
            let reach = (-most..=most).flat_map(|x| (-most..=most).map(move |y| (x, y)));
            let mut reach: Vec<(i32, i32)> = reach.filter(|(x, y)| x * x + y * y <= most * most).collect();
            reach.sort_unstable_by_key(|(x, y)| (x * x + y * y, *x, *y));
            let is_free = |&(x, y): &(i32, i32)| stamp.stands(&floor, x, y) && fixed.is_clear(&at(c, &stamp.at(x, y)));
            if let Some((x, y)) = reach.into_iter().find(is_free) {
                floor.put(&stamp, x, y);
                fixed.put(at(c, &stamp.at(x, y)));
                let far = f64::from(x * x + y * y).sqrt() * f64::from(CELL) / f64::from(MM);
                out[c] = Some(Ok(Spot { motion: stamp.at(x, y), place: Place::Near(far) }));
            } else if is_done[c] {
                out[c] = Some(Err("it is finished in its own way and there is no room for the other one".into()));
            }
        }
    }

    let left: Vec<usize> = (0..copies.len()).filter(|&c| out[c].is_none()).collect();
    if left.is_empty() {
        return out.into_iter().flatten().collect();
    }
    let wires: Vec<Wires> = left.iter().map(|&c| Wires::of(from, layout, to, copies[c], &stays)).collect();
    let is_clear = |places: &[(i32, i32)]| {
        let all: Vec<Vec<Piece>> = left.iter().zip(places).map(|(&c, p)| at(c, &first.at(p.0, p.1))).collect();
        all.iter().all(|a| fixed.is_clear(a)) && (0..all.len()).all(|i| (0..i).all(|j| fixed.are_apart(&all[i], &all[j])))
    };
    // Rows that are begun go on as they are.
    let is_plain = |m: &Motion| !m.is_flipped && m.turn.0 == 0.0;
    let there = out.iter().flatten().flatten().filter(|s| is_plain(&s.motion)).map(|s| s.motion.point(anchor) - anchor);
    let there: Vec<Pt> = old.row.iter().copied().chain(there).chain([pt(0, 0)]).collect();
    let is_free = |places: &[Pt]| {
        let all: Vec<Vec<Piece>> = left.iter().zip(places).map(|(&c, p)| at(c, &Motion { to: anchor + *p, ..base })).collect();
        all.iter().all(|a| fixed.is_clear(a)) && (0..all.len()).all(|i| (0..i).all(|j| fixed.are_apart(&all[i], &all[j])))
    };
    if is_same && wish != Wish::Beside && let Some(found) = go_on(&first, &floor, &wires, &there, wish, &is_free) {
        for (&c, by) in left.iter().zip(found) {
            out[c] = Some(Ok(Spot { motion: Motion { to: anchor + by, ..base }, place: Place::InLine }));
        }
        return out.into_iter().flatten().collect();
    }
    if is_same && wish != Wish::Beside && let Some(found) = in_line(&first, &floor, &wires, wish, &is_clear) {
        for (&c, (dx, dy)) in left.iter().zip(found) {
            out[c] = Some(Ok(Spot { motion: first.at(dx, dy), place: Place::InLine }));
        }
        return out.into_iter().flatten().collect();
    }
    let stamps: Vec<Stamp> = [0.0, 90.0, 180.0, 270.0].map(|a| shapes.stamp(to.board, Motion { turn: Angle(a), ..base })).into();
    let mut placed: Vec<Pt> = if is_same { vec![anchor] } else { Vec::new() };
    let mut beside = Beside::new(to.board, &floor, &stays);
    for (&c, wires) in left.iter().zip(&wires) {
        // Mostly the best place is clear as well, and to ask for each takes long.
        let is_clear = |m: &Motion| fixed.is_clear(&at(c, m));
        let found = (wish != Wish::Beside).then_some(()).and_then(|_| free(&stamps, &floor, wires, &placed, &|_| true)
            .filter(|&(q, dx, dy)| is_clear(&stamps[q].at(dx, dy)))
            .or_else(|| free(&stamps, &floor, wires, &placed, &is_clear)));
        let (stamp, dx, dy, place) = match found {
            Some((q, dx, dy)) => (&stamps[q], dx, dy, Place::Free),
            None if is_placed[c] => {
                out[c] = Some(Err("there is no room for it on the board".into()));
                continue;
            }
            None => {
                let (dx, dy) = beside.next(&first);
                (&first, dx, dy, Place::Beside)
            }
        };
        floor.put(stamp, dx, dy);
        let motion = stamp.at(dx, dy);
        fixed.put(at(c, &motion));
        placed.push(motion.to);
        out[c] = Some(Ok(Spot { motion, place }));
    }
    out.into_iter().flatten().collect()
}

/// More copies in a row or a column that is there already, as far apart as those are: how far they go from the finished
/// one, in the order of the copies. Gaps are filled first.
fn go_on(stamp: &Stamp, floor: &Floor, wires: &[Wires], there: &[Pt], wish: Wish, is_clear: &dyn Fn(&[Pt]) -> bool) -> Option<Vec<Pt>> {
    /// What a step beyond the ends costs, in millimetres, and how much less that is to the right and down.
    const BEYOND: (f64, f64) = (2.0, 0.5);
    let count = wires.len();
    let is_near = |a: Nm, b: Nm| (a - b).abs() < CELL / 2;
    let mut all: Vec<(f64, Pt)> = Vec::new();
    for along_x in [true, false] {
        if wish == Wish::Row && !along_x || wish == Wish::Column && along_x {
            continue;
        }
        let own = |p: Pt| if along_x { p.x } else { p.y };
        let other = |p: Pt| if along_x { p.y } else { p.x };
        for (i, first) in there.iter().enumerate() {
            let is_in = |p: &&Pt| is_near(other(**p), other(*first));
            // Each row once.
            if there[..i].iter().any(|p| is_in(&p)) {
                continue;
            }
            let mut row: Vec<Nm> = there.iter().filter(is_in).map(|p| own(*p)).collect();
            row.sort_unstable();
            let Some(pitch) = row.windows(2).map(|w| w[1] - w[0]).min().filter(|&d| d > CELL) else { continue };
            let steps = |v: Nm| ((f64::from(v - row[0])) / f64::from(pitch)).round() as Nm;
            if !row.iter().all(|&v| is_near(row[0] + steps(v) * pitch, v)) {
                continue;
            }
            let last = steps(*row.last()?);
            for k in -(count as Nm)..=last + count as Nm {
                let v = row[0] + k * pitch;
                if row.iter().any(|&r| is_near(r, v)) {
                    continue;
                }
                let by = if along_x { pt(v, first.y) } else { pt(first.x, v) };
                let square = |v: Nm| (f64::from(v) / f64::from(CELL)).round() as i32;
                let Some(gone) = stamp.fits(floor, square(by.x), square(by.y)) else { continue };
                let beyond = f64::from((-k).max(k - last).max(0)) * BEYOND.0 + if k < 0 { BEYOND.1 } else { 0.0 };
                if !all.iter().any(|a| is_near(a.1.x, by.x) && is_near(a.1.y, by.y)) {
                    all.push((gone + beyond, by));
                }
            }
        }
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut places: Vec<Pt> = all.iter().take(count).map(|a| a.1).collect();
    if places.len() < count {
        return None;
    }
    places.sort_unstable_by_key(|p| (p.y, p.x));
    assign(&|c, p: Pt| wires[c].cost(&Motion { to: stamp.motion.to + p, ..stamp.motion }), &mut places);
    is_clear(&places).then_some(places)
}

/// Copies in rows and columns with the finished one, all as far apart: the places in the order of the copies.
fn in_line(stamp: &Stamp, floor: &Floor, wires: &[Wires], wish: Wish, is_clear: &dyn Fn(&[(i32, i32)]) -> bool) -> Option<Vec<(i32, i32)>> {
    let count = wires.len();
    // Half a millimetre is a pitch that people take.
    let step = MM / 2 / CELL;
    let is_apart = |dx: i32, dy: i32| {
        let alone = |a: &Bits| !a.meets(a, dx, dy);
        stamp.parts.iter().all(alone) && stamp.copper.values().all(alone)
    };
    let widest = stamp.parts.iter().map(|b| b.width.max(b.height)).max().unwrap_or(0) as i32 + 2 * step;
    let pitch = |along_x: bool| (1..=widest / step + 1).map(|k| k * step).find(|&d| if along_x { is_apart(d, 0) } else { is_apart(0, d) });
    let (px, py) = (pitch(true)?, pitch(false)?);
    // Copies further along the row of their neighbours below must not touch either, whatever their shape is.
    let is_grid = |x: i32, y: i32| [(x, y), (x, -y)].iter().all(|&(x, y)| is_apart(x, y));
    let mut forms: Vec<(i32, i32)> = Vec::new();
    for rows in 1..=count as i32 + 1 {
        let columns = (count as u32 + 1).div_ceil(rows as u32) as i32;
        let is_wanted = match wish {
            Wish::Row => rows == 1,
            Wish::Column => columns == 1,
            _ => true,
        };
        if is_wanted && !forms.iter().any(|f| f.0 == columns) {
            forms.push((columns, rows));
        }
    }
    let wider = if wish == Wish::Best { 24 } else { 60 };
    let tries: Vec<(i32, i32, i32, i32)> = forms.iter().flat_map(|&(columns, rows)| {
        let more = |n: i32| if n > 1 { wider } else { 0 };
        (0..=more(columns)).flat_map(move |x| (0..=more(rows)).step_by(2).map(move |y| (columns, rows, px + x * step, py + y * step)))
    }).collect();
    let one = |&(columns, rows, px, py): &(i32, i32, i32, i32)| -> Option<(f64, Vec<(i32, i32)>)> {
        if columns > 1 && rows > 1 && !is_grid(px, py) {
            return None;
        }
        let mut costs: BTreeMap<(i32, i32), Option<f64>> = BTreeMap::new();
        let mut best: Option<(f64, Vec<(i32, i32)>)> = None;
        for left in 0..columns {
            for above in 0..rows {
                let all = (0..rows).flat_map(|r| (0..columns).map(move |c| ((c - left) * px, (r - above) * py)));
                let mut places: Vec<(i32, i32)> = Vec::new();
                let mut gone = 0.0;
                for (dx, dy) in all.filter(|p| *p != (0, 0)) {
                    let cost = *costs.entry((dx, dy)).or_insert_with(|| stamp.fits(floor, dx, dy));
                    if let Some(cost) = cost {
                        places.push((dx, dy));
                        gone += cost;
                    }
                }
                if places.len() < count {
                    continue;
                }
                places.truncate(count);
                let mut cost = assign(&|c, p: (i32, i32)| wires[c].cost(&stamp.at(p.0, p.1)), &mut places) + gone;
                // Wide gaps and long rows are for a reason only.
                cost += 0.02 * f64::from((px * (columns - 1)).max(py * (rows - 1))) * f64::from(CELL) / f64::from(MM);
                cost += 2.0 * (f64::from(left) + f64::from(above));
                if best.as_ref().is_none_or(|b| cost < b.0) {
                    best = Some((cost, places));
                }
            }
        }
        best
    };
    let mut found: Vec<(f64, Vec<(i32, i32)>)> = tries.par_iter().filter_map(one).collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.into_iter().map(|f| f.1).find(|p| is_clear(p))
}

/// Gives each copy one of the places. They stay in their order unless another one saves much.
fn assign<P: Copy>(cost: &dyn Fn(usize, P) -> f64, places: &mut [P]) -> f64 {
    /// So many millimetres have to be won for it.
    const WORTH: f64 = 10.0;
    let mut own: Vec<f64> = places.iter().enumerate().map(|(c, &p)| cost(c, p)).collect();
    for _ in 0..4 {
        let mut is_done = true;
        for a in 0..places.len() {
            for b in a + 1..places.len() {
                let new = (cost(a, places[b]), cost(b, places[a]));
                if new.0 + new.1 + WORTH < own[a] + own[b] {
                    places.swap(a, b);
                    (own[a], own[b]) = new;
                    is_done = false;
                }
            }
        }
        if is_done {
            break;
        }
    }
    own.iter().sum()
}

/// The best place on the board for one copy: by how many quarters it is turned, and how many squares it moves.
fn free(stamps: &[Stamp], floor: &Floor, wires: &Wires, placed: &[Pt], is_clear: &(dyn Fn(&Motion) -> bool + Sync)) -> Option<(usize, i32, i32)> {
    /// So many places are tried first for each way that it can be turned.
    const TRIES: f64 = 60_000.0;
    let (min, max) = (squares(floor.bounds.min), squares(floor.bounds.max));
    let cost = |q: usize, dx: i32, dy: i32, best: f64| -> Option<f64> {
        let m = stamps[q].at(dx, dy);
        let is_in_line = placed.iter().any(|p| (p.x - m.to.x).abs() < CELL || (p.y - m.to.y).abs() < CELL);
        let near = placed.first().map_or(0.0, |p| p.distance(m.to)) / f64::from(MM);
        let cost = wires.cost(&m) + TURNED[q] + if is_in_line || placed.is_empty() { 0.0 } else { AWRY } + 0.1 * near;
        // Whether it fits takes longer to say.
        if cost > best { None } else { stamps[q].fits(floor, dx, dy).map(|gone| cost + gone).filter(|c| *c <= best && is_clear(&m)) }
    };
    type Found = (f64, (usize, i32, i32));
    let better = |a: Option<Found>, b: Option<Found>| match (a, b) {
        (Some(a), Some(b)) => Some(if (b.0, b.1) < (a.0, a.1) { b } else { a }),
        (a, b) => a.or(b),
    };
    let look = |q: usize, xs: &[i32], ys: &[i32], best: Option<Found>| {
        let limit = best.map_or(f64::INFINITY, |b| b.0);
        let row = |&dy: &i32| {
            xs.iter().fold(None, |best: Option<Found>, &dx| {
                let limit = best.map_or(limit, |b| b.0);
                better(best, cost(q, dx, dy, limit).map(|c| (c, (q, dx, dy))))
            })
        };
        better(best, ys.par_iter().map(row).reduce(|| None, better))
    };
    let mut best: Option<Found> = None;
    for (q, stamp) in stamps.iter().enumerate() {
        let all = stamp.parts.iter().filter(|b| b.width > 0);
        let (x, y) = all.fold((i32::MAX, i32::MAX), |s, b| (s.0.min(b.x), s.1.min(b.y)));
        let many = f64::from(max.0 - min.0) * f64::from(max.1 - min.1) / TRIES;
        let step = (many.sqrt().ceil() as i32).max(2);
        // In line with the others is tried in any case.
        let steps = |low: i32, high: i32, own: i32, others: &dyn Fn(&Pt) -> Nm| {
            let mut all: Vec<i32> = (low..=high).step_by(step as usize).collect();
            all.extend(placed.iter().map(|p| (others(p) - own) / CELL).filter(|v| (low..=high).contains(v)));
            all.sort_unstable();
            all.dedup();
            all
        };
        let xs = steps(min.0 - x, max.0 - x, stamp.motion.to.x, &|p| p.x);
        let ys = steps(min.1 - y, max.1 - y, stamp.motion.to.y, &|p| p.y);
        let found = look(q, &xs, &ys, best);
        if found == best {
            continue;
        }
        best = found;
        // The same again, finer.
        let mut step = step;
        while let Some((_, (_, dx, dy))) = best.filter(|_| step > 1) {
            let fine = (step / 4).max(1);
            let near = |v: i32| (v - step..=v + step).step_by(fine as usize).collect::<Vec<_>>();
            best = look(q, &near(dx), &near(dy), best);
            step = fine;
        }
    }
    best.map(|b| b.1)
}

/// Rows below the board.
struct Beside {
    left: Nm,
    right: Nm,
    x: Nm,
    y: Nm,
    row: Nm,
}

impl Beside {
    fn new(board: &Board, floor: &Floor, stays: &HashSet<usize>) -> Beside {
        let pads = |i: usize| board.footprints[i].pads.iter().map(|p| p.position);
        let all = Rect::of(stays.iter().flat_map(|&i| pads(i))).union(floor.area.bounds());
        if all.is_empty() {
            // Nothing is there yet: where the parts were put for a start.
            let own = Rect::of((0..board.footprints.len()).flat_map(pads));
            return Beside { left: own.min.x, right: own.min.x + ROW, x: own.min.x, y: own.min.y, row: 0 };
        }
        let own = if floor.area.is_empty() { all } else { floor.area.bounds() };
        let right = own.max.x.max(own.min.x + if floor.area.is_empty() { ROW } else { 0 });
        Beside { left: own.min.x, right, x: own.min.x, y: all.max.y + BESIDE, row: 0 }
    }

    fn next(&mut self, stamp: &Stamp) -> (i32, i32) {
        let all = stamp.parts.iter().filter(|b| b.width > 0);
        let (x, y, right, bottom) = all.fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |s, b| {
            (s.0.min(b.x), s.1.min(b.y), s.2.max(b.x + b.width as i32), s.3.max(b.y + b.height as i32))
        });
        let (w, h) = ((right - x) * CELL, (bottom - y) * CELL);
        if self.x > self.left && self.x + w > self.right {
            self.x = self.left;
            self.y += self.row + 2 * MM;
            self.row = 0;
        }
        let at = squares(pt(self.x, self.y));
        self.x += w + 2 * MM;
        self.row = self.row.max(h);
        (at.0 - x, at.1 - y)
    }
}
