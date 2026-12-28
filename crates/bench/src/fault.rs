//! What is broken on a board, from what a meter reads: each part that could be the cause is broken once in
//! the simulation, and what then is at each net is compared with what was read.

use crate::element::Does;
use crate::spread::Set;
use crate::state::Other;
use crate::view::View;
use crate::{Bench, State, Work, three};
use ecad_board::NetId;
use ecad_roles::{Kind, NetKind, PadRef};
use rayon::prelude::*;
use std::collections::BTreeSet;

/// One thing that is wrong with a board.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fault {
    /// Missing, broken, or not soldered at one end.
    Open(u32),
    /// Its two ends are joined.
    Shorted(u32),
    /// Another value than drawn: so many times as much.
    Wrong(u32, f64),
    /// Each of two resistors is where the other should be.
    Swapped(u32, u32),
    /// Turned round.
    Reversed(u32),
    /// A regulator that makes nothing.
    Dead(u32),
    /// A net that is joined to ground.
    Grounded(NetId),
}

impl Fault {
    pub fn part(self) -> Option<u32> {
        match self {
            Fault::Open(p) | Fault::Shorted(p) | Fault::Wrong(p, _) => Some(p),
            Fault::Swapped(p, _) | Fault::Reversed(p) | Fault::Dead(p) => Some(p),
            Fault::Grounded(_) => None,
        }
    }

    /// How seldom it is. Most new boards fail at a joint or by a part of the wrong value.
    fn rarity(self) -> f64 {
        match self {
            Fault::Open(_) | Fault::Dead(_) | Fault::Grounded(_) => 0.0,
            Fault::Swapped(..) | Fault::Reversed(_) => 0.2,
            Fault::Wrong(..) => 0.3,
            Fault::Shorted(_) => 0.4,
        }
    }
}

/// A board with one thing wrong.
#[derive(Clone, PartialEq, Debug)]
pub struct Case {
    pub fault: Fault,
    /// What is wrong, as a sentence without its full stop.
    pub says: String,
    /// Of each net.
    pub volts: Vec<f64>,
}

/// What a board does if it is right, and with each of many faults.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Cases {
    /// Of each net of a board that is right, and how far off it may be.
    pub volts: Vec<f64>,
    pub off: Vec<f64>,
    pub all: Vec<Case>,
    /// Nets that one can get at with a probe.
    pub probes: Vec<NetId>,
    /// Faults that were not tried, to save time.
    pub left_out: usize,
}

/// Something that would explain what was read.
#[derive(Clone, PartialEq, Debug)]
pub struct Suspect {
    /// By its place in [`Cases::all`].
    pub case: usize,
    /// 0: just what was read. From 1 on it doesn't fit well.
    pub misses: f64,
}

/// What readings tell.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Verdict {
    /// The nets that are not as they should be.
    pub wrong: Vec<NetId>,
    /// The likeliest first.
    pub suspects: Vec<Suspect>,
    /// Where to measure next, to tell the suspects apart.
    pub next: Option<NetId>,
}

/// So many faults are tried, and on large boards.
const MOST: usize = 600;
const FEWER: usize = 300;
/// More elements than this make a large board.
const LARGE: usize = 700;
/// What an element does that isn't there.
const NOTHING: Does = Does::Resistor { ohms: 1e9 };
/// A meter is off by this part of what it reads, and by so many volts.
const METER: (f64, f64) = (0.01, 0.02);
/// What a broken board does isn't known as well.
const ROUGHLY: (f64, f64) = (0.08, 0.15);
/// A net that nothing drives shows anything up to this.
const FLOATS: f64 = 0.6;

impl Cases {
    /// How far a reading is from what a board does that is right. Up to 1 it is as it should be.
    fn misses_right(&self, net: NetId, read: f64) -> f64 {
        let (volts, off) = (self.volts[net.0 as usize], self.off[net.0 as usize]);
        (read - volts).abs() / (off + METER.0 * volts.abs() + METER.1)
    }

    pub fn is_right(&self, net: NetId, read: f64) -> bool {
        self.misses_right(net, read) <= 1.0
    }

    /// What a net may be on a board that is right, as a meter shows it.
    pub fn range(&self, net: NetId) -> (f64, f64) {
        let (volts, off) = (self.volts[net.0 as usize], self.off[net.0 as usize]);
        let off = off + METER.0 * volts.abs() + METER.1;
        (volts - off, volts + off)
    }

    fn misses(&self, case: &Case, net: NetId, read: f64) -> f64 {
        let (right, volts) = (self.volts[net.0 as usize], case.volts[net.0 as usize]);
        if (volts - right).abs() < 0.02 * right.abs() + 0.01 {
            return self.misses_right(net, read);
        }
        if volts.abs() < 0.3 && read.abs() < FLOATS {
            return 0.0;
        }
        (read - volts).abs() / (self.off[net.0 as usize] + ROUGHLY.0 * volts.abs() + ROUGHLY.1)
    }

    /// What is probably wrong, by the voltages that were read.
    pub fn judge(&self, read: &[(NetId, f64)]) -> Verdict {
        let read: Vec<(NetId, f64)> =
            read.iter().copied().filter(|r| (r.0.0 as usize) < self.volts.len() && r.1.is_finite()).collect();
        let wrong: Vec<NetId> = read.iter().filter(|r| !self.is_right(r.0, r.1)).map(|r| r.0).collect();
        if wrong.is_empty() {
            return Verdict::default();
        }
        let far = |case: &Case| {
            let each = read.iter().map(|&(net, volts)| self.misses(case, net, volts));
            // One reading that doesn't fit at all rules it out.
            each.fold(0.0, f64::max)
        };
        let mut suspects: Vec<Suspect> =
            self.all.iter().enumerate().map(|(case, c)| Suspect { case, misses: far(c) }).filter(|s| s.misses <= 1.0).collect();
        let order = |s: &Suspect| s.misses + self.all[s.case].fault.rarity();
        suspects.sort_by(|a, b| order(a).total_cmp(&order(b)));
        let next = self.next(&read, &suspects);
        Verdict { wrong, suspects, next }
    }

    /// The net at which most of the suspects differ from each other.
    fn next(&self, read: &[(NetId, f64)], suspects: &[Suspect]) -> Option<NetId> {
        let few = &suspects[..suspects.len().min(12)];
        let count = |net: &NetId| {
            let volts = |s: &Suspect| self.all[s.case].volts[net.0 as usize];
            let mut count = 0;
            for (i, a) in few.iter().enumerate() {
                let (a, others) = (volts(a), &few[i + 1..]);
                count += others.iter().filter(|b| (a - volts(b)).abs() > 0.5 + 0.15 * a.abs()).count();
            }
            count
        };
        let new = self.probes.iter().filter(|n| !read.iter().any(|r| r.0 == **n));
        new.map(|n| (count(n), *n)).filter(|n| n.0 > 0).max_by_key(|n| (n.0, std::cmp::Reverse(n.1))).map(|n| n.1)
    }
}

impl Bench<'_> {
    /// Breaks one part after the other. `wanted` are the supplies and other nets that are going to be
    /// measured, `off` how far each net may be off if all is right,
    /// `unplugged` the elements of inputs that have no power yet.
    pub fn broken(&self, wanted: &[NetId], off: Vec<f64>, probes: Vec<NetId>, unplugged: &[usize]) -> Result<Cases, String> {
        let view = self.view();
        let right = self.run_without(unplugged)?;
        let mut faults = self.faults(wanted);
        let most = if self.elements.len() > LARGE { FEWER } else { MOST };
        let left_out = faults.len().saturating_sub(most);
        faults.truncate(most);
        let broken = |fault: Fault| -> Option<Case> {
            let state = self.run_broken(fault, unplugged).ok()?;
            // What changes nothing that can be measured explains nothing.
            let is_seen = wanted.iter().any(|n| {
                let (a, b) = (state.volts[n.0 as usize], right.volts[n.0 as usize]);
                (a - b).abs() > 0.02 * b.abs() + 0.02
            });
            is_seen.then(|| Case { fault, says: says(&view, fault), volts: state.volts })
        };
        let all = faults.into_par_iter().filter_map(broken).collect();
        Ok(Cases { volts: right.volts, off, all, probes, left_out })
    }

    /// The board at rest while some of its inputs, by their elements, have no power.
    pub(crate) fn run_without(&self, unplugged: &[usize]) -> Result<State, String> {
        self.run_changed(Work::Normal, &|i| unplugged.contains(&i).then_some(NOTHING))
    }

    /// What could be the cause, the parts that power goes through first.
    fn faults(&self, wanted: &[NetId]) -> Vec<Fault> {
        let view = self.view();
        let mut first = Vec::new();
        let mut then = Vec::new();
        for &net in wanted.iter().filter(|n| view.roles.kind(**n) != NetKind::Ground) {
            first.push(Fault::Grounded(net));
        }
        for set in &self.sets {
            first.push(Fault::Dead(self.elements[set.element].part));
            first.extend(set.broken.iter().map(|b| b.0));
        }
        // Nets that have to do with those, over three parts.
        let mut near: BTreeSet<NetId> = wanted.iter().copied().collect();
        for _ in 0..3 {
            let nets = |e: &crate::Element| -> Vec<NetId> { e.ends.iter().filter_map(|end| end.net(&view)).collect() };
            let own = self.elements.iter().map(nets).filter(|nets| nets.iter().any(|n| near.contains(n)));
            let more: Vec<NetId> = own.flatten().filter(|n| view.roles.kind(*n) != NetKind::Ground).collect();
            near.extend(more);
        }
        let is_set = |part: u32| self.sets.iter().any(|s| s.broken.iter().any(|b| b.0.part() == Some(part)));
        for e in self.elements.iter().filter(|e| (e.part as usize) < self.parts.len()) {
            if !e.ends.iter().any(|end| end.net(&view).is_some_and(|n| near.contains(&n))) || is_set(e.part) {
                continue;
            }
            let is_through = e.ends.iter().filter(|end| end.net(&view).is_some_and(|n| view.roles.kind(n) == NetKind::Supply)).count() > 1;
            let to = if is_through { &mut first } else { &mut then };
            match (view.part_kind(e.part), e.does) {
                (_, Does::Diode(_)) => to.extend([Fault::Open(e.part), Fault::Reversed(e.part)]),
                (Kind::Resistor, Does::Resistor { .. }) => {
                    to.push(Fault::Open(e.part));
                    to.extend([10.0, 0.1].map(|times| Fault::Wrong(e.part, times)));
                }
                (_, Does::Coil { .. } | Does::Switch { .. } | Does::Field { .. } | Does::Bipolar { .. } | Does::Shunt { .. }) => {
                    to.push(Fault::Open(e.part));
                }
                (Kind::Fuse | Kind::Ferrite | Kind::Inductor, _) => to.push(Fault::Open(e.part)),
                _ => {}
            }
        }
        let mut out: Vec<Fault> = Vec::new();
        for fault in first.into_iter().chain(then) {
            if !out.contains(&fault) {
                out.push(fault);
            }
        }
        out
    }

    /// The board at rest with something wrong.
    pub(crate) fn run_broken(&self, fault: Fault, unplugged: &[usize]) -> Result<State, String> {
        if let Fault::Grounded(net) = fault {
            // What makes this supply limits its current, or switches itself off.
            let makes = |i: usize| {
                let e = &self.elements[i];
                if unplugged.contains(&i) {
                    return Some(NOTHING);
                }
                let is_maker = matches!(e.does, Does::Linear { .. } | Does::Switching { .. });
                let is_here = is_maker && e.ends[3].net(&self.view()).is_some_and(|n| self.rails.of(n) == self.rails.of(net));
                is_here.then_some(NOTHING)
            };
            let other = Other { grounded: Some(net), ..Other::of(&makes) };
            return self.run_with(Work::Normal, false, &other, &Default::default());
        }
        let set = |s: &&Set| s.broken.iter().any(|b| b.0 == fault);
        let sets: Vec<(usize, f64)> = self.sets.iter().filter(set).filter_map(|s| {
            Some((s.element, s.broken.iter().find(|b| b.0 == fault)?.1))
        }).collect();
        let ohms = |part: u32| {
            let own = self.elements.iter().find(|e| e.part == part);
            own.and_then(|e| if let Does::Resistor { ohms } = e.does { Some(ohms) } else { None })
        };
        let change = |i: usize| {
            let e = &self.elements[i];
            if unplugged.contains(&i) {
                return Some(NOTHING);
            }
            if let Some(&(_, volts)) = sets.iter().find(|s| s.0 == i) {
                return Some(match e.does {
                    Does::Linear { drop, ohms, .. } => Does::Linear { volts, drop, ohms },
                    Does::Switching { loss, is_up, .. } => Does::Switching { volts, loss, is_up },
                    does => does,
                });
            }
            match (fault, e.does) {
                (Fault::Dead(part), Does::Linear { .. } | Does::Switching { .. }) if part == e.part => Some(NOTHING),
                // A transistor that never opens, as its first two pins are not the way through.
                (Fault::Open(part), Does::Field { is_n, ohms, .. }) if part == e.part => Some(Does::Field { is_n, starts: 1e4, ohms }),
                (Fault::Open(part), Does::Load { .. }) if part == e.part => None,
                (Fault::Open(part), _) if part == e.part => Some(NOTHING),
                (Fault::Shorted(part), Does::Resistor { .. }) if part == e.part => Some(Does::Resistor { ohms: 0.01 }),
                (Fault::Wrong(part, times), Does::Resistor { ohms }) if part == e.part => Some(Does::Resistor { ohms: ohms * times }),
                (Fault::Swapped(a, b), Does::Resistor { .. }) if a == e.part => Some(Does::Resistor { ohms: ohms(b)? }),
                (Fault::Swapped(a, b), Does::Resistor { .. }) if b == e.part => Some(Does::Resistor { ohms: ohms(a)? }),
                _ => None,
            }
        };
        let turned = if let Fault::Reversed(part) = fault { Some(part) } else { None };
        self.run_with(Work::Normal, false, &Other { does: &change, turned, grounded: None }, &Default::default())
    }
}

/// A net as people call it. One without a name of its own is told by a pin.
pub(crate) fn shown(view: &View, net: NetId) -> String {
    let name = view.net_name(net);
    let own = name.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or(name);
    let pin = name.trim_start_matches('/').strip_prefix("Net-(").and_then(|n| n.strip_suffix(')')).and_then(|n| n.split_once('-'));
    match pin {
        Some((part, pin)) => format!("{part} pin {}", pin.trim_start_matches("Pad")),
        None => own.to_owned(),
    }
}

/// The pin that turns a regulator on, with its number and name.
fn enable(view: &View, part: u32) -> Option<PadRef> {
    view.pads(part).find(|&r| {
        matches!(&*view.pin(r), "EN" | "ENABLE" | "CE" | "ON" | "SHDN" | "SD" | "SHUTDOWN" | "RUN" | "EN/UVLO") && view.net(r) != NetId::NONE
    })
}

fn says(view: &View, fault: Fault) -> String {
    let name = |p: u32| view.name(p);
    match fault {
        Fault::Open(p) => match view.part_kind(p) {
            Kind::Fuse => format!("{} has blown, or isn't soldered", name(p)),
            Kind::Switch => format!("{} is open", name(p)),
            Kind::Transistor => format!("{} doesn't turn on, or isn't soldered", name(p)),
            _ => format!("{} is missing, broken or not soldered at one end", name(p)),
        },
        Fault::Shorted(p) => format!("the ends of {} are joined, maybe by solder", name(p)),
        Fault::Wrong(p, times) => {
            let than = if times > 1.0 { format!("{} times what is drawn", three(times)) } else { format!("a {}th of what is drawn", three(1.0 / times)) };
            format!("{} has the wrong value, about {than}", name(p))
        }
        Fault::Swapped(a, b) => format!("{} and {} are swapped", name(a), name(b)),
        Fault::Reversed(p) => format!("{} is the wrong way round", name(p)),
        Fault::Dead(p) => {
            let also = match enable(view, p) {
                Some(r) => {
                    let pad = view.roles.pad(r);
                    format!(", or its pin {} ({}) keeps it off", pad.number, view.pin(r))
                }
                None => String::new(),
            };
            format!("{} makes nothing: a bad joint, turned round or broken{also}", name(p))
        }
        Fault::Grounded(net) => {
            format!("{} is joined to ground: solder between two pins, a broken capacitor or a part turned round", shown(view, net))
        }
    }
}
