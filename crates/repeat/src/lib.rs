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
mod exact;
mod lay;
mod new;
mod room;
mod take;
mod whole;
mod wiring;
mod words;

pub use circuits::{Look, repeated};
pub use clear::{hanging, loose_ends};
pub use equal::copies;
use equal::copies as copies_of;
pub use lay::{Laid, Motion, Source};
pub use new::{Fresh, Kept, cut_out, lay_new};
pub use room::{Place, Spot, Wish, is_alike};
pub use take::{Copper, Layout, Run};
pub use whole::{Whole, wholes};
pub use wiring::{Circuit, Wiring};
pub use words::{is_or_are, listed, told};

use clear::Known;
use exact::{Fixed, Laying, Own, Piece};
use ecad_board::{Board, Edit, EditError, NetId};
use ecad_connect::Network;
use ecad_geom::Pt;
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

/// Which change of the board copies belong to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step<'l> {
    /// One of their own, with this name.
    New(&'l str),
    /// The last one, such as an update that brought the parts. The name is for a board that has none.
    Along(&'l str),
}

impl Step<'_> {
    fn edit<R>(self, board: &mut Board, f: impl FnOnce(&mut Edit) -> Result<R, EditError>) -> Result<R, EditError> {
        match self {
            Step::New(label) => board.edit(label, f),
            Step::Along(label) => board.edit_along(label, f),
        }
    }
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

/// Lays copies out like the finished circuit, as one change. The two boards may be the same. Areas
/// of copper have to be filled again afterwards.
pub fn lay_out(from: &Wiring, source: &Circuit, to: &Wiring, copies: &[&Circuit], wish: Wish, step: Step) -> Result<Done, EditError> {
    let outlines = Outlines::without_rules(from.board, take::MAX_ERROR);
    let network = Network::new(&outlines);
    // Each copy names its parts in the order of the circuit, also those that this one lacks. What no copy has is
    // left out, with the tracks that lead there.
    let is_wanted = |s: &usize| source.parts[*s].is_some() && copies.iter().any(|c| c.parts[*s].is_some());
    let slots: Vec<usize> = (0..source.parts.len()).filter(is_wanted).collect();
    let layout = Layout::of(&network, &slots.iter().filter_map(|&s| source.parts[s]).collect::<Vec<_>>());
    let copies: Vec<Circuit> = copies.iter().map(|c| Circuit { parts: slots.iter().map(|&s| c.parts[s]).collect(), ..(*c).clone() }).collect();
    let their_outlines = Outlines::without_rules(to.board, take::MAX_ERROR);
    let theirs = Network::new(&their_outlines);
    let mut copper: Vec<HashSet<NodeId>> = copies.iter().map(|c| clear::own_copper(&theirs, c)).collect();
    let finished = if std::ptr::eq(from.board, to.board) { layout.nodes().collect() } else { HashSet::new() };
    let is_done = |(c, copper): (&Circuit, &HashSet<NodeId>)| !copper.is_empty() && open_in(&theirs, &c.all().collect::<Vec<_>>()) == 0;
    let is_done = copies.iter().zip(&copper).map(is_done).collect();
    for (c, copper) in copies.iter().zip(&mut copper) {
        copper.extend(clear::own_drawings(from.board, &layout, to.board, c).into_iter().filter(|n| !finished.contains(n)));
    }
    let row = if std::ptr::eq(from.board, to.board) { row(from, &layout, source, &copies) } else { Vec::new() };
    let old = room::Old { is_done, copper, finished, row };
    let source = Source::new(from, &layout, &source.name)?;
    let mut nets: Vec<lay::Nets> = copies.iter().map(|c| source.nets(to, c)).collect();
    let own = Own::new(from, &layout);
    let spots = spots(from, &layout, &own, to, &copies.iter().collect::<Vec<_>>(), &nets, wish, &old);
    block(&own, from, &layout, to, &copies, &mut nets, &spots, &old);
    let known = Known::new(to.board);
    let (mut gone, mut doubtful, mut stays): (HashSet<NodeId>, HashSet<NodeId>, HashSet<NodeId>) = Default::default();
    let mut there = Vec::new();
    for ((copy, spot), nets) in copies.iter().zip(&spots).zip(&nets) {
        there.push(spot.as_ref().ok().map(|spot| {
            let old = clear::look(from, &layout, nets, &theirs, &known, copy, &spot.motion);
            gone.extend(old.gone);
            doubtful.extend(old.doubtful);
            stays.extend(old.stays);
            (nets, old.there)
        }));
    }
    let mut gone_first: Vec<NodeId> = gone.difference(&stays).copied().collect();
    doubtful.retain(|n| !gone.contains(n) && !stays.contains(n));
    gone_first.sort_unstable();
    let mut board = to.board.clone();
    let laid = step.edit(&mut board, |e| {
        if !gone_first.is_empty() {
            e.delete(&gone_first)?;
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
    let lacking = laid.iter().flatten().filter(|(_, l)| !l.missing.is_empty()).flat_map(|(_, l)| l.nodes.iter().copied()).collect();
    let own: HashSet<NodeId> = laid.iter().flatten().flat_map(|(_, l)| l.nodes.iter().copied()).collect();
    let in_the_way = lay::in_the_way(&board, &own.union(&stays).copied().collect(), &old.finished);
    let rest = {
        let outlines = Outlines::without_rules(&board, take::MAX_ERROR);
        clear::rest(&board, &Network::new(&outlines), &own, &doubtful, &in_the_way, &lacking)
    };
    if !rest.is_empty() {
        board.edit_along("Lay out alike", |e| e.delete(&rest))?;
    }
    let removed = in_the_way.iter().filter(|n| !doubtful.contains(n)).count();
    Ok(Done { board, copies: laid, removed })
}

/// Whether all these are laid out like the finished circuit already, so that [`lay_out`] would change nothing.
pub fn are_done(w: &Wiring, source: &Circuit, copies: &[&Circuit]) -> bool {
    let set: Vec<usize> = source.all().collect();
    if !copies.iter().all(|c| c.parts.len() == set.len() && room::lies_like(w.board, &set, w.board, c)) {
        return false;
    }
    let outlines = Outlines::without_rules(w.board, take::MAX_ERROR);
    let network = Network::new(&outlines);
    let layout = Layout::of(&network, &set);
    let Ok(source) = Source::new(w, &layout, &source.name) else { return false };
    let copies: Vec<Circuit> = copies.iter().map(|c| (*c).clone()).collect();
    let spot = |c: &Circuit| {
        let (f, t) = set.iter().zip(&c.parts).find_map(|(&f, t)| Some((f, (*t)?)))?;
        Some(Spot { motion: Motion::between(&w.board.footprints[f], &w.board.footprints[t]), place: Place::Here })
    };
    let spots: Vec<Result<Spot, String>> = copies.iter().map(|c| spot(c).ok_or(String::new())).collect();
    let mut nets: Vec<lay::Nets> = copies.iter().map(|c| source.nets(w, c)).collect();
    let known = Known::new(w.board);
    let is_there = |nets: &[lay::Nets]| {
        copies.iter().zip(&spots).zip(nets).all(|((c, spot), nets)| {
            let Ok(spot) = spot else { return true };
            let old = clear::look(w, &layout, nets, &network, &known, c, &spot.motion);
            layout.nodes().filter(|n| nets.of.contains_key(n)).all(|n| old.there.contains(&n))
        })
    };
    if is_there(&nets) {
        return true;
    }
    // What has no room there will not come either.
    let drawn = |c: &Circuit| clear::own_drawings(w.board, &layout, w.board, c);
    let copper = copies.iter().map(|c| clear::own_copper(&network, c).into_iter().chain(drawn(c)).collect()).collect();
    let old = room::Old { is_done: vec![false; copies.len()], copper, finished: layout.nodes().collect(), row: Vec::new() };
    block(&Own::new(w, &layout), w, &layout, w, &copies, &mut nets, &spots, &old);
    is_there(&nets)
}

/// How far from the finished circuit others are on its board that lie like it and are not among these copies.
fn row(w: &Wiring, layout: &Layout, source: &Circuit, copies: &[Circuit]) -> Vec<Pt> {
    let copied: HashSet<usize> = copies.iter().flat_map(Circuit::all).collect();
    let set: Vec<usize> = source.all().collect();
    if copies.iter().all(|c| is_alike(w.board, layout, w.board, c)) {
        return Vec::new();
    }
    let far = |c: &Circuit| {
        let (own, there) = set.iter().zip(&c.parts).find_map(|(&own, p)| Some((own, (*p)?)))?;
        let m = Motion::between(&w.board.footprints[own], &w.board.footprints[there]);
        (!m.is_flipped && m.turn.0 == 0.0).then(|| m.to - m.from)
    };
    let others = copies_of(w, &set, w).into_iter().filter(|c| !c.all().any(|p| copied.contains(&p)));
    others.filter(|c| room::lies_like(w.board, &set, w.board, c)).filter_map(|c| far(&c)).collect()
}

/// Leaves tracks out that would run into something that has to stay. That happens where a copy stands already, but
/// has other neighbours than the finished circuit.
#[allow(clippy::too_many_arguments)]
fn block(own: &Own, from: &Wiring, layout: &Layout, to: &Wiring, copies: &[Circuit], nets: &mut [lay::Nets], spots: &[Result<Spot, String>], old: &room::Old) {
    let laid: Vec<(usize, Motion)> = spots.iter().enumerate().filter_map(|(c, s)| Some((c, s.as_ref().ok()?.motion))).collect();
    let moved: HashSet<usize> = laid.iter().flat_map(|&(c, _)| copies[c].all()).collect();
    let stays: HashSet<usize> = (0..to.board.footprints.len()).filter(|p| !moved.contains(p)).collect();
    let gone: HashSet<NodeId> = laid.iter().flat_map(|&(c, _)| &old.copper[c]).copied().collect();
    let mut fixed = Fixed::new(to.board, &stays, |n, is_locked| gone.contains(&n) || !is_locked && !old.finished.contains(&n));
    // Those that were looked at with all their tracks come first, so that the others keep off them.
    let mut order = laid.clone();
    order.sort_by_key(|&(c, _)| spots[c].as_ref().is_ok_and(|s| s.place == Place::Here));
    let pads: Vec<Vec<Piece>> = order.iter().map(|(c, m)| own.pads_at(m, Laying { from, layout, to, copy: &copies[*c], nets: &nets[*c] })).collect();
    for (i, (c, motion)) in order.iter().enumerate() {
        let runs: Vec<(usize, Piece)> = own.runs_at(motion, Laying { from, layout, to, copy: &copies[*c], nets: &nets[*c] }).collect();
        let copper: Vec<Piece> = runs.iter().map(|r| r.1.clone()).collect();
        let others: Vec<&Vec<Piece>> = pads.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, p)| p).collect();
        let blocked: HashSet<usize> = if fixed.is_clear(&copper) && others.iter().all(|o| fixed.are_apart(&copper, o)) {
            HashSet::new()
        } else {
            let one = |p: &Piece| std::slice::from_ref(p).to_vec();
            let is_hit = |p: &Piece| !fixed.is_clear(&one(p)) || others.iter().any(|o| !fixed.are_apart(&one(p), o));
            runs.iter().filter(|(_, p)| is_hit(p)).map(|r| r.0).collect()
        };
        let tight = own.too_tight(&fixed, Laying { from, layout, to, copy: &copies[*c], nets: &nets[*c] });
        let blocked: HashSet<usize> = blocked.union(&tight).copied().collect();
        for c2 in blocked.iter().flat_map(|&r| &layout.runs[r].copper) {
            if let Some(net) = nets[*c].of.remove(&c2.node) {
                nets[*c].blocked.insert(net);
            }
        }
        fixed.put(runs.into_iter().filter(|r| !blocked.contains(&r.0)).map(|r| r.1).collect());
    }
}

/// Whether there are tracks between these parts, on nets that lead nowhere else.
pub fn is_begun(board: &Board, parts: &[usize]) -> bool {
    let inner = take::inner_nets(board, parts);
    board.tracks.iter().any(|t| inner.contains(&t.net))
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
