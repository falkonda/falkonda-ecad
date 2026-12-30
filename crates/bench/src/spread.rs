//! How far the voltages of a board can be off, because no part has exactly its value: resistors, what
//! regulators and diodes hold, and what comes in. Batteries are another matter, see [`Bench::extremes`].
//!
//! Each part is moved to the end of its tolerance, one after the other, and the board is solved again. The
//! sum of what all of them do is the worst that can happen. On nearly all boards some are too high and
//! others too low: 997 of 1,000 stay within the likely range, for parts that are anywhere within their
//! tolerance.

use crate::element::{Curve, Does, Element, End};
use crate::input::NOBODY;
use crate::fault::Fault;
use crate::view::View;
use crate::{Bench, Note, State, Work, three};
use ecad_board::NetId;
use ecad_roles::value::number;
use ecad_roles::{Kind, NetKind};
use rayon::prelude::*;
use std::collections::BTreeMap;

/// How a regulator gets the voltage that it makes.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Set {
    /// By its place in [`Bench::elements`].
    pub element: usize,
    /// Its own part of what it may be off, up or down.
    pub own: f64,
    /// Whether that is from its data sheet.
    pub is_told: bool,
    /// The parts that set it, and how much it changes if they do: both as a part of the whole.
    pub by: Vec<(u32, f64)>,
    /// What it makes if one of them is wrong.
    pub broken: Vec<(Fault, f64)>,
}

/// Something that may be off, with everything that it changes.
struct Cause {
    /// [`NOBODY`] for what comes in from outside.
    part: u32,
    is_told: bool,
    changes: Vec<(usize, Does)>,
}

/// How far a net can be from the voltage that it has with exact parts.
#[derive(Clone, PartialEq, Debug)]
pub struct Spread {
    pub net: NetId,
    pub volts: f64,
    /// 997 of 1,000 boards are no further off than this, up or down.
    pub likely: f64,
    /// No board is, as long as each part is within its tolerance.
    pub worst: f64,
    /// Whether it is a supply. If not, it is something that a chip looks at or that goes to a connector.
    pub is_supply: bool,
    /// The parts that do most of it, with their share. `None` for what comes in from outside.
    pub by: Vec<(Option<u32>, f64)>,
    /// The knob that sets it. Then it is as exact as the person who turns it.
    pub knob: Option<u32>,
}

impl Spread {
    /// Whether only what comes in from outside moves it, and no part of the board.
    pub fn is_only_fed(&self) -> bool {
        self.by.first().is_none_or(|b| b.0.is_none() && b.1 > 0.98)
    }
}

/// What was found, and how much of it was looked at.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Spreads {
    /// Supplies first, then those that are off most.
    pub nets: Vec<Spread>,
    /// Parts whose tolerance is taken as usual, as nothing tells it.
    pub guessed: usize,
    /// Parts that would count too, but were left out to save time.
    pub left_out: usize,
}

/// Usual tolerances, where nothing is told. Resistors on the surface are nearly all sold with 1 %.
const RESISTOR: f64 = 0.01;
const RESISTOR_WITH_WIRES: f64 = 0.05;
/// Of a regulator, with its reference and over temperature.
const REGULATOR: f64 = 0.02;
const ZENER: f64 = 0.05;
const REFERENCE: f64 = 0.01;
/// The forward voltage of a light differs that much from one to the next.
const LIGHT: f64 = 0.07;
/// USB and most power supplies are allowed that.
const SUPPLY: f64 = 0.05;

/// Something that moves no net by more volts than this isn't looked at.
const LITTLE: f64 = 2e-4;

/// The tolerance that the drawing tells for a part, as a part of the whole.
fn told(view: &View, part: u32) -> Option<f64> {
    let percent = |text: &str| {
        let words = text.split(|c: char| c.is_whitespace() || matches!(c, '_' | '/' | ',' | '(' | ')'));
        words.filter_map(|w| w.trim_start_matches(['±', '+', '-']).strip_suffix('%')).find_map(|n| n.parse::<f64>().ok())
    };
    let f = view.footprint(part);
    let field = f.texts.iter().filter(|t| t.field.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("Tolerance")));
    let field = field.map(|t| &t.text).find(|t| !t.trim().is_empty());
    let own = field.and_then(|t| percent(t).or_else(|| number(t.trim().trim_start_matches('±'))));
    let own = own.or_else(|| percent(f.value())).or_else(|| percent(&view.about(part)));
    own.filter(|p| (0.0..=50.0).contains(p)).map(|p| p / 100.0)
}

impl View<'_> {
    /// How far a regulator may be off by itself, as a part of its voltage, and whether its sheet says so.
    pub(crate) fn accuracy(&self, part: u32) -> (f64, bool) {
        let own = self.facts(part).and_then(|f| {
            let key = ["vfb", "vout"].into_iter().find(|k| f.get(k).is_some_and(|v| v.least.is_some() && v.most.is_some()))?;
            let (least, most) = (f.least(key)?, f.most(key)?);
            Some((most - least) / (most + least)).filter(|v| (0.0005..0.2).contains(v))
        });
        own.map_or((REGULATOR, false), |v| (v, true))
    }
}

impl Bench<'_> {
    fn causes(&self, state: &State) -> Vec<Cause> {
        let view = self.view();
        let mut by_part: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, e) in self.elements.iter().enumerate().filter(|(_, e)| e.part != NOBODY) {
            by_part.entry(e.part).or_default().push(i);
        }
        let mut out = Vec::new();
        for (&part, own) in &by_part {
            let kind = view.part_kind(part);
            if kind == Kind::Resistor {
                let usual = match view.footprint(part).lib_id.contains("THT") {
                    true => RESISTOR_WITH_WIRES,
                    false => RESISTOR,
                };
                let (by, is_told) = told(&view, part).map_or((usual, false), |t| (t, true));
                let mut changes: Vec<(usize, Does)> = Vec::new();
                for &i in own {
                    if let Does::Resistor { ohms } = self.elements[i].does {
                        changes.push((i, Does::Resistor { ohms: ohms * (1.0 + by) }));
                    }
                }
                for set in &self.sets {
                    let slope = set.by.iter().find(|s| s.0 == part).map(|s| s.1);
                    changes.extend(slope.and_then(|s| Some((set.element, self.moved(set.element, s * by)?))));
                }
                out.push(Cause { part, is_told, changes });
                continue;
            }
            for &i in own {
                let (by, is_told) = match self.elements[i].does {
                    Does::Linear { .. } | Does::Switching { .. } => {
                        match self.sets.iter().find(|s| s.element == i) {
                            Some(set) => (set.own, set.is_told),
                            None => view.accuracy(part),
                        }
                    }
                    Does::Diode(Curve::Zener(_)) => told(&view, part).map_or((ZENER, false), |t| (t, true)),
                    Does::Shunt { .. } => told(&view, part).map_or((REFERENCE, false), |t| (t, true)),
                    Does::Diode(Curve::Light(_)) => (LIGHT, false),
                    _ => continue,
                };
                let changes = self.moved(i, by).map(|does| (i, does)).into_iter().collect();
                out.push(Cause { part, is_told, changes });
            }
        }
        for input in self.inputs.iter().filter(|i| i.cells == 0 && i.span.is_none()) {
            let changes = self.moved(input.element, SUPPLY).map(|does| (input.element, does)).into_iter().collect();
            out.push(Cause { part: NOBODY, is_told: false, changes });
        }
        // What has no voltage across it changes nothing.
        let at = |end: End| end.net(&view).map_or(0.0, |n| state.volts[n.0 as usize]);
        out.retain(|c| {
            c.changes.iter().any(|(i, does)| match (does, self.elements[*i].does) {
                (Does::Resistor { ohms }, Does::Resistor { ohms: before }) => {
                    let e = &self.elements[*i];
                    (at(e.ends[0]) - at(e.ends[1])).abs() * (ohms / before - 1.0) > LITTLE
                }
                _ => true,
            })
        });
        out
    }

    /// The same element with a voltage that is higher by this part of it.
    fn moved(&self, i: usize, by: f64) -> Option<Does> {
        let more = 1.0 + by;
        Some(match self.elements[i].does {
            Does::Linear { volts, drop, ohms } => Does::Linear { volts: volts * more, drop, ohms },
            Does::Switching { volts, loss, is_up } => Does::Switching { volts: volts * more, loss, is_up },
            Does::Shunt { volts, least, is_upper } => Does::Shunt { volts: volts * more, least, is_upper },
            Does::Diode(Curve::Zener(volts)) => Does::Diode(Curve::Zener(volts * more)),
            Does::Diode(Curve::Light(volts)) => Does::Diode(Curve::Light(volts * more)),
            Does::Source { volts, ohms } => Does::Source { volts: volts * more, ohms },
            _ => return None,
        })
    }

    /// How far supplies, and voltages that chips look at, can be off. `state` is that in normal use. Looks at
    /// no more than `most` parts, those first that have most to say.
    pub fn spreads(&self, state: &State, most: usize) -> Result<Spreads, String> {
        let view = self.view();
        let mut causes = self.causes(state);
        let at = |end: End| end.net(&view).map_or(0.0, |n| state.volts[n.0 as usize]);
        let weight = |c: &Cause| {
            let of = |(i, does): &(usize, Does)| {
                let Element { does: before, ends, .. } = &self.elements[*i];
                match (does, before) {
                    (Does::Resistor { ohms }, Does::Resistor { ohms: before }) => {
                        (at(ends[0]) - at(ends[1])).abs() * (ohms / before - 1.0)
                    }
                    // Supplies come before all others.
                    (Does::Source { .. } | Does::Linear { .. } | Does::Switching { .. }, _) => 1e3,
                    _ => 1.0,
                }
            };
            c.changes.iter().map(of).fold(0.0, f64::max)
        };
        causes.sort_by(|a, b| weight(b).total_cmp(&weight(a)));
        let left_out = causes.len().saturating_sub(most);
        causes.truncate(most);
        let same = self.run_changed(Work::Normal, &|_| None)?;
        let moves: Vec<Vec<f64>> = causes
            .par_iter()
            .map(|c| {
                let change = |i: usize| c.changes.iter().find(|n| n.0 == i).map(|n| n.1);
                // One that finds no rest is no reason to tell nothing of the others.
                let Ok(own) = self.run_changed(Work::Normal, &change) else { return Vec::new() };
                own.volts.iter().zip(&same.volts).map(|(a, b)| a - b).collect()
            })
            .collect();
        let supplies: Vec<NetId> = self.supplies(state).into_iter().map(|s| s.net).collect();
        let mut nets = Vec::new();
        for (n, &volts) in same.volts.iter().enumerate() {
            let net = NetId(n as u32);
            let is_supply = supplies.contains(&net);
            if volts.abs() < 0.02 || !is_supply && !self.is_looked_at(&same, net) {
                continue;
            }
            let own = moves.iter().enumerate().filter_map(|(i, m)| Some((i, *m.get(n)?)));
            let mut own: Vec<(usize, f64)> = own.filter(|m| m.1.abs() > 1e-6 && m.1.is_finite()).collect();
            let worst: f64 = own.iter().map(|m| m.1.abs()).sum();
            let squares: f64 = own.iter().map(|m| m.1 * m.1).sum();
            if worst < 5e-4 * volts.abs() {
                continue;
            }
            own.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
            let by = own.iter().take(3).map(|&(i, v)| {
                let part = causes[i].part;
                (Some(part).filter(|p| *p != NOBODY), v * v / squares)
            });
            // Anywhere within its tolerance, a part is off by a third of its square on average.
            let likely = (3.0 * squares).sqrt().min(worst);
            let by = by.collect();
            let knob = self.knob(net);
            nets.push(Spread { net, volts, likely, worst, is_supply, by, knob });
        }
        nets.sort_by(|a, b| {
            let off = |s: &Spread| s.likely / s.volts.abs();
            b.is_supply.cmp(&a.is_supply).then(off(b).total_cmp(&off(a)))
        });
        let guessed = causes.iter().filter(|c| !c.is_told).count();
        Ok(Spreads { nets, guessed, left_out })
    }

    /// The knob that sets the voltage of a net, if a regulator has one.
    fn knob(&self, net: NetId) -> Option<u32> {
        let view = self.view();
        let makes = |set: &&Set| {
            let e = &self.elements[set.element];
            [e.ends[1], e.ends[3]].iter().any(|end| end.net(&view).is_some_and(|n| self.rails.of(n) == self.rails.of(net)))
        };
        // Its middle leads to both of its ends.
        let is_knob = |part: &u32| self.elements.iter().filter(|e| e.part == *part && matches!(e.does, Does::Resistor { .. })).count() == 2
            && view.by_number(*part).len() == 3;
        self.sets.iter().filter(makes).flat_map(|s| &s.by).map(|b| b.0).find(is_knob)
    }

    /// Whether a net is one that a chip measures: between two supplies, through resistors.
    fn is_looked_at(&self, state: &State, net: NetId) -> bool {
        let view = self.view();
        if view.roles.kind(net) != NetKind::Signal {
            return false;
        }
        let own = view.on(net);
        let is_read = own.iter().any(|r| matches!(view.part_kind(r.part), Kind::Chip | Kind::Connector));
        // One that is pulled all the way to a supply is a level and no measure.
        let here = state.volts[net.0 as usize];
        let far: Vec<f64> = own
            .iter()
            .filter(|r| view.part_kind(r.part) == Kind::Resistor)
            .filter_map(|r| Some(state.volts[view.net(view.roles.other_side(*r)?).0 as usize]))
            .collect();
        let is_between = far.iter().any(|v| *v > here + 0.02) && far.iter().any(|v| *v < here - 0.02);
        is_read && is_between
    }

    /// Supplies that are too high for a chip on some boards though not on most, and those that are off by
    /// much.
    pub fn spread_notes(&self, spreads: &Spreads) -> Vec<Note> {
        /// What chips take without a word, as a part of their supply.
        const FINE: f64 = 0.05;
        let view = self.view();
        let mut out = Vec::new();
        for s in spreads.nets.iter().filter(|s| s.is_supply && s.knob.is_none()) {
            let name = view.net_name(s.net);
            let by: Vec<String> = s.by.iter().filter(|b| b.1 > 0.2).filter_map(|b| Some(view.name(b.0?))).collect();
            let why = if by.is_empty() { String::new() } else { format!(" That is mostly because of {}.", by.join(" and ")) };
            let high = s.volts + s.likely;
            let weakest = self.weakest(s.net).filter(|w| s.volts <= w.1 && high > w.1);
            let text = match weakest {
                Some((part, limit)) => format!(
                    "{name} can be up to {} V on some boards, as parts differ, and {} is made for {} V.{why}",
                    three(high),
                    view.name(part),
                    three(limit)
                ),
                // What comes in from outside isn't up to this board.
                None if s.likely > FINE * 1.2 * s.volts.abs() && !by.is_empty() => format!(
                    "{name} can be anywhere from {} to {} V, as parts differ.{why}",
                    three(s.volts - s.likely),
                    three(high)
                ),
                None => continue,
            };
            out.push(Note { part: weakest.map(|w| w.0), net: Some(s.net), during: None, is_bad: false, text });
        }
        out
    }
}
