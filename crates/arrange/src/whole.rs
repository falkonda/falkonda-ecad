//! Circuits that are finished in themselves, such as one that was laid out like another or came with its layout from
//! another project. All of its parts and tracks go to their place as one piece.

use crate::Options;
use crate::cover::cover;
use crate::edge::{EdgeWish, far_side};
use crate::labels::names_of;
use crate::plugged::Plugged;
use crate::problem::{BACK, FRONT, POSES, Part, Place, Problem, mirrored, shifted, turned};
use crate::unit::Ride;
use crate::wish::wish;
use ecad_board::{Board, Layer};
use ecad_geom::{Angle, MM, Nm, Rect, pt};
use ecad_poly::{Corners, Fit, PolySet};
use ecad_repeat::{Whole, wholes};
use ecad_roles::Roles;
use ecad_rules::Item;
use ecad_sexpr::NodeId;
use ecad_shape::item::{self, Outlines, drawing, ring_of};
use std::collections::{HashMap, HashSet};

const MAX_ERROR: Nm = 10_000;
/// Gaps in a circuit that are narrower than twice this are of no use to other parts.
const NARROW: Nm = MM;
/// What a finished circuit takes of a new board, compared with its own area: it has its tracks already.
const ROOM: f64 = 1.15;
/// So far behind the others the opening of a connector may lie and still be at the edge.
const BEHIND: Nm = MM;

/// One of them, as the search needs it.
#[derive(Clone, Debug)]
pub struct Piece {
    pub name: String,
    pub kind: usize,
    /// Places in the list of parts, and the one that says where all go.
    pub parts: Vec<usize>,
    pub lead: usize,
    /// Its tracks and so on.
    pub copper: Vec<NodeId>,
    /// What its tracks and areas take on the front and the back, where it stands now, and what its names do.
    room: [PolySet; 2],
    print: [PolySet; 2],
}

/// Finds those that may move, and gives the board without their copper.
pub(crate) fn pieces(board: &Board, roles: &Roles, options: &Options, gap: Nm) -> Option<(Vec<Piece>, Board)> {
    if options.keep_angles || options.splits || board.tracks.is_empty() {
        return None;
    }
    let may_go = |w: &Whole| {
        let nodes = || w.parts.iter().map(|&p| board.footprints[p].node);
        let is_meant = options.only.as_ref().is_none_or(|o| nodes().all(|n| o.contains(&n)));
        let is_kept = nodes().any(|n| options.stay.contains(&n));
        // A person who wants two of them at places of their own, or one on the other side, wants another layout.
        let wishes: Vec<_> = w.parts.iter().filter_map(|&p| Some((&board.footprints[p], wish(&board.footprints[p])?.ok()?))).collect();
        let is_same = wishes.iter().all(|(f, wish)| {
            let side = usize::from(f.side == Layer::B_CU);
            let turned = wish.turned.is_some_and(|a| (a - f.transform.rotate.0).rem_euclid(90.0) != 0.0);
            wish.side.is_none_or(|s| s == side) && !turned
        });
        is_meant && !is_kept && is_same && wishes.iter().filter(|w| w.1.spot.is_some()).count() < 2
    };
    let all: Vec<Whole> = wholes(board, roles).into_iter().filter(may_go).collect();
    if all.is_empty() {
        return None;
    }
    let outlines = Outlines::without_rules(board, MAX_ERROR);
    let mut out: Vec<Piece> = Vec::new();
    for w in all {
        let copper: HashSet<NodeId> = w.others.iter().copied().collect();
        let [room, print] = room(board, &outlines, &w, &copper, gap);
        out.push(Piece { room, print, name: w.name, kind: w.kind, lead: w.parts[0], parts: w.parts, copper: w.others });
    }
    let gone: Vec<NodeId> = out.iter().flat_map(|p| p.copper.iter().copied()).collect();
    let mut bare = board.clone();
    bare.edit("Take up", |e| e.delete(&gone)).ok()?;
    Some((out, bare))
}

/// The room of all that belongs to a circuit beside its parts: of copper, and of what is printed.
fn room(board: &Board, outlines: &Outlines, w: &Whole, own: &HashSet<NodeId>, gap: Nm) -> [[PolySet; 2]; 2] {
    let mut out: [[PolySet; 2]; 2] = Default::default();
    let mut add = |layer: Layer, area: PolySet| match layer {
        Layer::F_CU => out[0][FRONT].append(area),
        Layer::B_CU => out[0][BACK].append(area),
        Layer::F_SILK | Layer::F_MASK => out[1][FRONT].append(area),
        Layer::B_SILK | Layer::B_MASK => out[1][BACK].append(area),
        // Pins of other parts would go through it.
        l if l.is_copper() => out[0].iter_mut().for_each(|o| o.append(area.clone())),
        _ => {}
    };
    let copper = board.tracks.iter().map(Item::Track).chain(board.vias.iter().map(Item::Via));
    for item in copper.filter(|i| i.node().is_some_and(|n| own.contains(&n))) {
        item.layers(board).iter().filter(|l| l.is_copper()).for_each(|l| add(l, outlines.polygons(item, l, gap, Fit::Outside)));
    }
    for z in board.zones.iter().filter(|z| own.contains(&z.node)) {
        if let Some(outline) = z.outline.first() {
            z.layers.iter().filter(|l| l.is_copper()).for_each(|l| add(l, ring_of(outline).into()));
        }
    }
    let names = w.parts.iter().flat_map(|&p| names_of(&board.footprints[p]));
    for t in names.chain(board.texts.iter().filter(|t| own.contains(&t.node))).filter(|t| t.visible) {
        let around = item::text(t, &t.text, MAX_ERROR).bounds();
        if !around.is_empty() {
            add(t.layer, rectangle(around));
        }
    }
    for s in board.shapes.iter().filter(|s| own.contains(&s.node)) {
        let around = drawing(&s.geometry, s.width, false, MAX_ERROR).iter().fold(Rect::EMPTY, |a, s| a.union(s.bounds()));
        if !around.is_empty() {
            s.layers.iter().for_each(|l| add(l, rectangle(around)));
        }
    }
    out.iter_mut().flatten().for_each(PolySet::simplify);
    out
}

fn rectangle(r: Rect) -> PolySet {
    vec![r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)].into()
}

/// Places in the list of parts whose angle has to stay as it is against others.
pub(crate) fn members(pieces: &[Piece]) -> HashSet<usize> {
    pieces.iter().flat_map(|p| p.parts.iter().copied()).collect()
}

/// Makes each circuit one part that leads the others. Those that cannot go as one stay as they are, and are left out.
/// `rows` hold modules, which lie over the board.
pub(crate) fn join(board: &Board, parts: &mut [Part], pieces: Vec<Piece>, rows: &[Plugged], options: &Options, edge_gap: Nm) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    for mut piece in pieces {
        let is_free = |&i: &usize| !parts[i].is_fixed && parts[i].ride.is_none() && (parts[i].home.pose ^ parts[i].start.pose) & 4 == 0;
        if !piece.parts.iter().all(is_free) {
            continue;
        }
        for row in rows.iter().filter(|r| r.covers && r.rows.iter().all(|i| piece.parts.contains(i))) {
            let first = &parts[row.rows[0]];
            let over = shifted(&turned(row.over(), usize::from(first.start.pose)), first.start.at);
            piece.print[first.side].append(rectangle(over));
        }
        join_one(board, parts, &mut piece, options, edge_gap);
        piece.parts.iter().for_each(|&i| parts[i].whole = Some(out.len() as u32));
        out.push(piece);
    }
    out
}

/// How one part lies against another one, as both stand now.
fn ride(parts: &[Part], lead: usize, i: usize) -> Ride {
    let (on, own) = (parts[lead].start, parts[i].start);
    let turn = Angle(-90.0 * f64::from(on.pose & 3));
    Ride::new(lead, (own.pose + 4 - on.pose) & 3, (own.at - on.at).rotated(turn))
}

fn join_one(board: &Board, parts: &mut [Part], piece: &mut Piece, options: &Options, edge_gap: Nm) {
    let has_spot = |p: &Part| p.wish.is_some_and(|w| w.spot.is_some());
    let wished = piece.parts.iter().copied().find(|&i| has_spot(&parts[i]));
    // Which fronts of a connector look out of the circuit, so that it can stand at the edge.
    let open = |i: usize| -> Vec<bool> {
        let Some(edge) = &parts[i].edge else { return Vec::new() };
        let others = piece.parts.iter().filter(|&&o| o != i).map(|&o| {
            let place = ride(parts, i, o).place(Place { at: pt(0, 0), pose: 0 });
            shifted(&parts[o].shapes[usize::from(place.pose)].extent, place.at)
        });
        let others = others.fold(Rect::EMPTY, Rect::union);
        edge.fronts[0].iter().map(|f| {
            let d = crate::edge::direction(f.quarter);
            far_side(&others, f.quarter) <= f.at.x * d.x + f.at.y * d.y + BEHIND
        }).collect()
    };
    let at_edge = piece.parts.iter().copied().filter(|&i| wished.is_none() && open(i).contains(&true));
    let key = |i: usize| parts[i].edge.as_ref().map_or((false, 0), |e| (e.is_facing, (e.weight * 100.0) as i64));
    let at_edge = at_edge.max_by_key(|&i| (key(i), std::cmp::Reverse(i)));
    let largest = || piece.parts.iter().copied().max_by_key(|&i| (parts[i].pads.len(), std::cmp::Reverse(i)));
    let Some(lead) = wished.or(at_edge).or_else(largest) else { return };
    piece.lead = lead;
    if wished.is_none() {
        let is_open = open(lead);
        let keeps = |e: EdgeWish| {
            let fronts: Vec<_> = e.fronts.into_iter().map(|f| f.into_iter().zip(&is_open).filter(|(_, o)| **o).map(|f| f.0).collect::<Vec<_>>()).collect();
            fronts.iter().all(|f| !f.is_empty()).then_some(EdgeWish { fronts, ..e })
        };
        parts[lead].edge = parts[lead].edge.take().and_then(keeps);
    }
    let rides: Vec<(usize, Ride)> = piece.parts.iter().filter(|&&i| i != lead).map(|&i| (i, ride(parts, lead, i))).collect();
    let start = parts[lead].start;
    // From where it stands to the first pose of the part that leads.
    let to_first = |r: &Rect| turned(shifted(r, pt(-start.at.x, -start.at.y)), usize::from((4 - (start.pose & 3)) & 3));
    let bodies = piece.parts.iter().map(|&i| {
        let p = &parts[i];
        p.shapes[usize::from(p.start.pose)].boxes.clone().map(|b| b.iter().map(|r| shifted(r, p.start.at)).collect::<Vec<Rect>>())
    });
    let bodies: Vec<[Vec<Rect>; 2]> = bodies.collect();
    for (i, ride) in rides {
        crate::problem::join(board, parts, i, ride);
    }
    let part = &mut parts[lead];
    let mut taken = [0.0; 2];
    for side in [FRONT, BACK] {
        let copper: Vec<Rect> = piece.room[side].polygons.iter().flat_map(|p| cover(&p.outline)).map(|r| to_first(&r)).collect();
        // With the parts, and without the slits between them.
        let mut whole = piece.room[side].clone();
        whole.append(std::mem::take(&mut piece.print[side]));
        bodies.iter().flat_map(|b| &b[side]).for_each(|r| whole.append(rectangle(*r)));
        whole.inflate_joined(NARROW, Corners::RoundAll, MAX_ERROR);
        whole.inflate(-NARROW, Corners::RoundAll, MAX_ERROR);
        taken[side] = whole.polygons.iter().map(|p| ecad_poly::ring_area(&p.outline).abs()).sum::<f64>() / f64::from(MM).powi(2);
        let boxes: Vec<Rect> = whole.polygons.iter().flat_map(|p| cover(&p.outline)).map(|r| to_first(&r)).collect();
        for pose in 0..POSES {
            let (on, over) = if pose < 4 { (side, false) } else { (1 - side, true) };
            let place = |r: &Rect| turned(if over { mirrored(*r) } else { *r }, pose % 4);
            let shape = &mut part.shapes[pose];
            shape.boxes[on].extend(boxes.iter().map(place));
            shape.boxes[on] = crate::problem::joined(std::mem::take(&mut shape.boxes[on]));
            shape.bounds[on] = shape.boxes[on].iter().fold(shape.bounds[on], |a, b| a.union(*b));
            shape.extent = shape.extent.union(shape.bounds[on]);
            shape.inside.extend(copper.iter().map(|r| (on as u8, place(r).grown(edge_gap))));
        }
    }
    part.area = taken[part.side] * ROOM / options.room.max(ROOM);
    part.flip = None;
}

/// All parts of finished circuits, and what goes along with each: the tracks and so on with the one that leads.
pub(crate) fn carried(problem: &Problem) -> HashMap<NodeId, Vec<NodeId>> {
    let one = |p: &Piece| {
        let copper = |i: usize| if i == p.lead { p.copper.clone() } else { Vec::new() };
        p.parts.iter().map(|&i| (problem.parts[i].node, copper(i))).collect::<Vec<_>>()
    };
    problem.wholes.iter().flat_map(one).collect()
}
