//! What chips do to the transistors that switch supplies. Most of these chips do what a program
//! says, so a supply that can be on is taken as on, and [`crate::Bench::switched`] tells so.

use crate::element::{Curve, Does, Element, End};
use crate::Grade;
use crate::input::NOBODY;
use crate::known::{self, ChipKind};
use crate::stand::{Builder, PIN, is_supply};
use crate::view::{Rails, View, is_called};
use ecad_board::NetId;
use ecad_roles::{Kind, NetKind, PadRef};
use ecad_schematic::PinKind;
use std::collections::BTreeSet;

/// A supply that something on the board turns on, which is not simulated.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Switched {
    /// The transistor.
    pub part: u32,
    pub net: NetId,
    /// The chip that decides.
    pub by: u32,
}

/// Chips that lead an N-channel transistor as a diode.
const DIODES: [&str; 9] = [
    "LM74700", "LM74610", "LM74800", "LM74810", "LTC4357", "LTC4359", "LTC4376", "LM5050", "LM5051",
];
/// The resistance of the output of a chip, in ohms.
const OUTPUT: f64 = 100.0;
/// Resistors up to this many ohms still move a gate.
const REACHES: f64 = 2.2e5;

/// Whether a pad can be the output of a chip, as far as anything tells.
fn can_drive(v: &View, r: PadRef) -> bool {
    use PinKind::*;
    match v.roles.pad(r).pin {
        Some(Input | PowerIn | PowerOut | NoConnect) => false,
        Some(Output | Bidirectional | TriState | OpenCollector) => true,
        _ => !is_called(&v.pin(r), &["VIN", "IN", "VCC", "VDD", "GND", "VSS", "FB", "EN", "CS"]),
    }
}

/// The voltage over their shunt at which chips that switch by a transistor outside hold the current, in
/// volts: 50 mV for the TPS2490 and most of the LTC family, 55 mV for the LM5069.
const HOLDS: f64 = 0.05;
/// More than this is no shunt, in ohms.
pub(crate) const SHUNT: f64 = 0.2;

/// A supply that a chip switches by transistors outside of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Gated {
    /// The place of the transistor in the elements.
    pub element: usize,
    pub from: NetId,
    pub to: NetId,
    /// The most that it lets through, as far as a shunt tells it.
    pub most: Option<f64>,
}

impl Builder<'_> {
    /// Hot swap controllers, surge stoppers and the like: they feel the current in a shunt and hold the
    /// gates of N-channel transistors above their sources. Known by how they are wired: from their input
    /// through these transistors one gets to the pin that looks at the output.
    pub fn lead_as_switches(&mut self) {
        let v = self.view;
        for part in 0..self.parts.len() as u32 {
            if v.is_absent(part) || !matches!(v.part_kind(part), Kind::Chip | Kind::Regulator) {
                continue;
            }
            let nets = |words: &[&str]| -> Vec<NetId> {
                let own = v.pads(part).filter(|&r| is_called(&v.pin(r), words));
                let own = own.map(|r| v.net(r)).filter(|&n| n != NetId::NONE);
                own.filter(|&n| v.roles.kind(n) != NetKind::Ground).collect()
            };
            let gates = nets(&["GATE", "HGATE"]);
            let ends = nets(&["OUT", "VOUT", "SOURCE", "SRC"]);
            // Chips that switch a coil have a pin for it.
            if gates.is_empty() || ends.is_empty() || !nets(&["SW", "LX", "PHASE", "COMP", "VC", "ITH", "BST", "BOOT"]).is_empty() {
                continue;
            }
            let near: Vec<NetId> = gates.iter().flat_map(|&n| self.reached(n)).collect();
            let mut seen = nets(&["VIN", "IN", "VCC", "VDD", "SENSE", "SENSE+", "SENSE-", "SNS", "UVLO/EN"]);
            seen.retain(|n| !ends.contains(n));
            let mut found: Vec<Gated> = Vec::new();
            let mut shunt: Option<f64> = None;
            loop {
                let before = seen.len();
                for (element, e) in self.elements.iter().enumerate() {
                    let at = |k: usize| e.ends.get(k).and_then(|e| e.net(&v));
                    let (a, b) = match e.does {
                        Does::Resistor { ohms } if ohms <= SHUNT => (at(0), at(1)),
                        Does::Field { is_n: true, .. } if at(1).is_some_and(|n| near.contains(&n)) => (at(0), at(2)),
                        _ => continue,
                    };
                    let (Some(a), Some(b)) = (a, b) else { continue };
                    if [a, b].iter().any(|&n| v.roles.kind(n) == NetKind::Ground) {
                        continue;
                    }
                    let is_field = matches!(e.does, Does::Field { .. });
                    if let Does::Resistor { ohms } = e.does
                        && ohms > PIN
                        && v.part_kind(e.part) == Kind::Resistor
                        && [a, b].iter().any(|n| seen.contains(n))
                    {
                        shunt = Some(shunt.unwrap_or(0.0).max(ohms));
                    }
                    let (from, to) = match (seen.contains(&a), seen.contains(&b)) {
                        (true, false) => (a, b),
                        (false, true) => (b, a),
                        _ => continue,
                    };
                    // What is behind the output is none of its business.
                    if ends.contains(&from) {
                        continue;
                    }
                    seen.push(to);
                    if is_field {
                        found.push(Gated { element, from, to, most: None });
                    }
                }
                if seen.len() == before {
                    break;
                }
            }
            if found.is_empty() || !ends.iter().any(|n| seen.contains(n)) {
                continue;
            }
            self.leads.push(part);
            let mut supply = v.pads(part).filter(|&r| is_called(&v.pin(r), &["VIN", "IN", "VCC", "VDD"]));
            let has_load = self.elements.iter().any(|e| e.part == part);
            if let (Some(supply), false) = (supply.next(), has_load) {
                let (normal, most) = v.known(part).map_or((2e-3, 5e-3), |k| k.amps);
                self.add(part, Does::Load { normal, most, volts: 1.0 }, [End::Pad(supply), v.ground(part)]);
            }
            let low = v.pads(part).find(|&r| {
                is_called(&v.pin(r), &["EN", "ON", "UVLO", "UV", "SHDN"]) && v.kind(r) == NetKind::Ground
            });
            if let Some(pin) = low {
                self.say(part, Grade::Value, format!("off, as its pin {} is at ground", v.pin(pin)));
                continue;
            }
            // Several beside each other share one shunt.
            let most = shunt.map(|ohms| HOLDS / ohms);
            let mut names = Vec::new();
            for own in &found {
                let e = &mut self.elements[own.element];
                let Does::Field { ohms, .. } = e.does else { continue };
                let from_drain = e.ends[0].net(&v) == Some(own.from);
                let (a, b) = if from_drain { (e.ends[0], e.ends[2]) } else { (e.ends[2], e.ends[0]) };
                *e = Element { part: e.part, does: Does::Switch { ohms }, ends: vec![a, b] };
                let switch = e.part;
                names.push(v.part(switch).reference.clone());
                self.say(switch, Grade::Known, format!("held on by {}", v.name(part)));
            }
            let limit = match most {
                Some(amps) => format!(", and lets about {} through, by its shunt", crate::amps(amps)),
                None => String::new(),
            };
            self.say(part, Grade::Known, format!("holds {} on{limit}", names.join(" and ")));
            self.gated.extend(found.into_iter().map(|own| Gated { most, ..own }));
        }
    }

    /// Tells both sides of such a transistor the voltage of the other.
    pub fn learn_gated(&self, rails: &mut Rails) {
        for own in &self.gated {
            match (rails.volts(own.from), rails.volts(own.to)) {
                (Some(volts), None) => rails.learn(own.to, volts),
                (None, Some(volts)) => rails.learn(own.from, volts),
                _ => {}
            }
        }
    }

    /// The signals that are joined to one by resistors, itself first.
    fn reached(&self, net: NetId) -> Vec<NetId> {
        let v = &self.view;
        let mut out = vec![net];
        let mut next = 0;
        while next < out.len() {
            for e in &self.elements {
                if !matches!(e.does, Does::Resistor { ohms } if ohms <= REACHES) {
                    continue;
                }
                let (Some(a), Some(b)) = (e.ends[0].net(v), e.ends[1].net(v)) else { continue };
                let far = match out[next] {
                    n if n == a => b,
                    n if n == b => a,
                    _ => continue,
                };
                if v.roles.kind(far) == NetKind::Signal && !out.contains(&far) {
                    out.push(far);
                }
            }
            next += 1;
        }
        out
    }

    /// The output of a chip that moves one of these nets, and the supply of that chip.
    fn driver(&self, nets: &[NetId]) -> Option<(PadRef, End)> {
        let v = &self.view;
        // Amplifiers and comparators are simulated.
        let supply = |part: u32| {
            let is_simulated = self
                .elements
                .iter()
                .any(|e| e.part == part && matches!(e.does, Does::Amplifier | Does::Comparator { .. }));
            let own = self.elements.iter().filter(|e| e.part == part && !is_simulated);
            own.filter(|e| matches!(e.does, Does::Load { .. })).map(|e| e.ends[0]).next()
        };
        nets.iter().flat_map(|&n| v.on(n)).find_map(|&r| {
            let is_chip = v.part_kind(r.part) == Kind::Chip && can_drive(v, r);
            Some((r, supply(r.part).filter(|_| is_chip)?))
        })
    }

    /// Turns the transistors on that bring power to something. `wanted` are the rails that something
    /// takes power from.
    pub fn turn_on(&mut self, rails: &mut Rails, wanted: &BTreeSet<u32>) -> Vec<Switched> {
        let mut out: Vec<Switched> = Vec::new();
        let mut held: Vec<PadRef> = Vec::new();
        for i in 0..self.elements.len() {
            let v = self.view;
            let e = &self.elements[i];
            // Into the collector or drain, by the base or gate, out of the emitter or source.
            let is_upper = match e.does {
                Does::Field { is_n, .. } => !is_n,
                Does::Bipolar { is_npn } => !is_npn,
                _ => continue,
            };
            let nets = [0, 1, 2].map(|k| e.ends[k].net(&v));
            let (part, [Some(to), Some(gate), Some(from)]) = (e.part, nets) else { continue };
            let is_power = is_supply(&v, from) || rails.volts(from).is_some();
            if !is_upper
                || !is_power
                || !wanted.contains(&rails.of(to))
                || rails.of(to) == rails.of(from)
            {
                continue;
            }
            if v.roles.kind(gate) != NetKind::Signal {
                continue;
            }
            let near = self.reached(gate);
            // Either straight at the gate, or through a second transistor that pulls it down.
            let found = self.driver(&near).map(|(pad, _)| (pad, End::Ground)).or_else(|| {
                let pulls = |e: &&crate::Element| {
                    let is_n = matches!(
                        e.does,
                        Does::Field { is_n: true, .. } | Does::Bipolar { is_npn: true }
                    );
                    let is_near = |k: usize| e.ends[k].net(&v).is_some_and(|n| near.contains(&n));
                    let is_low = e
                        .ends
                        .get(2)
                        .and_then(|s| s.net(&v))
                        .is_some_and(|n| v.roles.kind(n) == NetKind::Ground);
                    is_n && is_low && is_near(0)
                };
                let mut second = self.elements.iter().filter(pulls);
                second.find_map(|e| self.driver(&self.reached(e.ends[1].net(&v)?)))
            });
            let Some((pad, level)) = found else { continue };
            if !held.contains(&pad) {
                self.add(pad.part, Does::Resistor { ohms: OUTPUT }, [End::Pad(pad), level]);
                held.push(pad);
            }
            if let Some(volts) = rails.volts(from) {
                rails.learn(to, volts);
            }
            out.push(Switched { part, net: rails.main(&v, rails.of(to)), by: pad.part });
        }
        out
    }

    /// Joins the lower side of a battery to ground, if nothing is known that does so.
    pub fn join_batteries(&mut self) {
        let v = self.view;
        let is_one =
            |part: u32| known::chip(&v.names(part)).is_some_and(|k| k.kind == ChipKind::Protector);
        let is_guarded = (0..self.parts.len() as u32).any(is_one);
        for net in (0..v.board.nets.len() as u32).map(NetId).filter(|&n| v.is_low(n)) {
            // What is isolated has no other way, so that no current flows here.
            if !v.on(net).is_empty() && (!is_guarded || v.is_return(net)) {
                self.add(NOBODY, Does::Switch { ohms: 0.02 }, [End::Net(net), End::Ground]);
            }
        }
    }

    /// Chips that lead a transistor so that it carries current one way only, as a diode that loses
    /// nearly nothing. They hold its gate some volts above its source, which they make themselves.
    pub fn lead_as_diodes(&mut self) {
        let v = self.view;
        for part in 0..self.parts.len() as u32 {
            if !DIODES.iter().any(|w| v.names(part).contains(w)) || v.is_absent(part) {
                continue;
            }
            let gates = v.pads(part).filter(|&r| is_called(&v.pin(r), &["GATE", "HGATE", "DGATE"]));
            let near: Vec<NetId> = gates.flat_map(|r| self.reached(v.net(r))).collect();
            let mut led = Vec::new();
            for e in &mut self.elements {
                let Does::Field { is_n: true, ohms, .. } = e.does else { continue };
                if e.ends[1].net(&v).is_some_and(|n| near.contains(&n)) {
                    *e = Element {
                        part: e.part,
                        does: Does::Diode(Curve::Ideal(ohms)),
                        ends: vec![e.ends[2], e.ends[0]],
                    };
                    led.push(e.part);
                }
            }
            for &own in &led {
                let says = format!("held on by {}, one way only", v.name(part));
                self.say(own, Grade::Known, says);
            }
            let supply = v.pads(part).find(|&r| is_called(&v.pin(r), &["ANODE", "IN", "VS", "VDD", "SOURCE"]));
            let has_load = self.elements.iter().any(|e| e.part == part);
            if let (Some(supply), Some(own), false) = (supply, v.known(part), has_load) {
                let (normal, most) = own.amps;
                let does = Does::Load { normal, most, volts: 1.0 };
                self.add(part, does, [End::Pad(supply), v.ground(part)]);
            }
            if !led.is_empty() {
                self.say(part, Grade::Known, "leads its transistor as a diode");
            }
        }
    }

    /// A chip that watches a battery holds the gates of its transistors up as long as all is well.
    pub fn protect(&mut self, part: u32) {
        let v = self.view;
        let supplies = self.supplies(part);
        let is_main = |pads: &&Vec<PadRef>| is_called(&v.pin(pads[0]), &["VDD", "VCC", "BAT"]);
        let supply = supplies.iter().find(is_main).or(supplies.first()).map(|pads| pads[0]);
        let is_gate = |r: PadRef| {
            is_called(&v.pin(r), &["OD", "OC", "DO", "CO", "DOUT", "COUT", "DSG", "CHG", "DIS"])
        };
        if let Some(supply) = supply {
            for r in v.pads(part).filter(|&r| is_gate(r)).collect::<Vec<_>>() {
                self.join(part, supply, r, 1000.0);
            }
        }
    }
}
