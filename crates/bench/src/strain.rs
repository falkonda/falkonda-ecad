//! What parts have to bear, against what they are made for. At rest only: what happens for a moment when
//! the board is plugged in is told by its story, and what a coil makes when it is switched off isn't seen.

use crate::capacitor::{Make, make};
use crate::element::{Curve, Does, End};
use crate::heat::resistor_watts;
use crate::input::NOBODY;
use crate::known::{self, ChipKind};
use crate::made::By;
use crate::view::is_called;
use crate::{Bench, Note, State, amps, three};
use ecad_roles::{Kind, NetKind, PadRef};
use std::collections::BTreeMap;

/// What is hard on a part.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum What {
    /// The voltage between its ends.
    Volts,
    /// The same for one with a plus and a minus, which it gets the wrong way round.
    Turned,
    /// The voltage between the gate and the source of a transistor.
    Gate,
    /// That of the supply of a chip.
    Supply,
    /// That at another pin of a chip, which its supply sets the limit for.
    Pin(PadRef),
    Amps,
    /// The current through one contact.
    Contact,
    Watts,
}

/// One thing that a part has to bear.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Strain {
    pub part: u32,
    pub what: What,
    /// The most that it gets in any state, in volts, amperes or watts.
    pub is: f64,
    /// What it is made for.
    pub limit: f64,
    pub by: By,
}

impl Strain {
    /// How much of what it bears is used.
    pub fn share(&self) -> f64 {
        if self.limit > 0.0 { self.is / self.limit } else { f64::INFINITY }
    }

    /// `14.2 V of 16 V`.
    pub fn shown(&self) -> String {
        match self.what {
            What::Turned => format!("{} V the wrong way round", three(self.is)),
            _ => format!("{} of {}", self.amount(self.is), self.amount(self.limit)),
        }
    }

    fn amount(&self, value: f64) -> String {
        match self.what {
            What::Amps | What::Contact => amps(value),
            What::Watts => crate::note::watts(value),
            _ => format!("{} V", three(value)),
        }
    }

    /// What it is about, for a list.
    pub fn about(&self) -> &'static str {
        match self.what {
            What::Volts | What::Turned => "across it",
            What::Gate => "at its gate",
            What::Supply => "as its supply",
            What::Pin(_) => "at a pin",
            What::Amps => "through it",
            What::Contact => "through a contact",
            What::Watts => "of heat",
        }
    }
}

/// Capacitors whose voltage nobody told, with what they need.
#[derive(Clone, PartialEq, Debug)]
pub struct Choice {
    /// The usual voltage to buy, with some to spare.
    pub volts: f64,
    pub parts: Vec<u32>,
}

/// Voltages that capacitors are sold for.
const SOLD: [f64; 14] = [4.0, 6.3, 10.0, 16.0, 25.0, 35.0, 50.0, 63.0, 100.0, 160.0, 250.0, 450.0, 630.0, 1000.0];
/// So much more than it gets a capacitor should be made for.
const SPARE: f64 = 1.5;
/// A chip bears so much more at a pin than its supply has, in volts.
const ABOVE: f64 = 0.3;
/// Chips whose pins bear no more than that. Most others have some that take 5 V.
const STRICT: [&str; 8] = ["ESP32", "ESP8266", "ESP-", "RP2040", "ATMEGA", "ATTINY", "NRF5", "ATSAMD"];

/// From this share on somebody should look at it, though it still bears it.
fn enough(what: What, make: Option<Make>) -> f64 {
    match (what, make) {
        (_, Some(Make::Tantalum)) => 0.6,
        (_, Some(Make::Ceramic { .. } | Make::Steady)) => 0.85,
        (_, Some(_)) => 0.95,
        (What::Volts | What::Gate, _) => 0.85,
        _ => 0.9,
    }
}

impl Bench<'_> {
    /// The states with the highest and the lowest voltage at each input, if any of them has more than one:
    /// batteries full and empty, or what a connector says.
    pub fn extremes(&self) -> Result<Vec<State>, String> {
        let cells = |i: usize| Some(f64::from(self.inputs[i].cells)).filter(|c| *c > 0.0);
        let high = |i: usize| cells(i).map(|c| c * crate::cell::FULL);
        let low = |i: usize| cells(i).map(|c| c * crate::cell::EMPTY).or(self.inputs[i].span.map(|s| s.0));
        let any = |of: &dyn Fn(usize) -> Option<f64>| (0..self.inputs.len()).any(|i| of(i).is_some());
        let mut out = Vec::new();
        if any(&high) {
            out.push(self.run_changed(crate::Work::Normal, &self.fed_with(high))?);
        }
        if any(&low) {
            out.push(self.run_changed(crate::Work::Most, &self.fed_with(low))?);
        }
        Ok(out)
    }

    /// What all parts have to bear in the hardest of these states, the closest to its limit first.
    pub fn strains(&self, states: &[&State]) -> Vec<Strain> {
        let mut found: BTreeMap<(u32, What), Strain> = BTreeMap::new();
        for state in states {
            self.strains_in(state, &mut |s| {
                if s.is.is_finite() && s.is > 1e-6 {
                    let own = found.entry((s.part, s.what)).or_insert(s);
                    if s.is > own.is {
                        *own = s;
                    }
                }
            });
        }
        let mut out: Vec<Strain> = found.into_values().collect();
        out.sort_by(|a, b| b.share().total_cmp(&a.share()));
        out
    }

    fn strains_in(&self, state: &State, add: &mut dyn FnMut(Strain)) {
        let view = self.view();
        let at = |end: End| end.net(&view).map_or(0.0, |n| state.volts[n.0 as usize]);
        for (e, flows) in self.elements.iter().zip(&state.amps).filter(|(e, _)| e.part != NOBODY) {
            let part = e.part;
            let across = |a: usize, b: usize| at(e.ends[a]) - at(e.ends[b]);
            let through = flows.iter().map(|a| a.abs()).fold(0.0, f64::max);
            let mut say = |what, is: f64, (limit, by): (f64, By)| add(Strain { part, what, is, limit, by });
            match e.does {
                Does::Capacitor { farads } => {
                    if let Some(own) = view.capacitor_volts(part) {
                        say(What::Volts, across(0, 1).abs(), own);
                    }
                    if !matches!(make(&view, part, farads), Make::Ceramic { .. } | Make::Steady) {
                        let is_plus = |end: &End| match end {
                            End::Pad(r) => matches!(&*view.roles.pad(*r).number, "1" | "+") || view.pin(*r) == "+",
                            _ => false,
                        };
                        let sign = if is_plus(&e.ends[0]) { 1.0 } else { -1.0 };
                        let back = -sign * across(0, 1);
                        // They bear a little, and what is guessed around them may be off by more.
                        if e.ends.iter().any(is_plus) && back > 0.5 {
                            say(What::Turned, back, (0.0, By::Usual));
                        }
                    }
                }
                Does::Field { .. } | Does::Bipolar { .. } => {
                    if let Some((made, by)) = view.made(part) {
                        made.volts.into_iter().for_each(|v| say(What::Volts, across(0, 2).abs(), (v, by)));
                        made.amps.into_iter().for_each(|a| say(What::Amps, flows[0].abs(), (a, by)));
                    }
                    if matches!(e.does, Does::Field { .. }) && !self.is_driven(e.ends[1]) {
                        say(What::Gate, across(1, 2).abs(), (view.gate_volts(part).0, By::Usual));
                    }
                }
                Does::Diode(curve) => {
                    let Some((made, by)) = view.made(part) else { continue };
                    match curve {
                        Curve::Silicon | Curve::Schottky => {
                            made.volts.into_iter().for_each(|v| say(What::Volts, across(1, 0).max(0.0), (v, by)));
                            made.amps.into_iter().for_each(|a| say(What::Amps, through, (a, by)));
                        }
                        Curve::Zener(_) => {
                            let watts = state.watts[part as usize];
                            made.watts.into_iter().for_each(|w| say(What::Watts, watts, (w, by)));
                        }
                        _ => {}
                    }
                }
                Does::Resistor { .. } if view.part_kind(part) == Kind::Resistor => {
                    if let Some(volts) = view.resistor_volts(part) {
                        say(What::Volts, across(0, 1).abs(), (volts, By::Usual));
                    }
                    if let Some(watts) = resistor_watts(&view.footprint(part).lib_id) {
                        say(What::Watts, state.watts[part as usize], (watts, By::Usual));
                    }
                }
                Does::Coil { .. } => {
                    if let Some(own) = view.coil_amps(part) {
                        say(What::Amps, through, own);
                    }
                }
                Does::Load { .. } => {
                    let high = match e.ends[0] {
                        End::Pad(r) => view.pin(r),
                        _ => continue,
                    };
                    // Pins that are made for more than the rest of the chip.
                    let is_other = is_called(&high, &["VBUS", "VIN", "VBAT", "VM", "5V", "VSUP", "VMOT", "VPP", "VPWR", "VDDH"]);
                    let is = across(0, 1).abs();
                    // Below that it says nothing: a chip for 3.3 V always has 92 % of 3.6 V.
                    if let Some(volts) = view.supply_volts(part).filter(|v| !is_other && is > 1.02 * v) {
                        say(What::Supply, is, (volts, By::Usual));
                    }
                }
                _ => {}
            }
        }
        for part in 0..self.parts.len() as u32 {
            self.at_contacts(state, part, add);
            self.at_pins(state, part, add);
        }
    }

    /// Whether a chip that is made for it moves this gate. It knows how far, and only its direction is
    /// simulated.
    fn is_driven(&self, gate: End) -> bool {
        let view = self.view();
        let Some(net) = gate.net(&view) else { return false };
        let near = view.on(net).iter().filter(|r| view.part_kind(r.part) == Kind::Resistor);
        let near = near.filter_map(|r| Some(view.net(view.roles.other_side(*r)?)));
        let near = near.filter(|n| view.roles.kind(*n) == NetKind::Signal);
        let is_driver = |r: &PadRef| {
            let is_chip = matches!(view.part_kind(r.part), Kind::Chip | Kind::Regulator);
            is_chip && known::chip(&view.names(r.part)).is_none_or(|k| k.kind != ChipKind::Program)
        };
        std::iter::once(net).chain(near).any(|n| view.on(n).iter().any(is_driver))
    }

    /// The current through the contacts of a connector. Those on one net share it.
    fn at_contacts(&self, state: &State, part: u32, add: &mut dyn FnMut(Strain)) {
        let view = self.view();
        let Some((limit, by)) = view.contact_amps(part) else { return };
        let mut flows: BTreeMap<u32, f64> = BTreeMap::new();
        for (e, amps) in self.elements.iter().zip(&state.amps) {
            for (end, amps) in e.ends.iter().zip(amps) {
                if let End::Pad(r) = end
                    && r.part == part
                {
                    *flows.entry(view.net(*r).0).or_default() += amps;
                }
            }
        }
        for (net, amps) in flows {
            let count = view.by_number(part).iter().filter(|r| view.net(**r).0 == net).count().max(1);
            add(Strain { part, what: What::Contact, is: amps.abs() / count as f64, limit, by });
        }
    }

    /// Pins of processors that get more than the supply of these.
    fn at_pins(&self, state: &State, part: u32, add: &mut dyn FnMut(Strain)) {
        let view = self.view();
        let names = view.names(part);
        let is_one = STRICT.iter().any(|s| names.split_whitespace().any(|w| w.starts_with(s)))
            && known::chip(&names).is_some_and(|k| k.kind == ChipKind::Program);
        if !is_one || view.is_absent(part) {
            return;
        }
        let volts = |r: PadRef| state.volts[view.net(r).0 as usize];
        let own = self.elements.iter().filter(|e| e.part == part && matches!(e.does, Does::Load { .. }));
        let supply = own.filter_map(|e| Some(state.volts[e.ends[0].net(&view)?.0 as usize])).fold(0.0, f64::max);
        if supply < 1.0 {
            return;
        }
        for r in view.pads(part).filter(|&r| view.kind(r) == NetKind::Signal) {
            let is_plain = !is_called(&view.pin(r), &["VBUS", "VIN", "5V", "VUSB", "RESET", "~RESET", "RST", "QSPI_SS"]);
            if is_plain && volts(r) > supply + 2.0 * ABOVE {
                add(Strain { part, what: What::Pin(r), is: volts(r), limit: supply + ABOVE, by: By::Usual });
            }
        }
    }

    /// What voltage the capacitors need that don't say theirs, the highest first.
    pub fn choices(&self, states: &[&State]) -> Vec<Choice> {
        let view = self.view();
        let mut needs: BTreeMap<u32, f64> = BTreeMap::new();
        for state in states {
            let at = |end: End| end.net(&view).map_or(0.0, |n| state.volts[n.0 as usize]);
            for e in self.elements.iter().filter(|e| matches!(e.does, Does::Capacitor { .. })) {
                // Those on a ready module are chosen by its maker.
                if view.ready(e.part).is_none() && view.capacitor_volts(e.part).is_none() {
                    let own = needs.entry(e.part).or_default();
                    *own = own.max((at(e.ends[0]) - at(e.ends[1])).abs());
                }
            }
        }
        let mut out: Vec<Choice> = Vec::new();
        for (part, volts) in needs {
            // Any one that is sold bears a few volts.
            let Some(&volts) = SOLD.iter().find(|s| **s >= SPARE * volts).filter(|_| volts > 3.0) else { continue };
            match out.iter_mut().find(|c| c.volts == volts) {
                Some(c) => c.parts.push(part),
                None => out.push(Choice { volts, parts: vec![part] }),
            }
        }
        out.sort_by(|a, b| b.volts.total_cmp(&a.volts));
        out
    }

    /// Parts that get more than they are made for, and those that are close to it.
    pub fn strain_notes(&self, strains: &[Strain]) -> Vec<Note> {
        let view = self.view();
        let mut out = Vec::new();
        let mut near: Vec<&Strain> = Vec::new();
        for s in strains {
            // Its heat has a note of its own, and tells more.
            if s.what == What::Watts && view.part_kind(s.part) == Kind::Resistor {
                continue;
            }
            if s.share() <= 1.0 {
                let farads = self.elements.iter().find_map(|e| match e.does {
                    Does::Capacitor { farads } if e.part == s.part => Some(farads),
                    _ => None,
                });
                let make = farads.map(|f| make(&view, s.part, f));
                if s.share() > enough(s.what, make) && s.what != What::Supply {
                    near.push(s);
                }
                continue;
            }
            let (name, is, limit) = (view.name(s.part), s.amount(s.is), s.amount(s.limit));
            let kind = view.part_kind(s.part);
            let own = match s.by {
                By::Drawing => "the drawing says",
                By::Library => "it is made for",
                By::Usual => "ones like it are made for",
            };
            let text = match (s.what, kind) {
                (What::Turned, _) => format!("{name} is the wrong way round: its minus has {is} more than its plus. It can burst."),
                (What::Volts, Kind::Capacitor) => format!("{name} has {is} across it, and {own} {limit}. It can burst or burn."),
                (What::Volts, Kind::Diode) => format!("{name} has to hold {is} back, and {own} {limit}."),
                (What::Gate, _) => format!(
                    "{name} gets {is} between its gate and its source, and {own} {limit} at most. Two resistors that \
                     divide the voltage, or a zener diode from gate to source, help."
                ),
                (What::Supply, _) => format!("{name} gets {is}, and is made for {limit} at most."),
                (What::Pin(r), _) => format!(
                    "Pin {} of {name} gets {is}, and bears about {limit}, a little above its supply. Two resistors or a level \
                     shifter help.",
                    view.roles.pad(r).number
                ),
                (What::Contact, _) => format!("A contact of {name} carries {is}, and {own} {limit}."),
                (What::Amps, _) => format!("{name} carries {is}, and {own} {limit}."),
                (What::Watts, _) => format!("{name} turns {is} into heat, and {own} {limit}."),
                (What::Volts, _) => format!("{name} has {is} across it, and {own} {limit}."),
            };
            let net = match s.what {
                What::Pin(r) => Some(view.net(r)),
                _ => None,
            };
            out.push(Note { part: Some(s.part), net, during: None, is_bad: true, text });
        }
        if let Some(first) = near.first() {
            /// More are in the list.
            const FEW: usize = 4;
            let name = |s: &&Strain| format!("{} ({} {})", view.part(s.part).reference, s.shown(), s.about());
            let names: Vec<String> = near.iter().take(FEW).map(name).collect();
            let more = if near.len() > FEW { format!(" and {} more", near.len() - FEW) } else { String::new() };
            let text = format!("Close to what they are made for, so better take some that bear more: {}{more}.", names.join(", "));
            out.push(Note { part: Some(first.part), net: None, during: None, is_bad: false, text });
        }
        out
    }
}
