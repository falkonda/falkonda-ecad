//! Follows the current of a supply back to the plug or battery that it comes from, through diodes, switches,
//! beads and the like, and from the other pole of a battery on to ground.

use crate::Finder;
use crate::feeds::{Way, comes_in, demand};
use crate::words::{self, Words};
use crate::{Amps, AmpsFrom, Feed};
use ecad_board::NetId;
use ecad_roles::{Kind, NetKind, PadRef};
use ecad_schematic::PinKind;
use std::collections::HashSet;

/// Resistors up to this only measure a current, in ohms.
const SHUNT: f64 = 1.0;

/// A way through a part, from the pads of one net to those of another.
struct Through {
    from: Vec<PadRef>,
    to: Vec<PadRef>,
    /// A diode shows by itself which side is the source.
    is_one_way: bool,
}

impl Finder<'_> {
    /// Adds what flows on the way from the plugs and batteries to what is known to take a current.
    pub(crate) fn find_sources(&self, feeds: &mut [Vec<(Feed, Way)>]) {
        let ways: Vec<Through> = (0..self.roles.parts.len() as u32).flat_map(|i| self.through(i)).collect();
        self.go_on(&ways, feeds);
        self.find_little(feeds);
        for net in (0..feeds.len() as u32).map(NetId) {
            if let Some(amps) = demand(&feeds[net.0 as usize]) {
                self.go_back(net, &amps, &ways, &mut HashSet::from([net]), feeds);
            }
        }
        self.come_back(&ways, feeds);
    }

    /// Nothing is lost at a bridge of solder or a resistor that measures: the supply behind it carries as much.
    fn go_on(&self, ways: &[Through], feeds: &mut [Vec<(Feed, Way)>]) {
        let is_bridge = |w: &&Through| {
            let part = self.roles.part(w.from[0]);
            matches!(part.kind, Kind::Jumper | Kind::NetTie | Kind::Resistor)
        };
        let ways: Vec<&Through> = ways.iter().filter(is_bridge).collect();
        loop {
            let next = ways.iter().find_map(|w| {
                let (from, to) = (self.net(w.from[0]), self.net(w.to[0]));
                let is_new = self.roles.kind(to) == NetKind::Supply && feeds[to.0 as usize].is_empty();
                Some((*w, to, comes_in(&feeds[from.0 as usize]).filter(|_| is_new)?))
            });
            let Some((way, to, amps)) = next else { return };
            feeds[to.0 as usize].push((Feed { pads: way.to.clone(), amps: amps.amps, from: amps.from }, Way::In));
        }
    }

    /// The supply pin of a chip behind a resistor, which only lets little through.
    fn find_little(&self, feeds: &mut [Vec<(Feed, Way)>]) {
        /// What drops at the resistor at most, if the supply before it has no known voltage.
        const VOLTS: f64 = 5.0;
        for net in (0..feeds.len() as u32).map(NetId) {
            if self.roles.kind(net) != NetKind::Supply || !feeds[net.0 as usize].is_empty() {
                continue;
            }
            let kind = |r: &&PadRef| self.roles.part(**r).kind;
            let others = self.pads(net).iter().filter(|r| !matches!(kind(r), Kind::Capacitor | Kind::Resistor | Kind::TestPoint));
            let takes = |r: &PadRef| self.roles.pad(*r).pin == Some(PinKind::PowerIn);
            let found = self.pads(net).iter().filter(|r| kind(r) == Kind::Resistor).find_map(|&r| {
                let before = self.net(self.roles.other_side(r)?);
                let ohms = self.roles.part(r).value.filter(|v| *v > SHUNT)?;
                let volts = words::volts(&self.board.nets[before.0 as usize]).unwrap_or(VOLTS);
                (self.roles.kind(before) == NetKind::Supply).then_some((r, volts / ohms))
            });
            if let Some((r, amps)) = found.filter(|_| others.clone().count() == 1 && others.clone().all(takes)) {
                feeds[net.0 as usize].push((Feed { pads: vec![r], amps, from: AmpsFrom::Resistor(r.part) }, Way::In));
            }
        }
    }

    /// Goes to all nets from where the current of this one can come. Says whether one was found.
    fn go_back(
        &self, net: NetId, amps: &Amps, ways: &[Through], seen: &mut HashSet<NetId>, feeds: &mut [Vec<(Feed, Way)>],
    ) -> bool {
        let mut is_found = false;
        for way in ways.iter().filter(|w| self.net(w.to[0]) == net) {
            let before = self.net(way.from[0]);
            let is_known = !feeds[before.0 as usize].is_empty();
            if self.roles.kind(before) == NetKind::Ground || is_known || !seen.insert(before) {
                continue;
            }
            let is_source = self.is_at_plug(before) || way.is_one_way && self.roles.kind(before) == NetKind::Supply;
            // What is behind a plug feeds it from outside.
            if !is_source && !self.go_back(before, amps, ways, seen, feeds) {
                continue;
            }
            let mut add = |net: NetId, pads: &[PadRef], way: Way| {
                let feed = Feed { pads: pads.to_vec(), amps: amps.amps, from: amps.from.clone() };
                feeds[net.0 as usize].push((feed, way));
            };
            add(before, &way.from, Way::Out);
            add(net, &way.to, Way::In);
            is_found = true;
        }
        is_found
    }

    /// What flows out of one pole of a plug or battery comes back at the other. Where that is not ground
    /// itself, it goes there through the transistors that protect a battery, or a resistor that measures.
    fn come_back(&self, ways: &[Through], feeds: &mut [Vec<(Feed, Way)>]) {
        let at_plug = |p: &ecad_roles::Part| matches!(p.kind, Kind::Connector | Kind::Battery);
        for (i, _) in self.roles.parts.iter().enumerate().filter(|(_, p)| at_plug(p)) {
            let poles = self.nets_of(i as u32);
            let [a, b] = &poles[..] else { continue };
            for (out, back) in [(a, b), (b, a)] {
                let (out, back) = (self.net(out[0]), self.net(back[0]));
                let Some(amps) = crate::feeds::most(&feeds[out.0 as usize]) else { continue };
                if self.roles.kind(out) == NetKind::Supply && feeds[back.0 as usize].is_empty() {
                    self.go_to_ground(back, &amps, ways, &mut HashSet::from([back]), feeds);
                }
            }
        }
    }

    fn go_to_ground(
        &self, net: NetId, amps: &Amps, ways: &[Through], seen: &mut HashSet<NetId>, feeds: &mut [Vec<(Feed, Way)>],
    ) -> bool {
        if self.roles.kind(net) == NetKind::Ground {
            return true;
        }
        let mut is_found = false;
        for way in ways.iter().filter(|w| !w.is_one_way && self.net(w.from[0]) == net) {
            let next = self.net(way.to[0]);
            let is_new = feeds[next.0 as usize].is_empty() && self.roles.kind(next) != NetKind::Supply;
            if is_new && seen.insert(next) && self.go_to_ground(next, amps, ways, seen, feeds) {
                let feed = |pads: &[PadRef]| Feed { pads: pads.to_vec(), amps: amps.amps, from: amps.from.clone() };
                feeds[net.0 as usize].push((feed(&way.from), Way::Either));
                if self.roles.kind(next) != NetKind::Ground {
                    feeds[next.0 as usize].push((feed(&way.to), Way::Either));
                }
                is_found = true;
            }
        }
        is_found
    }

    /// The net of a pad, also of one that only leads to other pads of the same part. The roles leave those out.
    fn net(&self, r: PadRef) -> NetId {
        self.board.footprints[r.part as usize].pads[r.pad as usize].net
    }

    /// The pads of a part, put together by their nets.
    fn nets_of(&self, part: u32) -> Vec<Vec<PadRef>> {
        let mut out: Vec<Vec<PadRef>> = Vec::new();
        let count = self.roles.parts[part as usize].pads.len() as u32;
        for r in (0..count).map(|pad| PadRef { part, pad }).filter(|r| self.net(*r) != NetId::NONE) {
            match out.iter_mut().find(|pads| self.net(pads[0]) == self.net(r)) {
                Some(pads) => pads.push(r),
                None => out.push(vec![r]),
            }
        }
        out
    }

    fn is_at_plug(&self, net: NetId) -> bool {
        self.pads(net).iter().any(|r| matches!(self.roles.part(*r).kind, Kind::Connector | Kind::Battery))
    }

    /// The ways that the whole current of a supply takes through a part. Both ways where it can go either.
    fn through(&self, part: u32) -> Vec<Through> {
        let it = &self.roles.parts[part as usize];
        let nets = self.nets_of(part);
        let word = |pads: &Vec<PadRef>, own: &[&str]| {
            pads.iter().any(|&r| Words::of(&self.roles.pad(r).function).any(own))
        };
        let mut out = Vec::new();
        let mut join = |from: &Vec<PadRef>, to: &Vec<PadRef>, is_one_way: bool| {
            out.push(Through { from: from.clone(), to: to.clone(), is_one_way });
            if !is_one_way {
                out.push(Through { from: to.clone(), to: from.clone(), is_one_way });
            }
        };
        match it.kind {
            Kind::Diode => {
                for from in nets.iter().filter(|n| word(n, &["A", "ANODE"])) {
                    for to in nets.iter().filter(|n| word(n, &["K", "C", "CATHODE"]) && self.net(n[0]) != self.net(from[0])) {
                        join(from, to, true);
                    }
                }
            }
            Kind::Transistor => {
                // Two in one package have numbers in their names, and `D12` belongs to both.
                let ends: Vec<(&Vec<PadRef>, String)> = nets.iter().filter_map(|n| {
                    let functions = n.iter().map(|&r| {
                        // KiCad writes the number of the pad behind the name.
                        let pad = self.roles.pad(r);
                        let name = pad.function.strip_suffix(&pad.number).and_then(|n| n.strip_suffix('_'));
                        name.unwrap_or(&pad.function)
                    });
                    let is_end = |f: &&str| {
                        let name = f.trim_end_matches(|c: char| c.is_ascii_digit());
                        ["S", "D", "C", "E", "SOURCE", "DRAIN"].contains(&name.to_ascii_uppercase().as_str())
                    };
                    let digits = |f: &str| f.chars().filter(char::is_ascii_digit).collect::<String>();
                    Some((n, functions.filter(is_end).map(digits).next()?))
                }).collect();
                for (i, (a, x)) in ends.iter().enumerate() {
                    for (b, y) in &ends[i + 1..] {
                        if x.is_empty() || y.is_empty() || x.chars().any(|c| y.contains(c)) {
                            join(a, b, false);
                        }
                    }
                }
            }
            Kind::Resistor if it.value.is_some_and(|v| v > 0.0 && v <= SHUNT) => {
                if let [a, b] = &nets[..] {
                    join(a, b, false);
                }
            }
            Kind::Fuse | Kind::Ferrite | Kind::Inductor | Kind::NetTie | Kind::Jumper | Kind::Switch => {
                if let [a, b] = &nets[..] {
                    join(a, b, false);
                }
            }
            _ => {}
        }
        out
    }
}
