//! Parts of a board going to their new places, each with its tracks.

use crate::{Thing, lies_on};
use ecad_arrange::labels::body;
use ecad_board::{Board, Edit, EditError, Footprint, Layer, NetId};
use ecad_geom::{Angle, Nm, Pt, Rect, pt};
use ecad_route::{Place, Pose, Router, Settings};
use ecad_rules::Rules;
use ecad_sexpr::NodeId;
use ecad_shape::Places;
use ecad_shape::item::drawing;
use std::collections::HashSet;
use std::time::Duration;

/// How exact arcs of a courtyard are.
const ROUGH: Nm = 10_000;
/// The room around a part that has no courtyard.
const MARGIN: Nm = 250_000;

/// Something that goes somewhere.
#[derive(Clone, Copy, Debug)]
pub struct Move {
    pub node: NodeId,
    pub by: Pt,
}

/// The board afterwards.
pub struct Done {
    pub board: Board,
    /// Where a track found no way.
    pub open: Vec<(NetId, Pt)>,
}

/// Where a part is.
pub fn place_of(f: &Footprint) -> Thing {
    let sides = body(f);
    let mut face = sides[usize::from(f.side == Layer::B_CU)];
    if face.is_empty() {
        face = sides[0].union(sides[1]);
    }
    if face.is_empty() {
        face = Rect::of([f.transform.translate]);
    }
    let mut room = Rect::EMPTY;
    let mut on = [false; 2];
    for s in &f.shapes {
        for (side, layer) in [Layer::F_COURTYARD, Layer::B_COURTYARD].into_iter().enumerate() {
            if s.layers.contains(layer) {
                on[side] = true;
                room = drawing(&s.geometry, 0, false, ROUGH).iter().fold(room, |a, s| a.union(s.bounds()));
            }
        }
    }
    if room.is_empty() {
        room = face.grown(MARGIN);
        on = [f.side != Layer::B_CU, f.side == Layer::B_CU];
        // Pins go through to the other side.
        if !sides[0].is_empty() && !sides[1].is_empty() {
            on = [true; 2];
        }
    }
    Thing { face, room: room.union(face), sides: on, is_fixed: f.locked }
}

/// Which of these parts lie on another one now and did not before: both names.
pub fn bumps(before: &Board, now: &Board, moved: &[NodeId]) -> Vec<(String, String)> {
    let places = |b: &Board| b.footprints.iter().map(|f| (f.node, place_of(f))).collect::<Vec<_>>();
    let pairs = |b: &Board| {
        let all = places(b);
        let mut out = Vec::new();
        for (i, a) in all.iter().enumerate().filter(|(_, a)| moved.contains(&a.0)) {
            for (j, b) in all.iter().enumerate() {
                let is_twice = moved.contains(&b.0) && j <= i;
                if !is_twice && i != j && lies_on(&a.1, &b.1) {
                    out.push((a.0, b.0));
                }
            }
        }
        out
    };
    let old: HashSet<_> = pairs(before).into_iter().collect();
    let name = |n: NodeId| {
        let f = now.footprints.iter().find(|f| f.node == n);
        f.map_or(String::new(), |f| f.reference().to_owned())
    };
    let new = pairs(now).into_iter().filter(|p| !old.contains(p));
    new.map(|(a, b)| (name(a), name(b))).collect()
}

/// Moves all of these in this order, as one change with this name. With `settings`, tracks go along and
/// others make way.
pub fn move_all(
    board: &Board,
    moves: &[Move],
    label: &str,
    settings: Option<&Settings>,
    patience: Duration,
) -> Result<Done, EditError> {
    let mut out = Done { board: board.clone(), open: Vec::new() };
    // Neighbours that go the same way go together.
    for (i, all) in moves.chunk_by(|a, b| a.by == b.by).enumerate() {
        let (by, nodes) = (all[0].by, all.iter().map(|m| m.node).collect::<Vec<_>>());
        let settings = settings.filter(|_| has_tracks(&out.board, &nodes));
        let mut changes = None;
        if let Some(settings) = settings {
            let b = &out.board;
            let rules = Rules::load(b, &Places::new(b));
            let places = Places::with_rules(b, &rules);
            let mut router = Router::new(rules.on(b, &places), settings.clone());
            let at = |i: usize| i as u32;
            let parts = (0..b.footprints.len()).filter(|&i| nodes.contains(&b.footprints[i].node)).map(at);
            let vias = (0..b.vias.len()).filter(|&i| nodes.contains(&b.vias[i].node)).map(at).map(Place::Via);
            let (parts, others): (Vec<u32>, Vec<Place>) = (parts.collect(), vias.collect());
            let about = b.footprints.iter().find(|f| nodes.contains(&f.node)).map_or(pt(0, 0), |f| f.transform.translate);
            router.start_carry(&parts, &others);
            router.carry_to(&Pose { about, is_flipped: false, turn: Angle::ZERO, by }, patience);
            out.open.extend(router.open_ends());
            changes = Some(router.changes());
        }
        let go = |e: &mut Edit| {
            if let Some(changes) = &changes {
                // They are numbered as on the board now, so they come first.
                changes.apply(e)?;
            }
            e.translate(&nodes, by)
        };
        match i {
            0 => out.board.edit(label, go)?,
            _ => out.board.edit_along(label, go)?,
        }
    }
    Ok(out)
}

/// Whether anything of copper is joined to these.
fn has_tracks(board: &Board, nodes: &[NodeId]) -> bool {
    let pads = board.footprints.iter().filter(|f| nodes.contains(&f.node)).flat_map(|f| &f.pads);
    let vias = board.vias.iter().filter(|v| nodes.contains(&v.node));
    let nets: HashSet<NetId> = pads.map(|p| p.net).chain(vias.map(|v| v.net)).filter(|n| *n != NetId::NONE).collect();
    !board.tracks.is_empty() && board.tracks.iter().any(|t| nets.contains(&t.net))
}
