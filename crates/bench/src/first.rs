//! The first switch-on of a real board, step by step: what to look at, where to measure, what it should be,
//! and what is probably broken if it isn't. See [`crate::fault`] for how that is found.
//!
//! A person works on real copper by this. So it never says that a board is safe, it stops where voltages can
//! kill, and it says how to keep a mistake small: without power first, then with little current.

use crate::fault::{Cases, Verdict, shown};
use crate::report::{Runs, all_pins, filled};
use crate::view::View;
use crate::{Bench, Settings, amps, three};
use ecad_board::{Board, NetId, PadKind};
use ecad_heat::Body;
use ecad_intent::Intent;
use ecad_roles::{Drawn, Kind, NetKind, PadRef, Roles};
use ecad_rules::{NoShapes, Rules};
use ecad_schematic::Design;
use std::collections::{BTreeMap, BTreeSet};

/// What one does in a step.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Look,
    /// Measure resistance, without power.
    Ohms,
    /// Give it power.
    Feed,
    Volts,
    /// Feel or see how warm parts are.
    Warm,
}

/// Where the two tips of a meter go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tips {
    pub red: PadRef,
    pub black: PadRef,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Step {
    pub act: Act,
    /// What to do, in a few words.
    pub title: String,
    pub text: String,
    pub net: Option<NetId>,
    pub tips: Option<Tips>,
    /// What the meter should show, in volts or ohms.
    pub range: Option<(f64, f64)>,
    /// What to do or to look for if it doesn't.
    pub wrong: Vec<String>,
    /// Parts to look at.
    pub parts: Vec<u32>,
}

/// The first switch-on of a board, kept without the board.
#[derive(Clone, PartialEq, Debug)]
pub struct First {
    /// What can hurt people or things. To be read first.
    pub cautions: Vec<String>,
    pub steps: Vec<Step>,
    /// Whether it ends before power is switched on, as that is for somebody who is trained.
    pub is_stopped: bool,
    pub cases: Cases,
    /// Where to measure any net that one can get at.
    pub tips: BTreeMap<NetId, Tips>,
}

/// More volts than this can hurt who touches them, if they are direct.
const TOUCH: f64 = 60.0;
/// So many supplies and signals are measured.
const MOST: usize = 14;
/// So many signals are measured on every board, if it has them.
const FEW: usize = 4;
/// Warmer parts than this are named, in °C.
const WARM: f64 = 50.0;

/// Words that mean mains, in names of nets and values of connectors.
fn is_like_mains(text: &str) -> bool {
    let text = text.to_uppercase();
    let words = ["MAINS", "VAC", "230V", "240V", "220V", "110V", "115V", "120V", "AC_L", "AC_N", "ACL", "ACN", "AC_IN", "AC-IN", "LINE_IN", "LIVE"];
    text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))).any(|w| {
        words.iter().any(|m| w == *m || w.ends_with(m) && w.trim_end_matches(m).chars().all(|c| c.is_ascii_digit() || c == '_'))
    })
}

/// How well one gets at each pad with the tip of a meter, worked out once.
struct Reach<'a> {
    view: View<'a>,
    /// By part and pad. None if not at all.
    pads: Vec<Vec<Option<f64>>>,
    kinds: Vec<Kind>,
}

impl<'a> Reach<'a> {
    fn new(view: View<'a>) -> Reach<'a> {
        let parts = 0..view.roles.parts.len() as u32;
        let kinds: Vec<Kind> = parts.clone().map(|p| view.part_kind(p)).collect();
        let pads = parts.map(|p| {
            let is_absent = view.is_absent(p);
            view.pads(p).map(|r| reach(&view, kinds[p as usize], r).filter(|_| !is_absent)).collect()
        }).collect();
        Reach { view, pads, kinds }
    }

    fn of(&self, r: PadRef) -> Option<f64> {
        self.pads[r.part as usize][r.pad as usize]
    }

    fn is_open(&self, net: NetId) -> bool {
        self.view.on(net).iter().any(|r| self.of(*r).is_some())
    }

    /// Where to measure a net, and where the other tip goes.
    fn tips(&self, net: NetId) -> Option<Tips> {
        let view = self.view;
        let best = |pads: &mut dyn Iterator<Item = PadRef>| {
            let all = pads.filter_map(|r| Some((self.of(r)?, r)));
            all.max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
        };
        // Both ends of one capacitor are easiest.
        let across = |r: &PadRef| -> Option<PadRef> {
            let far = view.roles.other_side(*r)?;
            (self.kinds[r.part as usize] == Kind::Capacitor && view.kind(far) == NetKind::Ground).then_some(far)
        };
        let on = view.on(net);
        let both = best(&mut on.iter().copied().filter(|r| across(r).is_some()));
        let any = best(&mut on.iter().copied())?;
        if let Some((_, red)) = both.filter(|b| b.0 >= 2.4 || b.0 >= any.0) {
            return Some(Tips { red, black: across(&red)? });
        }
        let at = |r: PadRef| Some(view.footprint(r.part).pads.get(r.pad as usize)?.position);
        let (here, side) = (at(any.1)?, view.footprint(any.1.part).side);
        let grounds = view.roles.nets.iter().filter(|n| n.kind == NetKind::Ground).flat_map(|n| &n.pads);
        let near = grounds.filter_map(|&r| {
            let reach = self.of(r)?;
            let far = at(r)?;
            let mm = (f64::from(far.x) - f64::from(here.x)).hypot(f64::from(far.y) - f64::from(here.y)) * 1e-6;
            let turn = if view.footprint(r.part).side == side { 0.0 } else { 40.0 };
            Some((mm + turn - 4.0 * reach, r))
        });
        let black = near.min_by(|a, b| a.0.total_cmp(&b.0))?.1;
        Some(Tips { red: any.1, black })
    }
}

/// How well one can get at a pad with the tip of a meter. None if not at all.
fn reach(view: &View, kind: Kind, r: PadRef) -> Option<f64> {
    let f = view.footprint(r.part);
    let pad = f.pads.get(r.pad as usize)?;
    if pad.kind == PadKind::Mechanical {
        return None;
    }
    let size = pad.stack.on(f.side).size;
    let mm = f64::from(size.x.min(size.y)) * 1e-6;
    let count = view.pads(r.part).count();
    let by_kind = match kind {
        Kind::TestPoint => 5.0,
        Kind::Capacitor | Kind::Resistor | Kind::Diode | Kind::Protection | Kind::Fuse | Kind::Inductor | Kind::Ferrite | Kind::Led => 2.0,
        Kind::Connector if count <= 12 => 1.5,
        // A tip that slips joins two pins there.
        _ if count > 4 && mm < 0.6 => return None,
        _ => 0.5,
    };
    // The pads are covered on parts that stand on them.
    Some(by_kind + mm.min(2.0))
}

impl Bench<'_> {
    /// Whether something on the board hangs on the mains, or looks as if.
    fn has_mains(&self) -> bool {
        let view = self.view();
        let is_plug = |p: u32| {
            matches!(view.part_kind(p), Kind::Connector | Kind::Fuse) && is_like_mains(view.footprint(p).value())
        };
        self.inputs.iter().any(|i| i.is_mains)
            || !self.mains().is_empty()
            || (0..self.parts.len() as u32).any(is_plug)
            || self.board.nets.iter().any(|n| is_like_mains(n.rsplit('/').next().unwrap_or(n)))
    }

    /// Pins beside each other of which one is on this net and the other on ground, the closest first.
    fn bridges(&self, net: NetId) -> Vec<(PadRef, PadRef)> {
        let view = self.view();
        let mut out = Vec::new();
        for &a in view.on(net).iter().filter(|a| view.pads(a.part).count() > 2 && !view.is_absent(a.part)) {
            let f = view.footprint(a.part);
            let Some(pad) = f.pads.get(a.pad as usize) else { continue };
            for b in view.pads(a.part).filter(|&b| view.kind(b) == NetKind::Ground) {
                let Some(other) = f.pads.get(b.pad as usize) else { continue };
                let size = |p: &ecad_board::Pad| { let s = p.stack.on(f.side).size; f64::from(s.x.min(s.y)) };
                let far = (f64::from(pad.position.x) - f64::from(other.position.x))
                    .hypot(f64::from(pad.position.y) - f64::from(other.position.y));
                let gap = (far - (size(pad) + size(other)) / 2.0) * 1e-6;
                if gap < 0.5 {
                    out.push((gap, a, b));
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        out.dedup_by_key(|b| b.1.part);
        out.into_iter().map(|b| (b.1, b.2)).collect()
    }

    /// The least that a good supply shows between itself and ground, in ohms.
    fn least_ohms(&self, runs: &Runs, net: NetId) -> f64 {
        let supply = |s: &crate::State| self.supplies(s).into_iter().find(|o| o.net == net);
        let most = supply(&runs.most).map_or(0.0, |s| s.amps.abs());
        let volts = runs.normal.volts[net.0 as usize].abs();
        // Chips without power take less than at work, so this is far below what a good one shows.
        if most > 0.0 { (volts / most / 5.0).clamp(0.1, 50.0) } else { 50.0 }
    }

    fn cautions(&self, has_mains: bool) -> Vec<String> {
        let view = self.view();
        let mut out = Vec::new();
        if has_mains {
            out.push("This board is made for the mains, which can kill. Don't plug it in yourself unless you are trained for it. This help ends before that: have an electrician do the rest, with an isolating transformer.".to_owned());
        }
        let highest = self.inputs.iter().filter(|i| !i.is_mains).map(|i| i.span.map_or(i.volts, |s| s.1).abs()).fold(0.0, f64::max);
        let made = self.sets.iter().map(|s| match self.elements[s.element].does {
            crate::Does::Linear { volts, .. } | crate::Does::Switching { volts, .. } => volts.abs(),
            _ => 0.0,
        });
        let highest = made.fold(highest, f64::max);
        if highest > TOUCH {
            out.push(format!("There are up to {} V on it. More than {TOUCH} V can hurt or kill: touch nothing while it has power, and keep one hand away. Its capacitors stay full after it is switched off.", three(highest)));
        }
        let cells: Vec<String> = self.inputs.iter().filter(|i| i.cells > 0).filter_map(|i| Some(view.name(i.part?))).collect();
        if !cells.is_empty() {
            out.push(format!("A lithium battery gives as much current as a short takes, and can burn. Leave it off ({}) until all steps are done, and feed the board from a supply that limits the current in its place. Check which way round the plug of your battery is: makers differ.", cells.join(", ")));
        }
        out.push("No list finds every mistake. Switch off at once if something smells, smokes, or gets too hot to touch.".to_owned());
        out
    }

    /// Parts that can be the wrong way round.
    fn with_direction(&self) -> Vec<u32> {
        let view = self.view();
        let is_one = |p: &u32| {
            let lib = view.footprint(*p).lib_id.to_uppercase();
            let is_can = view.part_kind(*p) == Kind::Capacitor && (lib.contains("CP_") || lib.contains("TANTAL"));
            let has = matches!(view.part_kind(*p), Kind::Diode | Kind::Led | Kind::Chip | Kind::Regulator | Kind::Battery);
            (is_can || has) && !view.is_absent(*p) && !view.is_plug(*p)
        };
        (0..self.parts.len() as u32).filter(is_one).collect()
    }

    /// Pins that show whether a processor is held or may run.
    fn resets(&self, runs: &Runs) -> Vec<NetId> {
        let view = self.view();
        let mut out = Vec::new();
        for part in self.programs() {
            let is_reset = |r: &PadRef| matches!(view.pin(*r).trim_start_matches('~'), "NRST" | "RST" | "RESET" | "RESETN" | "RST_N" | "RESET_N" | "CHIP_PU" | "RUN" | "EN");
            let nets = view.pads(part).filter(is_reset).map(|r| view.net(r));
            out.extend(nets.filter(|n| *n != NetId::NONE && runs.normal.volts[n.0 as usize] > 0.5 && view.on(*n).len() > 1));
        }
        out
    }

    /// The first switch-on of this board.
    pub fn first(&self, runs: &Runs) -> Result<First, String> {
        let view = self.view();
        let state = &runs.normal;
        let name = |n: NetId| shown(&view, n);
        let names = |parts: &[u32], most: usize| {
            let own: Vec<&str> = parts.iter().take(most).map(|p| view.part(*p).reference.as_str()).collect();
            let more = if parts.len() > most { format!(" and {} more", parts.len() - most) } else { String::new() };
            own.join(", ") + &more
        };
        let has_mains = self.has_mains();
        let reach = Reach::new(view);

        // The supplies, those that come up first in front.
        let up = |net: NetId| {
            let own = runs.story.as_ref().ok().and_then(|s| s.courses.iter().find(|c| c.net == net));
            own.and_then(|c| c.up).unwrap_or(f64::MAX)
        };
        let is_input = |net: NetId| self.inputs.iter().any(|i| self.rails.of(i.net) == self.rails.of(net));
        let mut supplies: Vec<NetId> = self.supplies(state).into_iter().filter(|s| s.volts.abs() > 0.3).map(|s| s.net).collect();
        supplies.retain(|n| reach.tips(*n).is_some());
        // What only a board plugged on top brings is for later: a tenth of the most power, and it is one.
        let power = |i: &crate::Input| (i.volts * runs.most.amps[i.element][0]).abs();
        let largest = self.inputs.iter().map(power).fold(0.0, f64::max);
        // What comes through the same plug as most of it belongs to it.
        let main = self.inputs.iter().max_by(|a, b| power(a).total_cmp(&power(b))).and_then(|i| i.part);
        let mut inputs: Vec<&crate::Input> = self.inputs.iter().filter(|i| (power(i) >= 0.1 * largest || i.part.is_some() && i.part == main) && power(i) > 0.0).collect();
        inputs.sort_by(|a, b| power(b).total_cmp(&power(a)));
        inputs.truncate(3);
        let later: Vec<NetId> = self.inputs.iter().filter(|i| !inputs.iter().any(|o| o.element == i.element)).map(|i| i.net).collect();
        let unplugged: Vec<usize> = self.inputs.iter().filter(|i| !inputs.iter().any(|o| o.element == i.element)).map(|i| i.element).collect();
        let state = &self.run_without(&unplugged)?;
        let volts = |n: NetId| state.volts[n.0 as usize];
        supplies.retain(|n| !later.iter().any(|l| self.rails.of(*l) == self.rails.of(*n)) && volts(*n).abs() > 0.3);
        // They are sorted by their power.
        let left = supplies.len().saturating_sub(MOST);
        supplies.truncate(MOST);
        supplies.sort_by(|a, b| is_input(*b).cmp(&is_input(*a)).then(up(*a).total_cmp(&up(*b))).then(a.cmp(b)));
        let mut signals = self.resets(runs);
        signals.extend(runs.spreads.nets.iter().filter(|s| !s.is_supply && s.volts.abs() > 0.1).map(|s| s.net));
        let mut seen = BTreeSet::new();
        signals.retain(|n| seen.insert(*n) && !supplies.contains(n) && reach.tips(*n).is_some());
        signals.truncate(MOST / 2);
        // A small board has room for what only plain parts make, such as the middle of two resistors.
        let is_plain = |n: NetId| {
            let own = view.on(n);
            let kinds = || own.iter().filter(|r| !view.is_absent(r.part)).map(|r| view.part_kind(r.part));
            kinds().count() > 1 && kinds().any(|k| k == Kind::Resistor) && kinds().all(|k| matches!(k, Kind::Resistor | Kind::Capacitor | Kind::Led | Kind::Diode))
        };
        let is_new = |n: &NetId| !seen.contains(n) && !supplies.contains(n) && volts(*n).abs() > 0.3 && !supplies.iter().any(|s| (volts(*s) - volts(*n)).abs() < 0.1);
        let room = FEW.saturating_sub(signals.len());
        let plain: Vec<NetId> = (1..self.board.nets.len() as u32).map(NetId).filter(|n| is_new(n) && is_plain(*n) && reach.tips(*n).is_some()).take(room).collect();
        signals.extend(&plain);

        let mut wanted: Vec<NetId> = supplies.iter().chain(&signals).copied().collect();
        wanted.dedup();
        let mut off = vec![0.0; self.board.nets.len()];
        for (n, off) in off.iter_mut().enumerate() {
            // What isn't listed is off by less than can be told, or nobody looks at it.
            let own = runs.spreads.nets.iter().find(|s| s.net.0 as usize == n);
            *off = own.map_or(0.03 * state.volts[n].abs(), |s| s.likely);
        }
        for n in &plain {
            // Lights and cheap resistors differ a lot.
            off[n.0 as usize] = 0.1 * volts(*n).abs();
        }
        // Without a program a chip takes another current, and what diodes and long tracks lose changes by it.
        for n in &wanted {
            let (a, b) = (volts(*n), runs.most.volts[n.0 as usize]);
            off[n.0 as usize] += (a - b).abs().min(0.1 * a.abs());
        }
        let probes: Vec<NetId> = (1..self.board.nets.len() as u32)
            .map(NetId)
            .filter(|n| view.roles.kind(*n) != NetKind::Ground && !self.board.nets[n.0 as usize].is_empty() && reach.is_open(*n))
            .collect();
        let cases = match has_mains {
            true => Cases { volts: state.volts.clone(), off, probes, ..Cases::default() },
            false => self.broken(&wanted, off, probes, &unplugged)?,
        };

        // What feeds another comes before it, whatever comes up first.
        let mut order = Vec::new();
        while let Some(place) = supplies.iter().position(|&n| {
            let needs = |b: NetId| cases.all.iter().any(|c| {
                c.fault == crate::Fault::Grounded(b) && c.volts[n.0 as usize].abs() < 0.3 * volts(n).abs()
            });
            !supplies.iter().any(|&b| b != n && needs(b))
        }).or((!supplies.is_empty()).then_some(0)) {
            order.push(supplies.remove(place));
        }
        let supplies = order;

        let mut steps = Vec::new();
        let turned = self.with_direction();
        let bridges: Vec<Vec<(PadRef, PadRef)>> = supplies.iter().map(|n| self.bridges(*n)).collect();
        let small: Vec<u32> = (0..self.parts.len() as u32)
            .filter(|p| view.part_kind(*p).is_chip() && !view.is_absent(*p) && bridges.iter().flatten().any(|b| b.0.part == *p))
            .collect();
        let mut text = "Leave the power off. Look at the board under good light, best with a magnifier or the camera of a phone.".to_owned();
        if !turned.is_empty() {
            text += &format!(" These must be the right way round, compare pin 1 and the marks with the drawing: {}.", names(&turned, 14));
        }
        if !small.is_empty() {
            text += &format!(" Look for solder between the pins of {}, where a supply lies beside ground.", names(&small, 10));
        }
        steps.push(Step {
            act: Act::Look, title: "Look at every part".into(), text, net: None, tips: None, range: None,
            wrong: vec!["Repair it now, while nothing is broken.".into()],
            parts: turned.iter().chain(&small).copied().collect::<BTreeSet<_>>().into_iter().collect(),
        });
        let mains = self.mains();
        for (&net, bridges) in supplies.iter().zip(&bridges).filter(|n| !mains.contains(n.0)) {
            let least = self.least_ohms(runs, net);
            let mut wrong: Vec<String> = bridges.iter().take(3).map(|(a, b)| {
                let number = |r: &PadRef| view.roles.pad(*r).number.clone();
                format!("Look for solder between the pins {} and {} of {}", number(a), number(b), view.name(a.part))
            }).collect();
            let own = view.on(net).iter().filter(|r| view.part_kind(r.part) == Kind::Capacitor && !view.is_absent(r.part)).map(|r| r.part);
            let own: Vec<u32> = own.collect::<BTreeSet<_>>().into_iter().collect();
            let (turned, plain): (Vec<u32>, Vec<u32>) = own.into_iter().partition(|p| turned.contains(p));
            if !turned.is_empty() {
                wrong.push(format!("These capacitors may be the wrong way round: {}", names(&turned, 8)));
            }
            if !plain.is_empty() {
                wrong.push(format!("A capacitor may be cracked: {}", names(&plain, 8)));
            }
            let mut text = format!("Set the meter to ohms, with no power on the board. Measure between {} and ground, and wait: the value climbs while capacitors fill.", name(net));
            if least < 3.0 {
                text += " This supply feeds so much that a good board shows only a few ohms too. Hold the tips together first and take that value off, and compare with a second board if you have one.";
            }
            steps.push(Step { act: Act::Ohms, title: format!("No short on {}", name(net)), text, net: Some(net), tips: reach.tips(net), range: Some((least, f64::INFINITY)), wrong, parts: Vec::new() });
        }
        if !has_mains {
            for (i, input) in inputs.iter().enumerate() {
                let taken = |s: &crate::State| -s.amps[input.element][0];
                let normal = taken(state);
                let limit = round_up((2.0 * normal).max(0.05));
                let at = input.part.map_or(String::new(), |p| format!(" at {}", view.name(p)));
                // Where its plus and its minus go.
                let plugs = input.part.and_then(|p| {
                    let red = view.pads(p).find(|r| view.net(*r) == input.net)?;
                    let black = view.pads(p).find(|r| view.kind(*r) == NetKind::Ground)?;
                    Some(Tips { red, black })
                });
                let plugs = plugs.or_else(|| reach.tips(input.net));
                let number = |r: PadRef| view.roles.pad(r).number.clone();
                let poles = plugs.map_or("Watch the plus and the minus".to_owned(), |t| {
                    let of = |r: PadRef| if input.part == Some(r.part) { String::new() } else { format!(" of {}", view.name(r.part)) };
                    format!("Plus goes to pin {}{}, minus to pin {}{}", number(t.red), of(t.red), number(t.black), of(t.black))
                });
                let from = if i == 0 { "Set a supply that limits its current" } else { "Switch off, and set a second supply" };
                let volts = input.span.map_or(input.volts, |s| s.0);
                let guess = if input.is_guess { " That voltage is a guess: check it against the drawing first." } else { "" };
                if input.net == NetId::NONE {
                    // The socket of a ready board.
                    steps.push(Step {
                        act: Act::Feed, title: format!("Plug in the USB cable{at}"),
                        text: format!("Use a cheap hub with its own power supply, or a charger, never the only port of your computer. Falkonda expects about {} at rest.", amps(normal)),
                        net: None, tips: None, range: None,
                        wrong: vec![
                            "The lamp on the ready board stays dark, or the hub switches off: pull the cable out. Something is shorted or turned round, so go back to the ohms".into(),
                        ],
                        parts: input.part.into_iter().collect(),
                    });
                    continue;
                }
                let mut text = format!(
                    "{from} to {} V and {}, and join it to {}{at}. {poles}.{guess} Falkonda expects about {} at rest, less as long as chips have no program.",
                    three(volts), amps(limit), name(input.net), amps(normal)
                );
                if view.names(input.part.unwrap_or(0)).contains("USB") && input.part.is_some() {
                    text += " Without such a supply, use a cheap hub with its own power supply, never the only port of your computer.";
                }
                steps.push(Step {
                    act: Act::Feed, title: format!("Give {} power, with little current", name(input.net)), text, net: Some(input.net), tips: plugs, range: None,
                    wrong: vec![
                        format!("It goes to its limit of {} at once: switch off. Something is shorted or turned round, so go back to the ohms", amps(limit)),
                        "It takes nothing at all: the plug, a fuse or a switch in the way is open".into(),
                    ],
                    parts: input.part.into_iter().collect(),
                });
            }
            // The regulator that a resistor belongs to, by what it makes.
            let is_of_other = |fault: crate::Fault, net: NetId| {
                let set = self.sets.iter().find(|s| s.broken.iter().any(|b| b.0 == fault));
                let out = set.and_then(|s| self.elements[s.element].ends[3].net(&view));
                out.is_some_and(|o| self.rails.of(o) != self.rails.of(net))
            };
            for (&net, is_supply) in supplies.iter().map(|n| (n, true)).chain(signals.iter().map(|n| (n, false))) {
                let (low, high) = cases.range(net);
                let from = self.supplies(state).into_iter().find(|s| s.net == net).and_then(|s| s.from.first().map(|e| self.elements[*e].part));
                let from = from.filter(|p| (*p as usize) < self.parts.len()).map(|p| format!(" It comes from {}.", view.name(p)));
                let text = format!("Set the meter to volts, direct (V with a straight line).{}", from.unwrap_or_default());
                // What would be the cause, for the ways in which it can be wrong.
                let mut wrong = Vec::new();
                let right = volts(net);
                let is_input = is_supply && is_input(net);
                let knob = runs.spreads.nets.iter().find(|s| s.net == net).and_then(|s| s.knob);
                let text = match knob {
                    Some(knob) => format!("{text} Turn {} until it shows what you need, about {} V in the middle.", view.name(knob), three(right)),
                    None => text,
                };
                if is_input {
                    wrong.push("Far less than your supply shows: something takes all it gives, so switch off and go back to the ohms".to_owned());
                    wrong.push("Nothing, though your supply gives volts: the cable or the plug doesn't make contact".to_owned());
                    wrong.push("Below zero: plus and minus are swapped. Switch off at once".to_owned());
                }
                let known: Vec<(NetId, f64)> = supplies.iter().take_while(|n| **n != net).map(|n| (*n, volts(*n))).collect();
                let by = |fits: &dyn Fn(f64) -> bool| -> Vec<&str> {
                    let own = cases.all.iter().filter(|c| fits(c.volts[net.0 as usize]) && !is_of_other(c.fault, net));
                    // What was measured before was right.
                    let own = own.filter(|c| known.iter().all(|k| (c.volts[k.0.0 as usize] - k.1).abs() < 0.05 * k.1.abs() + 0.05));
                    own.take(3).map(|c| c.says.as_str()).collect()
                };
                let sign = right.signum();
                for (words, own) in [
                    ("Near 0 V", by(&|v| v.abs() < 0.15 * right.abs())),
                    ("Too low", by(&|v| v * sign >= 0.15 * right.abs() && v * sign < right.abs() - 0.05 * right.abs())),
                    ("Too high", by(&|v| v * sign > right.abs() * 1.05)),
                ] {
                    if !own.is_empty() && !is_input {
                        wrong.push(format!("{words}: {}", own.join("; or ")));
                    }
                }
                let title = format!("Measure {}{}", name(net), if is_supply { "" } else { ", a signal" });
                steps.push(Step { act: Act::Volts, title, text, net: Some(net), tips: reach.tips(net), range: Some((low, high)), wrong, parts: Vec::new() });
            }
            let hot: Vec<_> = self.hot(runs).into_iter().filter(|h| h.celsius > WARM).take(6).collect();
            let list: Vec<String> = hot.iter().map(|h| format!("{} {}", view.name(h.part), crate::degrees(h.celsius))).collect();
            let text = match list.is_empty() {
                true => "Let it run for five minutes. No part should get more than warm: you can keep a finger on 50 °C for some seconds.".to_owned(),
                false => format!("Let it run for five minutes. With all at their most, these may get warm inside: {}. Hold your hand a bit above first, or use a thermal camera.", list.join(", ")),
            };
            steps.push(Step {
                act: Act::Warm, title: "See what gets warm".into(), text, net: None, tips: None, range: None,
                wrong: vec!["Another part gets hot: switch off. It is broken, turned round, or something behind it is shorted".into()],
                parts: hot.iter().map(|h| h.part).collect(),
            });
        }
        let mut cautions = self.cautions(has_mains);
        if left > 0 {
            cautions.push(format!("{left} supplies with less power are not in this list."));
        }
        let later: BTreeSet<String> = later.iter().filter(|n| view.on(**n).len() > 1).map(|n| name(*n)).collect();
        if !later.is_empty() {
            let own: Vec<String> = later.into_iter().collect();
            cautions.push(format!("Leave everything unplugged that hangs on this board. What it would bring comes later: {}.", own.join(", ")));
        }
        let tips = cases.probes.iter().filter_map(|n| Some((*n, reach.tips(*n)?))).collect();
        Ok(First { cautions, steps, is_stopped: has_mains, cases, tips })
    }
}

/// The next usual setting of a supply above this current.
fn round_up(amps: f64) -> f64 {
    let steps = [0.05, 0.1, 0.15, 0.2, 0.3, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 5.0, 7.5, 10.0, 15.0, 20.0, 30.0];
    steps.into_iter().find(|s| *s >= amps).unwrap_or(amps)
}

impl First {
    /// Works all out for a board. `design` is its schematic, if there is one.
    pub fn of(board: Board, design: Option<&Design>, know: &Settings) -> Result<First, String> {
        let board = filled(board)?;
        let roles = Roles::with_pins(&board, &Drawn::default(), &all_pins(&board, design));
        let intent = Intent::of(&board, &roles, &Rules::load(&board, &NoShapes));
        let bench = Bench::new(&board, &roles, &intent, know);
        let body = Body::new(&board).ok_or("this board has no outline yet")?;
        bench.first(&bench.run_all(&body)?)
    }

    /// What to say where no single broken part explains what was read.
    pub fn otherwise(&self, read: &[(NetId, f64)]) -> String {
        let again = "No single broken part explains this. Measure once more, with the meter on direct volts and the black tip on ground.";
        let wrong = read.iter().find(|r| !self.cases.is_right(r.0, r.1));
        let is_supply = |net: NetId| self.steps.iter().any(|s| s.act == Act::Ohms && s.net == Some(net));
        let more = match wrong {
            Some(&(net, volts)) => {
                let (low, high) = self.cases.range(net);
                let right = (low + high) / 2.0;
                let part = volts / right;
                if part < -0.02 {
                    "Below zero means that the two tips or the supply are swapped."
                } else if part > 1.0 {
                    "Too much: a resistor of another value sits where the voltage is set, or two supplies are joined by solder. Switch off, as chips may not stand it."
                } else if is_supply(net) {
                    "Too little, but not nothing: something takes more than this supply can give. Switch off, look for solder between pins and for chips that are turned round, and feel what got hot."
                } else {
                    "Then look for two mistakes at once, or for a pin that a program drives."
                }
            }
            None => "",
        };
        format!("{again} {more}").trim_end().to_owned()
    }

    /// What is probably wrong, by what was read at the steps that measure volts.
    pub fn judge(&self, read: &[(NetId, f64)]) -> Verdict {
        self.cases.judge(read)
    }
}
