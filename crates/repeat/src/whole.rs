//! Circuits that are finished in themselves and wait for a place on the board, such as those that an update laid out
//! like another one. Whoever places parts moves each of them as one piece, with its tracks.

use crate::take::{self, Layout, MAX_ERROR};
use crate::wiring::Wiring;
use ecad_board::{Board, Footprint, NetId};
use ecad_connect::{Groups, Network, Part};
use ecad_roles::Roles;
use ecad_rules::Item;
use ecad_sexpr::NodeId;
use ecad_shape::closed::board_area;
use ecad_shape::item::Outlines;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

/// So many of the connections inside a circuit have to be there, one of this many may be missing.
const MISSING: usize = 4;

#[derive(Clone, Debug)]
pub struct Whole {
    /// `CH1`, or the name of its largest part.
    pub name: String,
    /// Places of its parts in the board's list.
    pub parts: Vec<usize>,
    /// Its tracks, vias, areas, and what is printed between its parts.
    pub others: Vec<NodeId>,
    /// Those that are drawn alike have the same number.
    pub kind: usize,
}

/// Which parts nobody gave a place yet: those beside the board, or all if it has no edge. Locked ones are where
/// they are to be. And whether it has one.
fn waiting(board: &Board) -> (Vec<bool>, bool) {
    let closed = board_area(board, MAX_ERROR);
    let has_edge = closed.is_good && !closed.area.is_empty();
    let is_off = |f: &Footprint| !has_edge || !f.pads.iter().any(|p| closed.area.contains(p.position));
    (board.footprints.iter().map(|f| !f.locked && !f.pads.is_empty() && is_off(f)).collect(), has_edge)
}

/// Things of one net that hang together: the part of each pad among them.
struct Cluster {
    net: NetId,
    pads: Vec<usize>,
    has_tracks: bool,
}

/// The circuits that wait for a place as a whole: sheets of the schematic of which all parts wait and are connected
/// with each other, the largest first, and what else hangs together beside a drawn board.
pub fn wholes(board: &Board, roles: &Roles) -> Vec<Whole> {
    if board.tracks.is_empty() {
        return Vec::new();
    }
    let (is_waiting, has_edge) = waiting(board);
    if is_waiting.iter().filter(|&&w| w).count() < 2 {
        return Vec::new();
    }
    let w = Wiring::new(board, roles);
    let outlines = Outlines::without_rules(board, MAX_ERROR);
    let network = Network::new(&outlines);
    let mut sheets: BTreeMap<&[&str], Vec<usize>> = BTreeMap::new();
    for (i, path) in w.paths.iter().enumerate() {
        (1..path.len()).for_each(|depth| sheets.entry(&path[..depth]).or_default().push(i));
    }
    let mut sheets: Vec<(&[&str], Vec<usize>)> = sheets.into_iter().filter(|(_, p)| p.len() > 1 && p.iter().all(|&i| is_waiting[i])).collect();
    sheets.sort_by_key(|(way, parts)| (Reverse(parts.len()), way.len()));
    let clusters = clusters(&network);
    let mut taken: HashSet<usize> = HashSet::new();
    let mut found: Vec<(String, Vec<usize>)> = Vec::new();
    for (way, parts) in sheets {
        if !parts.iter().any(|p| taken.contains(p)) && is_connected(board, &clusters, &parts) {
            let name = parts.iter().find_map(|&p| w.sheet_name(p, way.len())).unwrap_or_else(|| w.main(&parts));
            taken.extend(&parts);
            found.push((name, parts));
        }
    }
    if has_edge {
        for parts in joined(&clusters, |p| is_waiting[p] && !taken.contains(&p), board.footprints.len()) {
            found.push((w.main(&parts), parts));
        }
    }
    // By what they are drawn from: the symbols on their page, or the footprints.
    let mut kinds: HashMap<Vec<&str>, usize> = HashMap::new();
    found.into_iter().map(|(name, parts)| {
        let mut own: Vec<&str> = parts.iter().map(|&p| w.paths[p].last().copied().unwrap_or(w.looks[p].as_str())).collect();
        own.sort_unstable();
        let next = kinds.len();
        let kind = *kinds.entry(own).or_insert(next);
        let layout = Layout::of(&network, &parts);
        // A track that leads on to others stays with them.
        let cut: HashSet<NodeId> = layout.runs.iter().flat_map(|r| &r.copper).filter(|c| c.cut.is_some()).map(|c| c.node).collect();
        let others = layout.nodes().filter(|n| !cut.contains(n)).collect();
        Whole { name, parts, others, kind }
    }).collect()
}

fn clusters(network: &Network) -> Vec<Cluster> {
    let board = network.contacts.outlines.board;
    let places: HashMap<NodeId, usize> = board.footprints.iter().enumerate().map(|(i, f)| (f.node, i)).collect();
    let one = |c: Vec<Part>| {
        let items = c.iter().filter_map(|p| match p {
            Part::Item(i) => Some(network.contacts.items[*i as usize].item),
            _ => None,
        });
        let pads = items.clone().filter_map(|i| match i {
            Item::Pad(f, _) => places.get(&f.node).copied(),
            _ => None,
        });
        let has_tracks = items.clone().any(|i| matches!(i, Item::Track(_)));
        Cluster { net: network.net(c[0]), pads: pads.collect(), has_tracks }
    };
    network.clusters().into_iter().map(one).filter(|c| !c.pads.is_empty()).collect()
}

/// Whether most connections that these parts have with each other alone are there.
fn is_connected(board: &Board, clusters: &[Cluster], parts: &[usize]) -> bool {
    let inner = take::inner_nets(board, parts);
    let mut nets: HashMap<NetId, (usize, usize)> = HashMap::new();
    for c in clusters.iter().filter(|c| inner.contains(&c.net)) {
        let n = nets.entry(c.net).or_default();
        *n = (n.0 + c.pads.len(), n.1 + 1);
    }
    let all: usize = nets.values().map(|n| n.0 - 1).sum();
    let open: usize = nets.values().map(|n| n.1 - 1).sum();
    all > 0 && open * MISSING <= all
}

/// Parts that tracks join, among those that count.
fn joined(clusters: &[Cluster], counts: impl Fn(usize) -> bool, len: usize) -> Vec<Vec<usize>> {
    let mut groups = Groups::new(len);
    for c in clusters.iter().filter(|c| c.has_tracks && c.pads.iter().all(|&p| counts(p))) {
        c.pads.windows(2).for_each(|p| groups.join(p[0], p[1]));
    }
    groups.all().into_iter().filter(|g| g.len() > 1).collect()
}
