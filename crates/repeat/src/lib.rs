//! Finds circuits that repeat, and lays them out like one that is finished: parts, tracks, vias, areas of copper
//! and what is printed between them.
//!
//! Nobody has to draw rooms for it. Equal circuits are found by the sheets of the schematic that are used
//! several times, and else by their wiring ([`copies`]). What belongs to the finished layout is found by its nets
//! ([`Layout`]), and where the copies go by the room there is ([`spots`]).

mod bits;
mod circuits;
mod clear;
mod equal;
mod lay;
mod room;
mod take;
mod wiring;

pub use circuits::{Look, repeated};
pub use clear::hanging;
pub use equal::copies;
pub use lay::{Laid, Motion, Source};
pub use room::{Place, Spot, Wish, is_alike};
pub use take::{Copper, Layout, Run};
pub use wiring::{Circuit, Wiring};

use clear::Known;
use ecad_board::{Board, EditError, NetId};
use ecad_connect::Network;
use ecad_roles::Kind;
use ecad_sexpr::NodeId;
use ecad_shape::item::Outlines;
use room::spots;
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

/// Lays copies out like the finished circuit, as one change with this name. The two boards may be the same. Areas
/// of copper have to be filled again afterwards.
pub fn lay_out(from: &Wiring, source: &Circuit, to: &Wiring, copies: &[&Circuit], wish: Wish, label: &str) -> Result<Done, EditError> {
    let outlines = Outlines::without_rules(from.board, take::MAX_ERROR);
    let network = Network::new(&outlines);
    // Each copy names its parts in the order of the circuit, also those that this one lacks.
    let slots: Vec<usize> = (0..source.parts.len()).filter(|&s| source.parts[s].is_some()).collect();
    let layout = Layout::of(&network, &source.all().collect::<Vec<_>>());
    let copies: Vec<Circuit> = copies.iter().map(|c| Circuit { parts: slots.iter().map(|&s| c.parts[s]).collect(), ..(*c).clone() }).collect();
    let their_outlines = Outlines::without_rules(to.board, take::MAX_ERROR);
    let theirs = Network::new(&their_outlines);
    let copper: Vec<HashSet<NodeId>> = copies.iter().map(|c| clear::own_copper(&theirs, c)).collect();
    let is_done = |(c, copper): (&Circuit, &HashSet<NodeId>)| !copper.is_empty() && open_in(&theirs, &c.all().collect::<Vec<_>>()) == 0;
    if std::env::var("WHY").is_ok() {
        for (c, k) in copies.iter().zip(&copper) {
            eprintln!("{} {:?} copper {} open {}", c.name, c.parts, k.len(), open_in(&theirs, &c.all().collect::<Vec<_>>()));
        }
    }
    let old = room::Old { is_done: copies.iter().zip(&copper).map(is_done).collect(), copper };
    let spots = spots(from, &layout, to, &copies.iter().collect::<Vec<_>>(), wish, &old);
    let source = Source::new(from, &layout, &source.name)?;
    let known = Known::new(to.board);
    let (mut gone, mut doubtful, mut stays): (HashSet<NodeId>, HashSet<NodeId>, HashSet<NodeId>) = Default::default();
    let mut there = Vec::new();
    for (copy, spot) in copies.iter().zip(&spots) {
        there.push(spot.as_ref().ok().map(|spot| {
            let nets = source.nets(to, copy);
            let old = clear::look(from, &layout, &nets.of, &theirs, &known, copy, &spot.motion);
            gone.extend(old.gone);
            doubtful.extend(old.doubtful);
            stays.extend(old.stays);
            (nets, old.there)
        }));
    }
    let mut old: Vec<NodeId> = gone.difference(&stays).copied().collect();
    doubtful.retain(|n| !gone.contains(n) && !stays.contains(n));
    old.sort_unstable();
    let mut board = to.board.clone();
    let laid = board.edit(label, |e| {
        if !old.is_empty() {
            e.delete(&old)?;
        }
        let mut out = Vec::new();
        for ((copy, spot), there) in copies.iter().zip(&spots).zip(&there) {
            out.push(match (spot, there) {
                (Ok(spot), Some((nets, there))) => Ok((*spot, source.lay(e, to, copy, &spot.motion, nets, there)?)),
                (Err(why), _) => Err(why.clone()),
                _ => Err(String::new()),
            });
        }
        Ok(out)
    })?;
    let own: HashSet<NodeId> = laid.iter().flatten().flat_map(|(_, l)| l.nodes.iter().copied()).collect();
    let in_the_way = lay::in_the_way(&board, &own.union(&stays).copied().collect());
    let rest = {
        let outlines = Outlines::without_rules(&board, take::MAX_ERROR);
        clear::rest(&board, &Network::new(&outlines), &own, &doubtful, &in_the_way)
    };
    if !rest.is_empty() {
        board.edit_along(label, |e| e.delete(&rest))?;
    }
    let removed = in_the_way.iter().filter(|n| !doubtful.contains(n)).count();
    Ok(Done { board, copies: laid, removed })
}

/// How many connections are still open on nets that only join these parts.
pub fn open_inside(board: &Board, parts: &[usize]) -> usize {
    let outlines = Outlines::without_rules(board, take::MAX_ERROR);
    open_in(&Network::new(&outlines), parts)
}

fn open_in(network: &Network, parts: &[usize]) -> usize {
    let board = network.contacts.outlines.board;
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
