//! Draws the parts that were chosen next to their chip and connects them, in one step that can be
//! undone.

use crate::advice::{Advice, End, text_of};
use crate::room::{Room, STEP, Shape, on};
use crate::rail::Runs;
use crate::view::{Kind, Pin, View};
use ecad_edit::EditError;
use ecad_geom::{Nm, Pt, Rect, format_mm, pt};
use ecad_library::pack;
use ecad_roles::NetKind;
use ecad_schematic::{Design, EditAll, Item, LabelKind, Nets, Power, Renumber};
use ecad_sexpr::markup::escape_net_name;
use ecad_sexpr::{Doc, NodeId, escape};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What became of each advice.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Added {
    /// The references of the new parts.
    pub parts: Vec<String>,
    /// Places in the list of advice that have to be drawn by hand, with the reason.
    pub left: Vec<(usize, &'static str)>,
    /// Chips that a regulator feeds now.
    pub runs: Vec<Runs>,
}

/// How a net goes on somewhere else on the page.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Tip {
    Power(String),
    Label(LabelKind, String),
}

#[derive(Clone, Debug)]
pub(crate) enum Thing {
    Part { lib: String, at: Pt, quarters: u32, value: String, footprint: String },
    Tip { tip: Tip, at: Pt, out: Pt, ground: bool },
    Wire(Vec<Pt>),
    /// A label or a symbol of a supply that another one takes the place of.
    Erase(NodeId),
}

pub(crate) const UP: Pt = Pt { x: 0, y: -1 };
pub(crate) const DOWN: Pt = Pt { x: 0, y: 1 };
pub(crate) const LEFT: Pt = Pt { x: -1, y: 0 };
pub(crate) const RIGHT: Pt = Pt { x: 1, y: 0 };

pub(crate) fn steps(d: Pt, n: i32) -> Pt {
    pt(d.x * n * STEP, d.y * n * STEP)
}

/// How wide a text is, about. Letters are 1.27 mm high.
fn width(text: &str) -> Nm {
    text.chars().count() as Nm * 1_150_000 + 500_000
}

pub(crate) struct Drawer<'a> {
    pub(crate) design: &'a Design,
    pub(crate) nets: &'a Nets,
    pub(crate) view: View,
    net_of: HashMap<(usize, usize), usize>,
    pub(crate) things: Vec<Thing>,
    /// Labels that were made up for nets that had none, by net or by part and pin.
    pub(crate) made: HashMap<(usize, usize, usize), Tip>,
    pub(crate) ground: String,
    /// Pins of one supply that nothing connected yet, by part and pin.
    pub(crate) joins: Vec<Vec<(usize, usize)>>,
    /// The room on each sheet that is drawn on.
    pub(crate) rooms: BTreeMap<usize, Room>,
    /// Chips whose names are in the way of a symbol, and are put somewhere else.
    pub(crate) names: BTreeSet<usize>,
    /// Which of `joins` is that of ground.
    ground_join: Option<usize>,
    /// Chips that a regulator feeds now.
    pub(crate) runs: Vec<Runs>,
    /// The supplies of these chips.
    pub(crate) fed: BTreeSet<usize>,
}

/// A pin of a chip on the page.
#[derive(Clone, Copy)]
pub(crate) struct At {
    pub(crate) part: usize,
    pub(crate) index: usize,
    pub(crate) net: Option<usize>,
    /// A place in `View::kinds`, where supplies that are not connected yet go together.
    pub(crate) group: Option<usize>,
    pub(crate) tip: Pt,
    /// Away from the chip.
    pub(crate) out: Pt,
}

impl At {
    /// Under which a name that was made up is kept.
    pub(crate) fn key(&self) -> (usize, usize, usize) {
        self.group.or(self.net).map_or((usize::MAX, self.part, self.index), |n| (n, 0, 0))
    }
}

impl<'a> Drawer<'a> {
    pub(crate) fn new(design: &'a Design, nets: &'a Nets) -> Drawer<'a> {
        let mut net_of = HashMap::new();
        for (n, net) in nets.all.iter().enumerate() {
            for (_, item) in &net.items {
                if let Item::Pin { part, pin } = *item {
                    net_of.insert((part as usize, pin as usize), n);
                }
            }
        }
        let view = View::of(design, nets);
        // The ground that most of the design uses.
        let mut uses: BTreeMap<String, usize> = BTreeMap::new();
        for (n, net) in
            nets.all.iter().enumerate().filter(|(n, _)| view.kinds[*n] == NetKind::Ground)
        {
            if let Some(name) = power_name(design, nets, n) {
                *uses.entry(name).or_default() += net.nodes.len() + 1;
            }
        }
        let ground = uses.into_iter().max_by_key(|u| u.1).map_or("GND".to_owned(), |u| u.0);
        Drawer {
            design,
            nets,
            view,
            net_of,
            things: Vec::new(),
            made: HashMap::new(),
            ground,
            joins: Vec::new(),
            rooms: BTreeMap::new(),
            names: BTreeSet::new(),
            ground_join: None,
            runs: Vec::new(),
            fed: BTreeSet::new(),
        }
    }

    fn pin(&self, a: &Advice, number: &str) -> Option<At> {
        self.pin_of(a.part, number)
    }

    pub(crate) fn pin_of(&self, part: usize, number: &str) -> Option<At> {
        let chip = self.view.chips.iter().find(|c| c.part == part)?;
        for &part in &chip.units {
            let p = &self.design.parts[part];
            let turn = self.design.symbol(p).turn;
            if let Some(placed) = self.design.pins(p).find(|q| q.pin.number == number) {
                // The angle leads from the end of the pin to the body.
                let (x, y) =
                    [(-1, 0), (0, 1), (1, 0), (0, -1)][usize::from(placed.pin.angle / 90 % 4)];
                let net = self.net_of.get(&(part, placed.index)).copied();
                let (tip, out) = (placed.at, turn.apply(pt(x, y)));
                let group = chip.pins.iter().find(|p| p.number == number).and_then(|p| p.net);
                return Some(At { part, index: placed.index, net, group, tip, out });
            }
        }
        None
    }

    /// How to reach a net without a wire. It gets a label at the pin if it has no name yet.
    pub(crate) fn tip(&mut self, at: At) -> Tip {
        if let Some(tip) = self.given(at) {
            return tip;
        }
        let key = at.key();
        if let Some(tip) = self.made.get(&key) {
            return tip.clone();
        }
        let part = &self.design.parts[at.part];
        let chip = self.view.chips.iter().find(|c| c.units.contains(&at.part));
        let is_new = at.group.is_some_and(|g| g >= self.nets.all.len());
        let of_group = chip.filter(|_| is_new).and_then(|c| {
            let is_main = |p: &&Pin| p.net == at.group && c.main_supply(p).is_none();
            c.pins.iter().find(is_main)
        });
        let own = self.design.pins(part).find(|p| p.index == at.index);
        let of_pin = chip.zip(own.as_ref()).and_then(|(c, o)| c.pins.iter().find(|p| p.number == o.pin.number));
        // What is called like a ground would be taken for one.
        let is_logic = of_group.or(of_pin).is_some_and(|p| p.is_logic);
        let pin = of_group.map(|p| p.name.as_str()).or(own.map(|p| p.name)).map(|n| if is_logic { "VLOGIC" } else { n });
        let pin = pin.map_or(String::new(), crate::rules::short);
        let clean: String = pin
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || "+-".contains(c) { c } else { '_' })
            .collect();
        let base = format!("{}_{clean}", part.reference.trim_end_matches('?'));
        let label = std::iter::once(base.clone())
            .chain((2..).map(|k| format!("{base}_{k}")))
            .find(|n| !self.is_taken(n));
        let label = label.unwrap_or(base);
        // All pins of a supply that is not connected yet get the label.
        let mut places = self.mates(at);
        if is_new && let Some(tip) = self.output_tip(at) {
            return tip;
        }
        // The regulator that is there feeds it, if the voltage fits.
        if is_new && let Some(tip) = self.join_rail(&places, key) {
            return tip;
        }
        // A supply with a name that everybody knows gets its symbol, if that stands well.
        let symbol = [clean.clone(), format!("+{clean}")].into_iter().find(|n| symbol("power", n).is_some());
        let symbol = symbol.filter(|n| is_new && !self.is_taken(n) && self.is_row(&mut places));
        let tip = match symbol {
            Some(name) => Tip::Power(name),
            None => Tip::Label(LabelKind::Local, label),
        };
        self.made.insert(key, tip.clone());
        self.joins.push(places.iter().map(|p| (p.part, p.index)).collect());
        if let Tip::Power(_) = tip {
            self.crown(&places, &tip);
            return tip;
        }
        self.name_pins(&places, &tip);
        tip
    }

    /// One symbol for pins side by side, on the one in the middle.
    pub(crate) fn crown(&mut self, places: &[At], tip: &Tip) {
        self.things.extend(places.windows(2).map(|w| Thing::Wire(vec![w[0].tip, w[1].tip])));
        let middle = places[places.len() / 2];
        let area = tip_box(tip, middle.tip, UP);
        if let Some(room) = self.rooms.get_mut(&self.design.parts[middle.part].sheet) {
            let shape = Shape { boxes: vec![area], anchors: vec![middle.tip], ..Shape::default() };
            if room.cost(&shape).is_none() {
                self.names.insert(middle.part);
            }
            room.take(&Shape { boxes: vec![area], ..Shape::default() });
        }
        self.things.push(Thing::Tip { tip: tip.clone(), at: middle.tip, out: UP, ground: false });
    }

    /// The same label at each of these pins.
    pub(crate) fn name_pins(&mut self, places: &[At], tip: &Tip) {
        let mut seen = BTreeSet::new();
        for p in places {
            if !seen.insert((p.tip.x, p.tip.y)) {
                continue;
            }
            if let Some(room) = self.rooms.get_mut(&self.design.parts[p.part].sheet) {
                room.take(&Shape { boxes: vec![tip_box(tip, p.tip, p.out)], ..Shape::default() });
            }
            self.things.push(Thing::Tip { tip: tip.clone(), at: p.tip, out: p.out, ground: false });
        }
    }

    /// Whether a net has this name already, or will have it.
    pub(crate) fn is_taken(&self, name: &str) -> bool {
        self.made.values().any(|m| matches!(m, Tip::Power(n) | Tip::Label(_, n) if n == name))
            || self.nets.all.iter().any(|n| n.name.rsplit('/').next() == Some(name))
    }

    /// Whether pins stand side by side at the top of a chip, with no other one between them. Sorts them.
    pub(crate) fn is_row(&self, pins: &mut Vec<At>) -> bool {
        pins.sort_by_key(|p| p.tip.x);
        pins.dedup_by_key(|p| p.tip);
        let is_next = |a: &At, b: &At| {
            let is_between = |p: Pt| p.y == a.tip.y && p.x > a.tip.x && p.x < b.tip.x;
            let is_near = (a.part, a.tip.y) == (b.part, b.tip.y) && b.tip.x - a.tip.x <= 4 * STEP;
            is_near && !self.design.pins(&self.design.parts[a.part]).any(|q| is_between(q.at))
        };
        pins.iter().all(|p| p.out == UP) && pins.windows(2).all(|w| is_next(&w[0], &w[1]))
    }

    /// The first unit of the chip that a part belongs to.
    pub(crate) fn first_of(&self, part: usize) -> usize {
        self.view.chips.iter().find(|c| c.units.contains(&part)).map_or(part, |c| c.part)
    }

    fn ground_of(&self, a: &Advice) -> Tip {
        let chip = self.view.chips.iter().find(|c| c.part == a.part);
        let nets = chip.into_iter().flat_map(|c| &c.pins).filter_map(|p| p.net);
        let mut own: BTreeMap<String, usize> = BTreeMap::new();
        for n in nets.filter(|n| self.view.kinds[*n] == NetKind::Ground) {
            if let Some(name) = power_name(self.design, self.nets, n) {
                *own.entry(name).or_default() += 1;
            }
        }
        Tip::Power(own.into_iter().max_by_key(|o| o.1).map_or(self.ground.clone(), |o| o.0))
    }

    /// The symbol and the footprint that this design uses for such parts.
    fn habit(&self, kind: Kind, value: Option<f64>) -> (String, String) {
        let usual: &[&str] = match kind {
            Kind::Resistor => &["Device:R", "Device:R_Small", "Device:R_US", "Device:R_Small_US"],
            Kind::Capacitor => &["Device:C", "Device:C_Small"],
            Kind::Inductor => &["Device:L", "Device:L_Small"],
            Kind::Ferrite => &["Device:FerriteBead", "Device:FerriteBead_Small"],
            _ => &["Device:Crystal"],
        };
        let parts: HashMap<&str, _> =
            self.design.parts.iter().map(|p| (p.reference.as_str(), p)).collect();
        let mut symbols: HashMap<&str, usize> = HashMap::new();
        let mut footprints: BTreeMap<&str, usize> = BTreeMap::new();
        for s in self.view.supports.iter().filter(|s| s.kind == kind) {
            let Some(p) = parts.get(s.reference.as_str()) else { continue };
            let symbol = self.design.symbol(p);
            if let Some(u) = usual.iter().find(|u| **u == symbol.lib_id) {
                *symbols.entry(u).or_default() += 1;
            }
            if let Some(f) = symbol.field("Footprint").filter(|f| !f.is_empty()) {
                let same = s.value.zip(value).is_some_and(|(a, b)| (a / b).ln().abs() < 0.05);
                *footprints.entry(f).or_default() += if same { 1000 } else { 1 };
            }
        }
        let symbol = usual.iter().rev().max_by_key(|u| symbols.get(**u).copied().unwrap_or(0));
        // Of a coil or crystal, another one says nothing about this one.
        let alike = matches!(kind, Kind::Resistor | Kind::Capacitor);
        let footprint = footprints.into_iter().filter(|_| alike).max_by_key(|f| f.1);
        let symbol = symbol.filter(|s| symbols.contains_key(**s)).unwrap_or(&usual[0]);
        (symbol.to_string(), footprint.map_or(String::new(), |f| f.0.to_owned()))
    }

    fn part(&self, a: &Advice, at: Pt, quarters: u32) -> (Thing, i32) {
        let (lib, footprint) = self.habit(a.kind, a.value);
        let reach = if lib.contains("Small") { 2 } else { 3 };
        let value = a.value.map_or("?".to_owned(), |v| text_of(a.kind, v));
        (Thing::Part { lib, at, quarters, value, footprint }, reach)
    }
}

/// The name of the power symbol that a net has somewhere.
pub(crate) fn power_name(design: &Design, nets: &Nets, net: usize) -> Option<String> {
    nets.all.get(net)?.items.iter().find_map(|(_, item)| {
        let Item::Pin { part, .. } = *item else { return None };
        let p = &design.parts[part as usize];
        let lib = design.page(p.sheet).lib(design.symbol(p))?;
        let own = nets.all[net].name.rsplit('/').next() == Some(&p.value);
        (lib.power == Power::Global && p.value != "PWR_FLAG" && own).then(|| p.value.clone())
    })
}

/// The room that a tip takes at a point.
pub(crate) fn tip_box(tip: &Tip, at: Pt, out: Pt) -> Rect {
    match tip {
        Tip::Power(name) => {
            let half = (width(name) / 2).max(STEP);
            Rect::of([at + pt(-half, out.y * STEP / 4), at + pt(half, out.y * STEP * 4)])
        }
        Tip::Label(kind, name) => {
            let long = width(name) + if *kind == LabelKind::Global { 2 * STEP } else { 0 };
            let side = pt(out.y.abs() * STEP * 5 / 4, out.x.abs() * STEP * 5 / 4);
            let start = at + pt(out.x * STEP / 8, out.y * STEP / 8);
            let end = at + pt(out.x * long, out.y * long);
            // Words of plain labels stand on their wire, those of others are around it.
            if *kind == LabelKind::Global {
                Rect::of([start - side, end + side])
            } else {
                Rect::of([start - side, end])
            }
        }
    }
}

/// The body and the words of an upright part.
fn upright(at: Pt, value: &str) -> [Rect; 2] {
    let half = STEP * 5 / 4;
    let words = width(value).max(width("R000"));
    [
        Rect { min: at - pt(half, 2 * STEP), max: at + pt(half, 2 * STEP) },
        Rect { min: at + pt(half, -2 * STEP), max: at + pt(half + 2 * STEP + words, 2 * STEP) },
    ]
}

impl Drawer<'_> {
    /// A part from a pin up to a supply or down to ground, right at the pin if there is room.
    fn hang(&mut self, a: &Advice, pin: At, to: &Tip, ground: bool) -> bool {
        let way = if ground { DOWN } else { UP };
        let sheet = self.design.parts[pin.part].sheet;
        let room = &self.rooms[&sheet];
        let mut anchors = vec![(pin.tip, 0)];
        if let Some(n) = pin.net {
            let page = self.design.page(sheet);
            for (s, item) in &self.nets.all[n].items {
                let (Item::Line(l), true) = (item, *s == sheet) else { continue };
                let l = &page.lines[*l as usize];
                let (a, b) = (l.from, l.to);
                if l.is_bus || (a.x != b.x && a.y != b.y) {
                    continue;
                }
                let long = ((a.x - b.x).abs() + (a.y - b.y).abs()) / STEP;
                let d = pt((b.x - a.x).signum(), (b.y - a.y).signum());
                for k in 0..=long.min(60) {
                    let p = a + steps(d, k);
                    let far = ((p.x - pin.tip.x).abs() + (p.y - pin.tip.y).abs()) / STEP;
                    if far <= 40 && on([a, b], p) {
                        anchors.push((p, far as u32));
                    }
                }
            }
        }
        // What was drawn for the same pin before, and what was drawn on that.
        for t in &self.things {
            if let Thing::Wire(points) = t
                && anchors.iter().any(|(p, _)| points.first() == Some(p))
            {
                anchors.extend(points[1..].iter().map(|p| (*p, 2)));
            }
        }
        let mut best: Option<(u32, Shape, Vec<Thing>)> = None;
        for (anchor, far) in anchors {
            for side in [UP, RIGHT, DOWN, LEFT] {
                if anchor == pin.tip && side != pin.out {
                    continue;
                }
                if side == pt(-way.x, -way.y) {
                    continue;
                }
                let straight = side == way;
                for along in if straight { 0..=0 } else { 1..=24 } {
                    for down in 0..=5 {
                        let price = far + along as u32 + 3 * down as u32;
                        if best.as_ref().is_some_and(|b| b.0 <= price) {
                            continue;
                        }
                        let corner = anchor + steps(side, along);
                        let start = corner + steps(way, down);
                        let (part, reach) = self.part(a, start + steps(way, 3), 0);
                        let middle = start + steps(way, reach);
                        let end = start + steps(way, 2 * reach);
                        let Thing::Part { lib, value, footprint, .. } = part else { continue };
                        let mut boxes = upright(middle, &value).to_vec();
                        boxes.push(tip_box(to, end, way));
                        let points: Vec<Pt> = [anchor, corner, start].into_iter().collect();
                        let lines: Vec<[Pt; 2]> = points
                            .windows(2)
                            .filter(|w| w[0] != w[1])
                            .map(|w| [w[0], w[1]])
                            .collect();
                        let shape = Shape { boxes, lines, anchors: vec![anchor] };
                        let Some(cost) = room.cost(&shape) else { continue };
                        if best.as_ref().is_some_and(|b| b.0 <= price + cost) {
                            continue;
                        }
                        let mut things = vec![
                            Thing::Part { lib, at: middle, quarters: 0, value, footprint },
                            Thing::Tip { tip: to.clone(), at: end, out: way, ground },
                        ];
                        if !shape.lines.is_empty() {
                            things.push(Thing::Wire(points));
                        }
                        best = Some((price + cost, shape, things));
                    }
                }
            }
        }
        let Some((_, shape, things)) = best else { return false };
        self.take(sheet, &shape);
        self.things.extend(things);
        true
    }

    fn take(&mut self, sheet: usize, shape: &Shape) {
        if let Some(room) = self.rooms.get_mut(&sheet) {
            room.take(shape);
        }
    }

    /// A part between two pins on the same side of a chip, right beside them.
    fn bridge(&mut self, a: &Advice, ends: [At; 2]) -> bool {
        let [mut top, mut bottom] = ends;
        if top.out != bottom.out
            || top.out.y != 0
            || top.tip.x != bottom.tip.x
            || top.part != bottom.part
        {
            return false;
        }
        if top.tip.y > bottom.tip.y {
            (top, bottom) = (bottom, top);
        }
        let sheet = self.design.parts[top.part].sheet;
        let out = top.out;
        let apart = (bottom.tip.y - top.tip.y) / STEP;
        let (thing, reach) = self.part(a, top.tip, 0);
        let Thing::Part { lib, value, footprint, .. } = thing else { return false };
        let mut best: Option<(u32, Shape, Vec<Thing>)> = None;
        for bend in 1..=8 {
            for along in bend..=bend + 12 {
                // A part that is longer than the pins are apart needs a way around itself.
                let is_long = apart < 2 * reach;
                if is_long && along < bend + 2 || !is_long && along > bend {
                    continue;
                }
                let up = (apart - 2 * reach).div_euclid(2);
                let start = top.tip + steps(out, along) + steps(DOWN, up);
                let end = start + steps(DOWN, 2 * reach);
                let way = |pin: Pt, to: Pt| {
                    let corner = pin + steps(out, bend);
                    vec![pin, corner, pt(corner.x, to.y), to]
                };
                let ways = [way(top.tip, start), way(bottom.tip, end)];
                let lines = ways.iter().flat_map(|w| w.windows(2)).filter(|w| w[0] != w[1]);
                let lines: Vec<[Pt; 2]> = lines.map(|w| [w[0], w[1]]).collect();
                let middle = start + steps(DOWN, reach);
                let shape = Shape {
                    boxes: upright(middle, &value).to_vec(),
                    lines,
                    anchors: vec![top.tip, bottom.tip],
                };
                let Some(cost) = self.rooms[&sheet].cost(&shape) else { continue };
                let price = cost + 2 * along as u32;
                if best.as_ref().is_none_or(|b| price < b.0) {
                    let (lib, value, footprint) = (lib.clone(), value.clone(), footprint.clone());
                    let mut things =
                        vec![Thing::Part { lib, at: middle, quarters: 0, value, footprint }];
                    things.extend(ways.map(Thing::Wire));
                    best = Some((price, shape, things));
                }
            }
        }
        // Labels are better than a tangle.
        let Some((_, shape, things)) = best.filter(|b| b.0 < 60) else { return false };
        self.take(sheet, &shape);
        self.things.extend(things);
        true
    }

    /// A row of parts between two nets, side by side with one symbol for each net.
    fn row(
        &mut self,
        sheet: usize,
        parts: &[&Advice],
        near: Pt,
        top: &Tip,
        bottom: &Tip,
        ground: bool,
    ) -> bool {
        let words = parts
            .iter()
            .map(|a| a.value.map_or(2, |v| text_of(a.kind, v).len()))
            .max()
            .unwrap_or(4);
        // Between two parts are the words of the first and half of the second.
        let pitch = (width(&"0".repeat(words.max(4))) + 5 * STEP) / STEP / 2 * 2 + 2;
        let n = parts.len() as i32;
        let (_, reach) = self.part(parts[0], near, 0);
        // A label as the end of the row lies flat, in front of it.
        let lead =
            |t: &Tip| if let Tip::Label(..) = t { width_of(t) / STEP / 2 * 2 + 2 } else { 2 };
        let before = lead(top).max(lead(bottom));
        let size = steps(pt(1, 0), before + pitch * n) + steps(pt(0, 1), 2 * reach + 10);
        let Some(corner) = self.rooms[&sheet].place(size, near, near) else { return false };
        let first = corner + steps(RIGHT, before) + steps(DOWN, 5);
        let last = first + steps(RIGHT, pitch * (n - 1));
        for (k, a) in parts.iter().enumerate() {
            let (thing, _) =
                self.part(a, first + steps(RIGHT, pitch * k as i32) + steps(DOWN, reach), 0);
            self.things.push(thing);
        }
        for (tip, y, out, is_ground) in [(top, 0, UP, false), (bottom, 2 * reach, DOWN, ground)] {
            let at = first + steps(DOWN, y);
            if n > 1 {
                self.things.push(Thing::Wire(vec![at, last + steps(DOWN, y)]));
            }
            match tip {
                Tip::Power(_) => {
                    self.things.push(Thing::Tip { tip: tip.clone(), at, out, ground: is_ground })
                }
                Tip::Label(..) => {
                    let end = at + steps(LEFT, 1);
                    self.things.push(Thing::Wire(vec![end, at]));
                    self.things.push(Thing::Tip {
                        tip: tip.clone(),
                        at: end,
                        out: LEFT,
                        ground: false,
                    });
                }
            }
        }
        self.take(
            sheet,
            &Shape { boxes: vec![Rect { min: corner, max: corner + size }], ..Shape::default() },
        );
        true
    }

    /// A crystal with its two capacitors, on labels.
    fn crystal(
        &mut self,
        sheet: usize,
        a: &Advice,
        loads: [Option<&Advice>; 2],
        ends: [At; 2],
    ) -> bool {
        let tips = ends.map(|e| self.tip(e));
        let long = tips.iter().map(width_of).max().unwrap_or(0) / STEP / 2 * 2 + 2;
        let half = 6;
        let size = steps(pt(1, 0), 2 * (long + half + 2) + 8) + steps(pt(0, 1), 20);
        let near = pt((ends[0].tip.x + ends[1].tip.x) / 2, ends[0].tip.y)
            + steps(ends[0].out, long + half + 4);
        let near = pt(ends[0].tip.x + (near.x - ends[0].tip.x) / STEP * STEP, near.y);
        let Some(corner) = self.rooms[&sheet].place(size, near, ends[0].tip) else { return false };
        let middle = corner + steps(RIGHT, long + half + 2) + steps(DOWN, 6);
        let (thing, reach) = self.part(a, middle, 0);
        self.things.push(thing);
        let ground = self.ground_of(a);
        for (k, side) in [LEFT, RIGHT].into_iter().enumerate() {
            let node = middle + steps(side, half);
            let end = node + steps(side, 2);
            self.things.push(Thing::Wire(vec![middle + steps(side, reach), end]));
            self.things.push(Thing::Tip {
                tip: tips[k].clone(),
                at: end,
                out: side,
                ground: false,
            });
            if let Some(load) = loads[k] {
                let (_, reach) = self.part(load, node, 0);
                let (thing, _) = self.part(load, node + steps(DOWN, reach + 1), 0);
                self.things.push(Thing::Wire(vec![node, node + steps(DOWN, 1)]));
                self.things.push(thing);
                let at = node + steps(DOWN, 2 * reach + 1);
                self.things.push(Thing::Tip { tip: ground.clone(), at, out: DOWN, ground: true });
            }
        }
        self.take(
            sheet,
            &Shape { boxes: vec![Rect { min: corner, max: corner + size }], ..Shape::default() },
        );
        true
    }

    /// Ground symbols for the ground pins of chips that were only just placed.
    pub(crate) fn ground_pins(&mut self, part: usize) {
        let Some(chip) = self.view.chips.iter().find(|c| c.part == part) else { return };
        let is_loose = |n: usize| n >= self.nets.all.len() && self.view.kinds[n] == NetKind::Ground;
        let pins = chip.pins.iter().filter(|p| p.net.is_some_and(is_loose));
        let pins: Vec<At> = pins.filter_map(|p| self.pin_of(part, &p.number)).collect();
        let (pins, beside): (Vec<At>, Vec<At>) = pins.into_iter().partition(|p| p.out == DOWN);
        let tip = Tip::Power(self.ground.clone());
        let beside = self.beside(beside, &tip, DOWN);
        if pins.is_empty() && beside.is_empty() {
            return;
        }
        let mut join: Vec<(usize, usize)> = pins.iter().chain(&beside).map(|p| (p.part, p.index)).collect();
        // They join the ground that is there.
        let there = (0..self.nets.all.len())
            .find(|n| power_name(self.design, self.nets, *n).as_ref() == Some(&self.ground));
        join.extend(there.into_iter().flat_map(|n| &self.nets.all[n].items).filter_map(
            |(_, i)| match *i {
                Item::Pin { part, pin } => Some((part as usize, pin as usize)),
                _ => None,
            },
        ));
        // Ground is one, also for several chips at once.
        match self.ground_join {
            Some(i) => self.joins[i].extend(join),
            None => {
                self.ground_join = Some(self.joins.len());
                self.joins.push(join);
            }
        }
        // Neighbours share one symbol, as their names would run into each other.
        let mut pins = pins;
        pins.sort_by_key(|p| (p.part, p.tip.y, p.tip.x));
        pins.dedup_by_key(|p| (p.part, p.tip.y, p.tip.x));
        let mut last: Option<At> = None;
        for p in pins {
            let near = last.replace(p).filter(|l| {
                (l.part, l.tip.y) == (p.part, p.tip.y)
                    && p.tip.x - l.tip.x <= 4 * STEP
                    && !self
                        .design
                        .pins(&self.design.parts[p.part])
                        .any(|q| q.at.y == p.tip.y && q.at.x > l.tip.x && q.at.x < p.tip.x)
            });
            if let Some(l) = near {
                self.things.push(Thing::Wire(vec![l.tip, p.tip]));
                continue;
            }
            self.take(
                self.design.parts[p.part].sheet,
                &Shape { boxes: vec![tip_box(&tip, p.tip, DOWN)], ..Shape::default() },
            );
            self.things.push(Thing::Tip { tip: tip.clone(), at: p.tip, out: DOWN, ground: true });
        }
    }

    /// Symbols for pins at the side of a chip: a short wire out, and the symbol below its end, or above it, if
    /// no other pin needs that room. Gives the pins that got one.
    pub(crate) fn beside(&mut self, mut pins: Vec<At>, tip: &Tip, way: Pt) -> Vec<At> {
        // From the end that the symbol points to, as pins right above each other share the one of the last.
        pins.retain(|p| p.out.y == 0);
        pins.sort_by_key(|p| (p.part, p.tip.x, -p.tip.y * way.y));
        pins.dedup_by_key(|p| (p.part, p.tip.x, p.tip.y));
        let mut done: Vec<At> = Vec::new();
        for p in pins {
            let is_ahead = |far: i32| {
                let mut own = self.design.pins(&self.design.parts[p.part]);
                own.any(|q| q.at.x == p.tip.x && (1..=far).contains(&((q.at.y - p.tip.y) * way.y)))
            };
            let mate = done.last().filter(|l| {
                let gap = (l.tip.y - p.tip.y).abs();
                (l.part, l.tip.x) == (p.part, p.tip.x) && gap <= 4 * STEP && !is_ahead(gap - 1)
            });
            if let Some(l) = mate {
                self.things.push(Thing::Wire(vec![p.tip, l.tip]));
                done.push(p);
                continue;
            }
            if is_ahead(6 * STEP) {
                continue;
            }
            let side = p.tip + steps(p.out, 2);
            let end = side + steps(way, 1);
            let shape = Shape {
                boxes: vec![tip_box(tip, end, way)],
                lines: vec![[p.tip, side], [side, end]],
                anchors: vec![p.tip],
            };
            let sheet = self.design.parts[p.part].sheet;
            let Some(room) = self.rooms.get_mut(&sheet).filter(|r| r.cost(&shape).is_some()) else { continue };
            room.take(&shape);
            self.things.push(Thing::Wire(vec![p.tip, side, end]));
            self.things.push(Thing::Tip { tip: tip.clone(), at: end, out: way, ground: way == DOWN });
            done.push(p);
        }
        done
    }

    fn draw(&mut self, advice: &[Advice]) -> Vec<(usize, &'static str)> {
        let mut left = Vec::new();
        let mut supplies: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let (mut pairs, mut hangs, mut crystals) = (Vec::new(), Vec::new(), Vec::new());
        let chips: BTreeSet<usize> = advice.iter().map(|a| a.part).collect();
        for (i, a) in advice.iter().enumerate() {
            let Some(pin) = self.pin(a, &a.pin) else {
                left.push((i, "the pin is not on the page"));
                continue;
            };
            let sheet = self.design.parts[pin.part].sheet;
            self.rooms.entry(sheet).or_insert_with(|| Room::new(self.design, sheet));
            if matches!(a.kind, Kind::Diode | Kind::Led) || a.end == End::Signal {
                left.push((i, "it depends on what the signal goes to"));
            } else if pin.group.is_some_and(|n| self.view.kinds[n] == NetKind::Supply) {
                supplies.entry(pin.group.unwrap_or(0)).or_default().push(i);
            } else if a.end == End::Ground
                && a.kind == Kind::Resistor
                && advice.iter().any(|b| {
                    (b.part, &b.pin, &b.end) == (a.part, &a.pin, &End::Supply(None))
                        && b.kind == a.kind
                })
            {
                left.push((i, "it goes with the other half of the divider"));
            } else if a.end == End::Supply(None) {
                left.push((i, "it is not clear which supply it goes to"));
            } else if let End::Pin(other) = &a.end {
                match self.pin(a, other) {
                    Some(o) if a.kind == Kind::Crystal => crystals.push((i, [pin, o])),
                    Some(o) => pairs.push((i, [pin, o])),
                    None => left.push((i, "the other pin is not on the page")),
                }
            } else {
                hangs.push((i, pin));
            }
        }
        for &part in &chips {
            self.ground_pins(part);
            let chip = self.view.chips.iter().find(|c| c.part == part);
            let open =
                chip.into_iter().flat_map(|c| &c.pins).filter_map(|p| self.pin_of(part, &p.number));
            let open: Vec<At> =
                open.filter(|p| p.net.is_none_or(|n| self.nets.all[n].items.len() == 1)).collect();
            for p in open {
                if let Some(room) = self.rooms.get_mut(&self.design.parts[p.part].sheet) {
                    room.exit(p.tip, p.out);
                }
            }
        }

        const FULL: &str = "there is no room on the page";
        for (i, ends) in pairs {
            let a = &advice[i];
            // Pins with a crystal get labels, which are in the way.
            let same = |p: &At, q: &At| (p.part, p.index) == (q.part, q.index);
            let has_label =
                crystals.iter().any(|(_, c)| c.iter().any(|q| ends.iter().any(|p| same(p, q))));
            if has_label || !self.bridge(a, ends) {
                let tips = ends.map(|e| self.tip(e));
                let near = ends[0].tip + steps(ends[0].out, 12);
                if !self.row(
                    self.design.parts[ends[0].part].sheet,
                    &[a],
                    near,
                    &tips[0],
                    &tips[1],
                    false,
                ) {
                    left.push((i, FULL));
                }
            }
        }
        // Capacitors of a supply with one pin at the side hang on its wire. The others stand
        // together in rows, on labels.
        let mut rows = Vec::new();
        for (net, all) in supplies {
            let mut parts: Vec<&Advice> = all
                .iter()
                .flat_map(|i| std::iter::repeat_n(&advice[*i], advice[*i].count))
                .collect();
            // Large ones first, as the current comes in there.
            parts.sort_by(|a, b| b.value.unwrap_or(0.0).total_cmp(&a.value.unwrap_or(0.0)));
            let Some(pin) = self.pin(&advice[all[0]], &advice[all[0]].pin) else { continue };
            let chip = self.view.chips.iter().find(|c| c.part == advice[all[0]].part);
            let on_it = chip.into_iter().flat_map(|c| &c.pins).filter(|p| p.net == Some(net));
            let places: BTreeSet<(Nm, Nm)> = on_it
                .filter_map(|p| self.pin_of(advice[all[0]].part, &p.number))
                .map(|p| (p.tip.x, p.tip.y))
                .collect();
            let is_loose = net >= self.nets.all.len();
            if is_loose && places.len() == 1 && pin.out.y == 0 && parts.len() <= 3 {
                let ground = self.ground_of(parts[0]);
                // The small one is closest to the chip.
                let hung =
                    parts.iter().rev().take_while(|a| self.hang(a, pin, &ground, true)).count();
                parts.truncate(parts.len() - hung);
            }
            if !parts.is_empty() {
                rows.push((all, parts, pin, self.tip(pin)));
            }
        }
        // From the outside to the inside, so that wires do not cross.
        let ground = |i: usize| advice[i].end == End::Ground;
        hangs.sort_by_key(|(i, p)| (ground(*i), if ground(*i) { -p.tip.y } else { p.tip.y }));
        for (i, pin) in hangs {
            let a = &advice[i];
            // The capacitors of a crystal are drawn with it.
            let has_crystal = |(k, _): &(usize, [At; 2])| {
                let c = &advice[*k];
                c.part == a.part && (c.pin == a.pin || c.end == End::Pin(a.pin.clone()))
            };
            if a.kind == Kind::Capacitor && crystals.iter().any(has_crystal) {
                continue;
            }
            let to = match &a.end {
                End::Supply(Some(number)) => match self.pin(a, number) {
                    Some(at) => self.tip(at),
                    None => {
                        left.push((i, "it is not clear which supply it goes to"));
                        continue;
                    }
                },
                _ => self.ground_of(a),
            };
            if !self.hang(a, pin, &to, ground(i)) {
                let own = self.tip(pin);
                let near = pin.tip + steps(pin.out, 12);
                let sheet = self.design.parts[pin.part].sheet;
                let (top, bottom) = if ground(i) { (&own, &to) } else { (&to, &own) };
                if !self.row(sheet, &[a], near, top, bottom, ground(i)) {
                    left.push((i, FULL));
                }
            }
        }
        for (i, ends) in crystals {
            let a = &advice[i];
            let load = |p: At| {
                advice.iter().find(|b| {
                    b.kind == Kind::Capacitor
                        && b.end == End::Ground
                        && b.part == a.part
                        && self
                            .pin(b, &b.pin)
                            .is_some_and(|q| (q.part, q.index) == (p.part, p.index))
                })
            };
            let loads = ends.map(load);
            if !self.crystal(self.design.parts[ends[0].part].sheet, a, loads, ends) {
                left.push((i, FULL));
            }
        }
        for (all, parts, pin, tip) in rows {
            let (sheet, ground) = (self.design.parts[pin.part].sheet, self.ground_of(parts[0]));
            for chunk in parts.chunks(8) {
                if !self.row(sheet, chunk, pin.tip + steps(pin.out, 10), &tip, &ground, true) {
                    left.extend(all.iter().map(|i| (*i, FULL)));
                    break;
                }
            }
        }
        for part in chips {
            self.name_output(part);
        }
        left.sort();
        left.dedup();
        left
    }
}

pub(crate) fn width_of(t: &Tip) -> Nm {
    match t {
        Tip::Power(name) => width(name),
        Tip::Label(kind, name) => {
            width(name) + if *kind == LabelKind::Global { 2 * STEP } else { 0 }
        }
    }
}

pub(crate) fn symbol(library: &str, name: &str) -> Option<Doc> {
    let pack = pack::built_in();
    let part = pack.symbols.iter().find(|l| l.name == library)?.find(name)?;
    // One that is based on another is not whole by itself.
    if part.info.based_on.is_some() {
        return None;
    }
    Doc::parse(pack.text(part).ok()?).ok()
}

/// What each pin of the old parts is connected to, by page item, so that it can be compared.
fn joined(
    nets: &Nets,
    design: &Design,
    old: &BTreeSet<(usize, NodeId)>,
) -> BTreeSet<Vec<(usize, NodeId, u32)>> {
    let mut out = BTreeSet::new();
    for net in &nets.all {
        let mut pins: Vec<(usize, NodeId, u32)> = Vec::new();
        for (_, item) in &net.items {
            if let Item::Pin { part, pin } = *item {
                let p = &design.parts[part as usize];
                let node = design.symbol(p).node;
                if old.contains(&(p.sheet, node)) {
                    pins.push((p.sheet, node, pin));
                }
            }
        }
        pins.sort();
        if !pins.is_empty() {
            out.insert(pins);
        }
    }
    out
}

/// What is going to be drawn on one page.
pub(crate) struct Plan {
    pub sheet: usize,
    pub things: Vec<Thing>,
    /// Pins, by part and place in its symbol, that the drawing connects.
    pub joins: Vec<Vec<(usize, usize)>>,
    /// Parts whose names are put anew.
    pub names: BTreeSet<usize>,
}

/// Draws parts on the page of their chip and connects them, in one step that can be undone.
/// Nothing that was connected before changes: if it would, nothing is drawn.
pub fn add(design: &mut Design, advice: &[Advice]) -> Result<Added, EditError> {
    let nets = Nets::new(design);
    let mut left = Vec::new();
    let mut plans = Vec::new();
    let mut runs = Vec::new();
    let mut sheets: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
    let whole = Drawer::new(design, &nets);
    for (i, a) in advice.iter().enumerate() {
        sheets.entry(whole.pin(a, &a.pin).map(|p| design.parts[p.part].sheet)).or_default().push(i);
    }
    drop(whole);
    for (sheet, all) in sheets {
        let Some(sheet) = sheet else {
            left.extend(all.into_iter().map(|i| (i, "the pin is not on the page")));
            continue;
        };
        let own: Vec<Advice> = all.iter().map(|i| advice[*i].clone()).collect();
        let mut drawer = Drawer::new(design, &nets);
        left.extend(drawer.draw(&own).into_iter().map(|(i, why)| (all[i], why)));
        runs.append(&mut drawer.runs);
        plans.push(Plan { sheet, things: drawer.things, joins: drawer.joins, names: drawer.names });
    }
    left.sort();
    plans.retain(|p| p.things.iter().any(|t| matches!(t, Thing::Part { .. })));
    if plans.is_empty() {
        return Ok(Added { left, ..Added::default() });
    }
    let parts = carry_out(design, "Add parts around a chip", &nets, &plans)?;
    Ok(Added { parts, left, runs })
}

/// Draws the plans in one step and says which parts are new. If other nets than planned would
/// change, nothing is drawn.
pub(crate) fn carry_out(
    design: &mut Design,
    title: &str,
    nets: &Nets,
    plans: &[Plan],
) -> Result<Vec<String>, EditError> {
    let is_gone = |sheet: usize, node: NodeId| {
        let erases = |t: &Thing| matches!(t, Thing::Erase(n) if *n == node);
        plans.iter().any(|p| p.sheet == sheet && p.things.iter().any(erases))
    };
    let old: BTreeSet<(usize, NodeId)> = (design.parts.iter())
        .map(|p| (p.sheet, design.symbol(p).node))
        .filter(|(sheet, node)| !is_gone(*sheet, *node))
        .collect();
    let mut before = joined(nets, design, &old);
    for join in plans.iter().flat_map(|p| &p.joins).filter(|j| j.len() > 1) {
        let item = |(part, pin): (usize, usize)| {
            let p = &design.parts[part];
            (p.sheet, design.symbol(p).node, pin as u32)
        };
        let pins: Vec<_> = join.iter().map(|j| item(*j)).collect();
        let (own, mut rest): (Vec<_>, Vec<_>) =
            before.into_iter().partition(|n| pins.iter().any(|p| n.contains(p)));
        let mut all: Vec<_> = own.into_iter().flatten().collect();
        all.sort();
        rest.push(all);
        before = rest.into_iter().collect();
    }
    let pages: Vec<usize> = plans.iter().map(|p| design.sheets[p.sheet].page).collect();
    let names: Vec<Vec<NodeId>> =
        plans.iter().map(|p| p.names.iter().map(|i| design.symbol(&design.parts[*i]).node).collect()).collect();
    design.edit_all(title, |all| {
        let mut new = Vec::new();
        for ((plan, page), names) in plans.iter().zip(&pages).zip(&names) {
            new.extend(apply(all, *page, &plan.things, names)?.into_iter().map(|n| (plan.sheet, n)));
        }
        let now = all.refresh();
        let nets = Nets::new(now);
        if joined(&nets, now, &old) != before {
            return Err(EditError::Unsupported(
                now.pages[pages[0]].1.doc.root(),
                "this would join other nets",
            ));
        }
        let own = now.parts.iter().filter(|p| new.contains(&(p.sheet, now.symbol(p).node)));
        Ok(own.map(|p| p.reference.clone()).collect::<Vec<_>>())
    })
}

fn apply(all: &mut EditAll, page: usize, things: &[Thing], names: &[NodeId]) -> Result<Vec<NodeId>, EditError> {
    let missing = |_| EditError::Stopped;
    let mut parts = Vec::new();
    let mut powers = Vec::new();
    let mut e = all.page(page);
    for t in things {
        match t {
            Thing::Part { lib, at, quarters, value, footprint } => {
                let (library, name) = lib.split_once(':').unwrap_or(("Device", lib));
                let doc = symbol(library, name).ok_or(()).map_err(missing)?;
                let node = e.add_symbol(&doc, lib, *at, 1)?;
                for _ in 0..*quarters {
                    e.rotate(&[node], *at, true)?;
                }
                e.set_field(node, "Value", value)?;
                if !footprint.is_empty() {
                    e.set_field(node, "Footprint", footprint)?;
                }
                parts.push(node);
            }
            Thing::Wire(points) => {
                e.add_wire(points, false)?;
            }
            Thing::Erase(node) => e.delete(&[*node])?,
            Thing::Tip { tip: Tip::Power(name), at, ground, .. } => {
                let usual = if *ground { "GND" } else { "VCC" };
                let own = symbol("power", name).map(|d| (d, name.as_str()));
                let found = own.or_else(|| symbol("power", usual).map(|d| (d, usual)));
                let (doc, id) = found.ok_or(()).map_err(missing)?;
                let node = e.add_symbol(&doc, &format!("power:{id}"), *at, 1)?;
                e.set_field(node, "Value", name)?;
                powers.push(node);
            }
            Thing::Tip { tip: Tip::Label(kind, name), at, out, .. } => {
                let (angle, side) = match *out {
                    LEFT => (180, "right"),
                    UP => (90, "left"),
                    DOWN => (270, "right"),
                    _ => (0, "left"),
                };
                let (head, shape, bottom) = match kind {
                    LabelKind::Global => ("global_label", " (shape passive)", ""),
                    _ => ("label", "", " bottom"),
                };
                let (x, y) = (format_mm(at.x), format_mm(at.y));
                let name = escape(&escape_net_name(name)).into_owned();
                e.add(&format!(
                    "({head} \"{name}\"{shape} (at {x} {y} {angle}) (effects (font (size 1.27 1.27)) (justify {side}{bottom})))"
                ))?;
            }
        }
    }
    e.tidy()?;
    let new: Vec<NodeId> = parts.iter().chain(&powers).copied().collect();
    all.number_symbols(page, &new, Renumber::New)?;
    ecad_scene::place_fields(all, page, &parts, false)?;
    if !names.is_empty() {
        ecad_scene::place_fields(all, page, names, true)?;
    }
    Ok(parts)
}
