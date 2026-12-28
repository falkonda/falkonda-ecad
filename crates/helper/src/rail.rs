//! A chip beside a regulator runs from it, if the voltage fits: its supply pins get the name of the output.

use crate::place::{At, Drawer, Thing, Tip, UP, power_name, steps, symbol, tip_box};
use crate::room::{Room, STEP, Shape, on};
use crate::view::{Kind, Pin};
use ecad_geom::Pt;
use ecad_roles::NetKind;
use ecad_roles::supply::{Rail, Source, rails, source};
use ecad_schematic::{Item, LabelKind, PinKind, Power, Turn};
use ecad_sexpr::NodeId;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A chip that a regulator feeds now.
#[derive(Clone, PartialEq, Debug)]
pub struct Runs {
    pub chip: String,
    pub from: String,
    pub volts: f64,
    /// Others that fit too, with their voltage.
    pub or: Vec<(String, f64)>,
}

/// `U2 runs from U1 (3.3 V)`, or nothing.
pub fn words(runs: &[Runs]) -> String {
    let mut out = String::new();
    let mut said: Vec<&str> = Vec::new();
    for r in runs {
        if said.contains(&r.from.as_str()) {
            continue;
        }
        said.push(&r.from);
        let mut chips: Vec<&str> = Vec::new();
        for c in runs.iter().filter(|o| o.from == r.from) {
            if !chips.contains(&c.chip.as_str()) {
                chips.push(&c.chip);
            }
        }
        let gap = if out.is_empty() { "" } else { ". " };
        let (last, first) = chips.split_last().map_or(("", &[][..]), |(l, f)| (*l, f));
        let all = if first.is_empty() { format!("{last} runs") } else { format!("{} and {last} run", first.join(", ")) };
        out += &format!("{gap}{all} from {} ({} V)", r.from, r.volts);
        if let Some((other, volts)) = r.or.first() {
            out += &format!(", though {other} ({volts} V) fits too");
        }
    }
    out
}

/// What is planned so far, to go back to.
#[derive(Clone)]
struct State {
    things: Vec<Thing>,
    rooms: BTreeMap<usize, Room>,
    joins: Vec<Vec<(usize, usize)>>,
    made: HashMap<(usize, usize, usize), Tip>,
    names: BTreeSet<usize>,
    runs: Vec<Runs>,
    fed: BTreeSet<usize>,
}

impl Drawer<'_> {
    /// All pins of a supply that is not connected yet, on the sheet of this one.
    pub(crate) fn mates(&self, at: At) -> Vec<At> {
        let chip = self.view.chips.iter().find(|c| c.units.contains(&at.part));
        let is_new = at.group.is_some_and(|g| g >= self.nets.all.len());
        let sheet = self.design.parts[at.part].sheet;
        let own = chip.filter(|_| is_new).into_iter().flat_map(|c| {
            c.pins.iter().filter(|p| p.net == at.group).filter_map(|p| self.pin_of(c.part, &p.number))
        });
        let places: Vec<At> = own.filter(|p| self.design.parts[p.part].sheet == sheet).collect();
        if places.is_empty() { vec![at] } else { places }
    }

    /// Where the chips on a net can get their supply from, if all of them agree.
    fn source_of(&self, net: usize) -> Option<Rail> {
        self.sources_of(net).map(|s| s.0)
    }

    /// The same, with the others that fit too.
    fn sources_of(&self, net: usize) -> Option<(Rail, Vec<Rail>)> {
        let mut found: Option<(Rail, Vec<Rail>)> = None;
        for c in &self.view.chips {
            let own: Vec<&Pin> = c.pins.iter().filter(|p| p.net == Some(net)).collect();
            if own.is_empty() {
                continue;
            }
            if own.iter().any(|p| p.kind == PinKind::PowerOut) {
                return None;
            }
            let of = |p: &&Pin| match source(self.design, self.nets, c.part, &p.name) {
                Source::From(rail, others) => Some((rail, others)),
                _ => None,
            };
            // Pins that go with the main supply have other names, such as `USB_VDD`.
            let (rail, others) = own.iter().find_map(of)?;
            if own.iter().any(|p| of(p).is_none() && c.main_supply(p).is_none())
                || found.as_ref().is_some_and(|f| f.0 != rail)
            {
                return None;
            }
            found = Some((rail, others));
        }
        found
    }

    /// Connects a supply of a chip that was just placed with the regulator that is there. Nothing if there is
    /// none, if it does not fit, or if there is no room.
    pub(crate) fn join_rail(&mut self, places: &[At], key: (usize, usize, usize)) -> Option<Tip> {
        let first = *places.first()?;
        let rail = self.source_of(first.group?)?;
        let before = self.state();
        let done = self.rail_tip(&rail, self.design.parts[first.part].sheet);
        let Some((tip, out)) = done.filter(|(tip, _)| self.reach(places, tip)) else {
            self.go_back(before);
            return None;
        };
        self.made.insert(key, tip.clone());
        self.joins.push(places.iter().chain([&out]).map(|p| (p.part, p.index)).collect());
        self.now_runs(first.group?, &rail);
        Some(tip)
    }

    /// Puts a pin that nothing is connected to on the supply of another.
    pub(crate) fn share(&mut self, from: At, to: At) -> bool {
        let tip = self.tip(from);
        let places = self.mates(to);
        if !self.reach(&places, &tip) {
            return false;
        }
        self.made.insert(to.key(), tip);
        self.joins.push(places.iter().chain([&from]).map(|p| (p.part, p.index)).collect());
        true
    }

    fn now_runs(&mut self, net: usize, rail: &Rail) {
        let chips = self.view.chips.iter().filter(|c| c.pins.iter().any(|p| p.net == Some(net)));
        let or: Vec<(String, f64)> = (self.sources_of(net).into_iter())
            .flat_map(|s| s.1)
            .map(|r| (r.reference, r.volts))
            .collect();
        let runs = chips.map(|c| Runs {
            chip: c.reference.clone(),
            from: rail.reference.clone(),
            volts: rail.volts,
            or: or.clone(),
        });
        self.runs.extend(runs.collect::<Vec<_>>());
        self.fed.insert(net);
    }

    /// How the output of a regulator is reached. It gets the symbol of its voltage if it has no name yet.
    fn rail_tip(&mut self, rail: &Rail, sheet: usize) -> Option<(Tip, At)> {
        let out = self.pin_of(rail.part, &rail.pin)?;
        let own = self.design.parts[out.part].sheet;
        let there = self.made.get(&out.key()).cloned().or_else(|| self.given(out));
        if let Some(tip) = there {
            let is_far = own != sheet && matches!(tip, Tip::Label(LabelKind::Local, _));
            return (!is_far).then_some((tip, out));
        }
        let name = rail.name();
        symbol("power", &name).filter(|_| own == sheet && !self.is_taken(&name))?;
        let tip = Tip::Power(name);
        if !self.stand(out, &tip) {
            return None;
        }
        self.made.insert(out.key(), tip.clone());
        self.joins.push(vec![(out.part, out.index)]);
        Some((tip, out))
    }

    /// Puts a name at each of these pins, or a symbol that they share.
    fn reach(&mut self, places: &[At], tip: &Tip) -> bool {
        if let Tip::Label(..) = tip {
            self.name_pins(places, tip);
            return true;
        }
        let mut pins = places.to_vec();
        if self.is_row(&mut pins) {
            self.crown(&pins, tip);
            return true;
        }
        let (above, others): (Vec<At>, Vec<At>) = pins.into_iter().partition(|p| p.out == UP);
        let mut row: Vec<At> = Vec::new();
        for p in above {
            let mut longer = row.clone();
            longer.push(p);
            if self.is_row(&mut longer) {
                row = longer;
            } else {
                self.crown(&row, tip);
                row = vec![p];
            }
        }
        if !row.is_empty() {
            self.crown(&row, tip);
        }
        let (wired, bare): (Vec<At>, Vec<At>) = others.into_iter().partition(|p| self.is_wired(*p));
        let mut ends: Vec<Pt> = bare.iter().map(|p| p.tip).collect();
        ends.sort_by_key(|p| (p.x, p.y));
        ends.dedup();
        self.beside(bare, tip, UP).len() == ends.len() && wired.into_iter().all(|p| self.stand(p, tip))
    }

    fn is_wired(&self, pin: At) -> bool {
        !self.wires(pin).is_empty()
    }

    /// The wires that lead away from a pin, also those that are only planned.
    fn wires(&self, pin: At) -> Vec<[Pt; 2]> {
        let sheet = self.design.parts[pin.part].sheet;
        let mut out: Vec<[Pt; 2]> = Vec::new();
        if let Some(net) = pin.net.and_then(|n| self.nets.all.get(n)) {
            let lines = &self.design.page(sheet).lines;
            out.extend(net.items.iter().filter_map(|(s, item)| match item {
                Item::Line(l) if *s == sheet && !lines[*l as usize].is_bus => {
                    Some([lines[*l as usize].from, lines[*l as usize].to])
                }
                _ => None,
            }));
        }
        let planned: Vec<[Pt; 2]> = (self.things.iter())
            .filter_map(|t| if let Thing::Wire(points) = t { Some(points) } else { None })
            .flat_map(|points| points.windows(2).map(|w| [w[0], w[1]]))
            .filter(|w| w[0] != w[1])
            .collect();
        loop {
            let touches = |w: &[Pt; 2]| {
                w.contains(&pin.tip) || out.iter().any(|o| w.iter().any(|p| on(*o, *p)) || o.iter().any(|p| on(*w, *p)))
            };
            let Some(next) = planned.iter().find(|w| !out.contains(w) && touches(w)) else { return out };
            out.push(*next);
        }
    }

    /// Puts a symbol on the wires that lead away from a pin, close to it, or on a short wire of its own.
    fn stand(&mut self, pin: At, tip: &Tip) -> bool {
        let wires = self.wires(pin);
        if wires.is_empty() {
            return match tip {
                Tip::Power(_) if pin.out == UP => {
                    self.crown(&[pin], tip);
                    true
                }
                Tip::Power(_) => !self.beside(vec![pin], tip, UP).is_empty(),
                Tip::Label(..) => {
                    self.name_pins(&[pin], tip);
                    true
                }
            };
        }
        let Some(room) = self.rooms.get_mut(&self.design.parts[pin.part].sheet) else { return false };
        let out = if let Tip::Power(_) = tip { UP } else { pin.out };
        let mut best: Option<(u32, Pt, Shape)> = None;
        for [a, b] in wires.into_iter().filter(|w| w[0].x == w[1].x || w[0].y == w[1].y) {
            let long = ((a.x - b.x).abs() + (a.y - b.y).abs()) / STEP;
            let way = Pt { x: (b.x - a.x).signum(), y: (b.y - a.y).signum() };
            for at in (0..=long.min(60)).map(|k| a + steps(way, k)).filter(|at| on([a, b], *at)) {
                let shape = Shape { boxes: vec![tip_box(tip, at, out)], anchors: vec![at], ..Shape::default() };
                let far = ((at.x - pin.tip.x).abs() + (at.y - pin.tip.y).abs()) / STEP;
                let Some(cost) = room.cost(&shape) else { continue };
                if best.as_ref().is_none_or(|b| b.0 > far as u32 + cost) {
                    best = Some((far as u32 + cost, at, shape));
                }
            }
        }
        let Some((_, at, shape)) = best else { return false };
        room.take(&shape);
        self.things.push(Thing::Tip { tip: tip.clone(), at, out, ground: false });
        true
    }

    /// Whether something else than chips that take, and their capacitors and resistors, is on a net.
    fn is_fed(&self, net: usize) -> bool {
        let gives = |n: &ecad_schematic::Node| n.kind == PinKind::PowerOut;
        let helps = |s: &crate::view::Support| matches!(s.kind, Kind::Capacitor | Kind::Resistor);
        self.view.others[net] > 0
            || self.nets.all.get(net).is_some_and(|n| n.nodes.iter().any(gives))
            || self.view.supports.iter().any(|s| s.nets.contains(&net) && !helps(s))
    }

    /// Gives the output of a regulator the name of a supply that has one already and that nothing feeds.
    fn feed_net(&mut self, net: usize, rail: &Rail) -> bool {
        let Some(out) = self.pin_of(rail.part, &rail.pin) else { return false };
        if let Some(tip) = self.made.get(&out.key()).cloned().or_else(|| self.given(out)) {
            return self.rename(net, &tip, out, rail);
        }
        let of = |c: &crate::view::Chip| c.pins.iter().find(|p| p.net == Some(net)).map(|p| (c.part, p.number.clone()));
        let Some((part, number)) = self.view.chips.iter().find_map(of) else { return false };
        let Some(taker) = self.pin_of(part, &number) else { return false };
        let Some(tip) = self.given(taker) else { return false };
        let is_far = self.design.parts[taker.part].sheet != self.design.parts[out.part].sheet;
        if is_far && matches!(tip, Tip::Label(LabelKind::Local, _)) || !self.stand(out, &tip) {
            return false;
        }
        self.made.insert(out.key(), tip);
        self.joins.push(vec![(out.part, out.index), (taker.part, taker.index)]);
        self.now_runs(net, rail);
        true
    }

    /// Gives a supply the name of the output that feeds it, where both have one: two names on one net would be
    /// a mistake. Only what this crate has drawn is taken away: a symbol, or a label with the name of the chip.
    fn rename(&mut self, net: usize, tip: &Tip, out: At, rail: &Rail) -> bool {
        let Tip::Power(_) = tip else { return false };
        let sheet = self.design.parts[out.part].sheet;
        let page = self.design.page(sheet);
        let chips: Vec<String> =
            self.view.chips.iter().filter(|c| c.pins.iter().any(|p| p.net == Some(net))).map(|c| format!("{}_", c.reference)).collect();
        // What goes, where the symbol comes instead, and the pin that ends there.
        let mut gone: Vec<(NodeId, Pt, Option<At>)> = Vec::new();
        let mut join = vec![(out.part, out.index)];
        for (s, item) in &self.nets.all[net].items {
            if *s != sheet {
                return false;
            }
            match *item {
                Item::Label(l) => {
                    let l = &page.labels[l as usize];
                    if l.kind != LabelKind::Local || !chips.iter().any(|c| l.text.starts_with(c.as_str())) {
                        return false;
                    }
                    gone.push((l.node, l.at, self.pin_at(net, l.at)));
                }
                Item::Pin { part, pin } => {
                    let p = &self.design.parts[part as usize];
                    let symbol = self.design.symbol(p);
                    if page.lib(symbol).is_none_or(|l| l.power == Power::No) {
                        join.push((part as usize, pin as usize));
                    } else if symbol.turn == Turn::NONE && p.value != "PWR_FLAG" {
                        gone.push((symbol.node, symbol.at, None));
                    } else {
                        return false;
                    }
                }
                _ => {}
            }
        }
        let before = (self.things.clone(), self.rooms.clone());
        if gone.is_empty() {
            // Only wires so far, and no name that would have to go.
            let of = |c: &crate::view::Chip| c.pins.iter().find(|p| p.net == Some(net)).map(|p| (c.part, p.number.clone()));
            let taker = self.view.chips.iter().find_map(of).and_then(|(part, number)| self.pin_of(part, &number));
            if !taker.is_some_and(|taker| self.stand(taker, tip)) {
                return false;
            }
        }
        let nodes: Vec<NodeId> = gone.iter().map(|g| g.0).collect();
        if let Some(room) = self.rooms.get_mut(&sheet) {
            room.free(self.design, sheet, &nodes);
        }
        self.things.extend(nodes.into_iter().map(Thing::Erase));
        for (_, at, pin) in gone {
            let shape = Shape { boxes: vec![tip_box(tip, at, UP)], anchors: vec![at], ..Shape::default() };
            let room = self.rooms.get_mut(&sheet).filter(|r| r.cost(&shape).is_some());
            let is_done = match (pin, room) {
                (Some(pin), _) if pin.out != UP => !self.beside(vec![pin], tip, UP).is_empty(),
                (_, Some(room)) => {
                    room.take(&shape);
                    self.things.push(Thing::Tip { tip: tip.clone(), at, out: UP, ground: false });
                    true
                }
                _ => false,
            };
            if !is_done {
                (self.things, self.rooms) = before;
                return false;
            }
        }
        self.joins.push(join);
        self.now_runs(net, rail);
        true
    }

    /// The pin of a chip that ends at a point, if no wire leads on from there.
    fn pin_at(&self, net: usize, at: Pt) -> Option<At> {
        let chips = self.view.chips.iter();
        let mut pins = chips.flat_map(|c| c.pins.iter().map(move |p| (c.part, p))).filter(|(_, p)| p.net == Some(net));
        let pin = pins.find_map(|(part, p)| self.pin_of(part, &p.number).filter(|q| q.tip == at))?;
        self.wires(pin).iter().all(|w| !w.contains(&at)).then_some(pin)
    }

    /// Connects a supply that nothing feeds with the regulator that is there.
    pub(crate) fn runs_from(&mut self, taker: At) -> bool {
        match taker.group.or(taker.net) {
            Some(net) if self.fed.contains(&net) => true,
            Some(net) if net >= self.nets.all.len() => {
                let places = self.mates(taker);
                self.join_rail(&places, taker.key()).is_some()
            }
            Some(net) if !self.is_fed(net) => {
                let Some(rail) = self.source_of(net) else { return false };
                let out = self.pin_of(rail.part, &rail.pin);
                if out.is_some_and(|o| !self.made.contains_key(&o.key()) && self.given(o).is_none()) {
                    self.settle(&rail);
                    return self.fed.contains(&net);
                }
                self.feed_net(net, &rail)
            }
            _ => false,
        }
    }

    /// The chip that a supply is for and the regulator that fits it, if nothing else feeds it.
    pub(crate) fn fits(&self, taker: At) -> Option<(String, Rail)> {
        let net = taker.group.or(taker.net)?;
        if net < self.nets.all.len() && self.is_fed(net) {
            return None;
        }
        let chip = self.view.chips.iter().find(|c| c.pins.iter().any(|p| p.net == Some(net)))?;
        Some((chip.reference.clone(), self.source_of(net)?))
    }

    /// Once the parts around a chip are drawn: a regulator feeds what waited for it, and its output gets the
    /// symbol of its voltage. A chip whose capacitors hang on its wire gets its supply.
    pub(crate) fn name_output(&mut self, part: usize) {
        let Some(chip) = self.view.chips.iter().find(|c| c.part == part) else { return };
        let fresh = |n: usize| n >= self.nets.all.len();
        let loose: Vec<String> = (chip.pins.iter())
            .filter(|p| p.net.is_some_and(|n| fresh(n) && self.view.kinds[n] == NetKind::Supply))
            .map(|p| p.number.clone())
            .collect();
        let rail = rails(self.design).into_iter().find(|r| chip.units.contains(&r.part));
        if let Some(rail) = rail.filter(|r| loose.contains(&r.pin)) {
            let out = self.pin_of(part, &rail.pin);
            if out.is_some_and(|out| !self.made.contains_key(&out.key())) {
                self.settle(&rail);
            }
        }
        // An output that goes on to other parts is named by who drew it.
        for number in loose {
            if let Some(at) = self.pin_of(part, &number).filter(|at| !self.made.contains_key(&at.key())) {
                self.runs_from(at);
            }
        }
    }

    /// The name for the output of a regulator that nothing is connected to yet, before it gets one from its pin.
    pub(crate) fn output_tip(&mut self, at: At) -> Option<Tip> {
        let first = self.first_of(at.part);
        let of = |r: &Rail| self.first_of(r.part) == first && self.pin_of(first, &r.pin).is_some_and(|o| o.key() == at.key());
        let rail = rails(self.design).into_iter().find(of)?;
        self.settle(&rail);
        self.made.get(&at.key()).cloned()
    }

    /// Joins all supplies that wait for a regulator with its output, under one name.
    fn settle(&mut self, rail: &Rail) {
        let is_open = |net: &usize| self.view.kinds[*net] == NetKind::Supply && !self.is_fed(*net);
        let mut waits: Vec<usize> = (0..self.nets.all.len()).filter(is_open).collect();
        waits.retain(|net| !self.fed.contains(net) && self.source_of(*net).as_ref() == Some(rail));
        // The first one gives the name if that of the voltage does not work, and a symbol is better than a label.
        waits.sort_by_key(|net| power_name(self.design, self.nets, *net).is_none());
        let sheet = self.design.parts[rail.part].sheet;
        let before = self.state();
        // Changing nothing that was drawn is best, if one symbol is all there is.
        let is_plain = waits.len() == 1 && power_name(self.design, self.nets, waits[0]).is_some();
        let mut best: Option<(usize, State)> = None;
        let own = (!is_plain).then_some(None);
        for first in own.into_iter().chain(waits.iter().map(|w| Some(*w))) {
            self.go_back(before.clone());
            let is_named = match first {
                None => self.rail_tip(rail, sheet).is_some(),
                Some(net) => self.feed_net(net, rail),
            };
            if !is_named {
                continue;
            }
            for net in waits.iter().filter(|w| Some(**w) != first) {
                self.feed_net(*net, rail);
            }
            let count = self.fed.len();
            if best.as_ref().is_none_or(|b| b.0 < count) {
                best = Some((count, self.state()));
            }
            if count >= before.fed.len() + waits.len() {
                break;
            }
        }
        self.go_back(best.map_or(before, |b| b.1));
    }

    fn state(&self) -> State {
        State {
            things: self.things.clone(),
            rooms: self.rooms.clone(),
            joins: self.joins.clone(),
            made: self.made.clone(),
            names: self.names.clone(),
            runs: self.runs.clone(),
            fed: self.fed.clone(),
        }
    }

    fn go_back(&mut self, to: State) {
        let State { things, rooms, joins, made, names, runs, fed } = to;
        (self.things, self.rooms, self.joins, self.made) = (things, rooms, joins, made);
        (self.names, self.runs, self.fed) = (names, runs, fed);
    }

    /// The name that a net has already, as it is reached from the sheet of this pin.
    pub(crate) fn given(&self, at: At) -> Option<Tip> {
        let sheet = self.design.parts[at.part].sheet;
        let n = at.net?;
        if let Some(name) = power_name(self.design, self.nets, n) {
            return Some(Tip::Power(name));
        }
        let page = self.design.page(sheet);
        let mut labels: Vec<_> = (self.nets.all[n].items.iter())
            .filter_map(|(s, i)| match i {
                Item::Label(l) if *s == sheet => Some(&page.labels[*l as usize]),
                _ => None,
            })
            .collect();
        // Labels between sheets are made once; a second one is for reaching over the page.
        labels.sort_by_key(|l| (l.kind != LabelKind::Global, l.kind != LabelKind::Local));
        let l = labels.first()?;
        matches!(l.kind, LabelKind::Global | LabelKind::Local).then(|| Tip::Label(l.kind, l.text.clone()))
    }
}
