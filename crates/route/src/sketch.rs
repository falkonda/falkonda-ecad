//! Lays tracks along a line that a person has drawn roughly.
//!
//! The line says what to connect and where to go along; everything else is found here. Several
//! tracks go side by side, as one ribbon, if their ends allow that. If not, they are parted into
//! smaller ribbons, down to single tracks, and what still has no way on the layers of the line may
//! take others, with vias where they are needed.

use crate::guide::Guide;
use crate::item::{Kinds, Net};
use crate::joints::place_of;
use crate::mend::Anchor;
use crate::pick::Spot;
use crate::places::Place;
use crate::router::{Action, Router, Wish};
use crate::seg::{distance, distance_sq};
use crate::world::{ItemId, ROOT};
use ecad_board::{Layer, NetId};
use ecad_geom::{Nm, Pt, Rect};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A stretch of a drawn line on one layer. The next one goes on after a via.
#[derive(Clone, PartialEq, Debug)]
pub struct Stroke {
    pub layer: Layer,
    pub points: Vec<Pt>,
}

/// A drawn line, and how to follow it.
#[derive(Clone, PartialEq, Debug)]
pub struct Sketch {
    pub strokes: Vec<Stroke>,
    /// How far tracks may be from it before that counts.
    pub near: Nm,
    /// Whether a track that has no way on the layers of the line may take others.
    pub may_change_layer: bool,
}

impl Sketch {
    /// The same line, drawn from its end.
    pub fn reversed(mut self) -> Sketch {
        self.strokes.reverse();
        self.strokes.iter_mut().for_each(|s| s.points.reverse());
        self
    }
}

/// Two things to connect along a drawn line.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tie {
    pub from: Spot,
    /// None if the track ends where the line does.
    pub to: Option<Spot>,
}

/// What is where a drawn line starts or ends.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct End {
    pub at: Pt,
    /// Pads, tracks or vias that are meant themselves. If there are several, one track goes to each.
    pub things: Vec<Place>,
    /// The part there, with all its pads.
    pub part: Option<u32>,
}

impl End {
    fn is_free(&self) -> bool {
        self.things.is_empty() && self.part.is_none()
    }
}

/// What a line is to connect.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Meaning {
    pub ties: Vec<Tie>,
    /// Grounds and supplies that would be connected too, but are better led to copper areas.
    pub left_out: Vec<NetId>,
    /// The line was drawn towards what the tracks start at.
    pub is_reversed: bool,
}

/// Why a line connects nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoTie {
    /// Neither end is on something to connect.
    Nowhere,
    /// It starts at a whole part and ends on nothing.
    NoEnd,
    /// Both ends are on one part.
    SamePart,
    /// What it starts at has no net.
    NoNet,
    /// The ends share no net.
    NotShared,
}

/// What came out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sketched {
    /// The nets that got a track, and how many of those needed vias that nobody drew.
    pub laid: Vec<NetId>,
    pub changed_layer: usize,
    /// The nets that found no way.
    pub left: Vec<NetId>,
}

/// So many parts a net may have to count as a signal from one part to another.
const MOST_PARTS: usize = 4;

/// One stretch on the way: up to a point, and the layer to go on with after a via there.
struct Leg {
    layer: Layer,
    to: Option<(Pt, Layer)>,
}

impl Router<'_> {
    /// What a line from here to there connects. Where it starts says how much: at a pad only that
    /// one, on a part all that it shares with the part at the other end. `is_supply` tells which nets are grounds and
    /// supplies. Between whole parts they are left out, unless there is nothing else.
    pub fn meaning(
        &self,
        from: &End,
        to: &End,
        is_supply: &dyn Fn(NetId) -> bool,
    ) -> Result<Meaning, NoTie> {
        let is_reversed = from.is_free();
        let (from, to) = if is_reversed { (to, from) } else { (from, to) };
        if from.is_free() {
            return Err(NoTie::Nowhere);
        }
        let found = |ties| Meaning { ties, is_reversed, ..Meaning::default() };
        if !from.things.is_empty() {
            return self.ties_from(from, to).map(found);
        }
        let part = from.part.ok_or(NoTie::Nowhere)?;
        if !to.things.is_empty() && to.part.is_none() {
            // A track or via there says which of the many pads here.
            let back = End { at: from.at, things: Vec::new(), part: from.part };
            let ties = self.ties_from(to, &back)?;
            return Ok(Meaning { ties, is_reversed: !is_reversed, ..Meaning::default() });
        }
        let other = to.part.ok_or(NoTie::NoEnd)?;
        if part == other {
            return Err(NoTie::SamePart);
        }
        let all = self.ties_between(part, other, &|_| false);
        let net = |t: &Tie| t.from.item.map_or(NetId::NONE, |i| self.net_of(i));
        let (left_out, ties): (Vec<Tie>, Vec<Tie>) = all.iter().partition(|t| is_supply(net(t)));
        match (ties.is_empty(), left_out.is_empty()) {
            (true, true) => Err(NoTie::NotShared),
            (true, false) => Ok(found(left_out)),
            _ => {
                let left_out = left_out.iter().map(net).collect();
                // Of what is open, or of what is joined already, not of both.
                let ties = self.ties_between(part, other, &is_supply);
                Ok(Meaning { ties, left_out, is_reversed })
            }
        }
    }

    /// From each of these to the same net at the other end.
    fn ties_from(&self, from: &End, to: &End) -> Result<Vec<Tie>, NoTie> {
        let spots = |end: &End| -> Vec<(NetId, Spot)> {
            let ids = end.things.iter().flat_map(|&p| self.items_of(&[p]).into_iter().next());
            ids.map(|id| (self.net_of(id), Spot { at: self.on(id, end.at), item: Some(id) })).collect()
        };
        let (mut starts, ends) = (spots(from), spots(to));
        starts.retain(|s| s.0 != NetId::NONE);
        if starts.is_empty() {
            return Err(NoTie::NoNet);
        }
        let mut seen = std::collections::HashSet::new();
        starts.retain(|s| seen.insert(s.0));
        let tie = |&(net, from): &(NetId, Spot)| {
            if to.is_free() {
                return Some(Tie { from, to: None });
            }
            let there = ends.iter().find(|e| e.0 == net && e.1.item != from.item).map(|e| e.1);
            let there = there.or_else(|| self.pad_on(to.part?, net, to.at));
            there.filter(|t| t.item != from.item).map(|t| Tie { from, to: Some(t) })
        };
        let ties: Vec<Tie> = starts.iter().filter_map(tie).collect();
        if ties.is_empty() { Err(NoTie::NotShared) } else { Ok(ties) }
    }

    /// Where a track joins a thing: at its middle, or on a track where the line comes to it.
    fn on(&self, id: ItemId, near: Pt) -> Pt {
        let item = self.world.item(id);
        if item.is_track() { item.ends().nearest(near) } else { place_of(item) }
    }

    /// What a line from one part to another one is to connect: all that is not connected yet and
    /// has pads on both. If there is nothing left to connect, what is joined by tracks already,
    /// to lead it anew. `leave` tells what is no work for tracks, such as a ground with its areas.
    pub fn ties_between(&self, a: u32, b: u32, leave: &dyn Fn(NetId) -> bool) -> Vec<Tie> {
        let mut pads: BTreeMap<u32, [Vec<ItemId>; 2]> = BTreeMap::new();
        for id in self.world.placed().filter(|id| !id.is_hole()) {
            let item = self.world.item(id);
            let Some(Place::Pad(part, _)) = self.place(id) else { continue };
            let side = [a, b].iter().position(|&p| p == part);
            if let (Some(side), Some(net)) = (side, item.net.code().filter(|&n| n > 0))
                && item.routable
                && item.kind == Kinds::SOLID
                && !leave(NetId(net))
            {
                pads.entry(net).or_default()[side].push(id);
            }
        }
        let joints = crate::joints::Joints::new(self.layers.count());
        let at = |id: ItemId| place_of(self.world.item(id));
        let (mut open, mut joined) = (Vec::new(), Vec::new());
        for (net, [from, into]) in pads.into_iter().filter(|(_, p)| p.iter().all(|p| !p.is_empty())) {
            let net_of_all = Net::new(net);
            let is_open = from.iter().all(|&id| {
                let all = joints.whole(&self.world, ROOT, net_of_all, &[id], &[]);
                !into.iter().any(|other| all.items.contains(other))
            });
            let pairs = from.iter().flat_map(|&f| into.iter().map(move |&i| (f, i)));
            let Some((f, i)) = pairs.min_by_key(|&(f, i)| distance_sq(at(f), at(i))) else { continue };
            let spot = |id: ItemId| Spot { at: at(id), item: Some(id) };
            let tie = Tie { from: spot(f), to: Some(spot(i)) };
            if is_open {
                open.push(tie);
            } else if self.count_parts(NetId(net)) <= MOST_PARTS {
                joined.push(tie);
            }
        }
        if open.is_empty() { joined } else { open }
    }

    fn count_parts(&self, net: NetId) -> usize {
        let has = |f: &&ecad_board::Footprint| f.pads.iter().any(|p| p.net == net);
        self.checker.board.footprints.iter().filter(has).count()
    }

    /// The pad of a part that a track from here should go to. The nearest one to a point if there
    /// are several.
    pub fn pad_on(&self, part: u32, net: NetId, near: Pt) -> Option<Spot> {
        let is_it = |id: &ItemId| {
            let is_there = matches!(self.place(*id), Some(Place::Pad(f, _)) if f == part);
            is_there && !id.is_hole() && self.net_of(*id) == net && self.world.item(*id).routable
        };
        let all = self.world.placed().filter(is_it);
        let all = all.map(|id| Spot { at: place_of(self.world.item(id)), item: Some(id) });
        all.min_by_key(|s| distance_sq(s.at, near))
    }

    /// Lays tracks along a drawn line. They stay in the router, so [`Router::changes`] has them
    /// all. This takes no longer than about `patience`.
    pub fn follow_sketch(
        &mut self,
        ties: &[Tie],
        sketch: &Sketch,
        wish: &dyn Fn(NetId, Layer) -> Wish,
        patience: Duration,
    ) -> Sketched {
        self.cancel();
        let until = Instant::now() + patience;
        let mut out = Sketched::default();
        let points: Vec<Pt> = sketch.strokes.iter().flat_map(|s| s.points.iter().copied()).collect();
        let Some(guide) = Guide::new(&points, sketch.near) else { return out };
        let [first, .., last] = points[..] else { return out };
        let off = |t: &Tie| {
            let to = t.to.map_or(0, |s| distance(s.at, last));
            distance(t.from.at, first).max(to)
        };
        let ends = ties.iter().map(off).max().unwrap_or(0) + 2 * sketch.near;
        let guide = Arc::new(guide.with_ends(ends));
        self.settings.guide = Some(guide.clone());
        let mut open: Vec<Vec<Tie>> = vec![in_a_row(ties)];
        let mut left: Vec<Tie> = Vec::new();
        while let Some(group) = open.pop() {
            if group.is_empty() {
                continue;
            }
            if Instant::now() < until && self.lead_group(&group, sketch, &guide, wish) {
                out.laid.extend(group.iter().filter_map(|t| self.net_at(t)));
            } else if group.len() > 1 {
                let (a, b) = group.split_at(widest_step(&group));
                open.extend([b.to_vec(), a.to_vec()]);
            } else {
                left.extend(group);
            }
        }
        for tie in left {
            let Some(net) = self.net_at(&tie) else { continue };
            let width = wish(net, sketch.strokes[0].layer).width;
            let patience = until.saturating_duration_since(Instant::now());
            if sketch.may_change_layer && self.join_along(&tie, &guide, width, patience) {
                out.laid.push(net);
                out.changed_layer += 1;
            } else {
                out.left.push(net);
            }
        }
        self.settings.guide = None;
        out
    }

    fn net_at(&self, tie: &Tie) -> Option<NetId> {
        Some(self.net_of(self.now(tie.from)?.item?))
    }

    /// The same place, after others were pushed aside or cut there.
    fn now(&self, spot: Spot) -> Option<Spot> {
        let id = spot.item?;
        if self.world.shows(ROOT, id) {
            return Some(spot);
        }
        let net = self.world.item(id).net;
        let mut here = self.world.at_point(ROOT, spot.at).into_iter();
        let item = here.find(|&i| !i.is_hole() && self.world.item(i).net == net)?;
        Some(Spot { at: spot.at, item: Some(item) })
    }

    /// Lays all of these along the line, side by side if there are several.
    fn lead_group(
        &mut self,
        group: &[Tie],
        sketch: &Sketch,
        guide: &Guide,
        wish: &dyn Fn(NetId, Layer) -> Wish,
    ) -> bool {
        let from: Option<Vec<Spot>> = group.iter().map(|t| self.now(t.from)).collect();
        let Some(from) = from else { return false };
        let into: Vec<Option<Spot>> = group.iter().map(|t| self.now(t.to?)).collect();
        let Some(legs) = self.legs(&from, &into, sketch, guide) else { return false };
        let middle = from.len() / 2;
        let net = from[middle].item.map_or(NetId::NONE, |i| self.net_of(i));
        let layer = legs[0].layer;
        let is_pair = from.len() == 2
            && self.starts_of_pair(from[0]).is_some_and(|s| Some(s.items[1]) == from[1].item);
        let started = match from.len() {
            1 => self.start_route(from[0], layer, wish(net, layer)),
            _ if is_pair => self.start_pair(from[0], layer, wish(net, layer)),
            _ => self.start_several(&from, layer, wish(net, layer)),
        };
        // A pad on the other side would start there without a word.
        if started.is_err() || self.layer() != Some(layer) {
            self.cancel();
            return false;
        }
        for leg in &legs {
            let is_there = match leg.to {
                Some((at, next)) => {
                    self.add_via(next);
                    let is_there = self.lead_to(Spot::from(at), false);
                    self.set_wish(wish(net, next));
                    is_there && self.layer() == Some(next)
                }
                None => {
                    let end = into[middle].or(into[0]);
                    let last = sketch.strokes.last().and_then(|s| s.points.last());
                    let end = end.or(last.map(|&p| Spot::from(p))).unwrap_or_default();
                    self.lead_to(end, true) && self.is_ok()
                }
            };
            if !is_there {
                self.cancel();
                return false;
            }
        }
        self.finish(false).is_some()
    }

    /// The stretches of the way. Where the ends are on other layers than the line, it goes there
    /// with vias near them. None if the ends have no layer in common.
    fn legs(
        &self,
        from: &[Spot],
        into: &[Option<Spot>],
        sketch: &Sketch,
        guide: &Guide,
    ) -> Option<Vec<Leg>> {
        let common = |ends: &[ItemId], wanted: Layer| {
            let has = |n: i16| ends.iter().all(|&id| self.world.item(id).layers.has(n));
            let wanted = self.layers.number(wanted).filter(|&n| has(n));
            let any = || (0..self.layers.count()).find(|&n| has(n));
            wanted.or_else(any).and_then(|n| self.layers.layer(n))
        };
        let mut changes: Vec<(Pt, Layer)> = Vec::new();
        for pair in sketch.strokes.windows(2).filter(|w| w[0].layer != w[1].layer) {
            changes.push((*pair[1].points.first()?, pair[1].layer));
        }
        let mut first = sketch.strokes.first()?.layer;
        let mut last = sketch.strokes.last()?.layer;
        let starts: Vec<ItemId> = from.iter().filter_map(|s| s.item).collect();
        let ends: Vec<ItemId> = into.iter().flatten().filter_map(|s| s.item).collect();
        // Room for the vias of all, beside the pads.
        let reach = |ends: &[ItemId]| {
            let all = ends.iter().map(|&id| place_of(self.world.item(id)));
            let area = Rect::of(all);
            let wide = distance(area.min, area.max);
            (i64::from(wide) / 2 + 1_500_000).min(guide.length() / 3)
        };
        let own = common(&starts, first)?;
        if own != first {
            let at = *guide.cut(reach(&starts))[0].as_ref()?.points().last()?;
            changes.insert(0, (at, first));
            first = own;
        }
        if !ends.is_empty() {
            let own = common(&ends, last)?;
            if own != last {
                let long = guide.length() - reach(&ends);
                let at = *guide.cut(long)[0].as_ref()?.points().last()?;
                changes.push((at, own));
                last = own;
            }
        }
        let mut legs = Vec::new();
        for (at, next) in changes {
            legs.push(Leg { layer: first, to: Some((at, next)) });
            first = next;
        }
        legs.push(Leg { layer: last, to: None });
        Some(legs)
    }

    /// Joins two things along the line on any layer.
    fn join_along(&mut self, tie: &Tie, guide: &Arc<Guide>, width: Option<Nm>, patience: Duration) -> bool {
        let ends = [Some(tie.from), tie.to].map(|s| self.now(s?)?.item);
        let [Some(from), Some(to)] = ends else { return false };
        self.start_carry(&[], &[]);
        let net = self.world.item(from).net;
        let near = place_of(self.world.item(from));
        let gap = crate::carry::Missing { net, near, ends: [from, to].map(Anchor::Thing), width };
        let Action::Carry(carry) = &mut self.action else { return false };
        carry.join(&mut self.world, &[gap], Some(guide.clone()), patience);
        let is_joined = carry.open().is_empty();
        if is_joined {
            self.finish(false);
        } else {
            self.cancel();
        }
        is_joined
    }

}

/// Side by side, as they lie at their starts.
fn in_a_row(ties: &[Tie]) -> Vec<Tie> {
    let mut out = ties.to_vec();
    let area = Rect::of(ties.iter().map(|t| t.from.at));
    let is_level = area.max.x - area.min.x > area.max.y - area.min.y;
    out.sort_by_key(|t| if is_level { (t.from.at.x, t.from.at.y) } else { (t.from.at.y, t.from.at.x) });
    out
}

/// Where a row is best parted: where two are clearly further from each other than the others, or
/// else in the middle.
fn widest_step(row: &[Tie]) -> usize {
    let steps: Vec<Nm> = row.windows(2).map(|w| distance(w[0].from.at, w[1].from.at)).collect();
    let middle = row.len() / 2;
    let mut sorted = steps.clone();
    sorted.sort_unstable();
    let usual = sorted.get(sorted.len() / 2).copied().unwrap_or(0);
    let widest = steps.iter().enumerate().max_by_key(|(i, s)| (**s, usize::MAX - i.abs_diff(middle)));
    widest.filter(|(_, s)| **s > usual * 3 / 2).map_or(middle, |(i, _)| i + 1)
}

