//! What is wrong between the boards of a product, which none of them shows alone: supplies on ground, swapped lines,
//! two that send, no common ground, a board that nothing feeds, cables that are too thin.
//!
//! Only what the files show is said. Where names leave it open, nothing is.

use crate::family::{self, Half, WIRES, carries, family, half, wire_name};
use crate::file::{By, Link};
use crate::meet::{Fit, wrong_way_round};
use crate::member::{Net, Part, Pin, Sort};
use crate::names::{Job, is_bare, job, plain};
use crate::whole::{At, Seen, Whole, Wire};
use crate::wires::{self, Used};
use ecad_roles::NetKind;
use ecad_schematic::PinKind;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Level {
    /// It would not work, or break something.
    Wrong,
    /// It may not work: somebody has to look.
    Doubt,
    /// Good to know.
    Note,
}

/// A way to put something right that needs no change on a board.
#[derive(Clone, PartialEq, Debug)]
pub enum Fix {
    /// These pins for the cable.
    Pins(Vec<[String; 2]>),
    /// This much copper for each wire, in square millimetres.
    Wire(f64),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Finding {
    pub level: Level,
    /// What sort of thing it is.
    pub kind: &'static str,
    /// The place in the links of the product, if it is about one of them.
    pub link: Option<usize>,
    pub says: String,
    /// What to do about it.
    pub help: String,
    /// Where to look: a board of the product and what to select there, such as `J3` or a net.
    pub places: Vec<(usize, Place)>,
    /// The numbers of the wires of the link that it is about.
    pub wires: Vec<usize>,
    pub fix: Option<Fix>,
    /// Stays the same as long as the thing does.
    pub key: String,
    /// Somebody has said that it is fine.
    pub is_accepted: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Place {
    Part(String),
    /// By its name in the file.
    Net(String),
}

/// This much of a supply may get lost in a cable.
const LOST: f64 = 0.05;
/// Supplies whose voltages are this close by their names are the same.
const SAME: f64 = 0.06;
/// What a data line of I2C may be pulled up with at least: 3 mA at 0.4 V, by its specification.
const I2C_AMPS: f64 = 3e-3;
/// A cable for I2C with more than this is likely too long, in millimetres: the bus may have 400 pF, and a cable has about 100 pF a metre.
const I2C_LONG: f64 = 2000.0;

struct Judge<'a, 'b> {
    whole: &'b Whole<'a>,
    found: Vec<Finding>,
}

/// `A, B and C`, or `A, B and 7 more`.
pub(crate) fn listed<S: AsRef<str>>(all: &[S], most: usize) -> String {
    let all: Vec<&str> = all.iter().map(AsRef::as_ref).collect();
    match all.len() {
        0 => String::new(),
        1 => all[0].to_owned(),
        n if n > most => format!("{} and {} more", all[..most - 1].join(", "), n + 1 - most),
        n => format!("{} and {}", all[..n - 1].join(", "), all[n - 1]),
    }
}

fn amount(v: f64, unit: &str) -> String {
    let digits = if v.abs() < 1.0 { 2 } else { 1 };
    let text = format!("{v:.digits$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    format!("{text} {unit}")
}

/// All that is to be said about a product, the worst first.
pub fn judge(whole: &Whole) -> Vec<Finding> {
    let mut j = Judge { whole, found: Vec::new() };
    for (i, (link, seen)) in whole.product.links.iter().zip(&whole.links).enumerate() {
        j.link(i, link, seen);
    }
    j.nets();
    j.grounds();
    j.wires();
    j.alone();
    let accepted: BTreeSet<&str> = whole.product.accepted.iter().map(String::as_str).collect();
    for f in &mut j.found {
        f.is_accepted = accepted.contains(f.key.as_str());
    }
    j.found.sort_by_key(|f| (f.level, f.link.unwrap_or(usize::MAX)));
    j.found
}

impl<'a> Judge<'a, '_> {
    fn add(&mut self, level: Level, kind: &'static str, link: Option<usize>, says: String, help: impl Into<String>) -> &mut Finding {
        let about = link.map_or(String::new(), |i| self.whole.product.links[i].title());
        let mut key = format!("{kind}: {about}");
        // The same kind can come up several times: then what it says tells them apart.
        if self.found.iter().any(|f| f.key == key) || link.is_none() {
            key = format!("{key} {says}");
        }
        self.found.push(Finding {
            level,
            kind,
            link,
            says,
            help: help.into(),
            places: Vec::new(),
            wires: Vec::new(),
            fix: None,
            key,
            is_accepted: false,
        });
        let last = self.found.len() - 1;
        &mut self.found[last]
    }

    fn place(&self, at: At) -> Option<(usize, Place)> {
        Some((at.0, Place::Net(self.whole.net(at)?.name.clone())))
    }

    fn link(&mut self, i: usize, link: &Link, seen: &Seen) {
        if let Some(why) = &seen.trouble {
            let says = format!("{} joins nothing: {why}", link.title());
            self.add(Level::Wrong, "gone", Some(i), says, "Choose another plug, or take this connection out.");
            return;
        }
        let Some(ends) = seen.ends else { return };
        let whole = self.whole;
        let [Some(a), Some(b)] = ends.map(|e| whole.part(e)) else { return };
        let plugs = ends.map(|(board, _)| board).into_iter().zip([a, b].map(|p| Place::Part(p.reference.clone())));
        let plugs: Vec<(usize, Place)> = plugs.collect();
        self.halves(i, link, seen, [a, b], &plugs);
        self.meetings(i, link, seen, [a, b], &plugs);
    }

    /// Whether the two plugs go together at all.
    fn halves(&mut self, i: usize, link: &Link, seen: &Seen, [a, b]: [&Part; 2], plugs: &[(usize, Place)]) {
        let counts = [a, b].map(|p| p.contacts().count());
        let names = [0, 1].map(|k| link.ends[k].to_string());
        if counts[0] != counts[1] {
            let says = format!("{} has {} pins, {} has {}.", names[0], counts[0], names[1], counts[1]);
            let (level, help) = match link.by {
                By::Plugged => (Level::Wrong, "Two plugs that sit in each other need the same number of pins. A cable can join these."),
                By::Cable(_) => (Level::Note, "The pins that are left over get no wire."),
            };
            self.add(level, "pin-count", Some(i), says, help).places = plugs.to_vec();
        }
        let families = [a, b].map(family);
        if link.by != By::Plugged {
            return;
        }
        if let [Half::Pins, Half::Pins] | [Half::Holes, Half::Holes] = [half(a), half(b)] {
            let what = if half(a) == Half::Pins { "pins" } else { "holes" };
            let says = format!("{} and {} both have {what}, so neither goes into the other.", names[0], names[1]);
            // Many boards show the pins that a socket on their lower side takes.
            let is_soft = matches!(seen.fit, Some(Fit::Behind(_)));
            let level = if is_soft { Level::Doubt } else { Level::Wrong };
            self.add(level, "same-half", Some(i), says, "Use the other half on one of the boards, or join them by a cable.").places = plugs.to_vec();
        } else if let [Some(x), Some(y)] = families
            && x.name != y.name
        {
            let says = format!("{} is a {}, {} is a {}.", names[0], x.name, names[1], y.name);
            self.add(Level::Wrong, "other-family", Some(i), says, "Use plugs of one kind on both boards, or a cable with one of each.").places = plugs.to_vec();
        }
        if counts[0] != counts[1] {
            return;
        }
        match &seen.fit {
            Some(Fit::No) => {
                let steps = [a, b].map(family::pitch);
                let says = match steps {
                    [Some(x), Some(y)] if x != y => format!("The pins of {} are {x} mm apart, those of {} {y} mm.", names[0], names[1]),
                    _ => format!("The pins of {} and {} don’t lie alike.", names[0], names[1]),
                };
                self.add(Level::Wrong, "no-fit", Some(i), says, "Use two plugs that are made for each other.").places = plugs.to_vec();
            }
            Some(Fit::Other(m)) if link.pins.is_none() => {
                let moved: Vec<String> = m.pairs.iter().filter(|[a, b]| a != b).map(|[a, b]| format!("{a} meets {b}")).collect();
                let says = format!("Plugged together, other pins of {} and {} touch than their numbers say: {}.", names[0], names[1], listed(&moved, 4));
                let help = "The two plugs face each other, so one of them needs its rows the other way round, as the usual footprints \
                            of sockets have them. Below, each pin is checked with the one that it really touches.";
                self.add(Level::Doubt, "mirrored", Some(i), says, help).places = plugs.to_vec();
            }
            Some(Fit::Behind(_)) => {
                let says = format!("{} or {} has to be soldered to the other side of its board than the file says.", names[0], names[1]);
                let help = "On the side where it is drawn, its two rows would be swapped. Put it on the other side in the file too, so that the factory does it right.";
                self.add(Level::Note, "other-side", Some(i), says, help).places = plugs.to_vec();
            }
            _ => {}
        }
        let is_loose = families.iter().flatten().any(|f| !f.is_keyed);
        if let (true, Some(m), [Some(x), Some(y)]) = (is_loose, seen.fit.as_ref().and_then(Fit::meeting), [&a.stands, &b.stands]) {
            let is_behind = matches!(seen.fit, Some(Fit::Behind(_)));
            let Some(wrong) = wrong_way_round(m, x, y, is_behind) else { return };
            if let Some(says) = self.short(seen, &wrong.pairs) {
                let says = format!("{} also goes into {} the wrong way round, and then {says}.", names[1], names[0]);
                let help = "Nothing keeps a pin header from that. A header with a wall and a notch does, or a pin left out on one side with its hole filled.";
                self.add(Level::Note, "wrong-way-round", Some(i), says, help).places = plugs.to_vec();
            }
        }
    }

    /// What would burn with these pins joined: `+5V of Main lies on GND of Hat`.
    fn short(&self, seen: &Seen, pairs: &[[String; 2]]) -> Option<String> {
        let [a, b] = seen.ends?.map(|e| self.whole.part(e));
        let (a, b) = (a?, b?);
        pairs.iter().find_map(|numbers| {
            let wire = Wire { pins: [a.pin(&numbers[0]), b.pin(&numbers[1])], numbers: numbers.clone() };
            let [Some(x), Some(y)] = self.whole.nets_of(seen, &wire) else { return None };
            let kinds = [x, y].map(|at| self.whole.net(at).map(|n| n.kind));
            let is_short = matches!(kinds, [Some(NetKind::Supply), Some(NetKind::Ground)] | [Some(NetKind::Ground), Some(NetKind::Supply)]);
            is_short.then(|| format!("{} lies on {}", self.whole.says(x), self.whole.says(y)))
        })
    }

    /// Looks at each wire: what meets what.
    fn meetings(&mut self, i: usize, link: &Link, seen: &Seen, parts: [&Part; 2], plugs: &[(usize, Place)]) {
        let whole = self.whole;
        let ends = [0, 1].map(|k| link.ends[k].to_string());
        for (k, wire) in seen.wires.iter().enumerate() {
            for side in 0..2 {
                if wire.pins[side].is_none() {
                    let says = format!("{} has no pin {}.", ends[side], wire.numbers[side]);
                    let f = self.add(Level::Wrong, "no-pin", Some(i), says, "Choose which pins the cable joins again.");
                    (f.places, f.wires) = (plugs.to_vec(), vec![k]);
                }
            }
        }
        // By name, where each signal is on either plug.
        let named = |side: usize| -> BTreeMap<String, Vec<&str>> {
            let mut out: BTreeMap<String, Vec<&str>> = BTreeMap::new();
            let Some(member) = seen.ends.and_then(|e| whole.member(e[side].0)) else { return out };
            for (_, pin) in parts[side].contacts() {
                if let Some(name) = member.net_of(pin).filter(|n| n.kind == NetKind::Signal).and_then(Net::own_name) {
                    out.entry(plain(&name)).or_default().push(&pin.number);
                }
            }
            out
        };
        let names = [named(0), named(1)];
        let before = self.found.len();
        let mut swapped: Vec<(usize, String)> = Vec::new();
        let mut open: [Vec<(usize, String)>; 2] = Default::default();
        for (k, wire) in seen.wires.iter().enumerate() {
            let nets = whole.nets_of(seen, wire);
            if let [Some(x), Some(y)] = nets {
                self.meeting(i, k, wire, [x, y], &names, &mut swapped, plugs);
                continue;
            }
            if wire.pins.contains(&None) {
                continue;
            }
            for side in 0..2 {
                // A ground that ends at the other board harms nobody.
                if let (Some(at), None) = (nets[side], nets[1 - side])
                    && whole.net(at).is_some_and(|n| n.kind != NetKind::Ground && n.kind != NetKind::None && n.pins.len() > 1)
                {
                    let name = whole.net(at).and_then(Net::title).unwrap_or_else(|| self.whole.by_pin(at));
                    open[side].push((k, name));
                }
            }
        }
        self.together(i, link, before);
        if !swapped.is_empty() {
            let each: Vec<&str> = swapped.iter().map(|s| s.1.as_str()).collect();
            let says = format!("Lines are swapped: {}.", listed(&each, 4));
            let fix = wires::by_name(whole, seen).filter(|_| link.cable().is_some());
            let help = match (&fix, link.by) {
                (Some(_), _) => "The cable can cross them.",
                (None, By::Cable(_)) => "Change the pins on one of the boards.",
                (None, By::Plugged) => "Change the pins of the plug on one of the boards, in its schematic.",
            };
            let f = self.add(Level::Wrong, "swapped", Some(i), says, help);
            (f.fix, f.wires, f.places) = (fix.map(Fix::Pins), swapped.iter().map(|s| s.0).collect(), plugs.to_vec());
        }
        for (side, open) in open.iter().enumerate().filter(|(_, o)| !o.is_empty()) {
            let each: Vec<&str> = open.iter().map(|o| o.1.as_str()).collect();
            let says = format!("{} of {} {} at an open pin of {}.", listed(&each, 5), link.ends[side].board, if each.len() == 1 { "ends" } else { "end" }, ends[1 - side]);
            let f = self.add(Level::Note, "goes-nowhere", Some(i), says, "Fine if the other board has no use for it.");
            (f.wires, f.places) = (open.iter().map(|o| o.0).collect(), plugs.to_vec());
        }
    }

    /// Plugs with another order of pins are one mistake, not one for each pin.
    fn together(&mut self, i: usize, link: &Link, before: usize) {
        let wrong: Vec<Finding> = self.found[before..].iter().filter(|f| f.level == Level::Wrong && !f.wires.is_empty() && f.kind != "no-pin").cloned().collect();
        if wrong.len() < 3 {
            return;
        }
        let left = self.found.split_off(before);
        self.found.extend(left.into_iter().filter(|f| !wrong.contains(f)));
        let whole = self.whole;
        let seen = &whole.links[i];
        let wires: Vec<usize> = wrong.iter().flat_map(|f| f.wires.clone()).collect();
        let pairs: Vec<String> = wires
            .iter()
            .map(|k| {
                let nets = whole.nets_of(seen, &seen.wires[*k]).map(|n| n.map_or(String::new(), |n| whole.title(n)));
                format!("{} on {}", nets[0], nets[1])
            })
            .collect();
        let says = format!("The pins of {} and {} are in another order: {}.", link.ends[0], link.ends[1], listed(&pairs, 5));
        let f = self.add(Level::Wrong, "other-order", Some(i), says, wrong[0].help.clone());
        (f.wires, f.fix) = (wires, wrong[0].fix.clone());
        f.places = wrong.into_iter().flat_map(|w| w.places).fold(Vec::new(), |mut all, p| {
            if !all.contains(&p) {
                all.push(p);
            }
            all
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn meeting(
        &mut self,
        i: usize,
        k: usize,
        wire: &Wire,
        [x, y]: [At; 2],
        names: &[BTreeMap<String, Vec<&str>>; 2],
        swapped: &mut Vec<(usize, String)>,
        plugs: &[(usize, Place)],
    ) {
        let whole = self.whole;
        let (Some(a), Some(b)) = (whole.net(x), whole.net(y)) else { return };
        let link = &whole.product.links[i];
        let here = format!("{} pin {} and {} pin {}", link.ends[0], wire.numbers[0], link.ends[1], wire.numbers[1]);
        let (p, q) = (self.whole.says(x), self.whole.says(y));
        let places: Vec<_> = [x, y].iter().filter_map(|at| self.place(*at)).chain(plugs.iter().cloned()).collect();
        let fix = link.cable().and_then(|_| wires::by_name(whole, &whole.links[i])).map(Fix::Pins);
        let mut tell = |level, kind, says: String, help: &str| {
            let f = self.add(level, kind, Some(i), says, help);
            (f.wires, f.places) = (vec![k], places.clone());
            if level == Level::Wrong && fix.is_some() {
                f.fix.clone_from(&fix);
                f.help = "The cable can cross the wires so that each meets its like.".to_owned();
            }
        };
        use NetKind::{Ground, Signal, Supply};
        match (a.kind, b.kind) {
            (Ground, Supply) | (Supply, Ground) => {
                tell(Level::Wrong, "short", format!("{p} lies on {q}: a short circuit. {here}."), "Change the pin on one of the boards.");
            }
            (Supply, Supply) => {
                if let (Some(u), Some(v)) = (a.volts, b.volts)
                    && (u - v).abs() > SAME * u.abs().max(v.abs())
                {
                    let says = format!("{p} lies on {q}, {} on {}. {here}.", amount(u, "V"), amount(v, "V"));
                    tell(Level::Wrong, "other-voltage", says, "Two supplies of different voltage must not meet. Change the pin on one of the boards.");
                }
            }
            (Supply | Ground, Signal) | (Signal, Supply | Ground) => {
                let (signal, still, at) = if a.kind == Signal { (&p, &q, x) } else { (&q, &p, y) };
                // Only what sends would work against it. A pin that asks what is plugged in is often tied like this.
                let sends = whole.member(at.0).and_then(|m| {
                    let net = whole.net(at)?;
                    net.pins.iter().map(|&(p, i)| (&m.parts[p], &m.parts[p].pins[i])).find(|(p, pin)| p.sort != Sort::Plug && pin.kind == Some(PinKind::Output))
                });
                match sends {
                    Some((part, pin)) => {
                        let says = format!("{signal} is sent by {} pin {}, but lies on {still}. {here}.", part.reference, pin.number);
                        tell(Level::Wrong, "signal-on-supply", says, "Change the pin on one of the boards.");
                    }
                    None if whole.net(at).is_some_and(|n| n.own_name().is_some_and(|n| job(&n).is_some())) => {
                        tell(Level::Wrong, "signal-on-supply", format!("{signal} lies on {still}. {here}."), "Change the pin on one of the boards.");
                    }
                    None if whole.net(at).is_some_and(|n| n.own_name().is_some()) => {
                        tell(Level::Note, "tied", format!("{signal} is tied to {still}. {here}."), "Fine if the signal is meant to be fixed like that.");
                    }
                    None => {}
                }
            }
            (Signal, Signal) => {
                let (Some(m), Some(n)) = (a.own_name(), b.own_name()) else { return };
                if plain(&m) == plain(&n) {
                    return;
                }
                let jobs = [job(&m), job(&n)];
                let (s, t) = (a.title().unwrap_or(m.clone()), b.title().unwrap_or(n.clone()));
                match jobs {
                    [Some(Job::Tx), Some(Job::Rx)] | [Some(Job::Rx), Some(Job::Tx)] => {}
                    [Some(u), Some(v)] if u != v => swapped.push((k, format!("{s} meets {t}"))),
                    [Some(Job::Tx), Some(Job::Tx)] | [Some(Job::Rx), Some(Job::Rx)] => {}
                    [Some(_), Some(_)] => {}
                    _ => {
                        // The same name is on the other plug, but at another pin.
                        let there = |side: usize, name: &str| names[side].get(&plain(name)).filter(|p| !p.contains(&wire.numbers[side].as_str())).and_then(|p| p.first().copied());
                        if let Some(pin) = there(1, &m) {
                            swapped.push((k, format!("{s} meets {t}, but {s} of {} is at pin {pin}", link.ends[1].board)));
                        } else if let Some(pin) = there(0, &n) {
                            swapped.push((k, format!("{t} meets {s}, but {t} of {} is at pin {pin}", link.ends[0].board)));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn nets(&mut self) {
        let whole = self.whole;
        for net in &whole.nets {
            let boards: BTreeSet<usize> = net.iter().map(|n| n.0).collect();
            let on: Vec<(usize, &Part, &Pin)> = net
                .iter()
                .filter_map(|at| Some((at.0, whole.member(at.0)?, whole.net(*at)?)))
                .flat_map(|(b, m, n)| n.pins.iter().map(move |&(p, i)| (b, &m.parts[p], &m.parts[p].pins[i])))
                .collect();
            let is_supply = net.iter().any(|n| whole.net(*n).is_some_and(|n| n.kind == NetKind::Supply));
            let is_ground = net.iter().any(|n| whole.net(*n).is_some_and(|n| n.kind == NetKind::Ground));
            let places: Vec<_> = net.iter().filter_map(|at| self.place(*at)).collect();
            let link = whole.links.iter().position(|s| s.wires.iter().any(|w| whole.nets_of(s, w)[0].is_some_and(|n| net.contains(&n))));
            let before = self.found.len();
            let fix = link.filter(|i| whole.product.links[*i].cable().is_some()).and_then(|i| wires::by_name(whole, &whole.links[i]));
            match (is_supply, is_ground) {
                (true, false) => self.supply(net, &on, link),
                (false, false) => self.signal(net, &on, &boards, link),
                // A short is told where it is.
                _ => {}
            }
            for f in &mut self.found[before..] {
                f.places.clone_from(&places);
                if matches!(f.kind, "both-send" | "same-direction") {
                    f.fix = fix.clone().map(Fix::Pins);
                }
            }
        }
    }

    fn supply(&mut self, net: &[At], on: &[(usize, &Part, &Pin)], link: Option<usize>) {
        let whole = self.whole;
        let name = self.whole.says(net[0]);
        let says = |b: usize, p: &Part| format!("{} of {}", p.reference, whole.name(b));
        // Two that make the same supply.
        let mut makers: Vec<(usize, String)> = Vec::new();
        for (b, p, _) in on.iter().filter(|(_, p, pin)| pin.kind == Some(PinKind::PowerOut) && p.sort != Sort::Plug) {
            if !makers.iter().any(|m| m.0 == *b) {
                makers.push((*b, says(*b, p)));
            }
        }
        if let [a, b, ..] = &makers[..] {
            let says = format!("{} and {} both make {}.", a.1, b.1, self.supply_name(net));
            let help = "Two regulators on one line work against each other. Leave the wire of this supply out, or one of the regulators.";
            self.add(Level::Doubt, "two-makers", link, says, help);
        }
        // Two USB plugs on one 5 V line.
        let outside: Vec<(usize, &Part)> = on
            .iter()
            .filter(|(b, p, _)| p.sort == Sort::Plug && family(p).is_some_and(|f| f.name == "USB") && !whole.is_joined(*b, &p.reference))
            .map(|(b, p, _)| (*b, *p))
            .collect();
        if let Some((a, b)) = outside.first().and_then(|a| Some((a, outside.iter().find(|b| b.0 != a.0)?))) {
            let says = format!("{} and {} lie on the same line of {}. With a cable in both, one computer feeds the other.", says(a.0, a.1), says(b.0, b.1), self.supply_name(net));
            self.add(Level::Doubt, "two-usb", link, says, "A diode or a load switch behind each plug keeps them apart.");
        }
        // Somebody takes from it, and nothing gives.
        let takes = on.iter().filter(|(_, p, pin)| p.sort == Sort::Chip && pin.kind == Some(PinKind::PowerIn));
        let takers: BTreeSet<String> = takes.map(|(b, p, _)| says(*b, p)).collect();
        let gives = |(b, p, pin): &(usize, &Part, &Pin)| match p.sort {
            Sort::Plug => !whole.is_joined(*b, &p.reference),
            Sort::Chip => !matches!(pin.kind, Some(PinKind::PowerIn | PinKind::Input | PinKind::NoConnect)),
            Sort::Resistor | Sort::Capacitor | Sort::Idle => false,
            Sort::Other => true,
        };
        if !takers.is_empty() && !on.iter().any(gives) {
            let takers: Vec<&String> = takers.iter().collect();
            let says = format!("Nothing feeds {name}: {} {} from it, and no board makes it or gets it from outside.", listed(&takers, 3), if takers.len() == 1 { "takes" } else { "take" });
            self.add(Level::Wrong, "unfed", link, says, "Join it to a board that has this supply, or add a regulator or a plug for it.");
        }
    }

    fn supply_name(&self, net: &[At]) -> String {
        net.iter().find_map(|at| self.whole.net(*at)?.title()).unwrap_or_else(|| "the supply".to_owned())
    }

    fn signal(&mut self, net: &[At], on: &[(usize, &Part, &Pin)], boards: &BTreeSet<usize>, link: Option<usize>) {
        if boards.len() < 2 {
            return;
        }
        let whole = self.whole;
        let says = |b: usize, p: &Part, pin: &Pin| match pin.name.is_empty() || pin.name == pin.number {
            true => format!("{} pin {} of {}", p.reference, pin.number, whole.name(b)),
            false => format!("{} pin {} of {}", p.reference, pin.name, whole.name(b)),
        };
        let name = net.iter().find_map(|at| whole.net(*at)?.title()).unwrap_or_else(|| self.whole.by_pin(net[0]));
        let chips = || on.iter().filter(|(_, p, _)| p.sort == Sort::Chip);
        // Two that send, by the kinds of their pins, or by their names.
        let sends = |(_, _, pin): &&(usize, &Part, &Pin)| match pin.kind {
            Some(PinKind::Output) => true,
            Some(PinKind::Input | PinKind::OpenCollector | PinKind::OpenEmitter | PinKind::TriState) => false,
            _ => job(&pin.name.to_uppercase()) == Some(Job::Tx),
        };
        let first = chips().find(sends);
        let second = first.and_then(|a| chips().filter(sends).find(|b| b.0 != a.0));
        let is_told = if let (Some(a), Some(b)) = (first, second) {
            let text = format!("{} and {} both send on {name}.", says(a.0, a.1, a.2), says(b.0, b.1, b.2));
            self.add(Level::Wrong, "both-send", link, text, "What sends has to meet what listens. Swap the two lines on one of the boards or in the cable.");
            true
        } else {
            false
        };
        // Only the names say it: `TX` on `TX`.
        let bare = |want: Job| net.iter().filter_map(|at| whole.net(*at)?.own_name()).filter(|n| job(n) == Some(want) && is_bare(n)).count();
        let listens = |(_, _, pin): &&(usize, &Part, &Pin)| pin.kind == Some(PinKind::Input) || job(&pin.name.to_uppercase()) == Some(Job::Rx);
        if !is_told && first.is_none() && chips().find(listens).is_none() && (bare(Job::Tx) > 1 || bare(Job::Rx) > 1) {
            let word = if bare(Job::Tx) > 1 { "TX" } else { "RX" };
            let does = if word == "TX" { "send" } else { "listen" };
            let text = format!("{word} meets {word}. If both names are meant from their own board, both {does}.");
            self.add(Level::Doubt, "same-direction", link, text, "TX of one board belongs to RX of the other. The cable can cross them.");
        }
        let line = net.iter().filter_map(|at| whole.net(*at)?.own_name()).find_map(|n| job(&n).filter(|j| matches!(j, Job::Sda | Job::Scl)));
        if line.is_some() {
            self.i2c(&name, net, on, link);
        }
        self.levels(&name, on, link);
    }

    /// The resistors that pull the lines of I2C up, of all boards together.
    fn i2c(&mut self, name: &str, net: &[At], on: &[(usize, &Part, &Pin)], link: Option<usize>) {
        let whole = self.whole;
        let users: BTreeSet<usize> = on.iter().filter(|(_, p, _)| p.sort == Sort::Chip).map(|o| o.0).collect();
        if users.len() < 2 {
            return;
        }
        let resistors: Vec<_> = on.iter().filter(|(_, p, _)| p.sort == Sort::Resistor).collect();
        if resistors.is_empty() {
            let says = format!("{name} has no resistor to its supply on any board.");
            self.add(Level::Doubt, "no-pull-up", link, says, "I2C needs one on each of its two lines, about 4.7 kΩ, on one of the boards.");
            return;
        }
        // Those with their other end on a supply.
        let mut volts: Option<f64> = None;
        let mut siemens = 0.0;
        let mut count = 0;
        for (b, p, pin) in &resistors {
            let Some(member) = whole.member(*b).filter(|_| p.pins.len() == 2) else { continue };
            let Some(far) = p.pins.iter().find(|o| o.number != pin.number).and_then(|o| member.net_of(o)) else { continue };
            let Some(ohms) = ecad_roles::value::number(&p.value).filter(|v| *v > 0.0) else { continue };
            if far.kind == NetKind::Supply {
                volts = volts.or(far.volts);
                siemens += 1.0 / ohms;
                count += 1;
            }
        }
        if let Some(volts) = volts
            && count > 1
        {
            let (all, least) = (1.0 / siemens, (volts - 0.4) / I2C_AMPS);
            if all < 0.98 * least {
                let says = format!("The {count} pull-up resistors at {name} are {} together, less than the {} that I2C allows at {}.", amount(all, "Ω"), amount(least.round(), "Ω"), amount(volts, "V"));
                self.add(Level::Doubt, "strong-pull-up", link, says, "Leave them out on all boards but one.");
            }
        }
        let length: f64 = whole
            .product
            .links
            .iter()
            .zip(&whole.links)
            .filter(|(_, s)| s.wires.iter().any(|w| whole.nets_of(s, w)[0].is_some_and(|n| net.contains(&n))))
            .filter_map(|(l, _)| Some(l.cable()?.length_mm))
            .sum();
        if length > I2C_LONG {
            let says = format!("{name} runs through {} of cable, which is a lot for I2C.", amount(length / 1000.0, "m"));
            self.add(Level::Doubt, "long-i2c", link, says, "Use a shorter cable, a slow clock, or chips that are made to drive long lines of I2C.");
        }
    }

    /// The voltage a chip runs from, if all its supply pins say the same.
    fn runs_from(&self, board: usize, part: &Part) -> Option<f64> {
        let member = self.whole.member(board)?;
        let pins = part.pins.iter().filter(|p| p.kind == Some(PinKind::PowerIn));
        let mut volts = pins.filter_map(|p| member.net_of(p)).filter(|n| n.kind == NetKind::Supply).map(|n| n.volts);
        let first = volts.next()??;
        volts.all(|v| v.is_some_and(|v| (v - first).abs() < 0.05)).then_some(first)
    }

    /// A chip with a higher supply than another one that it talks to.
    fn levels(&mut self, name: &str, on: &[(usize, &Part, &Pin)], link: Option<usize>) {
        let chips = on.iter().filter(|(_, p, _)| p.sort == Sort::Chip);
        let mut all: Vec<(f64, usize, &Part, &Pin)> = chips.filter_map(|(b, p, pin)| Some((self.runs_from(*b, p)?, *b, *p, *pin))).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let can_send = |pin: &Pin| matches!(pin.kind, Some(PinKind::Output | PinKind::Bidirectional | PinKind::TriState));
        let (Some(low), Some(high)) = (all.first(), all.iter().rev().find(|c| can_send(c.3))) else { return };
        // Lines of I2C are pulled up, not driven, so there only the resistors count.
        if high.0 < 1.25 * low.0 || low.1 == high.1 || matches!(job(&name.to_uppercase()), Some(Job::Sda | Job::Scl)) {
            return;
        }
        let whole = self.whole;
        let who = |c: &(f64, usize, &Part, &Pin)| format!("{} ({}) of {}", c.2.reference, c.2.value, whole.name(c.1));
        let says = format!("{name} joins {}, which runs from {}, with {} at {}.", who(high), amount(high.0, "V"), who(low), amount(low.0, "V"));
        let help = format!("Look in the data sheet of {} whether this pin stands {}. If not, two resistors or a level shifter help.", low.2.reference, amount(high.0, "V"));
        // One such line says it for all lines between the two.
        let pair = (low.2.reference.clone(), high.2.reference.clone());
        let is_known = |f: &Finding| f.kind == "levels" && f.help.contains(&format!("sheet of {} ", pair.0)) && f.says.contains(&format!("joins {} (", pair.1));
        if !self.found.iter().any(is_known) {
            self.add(Level::Doubt, "levels", link, says, help);
        }
    }

    /// Boards that talk need the same ground.
    fn grounds(&mut self) {
        let whole = self.whole;
        // Boards that a ground joins, as numbers of groups.
        let mut group: Vec<usize> = (0..whole.members.len()).collect();
        let mut signals: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for net in &whole.nets {
            let kinds: Vec<NetKind> = net.iter().filter_map(|n| Some(whole.net(*n)?.kind)).collect();
            let boards: BTreeSet<usize> = net.iter().map(|n| n.0).collect();
            let boards: Vec<usize> = boards.into_iter().collect();
            if kinds.iter().filter(|k| **k == NetKind::Ground).count() >= 2 {
                for b in &boards[1..] {
                    let (from, to) = (group[*b], group[boards[0]]);
                    group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
                }
            }
        }
        for (i, seen) in whole.links.iter().enumerate() {
            let Some([(a, _), (b, _)]) = seen.ends else { continue };
            let joins = seen.wires.iter().any(|w| {
                let nets = whole.nets_of(seen, w).map(|n| n.and_then(|n| whole.net(n)));
                matches!(nets, [Some(a), Some(b)] if a.kind != NetKind::Ground && b.kind != NetKind::Ground && a.pins.len() > 1 && b.pins.len() > 1)
            });
            if joins && group[a] != group[b] {
                signals.entry((a.min(b), a.max(b))).or_insert(i);
            }
        }
        for ((a, b), i) in signals {
            // The ground is there, only at another pin, and that is told already.
            if self.found.iter().any(|f| f.link == Some(i) && f.level == Level::Wrong && matches!(f.fix, Some(Fix::Pins(_)))) {
                continue;
            }
            let says = format!("{} and {} have no common ground.", whole.name(a), whole.name(b));
            self.add(Level::Wrong, "no-ground", Some(i), says, "Every current needs a way back. Add a ground pin to both plugs, or join GND in the cable. Leave it so only if the boards are isolated on purpose.");
        }
    }

    /// Whether the wires of the cables, and the pins of all plugs, carry what flows.
    fn wires(&mut self) {
        let whole = self.whole;
        for (i, link) in whole.product.links.iter().enumerate() {
            let Some(used) = wires::used(whole, i) else { continue };
            let Used { amps, plug_amps, pins, .. } = used;
            if let Some(limit) = plug_amps
                && amps > 1.05 * limit * pins as f64
            {
                let says = format!("Up to {} may flow through {} of {}, which {} {}.", amount(amps, "A"), if pins == 1 { "one pin".to_owned() } else { format!("{pins} pins") }, link.title(), if pins == 1 { "carries" } else { "carry" }, amount(limit * pins as f64, "A"));
                self.add(Level::Doubt, "weak-plug", Some(i), says, "Use more pins for the supply and its ground, or a larger plug.");
            }
            let (Some(cable), Some(wire)) = (link.cable(), used.wire) else { continue };
            let lost = used.lost(cable.length_mm, wire);
            if cable.wire_mm2.is_some() && !used.fits(wire) {
                let says = format!("Wires of {} don’t fit into the plugs of {}.", wire_name(wire), link.title());
                let better = WIRES.iter().map(|w| w.0).filter(|w| used.fits(*w)).min_by(|a, b| (a - wire).abs().total_cmp(&(b - wire).abs()));
                let help = format!("Their contacts take {} to {} mm².", used.range[0], used.range[1]);
                self.add(Level::Wrong, "wire-size", Some(i), says, help).fix = better.map(Fix::Wire);
                continue;
            }
            let is_thin = amps / used.supply_wires as f64 > 1.05 * carries(wire);
            let is_lossy = used.volts.is_some_and(|v| lost > LOST * v.abs());
            if !is_thin && !is_lossy {
                continue;
            }
            let better = WIRES.iter().map(|w| w.0).find(|w| *w > wire && used.fits(*w) && used.suits(cable.length_mm, *w));
            let says = match (is_lossy, used.volts) {
                (true, Some(volts)) => format!("The cable {} loses {} of {} with {} in wires of {}.", link.title(), amount(lost, "V"), amount(volts, "V"), amount(amps, "A"), wire_name(wire)),
                _ => format!("The wires of {} have {}, too thin for {}.", link.title(), wire_name(wire), amount(amps, "A")),
            };
            let help = match better {
                Some(b) => format!("Wires of {} are enough.", wire_name(b)),
                None => "Make the cable shorter, use more wires for the supply and its ground, or a larger plug.".to_owned(),
            };
            self.add(Level::Doubt, "thin-wires", Some(i), says, help).fix = better.map(Fix::Wire);
        }
    }

    /// Boards that nothing joins.
    fn alone(&mut self) {
        let whole = self.whole;
        if whole.product.boards.len() < 2 {
            return;
        }
        for (b, used) in whole.product.boards.iter().enumerate() {
            if whole.member(b).is_some() && !whole.product.links.iter().any(|l| l.ends.iter().any(|e| e.board == used.name)) {
                let says = format!("{} is not connected to any other board.", used.name);
                self.add(Level::Note, "alone", None, says, "Choose one of its plugs and where it goes.");
            }
        }
    }
}
