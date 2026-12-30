//! Finds the circuits that are equal to one: other uses of its sheet, and parts that are wired the same way.

use crate::wiring::{Circuit, Wiring, by_number};
use ecad_board::NetId;
use ecad_roles::{Kind, NetKind, PadRef};
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// So much of a circuit has to be there again, so that one with other wiring does not count as the same.
const SHARE_WIRED: (usize, usize) = (3, 4);
const SHARE_SHEET: (usize, usize) = (1, 2);
/// Nets with more pads than this tell little about what belongs together.
const FEW_PADS: usize = 8;
/// After so many tries the best match so far has to do.
const STEPS: usize = 20_000;

/// How two parts of a circuit hang together.
#[derive(Clone, Copy)]
enum Link {
    /// By a net: the pad of the known part, and that of the new one.
    Net { from: PadRef, to: PadRef, is_inner: bool },
    /// One belongs beside the other: a capacitor and the pin of its chip.
    Bond { known: PadRef, new: PadRef, is_from: bool, kind: ecad_roles::BondKind },
}

struct Search<'s, 'a> {
    from: &'s Wiring<'a>,
    to: &'s Wiring<'a>,
    set: &'s [usize],
    inner: Vec<bool>,
    /// Which parts are looked for in which order, and how each hangs on those before it.
    order: Vec<(usize, Vec<Link>)>,
    /// Parts by their look.
    alike: HashMap<&'s str, Vec<usize>>,
    blocked: &'s HashSet<usize>,
    steps: usize,
    best: (usize, i64, Vec<Option<usize>>),
}

/// A pad by its number and by its place among those of the same number.
fn pad_name<'a>(w: &'a Wiring, r: PadRef) -> (&'a str, usize) {
    let pads = &w.roles.parts[r.part as usize].pads;
    let number = pads[r.pad as usize].number.as_str();
    (number, pads[..r.pad as usize].iter().filter(|p| p.number == number).count())
}

impl<'s, 'a> Search<'s, 'a> {
    fn new(from: &'s Wiring<'a>, set: &'s [usize], to: &'s Wiring<'a>, known: &[Option<usize>], blocked: &'s HashSet<usize>) -> Self {
        let inner = from.inner(set);
        let slot: HashMap<usize, usize> = set.iter().enumerate().map(|(s, &p)| (p, s)).collect();
        // All links between two parts of the circuit, by the one that they lead to.
        let mut links: Vec<Vec<(usize, Link)>> = vec![Vec::new(); set.len()];
        for (n, net) in from.roles.nets.iter().enumerate() {
            let is_signal = net.kind == NetKind::Signal && net.pads.len() <= FEW_PADS;
            if !inner[n] && !is_signal {
                continue;
            }
            let own: Vec<(usize, PadRef)> = net.pads.iter().filter_map(|r| Some((*slot.get(&(r.part as usize))?, *r))).collect();
            for &(a, from) in &own {
                for &(b, to) in own.iter().filter(|(b, _)| *b != a) {
                    links[b].push((a, Link::Net { from, to, is_inner: inner[n] }));
                }
            }
        }
        for bond in &from.roles.bonds {
            let (Some(&a), Some(&b)) = (slot.get(&(bond.from.part as usize)), slot.get(&(bond.to.part as usize))) else { continue };
            links[a].push((b, Link::Bond { known: bond.to, new: bond.from, is_from: true, kind: bond.kind }));
            links[b].push((a, Link::Bond { known: bond.from, new: bond.to, is_from: false, kind: bond.kind }));
        }
        let mut done: Vec<bool> = known.iter().map(Option::is_some).collect();
        let mut order = Vec::new();
        let strength = |l: &Link| match l {
            Link::Net { is_inner: true, .. } => 100,
            Link::Bond { .. } => 10,
            Link::Net { .. } => 4,
        };
        while let Some((_, next)) = (0..set.len()).filter(|&s| !done[s]).map(|s| {
            let sum: i32 = links[s].iter().filter(|(a, _)| done[*a]).map(|(_, l)| strength(l)).sum();
            (sum, std::cmp::Reverse(s))
        }).max() {
            let s = next.0;
            order.push((s, links[s].iter().filter(|(a, _)| done[*a]).map(|(_, l)| *l).collect()));
            done[s] = true;
        }
        let mut alike: HashMap<&str, Vec<usize>> = HashMap::new();
        to.looks.iter().enumerate().for_each(|(i, look)| alike.entry(look).or_default().push(i));
        let best = (known.iter().flatten().count(), i64::MIN, known.to_vec());
        Search { from, to, set, inner, order, alike, blocked, steps: 0, best }
    }

    /// How the nets of the circuit are called in the copy, going by the parts that are known.
    fn nets(&self, found: &[Option<usize>]) -> HashMap<NetId, NetId> {
        net_votes(self.from, self.set, self.to, found).into_iter().filter_map(|(n, v)| Some((n, most(&v)?))).collect()
    }

    /// The parts that could stand for this one, the best first. Of several that are wired alike there is
    /// only the first.
    fn candidates(&self, s: usize, links: &[Link], found: &[Option<usize>], used: &HashSet<usize>, slot: &HashMap<usize, usize>) -> Vec<(i64, usize)> {
        let part = self.set[s];
        let look = self.from.looks[part].as_str();
        let nets = self.nets(found);
        let at = |r: PadRef| found[slot[&(r.part as usize)]].map(|t| (t, pad_name(self.from, r)));
        let mut score: BTreeMap<usize, i64> = BTreeMap::new();
        let mut must: Option<HashSet<usize>> = None;
        for link in links {
            match *link {
                Link::Net { from, to, is_inner } => {
                    let Some((there, (number, nth))) = at(from) else { continue };
                    let Some(net) = self.to.net_of(there, number, nth).filter(|n| *n != NetId::NONE) else { continue };
                    let (number, _) = pad_name(self.from, to);
                    let on: HashSet<usize> = self.to.roles.nets[net.0 as usize].pads.iter()
                        .filter(|r| self.to.roles.pad(**r).number == number).map(|r| r.part as usize).collect();
                    on.iter().for_each(|&p| *score.entry(p).or_default() += if is_inner { 1000 } else { 300 });
                    if is_inner {
                        must = Some(must.map_or(on.clone(), |m| &m & &on));
                    }
                }
                Link::Bond { known, new, is_from, kind } => {
                    let Some((there, (number, _))) = at(known) else { continue };
                    let (own, _) = pad_name(self.from, new);
                    for bond in self.to.roles.bonds.iter().filter(|b| b.kind == kind) {
                        let (near, far) = if is_from { (bond.from, bond.to) } else { (bond.to, bond.from) };
                        if far.part as usize == there && self.to.roles.pad(far).number == number && self.to.roles.pad(near).number == own {
                            *score.entry(near.part as usize).or_default() += 200;
                        }
                    }
                }
            }
        }
        // What hangs on the circuit by its supplies alone is known by where it is drawn and by its number.
        let is_loose = score.is_empty();
        let all: &[usize] = self.alike.get(look).map_or(&[], Vec::as_slice);
        let own = self.from.names[part];
        let step = |t: usize| i128::from(self.to.names[t].1) - i128::from(own.1);
        let steps: Vec<i128> = (0..self.set.len()).filter(|&o| self.from.names[self.set[o]].0 == own.0)
            .filter_map(|o| Some(i128::from(self.to.names[found[o]?].1) - i128::from(self.from.names[self.set[o]].1))).collect();
        let is_beside = |t: usize| found.iter().flatten().any(|&o| self.to.roles.parts[o].sheet == self.to.roles.parts[t].sheet);
        let mut out: Vec<(i64, usize)> = Vec::new();
        for &t in all.iter().filter(|t| !used.contains(t) && !self.blocked.contains(t)) {
            if must.as_ref().is_some_and(|m| !m.contains(&t)) || (!is_loose && !score.contains_key(&t)) {
                continue;
            }
            let is_same_step = steps.contains(&step(t));
            if is_loose && !(is_same_step && is_beside(t)) {
                continue;
            }
            let mut points = score.get(&t).copied().unwrap_or(0);
            for (k, pad) in self.from.roles.parts[part].pads.iter().enumerate().filter(|(_, p)| p.net != NetId::NONE) {
                let (number, nth) = pad_name(self.from, PadRef { part: part as u32, pad: k as u32 });
                let there = self.to.net_of(t, number, nth).unwrap_or(NetId::NONE);
                points += match nets.get(&pad.net) {
                    Some(n) if *n == there => 100,
                    Some(_) if self.inner[pad.net.0 as usize] => -2000,
                    Some(_) => -100,
                    None if there == NetId::NONE => -100,
                    None => 0,
                };
            }
            if points < 0 {
                continue;
            }
            let is_same_value = self.to.board.footprints[t].value() == self.from.board.footprints[part].value();
            points += i64::from(is_same_value) * 50 + i64::from(is_same_step) * 20 + i64::from(is_beside(t)) * 10;
            // The nearest number decides between equal ones.
            points = points * 1000 - (step(t).unsigned_abs().min(999) as i64);
            out.push((points, t));
        }
        out.sort_by_key(|&(points, t)| (std::cmp::Reverse(points), t));
        let mut seen: HashSet<Vec<NetId>> = HashSet::new();
        out.retain(|&(_, t)| seen.insert(self.to.roles.parts[t].pads.iter().map(|p| p.net).collect()));
        out
    }

    fn go(&mut self, k: usize, found: &mut Vec<Option<usize>>, used: &mut HashSet<usize>, points: i64, slot: &HashMap<usize, usize>) -> bool {
        self.steps += 1;
        if k == self.order.len() {
            let count = found.iter().flatten().count();
            if (count, points) > (self.best.0, self.best.1) {
                self.best = (count, points, found.clone());
            }
            return count == self.set.len() || self.steps > STEPS;
        }
        let (s, links) = self.order[k].clone();
        let candidates = self.candidates(s, &links, found, used, slot);
        for &(more, t) in &candidates {
            found[s] = Some(t);
            used.insert(t);
            let is_done = self.go(k + 1, found, used, points + more, slot);
            found[s] = None;
            used.remove(&t);
            if is_done || self.steps > STEPS {
                return true;
            }
        }
        candidates.is_empty() && self.go(k + 1, found, used, points, slot)
    }
}

/// For each net of a circuit, on which nets its pads are in a copy, and how many.
pub(crate) fn net_votes(from: &Wiring, set: &[usize], to: &Wiring, found: &[Option<usize>]) -> HashMap<NetId, BTreeMap<NetId, usize>> {
    let mut votes: HashMap<NetId, BTreeMap<NetId, usize>> = HashMap::new();
    for (&p, t) in set.iter().zip(found) {
        let Some(t) = *t else { continue };
        for (k, pad) in from.roles.parts[p].pads.iter().enumerate().filter(|(_, p)| p.net != NetId::NONE) {
            let (number, nth) = pad_name(from, PadRef { part: p as u32, pad: k as u32 });
            if let Some(net) = to.net_of(t, number, nth) {
                *votes.entry(pad.net).or_default().entry(net).or_default() += 1;
            }
        }
    }
    votes
}

/// What most say, if that is clear.
pub(crate) fn most(votes: &BTreeMap<NetId, usize>) -> Option<NetId> {
    let best = votes.iter().max_by_key(|v| v.1)?;
    let is_clear = votes.values().filter(|v| *v == best.1).count() == 1;
    is_clear.then_some(*best.0).filter(|n| *n != NetId::NONE)
}

/// Finds the parts that are still missing in a copy, starting from those that are known.
fn complete(from: &Wiring, set: &[usize], to: &Wiring, known: &[Option<usize>], blocked: &HashSet<usize>) -> (i64, Vec<Option<usize>>) {
    let slot = set.iter().enumerate().map(|(s, &p)| (p, s)).collect();
    let mut search = Search::new(from, set, to, known, blocked);
    let mut used = known.iter().flatten().copied().collect();
    search.go(0, &mut known.to_vec(), &mut used, 0, &slot);
    (search.best.1, search.best.2)
}

/// All circuits on `to` that are equal to these parts of `from`, in the order of their names. The two may be the
/// same board. No part is in two of them.
pub fn copies(from: &Wiring, set: &[usize], to: &Wiring) -> Vec<Circuit> {
    let is_same = std::ptr::eq(from.board, to.board);
    let mut blocked: HashSet<usize> = if is_same { set.iter().copied().collect() } else { HashSet::new() };
    let enough = |found: &[Option<usize>], share: (usize, usize)| {
        let count = found.iter().flatten().count();
        count > 0 && count * share.1 >= set.len() * share.0
    };
    let mut out: Vec<Circuit> = Vec::new();
    for (name, found) in same_sheets(from, set, to, &blocked) {
        if !enough(&found, SHARE_SHEET) || found.iter().flatten().any(|p| blocked.contains(p)) {
            continue;
        }
        blocked.extend(found.iter().flatten());
        out.push(Circuit { name, parts: found, is_sheet: true });
    }
    for c in &mut out {
        if c.parts.contains(&None) {
            c.parts = complete(from, set, to, &c.parts, &blocked).1;
            blocked.extend(c.parts.iter().flatten());
        }
    }
    // The search starts from the part of which there are the fewest.
    let mut count: HashMap<&str, usize> = HashMap::new();
    to.looks.iter().for_each(|l| *count.entry(l).or_default() += 1);
    let is_plain = |p: usize| matches!(from.roles.parts[p].kind, Kind::Resistor | Kind::Capacitor);
    let rare = |&s: &usize| {
        let p = set[s];
        let found = count.get(from.looks[p].as_str()).copied().unwrap_or(0);
        (found <= usize::from(is_same), is_plain(p), found, std::cmp::Reverse(from.board.footprints[p].pads.len()), s)
    };
    let Some(seed) = (0..set.len()).min_by_key(rare) else { return out };
    let look = from.looks[set[seed]].as_str();
    let start = |t: usize, blocked: &HashSet<usize>| {
        let mut known = vec![None; set.len()];
        known[seed] = Some(t);
        let (points, found) = complete(from, set, to, &known, blocked);
        (found.iter().flatten().count(), points, std::cmp::Reverse(t), found)
    };
    let free: Vec<usize> = (0..to.looks.len()).filter(|t| to.looks[*t] == look && !blocked.contains(t)).collect();
    let mut all: Vec<_> = free.par_iter().map(|&t| start(t, &blocked)).collect();
    loop {
        all.retain(|f| !blocked.contains(&f.2.0) && enough(&f.3, SHARE_WIRED) && (set.len() == 1 || f.0 > 1));
        let Some(best) = (0..all.len()).max_by(|&a, &b| all[a].cmp(&all[b])) else { break };
        let (.., found) = all.swap_remove(best);
        blocked.extend(found.iter().flatten());
        let name = to.main(&found.iter().flatten().copied().collect::<Vec<_>>());
        // Others may have wanted the same parts.
        for f in all.iter_mut().filter(|f| f.3.iter().flatten().any(|p| found.contains(&Some(*p)))) {
            if !blocked.contains(&f.2.0) {
                *f = start(f.2.0, &blocked);
            }
        }
        out.push(Circuit { name, parts: found, is_sheet: false });
    }
    out.sort_by(|a, b| by_number(&a.name, &b.name).then(a.parts.cmp(&b.parts)));
    out
}

/// The same symbols on other uses of the sheet that all of these parts are on.
fn same_sheets(from: &Wiring, set: &[usize], to: &Wiring, blocked: &HashSet<usize>) -> Vec<(String, Vec<Option<usize>>)> {
    let Some(first) = set.first().map(|&p| &from.paths[p]) else { return Vec::new() };
    let mut depth = first.len().saturating_sub(1);
    for path in set.iter().map(|&p| &from.paths[p]) {
        let shared = path.iter().zip(first).take_while(|(a, b)| a == b).count();
        depth = depth.min(shared).min(path.len().saturating_sub(1));
    }
    let ways: Vec<&[&str]> = set.iter().map(|&p| &from.paths[p][depth..]).collect();
    if ways.iter().any(|w| w.is_empty()) {
        return Vec::new();
    }
    let by_path: HashMap<&[&str], usize> = to.paths.iter().enumerate().map(|(i, p)| (p.as_slice(), i)).collect();
    let sheets: BTreeSet<&[&str]> = to.paths.iter().enumerate().filter(|(i, _)| !blocked.contains(i))
        .flat_map(|(_, path)| ways.iter().filter(move |w| path.ends_with(w)).map(move |w| &path[..path.len() - w.len()])).collect();
    let mut out = Vec::new();
    for sheet in sheets {
        let found: Vec<Option<usize>> = ways.iter().map(|w| by_path.get([sheet, w].concat().as_slice()).copied()).collect();
        let name = found.iter().flatten().find_map(|&p| to.sheet_name(p, sheet.len()));
        let name = name.unwrap_or_else(|| to.main(&found.iter().flatten().copied().collect::<Vec<_>>()));
        out.push((name, found));
    }
    out
}
