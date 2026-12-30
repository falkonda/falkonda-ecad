//! Finds circuits that repeat, and lays them out like one that is finished: parts, tracks, vias, areas of copper
//! and what is printed between them.
//!
//! Nobody has to draw rooms for it. Equal circuits are found by the sheets of the schematic that are used
//! several times, and else by their wiring ([`copies`]). What belongs to the finished layout is found by its nets
//! ([`Layout`]), and where the copies go by the room there is ([`spots`]).

mod bits;
mod circuits;
mod equal;
mod lay;
mod room;
mod take;
mod wiring;

pub use circuits::{Look, repeated};
pub use equal::copies;
pub use lay::{Laid, Motion, Source};
pub use room::{Place, Spot, Wish, is_alike, spots};
pub use take::{Copper, Layout, Run, hanging};
pub use wiring::{Circuit, Wiring};

use ecad_board::{Board, EditError, NetId};
use ecad_connect::Network;
use ecad_geom::{Pt, Rect};
use ecad_roles::Kind;
use ecad_sexpr::NodeId;
use ecad_shape::item::{Outlines, drawing};
use std::collections::{HashMap, HashSet};

/// All circuits that are there several times: sheets that are used more than once, the largest first, then
/// parts beside them that are wired the same way.
pub fn circuits(w: &Wiring) -> Vec<Vec<Circuit>> {
    let mut out = w.sheets();
    out.sort_by_key(|g| std::cmp::Reverse(g[0].parts.len()));
    let taken: HashSet<usize> = out.iter().flatten().flat_map(Circuit::all).collect();
    let look = |(i, f): (usize, &'_ ecad_board::Footprint)| {
        let is_one = !taken.contains(&i) && w.roles.parts[i].kind != Kind::MountingHole && !f.pads.is_empty();
        is_one.then(|| (w.looks[i].as_str(), usize::from(f.side == ecad_board::Layer::B_CU), f.pads.len()))
    };
    let looks = w.board.footprints.iter().enumerate().map(look).collect();
    for group in repeated(w.roles, looks) {
        let circuit = |parts: Vec<u32>| {
            let parts: Vec<usize> = parts.into_iter().map(|p| p as usize).collect();
            Circuit { name: w.main(&parts), parts: parts.into_iter().map(Some).collect(), is_sheet: false }
        };
        out.push(group.into_iter().map(circuit).collect());
    }
    out
}

/// The circuit that a person means who points at these parts: the smallest repeating one that has all of them.
/// `None` if they belong to nothing that repeats as a whole.
pub fn circuit_of(all: &[Vec<Circuit>], parts: &[usize]) -> Option<(usize, usize)> {
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    for (g, group) in all.iter().enumerate() {
        for (c, circuit) in group.iter().enumerate() {
            let own: HashSet<usize> = circuit.all().collect();
            if parts.iter().all(|p| own.contains(p)) {
                found.push((own.len(), g, c));
            }
        }
    }
    found.into_iter().min().map(|(_, g, c)| (g, c))
}

/// What came of [`lay_out`].
#[derive(Debug)]
pub struct Done {
    pub board: Board,
    /// For each copy where it went and how well it fits, or why it was left as it is.
    pub copies: Vec<Result<(Spot, Laid), String>>,
    /// Tracks and vias of others that had to go.
    pub removed: usize,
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
    Some(ecad_geom::pt(bounds.min.x / 2 + bounds.max.x / 2, bounds.min.y / 2 + bounds.max.y / 2))
}

/// What a copy has of tracks, areas and so on that the new layout takes the place of.
fn old(from: &Wiring, layout: &Layout, network: &Network, copy: &Circuit, spot: &Spot) -> Vec<NodeId> {
    let to = network.contacts.outlines.board;
    let parts: Vec<usize> = copy.all().collect();
    let inner = take::inner_nets(to, &parts);
    let mut out: HashSet<NodeId> = HashSet::new();
    if is_alike(from.board, layout, to, copy)
        && let Some((f, t)) = layout.parts.iter().zip(&copy.parts).find_map(|(&p, t)| Some((p, (*t)?)))
    {
        // It was laid out like this one before. What people added there stays.
        let motion = Motion::between(&from.board.footprints[f], &to.footprints[t]);
        let there: Vec<Pt> = layout.prints.iter().chain(layout.areas.iter().map(|a| &a.0))
            .filter_map(|&n| Some(motion.point(middle(from.board, n)?))).collect();
        let is_known = |n: &NodeId| middle(to, *n).is_some_and(|p| there.iter().any(|t| t.distance(p) < 50_000.0));
        let own = Layout::of(network, &parts);
        out.extend(own.runs.iter().flat_map(|r| &r.copper).filter(|c| c.cut.is_none()).map(|c| c.node));
        out.extend(own.prints.iter().chain(own.areas.iter().map(|a| &a.0)).copied().filter(is_known));
        if spot.motion == motion {
            return out.into_iter().collect();
        }
    }
    out.extend(hanging(network, &parts));
    out.extend(to.tracks.iter().filter(|t| inner.contains(&t.net)).map(|t| t.node));
    out.extend(to.vias.iter().filter(|v| inner.contains(&v.net)).map(|v| v.node));
    out.extend(to.zones.iter().filter(|z| z.net != NetId::NONE && inner.contains(&z.net)).map(|z| z.node));
    out.into_iter().collect()
}

/// Lays copies out like the finished circuit, as one change with this name. The two boards may be the same. Areas
/// of copper have to be filled again afterwards.
pub fn lay_out(from: &Wiring, source: &Circuit, to: &Wiring, copies: &[&Circuit], wish: Wish, label: &str) -> Result<Done, EditError> {
    let outlines = Outlines::without_rules(from.board, take::MAX_ERROR);
    let network = Network::new(&outlines);
    // Each copy names its parts in the order of the circuit, also those that this one lacks.
    let slots: Vec<usize> = (0..source.parts.len()).filter(|&s| source.parts[s].is_some()).collect();
    let layout = Layout::of(&network, &source.all().collect::<Vec<_>>());
    let copies: Vec<Circuit> = copies.iter().map(|c| Circuit { parts: slots.iter().map(|&s| c.parts[s]).collect(), ..(*c).clone() }).collect();
    let spots = spots(from, &layout, to, &copies.iter().collect::<Vec<_>>(), wish);
    let their_outlines = Outlines::without_rules(to.board, take::MAX_ERROR);
    let theirs = Network::new(&their_outlines);
    let mut gone: Vec<NodeId> = Vec::new();
    for (copy, spot) in copies.iter().zip(&spots) {
        if let Ok(spot) = spot {
            gone.extend(old(from, &layout, &theirs, copy, spot));
        }
    }
    gone.sort_unstable();
    gone.dedup();
    let source = Source::new(from, &layout, &source.name)?;
    let mut board = to.board.clone();
    let laid = board.edit(label, |e| {
        if !gone.is_empty() {
            e.delete(&gone)?;
        }
        let mut out = Vec::new();
        for (copy, spot) in copies.iter().zip(&spots) {
            out.push(match spot {
                Ok(spot) => Ok((*spot, source.lay(e, to, copy, &spot.motion)?)),
                Err(why) => Err(why.clone()),
            });
        }
        Ok(out)
    })?;
    let own: HashSet<NodeId> = laid.iter().flatten().flat_map(|(_, l)| l.nodes.iter().copied()).collect();
    let in_the_way = lay::in_the_way(&board, &own);
    if !in_the_way.is_empty() {
        board.edit_along(label, |e| e.delete(&in_the_way))?;
    }
    Ok(Done { board, copies: laid, removed: in_the_way.len() })
}

/// How many connections are still open on nets that only join these parts.
pub fn open_inside(board: &Board, parts: &[usize]) -> usize {
    let outlines = Outlines::without_rules(board, take::MAX_ERROR);
    let network = Network::new(&outlines);
    let own: HashSet<NodeId> = parts.iter().flat_map(|&p| board.footprints[p].pads.iter().map(|q| q.node)).collect();
    let inner = take::inner_nets(board, parts);
    let mut groups: HashMap<NetId, usize> = HashMap::new();
    for cluster in network.clusters().into_iter().filter(|c| inner.contains(&network.net(c[0]))) {
        if cluster.iter().any(|&p| network.node(p).is_some_and(|n| own.contains(&n))) {
            *groups.entry(network.net(cluster[0])).or_default() += 1;
        }
    }
    groups.values().map(|n| n - 1).sum()
}
