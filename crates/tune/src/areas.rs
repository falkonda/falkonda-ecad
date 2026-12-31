//! Shapes reach to the side of a track, and copper of an area may have joined its parts just there.
//! What was cut off like that is worse than a length that is not right, so such shapes go again.

use crate::Known;
use ecad_board::{Board, EditError, LayerSet, NetId};
use ecad_connect::{Gap, settle_nets};
use ecad_geom::Pt;
use ecad_route::SavedShape;
use ecad_sexpr::NodeId;
use std::collections::{HashMap, HashSet};

/// How many connections each net still needs.
fn count(gaps: &[Gap]) -> HashMap<NetId, usize> {
    let mut all = HashMap::new();
    gaps.iter().for_each(|g| *all.entry(g.net).or_default() += 1);
    all
}

fn layers_of(board: &Board, net: NetId) -> LayerSet {
    board.zones.iter().filter(|z| z.net == net).fold(LayerSet::EMPTY, |all, z| all | z.layers)
}

/// Takes those of the new shapes off again that cut an area apart. `before` is the board without
/// them. Gives the ones that are gone.
pub fn keep_whole(
    board: &mut Board,
    known: &Known,
    before: &Board,
    shapes: &[NodeId],
    label: &str,
) -> Result<Vec<NodeId>, EditError> {
    let mut gone: Vec<NodeId> = Vec::new();
    let layers = |board: &Board| {
        let new = SavedShape::all(board).into_iter().filter(|s| shapes.contains(&s.node));
        new.map(|s| (s.layer, s.node)).collect::<Vec<_>>()
    };
    let areas = board.zones.iter().fold(LayerSet::EMPTY, |all, z| all | z.layers);
    if !layers(board).iter().any(|(l, _)| areas.contains(*l)) {
        return Ok(gone);
    }
    let mut usual: Option<HashMap<NetId, usize>> = None;
    // The place where a piece is told to be open may be far from where it was cut off. So more and
    // more shapes around it go.
    for round in 0.. {
        let gaps = ecad_fill::gaps(board, &known.rules);
        if gaps.is_empty() {
            break;
        }
        let usual = usual.get_or_insert_with(|| count(&ecad_fill::gaps(before, &known.rules)));
        let now = count(&gaps);
        let is_new = |g: &&Gap| now[&g.net] > usual.get(&g.net).copied().unwrap_or(0);
        let all = SavedShape::all(board);
        let mut off: HashSet<NodeId> = HashSet::new();
        for g in gaps.iter().filter(is_new) {
            let areas = layers_of(board, g.net);
            let near = all.iter().filter(|s| shapes.contains(&s.node) && areas.contains(s.layer));
            let mut near: Vec<(f64, NodeId)> =
                near.map(|s| (distance(board, s, g.ends.map(|e| e.at)), s.node)).collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            off.extend(near.iter().take(1 << round.min(16)).map(|n| n.1));
        }
        if off.is_empty() {
            break;
        }
        board.edit_along(label, |e| {
            for s in all.iter().filter(|s| off.contains(&s.node)) {
                s.take_off(e)?;
            }
            Ok(())
        })?;
        settle_nets(board);
        gone.extend(off);
    }
    Ok(gone)
}

/// From the closest end of a track of the shape to one of the points.
fn distance(board: &Board, shape: &SavedShape, points: [Pt; 2]) -> f64 {
    let ends = shape.tracks.iter().flat_map(|&t| [board.tracks[t].start, board.tracks[t].end]);
    ends.flat_map(|e| points.map(|p| p.distance(e))).fold(f64::INFINITY, f64::min)
}
