//! What is there already where a copy goes, and what has to go for it.

use crate::lay::{Motion, Nets};
use crate::take::{self, Layout, is_copper_area};
use crate::wiring::{Circuit, Wiring};
use ecad_board::{Board, Layer, NetId, Track, Via};
use ecad_connect::{Groups, Network};
use ecad_geom::{MM, Nm, Pt, Rect, pt};
use ecad_poly::{Segment, ring_contains};
use ecad_rules::Item;
use ecad_sexpr::NodeId;
use ecad_shape::item::{Outlines, drawing, ring_of};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Two things this near to each other are in the same place.
const SAME: f64 = 2_000.0;
/// The same for drawings and words, which people push about a little.
const ALIKE: f64 = 50_000.0;
/// Size of the squares by which things are looked up.
const SQUARE: Nm = MM / 5;

fn is_near(a: Pt, b: Pt) -> bool {
    a.distance(b) < SAME
}

/// Tracks and vias of a board by where they are.
pub(crate) struct Known<'b> {
    board: &'b Board,
    vias: HashMap<(i32, i32), Vec<&'b Via>>,
    ends: HashMap<(i32, i32), Vec<&'b Track>>,
    /// Straight tracks by their layer and net.
    tracks: HashMap<(Layer, NetId), Vec<&'b Track>>,
}

fn square(p: Pt) -> (i32, i32) {
    (p.x.div_euclid(SQUARE), p.y.div_euclid(SQUARE))
}

fn around(p: Pt) -> impl Iterator<Item = (i32, i32)> {
    let (x, y) = square(p);
    (-1..=1).flat_map(move |dx| (-1..=1).map(move |dy| (x + dx, y + dy)))
}

impl<'b> Known<'b> {
    pub fn new(board: &'b Board) -> Known<'b> {
        let mut out = Known { board, vias: HashMap::new(), ends: HashMap::new(), tracks: HashMap::new() };
        board.vias.iter().for_each(|v| out.vias.entry(square(v.position)).or_default().push(v));
        for t in &board.tracks {
            out.ends.entry(square(t.start)).or_default().push(t);
            if square(t.end) != square(t.start) {
                out.ends.entry(square(t.end)).or_default().push(t);
            }
            if t.mid.is_none() {
                out.tracks.entry((t.layer, t.net)).or_default().push(t);
            }
        }
        out
    }

    fn via(&self, v: &Via, at: Pt, layers: (Layer, Layer), net: NetId) -> Option<NodeId> {
        let mut near = around(at).filter_map(|s| self.vias.get(&s)).flatten();
        let is_same = |o: &&&Via| {
            let ends = (o.top, o.bottom);
            o.net == net && is_near(o.position, at) && o.drill == v.drill && o.largest_size() == v.largest_size()
                && (ends == layers || ends == (layers.1, layers.0))
        };
        near.find(is_same).map(|o| o.node)
    }

    /// The track with these ends. A cut one may also be a piece of another track, which gives its node all the same.
    fn track(&self, t: &Track, (a, b): (Pt, Pt), mid: Option<Pt>, layer: Layer, net: NetId, is_cut: bool) -> Option<NodeId> {
        let mut near = around(a).filter_map(|s| self.ends.get(&s)).flatten();
        let is_same = |o: &&&Track| {
            let ends = is_near(o.start, a) && is_near(o.end, b) || is_near(o.start, b) && is_near(o.end, a);
            let mids = match (o.mid, mid) {
                (Some(p), Some(q)) => is_near(p, q),
                (None, None) => true,
                _ => false,
            };
            o.net == net && o.layer == layer && o.width == t.width && ends && mids
        };
        if let Some(found) = near.find(is_same) {
            return Some(found.node);
        }
        let covers = |o: &&&Track| {
            let line = Segment { a: o.start, b: o.end };
            o.width == t.width && line.distance_to(a) <= SAME as Nm && line.distance_to(b) <= SAME as Nm
        };
        self.tracks.get(&(layer, net)).filter(|_| is_cut)?.iter().find(covers).map(|o| o.node)
    }

    /// Tracks and vias among these that others are exactly like. One of each stays.
    fn doubles(&self, new: &HashSet<NodeId>) -> Vec<NodeId> {
        let mut out: HashSet<NodeId> = HashSet::new();
        for v in self.board.vias.iter().filter(|v| new.contains(&v.node)) {
            let near = around(v.position).filter_map(|s| self.vias.get(&s)).flatten();
            let mut same = near.filter(|o| o.node != v.node && o.net == v.net && is_near(o.position, v.position) && o.layers() == v.layers());
            if same.any(|o| !out.contains(&o.node)) {
                out.insert(v.node);
            }
        }
        for t in self.board.tracks.iter().filter(|t| t.mid.is_none() && new.contains(&t.node)) {
            let near = around(t.start).filter_map(|s| self.ends.get(&s)).flatten();
            let is_same = |o: &&&Track| {
                let ends = is_near(o.start, t.start) && is_near(o.end, t.end) || is_near(o.start, t.end) && is_near(o.end, t.start);
                o.node != t.node && o.net == t.net && o.layer == t.layer && o.mid.is_none() && ends && o.width >= t.width
            };
            if near.filter(is_same).any(|o| !out.contains(&o.node)) {
                out.insert(t.node);
            }
        }
        out.into_iter().collect()
    }
}

/// What a copy finds where it goes.
#[derive(Default)]
pub(crate) struct Old {
    /// Things of the finished circuit that the copy has already, exactly there.
    pub there: HashSet<NodeId>,
    /// The same as things of the copy.
    pub stays: HashSet<NodeId>,
    /// What has to go.
    pub gone: HashSet<NodeId>,
    /// What may stay if it leads somewhere. That shows only when the copy is laid.
    pub doubtful: HashSet<NodeId>,
}

/// The way from the finished circuit to a copy that is laid out like it, wherever that is.
fn now(from: &Board, layout: &Layout, to: &Board, copy: &Circuit) -> Option<Motion> {
    let (f, t) = layout.parts.iter().zip(&copy.parts).find_map(|(&p, t)| Some((p, (*t)?)))?;
    let motion = Motion::between(&from.footprints[f], &to.footprints[t]);
    crate::room::is_alike(from, layout, to, copy).then_some(motion)
}

/// Where something drawn is, to know it again.
fn middle(board: &Board, node: NodeId) -> Option<Pt> {
    if let Some(t) = board.texts.iter().find(|t| t.node == node) {
        return Some(t.position);
    }
    let bounds = if let Some(s) = board.shapes.iter().find(|s| s.node == node) {
        drawing(&s.geometry, 0, false, take::MAX_ERROR).iter().fold(Rect::EMPTY, |r, s| r.union(s.bounds()))
    } else if let Some(z) = board.zones.iter().find(|z| z.node == node) {
        z.outline.first()?.bounds()
    } else if let Some(b) = board.barcodes.iter().find(|b| b.text.node == node) {
        return Some(b.position);
    } else {
        Rect::of(board.text_boxes.iter().find(|t| t.text.node == node)?.corners)
    };
    Some(pt(bounds.min.x / 2 + bounds.max.x / 2, bounds.min.y / 2 + bounds.max.y / 2))
}

/// Drawings and words of copper in a copy that lies like the finished circuit. They are laid anew.
pub(crate) fn own_drawings(from: &Board, layout: &Layout, to: &Board, copy: &Circuit) -> Vec<NodeId> {
    let all = to.shapes.iter().filter(|s| s.layers.iter().any(Layer::is_copper)).map(|s| s.node);
    let all = all.chain(to.texts.iter().filter(|t| t.layer.is_copper()).map(|t| t.node));
    let words = to.text_boxes.iter().map(|t| &t.text).chain(to.barcodes.iter().map(|b| &b.text));
    let all: Vec<NodeId> = all.chain(words.filter(|t| t.layer.is_copper()).map(|t| t.node)).collect();
    let Some(now) = Some(()).filter(|_| !all.is_empty()).and_then(|_| now(from, layout, to, copy)) else { return Vec::new() };
    let places: Vec<Pt> = layout.prints.iter().filter_map(|&n| middle(from, n)).map(|p| now.point(p)).collect();
    all.into_iter().filter(|&n| middle(to, n).is_some_and(|p| places.iter().any(|q| p.distance(*q) < ALIKE))).collect()
}

/// Tracks and vias that a copy has now, whichever way it is laid out.
pub(crate) fn own_copper(network: &Network, copy: &Circuit) -> HashSet<NodeId> {
    let board = network.contacts.outlines.board;
    let parts: Vec<usize> = copy.all().collect();
    let inner = take::inner_nets(board, &parts);
    let mut out: HashSet<NodeId> = hanging(network, &parts).into_iter().collect();
    out.extend(board.tracks.iter().filter(|t| inner.contains(&t.net)).map(|t| t.node));
    out.extend(board.vias.iter().filter(|v| inner.contains(&v.net)).map(|v| v.node));
    out
}

/// Looks what there is for a copy that is laid by this motion. `nets` has the net there for each thing of copper.
pub(crate) fn look(from: &Wiring, layout: &Layout, nets: &Nets, network: &Network, known: &Known, copy: &Circuit, motion: &Motion) -> Old {
    let to = network.contacts.outlines.board;
    let mut out = Old::default();
    let layer = |l: Layer| if motion.is_flipped { to.opposite(l) } else { l };
    let tracks: HashMap<NodeId, &Track> = from.board.tracks.iter().map(|t| (t.node, t)).collect();
    let vias: HashMap<NodeId, &Via> = from.board.vias.iter().map(|v| (v.node, v)).collect();
    for c in layout.runs.iter().flat_map(|r| &r.copper) {
        let Some(&net) = nets.of.get(&c.node) else { continue };
        let found = if let Some(v) = vias.get(&c.node) {
            known.via(v, motion.point(v.position), (layer(v.top), layer(v.bottom)), net)
        } else if let Some(t) = tracks.get(&c.node) {
            let (a, b) = c.cut.unwrap_or((t.start, t.end));
            known.track(t, (motion.point(a), motion.point(b)), t.mid.map(|m| motion.point(m)), layer(t.layer), net, c.cut.is_some())
        } else {
            None
        };
        if let Some(found) = found {
            out.stays.insert(found);
            out.there.insert(c.node);
        }
    }
    // Drawings, words and areas are laid anew, so that they are changed as those of the finished one were.
    let now = now(from.board, layout, to, copy);
    let drawn: Vec<Pt> = layout.prints.iter().chain(layout.areas.iter().map(|a| &a.0)).filter_map(|&n| middle(from.board, n)).collect();
    let places: Vec<Pt> = [Some(*motion), now.filter(|n| n != motion)].into_iter().flatten().flat_map(|m| drawn.iter().map(move |&p| m.point(p))).collect();
    let parts: Vec<usize> = copy.all().collect();
    let own = Layout::of(network, &parts);
    let is_same_board = std::ptr::eq(from.board, to);
    let finished: HashSet<NodeId> = if is_same_board { layout.nodes().collect() } else { HashSet::new() };
    let all = own.prints.iter().copied().chain(own.areas.iter().map(|a| a.0));
    out.gone.extend(all.filter(|&n| middle(to, n).is_some_and(|p| places.iter().any(|q| p.distance(*q) < ALIKE))));
    // Copper within the circuit is laid anew. What leads out of it may be of use.
    let inner = take::inner_nets(to, &parts);
    let copper = to.tracks.iter().map(|t| (t.node, t.net)).chain(to.vias.iter().map(|v| (v.node, v.net)));
    for (node, net) in copper.filter(|c| inner.contains(&c.1)) {
        if nets.blocked.contains(&net) { out.doubtful.insert(node) } else { out.gone.insert(node) };
    }
    out.gone.extend(to.zones.iter().filter(|z| z.net != NetId::NONE && inner.contains(&z.net) && z.teardrop.is_none()).map(|z| z.node));
    let runs = own.runs.iter().filter(|r| !inner.contains(&r.net) && (now.is_some() || !r.pads.is_empty()));
    out.doubtful.extend(runs.flat_map(|r| &r.copper).filter(|c| c.cut.is_none()).map(|c| c.node));
    let is_moving = |(&p, t): (&usize, &Option<usize>)| t.filter(|&t| !motion.fits(&from.board.footprints[p], &to.footprints[t]));
    let moving: Vec<usize> = layout.parts.iter().zip(&copy.parts).filter_map(is_moving).collect();
    out.gone.extend(hanging(network, &moving));
    out.gone.retain(|n| !finished.contains(n));
    out.doubtful.retain(|n| !finished.contains(n));
    out
}

/// The areas of copper, filled or not, in which something of their net is joined to them.
struct Planes<'b> {
    board: &'b Board,
    by_net: HashMap<NetId, Vec<(usize, Vec<Pt>)>>,
}

impl<'b> Planes<'b> {
    fn new(board: &'b Board) -> Planes<'b> {
        let mut by_net: HashMap<NetId, Vec<(usize, Vec<Pt>)>> = HashMap::new();
        for (i, z) in board.zones.iter().enumerate().filter(|(_, z)| is_copper_area(z) && z.net != NetId::NONE) {
            if let Some(o) = z.outline.first() {
                by_net.entry(z.net).or_default().push((i, ring_of(o)));
            }
        }
        Planes { board, by_net }
    }

    fn of(&self, item: Item) -> Vec<usize> {
        let (net, layers, places) = match item {
            Item::Via(v) => (v.net, v.layers(), vec![v.position]),
            Item::Track(t) => (t.net, [t.layer].into_iter().collect(), vec![t.start, t.end]),
            Item::Pad(_, p) => (p.net, p.layers, vec![p.position]),
            _ => return Vec::new(),
        };
        let Some(all) = self.by_net.get(&net) else { return Vec::new() };
        let is_in = |(z, ring): &&(usize, Vec<Pt>)| !(self.board.zones[*z].layers & layers).is_empty() && places.iter().any(|&p| ring_contains(ring, p));
        all.iter().filter(is_in).map(|(z, _)| *z).collect()
    }
}

/// Tracks and vias that are of no use any more once these parts are gone from where they stand.
pub fn hanging(network: &Network, parts: &[usize]) -> Vec<NodeId> {
    let board = network.contacts.outlines.board;
    let nodes: HashSet<NodeId> = parts.iter().map(|&p| board.footprints[p].node).collect();
    let is_own = |(_, c): &(usize, &ecad_connect::Conductor)| matches!(c.item, Item::Pad(f, _) if nodes.contains(&f.node));
    let gone = network.contacts.items.iter().enumerate().filter(is_own).map(|(i, _)| i as u32).collect();
    loose_without(network, &Planes::new(board), &gone, &HashSet::new())
}

/// Those of these tracks and vias that lead nowhere. A layout that is cut out of its board has such ends where it
/// went on, and whoever connects it may begin somewhere else.
pub fn loose_ends(board: &Board, own: &HashSet<NodeId>) -> Vec<NodeId> {
    let outlines = Outlines::without_rules(board, take::MAX_ERROR);
    let network = Network::new(&outlines);
    let planes = Planes::new(board);
    let items = &network.contacts.items;
    let is_own = |c: &ecad_connect::Conductor| c.item.node().is_some_and(|n| own.contains(&n));
    let ends = (0..items.len() as u32).filter(|&i| is_own(&items[i as usize])).collect();
    // Others stay in any case, and what lies in an area of its net leads there.
    let is_kept = |c: &&ecad_connect::Conductor| !is_own(c) || matches!(c.item, Item::Track(_)) && !planes.of(c.item).is_empty();
    let keep = items.iter().filter(is_kept).filter_map(|c| c.item.node()).collect();
    loose(&network, &planes, &HashSet::new(), ends, &keep)
}

/// Tracks and vias that hang on nothing but one thing when these items are gone.
fn loose_without(network: &Network, planes: &Planes, without: &HashSet<u32>, keep: &HashSet<NodeId>) -> Vec<NodeId> {
    let items = &network.contacts.items;
    let near = |i: u32| {
        let net = items[i as usize].net;
        network.contacts.links[i as usize].iter().copied().filter(move |&j| items[j as usize].net == net)
    };
    let mut left: Vec<u32> = without.iter().flat_map(|&i| near(i)).collect();
    left.sort_unstable();
    loose(network, planes, without, left, keep)
}

/// Those of a new copy that lead to parts which it does not have.
fn to_nothing(network: &Network, planes: &Planes, copy: &HashSet<NodeId>, gone: &HashSet<u32>) -> Vec<NodeId> {
    let items = &network.contacts.items;
    let is_own = |n: NodeId| copy.contains(&n);
    let own = (0..items.len() as u32).filter(|&i| items[i as usize].item.node().is_some_and(is_own)).collect();
    let others = items.iter().filter_map(|c| c.item.node()).filter(|n| !copy.contains(n)).collect();
    loose(network, planes, gone, own, &others)
}

/// The same, but it is only asked for some, and for what hangs on those that go.
fn loose(network: &Network, planes: &Planes, without: &HashSet<u32>, mut left: Vec<u32>, keep: &HashSet<NodeId>) -> Vec<NodeId> {
    let items = &network.contacts.items;
    let mut gone = without.clone();
    let near = |i: u32, gone: &HashSet<u32>| -> Vec<u32> {
        let net = items[i as usize].net;
        let links = network.contacts.links[i as usize].iter().copied();
        links.filter(|&j| items[j as usize].net == net && !gone.contains(&j)).collect()
    };
    while let Some(i) = left.pop() {
        if gone.contains(&i) {
            continue;
        }
        let item = items[i as usize].item;
        let is_locked = match item {
            Item::Track(t) => t.locked,
            Item::Via(v) => v.locked,
            _ => true,
        };
        if is_locked || item.node().is_some_and(|n| keep.contains(&n)) {
            continue;
        }
        let others = near(i, &gone);
        // A via also holds on to a plane.
        let held = others.len() + if matches!(item, Item::Via(_)) { planes.of(item).len().min(1) } else { 0 };
        if held < 2 {
            gone.insert(i);
            left.extend(others);
        }
    }
    let mut out: Vec<NodeId> = gone.difference(without).filter_map(|&i| items[i as usize].item.node()).collect();
    out.sort_unstable();
    out
}

/// What else can go after copies are laid: old tracks that join nothing that is not joined without them, things
/// that are there twice, and what hangs loose because of it. `gone` is what goes in any case. `lacking` is what was laid
/// for copies without some of the parts.
pub(crate) fn rest(board: &Board, network: &Network, new: &HashSet<NodeId>, doubtful: &HashSet<NodeId>, gone: &[NodeId], lacking: &HashSet<NodeId>) -> Vec<NodeId> {
    let items = &network.contacts.items;
    let planes = Planes::new(board);
    let mut out: BTreeSet<NodeId> = gone.iter().copied().chain(Known::new(board).doubles(new)).collect();
    let place: HashMap<NodeId, u32> = items.iter().enumerate().filter_map(|(i, c)| Some((c.item.node()?, i as u32))).collect();
    let is_there = |i: u32, out: &BTreeSet<NodeId>| items[i as usize].item.node().is_none_or(|n| !out.contains(&n));
    let maybe: BTreeSet<u32> = doubtful.iter().filter_map(|n| place.get(n).copied()).filter(|&i| is_there(i, &out)).collect();
    // Everything else on these nets, by what is joined.
    let nets: HashSet<NetId> = maybe.iter().map(|&i| items[i as usize].net).collect();
    let first = items.len();
    let mut groups = Groups::new(first + board.zones.len());
    let same = |i: u32| {
        let net = items[i as usize].net;
        network.contacts.links[i as usize].iter().copied().filter(move |&j| items[j as usize].net == net)
    };
    for i in (0..first as u32).filter(|i| nets.contains(&items[*i as usize].net) && !maybe.contains(i) && is_there(*i, &out)) {
        same(i).filter(|j| !maybe.contains(j) && is_there(*j, &out)).for_each(|j| groups.join(i as usize, j as usize));
        planes.of(items[i as usize].item).into_iter().for_each(|z| groups.join(i as usize, first + z));
    }
    let mut seen: HashSet<u32> = HashSet::new();
    for &start in &maybe {
        if !seen.insert(start) {
            continue;
        }
        let (mut all, mut left) = (vec![start], vec![start]);
        while let Some(i) = left.pop() {
            for j in same(i).filter(|j| maybe.contains(j)) {
                if seen.insert(j) {
                    all.push(j);
                    left.push(j);
                }
            }
        }
        // What each of them touches of the others, and which of them touch.
        let slot: HashMap<u32, usize> = all.iter().enumerate().map(|(k, &i)| (i, k)).collect();
        let mut ends: Vec<Vec<usize>> = Vec::new();
        for &i in &all {
            let copper = same(i).filter(|j| !maybe.contains(j) && is_there(*j, &out)).map(|j| j as usize);
            let copper: Vec<usize> = copper.chain(planes.of(items[i as usize].item).into_iter().map(|z| first + z)).collect();
            ends.push(copper.into_iter().map(|j| groups.of(j)).collect());
        }
        let outside: BTreeSet<usize> = ends.iter().flatten().copied().collect();
        let outside: HashMap<usize, usize> = outside.into_iter().enumerate().map(|(k, g)| (g, all.len() + k)).collect();
        let parted = |is_in: &[bool]| {
            let mut own = Groups::new(all.len() + outside.len());
            for (k, &i) in all.iter().enumerate().filter(|(k, _)| is_in[*k]) {
                ends[k].iter().for_each(|g| own.join(k, outside[g]));
                same(i).filter_map(|j| slot.get(&j)).filter(|&&j| is_in[j]).for_each(|&j| own.join(k, j));
            }
            (all.len()..all.len() + outside.len()).map(|g| own.of(g)).collect::<HashSet<_>>().len()
        };
        let mut is_in = vec![true; all.len()];
        let whole = parted(&is_in);
        if whole == outside.len() {
            is_in.fill(false);
        }
        for k in 0..all.len() {
            if is_in[k] {
                is_in[k] = false;
                is_in[k] = parted(&is_in) != whole;
            }
        }
        out.extend(all.iter().zip(&is_in).filter(|(_, is_in)| !**is_in).filter_map(|(&i, _)| items[i as usize].item.node()));
    }
    let without: HashSet<u32> = out.iter().filter_map(|n| place.get(n).copied()).collect();
    out.extend(loose_without(network, &planes, &without, new));
    if !lacking.is_empty() {
        let without: HashSet<u32> = out.iter().filter_map(|n| place.get(n).copied()).collect();
        out.extend(to_nothing(network, &planes, lacking, &without));
    }
    out.into_iter().collect()
}
