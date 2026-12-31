//! What is where something else is already. The bodies themselves are compared, not the boxes around them.

use crate::body::Body;
use crate::stand::Stood;
use ecad_product::{Finding, Level, Place as Spotted, Whole};
use ecad_space::vector::depth;
use ecad_space::{LITTLE, Thing as Solid, clash};
use std::sync::Arc;

/// No more than this many are told of one pair of boards.
const MOST: usize = 12;

/// A part, or the board itself.
struct Thing<'a> {
    board: usize,
    /// `None` for the board.
    footprint: Option<usize>,
    body: &'a Body,
    solid: Solid<'a>,
}

impl Thing<'_> {
    fn name(&self) -> Option<&str> {
        Some(self.body.board.footprints[self.footprint?].reference())
    }
}

fn things<'a>(bodies: &'a [Option<Arc<Body>>], stood: &Stood) -> Vec<Vec<Thing<'a>>> {
    let one = |board: usize| {
        let (Some(body), Some(place)) = (bodies[board].as_deref(), stood.places[board]) else { return Vec::new() };
        let mut out = vec![Thing { board, footprint: None, body, solid: Solid::board(&body.space, place) }];
        let mut last = None;
        for p in body.space.parts.iter().filter(|p| !p.is_left_out) {
            let footprint = p.footprint as usize;
            if last.replace(footprint) == Some(footprint) {
                continue;
            }
            if let Some(solid) = Solid::part(&body.space.parts, footprint, &body.shelf, place) {
                out.push(Thing { board, footprint: Some(footprint), body, solid });
            }
        }
        out
    };
    (0..bodies.len()).map(one).collect()
}

/// Parts and boards that are in the same place as something of another board.
pub fn clashes(whole: &Whole, bodies: &[Option<Arc<Body>>], stood: &Stood) -> Vec<Finding> {
    let all = things(bodies, stood);
    // A plug may be in the one that it is joined to, and may touch its board.
    let plugs = |a: &Thing, b: &Thing| {
        whole.links.iter().zip(&stood.joints).any(|(l, joint)| {
            let (Some([x, y]), Some(_)) = (l.ends, joint) else { return false };
            let is = |t: &Thing, e: (usize, usize)| {
                t.board == e.0 && t.footprint.is_none_or(|_| whole.part(e).is_some_and(|p| Some(&*p.reference) == t.name()))
            };
            (a.footprint.is_some() || b.footprint.is_some()) && (is(a, x) && is(b, y) || is(a, y) && is(b, x))
        })
    };
    let mut out = Vec::new();
    for i in 0..all.len() {
        for k in i + 1..all.len() {
            let mut found: Vec<(f32, &Thing, &Thing)> = Vec::new();
            for a in &all[i] {
                for b in &all[k] {
                    if depth(a.solid.room, b.solid.room) >= LITTLE
                        && !plugs(a, b)
                        && let Some(deep) = clash(&a.solid, &b.solid)
                    {
                        found.push((deep, a, b));
                    }
                }
            }
            found.sort_by(|a, b| b.0.total_cmp(&a.0));
            let joint = whole.links.iter().zip(&stood.joints).position(|(l, joint)| {
                joint.is_some() && l.ends.is_some_and(|[a, b]| [a.0, b.0] == [i, k] || [a.0, b.0] == [k, i])
            });
            let more = found.len().saturating_sub(MOST);
            for (n, (deep, a, b)) in found.into_iter().take(MOST).enumerate() {
                let mut f = says(whole, stood, joint, deep, a, b);
                if n + 1 == MOST && more > 0 {
                    f.says = format!("{}, and {more} more like this between the two boards", f.says);
                }
                out.push(f);
            }
        }
    }
    out
}

fn says(whole: &Whole, stood: &Stood, joint: Option<usize>, deep: f32, a: &Thing, b: &Thing) -> Finding {
    let name = |t: &Thing| match t.name() {
        Some(part) => format!("{part} of {}", whole.name(t.board)),
        None => format!("the board {}", whole.name(t.board)),
    };
    // The one with a name of its own comes first.
    let (a, b) = if a.footprint.is_none() { (b, a) } else { (a, b) };
    let gap = joint.and_then(|j| stood.joints[j]).and_then(|j| Some((j.gap?, j.is_guess)));
    let is_guess = [a, b].iter().any(|t| t.footprint.is_some_and(|f| t.body.is_guess(f))) || gap.is_some_and(|g| g.1);
    let is_laid = joint.is_none() && [a, b].iter().any(|t| whole.product.boards[t.board].spot.is_none());
    let place = |t: &Thing| Some((t.board, Spotted::Part(t.name()?.to_owned())));
    let help = match gap {
        Some((gap, _)) => format!("The boards are {gap:.1} mm apart. Move one of the two, or take plugs that are at least {deep:.1} mm higher"),
        None if is_laid => "Say where the boards are in the case".to_owned(),
        None => format!("Move one of the two by {deep:.1} mm"),
    };
    let help = if is_guess { format!("{help}. Part of this is an estimate: a field Height on the part, or the distance of the boards, makes it sure") } else { help };
    let first = name(a);
    let first = first[..1].to_uppercase() + &first[1..];
    let key = format!("clash: {} – {}", name(a), name(b));
    Finding {
        level: if is_guess || is_laid { Level::Doubt } else { Level::Wrong },
        kind: "clash",
        link: joint,
        says: format!("{first} and {} are in the same place, {deep:.1} mm deep", name(b)),
        help,
        places: [a, b].into_iter().filter_map(place).collect(),
        wires: Vec::new(),
        fix: None,
        is_accepted: whole.product.accepted.contains(&key),
        key,
    }
}
