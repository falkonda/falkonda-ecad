//! Circuits that just came from the schematic. They are laid out like an equal one that is finished on the board, or
//! like the layout that is kept with their page: a board that holds nothing but this circuit.

use crate::take::{Layout, MAX_ERROR};
use crate::wiring::{Circuit, Wiring};
use crate::{Place, Step, Wish, lay_out};
use ecad_board::{Board, EditError};
use ecad_connect::Network;
use ecad_edit::values::set_point;
use ecad_roles::Roles;
use ecad_sexpr::NodeId;
use ecad_shape::item::Outlines;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

/// A layout that is kept with a page of the schematic.
#[derive(Clone, Debug)]
pub struct Kept {
    /// What people call it.
    pub name: String,
    /// Its parts lead to their symbols as if that page were the first one.
    pub board: Board,
    /// Where the page is used, each as the way that parts on it have on the board, `/uuid/uuid`, and its name.
    pub sheets: Vec<(String, String)>,
}

/// A new circuit that was laid out.
#[derive(Clone, Debug)]
pub struct Fresh {
    pub name: String,
    /// The finished circuit that it lies like.
    pub like: String,
    /// That one is not on this board, but was kept with the page.
    pub is_kept: bool,
    pub place: Place,
    pub parts: Vec<NodeId>,
    /// Its tracks, vias, areas and what is printed between its parts.
    pub others: Vec<NodeId>,
    /// Tracks of these nets were left out, as something is in the way or they are wired in another way.
    pub open: Vec<String>,
}

impl Fresh {
    /// What to tell about it, such as "channel3 lies like channel2, in line with it".
    pub fn text(&self) -> String {
        let like = if self.is_kept { "the layout kept with it" } else { &self.like };
        let place = match self.place {
            Place::InLine => "in line with it",
            Place::Beside => "beside the board",
            _ => "where there was room",
        };
        let open = match &self.open[..] {
            [] => String::new(),
            all => format!("; without the tracks of {}, which are wired in another way or have something in the way", all.join(", ")),
        };
        format!("{} is laid out like {like}, {place}{open}", self.name)
    }
}

/// The way from the first page to the symbol of a part, `/uuid/uuid`.
fn path(board: &Board, node: NodeId) -> &str {
    let found = board.doc.find(node, "path").and_then(|n| board.doc.arg(n, 0));
    found.map_or("", |n| board.doc.raw(n).trim_matches('"'))
}

/// The parts that belong to a sheet, or to one below it.
fn on_sheet(board: &Board, sheet: &str) -> Vec<usize> {
    let is_on = |n: NodeId| path(board, n).strip_prefix(sheet).is_some_and(|rest| rest.starts_with('/'));
    (0..board.footprints.len()).filter(|&i| is_on(board.footprints[i].node)).collect()
}

/// The finished layout of a sheet as a board of its own, to be kept with its page. `sheet` is the way that parts on
/// it have on the board. `None` if they have no tracks, as there is nothing to keep then.
pub fn cut_out(board: &Board, sheet: &str) -> Result<Option<Board>, EditError> {
    let parts = on_sheet(board, sheet);
    let layout = {
        let outlines = Outlines::without_rules(board, MAX_ERROR);
        Layout::of(&Network::new(&outlines), &parts)
    };
    if parts.is_empty() || !layout.has_tracks() {
        return Ok(None);
    }
    let own: Vec<NodeId> = parts.iter().map(|&p| board.footprints[p].node).collect();
    let mut cut = board.clone();
    cut.edit("Cut out", |e| {
        for c in layout.runs.iter().flat_map(|r| &r.copper) {
            let Some((a, b)) = c.cut else { continue };
            e.change(c.node, |doc| {
                for (name, p) in [("start", a), ("end", b)] {
                    if let Some(n) = doc.find(c.node, name) {
                        set_point(doc, n, p);
                    }
                }
            })?;
        }
        for &part in &own {
            let way = path(board, part)[sheet.len()..].to_owned();
            e.change(part, |doc| {
                if let Some(n) = doc.find(part, "path").and_then(|n| doc.arg(n, 0)) {
                    doc.set_str(n, &way);
                }
            })?;
        }
        // What fills an area is worked out anew wherever it goes.
        for &(area, ..) in &layout.areas {
            e.change(area, |doc| doc.remove_where(area, |doc, n| matches!(doc.head(n), Some("filled_polygon" | "fill_segments"))))?;
        }
        Ok(())
    })?;
    let nodes: Vec<NodeId> = own.into_iter().chain(layout.nodes()).collect();
    let text = cut.excerpt(&nodes);
    let cannot = |_| EditError::Unsupported(board.doc.root(), "a part of this board cannot be read by itself");
    Board::parse(text).map(Some).map_err(cannot)
}

/// What new circuits can be laid out like.
enum Source {
    /// Another one on this board.
    There(Circuit),
    /// One of those that were kept, by its place in the list.
    Kept(usize),
}

/// The largest circuits that are new as a whole and have something to be laid out like.
fn next(w: &Wiring, left: &HashSet<NodeId>, new: &HashSet<NodeId>, kept: &[Kept], tried: &HashSet<Vec<usize>>) -> Option<(Source, Vec<Circuit>)> {
    let node = |p: usize| w.board.footprints[p].node;
    let is_fresh = |c: &Circuit| c.all().all(|p| left.contains(&node(p))) && !tried.contains(&c.all().collect::<Vec<_>>());
    let mut all: Vec<(usize, bool, Source, Vec<Circuit>)> = Vec::new();
    let mut network = None;
    let outlines = Outlines::without_rules(w.board, MAX_ERROR);
    for group in w.sheets() {
        let fresh: Vec<Circuit> = group.iter().filter(|c| is_fresh(c)).cloned().collect();
        let old = group.iter().filter(|c| c.all().all(|p| !new.contains(&node(p))));
        if fresh.is_empty() {
            continue;
        }
        let network = network.get_or_insert_with(|| Network::new(&outlines));
        let layouts = old.map(|c| (Layout::of(network, &c.all().collect::<Vec<_>>()), c)).filter(|(l, _)| l.has_tracks());
        if let Some((_, best)) = layouts.min_by_key(|(l, _)| (l.open, Reverse(l.parts.len()))) {
            all.push((fresh[0].all().count(), false, Source::There(best.clone()), fresh));
        }
    }
    for (k, one) in kept.iter().enumerate() {
        // In the order of the parts there.
        let ways: Vec<&str> = one.board.footprints.iter().map(|f| path(&one.board, f.node)).collect();
        let by_path: HashMap<&str, usize> = (0..w.board.footprints.len()).map(|p| (path(w.board, node(p)), p)).filter(|p| !p.0.is_empty()).collect();
        let copy = |(sheet, name): &(String, String)| {
            // Everything on the sheet has to be new, also what the layout knows nothing of.
            if !on_sheet(w.board, sheet).iter().all(|&p| left.contains(&node(p))) {
                return None;
            }
            let part = |way: &&str| if way.is_empty() { None } else { by_path.get(format!("{sheet}{way}").as_str()).copied() };
            let parts: Vec<Option<usize>> = ways.iter().map(part).collect();
            Some(Circuit { name: name.clone(), parts, is_sheet: true })
        };
        let is_enough = |c: &Circuit| 2 * c.all().count() >= ways.iter().filter(|w| !w.is_empty()).count();
        let fresh: Vec<Circuit> = one.sheets.iter().filter_map(copy).filter(|c| is_enough(c) && is_fresh(c)).collect();
        if !fresh.is_empty() {
            all.push((fresh[0].all().count(), true, Source::Kept(k), fresh));
        }
    }
    all.into_iter().min_by_key(|a| (Reverse(a.0), a.1)).map(|a| (a.2, a.3))
}

/// Lays out circuits of which all parts are `new`, as a part of the last change. Each gets a place on the board if
/// there is room for all of it, and else lies beside it.
pub fn lay_new(board: &mut Board, new: &HashSet<NodeId>, kept: &[Kept], wish: Wish, label: &str) -> Result<Vec<Fresh>, EditError> {
    let mut out = Vec::new();
    let mut left = new.clone();
    let mut tried: HashSet<Vec<usize>> = HashSet::new();
    loop {
        let done = {
            let roles = Roles::of(board);
            let wiring = Wiring::new(board, &roles);
            let Some((source, copies)) = next(&wiring, &left, new, kept, &tried) else { return Ok(out) };
            let to: Vec<&Circuit> = copies.iter().collect();
            tried.extend(copies.iter().map(|c| c.all().collect::<Vec<_>>()));
            let (name, is_kept, done) = match &source {
                Source::There(c) => (c.name.clone(), false, lay_out(&wiring, c, &wiring, &to, wish, Step::Along(label))?),
                Source::Kept(k) => {
                    let there = Roles::of(&kept[*k].board);
                    let from = Wiring::new(&kept[*k].board, &there);
                    let all = Circuit { name: kept[*k].name.clone(), parts: (0..from.board.footprints.len()).map(Some).collect(), is_sheet: true };
                    // Parts without a symbol, such as holes, belong to the board and not to the circuit.
                    let parts = all.parts.iter().enumerate().map(|(i, p)| p.filter(|_| !from.paths[i].is_empty())).collect();
                    (all.name.clone(), true, lay_out(&from, &Circuit { parts, ..all }, &wiring, &to, wish, Step::Along(label))?)
                }
            };
            for (copy, laid) in copies.iter().zip(&done.copies) {
                let Ok((spot, laid)) = laid else { continue };
                let parts: Vec<NodeId> = copy.all().map(|p| board.footprints[p].node).collect();
                parts.iter().for_each(|n| _ = left.remove(n));
                let is_part: HashSet<NodeId> = parts.iter().copied().collect();
                let others = laid.nodes.iter().copied().filter(|n| !is_part.contains(n)).collect();
                let mut open: Vec<String> = laid.other_wiring.iter().chain(&laid.blocked).cloned().collect();
                open.sort_unstable();
                out.push(Fresh { name: copy.name.clone(), like: name.clone(), is_kept, place: spot.place, parts, others, open });
            }
            done
        };
        *board = done.board;
    }
}
