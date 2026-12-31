//! Cuts loose ends off, and takes away vias that join nothing.
//!
//! They are left where a way was moved after others had come to it, or where a track ends in a plane that has no copper
//! there once it is filled. They do nothing but catch noise, and KiCad complains about them.

use crate::solid::{closest, point_to_side, side_to_side};
use crate::task::Task;
use crate::{Copper, NewTrack, NewVia, Open};
use ecad_board::{Board, Layer, NetId, ViaKind};
use ecad_geom::Vec2;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

/// Less than this is no end.
const SLACK: f64 = 2_000.0;

/// What the ends may be at besides the pads.
pub struct Around<'a> {
    /// The tracks and vias that were there before.
    pub board: Option<&'a Board>,
    /// Whether an area has copper somewhere.
    pub is_plane: &'a (dyn Fn(NetId, Layer, Vec2) -> bool + Sync),
    /// Nets in which something is missing keep what they have.
    pub open: &'a [Open],
}

impl Around<'_> {
    /// Whether round copper reaches into an area. What joins a pad with an area often ends right at its edge.
    fn touches_plane(&self, net: NetId, layer: Layer, at: Vec2, half: f64) -> bool {
        const AROUND: usize = 8;
        let ring = (0..AROUND).map(|k| {
            let turn = k as f64 * std::f64::consts::TAU / AROUND as f64;
            at + Vec2::new(turn.cos(), turn.sin()).scaled(0.9 * half)
        });
        std::iter::once(at).chain(ring).any(|p| (self.is_plane)(net, layer, p))
    }
}

/// Cuts them off `copper`. Of its tracks, only the first `count` may change, and only then the vias, if these are all.
/// Tells how many have changed.
pub fn trim(task: &Task, copper: &mut Copper, count: usize, around: &Around<'_>) -> usize {
    let mut nets: BTreeMap<NetId, Own> = BTreeMap::new();
    for (i, t) in copper.tracks.iter().enumerate() {
        nets.entry(t.net).or_default().tracks.push((t.clone(), (i < count).then_some(i)));
    }
    let are_all = count == copper.tracks.len();
    for (i, v) in copper.vias.iter().enumerate() {
        nets.entry(v.net).or_default().vias.push((v.clone(), are_all.then_some(i)));
    }
    around.open.iter().for_each(|o| drop(nets.remove(&o.net)));
    if let Some(board) = around.board {
        for t in &board.tracks {
            // Nothing here knows where on a bow something is.
            if t.mid.is_some() {
                nets.remove(&t.net);
            } else if let Some(own) = nets.get_mut(&t.net) {
                own.tracks.push((NewTrack { a: t.start, b: t.end, width: t.width, layer: t.layer, net: t.net }, None));
            }
        }
        for v in &board.vias {
            let short = (v.kind != ViaKind::Through).then_some((v.top, v.bottom, v.kind));
            let via = NewVia { at: v.position, width: v.largest_size(), drill: v.drill, net: v.net, in_pad: None, short };
            nets.entry(v.net).and_modify(|own| own.vias.push((via, None)));
        }
        let shapes = board.shapes.iter().chain(board.footprints.iter().flat_map(|f| &f.shapes));
        shapes.filter(|s| s.net != NetId::NONE).for_each(|s| drop(nets.remove(&s.net)));
    }
    for (i, p) in task.pins.iter().enumerate().filter(|p| p.1.is_pad) {
        nets.entry(NetId(task.on_board(p.net))).and_modify(|own| own.pads.push(i));
    }
    let changes: Vec<(usize, Option<NewTrack>, bool)> = nets.into_par_iter().flat_map_iter(|(_, own)| own.trimmed(task, around)).collect();
    let (mut no_tracks, mut no_vias) = (BTreeSet::new(), BTreeSet::new());
    for (i, track, is_via) in &changes {
        match track {
            Some(t) => copper.tracks[*i] = t.clone(),
            None => drop(if *is_via { &mut no_vias } else { &mut no_tracks }.insert(*i)),
        }
    }
    let mut i = 0..;
    copper.tracks.retain(|_| !no_tracks.contains(&i.next().unwrap()));
    let mut i = 0..;
    copper.vias.retain(|_| !no_vias.contains(&i.next().unwrap()));
    changes.len()
}

/// The copper of a net, each piece with its place in the list if it may change.
#[derive(Default)]
struct Own {
    tracks: Vec<(NewTrack, Option<usize>)>,
    vias: Vec<(NewVia, Option<usize>)>,
    pads: Vec<usize>,
}

impl Own {
    /// What becomes of tracks and vias, by their places. Nothing if they go, and then whether it is a via.
    fn trimmed(mut self, task: &Task, around: &Around<'_>) -> Vec<(usize, Option<NewTrack>, bool)> {
        let mut out = BTreeMap::new();
        let depth = |l: Layer| task.layers.iter().position(|o| *o == l).unwrap_or(0);
        // One that goes may leave another one with a loose end.
        loop {
            let mut has_changed = false;
            let mut i = 0;
            while i < self.tracks.len() {
                let (track, place) = &self.tracks[i];
                let joints = place.and_then(|p| Some((p, self.joints(i, depth(track.layer), task, around)?)));
                let Some((place, (first, last))) = joints else {
                    i += 1;
                    continue;
                };
                has_changed = true;
                if last - first <= SLACK {
                    self.tracks.swap_remove(i);
                    out.insert((false, place), None);
                } else {
                    let t = &mut self.tracks[i].0;
                    let (from, to) = (t.a.vec(), t.b.vec());
                    let long = (to - from).length();
                    let at = |at: f64| (from + (to - from).scaled(at / long)).round();
                    (t.a, t.b) = (if first <= SLACK { t.a } else { at(first) }, if last >= long - SLACK { t.b } else { at(last) });
                    out.insert((false, place), Some(t.clone()));
                    i += 1;
                }
            }
            let is_loose = |v: &(NewVia, Option<usize>)| v.1.is_some() && !self.joins(&v.0, task, around);
            let loose: Vec<usize> = (0..self.vias.len()).filter(|&i| is_loose(&self.vias[i])).collect();
            for i in loose.into_iter().rev() {
                has_changed = true;
                out.insert((true, self.vias.swap_remove(i).1.unwrap()), None);
            }
            if !has_changed {
                return out.into_iter().map(|((is_via, i), t)| (i, t, is_via)).collect();
            }
        }
    }

    /// The first and the last place on a track where something of its net is, if one of its ends is loose. The same place twice
    /// if it only touches one thing, which it cannot join with anything.
    fn joints(&self, i: usize, layer: usize, task: &Task, around: &Around<'_>) -> Option<(f64, f64)> {
        let t = &self.tracks[i].0;
        let half = t.width as f64 / 2.0;
        let (from, to) = (t.a.vec(), t.b.vec());
        let long = (to - from).length();
        let (mut first, mut last) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut add = |at: f64| (first, last) = (first.min(at), last.max(at));
        let mut things = 0;
        let along = |p: Vec2| {
            let at = closest(p, from, to);
            ((at - from).length(), (p - at).length())
        };
        for (_, (o, _)) in self.tracks.iter().enumerate().filter(|(k, o)| *k != i && o.0.layer == t.layer) {
            let (a, b, other) = (o.a.vec(), o.b.vec(), o.width as f64 / 2.0);
            if side_to_side(from, to, a, b) > half + other {
                continue;
            }
            things += 1;
            let mut is_known = false;
            for (at, far) in [a, b].map(along) {
                if far <= half {
                    add(at);
                    is_known = true;
                }
            }
            for (at, end) in [(0.0, from), (long, to)] {
                if point_to_side(end, a, b) <= other {
                    add(at);
                    is_known = true;
                }
            }
            if !is_known {
                add(meeting(from, to, a, b));
            }
        }
        for v in self.vias.iter().map(|v| &v.0).filter(|v| v.layers(task) >> layer & 1 == 1) {
            let (at, far) = along(v.at.vec());
            if far <= v.width as f64 / 2.0 + half {
                things += 1;
                add(at);
            }
        }
        /// Two places on a track that are looked at are not further apart, in nanometres.
        const STEP: f64 = 20_000.0;
        let steps = (long / STEP).ceil().clamp(1.0, 400.0) as usize;
        let at = |k: usize| long * k as f64 / steps as f64;
        let place = |k: usize| if long > 0.0 { from + (to - from).scaled(k as f64 / steps as f64) } else { from };
        for copper in self.pads.iter().flat_map(|&p| &task.pins[p].copper).filter(|c| c.0 >> layer & 1 == 1) {
            if copper.1.distance_to_line(from, to, half + 1.0) <= half {
                things += 1;
                (0..=steps).filter(|&k| copper.1.distance(place(k), half + 1.0) <= half).for_each(|k| add(at(k)));
            }
        }
        let is_plane = |k: &usize| around.touches_plane(t.net, t.layer, place(*k), half);
        if first > SLACK || last < long - SLACK {
            let in_plane = (0..=steps).find(is_plane).into_iter().chain((0..=steps).rev().find(is_plane));
            in_plane.for_each(|k| {
                (first, last) = (first.min(at(k)), last.max(at(k)));
                things += 1;
            });
        }
        let is_loose = first > SLACK || last < long - SLACK;
        is_loose.then_some(if things > 1 { (first, last) } else { (0.0, 0.0) })
    }

    /// Whether a via joins anything.
    fn joins(&self, v: &NewVia, task: &Task, around: &Around<'_>) -> bool {
        let (at, half, layers) = (v.at.vec(), v.width as f64 / 2.0, v.layers(task));
        let is_on = |l: Layer| task.layers.iter().position(|o| *o == l).is_some_and(|l| layers >> l & 1 == 1);
        let tracks = self.tracks.iter().filter(|t| is_on(t.0.layer) && point_to_side(at, t.0.a.vec(), t.0.b.vec()) <= half + t.0.width as f64 / 2.0).count();
        let vias = self.vias.iter().filter(|o| o.0 != *v && o.0.layers(task) & layers != 0 && (o.0.at.vec() - at).length() <= half + o.0.width as f64 / 2.0).count();
        let pads = self.pads.iter().filter(|&&p| task.pins[p].copper.iter().any(|c| c.0 & layers != 0 && c.1.distance(at, half + 1.0) <= half)).count();
        let planes = task.layers.iter().filter(|&&l| is_on(l) && around.touches_plane(v.net, l, at, half)).count();
        // A pad that reaches through the board, or that the via itself stands in, is enough for one with an area.
        tracks + vias + pads + planes > 1
    }
}

impl NewVia {
    fn layers(&self, task: &Task) -> u32 {
        let place = |l: Layer| task.layers.iter().position(|o| *o == l).unwrap_or(0);
        self.short.map_or(u32::MAX, |(top, bottom, _)| (place(top)..=place(bottom)).fold(0, |m, l| m | 1 << l))
    }
}

/// How far along the first line two that cross or nearly touch are closest to each other.
fn meeting(from: Vec2, to: Vec2, a: Vec2, b: Vec2) -> f64 {
    let (d, e) = (to - from, b - a);
    let turn = d.cross(e);
    let long = d.length();
    if turn != 0.0 {
        let t = (a - from).cross(e) / turn;
        let u = (a - from).cross(d) / turn;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            return t * long;
        }
    }
    let of_ends = [a, b].map(|p| (point_to_side(p, from, to), (closest(p, from, to) - from).length()));
    let of_own = [(from, 0.0), (to, long)].map(|(p, at)| (point_to_side(p, a, b), at));
    of_ends.into_iter().chain(of_own).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |m| m.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_geom::{Nm, Pt};
    use ecad_rules::Rules;
    use ecad_shape::Places;

    fn at(x: f64, y: f64) -> Pt {
        Pt { x: (x * 1e6) as Nm, y: (y * 1e6) as Nm }
    }

    /// Two pads of net 1 at (2, 5) and (18, 5), and copper of it in between.
    fn trimmed(tracks: &[[f64; 4]], vias: &[(f64, f64)], is_plane: &(dyn Fn(Vec2) -> bool + Sync)) -> (Vec<[Pt; 2]>, usize) {
        let pad = |i: usize, x: f64| format!(
            r#"(footprint "P" (layer "F.Cu") (uuid "f{i}") (at {x} 5) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net "A") (uuid "p{i}")))"#);
        let text = r#"(kicad_pcb (version 20260710) (generator "x") (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
            (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))"#;
        let board = Board::parse(format!("{text}{}{})", pad(0, 2.0), pad(1, 18.0))).unwrap();
        let places = Places::new(&board);
        let task = Task::new(&board, &Rules::load(&board, &places), &places);
        let net = board.nets.iter().position(|n| n == "A").map(|n| NetId(n as u32)).unwrap();
        let track = |t: &[f64; 4]| NewTrack { a: at(t[0], t[1]), b: at(t[2], t[3]), width: 200_000, layer: Layer::F_CU, net };
        let via = |v: &(f64, f64)| NewVia { at: at(v.0, v.1), width: 600_000, drill: 300_000, net, in_pad: None, short: None };
        let mut copper = Copper { tracks: tracks.iter().map(track).collect(), vias: vias.iter().map(via).collect() };
        let is_plane = |_, layer, p| layer == Layer::B_CU && is_plane(p);
        trim(&task, &mut copper, tracks.len(), &Around { board: Some(&board), is_plane: &is_plane, open: &[] });
        (copper.tracks.iter().map(|t| [t.a, t.b]).collect(), copper.vias.len())
    }

    #[test]
    fn loose_ends_go() {
        let nowhere = |_| false;
        let whole = [at(2.0, 5.0), at(18.0, 5.0)];
        // One that goes on past the pad is cut there, and what hangs on it by one end goes with all that hangs on that.
        assert_eq!(trimmed(&[[2.0, 5.0, 18.0, 5.0], [9.0, 5.0, 9.0, 8.0], [9.0, 8.0, 12.0, 8.0]], &[(12.0, 8.0)], &nowhere), (vec![whole], 0));
        // Where others come from the side, the rest goes.
        let bent = [[2.0, 5.0, 12.0, 5.0], [9.0, 5.0, 9.0, 8.0], [9.0, 8.0, 18.0, 8.0], [18.0, 8.0, 18.0, 5.0]];
        let (tracks, _) = trimmed(&bent, &[], &nowhere);
        assert_eq!(tracks[0], [at(2.0, 5.0), at(9.0, 5.0)]);
        assert_eq!(tracks.len(), 4);
        // Those that cross hold each other there.
        let (tracks, _) = trimmed(&[[2.0, 5.0, 10.0, 13.0], [7.0, 12.0, 14.0, 5.0], [14.0, 5.0, 18.0, 5.0]], &[], &nowhere);
        assert_eq!(tracks, [[at(2.0, 5.0), at(8.0, 11.0)], [at(8.0, 11.0), at(14.0, 5.0)], [at(14.0, 5.0), at(18.0, 5.0)]]);
    }

    #[test]
    fn vias_stay_where_an_area_has_copper() {
        let ways = [[2.0, 5.0, 2.0, 8.0], [18.0, 5.0, 18.0, 8.0]];
        let vias = [(2.0, 8.0), (18.0, 8.0)];
        assert_eq!(trimmed(&ways, &vias, &|_| true), (ways.map(|w| [at(w[0], w[1]), at(w[2], w[3])]).to_vec(), 2));
        assert_eq!(trimmed(&ways, &vias, &|p| p.x < 1e7), (vec![[at(2.0, 5.0), at(2.0, 8.0)]], 1));
        // One that only reaches the edge of the copper is enough.
        assert_eq!(trimmed(&ways, &vias, &|p| p.y > 8.2e6).1, 2);
        assert_eq!(trimmed(&ways, &vias, &|p| p.y > 8.4e6).1, 0);
    }
}
