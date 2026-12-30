//! What belongs to the layout of a circuit: its tracks and vias, the areas of copper that lie inside it, and
//! what is drawn and written between its parts.
//!
//! A net that stays inside the circuit goes along whole. Of one that leaves it, such as a supply, only what joins
//! the circuit's own pads goes along, and tracks are cut where they lead away.

use ecad_board::{Board, Footprint, Layer, NetId, Zone};
use ecad_connect::Network;
use ecad_geom::{MM, Nm, Pt, Rect, pt};
use ecad_poly::{Corners, PolySet, Segment, ring_contains};
use ecad_rules::Item;
use ecad_sexpr::NodeId;
use ecad_shape::Shape;
use ecad_shape::closed::{close, courtyard};
use ecad_shape::item::{drawing, pad_copper, ring_of};
use std::collections::{HashMap, HashSet, VecDeque};

pub(crate) const MAX_ERROR: Nm = 5_000;
/// How far outside its parts a circuit has tracks and vias of its own, such as the way down to a plane.
const REACH: Nm = 3 * MM;
/// How far its areas of copper may stand out.
const RIM: Nm = MM;
/// A cut track shorter than this is of no use.
const SHORTEST: f64 = 1_000.0;

/// Something of copper, and what is left of it if it is a track that is cut.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Copper {
    pub node: NodeId,
    pub cut: Option<(Pt, Pt)>,
}

/// Copper that hangs together, and the pads that it joins.
#[derive(Clone, PartialEq, Debug)]
pub struct Run {
    pub net: NetId,
    pub copper: Vec<Copper>,
    /// Each as a place in the list of the circuit's parts, and one in that part's list of pads.
    pub pads: Vec<(usize, usize)>,
}

/// The finished layout of a circuit.
#[derive(Clone, Debug)]
pub struct Layout {
    /// Places of its parts in the board's list.
    pub parts: Vec<usize>,
    pub runs: Vec<Run>,
    /// Areas of copper and where copper is forbidden, with the pads on their net that lie in them.
    pub areas: Vec<(NodeId, NetId, Vec<(usize, usize)>)>,
    /// Drawings and words between its parts, and holes that are cut into the board there.
    pub prints: Vec<NodeId>,
    /// Around its parts.
    pub hull: PolySet,
    /// How many connections between its own parts are still open.
    pub open: usize,
}

/// The room that a part takes on the front and on the back: its courtyard, or else its pads and its body.
pub(crate) fn room(f: &Footprint) -> [PolySet; 2] {
    let mut out = [Layer::F_COURTYARD, Layer::B_COURTYARD].map(|l| {
        let found = courtyard(f, l);
        if found.is_good { found.area } else { PolySet::default() }
    });
    if out.iter().all(PolySet::is_empty) {
        let mut boxes = [Rect::EMPTY; 2];
        for (side, layer) in [Layer::F_CU, Layer::B_CU].into_iter().enumerate() {
            for p in f.pads.iter().filter(|p| p.layers.contains(layer)) {
                boxes[side] = pad_copper(p, p.stack.on(layer), MAX_ERROR).iter().fold(boxes[side], |a, s| a.union(s.bounds()));
            }
        }
        let own = usize::from(f.side == Layer::B_CU);
        for s in f.shapes.iter().filter(|s| [Layer::F_FAB, Layer::B_FAB].iter().any(|&l| s.layers.contains(l))) {
            boxes[own] = drawing(&s.geometry, 0, false, MAX_ERROR).iter().fold(boxes[own], |a, s| a.union(s.bounds()));
        }
        out = boxes.map(|b| if b.is_empty() { PolySet::default() } else { rectangle(b) });
    }
    out
}

pub(crate) fn rectangle(r: Rect) -> PolySet {
    vec![r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)].into()
}

fn grown(p: &PolySet, by: Nm) -> PolySet {
    let mut out = p.clone();
    out.inflate(by, Corners::RoundAll, MAX_ERROR);
    out
}

/// Whether all of something lies in an area without holes.
fn is_in(area: &PolySet, shape: &Shape) -> bool {
    match shape {
        Shape::Track { line, .. } => area.contains(line.a) && area.contains(line.b),
        Shape::Circle { center, .. } => area.contains(*center),
        Shape::Polygon(ring) => ring.iter().all(|&p| area.contains(p)),
        Shape::Group(all) => all.iter().all(|s| is_in(area, s)),
        _ => {
            let r = shape.bounds();
            !r.is_empty() && [r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)].iter().all(|&p| area.contains(p))
        }
    }
}

/// Copper that may go along, while it is found out how much of it does.
struct Finder<'n, 'a> {
    network: &'n Network<'a>,
    board: &'a Board,
    /// For each pad of the circuit, its place in it.
    own: HashMap<u32, (usize, usize)>,
    /// What goes along, with the ends of straight tracks.
    kept: HashMap<u32, Option<Segment>>,
}

impl<'n, 'a> Finder<'n, 'a> {
    fn item(&self, i: u32) -> Item<'a> {
        self.network.contacts.items[i as usize].item
    }

    fn net(&self, i: u32) -> NetId {
        self.network.contacts.items[i as usize].net
    }

    /// What touches this and is still there.
    fn near(&self, i: u32) -> impl Iterator<Item = u32> + '_ {
        let net = self.net(i);
        let links = self.network.contacts.links[i as usize].iter().copied();
        links.filter(move |j| self.net(*j) == net && (self.own.contains_key(j) || self.kept.contains_key(j)))
    }

    /// Whether a point lies on the copper of something, as it is now.
    fn holds(&self, j: u32, p: Pt) -> bool {
        if let (Some(Some(line)), Item::Track(t)) = (self.kept.get(&j), self.item(j)) {
            return line.distance_to(p) <= t.width / 2;
        }
        let point = Shape::Circle { center: p, radius: 0 };
        let item = self.item(j);
        let outlines = self.network.contacts.outlines;
        item.layers(self.board).iter().filter(|l| l.is_copper()).any(|l| outlines.shape_with(item, l, true).touches(&point, 0))
    }

    /// Where a straight track is joined to something else, as parts of its length.
    fn joints(&self, line: &Segment, width: Nm, j: u32) -> Vec<f64> {
        let mut out = Vec::new();
        for (at, p) in [(0.0, line.a), (1.0, line.b)] {
            if self.holds(j, p) {
                out.push(at);
            }
        }
        let points = match (self.item(j), self.kept.get(&j)) {
            (Item::Track(_), Some(Some(other))) => vec![other.a, other.b],
            (Item::Track(t), _) => vec![t.start, t.end],
            (Item::Via(v), _) => vec![v.position],
            (Item::Pad(_, p), _) if out.is_empty() => vec![p.position],
            _ => Vec::new(),
        };
        let near = points.into_iter().filter(|&p| line.distance_to(p) <= width / 2);
        out.extend(near.map(|p| along(line, p)));
        if out.is_empty()
            && let (Item::Track(_), Some(Some(other))) = (self.item(j), self.kept.get(&j))
            && let Some(p) = ecad_shape::crossing(line, other)
        {
            out.push(along(line, p));
        }
        if out.is_empty() && self.own.contains_key(&j) {
            // It only grazes the pad.
            let Item::Pad(_, p) = self.item(j) else { return out };
            out.push(along(line, p.position));
        }
        out
    }

    /// Cuts tracks back to where something holds them, until nothing hangs loose any more.
    fn trim(&mut self, all: impl Iterator<Item = u32>, hull: &PolySet) {
        let mut left: VecDeque<u32> = all.collect();
        let mut waits: HashSet<u32> = left.iter().copied().collect();
        while let Some(i) = left.pop_front() {
            waits.remove(&i);
            let Some(now) = self.kept.get(&i).copied() else { continue };
            let near: Vec<u32> = self.near(i).collect();
            let new = match (self.item(i), now) {
                (Item::Track(t), Some(line)) => {
                    let mut at: Vec<f64> = near.iter().flat_map(|&j| self.joints(&line, t.width, j)).collect();
                    for (part, p) in [(0.0, line.a), (1.0, line.b)] {
                        if self.is_poured(i, p) {
                            at.push(part);
                        }
                    }
                    let (from, to) = at.iter().fold((f64::MAX, f64::MIN), |s, &a| (s.0.min(a), s.1.max(a)));
                    let length = line.a.distance(line.b);
                    match (to - from) * length < SHORTEST {
                        true => None,
                        false => Some(Some(Segment { a: at_part(&line, from), b: at_part(&line, to) })),
                    }
                }
                (Item::Track(t), None) => {
                    let is_held = |p: Pt| near.iter().any(|&j| self.holds(j, p)) || self.is_poured(i, p);
                    (is_held(t.start) && is_held(t.end)).then_some(None)
                }
                (Item::Via(v), _) => {
                    let is_use = near.len() > 1 || is_in_plane(self.board, v.net, v.layers(), v.position) || hull.contains(v.position);
                    (!near.is_empty() && is_use).then_some(None)
                }
                _ => (!near.is_empty()).then_some(None),
            };
            if new == Some(now) {
                continue;
            }
            match new {
                Some(new) => _ = self.kept.insert(i, new),
                None => _ = self.kept.remove(&i),
            }
            for j in near.into_iter().chain([i]).filter(|j| self.kept.contains_key(j)) {
                if waits.insert(j) {
                    left.push_back(j);
                }
            }
        }
    }

    /// Whether the copper of an area on the same net holds the end of a track.
    fn is_poured(&self, i: u32, p: Pt) -> bool {
        let point = Shape::Circle { center: p, radius: 0 };
        self.network.around[i as usize].iter().any(|&a| {
            let piece = &self.network.pieces[a as usize];
            piece.net == self.net(i) && piece.copper.touches(&point, 0)
        })
    }
}

fn along(line: &Segment, p: Pt) -> f64 {
    let (d, v) = ((line.b - line.a).vec(), (p - line.a).vec());
    let square = d.dot(d);
    if square == 0.0 { 0.0 } else { (d.dot(v) / square).clamp(0.0, 1.0) }
}

fn at_part(line: &Segment, part: f64) -> Pt {
    if part <= 0.0 {
        line.a
    } else if part >= 1.0 {
        line.b
    } else {
        (line.a.vec() + (line.b - line.a).vec().scaled(part)).round()
    }
}

fn is_copper_area(z: &Zone) -> bool {
    z.keepout.is_none() && z.teardrop.is_none()
}

/// Whether a via of this net ends in an area of copper, filled or not.
fn is_in_plane(board: &Board, net: NetId, layers: ecad_board::LayerSet, at: Pt) -> bool {
    let is_one = |z: &&Zone| is_copper_area(z) && z.net == net && !(z.layers & layers).is_empty();
    board.zones.iter().filter(is_one).any(|z| z.outline.first().is_some_and(|o| ring_contains(&ring_of(o), at)))
}

/// The nets on which there are only pads of these parts.
pub(crate) fn inner_nets(board: &Board, parts: &[usize]) -> HashSet<NetId> {
    let own: HashSet<usize> = parts.iter().copied().collect();
    let nets = |is_own: bool| {
        let all = board.footprints.iter().enumerate().filter(move |(i, _)| own.contains(i) == is_own);
        all.flat_map(|(_, f)| f.pads.iter().map(|p| p.net)).filter(|n| *n != NetId::NONE).collect::<HashSet<_>>()
    };
    &nets.clone()(true) - &nets(false)
}

impl Layout {
    pub fn of(network: &Network, parts: &[usize]) -> Layout {
        let board = network.contacts.outlines.board;
        let items = &network.contacts.items;
        let slot: HashMap<NodeId, usize> = parts.iter().enumerate().map(|(s, &p)| (board.footprints[p].node, s)).collect();
        let mut own = HashMap::new();
        for (i, c) in items.iter().enumerate() {
            if let Item::Pad(f, p) = c.item
                && let Some(&s) = slot.get(&f.node)
                && let Some(k) = f.pads.iter().position(|q| q.node == p.node)
            {
                own.insert(i as u32, (s, k));
            }
        }
        let mut hull = PolySet::default();
        for &p in parts {
            room(&board.footprints[p]).into_iter().for_each(|r| hull.append(r));
        }
        let hull = hull.hull();
        let (reach, rim) = (grown(&hull, REACH), grown(&hull, RIM));
        let nets: HashSet<NetId> = own.keys().map(|&i| items[i as usize].net).filter(|n| *n != NetId::NONE).collect();
        let inner = inner_nets(board, parts);
        let outlines = network.contacts.outlines;
        let lies_in = |area: &PolySet, item: Item| {
            let layers = item.layers(board);
            layers.iter().filter(|l| l.is_copper()).all(|l| is_in(area, &outlines.shape_with(item, l, true)))
        };
        let may_go = |i: &u32| {
            let c = &items[*i as usize];
            let is_copper = matches!(c.item, Item::Track(_) | Item::Via(_) | Item::Shape(None, _));
            is_copper && nets.contains(&c.net) && (inner.contains(&c.net) || lies_in(&reach, c.item))
        };
        let candidates: HashSet<u32> = (0..items.len() as u32).filter(may_go).collect();
        // From the circuit's pads on, but not through those of others.
        let mut kept: HashMap<u32, Option<Segment>> = HashMap::new();
        let line = |i: u32| match items[i as usize].item {
            Item::Track(t) if t.mid.is_none() => Some(Segment { a: t.start, b: t.end }),
            _ => None,
        };
        let mut left: Vec<u32> = own.keys().copied().collect();
        while let Some(i) = left.pop() {
            for &j in &network.contacts.links[i as usize] {
                let is_same = items[j as usize].net == items[i as usize].net;
                if is_same && candidates.contains(&j) && !kept.contains_key(&j) {
                    kept.insert(j, line(j));
                    left.push(j);
                }
            }
        }
        for &i in candidates.iter().filter(|i| inner.contains(&items[**i as usize].net)) {
            kept.entry(i).or_insert(line(i));
        }
        let mut finder = Finder { network, board, own, kept };
        let mut outer: Vec<u32> = finder.kept.keys().copied().filter(|i| !inner.contains(&items[*i as usize].net)).collect();
        outer.sort_unstable();
        finder.trim(outer.into_iter(), &hull);
        // Vias that only join areas of copper, as people put them around a circuit.
        for &i in &candidates {
            if let Item::Via(v) = items[i as usize].item
                && !finder.kept.contains_key(&i)
                && hull.contains(v.position)
                && network.contacts.links[i as usize].iter().all(|&j| items[j as usize].net != v.net)
                && is_in_plane(board, v.net, v.layers(), v.position)
            {
                finder.kept.insert(i, None);
            }
        }
        let runs = finder.runs();
        let (areas, prints) = (areas(board, parts, &rim, &nets, &inner), prints(board, &hull));
        let mut groups: HashMap<NetId, usize> = HashMap::new();
        let nodes: HashSet<NodeId> = finder.own.keys().filter_map(|&i| items[i as usize].item.node()).collect();
        for cluster in network.clusters() {
            let net = network.net(cluster[0]);
            if inner.contains(&net) && cluster.iter().any(|&p| network.node(p).is_some_and(|n| nodes.contains(&n))) {
                *groups.entry(net).or_default() += 1;
            }
        }
        let open = groups.values().map(|n| n - 1).sum();
        Layout { parts: parts.to_vec(), runs, areas, prints, hull, open }
    }

    /// Everything that is taken along but the parts.
    pub fn nodes(&self) -> impl Iterator<Item = NodeId> {
        let copper = self.runs.iter().flat_map(|r| &r.copper).map(|c| c.node);
        copper.chain(self.areas.iter().map(|a| a.0)).chain(self.prints.iter().copied())
    }

    pub fn has_tracks(&self) -> bool {
        !self.runs.is_empty()
    }
}

impl Finder<'_, '_> {
    /// The copper that goes along, by what hangs together.
    fn runs(&self) -> Vec<Run> {
        let mut order: Vec<u32> = self.kept.keys().copied().collect();
        order.sort_unstable();
        let mut seen: HashSet<u32> = HashSet::new();
        let mut out = Vec::new();
        for first in order {
            if !seen.insert(first) {
                continue;
            }
            let mut run = Run { net: self.net(first), copper: Vec::new(), pads: Vec::new() };
            let mut left = vec![first];
            while let Some(i) = left.pop() {
                let whole = match self.item(i) {
                    Item::Track(t) => Some(Segment { a: t.start, b: t.end }),
                    _ => None,
                };
                let cut = self.kept[&i].filter(|now| Some(*now) != whole).map(|s| (s.a, s.b));
                run.copper.extend(self.item(i).node().map(|node| Copper { node, cut }));
                for j in self.near(i) {
                    if let Some(&pad) = self.own.get(&j) {
                        run.pads.push(pad);
                    } else if seen.insert(j) {
                        left.push(j);
                    }
                }
            }
            run.pads.sort_unstable();
            run.pads.dedup();
            out.push(run);
        }
        out
    }
}

/// Areas that lie inside the circuit, or belong to nets that do.
fn areas(board: &Board, parts: &[usize], rim: &PolySet, nets: &HashSet<NetId>, inner: &HashSet<NetId>) -> Vec<(NodeId, NetId, Vec<(usize, usize)>)> {
    let mut out = Vec::new();
    for z in board.zones.iter().filter(|z| z.teardrop.is_none()) {
        let Some(ring) = z.outline.first().map(ring_of) else { continue };
        // A room only says where parts go.
        let is_room = z.keepout.is_some() && board.doc.find(z.node, "placement").is_some();
        let is_inside = ring.iter().all(|&p| rim.contains(p));
        let is_ours = z.keepout.is_some() || z.net == NetId::NONE || nets.contains(&z.net);
        if is_room || !(is_inside && is_ours || inner.contains(&z.net)) {
            continue;
        }
        let mut pads = Vec::new();
        for (s, &p) in parts.iter().enumerate() {
            for (k, pad) in board.footprints[p].pads.iter().enumerate() {
                if pad.net == z.net && z.net != NetId::NONE && ring_contains(&ring, pad.position) {
                    pads.push((s, k));
                }
            }
        }
        out.push((z.node, z.net, pads));
    }
    out
}

/// Drawings and words that lie inside. Of the board's edge only holes do.
fn prints(board: &Board, hull: &PolySet) -> Vec<NodeId> {
    let of = |g: &ecad_geom::Geometry, width| drawing(g, width, false, MAX_ERROR);
    let mut out = Vec::new();
    let mut edges: Vec<&ecad_board::Shape> = Vec::new();
    for s in board.shapes.iter().filter(|s| s.net == NetId::NONE) {
        if !of(&s.geometry, s.width).iter().all(|part| is_in(hull, part)) {
            continue;
        }
        if s.layers.contains(Layer::EDGE) { edges.push(s) } else { out.push(s.node) }
    }
    // A drawing at a time that closes by itself, or all of them together.
    let is_closed = |shapes: &[&ecad_board::Shape]| close(shapes, MAX_ERROR, 10_000, true).is_good;
    let (alone, others): (Vec<_>, Vec<_>) = edges.into_iter().partition(|s| is_closed(&[s]));
    out.extend(alone.iter().map(|s| s.node));
    if !others.is_empty() && is_closed(&others) {
        out.extend(others.iter().map(|s| s.node));
    }
    let corners = |r: Rect| is_in(hull, &Shape::Rect(r));
    out.extend(board.texts.iter().filter(|t| hull.contains(t.position)).map(|t| t.node));
    out.extend(board.text_boxes.iter().filter(|t| corners(Rect::of(t.corners))).map(|t| t.text.node));
    out.extend(board.barcodes.iter().filter(|b| hull.contains(b.position)).map(|b| b.text.node));
    out
}

/// Tracks and vias that are of no use any more once these parts are gone from where they stand.
pub fn hanging(network: &Network, parts: &[usize]) -> Vec<NodeId> {
    let board = network.contacts.outlines.board;
    let items = &network.contacts.items;
    let nodes: HashSet<NodeId> = parts.iter().map(|&p| board.footprints[p].node).collect();
    let is_own = |i: u32| matches!(items[i as usize].item, Item::Pad(f, _) if nodes.contains(&f.node));
    let mut gone: HashSet<u32> = HashSet::new();
    let near = |i: u32, gone: &HashSet<u32>| -> Vec<u32> {
        let net = items[i as usize].net;
        let links = network.contacts.links[i as usize].iter().copied();
        links.filter(|&j| items[j as usize].net == net && !gone.contains(&j) && !is_own(j)).collect()
    };
    let mut left: Vec<u32> = (0..items.len() as u32).filter(|&i| is_own(i)).flat_map(|i| near(i, &gone)).collect();
    while let Some(i) = left.pop() {
        if gone.contains(&i) {
            continue;
        }
        let others = near(i, &gone);
        let is_loose = match items[i as usize].item {
            Item::Track(t) if t.locked => false,
            Item::Via(v) if v.locked => false,
            Item::Track(_) | Item::Via(_) => others.len() < 2,
            _ => false,
        };
        if is_loose {
            gone.insert(i);
            left.extend(others);
        }
    }
    let mut out: Vec<NodeId> = gone.into_iter().filter_map(|i| items[i as usize].item.node()).collect();
    out.sort_unstable();
    out
}

