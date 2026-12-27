//! What a person can do wrong with the plug of a battery, though each wire on the page is right: plug
//! it in somewhere else, or with plus and minus swapped.

use super::slips::Slip;
use crate::view::{View, letters};
use ecad_finding::{Finding, Involved, Severity};
use ecad_roles::NetKind;
use ecad_schematic::{Design, Nets};
use std::collections::BTreeMap;

/// A connector with two or three pins and the net of each.
struct Plug {
    part: usize,
    footprint: String,
    nets: BTreeMap<String, usize>,
}

/// Whether some text speaks of a battery that is recharged or replaced, rather than of a "battery LED".
fn is_battery(text: &str) -> bool {
    let words = text.to_uppercase();
    let words = words.split(|c: char| !c.is_ascii_alphanumeric());
    let known = ["BAT", "BATT", "BATTERY", "VBAT", "VBATT", "LIPO", "LIION", "18650", "LIFEPO4"];
    let is_known = |w: &str| known.contains(&w.trim_end_matches(|c: char| c.is_ascii_digit())) || known.contains(&w);
    words.clone().any(is_known) || words.clone().zip(words.skip(1)).any(|w| matches!(w, ("LI", "ION" | "PO" | "POL")))
}

/// Plugs that only fit one way and only into their own kind. Anything goes onto pin headers, and into
/// terminals people put single wires.
fn is_keyed(footprint: &str) -> bool {
    let name = footprint.to_uppercase();
    ["JST", "MOLEX", "HIROSE", "JAE", "AMASS", "XT30", "XT60"].iter().any(|k| name.contains(k))
        && !name.contains("PINHEADER")
        && !name.contains("TERMINAL")
}

fn plugs(design: &Design, nets: &Nets) -> Vec<Plug> {
    let mut on: BTreeMap<&str, BTreeMap<String, usize>> = BTreeMap::new();
    for (n, net) in nets.all.iter().enumerate() {
        for node in &net.nodes {
            on.entry(&node.reference).or_default().insert(node.pin.clone(), n);
        }
    }
    let mut out: Vec<Plug> = Vec::new();
    for (part, p) in design.parts.iter().enumerate() {
        let is_plug = matches!(letters(&p.reference), "J" | "P" | "CN" | "CON" | "X" | "BT" | "BAT");
        let Some(own) = on.get(&*p.reference).filter(|o| is_plug && (2..=4).contains(&o.len())) else { continue };
        if out.iter().any(|q| design.parts[q.part].reference == p.reference) {
            continue;
        }
        let footprint = design.symbol(p).field("Footprint").unwrap_or_default().to_owned();
        out.push(Plug { part, footprint, nets: own.clone() });
    }
    out
}

fn involved(design: &Design, part: usize) -> Involved {
    let p = &design.parts[part];
    let symbol = design.symbol(p);
    Involved {
        node: symbol.node,
        uuid: symbol.uuid.clone(),
        sheet: Some(p.sheet),
        at: symbol.at,
        name: p.reference.clone(),
    }
}

fn finding(design: &Design, kind: Slip, message: String, parts: &[usize]) -> Finding<Slip> {
    let items: Vec<Involved> = parts.iter().map(|&p| involved(design, p)).collect();
    let mut f = Finding::new(kind, Severity::Warning, message, items[0].at);
    f.sheet = items[0].sheet;
    f.items = items;
    f
}

/// The parts that a battery the wrong way round at this plug reaches first, if nothing is in between.
fn reached(design: &Design, nets: &Nets, view: &View, plug: &Plug) -> Vec<String> {
    let plus = plug.nets.values().copied().filter(|&n| view.kinds[n] == NetKind::Supply);
    let on = |n: usize| nets.all[n].nodes.iter().map(|q| q.reference.as_str());
    let own = &*design.parts[plug.part].reference;
    let mut all = Vec::new();
    for n in plus {
        // A diode or a transistor there may be the protection. Which way it helps is not judged.
        if on(n).any(|r| r != own && matches!(letters(r), "D" | "Q" | "T" | "M" | "TVS" | "Z")) {
            return Vec::new();
        }
        let chips = view.chips.iter().filter(|c| matches!(letters(&c.reference), "U" | "IC"));
        let takes = chips.filter(|c| {
            use ecad_schematic::PinKind::{PowerIn, PowerOut};
            c.pins.iter().any(|p| p.net == Some(n) && matches!(p.kind, PowerIn | PowerOut))
        });
        all.extend(takes.map(|c| c.reference.clone()));
    }
    // The transistors that guard a cell against being emptied sit on its minus, and conduct backwards.
    // Any others there may be meant for this.
    let minus = plug.nets.values().copied().filter(|&n| view.kinds[n] != NetKind::Supply);
    let guard = |n: usize| {
        let text = |r: &str| design.parts.iter().find(|p| p.reference == r).map(|p| p.value.to_uppercase());
        on(n).filter_map(text).any(|v| ["DW01", "FS312", "S-8261", "HY2110", "BQ297", "AP9101"].iter().any(|g| v.contains(g)))
    };
    for n in minus {
        if on(n).any(|r| r != own && matches!(letters(r), "D" | "Q" | "T" | "M")) && !guard(n) {
            return Vec::new();
        }
    }
    all.sort();
    all.dedup();
    all
}

pub(super) fn batteries(design: &Design, nets: &Nets, view: &View) -> Vec<Finding<Slip>> {
    let all = plugs(design, nets);
    let name = |n: usize| nets.all[n].name.rsplit('/').next().unwrap_or("");
    let feeds = |p: &&Plug| {
        let part = &design.parts[p.part];
        let supplies = p.nets.values().filter(|&&n| view.kinds[n] == NetKind::Supply);
        let told = is_battery(&part.value) || supplies.clone().any(|&n| is_battery(name(n)));
        told && supplies.count() == 1
    };
    let mut out = Vec::new();
    for battery in all.iter().filter(feeds).filter(|p| is_keyed(&p.footprint)) {
        let own = &design.parts[battery.part].reference;
        let same = |p: &&Plug| p.part != battery.part && p.footprint == battery.footprint && p.nets != battery.nets;
        let others: Vec<&Plug> = all.iter().filter(same).collect();
        if let Some(first) = others.first() {
            let names: Vec<&str> = others.iter().map(|p| &*design.parts[p.part].reference).collect();
            let text = format!("The battery of {own} also fits into {}, which has the same plug", names.join(", "));
            out.push(finding(design, Slip::SamePlug, text, &[battery.part, first.part]));
        }
        let hit = reached(design, nets, view, battery);
        if !hit.is_empty() {
            let text = format!("A battery with plus and minus swapped at {own} reaches {} with nothing in between", hit.join(", "));
            out.push(finding(design, Slip::Reversed, text, &[battery.part]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_batteries_by_name() {
        for yes in ["Li-ion cell", "+BATT", "VBAT", "LiPo 3.7V", "BAT1", "Li-Po", "18650"] {
            assert!(is_battery(yes), "{yes}");
        }
        for no in ["BATHROOM", "+3V3", "Lion", "COMBAT", "FAN"] {
            assert!(!is_battery(no), "{no}");
        }
    }
}
