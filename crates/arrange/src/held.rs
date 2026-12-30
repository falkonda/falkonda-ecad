//! Tracks and vias that people locked, and those that are in the way of parts that moved.
//!
//! Locked copper between two parts or more holds them where they are. What hangs on one part alone, such
//! as the short way from a pad to a via, is of no use without it: it goes if the part moves, and the
//! router lays another. The rest stays, and parts keep off it.

use crate::Proposal;
use ecad_board::{Board, Layer, NetId, Via, Zone};
use ecad_geom::{Nm, Pt, Rect};
use ecad_poly::{PolySet, ring_contains};
use ecad_rules::Item;
use ecad_sexpr::NodeId;
use ecad_shape::Shape;
use ecad_shape::item::{Outlines, ring_of};
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_ERROR: Nm = 5_000;

/// Locked tracks and vias that touch each other.
pub(crate) struct Piece {
    copper: Vec<NodeId>,
    /// The parts whose pads they touch.
    pub parts: HashSet<NodeId>,
    /// The room it takes on the outer layers, with whether that is on the front and on the back.
    room: Vec<(Rect, Shape, [bool; 2])>,
}

/// The sets of a forest, each named after one of its members.
fn root(up: &mut [usize], mut i: usize) -> usize {
    while up[i] != i {
        up[i] = up[up[i]];
        i = up[i];
    }
    i
}

pub(crate) fn pieces(board: &Board) -> Vec<Piece> {
    let tracks = board.tracks.iter().filter(|t| t.locked);
    let vias = board.vias.iter().filter(|v| v.locked);
    let copper: Vec<(NodeId, NetId)> = tracks.map(|t| (t.node, t.net)).chain(vias.map(|v| (v.node, v.net))).collect();
    if copper.is_empty() {
        return Vec::new();
    }
    let numbers: HashMap<NodeId, usize> = copper.iter().enumerate().map(|(i, c)| (c.0, i)).collect();
    let nets: HashSet<NetId> = copper.iter().map(|c| c.1).collect();
    let outlines = Outlines::without_rules(board, MAX_ERROR);
    let mut up: Vec<usize> = (0..copper.len()).collect();
    let mut touched: Vec<(usize, NodeId)> = Vec::new();
    let mut room: Vec<(usize, (Rect, Shape, [bool; 2]))> = Vec::new();
    let layers = board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper());
    for layer in layers {
        // What there is of each net: copper by its number, and pads by their part.
        let mut here: BTreeMap<NetId, Vec<(Result<usize, NodeId>, Rect, Shape)>> = BTreeMap::new();
        for item in outlines.on(layer) {
            let (net, own) = match item {
                Item::Track(t) => (t.net, numbers.get(&t.node).map(|&i| Ok(i))),
                Item::Via(v) => (v.net, numbers.get(&v.node).map(|&i| Ok(i))),
                Item::Pad(f, p) if nets.contains(&p.net) => (p.net, Some(Err(f.node))),
                _ => continue,
            };
            let Some(own) = own else { continue };
            let shape = outlines.shape(item, layer);
            if let Ok(i) = own
                && (layer == Layer::F_CU || layer == Layer::B_CU)
            {
                room.push((i, (shape.bounds(), shape.clone(), [layer == Layer::F_CU, layer == Layer::B_CU])));
            }
            here.entry(net).or_default().push((own, shape.bounds(), shape));
        }
        for all in here.values() {
            for (n, (own, area, shape)) in all.iter().enumerate() {
                for (other, near, with) in &all[n + 1..] {
                    if own.is_err() && other.is_err() || !area.touches(near) || !shape.touches(with, 0) {
                        continue;
                    }
                    match (own, other) {
                        (&Ok(a), &Ok(b)) => {
                            let (a, b) = (root(&mut up, a), root(&mut up, b));
                            up[a] = b;
                        }
                        (&Ok(i), &Err(f)) | (&Err(f), &Ok(i)) => touched.push((i, f)),
                        _ => {}
                    }
                }
            }
        }
    }
    let mut out: BTreeMap<usize, Piece> = BTreeMap::new();
    let new = || Piece { copper: Vec::new(), parts: HashSet::new(), room: Vec::new() };
    for (i, c) in copper.iter().enumerate() {
        out.entry(root(&mut up, i)).or_insert_with(new).copper.push(c.0);
    }
    for (i, part) in touched {
        out.entry(root(&mut up, i)).or_insert_with(new).parts.insert(part);
    }
    for (i, room) in room {
        out.entry(root(&mut up, i)).or_insert_with(new).room.push(room);
    }
    out.into_values().collect()
}

impl Piece {
    /// Whether the parts on it have to stay for it.
    pub fn holds(&self) -> bool {
        self.parts.len() > 1
    }

    /// Where no part may be because of it, with so much room around it.
    pub fn keep_out(&self, gap: Nm) -> impl Iterator<Item = (PolySet, [bool; 2])> {
        self.room.iter().flat_map(move |(bounds, shape, sides)| {
            // A slanted track would take far too much with one box around it.
            let boxes = match shape {
                Shape::Track { line, width } => along(line.a, line.b, *width),
                _ => vec![*bounds],
            };
            boxes.into_iter().map(move |b| (rectangle(b.grown(gap)), *sides))
        })
    }
}

/// Boxes that cover a track, short enough to stay near it.
fn along(a: Pt, b: Pt, width: Nm) -> Vec<Rect> {
    let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
    let steps = (dx.min(dy) / width.max(100_000) + 1).min(1000);
    let at = |i: Nm| {
        let share = f64::from(i) / f64::from(steps);
        let one = |a: Nm, b: Nm| a + (f64::from(b - a) * share).round() as Nm;
        Pt { x: one(a.x, b.x), y: one(a.y, b.y) }
    };
    (0..steps).map(|i| Rect::of([at(i), at(i + 1)]).grown(width / 2)).collect()
}

fn rectangle(r: Rect) -> PolySet {
    vec![r.min, Pt { x: r.max.x, y: r.min.y }, r.max, Pt { x: r.min.x, y: r.max.y }].into()
}

/// The tracks and vias that do not fit any longer once the parts have their new places: those of the
/// nets of parts that move, locked ones that hang on one of these alone, and others that such a part
/// would stand on with a pad. Vias that only join areas of copper stay, as they belong to no part.
pub fn old_tracks(board: &Board, proposal: &Proposal) -> Vec<NodeId> {
    old(board, proposal, true)
}

/// The same for a board that gets new tracks right away. If most of its parts move, the vias between areas
/// go too: they would be in the way of these tracks, and the new ones come with new vias.
pub(crate) fn before_new_tracks(board: &Board, proposal: &Proposal) -> Vec<NodeId> {
    let moved = proposal.moves.iter().filter(|m| m.is_change()).count();
    old(board, proposal, 2 * moved < board.footprints.len())
}

fn old(board: &Board, proposal: &Proposal, keeps_joints: bool) -> Vec<NodeId> {
    let moved: HashSet<NodeId> = proposal.moves.iter().filter(|m| m.is_change()).map(|m| m.node).collect();
    let parts = board.footprints.iter().filter(|f| moved.contains(&f.node));
    let nets: HashSet<NetId> = parts.flat_map(|f| f.pads.iter().map(|p| p.net)).collect();
    // Those of finished circuits go along with their parts.
    let carried: HashSet<NodeId> = proposal.wholes.values().flatten().copied().collect();
    let is_free = |n: &NodeId| !carried.contains(n);
    let tracks = board.tracks.iter().filter(|t| !t.locked && nets.contains(&t.net)).map(|t| t.node);
    let joints = if keeps_joints { joints(board, &nets, &moved) } else { HashSet::new() };
    let vias = board.vias.iter().filter(|v| !v.locked && nets.contains(&v.net) && !joints.contains(&v.node)).map(|v| v.node);
    let mut out: Vec<NodeId> = tracks.chain(vias).filter(is_free).collect();
    if moved.is_empty() || board.tracks.is_empty() && board.vias.is_empty() {
        return out;
    }
    let pieces = pieces(board);
    out.extend(pieces.into_iter().filter(|p| p.parts.iter().any(|f| moved.contains(f))).flat_map(|p| p.copper).filter(is_free));
    let gone: HashSet<NodeId> = out.iter().copied().chain(carried).collect();
    out.extend(under_pads(board, proposal, &moved, &gone, &joints).unwrap_or_default());
    out
}

/// Unlocked vias of these nets that join areas of copper on two layers or more and touch neither a track nor
/// a pad of a part that moves.
fn joints(board: &Board, nets: &HashSet<NetId>, moved: &HashSet<NodeId>) -> HashSet<NodeId> {
    let is_area = |z: &&Zone| z.keepout.is_none() && z.teardrop.is_none() && nets.contains(&z.net) && z.net != NetId::NONE;
    let areas: Vec<(&Zone, Vec<Pt>)> =
        board.zones.iter().filter(is_area).filter_map(|z| Some((z, ring_of(z.outline.first()?)))).collect();
    let joins = |v: &&Via| {
        let is_in = |l: &Layer| areas.iter().any(|(z, ring)| z.net == v.net && z.layers.contains(*l) && ring_contains(ring, v.position));
        !v.locked && v.layers().iter().filter(is_in).count() > 1
    };
    let mut out: HashSet<NodeId> = board.vias.iter().filter(joins).map(|v| v.node).collect();
    if out.is_empty() {
        return out;
    }
    let outlines = Outlines::without_rules(board, MAX_ERROR);
    for layer in board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()) {
        let (mut vias, mut others) = (Vec::new(), Vec::new());
        for item in outlines.on(layer) {
            let (list, node, net) = match item {
                Item::Via(v) if out.contains(&v.node) => (&mut vias, v.node, v.net),
                Item::Track(t) if nets.contains(&t.net) => (&mut others, t.node, t.net),
                Item::Pad(f, p) if moved.contains(&f.node) => (&mut others, p.node, p.net),
                _ => continue,
            };
            let shape = outlines.shape(item, layer);
            list.push((node, net, shape.bounds(), shape));
        }
        for (node, net, area, shape) in &vias {
            if others.iter().any(|o| o.1 == *net && o.2.touches(area) && o.3.touches(shape, 0)) {
                out.remove(node);
            }
        }
    }
    out
}

/// Unlocked copper of other nets under the pads of parts at their new places, and `joints` under any of these pads.
/// `None` if they have none.
fn under_pads(
    board: &Board, proposal: &Proposal, moved: &HashSet<NodeId>, gone: &HashSet<NodeId>, joints: &HashSet<NodeId>,
) -> Option<Vec<NodeId>> {
    let tracks = board.tracks.iter().filter(|t| !t.locked).map(|t| t.node);
    let vias = board.vias.iter().filter(|v| !v.locked).map(|v| v.node);
    let left: HashSet<NodeId> = tracks.chain(vias).filter(|n| !gone.contains(n)).collect();
    if left.is_empty() {
        return None;
    }
    let mut placed = board.clone();
    placed.edit("Place parts", |e| proposal.apply(e)).ok()?;
    let rules = ecad_rules::Rules::load(&placed, &ecad_shape::Places::new(&placed));
    let gap = |net: NetId| rules.net_class(net).get(ecad_rules::Size::Clearance).unwrap_or(200_000).max(rules.settings.setup.clearance);
    let outlines = Outlines::without_rules(&placed, MAX_ERROR);
    let mut out: HashSet<NodeId> = HashSet::new();
    let layers = placed.layers.iter().map(|l| l.layer).filter(|l| l.is_copper());
    for layer in layers {
        let (mut pads, mut copper) = (Vec::new(), Vec::new());
        for item in outlines.on(layer) {
            let (list, node, net) = match item {
                Item::Pad(f, p) if moved.contains(&f.node) => (&mut pads, p.node, p.net),
                Item::Track(t) if left.contains(&t.node) => (&mut copper, t.node, t.net),
                Item::Via(v) if left.contains(&v.node) => (&mut copper, v.node, v.net),
                _ => continue,
            };
            let shape = outlines.shape(item, layer);
            list.push((node, net, shape.bounds(), shape));
        }
        for (node, net, area, shape) in &copper {
            let is_other = |p: NetId| p != *net || *net == NetId::NONE;
            let is_hit = pads.iter().filter(|p| is_other(p.1) || joints.contains(node)).any(|p| {
                let gap = if is_other(p.1) { gap(*net).max(gap(p.1)) } else { 0 };
                p.2.grown(gap).touches(area) && p.3.touches(shape, gap)
            });
            if is_hit {
                out.insert(*node);
            }
        }
    }
    let mut out: Vec<NodeId> = out.into_iter().collect();
    out.sort_unstable();
    Some(out)
}
