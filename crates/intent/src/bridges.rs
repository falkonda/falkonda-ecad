//! Pads that thin bridges to an area of copper are not enough for.
//!
//! Areas join pads with a few thin bridges, so that the heat of the soldering iron stays in the pad. The heat
//! of a part and a large current have to go through the same bridges.

use crate::Intent;
use ecad_board::{Board, Edit, EditError, Footprint, Layer, NetId, Pad, PadKind};
use ecad_geom::{Nm, format_mm};
use ecad_rules::Rules;
use ecad_roles::{Kind, NetKind, PadRef, Roles};
use std::collections::{HashMap, HashSet};

/// From so much on through one pad, in amperes, its bridges matter.
const MUCH: f64 = 5.0;
/// A resistor of less than this only measures a large current, in ohms.
const SHUNT: f64 = 0.02;
/// A pad so many times as large as the usual one of its part leads heat away, in square nanometres at least this.
const TAB: (f64, f64) = (2.0, 1.5e12);
/// Pads of plugs and terminals for much current are at least so large.
const PLUG: f64 = 4e12;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Reason {
    /// It leads the heat of its part away.
    Heat,
    /// A power transistor or measuring resistor sends its current through it. How much is not known.
    Power,
    /// So many amperes at most.
    Amps(f64),
}

/// A pad that should be joined to areas over its whole edge, or with wide bridges.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Strong {
    pub pad: PadRef,
    pub reason: Reason,
}

fn area(f: &Footprint, p: &Pad) -> f64 {
    let size = p.stack.on(f.side).size;
    f64::from(size.x) * f64::from(size.y)
}

/// The pads of a part that lead its heat away: those under a chip, and the tabs of transistors and diodes.
fn tabs(f: &Footprint) -> HashSet<u32> {
    let has_mask = |p: &Pad| [Layer::F_MASK, Layer::B_MASK].iter().any(|&l| p.layers.contains(l));
    let pads = || f.pads.iter().enumerate().filter(|(_, p)| p.kind == PadKind::Smd && has_mask(p));
    let mut areas: Vec<f64> = pads().map(|(_, p)| area(f, p)).collect();
    areas.sort_by(f64::total_cmp);
    let Some(&usual) = areas.get(areas.len() / 2).filter(|_| areas.len() > 2) else { return HashSet::new() };
    let is_tab = |p: &Pad| area(f, p) > TAB.0 * usual && area(f, p) >= TAB.1;
    pads().filter(|(_, p)| is_tab(p)).map(|(i, _)| i as u32).collect()
}

impl Intent {
    /// The pads for which thin bridges are too little, those of each part together.
    pub fn strong_pads(&self, board: &Board, roles: &Roles) -> Vec<Strong> {
        let mut found: HashMap<PadRef, Reason> = HashMap::new();
        // Nets that carry the current of a power stage.
        let mut nets: HashSet<NetId> = HashSet::new();
        for (i, (part, f)) in roles.parts.iter().zip(&board.footprints).enumerate() {
            let pad = |pad: u32| PadRef { part: i as u32, pad };
            let pads = || (0..f.pads.len() as u32).filter(|&p| f.pads[p as usize].net != NetId::NONE && f.pads[p as usize].kind != PadKind::Mechanical);
            let net = |p: u32| f.pads[p as usize].net;
            if part.kind.is_chip() || matches!(part.kind, Kind::Transistor | Kind::Diode | Kind::Led) {
                let tabs = tabs(f);
                found.extend(tabs.iter().map(|&p| (pad(p), Reason::Heat)));
                if part.kind == Kind::Transistor && !tabs.is_empty() {
                    // The gate has a single pad.
                    let alike = |p: u32| pads().filter(|&q| net(q) == net(p)).count();
                    let strong: Vec<u32> = pads().filter(|p| tabs.contains(p) || alike(*p) > 1).collect();
                    nets.extend(strong.iter().map(|&p| net(p)));
                    strong.iter().for_each(|&p| _ = found.entry(pad(p)).or_insert(Reason::Power));
                }
            } else if part.kind == Kind::Resistor && part.value.is_some_and(|v| v > 0.0 && v <= SHUNT) {
                // Others measure at pads of their own, which are smaller.
                let most = pads().map(|p| area(f, &f.pads[p as usize])).fold(0.0, f64::max);
                let strong = pads().filter(|&p| area(f, &f.pads[p as usize]) > (most / 2.0).max(TAB.1));
                strong.for_each(|p| {
                    nets.insert(net(p));
                    found.insert(pad(p), Reason::Power);
                });
            }
        }
        // Where that current comes onto the board and leaves it.
        for (i, part) in roles.parts.iter().enumerate().filter(|(_, p)| matches!(p.kind, Kind::Connector | Kind::Battery | Kind::Fuse)) {
            for (j, p) in part.pads.iter().enumerate().filter(|(_, p)| nets.contains(&p.net) && roles.kind(p.net) != NetKind::Ground) {
                let f = &board.footprints[i];
                if f.pads.get(j).is_some_and(|own| own.net == p.net && area(f, own) >= PLUG) {
                    found.entry(PadRef { part: i as u32, pad: j as u32 }).or_insert(Reason::Power);
                }
            }
        }
        for feed in self.nets.iter().flat_map(|n| &n.feeds) {
            let amps = feed.amps / feed.pads.len().max(1) as f64;
            if amps < MUCH {
                continue;
            }
            for &r in &feed.pads {
                let known = found.entry(r).or_insert(Reason::Amps(amps));
                if !matches!(known, Reason::Amps(a) if *a >= amps) {
                    *known = Reason::Amps(amps);
                }
            }
        }
        let mut out: Vec<Strong> = found.into_iter().map(|(pad, reason)| Strong { pad, reason }).collect();
        out.sort_by_key(|s| (s.pad.part, s.pad.pad));
        out
    }
}

/// Whether somebody already said how areas join a pad.
pub fn is_told(board: &Board, r: PadRef) -> bool {
    let f = &board.footprints[r.part as usize];
    let pad = f.pads[r.pad as usize].node;
    let says = |node, name| board.doc.find(node, name).is_some();
    says(f.node, "zone_connect") || ["zone_connect", "thermal_bridge_width", "thermal_width"].iter().any(|n| says(pad, n))
}

/// Joins the strong pads of nets with areas as well as it goes, but those that somebody already decided on. Gives
/// the names of their parts.
pub fn join_strong_pads(board: &mut Board, rules: &Rules) -> Result<Vec<String>, EditError> {
    let roles = Roles::of(board);
    let strong = Intent::of(board, &roles, rules).strong_pads(board, &roles);
    let areas: HashSet<NetId> = board.zones.iter().filter(|z| z.keepout.is_none() && z.teardrop.is_none()).map(|z| z.net).collect();
    let pad = |r: &PadRef| &board.footprints[r.part as usize].pads[r.pad as usize];
    let weak: Vec<PadRef> = strong.iter().map(|s| s.pad).filter(|r| areas.contains(&pad(r).net) && !is_told(board, *r)).collect();
    if weak.is_empty() {
        return Ok(Vec::new());
    }
    let pads: Vec<Pad> = weak.iter().map(|r| pad(r).clone()).collect();
    let mut names: Vec<String> = weak.iter().map(|r| roles.part(*r).reference.clone()).collect();
    names.dedup();
    board.edit("Join pads with much current or heat", |e| pads.iter().try_for_each(|p| join_well(e, p)))?;
    Ok(names)
}

/// Joins a pad to areas as well as it goes: over its whole edge, or with wide bridges if it has a hole, since
/// that has to be soldered by hand.
pub fn join_well(e: &mut Edit, pad: &Pad) -> Result<(), EditError> {
    let size = pad.stack.on(Layer::F_CU).size;
    let wide: Nm = size.x.min(size.y) / 2;
    let (name, value) = if pad.drill.is_some() { ("thermal_bridge_width", format_mm(wide).to_string()) } else { ("zone_connect", "2".to_owned()) };
    e.change(pad.node, |doc| ecad_edit::values::set_value(doc, pad.node, name, &value))??;
    Ok(())
}
