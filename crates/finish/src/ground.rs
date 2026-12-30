//! Copper areas on ground, which give every current a short way back, and on the main supply.

use crate::doubts::CURVES;
use crate::fine::via_width;
use crate::share::{hungry, share, thin};
use ecad_board::{Board, EditError, Layer, NetId};
use ecad_geom::{Pt, format_mm};
use ecad_poly::{PolySet, Ring};
use ecad_roles::{NetKind, Roles};
use ecad_shape::closed::board_area;
use ecad_stackup::{Purpose, planned};
use std::cmp::Reverse;
use std::collections::HashMap;

/// Fewer pads than this are joined with tracks alone.
const FEWEST: usize = 3;

/// Covers a board without any copper areas with ground, up to its edge: the front and the back, and
/// the inner layers that are meant for it. Those for supplies get the ones with the most pads, and share
/// them with the others that chips with a field of pins need. Says
/// whether it did. The areas still have to be filled.
pub fn add_ground(board: &mut Board, roles: &Roles) -> Result<bool, EditError> {
    let Some(ground) = largest(board, roles, NetKind::Ground).next() else { return Ok(false) };
    if board.zones.iter().any(|z| z.keepout.is_none()) {
        return Ok(false);
    }
    let mut supplies = largest(board, roles, NetKind::Supply);
    let planned = planned(board);
    let is_inner = |i: usize| i > 0 && i + 1 < planned.len();
    let areas = planned.iter().enumerate().filter_map(|(i, (layer, purpose))| match purpose {
        Purpose::Tracks if is_inner(i) => None,
        Purpose::Tracks | Purpose::Ground => Some((*layer, ground)),
        Purpose::Supply => {
            Some((*layer, supplies.next().unwrap_or(ground)))
        }
    });
    let areas: Vec<_> = areas.collect();
    let mut areas = whole(board, &areas);
    let supplied = |(layer, net, _): &(Layer, NetId, PolySet)| (*net != ground).then_some((*layer, *net));
    let layers: Vec<(Layer, NetId)> = areas.iter().filter_map(supplied).collect();
    let others: Vec<NetId> = largest(board, roles, NetKind::Supply).filter(|n| layers.iter().all(|l| l.1 != *n)).collect();
    let others = hungry(board, roles, &others);
    if !layers.is_empty() && !others.is_empty() {
        let shares = share(board, &board_area(board, CURVES).area, &layers, &others);
        areas.extend(shares.into_iter().map(|s| (s.layer, s.net, s.area)));
    }
    lay(board, roles, &areas)
}

/// The same for inner layers that are for tracks, which get ground around these once they are laid.
/// Before that it would only be in the way.
pub fn add_ground_inside(board: &mut Board, roles: &Roles) -> Result<bool, EditError> {
    let Some(ground) = largest(board, roles, NetKind::Ground).next() else { return Ok(false) };
    let planned = planned(board);
    let inner = planned.iter().take(planned.len().max(1) - 1).skip(1);
    let is_free = |layer: Layer| !board.zones.iter().any(|z| z.keepout.is_none() && z.layers.contains(layer));
    let areas = inner.filter(|(layer, purpose)| *purpose == Purpose::Tracks && is_free(*layer));
    let areas: Vec<_> = areas.map(|(layer, _)| (*layer, ground)).collect();
    let areas = whole(board, &areas);
    lay(board, roles, &areas)
}

/// The nets of a kind that have enough pads, those with the most first. With two grounds, the larger one
/// gets the area.
fn largest(board: &Board, roles: &Roles, kind: NetKind) -> impl Iterator<Item = NetId> + use<> {
    let nets = roles.nets.iter().zip(&board.nets).enumerate();
    let nets = nets.filter(|(_, (n, _))| n.kind == kind && n.pads.len() >= FEWEST);
    let mut nets: Vec<_> = nets.map(|(i, (n, name))| (Reverse(n.pads.len()), name, NetId(i as u32))).collect();
    nets.sort();
    nets.into_iter().map(|n| n.2).collect::<Vec<_>>().into_iter()
}

/// Areas up to the edge of the board, each on a layer for a net.
fn whole(board: &Board, areas: &[(Layer, NetId)]) -> Vec<(Layer, NetId, PolySet)> {
    let area = board_area(board, CURVES).area;
    areas.iter().map(|&(layer, net)| (layer, net, area.clone())).collect()
}

/// The text of an area. One with a higher rank goes first where two overlap. `thin` is the gap to others and the
/// thinnest copper.
pub(crate) fn zone(layer: Layer, outline: &[Pt], rank: u32, thin: f64) -> String {
    let points: String = outline.iter().map(|p| format!("(xy {} {})", format_mm(p.x), format_mm(p.y))).collect();
    let priority = if rank > 0 { format!(" (priority {rank})") } else { String::new() };
    format!(
        "(zone (net 0) (net_name \"\") (layer \"{}\") (hatch edge 0.5){priority} \
         (connect_pads (clearance {thin})) (min_thickness {thin}) \
         (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) (polygon (pts {points})))",
        layer.name()
    )
}

/// Lays areas, each on a layer for a net. Where two overlap, the later one goes first.
fn lay(board: &mut Board, roles: &Roles, areas: &[(Layer, NetId, PolySet)]) -> Result<bool, EditError> {
    let outlines = |(layer, net, area): &(Layer, NetId, PolySet)| -> Vec<(Layer, NetId, Ring)> {
        area.polygons.iter().map(|p| (*layer, *net, p.outline.clone())).collect()
    };
    let outlines: Vec<_> = areas.iter().flat_map(outlines).collect();
    if outlines.is_empty() {
        return Ok(false);
    }
    let thin = thin(board, roles, via_width(board));
    let names = board.nets.clone();
    let mut ranks: HashMap<Layer, u32> = HashMap::new();
    board.edit("Add ground", |e| {
        for (layer, net, points) in &outlines {
            let rank = ranks.entry(*layer).or_default();
            let node = e.add(&zone(*layer, points, *rank, thin))?;
            *rank += 1;
            e.set_net(node, &names[net.0 as usize])?;
        }
        Ok(())
    })?;
    Ok(true)
}
