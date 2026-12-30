//! Takes nets of pairs apart where their lines have open ends.
//!
//! The router joins what is still apart in a net wherever that is shortest. So a pad may be joined to
//! the middle of a line that starts further on, or to the pad at its other end, and what was meant to
//! lie side by side hangs loose. Here, each open end becomes a net of its own: the pad, and the last bit
//! of the line. The rest of the line is another one, with the pad that it does start at and all pads that
//! no line leads to.

use crate::solid::{Part, Solid, point_to_side};
use crate::task::Task;
use crate::world::Piece;
use ecad_geom::Vec2;
use std::collections::HashSet;

/// A line of a pair between two pads.
#[derive(Clone, Debug)]
pub struct Line {
    pub net: u32,
    /// The middles of the pads.
    pub pads: [Vec2; 2],
    /// The bits at open ends, which tracks from the pads still have to get to.
    pub ends: [Vec<Piece>; 2],
    pub rest: Vec<Piece>,
}

impl Task {
    /// The number that a net has on the board.
    pub fn on_board(&self, net: u32) -> u32 {
        self.nets[net as usize].part_of.unwrap_or(net)
    }

    /// Makes nets of what is at open ends of lines. `lines` are all lines of these nets.
    pub fn take_apart(&mut self, lines: &[Line]) {
        let mut nets: Vec<u32> = lines.iter().filter(|l| l.ends.iter().any(|e| !e.is_empty())).map(|l| l.net).collect();
        nets.sort_unstable();
        nets.dedup();
        let mut made: Vec<(u32, Vec<(Vec2, u32)>)> = Vec::new();
        for net in nets {
            let own: Vec<&Line> = lines.iter().filter(|l| l.net == net).collect();
            made.push((net, self.take_net_apart(net, &own)));
        }
        // Lines that belong together may be close to each other at the same end.
        for (net, parts) in &made {
            let Some(partner) = self.nets[*net as usize].partner.as_ref().map(|p| p.net) else { continue };
            let others = made.iter().find(|m| m.0 == partner).map_or(&[][..], |m| &m.1);
            for (at, part) in parts {
                let near = others.iter().min_by(|a, b| (a.0 - *at).length().total_cmp(&(b.0 - *at).length()));
                if let (Some((_, other)), Some(p)) = (near, self.nets[*part as usize].partner.as_mut()) {
                    p.net = *other;
                }
            }
        }
    }

    /// Gives the pads that lines end at and the nets that they are in now.
    fn take_net_apart(&mut self, net: u32, lines: &[&Line]) -> Vec<(Vec2, u32)> {
        let key = |a: Vec2, b: Vec2| (a.round().min(b.round()), a.round().max(b.round()));
        let keys = |pieces: &[Piece]| pieces.iter().map(|p| key(p.a, p.b)).collect::<HashSet<_>>();
        let is_of = |solid: &Solid, keys: &HashSet<_>| matches!(solid.parts[..], [Part::Bar { a, b, .. }] if keys.contains(&key(a, b)));
        let pins: Vec<u32> = std::mem::take(&mut self.nets[net as usize].pins);
        let pad_at = |at: Vec2| {
            let pads = (0..pins.len()).filter(|&i| self.pins[pins[i] as usize].is_pad);
            let far = |i: usize| (self.pins[pins[i] as usize].center - at).length();
            pads.min_by(|&a, &b| far(a).total_cmp(&far(b)))
        };
        // The part that each pin is in, by the number of one of its pins.
        let mut part_of: Vec<usize> = (0..pins.len()).collect();
        let join = |part_of: &mut Vec<usize>, a: usize, b: usize| {
            let (from, to) = (part_of[a], part_of[b]);
            part_of.iter_mut().filter(|p| **p == from).for_each(|p| *p = to);
        };
        let mut is_set = vec![false; pins.len()];
        let mut rests: Vec<(usize, &[Piece])> = Vec::new();
        for l in lines {
            let [Some(a), Some(b)] = l.pads.map(pad_at) else { continue };
            (is_set[a], is_set[b]) = (true, true);
            let mut all_of = |part_of: &mut Vec<usize>, pieces: &[Piece]| {
                let keys = keys(pieces);
                let own = |&i: &usize| !self.pins[pins[i] as usize].is_pad && self.pins[pins[i] as usize].copper.iter().any(|c| is_of(&c.1, &keys));
                let own: Vec<usize> = (0..pins.len()).filter(own).collect();
                own.iter().for_each(|&i| (is_set[i], _) = (true, join(part_of, i, own[0])));
                own.first().copied()
            };
            let rest = all_of(&mut part_of, &l.rest);
            for (pad, end) in [a, b].into_iter().zip(&l.ends) {
                let tail = all_of(&mut part_of, end);
                if let Some(i) = tail.or(rest) {
                    join(&mut part_of, i, pad);
                }
            }
            match rest {
                Some(i) => rests.push((i, &l.rest)),
                None => join(&mut part_of, a, b),
            }
        }
        // What is joined to one of these pads already.
        for i in 0..pins.len() {
            let group = self.pins[pins[i] as usize].group;
            if !is_set[i] && let Some(k) = (0..pins.len()).find(|&k| is_set[k] && self.pins[pins[k] as usize].is_pad && self.pins[pins[k] as usize].group == group) {
                join(&mut part_of, i, k);
                is_set[i] = true;
            }
        }
        // All others may join the nearest line anywhere, so that they do not have to get to its pads.
        let center = |i: usize| self.pins[pins[i] as usize].center;
        for i in (0..pins.len()).filter(|&i| !is_set[i]) {
            let far = |rest: &[Piece]| rest.iter().map(|p| point_to_side(center(i), p.a, p.b)).fold(f64::INFINITY, f64::min);
            if let Some((k, _)) = rests.iter().min_by(|a, b| far(a.1).total_cmp(&far(b.1))) {
                join(&mut part_of, i, *k);
            }
        }
        // Pads that are close to each other have no line between them, but still have to be joined.
        let mut seen_as = part_of.clone();
        for l in lines {
            if let [Some(a), Some(b)] = l.pads.map(pad_at) {
                join(&mut seen_as, a, b);
            }
        }
        loop {
            let pairs = (0..pins.len()).flat_map(|a| (0..a).map(move |b| (a, b))).filter(|&(a, b)| seen_as[a] != seen_as[b]);
            let far = |&(a, b): &(usize, usize)| (center(a) - center(b)).length();
            let Some((a, b)) = pairs.min_by(|x, y| far(x).total_cmp(&far(y))) else { break };
            join(&mut part_of, a, b);
            join(&mut seen_as, a, b);
        }
        let mut parts = part_of.clone();
        parts.sort_unstable();
        parts.dedup();
        let first = self.nets.len() as u32;
        let number = |part: usize| match parts.iter().position(|&p| p == part) {
            Some(0) | None => net,
            Some(k) => first + k as u32 - 1,
        };
        self.nets[net as usize].part_of = Some(net);
        for &part in parts.iter().skip(1) {
            debug_assert_eq!(number(part), self.nets.len() as u32);
            let new = crate::task::Net { pins: Vec::new(), ..self.nets[net as usize].clone() };
            self.nets.push(new);
        }
        // What is in the way belongs to the pin that it is at.
        const FAR: f64 = 1e9;
        let far = |solid: &Solid, i: usize| {
            let pin = &self.pins[pins[i] as usize];
            (solid.distance(pin.center, FAR), (solid.bounds.min.vec() + solid.bounds.max.vec()).scaled(0.5) - pin.center)
        };
        for t in self.things.iter_mut().filter(|t| t.net == net) {
            let nearest = (0..pins.len()).map(|i| (far(&t.solid, i), i)).min_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.length().total_cmp(&b.0.1.length())));
            if let Some((_, i)) = nearest {
                t.net = number(part_of[i]);
            }
        }
        let out = lines.iter().flat_map(|l| l.pads).filter_map(|at| Some((at, number(part_of[pad_at(at)?])))).collect();
        for (i, &p) in pins.iter().enumerate() {
            let to = number(part_of[i]);
            self.nets[to as usize].pins.push(p);
            self.pins[p as usize].net = to;
        }
        out
    }
}
