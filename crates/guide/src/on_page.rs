//! What a schematic still needs before a board can be made from it.

use crate::tip::{Basis, Fix, Level, Mark, Tip};
use ecad_geom::{Pt, Rect, format_mm, pt};
use ecad_roles::NetKind;
use ecad_roles::supply::{Source, rails, source};
use ecad_schematic::{Component, Design, Item, Net, Nets, Node, Part, PinKind, Power, unescape};
use std::collections::{BTreeMap, HashMap, HashSet};

/// More tips of one kind than this say the same thing over and over.
const MOST: usize = 200;

/// Whether this is the only pin on its net, with nothing that says it is meant to be. Chips have several
/// pins of one name, such as GND, that lie on each other: with nothing else they are as open as one, if they
/// take power. Others may well be joined and lead nowhere, such as the coil pins of a converter.
pub fn is_open_pin(net: &Net) -> Option<&Node> {
    let first = net.nodes.first()?;
    let takes = net.nodes.iter().any(|n| n.kind == PinKind::PowerIn);
    let is_named = takes && first.name.chars().any(char::is_alphabetic);
    let is_same = |n: &Node| n.pin == first.pin || is_named && n.name == first.name;
    let is_alone = net.nodes.iter().all(|n| n.reference == first.reference && is_same(n));
    let is_free = matches!(first.kind, PinKind::NoConnect | PinKind::Free);
    let is_meant = net.nodes.iter().any(|n| n.no_connect);
    // The one that is seen, as the others are hidden mostly.
    let shown = net.nodes.iter().find(|n| n.kind == PinKind::PowerIn).unwrap_or(first);
    (is_alone && !is_free && !is_meant && net.members.is_empty()).then_some(shown)
}

/// Where the pins of parts are, by reference and number.
struct Places<'a> {
    design: &'a Design,
    pins: HashMap<(&'a str, String), (usize, Pt)>,
}

impl<'a> Places<'a> {
    fn new(design: &'a Design) -> Places<'a> {
        let mut pins = HashMap::new();
        for (i, part) in design.parts.iter().enumerate() {
            for p in design.pins(part) {
                let pad = design.pad(part, &p.pin.number);
                pins.entry((part.reference.as_str(), pad)).or_insert((i, p.at));
            }
        }
        Places { design, pins }
    }

    fn of(&self, n: &Node) -> Option<(usize, Pt)> {
        self.pins.get(&(n.reference.as_str(), n.pin.clone())).copied()
    }

    /// The values of the power symbols on a net.
    fn powers<'b>(&'b self, net: &'b Net) -> impl Iterator<Item = &'b str> {
        net.items.iter().filter_map(|(_, item)| {
            let Item::Pin { part, .. } = *item else { return None };
            let part = &self.design.parts[part as usize];
            let lib = self.design.page(part.sheet).lib(self.design.symbol(part))?;
            (lib.power != Power::No).then_some(part.value.as_str())
        })
    }

    /// Somebody says that power comes in here.
    fn is_flagged(&self, net: &Net) -> bool {
        self.powers(net).any(|v| v == "PWR_FLAG")
    }

    fn has_power_symbol(&self, net: &Net) -> bool {
        self.powers(net).any(|v| v != "PWR_FLAG")
    }

    /// Where a supply pin can get its power from.
    fn source(&self, n: &Node, nets: &Nets) -> Source {
        self.of(n).map_or(Source::None, |(part, _)| source(self.design, nets, part, &unescape(&n.name)))
    }

    /// Points a tip at a pin.
    fn point(&self, tip: Tip, n: &Node) -> Tip {
        let Some((part, at)) = self.of(n) else { return tip };
        let part = &self.design.parts[part];
        tip.about([self.design.symbol(part).node]).on_sheet(part.sheet).at(at)
    }
}

/// `pin 3 (CV)`, or without a name that says nothing.
fn pin_words(n: &Node) -> String {
    let name = unescape(&n.name);
    let says = name != n.pin && name.chars().any(char::is_alphabetic) && !name.starts_with("Pin_");
    if says { format!("{} ({name})", n.pin) } else { n.pin.clone() }
}

/// The name people call a net by.
pub(crate) fn short(net: &str) -> String {
    let name = unescape(net);
    name.rsplit('/').next().unwrap_or(&name).to_owned()
}

pub(crate) fn open_points(design: &Design, nets: &Nets) -> Vec<Tip> {
    let places = Places::new(design);
    let mut tips = unnamed(design);
    tips.extend(nets.all.iter().filter_map(|n| fight(n, &places)));
    tips.extend(nets.all.iter().filter_map(|n| unfed(n, nets, &places)));
    let open = nets.all.iter().filter_map(is_open_pin);
    let open: Vec<&Node> = open.take(MOST).collect();
    let mut pins: Vec<Tip> = open.iter().map(|n| open_pin(n, &places)).collect();
    mark_all(&open, &mut pins, design);
    for (n, tip) in open.iter().zip(&mut pins) {
        if to_feed(n, nets, &places) {
            tip.key = "open-power";
            tip.says = "The chip takes its power there, and nothing is connected to it.".to_owned();
            tip.fix = None;
            tip.lesson = Some(if is_ground(n, nets) { "ground" } else { "power" });
        } else if let Some(why) = places.source(n, nets).why_not(&n.reference).filter(|_| n.kind == PinKind::PowerIn) {
            tip.says = format!("The chip takes its power there. {why}.");
            tip.fix = None;
            tip.lesson = Some("power");
        }
    }
    // Without power nothing else matters.
    pins.sort_by_key(|t| t.key != "open-power");
    tips.extend(idle(nets, &places));
    tips.extend(without_memory(design, nets).into_iter().map(|part| {
        let p = &design.parts[part];
        let title = format!("{} has nowhere to keep its program", p.reference);
        let says = "This processor has no memory of its own for it. It starts from a flash chip on its QSPI pins, and there is none yet.";
        let tip = Tip::new("no-memory", Level::Problem, title).says(says);
        tip.about([design.symbol(p).node]).on_sheet(p.sheet).at(design.symbol(p).at)
    }));
    tips.extend(without_power_unit(design));
    tips.extend(pins);
    tips.extend(bridged(design, nets));
    tips.extend(without_value(design));
    tips
}

/// More open pins of one part than this can be marked in one go.
const FEW: usize = 2;

/// Chips have many pins that nobody needs. Those that take power are not among them.
fn mark_all(open: &[&Node], tips: &mut [Tip], design: &Design) {
    let mut parts: HashMap<(usize, ecad_sexpr::NodeId), Vec<usize>> = HashMap::new();
    for (i, (n, tip)) in open.iter().zip(&*tips).enumerate() {
        if let (Some(sheet), [node], Some(_)) = (tip.sheet, &tip.nodes[..], tip.at)
            && n.kind != PinKind::PowerIn
        {
            parts.entry((sheet, *node)).or_default().push(i);
        }
    }
    for ((sheet, _), all) in parts.into_iter().filter(|p| p.1.len() > FEW) {
        let at: Vec<Pt> = all.iter().filter_map(|i| tips[*i].at).collect();
        let marks: Vec<String> = at.iter().map(|at| cross(*at)).collect();
        let change = move |e: &mut ecad_schematic::Edit| marks.iter().try_for_each(|m| e.add(m).map(drop));
        let label = format!("Mark all {} of {}", all.len(), open[all[0]].reference);
        let fix = Fix::page(&label, design.sheets[sheet].page, change);
        let fix = fix.with_ghost(at.into_iter().map(Mark::point).collect());
        for i in all {
            tips[i].fix_all = Some(fix.clone());
        }
    }
}

/// The cross that says that a pin stays open.
fn cross(at: Pt) -> String {
    format!("(no_connect (at {} {}))", format_mm(at.x), format_mm(at.y))
}

fn open_pin(n: &Node, places: &Places) -> Tip {
    let title = format!("Pin {} of {} is open", pin_words(n), n.reference);
    let says = "Nothing is connected to it. Draw a wire to it, or mark it as unused if that is \
                what you want.";
    let tip = Tip::new("open-pin", Level::Problem, title).says(says).lesson("open-pin");
    let mut tip = places.point(tip, n);
    if let (Some(at), Some(sheet)) = (tip.at, tip.sheet) {
        let mark = cross(at);
        let page = places.design.sheets[sheet].page;
        let fix = Fix::page("Mark as unused", page, move |e| e.add(&mark).map(drop));
        tip = tip.fix(fix.with_ghost(vec![Mark::point(at)]));
    }
    tip
}

/// Two outputs on one net work against each other.
fn fight(net: &Net, places: &Places) -> Option<Tip> {
    let strong = |n: &&Node| matches!(n.kind, PinKind::Output | PinKind::PowerOut);
    let mut out = net.nodes.iter().filter(strong);
    let first = out.next()?;
    // Several pins of one part may well be joined, such as those of a regulator.
    let second = out.find(|n| n.reference != first.reference)?;
    let title = format!("Two outputs meet on {}", short(&net.name));
    let says = format!(
        "{} and {} both drive this net. When one says high and the other low, a large current \
         flows between them.",
        first.reference, second.reference
    );
    let tip = Tip::new("two-outputs", Level::Problem, title).says(says).lesson("outputs");
    Some(places.point(tip, first))
}

/// A supply that parts take from, but nothing gives to.
fn unfed(net: &Net, nets: &Nets, places: &Places) -> Option<Tip> {
    let taker = net.nodes.iter().find(|n| n.kind == PinKind::PowerIn)?;
    if net.nodes.iter().any(|n| n.no_connect) || is_open_pin(net).is_some() {
        // It is not used, or an open pin, which says more.
        return None;
    }
    // Of several supply pins on top of each other, symbols say that all but the first are passive.
    let is_twin = |n: &Node| {
        let is_same = |t: &Node| t.kind == PinKind::PowerIn && t.reference == n.reference && t.name == n.name;
        n.kind == PinKind::Passive && net.nodes.iter().any(is_same)
    };
    // Anything but a capacitor or resistor may bring power in: a connector, a battery, a coil.
    let is_kind = |n: &Node, stem| is_stem(&n.reference, stem);
    let gives = |n: &Node| {
        let only_helps = is_kind(n, "C") || is_kind(n, "R");
        n.kind == PinKind::PowerOut || (n.kind != PinKind::PowerIn && !only_helps && !is_twin(n))
    };
    if places.is_flagged(net) || net.nodes.iter().any(gives) {
        return None;
    }
    // Small currents are often taken through a resistor, from a net that is a supply itself. Any
    // other net at a resistor is a signal that is only pulled up.
    let is_supply = |n: &Net| {
        let is_one = places.has_power_symbol(n) || n.nodes.iter().any(|n| n.kind == PinKind::PowerIn);
        places.is_flagged(n) || (is_one && n.nodes.iter().any(gives))
    };
    let beyond = |r: &Node| {
        let is_other = |n: &Node| n.reference == r.reference && n.pin != r.pin;
        nets.all.iter().filter(|n| !std::ptr::eq(*n, net)).find(|n| n.nodes.iter().any(is_other))
    };
    if net.nodes.iter().filter(|n| is_kind(n, "R")).filter_map(beyond).any(is_supply) {
        return None;
    }
    let name = short(&net.name);
    let (title, mut says) = if is_ground(taker, nets) {
        let says = format!(
            "Current goes back through ground to where it came from, but no connector, battery or regulator is on {name}."
        );
        (format!("{name} reaches no connector"), says)
    } else {
        let says = format!(
            "{} takes power from {name}, but no connector, battery or regulator is on this net.",
            taker.reference
        );
        (format!("Nothing feeds {name}"), says)
    };
    if let Some(why) = places.source(taker, nets).why_not(&taker.reference) {
        says += &format!(" {why}.");
    }
    let tip = Tip::new("no-supply", Level::Problem, title).says(says).lesson("power");
    Some(places.point(tip, taker))
}

/// Processors that keep their program in a chip beside them, while nothing is on the clock of that yet. Places in
/// `Design::parts`. The RP2354 has it inside.
pub fn without_memory(design: &Design, nets: &Nets) -> Vec<usize> {
    let is_one = |p: &Part| {
        let id = &design.symbol(p).lib_id;
        let name = id.rsplit(':').next().unwrap_or(id);
        ["RP2040", "RP2350"].iter().any(|n| name.starts_with(n))
    };
    let is_open = |p: &Part| {
        let clock = |n: &&Node| n.reference == p.reference && n.name == "QSPI_SCLK";
        let net = nets.all.iter().find(|net| net.nodes.iter().any(|n| clock(&n)));
        net.is_some_and(|net| {
            let is_own = |n: &Node| n.reference == p.reference || is_stem(&n.reference, "R");
            net.members.is_empty() && net.nodes.iter().all(|n| is_own(n) && !n.no_connect)
        })
    };
    let all = design.parts.iter().enumerate();
    all.filter(|(_, p)| !p.reference.ends_with('?') && is_one(p) && is_open(p)).map(|(i, _)| i).collect()
}

/// Regulators that nothing runs from, though there are chips that take power.
fn idle(nets: &Nets, places: &Places) -> Vec<Tip> {
    let design = places.design;
    let is_chip = |n: &Node| {
        let library = places.of(n).map(|(part, _)| &design.symbol(&design.parts[part]).lib_id);
        n.kind == PinKind::PowerIn && !is_ground(n, nets) && library.is_some_and(|l| !l.starts_with("Regulator_"))
    };
    let chips: Vec<&Node> = nets.all.iter().flat_map(|n| &n.nodes).filter(|n| is_chip(n)).collect();
    if chips.is_empty() {
        return Vec::new();
    }
    // The first chip that wants another voltage than all of them make.
    let other = chips.iter().find_map(|n| match places.source(n, nets) {
        Source::Unfit(range, _) => Some(format!("{} needs {}", n.reference, range.words())),
        _ => None,
    });
    let tip = |rail: ecad_roles::supply::Rail| {
        let is_out = |n: &Node| n.reference == rail.reference && n.pin == rail.pin;
        let net = nets.all.iter().find(|n| n.nodes.iter().any(is_out))?;
        let own = |n: &Node| n.reference == rail.reference || ["C", "R"].iter().any(|s| is_stem(&n.reference, s));
        let is_meant = net.nodes.iter().any(|n| n.no_connect) || !net.members.is_empty();
        if is_meant || !net.nodes.iter().all(own) || net.name.starts_with('/') && !design.sheets[1..].is_empty() {
            return None;
        }
        let title = format!("Nothing runs from {}", rail.reference);
        let says = match &other {
            Some(other) => format!(
                "It makes {} V, but {other}. Take a regulator that makes that, or connect a chip for {} V to this one.",
                rail.volts, rail.volts
            ),
            None => format!(
                "It makes {} V, but no chip is connected to its output. Connect the ones that run from that.",
                rail.volts
            ),
        };
        let tip = Tip::new("idle-regulator", Level::Advice, title).says(says).lesson("power");
        Some(places.point(tip, net.nodes.iter().find(|n| is_out(n))?))
    };
    rails(design).into_iter().filter_map(tip).collect()
}

/// Whether a pin of a chip is its ground. Beside a `GND`, and without a `VDD`, `VSS` is a supply, such as the
/// one for the logic of an L298.
fn is_ground(n: &Node, nets: &Nets) -> bool {
    let name = unescape(&n.name);
    let own = || nets.all.iter().flat_map(|net| &net.nodes).filter(|o| o.reference == n.reference);
    let is_supply = || {
        name.eq_ignore_ascii_case("VSS")
            && own().any(|o| o.kind == PinKind::PowerIn && o.name.to_uppercase().contains("GND"))
            && !own().any(|o| ["VDD", "VCC"].iter().any(|v| o.name.to_uppercase().contains(v)))
    };
    NetKind::of_name(&name) == Some(NetKind::Ground) && !is_supply()
}

/// Whether it is clear where an open pin gets its power from: ground is one for all, and what comes in from
/// outside goes to the only one that takes it. Behind a regulator it is clear if its voltage fits the chip;
/// otherwise only a person knows which supply is meant.
fn to_feed(open: &Node, nets: &Nets, places: &Places) -> bool {
    if open.kind != PinKind::PowerIn {
        return false;
    }
    if is_ground(open, nets) || matches!(places.source(open, nets), Source::From(..)) {
        return true;
    }
    let mut makers = nets.all.iter().flat_map(|n| &n.nodes).filter(|n| n.kind == PinKind::PowerOut).peekable();
    let may_be = makers.peek().is_none() || makers.any(|n| n.reference == open.reference);
    let is_fed = |n: &Net| {
        let takes = n.nodes.iter().any(|p| p.kind == PinKind::PowerIn && !is_ground(p, nets));
        takes && is_open_pin(n).is_none() && unfed(n, nets, places).is_none()
    };
    may_be && !nets.all.iter().any(is_fed)
}

/// The pins that take power and get none, though it is clear from where: one for each supply that nothing
/// feeds, and the open ones. Each with its sheet and where it ends.
pub fn unfed_pins(design: &Design, nets: &Nets) -> Vec<(usize, Pt)> {
    let places = Places::new(design);
    let tips = nets.all.iter().filter_map(|n| unfed(n, nets, &places));
    let open = nets.all.iter().filter_map(is_open_pin).filter(|n| to_feed(n, nets, &places));
    tips.chain(open.map(|n| open_pin(n, &places))).filter_map(|t| t.sheet.zip(t.at)).collect()
}

/// The pins on nets that power comes in on, by sheet and place: those with a connector or a battery, also
/// behind a fuse, a coil or a switch. The electrical check asks for a mark there, though anybody sees it.
pub fn pins_with_a_source(design: &Design, nets: &Nets) -> HashSet<(usize, Pt)> {
    let is = |n: &Node, stems: &[&str]| stems.iter().any(|s| is_stem(&n.reference, s));
    let mut from: HashSet<usize> = HashSet::new();
    let mut new: Vec<usize> = Vec::new();
    let mut through: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, net) in nets.all.iter().enumerate() {
        if net.nodes.iter().any(|n| !n.no_connect && is(n, &["J", "P", "CN", "BT"])) {
            new.push(i);
        }
        for n in net.nodes.iter().filter(|n| is(n, &["F", "FB", "L", "SW"])) {
            through.entry(&n.reference).or_default().push(i);
        }
    }
    while let Some(i) = new.pop() {
        if from.insert(i) {
            let parts = nets.all[i].nodes.iter().filter_map(|n| through.get(n.reference.as_str()));
            new.extend(parts.flatten());
        }
    }
    let pins = from.into_iter().flat_map(|i| &nets.all[i].items).filter_map(|(sheet, item)| {
        let Item::Pin { part, pin } = *item else { return None };
        let mut pins = design.pins(&design.parts[part as usize]);
        Some((*sheet, pins.find(|p| p.index == pin as usize)?.at))
    });
    pins.collect()
}

/// Parts of several symbols, such as an amplifier, whose power pins are one that is not on any page. Nothing on
/// the page shows that these exist.
fn without_power_unit(design: &Design) -> Vec<Tip> {
    let mut units: BTreeMap<&str, Vec<&Part>> = BTreeMap::new();
    for part in &design.parts {
        let lib = design.page(part.sheet).lib(design.symbol(part));
        if lib.is_some_and(|l| l.units > 1) && !part.reference.is_empty() && !part.reference.ends_with('?') {
            units.entry(&part.reference).or_default().push(part);
        }
    }
    let tip = |(reference, placed): (&str, Vec<&Part>)| {
        let first = placed[0];
        let (symbol, page) = (design.symbol(first), design.sheets[first.sheet].page);
        let lib = design.page(first.sheet).lib(symbol)?;
        let powers = |u: u32| lib.pins.iter().any(|p| p.unit == u && p.kind == PinKind::PowerIn);
        let unit = (1..=lib.units).find(|u| powers(*u) && !placed.iter().any(|p| p.unit == *u))?;
        let title = format!("{reference} has no power pins on the page");
        let says = "They are a symbol of their own, which is still missing. Without it the chip gets no power.";
        let tip = Tip::new("power-unit", Level::Problem, title).says(says).lesson("power");
        let by = free_beside(design, first, lib.pins.iter().filter(|p| p.unit == unit).map(|p| p.at));
        // A page that is used several times has one symbol for all its sheets.
        let paths: Vec<String> = (design.parts.iter())
            .filter(|p| design.sheets[p.sheet].page == page && p.symbol == first.symbol)
            .map(|p| design.sheets[p.sheet].path.clone())
            .collect();
        let node = symbol.node;
        let fix = Fix::page("Add its power pins", page, move |e| {
            for copy in e.duplicate(&[node])? {
                paths.iter().try_for_each(|path| e.set_unit(copy, path, unit))?;
                e.translate(&[copy], by)?;
            }
            Ok(())
        });
        Some(tip.about([node]).on_sheet(first.sheet).at(symbol.at).fix(fix))
    };
    units.into_iter().filter_map(tip).take(MOST).collect()
}

/// How far a symbol with these pins goes from a part, so that it lies on nothing: to its right, or below.
fn free_beside(design: &Design, part: &Part, pins: impl Iterator<Item = Pt>) -> Pt {
    const STEP: i32 = 2_540_000;
    let page = design.page(part.sheet);
    let taken: Vec<Rect> = (design.parts.iter().filter(|p| p.sheet == part.sheet))
        .map(|p| Rect::of(design.pins(p).map(|q| q.at).chain([design.symbol(p).at])).grown(STEP))
        .chain(page.lines.iter().map(|l| Rect::of([l.from, l.to]).grown(STEP / 2)))
        .chain(page.labels.iter().map(|l| Rect::of([l.at]).grown(2 * STEP)))
        .collect();
    let at = design.symbol(part).at;
    // Its name and value stand beside it.
    let own = Rect::of(pins.map(|p| at + p).chain([at])).grown(2 * STEP);
    let ways = (6..40).flat_map(|n| [pt(n * STEP, 0), pt(0, n * STEP), pt(-n * STEP, 0)]);
    let is_free = |by: &Pt| {
        let new = Rect { min: own.min + *by, max: own.max + *by };
        new.min.x > 5 * STEP && !taken.iter().any(|t| t.touches(&new))
    };
    ways.into_iter().find(is_free).unwrap_or(pt(12 * STEP, 0))
}

/// Parts that do nothing, as all of their pins are on one net. A wire that runs over another one
/// leads to this. Not one of KiCad's own demos has such a part.
fn bridged(design: &Design, nets: &Nets) -> Vec<Tip> {
    let places = Places::new(design);
    let mut pins: HashMap<&str, usize> = HashMap::new();
    for (reference, _) in places.pins.keys() {
        *pins.entry(reference).or_default() += 1;
    }
    let tip = |net: &Net| {
        let two = |n: &&Node| {
            let is_kind = ["R", "C", "L", "D"].iter().any(|stem| is_stem(&n.reference, stem));
            is_kind && pins.get(n.reference.as_str()) == Some(&2)
        };
        let mut seen: HashMap<&str, &Node> = HashMap::new();
        let mut found = Vec::new();
        for n in net.nodes.iter().filter(two) {
            if seen.insert(&n.reference, n).is_some_and(|first| first.pin != n.pin) {
                let title = format!("{} is bridged", n.reference);
                let says = "Both of its pins are on the same net, so no current goes through it. \
                            Look for a wire that touches another one.";
                let tip = Tip::new("bridged", Level::Problem, title).says(says).lesson("net");
                found.push(places.point(tip, n));
            }
        }
        found
    };
    nets.all.iter().flat_map(tip).take(MOST).collect()
}

/// Whether a reference is these letters and a number.
fn is_stem(reference: &str, stem: &str) -> bool {
    let rest = reference.strip_prefix(stem);
    rest.is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit() || c == '?'))
}

/// References that are missing, or that two parts have.
fn unnamed(design: &Design) -> Vec<Tip> {
    let mut seen: HashMap<(&str, u32), usize> = HashMap::new();
    let mut tips = Vec::new();
    for (i, part) in design.parts.iter().enumerate() {
        if part.reference.starts_with('#') {
            continue;
        }
        let page = design.page(part.sheet);
        let symbol = design.symbol(part);
        let units = page.lib(symbol).map_or(1, |l| l.units);
        let unit = if units > 1 { part.unit } else { 0 };
        let point = |tip: Tip| tip.about([symbol.node]).on_sheet(part.sheet).lesson("reference");
        if part.reference.ends_with('?') || part.reference.is_empty() {
            let title = format!("{} has no number yet", part.reference);
            let tip = Tip::new("no-reference", Level::Problem, title);
            tips.push(point(tip.says("The board finds each part by its name, such as R1.")));
        } else if let Some(first) = seen.insert((&part.reference, unit), i) {
            // The same symbol on a sheet that is used twice is meant to be there twice, but
            // under two names.
            if first != i {
                let title = format!("Two parts are called {}", part.reference);
                let tip = Tip::new("same-reference", Level::Problem, title);
                tips.push(point(tip.says("Each part needs a name of its own. Rename one with E.")));
            }
        }
    }
    tips.truncate(MOST);
    tips
}

/// Resistors and the like that nobody has given a value. Nobody can buy them, so the page is not done.
fn without_value(design: &Design) -> Vec<Tip> {
    let lacks = |part: &&ecad_schematic::Part| {
        let known = ["R", "C", "L", "Y"];
        let symbol = design.symbol(part);
        let name = symbol.lib_id.rsplit(':').next().unwrap_or("");
        let is_kind = known.iter().any(|stem| is_stem(&part.reference, stem));
        let value = part.value.trim();
        let is_power = design.page(part.sheet).lib(symbol).is_some_and(|l| l.power != Power::No);
        is_kind && !is_power && !symbol.dnp && (value.is_empty() || ["~", "?"].contains(&value) || value == name)
    };
    let tip = |part: &ecad_schematic::Part| {
        let example = match part.reference.as_bytes().first() {
            Some(b'C') => "100n",
            Some(b'L') => "10u",
            Some(b'Y') => "16M",
            _ => "10k",
        };
        let says = format!("Select it and press V to type one, such as {example}.");
        Tip::new("no-value", Level::Problem, format!("{} has no value yet", part.reference))
            .says(says)
            .lesson("value")
            .about([design.symbol(part).node])
            .on_sheet(part.sheet)
    };
    design.parts.iter().filter(lacks).take(MOST).map(tip).collect()
}

/// Parts without a footprint cannot be on the board.
pub(crate) fn without_footprint<'a>(
    design: &Design,
    components: impl Iterator<Item = &'a Component>,
) -> Vec<Tip> {
    let missing = components.filter(|c| c.footprint.is_empty() && !c.dnp);
    let tip = |c: &Component| {
        let part = &design.parts[c.part];
        let says = "The footprint is the copper and outline that the part gets on the board. \
                    Select the part and press Shift P to choose one.";
        Tip::new("no-footprint", Level::Problem, format!("{} has no footprint", c.reference))
            .says(says)
            .basis(Basis::Fact)
            .lesson("footprint")
            .about([design.symbol(part).node])
            .on_sheet(part.sheet)
    };
    missing.take(MOST).map(tip).collect()
}
