//! Changes the schematic so that nets are on other pins. Nothing that is drawn moves: a name at a pin gets
//! another text, and a wire to a pin that is no longer the right one becomes a name at both of its ends.

use crate::uses::Processor;
use ecad_edit::EditError;
use ecad_geom::{Pt, format_mm, pt};
use ecad_schematic::{Design, Item, Label, LabelKind, Nets, Page, Shape};
use ecad_sexpr::markup::escape_net_name;
use ecad_sexpr::{NodeId, escape};
use std::collections::{BTreeMap, BTreeSet};

/// The name that stands for a net at its new pin.
#[derive(Clone)]
struct Tag {
    kind: LabelKind,
    text: String,
    shape: Shape,
}

/// What is at a pin.
enum Hold {
    Nothing,
    /// Only a name, maybe on a short wire of its own.
    Name(NodeId, LabelKind),
    /// Wires that lead to something else, and where. The direction leads back along them.
    Wires { gone: Vec<NodeId>, end: Pt, back: Pt },
    /// Something else touches the pin itself.
    Direct,
}

fn other_end(l: [Pt; 2], p: Pt) -> Pt {
    if l[0] == p { l[1] } else { l[0] }
}

fn is_on([a, b]: [Pt; 2], p: Pt) -> bool {
    let (u, v) = (b - a, p - a);
    i128::from(u.x) * i128::from(v.y) == i128::from(u.y) * i128::from(v.x)
        && (a.x.min(b.x)..=a.x.max(b.x)).contains(&p.x)
        && (a.y.min(b.y)..=a.y.max(b.y)).contains(&p.y)
}

/// Follows the wire from a pin to the first thing that is not just more wire.
fn hold(page: &Page, pins: &BTreeMap<(i32, i32), usize>, at: Pt) -> Hold {
    let wires: Vec<_> = page.lines.iter().filter(|l| !l.is_bus && l.from != l.to).collect();
    let mut gone: Vec<NodeId> = Vec::new();
    let mut names: Vec<&Label> = page.labels.iter().filter(|l| l.at == at).collect();
    let (mut here, mut before) = (at, at);
    if pins.get(&(at.x, at.y)).is_some_and(|n| *n > 1) {
        return Hold::Direct;
    }
    loop {
        let ends: Vec<_> = wires
            .iter()
            .filter(|l| !gone.contains(&l.node) && (l.from == here || l.to == here))
            .collect();
        // Something ends on the middle of a wire that goes on.
        let passes = wires.iter().any(|l| {
            !gone.contains(&l.node) && l.from != here && l.to != here && is_on([l.from, l.to], here)
        });
        let is_pin = here != at && pins.contains_key(&(here.x, here.y));
        let is_dot = page.junctions.iter().any(|j| j.at == here);
        if is_pin || passes || (is_dot && ends.len() != 1) || ends.len() > 1 {
            return if here == at { Hold::Direct } else { Hold::Wires { gone, end: here, back: before } };
        }
        let [next] = ends[..] else {
            // It ends in the open, or at a sheet or a bus.
            let is_met = page.sheets.iter().flat_map(|s| &s.pins).any(|p| p.at == here)
                || page.bus_entries.iter().any(|e| e.from == here || e.to == here);
            return match names[..] {
                _ if is_met && here == at => Hold::Direct,
                _ if is_met => Hold::Wires { gone, end: here, back: before },
                [] if gone.is_empty() => Hold::Nothing,
                [one] => Hold::Name(one.node, one.kind),
                _ if gone.is_empty() => Hold::Direct,
                _ => Hold::Wires { gone, end: here, back: before },
            };
        };
        let line = [next.from, next.to];
        // A wire that something joins in the middle ends there for us, which cannot be cut simply.
        let is_joined = page.junctions.iter().any(|j| j.at != line[0] && j.at != line[1] && is_on(line, j.at))
            || pins.keys().any(|&(x, y)| {
                let p = pt(x, y);
                p != line[0] && p != line[1] && is_on(line, p)
            });
        if is_joined {
            return if here == at { Hold::Direct } else { Hold::Wires { gone, end: here, back: before } };
        }
        names.extend(page.labels.iter().filter(|l| l.at != here && is_on(line, l.at)));
        gone.push(next.node);
        (before, here) = (here, other_end(line, here));
        // The last turn tells from where the wire came.
    }
}

fn label(tag: &Tag, at: Pt, out: Pt) -> String {
    let (angle, side) = match (out.x.signum(), out.y.signum()) {
        (-1, _) => (180, "right"),
        (0, -1) => (90, "left"),
        (0, 1) => (270, "right"),
        _ => (0, "left"),
    };
    let shape = match tag.shape {
        Shape::Input => "input",
        Shape::Output => "output",
        Shape::Bidirectional => "bidirectional",
        Shape::TriState => "tri_state",
        Shape::Passive => "passive",
    };
    let (head, shape, bottom) = match tag.kind {
        LabelKind::Global => ("global_label", format!(" (shape {shape})"), ""),
        LabelKind::Hierarchical => ("hierarchical_label", format!(" (shape {shape})"), ""),
        LabelKind::Local => ("label", String::new(), " bottom"),
    };
    let name = escape(&tag.text).into_owned();
    let (x, y) = (format_mm(at.x), format_mm(at.y));
    format!(
        "({head} \"{name}\"{shape} (at {x} {y} {angle}) (effects (font (size 1.27 1.27)) (justify {side}{bottom})))"
    )
}

/// Pins that are joined, whatever their net is called.
fn joined(nets: &Nets) -> BTreeSet<Vec<(String, String)>> {
    let of = |n: &ecad_schematic::Net| {
        let mut all: Vec<_> = n.nodes.iter().map(|n| (n.reference.clone(), n.pin.clone())).collect();
        all.sort();
        all.dedup();
        all
    };
    nets.all.iter().map(of).filter(|n| n.len() > 1).collect()
}

/// The names that are on a net already, on this sheet.
fn known(design: &Design, nets: &Nets, net: usize, sheet: usize) -> Option<Tag> {
    let labels = nets.all[net].items.iter().filter_map(|(s, item)| match item {
        Item::Label(l) if *s == sheet => Some(&design.page(sheet).labels[*l as usize]),
        _ => None,
    });
    let best = labels.min_by_key(|l| match l.kind {
        LabelKind::Global => 0,
        LabelKind::Hierarchical => 1,
        LabelKind::Local => 2,
    })?;
    Some(Tag { kind: best.kind, text: best.text.clone(), shape: best.shape })
}

/// A new name, from what is at the other end.
fn invent(design: &Design, nets: &Nets, own: &Processor, net: usize, taken: &BTreeSet<String>) -> String {
    let clean = |s: &str| -> String {
        let s = s.replace("~{", "").replace('}', "");
        s.chars().map(|c| if c.is_ascii_alphanumeric() || "+-".contains(c) { c } else { '_' }).collect()
    };
    let mut others: Vec<_> = nets.all[net].nodes.iter().filter(|n| n.reference != own.reference).collect();
    // A resistor says little.
    others.sort_by_key(|n| (n.reference.starts_with('R') || n.reference.starts_with('C'), n.reference.clone()));
    let base = others.first().map_or(format!("{}_NET", own.reference), |n| {
        match clean(&n.name) {
            name if name.is_empty() || name == "_" || name == n.pin => clean(&n.reference),
            name => format!("{}_{name}", clean(&n.reference)),
        }
    });
    let is_free = |n: &String| {
        !taken.contains(n)
            && !nets.all.iter().any(|o| o.name.rsplit('/').next() == Some(n))
            && !design.pages.iter().any(|(_, p)| p.labels.iter().any(|l| l.text == *n))
    };
    let more = (2..).map(|k| format!("{base}_{k}"));
    std::iter::once(base.clone()).chain(more).find(is_free).unwrap_or(base)
}

/// Puts nets on other pins, as one step that can be undone. If anything else would change with it, nothing
/// does.
///
/// `chosen` has the functions that the schematic names for a pin afterwards.
pub(crate) fn apply(
    design: &mut Design,
    own: &Processor,
    moves: &[(usize, usize)],
    chosen: &BTreeMap<usize, Option<String>>,
) -> Result<(), EditError> {
    let nets = Nets::new(design);
    let reference = &own.reference;
    // Which pins belong together afterwards.
    let new_pin: BTreeMap<&str, &str> =
        moves.iter().map(|(a, b)| (own.pins[*a].pad.as_str(), own.pins[*b].pad.as_str())).collect();
    let wanted: BTreeSet<Vec<(String, String)>> = joined(&nets)
        .into_iter()
        .map(|n| {
            let turn = |(r, p): (String, String)| match new_pin.get(p.as_str()) {
                Some(new) if r == *reference => (r, (*new).to_owned()),
                _ => (r, p),
            };
            let mut n: Vec<_> = n.into_iter().map(turn).collect();
            n.sort();
            n
        })
        .collect();

    let touched: BTreeSet<usize> = moves.iter().flat_map(|(a, b)| [*a, *b]).collect();
    let sheets: BTreeSet<usize> = touched.iter().map(|p| own.pins[*p].sheet).collect();
    let mut taken = BTreeSet::new();
    let mut jobs = Vec::new();
    for sheet in sheets {
        let page = design.page(sheet);
        let mut pins: BTreeMap<(i32, i32), usize> = BTreeMap::new();
        for p in design.parts.iter().filter(|p| p.sheet == sheet) {
            design.pins(p).for_each(|q| *pins.entry((q.at.x, q.at.y)).or_default() += 1);
        }
        let mut gone: BTreeSet<NodeId> = BTreeSet::new();
        let mut text: Vec<(NodeId, String)> = Vec::new();
        let mut new: Vec<String> = Vec::new();
        let mut functions: Vec<(NodeId, String, Option<String>)> = Vec::new();
        let here = |p: &&usize| own.pins[**p].sheet == sheet;
        // The names, and what is left behind at each pin.
        let mut tags: BTreeMap<usize, Tag> = BTreeMap::new();
        let mut holds: BTreeMap<usize, Hold> = BTreeMap::new();
        for &p in touched.iter().filter(here) {
            let pin = &own.pins[p];
            let placed = design.pin(&design.parts[pin.part], pin.index).ok_or(EditError::Stopped)?;
            holds.insert(p, hold(page, &pins, placed.at));
            if moves.iter().any(|m| m.0 == p) {
                let net = pin.net.ok_or(EditError::Stopped)?;
                let tag = known(design, &nets, net, sheet).unwrap_or_else(|| {
                    let text = escape_net_name(&invent(design, &nets, own, net, &taken));
                    taken.insert(text.clone());
                    Tag { kind: LabelKind::Local, text, shape: Shape::Passive }
                });
                tags.insert(p, tag);
            }
        }
        for &p in touched.iter().filter(here) {
            let pin = &own.pins[p];
            let part = &design.parts[pin.part];
            let placed = design.pin(part, pin.index).ok_or(EditError::Stopped)?;
            let (x, y) = [(-1, 0), (0, 1), (1, 0), (0, -1)][usize::from(placed.pin.angle / 90 % 4)];
            let out = design.symbol(part).turn.apply(pt(x, y));
            let comes = moves.iter().find(|m| m.1 == p).map(|m| &tags[&m.0]);
            let mut is_named = false;
            match &holds[&p] {
                Hold::Direct => {
                    return Err(EditError::Unsupported(page.doc.root(), "another part touches one of the pins"));
                }
                Hold::Nothing => {}
                Hold::Name(node, kind) => match comes {
                    Some(tag) if tag.kind == *kind => {
                        text.push((*node, tag.text.clone()));
                        is_named = true;
                    }
                    _ => {
                        gone.insert(*node);
                        gone.extend(stub(page, placed.at));
                    }
                },
                Hold::Wires { gone: wires, end, back } => {
                    gone.extend(wires.iter().copied());
                    let on: Vec<_> = page.lines.iter().filter(|l| wires.contains(&l.node)).collect();
                    let is_there = |l: &&Label| on.iter().any(|w| is_on([w.from, w.to], l.at));
                    gone.extend(page.labels.iter().filter(is_there).map(|l| l.node));
                    new.extend(tags.get(&p).map(|t| label(t, *end, *back - *end)));
                }
            }
            gone.extend(page.no_connects.iter().filter(|m| m.at == placed.at).map(|m| m.node));
            match comes {
                Some(tag) if !is_named => new.push(label(tag, placed.at, out)),
                None => {
                    // As it was for the pin that is used in its place.
                    let to = moves.iter().find(|m| m.0 == p).map(|m| m.1);
                    if to.is_some() && touched.iter().any(|t| own.pins[*t].crossed) {
                        let (x, y) = (format_mm(placed.at.x), format_mm(placed.at.y));
                        new.push(format!("(no_connect (at {x} {y}))"));
                    }
                }
                _ => {}
            }
            if let Some(function) = chosen.get(&p) {
                functions.push((design.symbol(part).node, pin.number.clone(), function.clone()));
            }
        }
        jobs.push((design.sheets[sheet].page, gone, text, new, functions));
    }
    design.edit_all("Choose better pins", |all| {
        for (page, gone, text, new, functions) in jobs {
            let mut e = all.page(page);
            for (node, words) in text {
                e.set_text(node, &words)?;
            }
            e.delete(&gone.into_iter().collect::<Vec<_>>())?;
            for (symbol, number, function) in functions {
                e.set_function(symbol, &number, function.as_deref())?;
            }
            for item in new {
                e.add(&item)?;
            }
            e.tidy()?;
        }
        let now = all.refresh();
        if joined(&Nets::new(now)) != wanted {
            return Err(EditError::Unsupported(now.pages[0].1.doc.root(), "this would change other nets too"));
        }
        Ok(())
    })
}

/// The wires that carry only a name.
fn stub(page: &Page, at: Pt) -> Vec<NodeId> {
    let mut gone = Vec::new();
    let mut here = at;
    while let Some(l) = page
        .lines
        .iter()
        .find(|l| !l.is_bus && !gone.contains(&l.node) && l.from != l.to && (l.from == here || l.to == here))
    {
        gone.push(l.node);
        here = other_end([l.from, l.to], here);
    }
    gone
}
