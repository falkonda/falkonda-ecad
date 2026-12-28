//! What each pin of a processor is used for, and whether that could be another pin as well.

use crate::skill::{Family, Skill, port, skill};
use ecad_helper::join::{Bus, Line, links, roles};
use ecad_helper::view::{Chip, Kind, View};
use ecad_roles::NetKind;
use ecad_schematic::{Design, Item, Nets, PinKind};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// What a pin has to be able to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Job {
    /// Nothing is connected.
    Open,
    /// It stays where it is. The words say why. What is not `sure` may move if the engineer says so.
    Kept { why: String, sure: bool },
    /// Switches or reads something.
    Plain,
    /// May make pulses, as for a lamp that is dimmed or a motor.
    Pulses,
    /// Tells the program at once when something happens. The chip can watch only one pin of each number.
    Wakes,
    /// Measures a voltage, with this converter.
    Analog(String),
    /// A line of an interface. Without a name, any one will do.
    Line { bus: Bus, which: Option<String>, line: Line },
    /// Exactly this function, which was chosen in the schematic.
    Function(String),
}

#[derive(Clone, Debug)]
pub struct Pin {
    /// Places in `Design::parts` and in the pins of its symbol.
    pub part: usize,
    pub index: usize,
    pub sheet: usize,
    pub number: String,
    pub pad: String,
    /// As the symbol has it, without a chosen function.
    pub name: String,
    pub chosen: Option<String>,
    pub net: Option<usize>,
    pub crossed: bool,
    pub skill: Skill,
    pub job: Job,
}

pub struct Processor {
    pub reference: String,
    pub name: String,
    pub family: Family,
    pub pins: Vec<Pin>,
}

fn kept(why: impl Into<String>) -> Job {
    Job::Kept { why: why.into(), sure: true }
}

fn unsure(why: impl Into<String>) -> Job {
    Job::Kept { why: why.into(), sure: false }
}

/// The processors of a design whose pins can be chosen.
pub fn processors(view: &View) -> Vec<&Chip> {
    view.chips.iter().filter(|c| c.pins.len() >= 20 && Family::of(c).is_some()).collect()
}

/// The words of a name, with numbers apart: `VBAT_SENSE2` has `VBAT` and `SENSE`.
fn has_word(name: &str, words: &[&str]) -> bool {
    let name = name.to_uppercase();
    name.split(|c: char| !c.is_ascii_alphabetic()).any(|w| words.contains(&w))
}

const ANALOG: &[&str] = &[
    "ADC", "AIN", "AN", "ANALOG", "SENSE", "ISENSE", "VSENSE", "VBAT", "BATT", "BAT", "TEMP", "NTC", "POT",
    "CURRENT", "DAC", "VREF", "AREF", "AUDIO", "MIC", "SPK", "VOUT", "AOUT", "AO", "OUT", "IMON", "VMON", "IPROPI", "PROG",
];
const PULSES: &[&str] = &["PWM", "SERVO", "TIM", "ENC", "STEP", "DIM", "CAPTURE"];
const STEERED: &[&str] = &["LED", "LAMP", "LIGHT", "BUZZER", "BUZZ", "BEEP", "FAN", "MOTOR", "HEATER", "VIBRA", "BL"];
const WAKES: &[&str] = &["INT", "IRQ", "DRDY", "ALERT", "WAKE", "BTN", "BUTTON", "KEY", "SW"];
/// Lines that are only on or off, for nets that go to a plug.
const DIGITAL: &[&str] = &[
    "CS", "SS", "NSS", "DC", "RES", "RST", "RESET", "EN", "ENABLE", "LED", "LAMP", "LIGHT", "RELAY", "BUZZER", "DIR",
    "TRIG", "ECHO", "FAULT", "READY", "BUSY", "SLEEP", "MODE", "INT", "IRQ", "BTN", "BUTTON", "KEY",
];
/// Lines of wide interfaces, which are useful only together.
const WIDE: &[&str] = &[
    "RMII", "RGMII", "MII", "ULPI", "MDC", "MDIO", "TXEN", "CRS", "FMC", "FSMC", "SDRAM", "DCMI", "PCLK", "HSYNC",
    "VSYNC", "LTDC", "DSI", "CSI", "HSTX", "DVI", "SAI",
];
/// With a number behind them, these are lines of such an interface too.
const ROWS: &[&str] = &["D", "DB", "DQ", "IO", "A", "AD", "DATA", "R", "G", "B"];

/// `DB` of `DB7`.
fn row(name: &str) -> Option<&str> {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    (stem != name && ROWS.contains(&stem)).then_some(stem)
}

/// Everything about one processor.
pub fn read(design: &Design, nets: &Nets, view: &View, chip: &Chip) -> Option<Processor> {
    let family = Family::of(chip)?;
    let mut on: HashMap<(usize, usize), usize> = HashMap::new();
    for (n, net) in nets.all.iter().enumerate() {
        for (_, item) in &net.items {
            if let Item::Pin { part, pin } = *item {
                on.insert((part as usize, pin as usize), n);
            }
        }
    }
    let mut pins = Vec::new();
    for &part in &chip.units {
        let p = &design.parts[part];
        let uses = design.sheets.iter().filter(|s| s.page == design.sheets[p.sheet].page).count();
        for q in design.pins(p) {
            let functions: Vec<String> = q.pin.alternates.iter().map(|a| a.0.clone()).collect();
            let net = on.get(&(part, q.index)).copied();
            let is_power = matches!(q.kind, PinKind::PowerIn | PinKind::PowerOut | PinKind::NoConnect);
            let mut pin = Pin {
                part,
                index: q.index,
                sheet: p.sheet,
                number: q.pin.number.clone(),
                pad: design.pad(p, &q.pin.number),
                name: q.pin.name.clone(),
                chosen: (q.name != q.pin.name).then(|| q.name.to_owned()),
                net,
                crossed: net.is_some_and(|n| view.crossed[n]),
                skill: skill(family, &chip.name, &q.pin.name, &functions),
                job: Job::Open,
            };
            let others = net.map_or(0, |n| nets.all[n].nodes.iter().filter(|o| o.reference != chip.reference).count());
            if is_power {
                pin.job = kept("supply");
                pin.skill = Skill::default();
            } else if uses > 1 {
                pin.job = kept("its page is used more than once");
                pin.skill.free = false;
            } else if others > 0 {
                pin.job = Job::Plain;
            } else if !pin.crossed && net.is_some_and(|n| nets.all[n].items.len() > 1) {
                // A wire or a name without anything else on it.
                pin.job = kept("nothing else is on its wire yet");
            }
            pins.push(pin);
        }
    }
    let mut own = Processor { reference: chip.reference.clone(), name: chip.name.clone(), family, pins };
    let lines = interfaces(design, nets, view, chip);
    let twice: HashSet<usize> = {
        let mut seen = HashSet::new();
        own.pins.iter().filter_map(|p| p.net).filter(|n| !seen.insert(*n)).collect()
    };
    for i in 0..own.pins.len() {
        let pin = &own.pins[i];
        let (Job::Plain, Some(n)) = (&pin.job, pin.net) else { continue };
        let job = if view.kinds[n] != NetKind::Signal {
            kept("supply")
        } else if twice.contains(&n) {
            kept("goes to several pins")
        } else {
            job(nets, view, chip, family, pin, n, lines.get(&pin.number))
        };
        own.pins[i].job = job;
    }
    keep_together(nets, chip, &mut own.pins);
    Some(own)
}

/// The interface that a pin carries, by its number.
type Lines = BTreeMap<String, (Bus, Option<String>, Line)>;

fn interfaces(design: &Design, nets: &Nets, view: &View, chip: &Chip) -> Lines {
    let mut out = Lines::new();
    let own: BTreeSet<usize> = chip.pins.iter().filter_map(|p| p.net).collect();
    for other in view.chips.iter().filter(|c| c.part != chip.part) {
        if !other.pins.iter().any(|p| p.net.is_some_and(|n| own.contains(&n) && view.kinds[n] == NetKind::Signal)) {
            continue;
        }
        let mut seen = HashSet::new();
        for link in links(design, nets, chip.part, other.part) {
            let is_extra = |l: Line| matches!(l, Line::Select | Line::Rts | Line::Cts | Line::Trace | Line::Master);
            let there = link.wires.iter().filter(|w| !is_extra(w.line));
            if there.clone().count() == 0 || there.clone().any(|w| !w.is_there) || !seen.insert(link.bus) {
                continue;
            }
            // Its name has letters and a number if it is a certain one of the chip.
            let which = (link.name != link.bus.word() || link.bus == Bus::Spi).then(|| link.name.clone());
            for w in link.wires.iter().filter(|w| w.is_there) {
                let end = [&w.from, &w.to].into_iter().find(|e| e.reference == chip.reference);
                if let Some(end) = end {
                    out.entry(end.number.clone()).or_insert((link.bus, which.clone(), w.line));
                }
            }
        }
    }
    out
}

fn job(
    nets: &Nets,
    view: &View,
    chip: &Chip,
    family: Family,
    pin: &Pin,
    net: usize,
    line: Option<&(Bus, Option<String>, Line)>,
) -> Job {
    let upper = pin.name.to_uppercase();
    let is_f1 = family == Family::Stm32 && chip.name.starts_with("STM32F1");
    if is_too_high(nets, view, chip, net) {
        return kept("works with a higher voltage, which not every pin stands");
    }
    // What it is connected to beyond resistors in its way.
    let ends = Ends::of(nets, view, chip, net);
    if ends.crystal {
        return kept("crystal");
    }
    if let Some(chosen) = &pin.chosen {
        let chosen = chosen.to_uppercase();
        if let Some(role) = roles(&chosen).first() {
            return line_job(family, is_f1, pin, role.bus, Some(role.which.clone()), role.line);
        }
        if chosen.starts_with("ADC") && chosen.contains("_IN") {
            return pin.skill.analog.clone().map_or(kept("measures a voltage"), Job::Analog);
        }
        if chosen.contains("EXTI") {
            return Job::Wakes;
        }
        if is_f1 {
            return kept("this chip moves all lines of a function together");
        }
        return Job::Function(chosen);
    }
    if let Some((bus, which, line)) = line {
        return line_job(family, is_f1, pin, *bus, which.clone(), *line);
    }
    let name = view.names[net].as_str();
    // What only the name of the net says, as where it goes to a plug.
    let own = pin.skill.roles.iter().find(|r| roles(name).iter().any(|n| n.bus == r.bus));
    if let Some(r) = own.filter(|r| r.line != Line::Select) {
        return line_job(family, is_f1, pin, r.bus, Some(r.which.clone()), r.line);
    }
    if let Some(r) = roles(name).iter().find(|r| !matches!(r.line, Line::Select | Line::In | Line::Out)) {
        return match pin.skill.any {
            true => line_job(family, is_f1, pin, r.bus, None, r.line),
            false => kept(format!("{}, which this pin was picked for", r.bus.word())),
        };
    }
    if !pin.skill.free && pin.skill.analog.is_none() {
        return kept("has a job when the chip starts, or can do only this");
    }
    if !name.is_empty() && upper.split('/').any(|t| t == name) {
        return kept("called like the pin");
    }
    if has_word(name, WIDE) || row(name).is_some() || ends.pins.iter().any(|p| has_word(p, WIDE)) {
        return kept("a line of a wide interface");
    }
    let is_pulses = has_word(name, PULSES) || ends.pins.iter().any(|p| has_word(p, PULSES));
    let is_analog = ends.divider || (!ends.digital && (ends.analog || has_word(name, ANALOG)));
    if is_analog {
        return match &pin.skill.analog {
            Some(unit) => Job::Analog(unit.clone()),
            None => unsure("may be a voltage in between"),
        };
    }
    if is_pulses {
        return match family {
            Family::Rp | Family::Esp32 | Family::Nrf52 => Job::Pulses,
            _ => kept("needs a timer, and which one is not in the schematic"),
        };
    }
    // Maybe it only switches, maybe the program dims or steers with it. Then the new pin has to do so too.
    if pin.skill.pulses && (ends.driven || has_word(name, STEERED)) {
        return Job::Pulses;
    }
    if !ends.digital && !has_word(name, DIGITAL) {
        return unsure("nothing says whether any pin will do");
    }
    if ends.button || has_word(name, WAKES) || ends.pins.iter().any(|p| has_word(p, WAKES)) {
        return match (family, port(&upper)) {
            (Family::Atmega328, Some(('D', 2 | 3))) => kept("tells the program at once, which only two pins do"),
            (Family::Stm32, _) => Job::Wakes,
            _ => Job::Plain,
        };
    }
    Job::Plain
}

fn line_job(family: Family, is_f1: bool, pin: &Pin, bus: Bus, which: Option<String>, line: Line) -> Job {
    let words = match bus {
        Bus::Usb | Bus::Swd | Bus::Jtag => format!("{}, which has pins of its own", bus.word()),
        _ if line == Line::Select && pin.skill.free => return Job::Plain,
        _ if is_f1 => format!("{}, whose lines this chip moves only together", bus.word()),
        Bus::Qspi | Bus::Sd | Bus::I2s if family == Family::Rp || (family != Family::Stm32 && bus != Bus::I2s) => {
            format!("{}, whose pins belong side by side", bus.word())
        }
        _ if !pin.skill.free => format!("{}, on the pins that also load the program", bus.word()),
        _ => {
            let has = |r: &ecad_helper::join::Role| (r.bus, r.line) == (bus, line);
            let named = which.filter(|w| pin.skill.roles.iter().any(|r| has(r) && r.which == *w));
            // One that the chip has for these pins, even if the schematic does not name it.
            let named = named.or_else(|| pin.skill.roles.iter().find(|r| has(r)).map(|r| r.which.clone()));
            return match named {
                Some(w) if !pin.skill.any => Job::Line { bus, which: Some(w), line },
                _ if pin.skill.any => Job::Line { bus, which: None, line },
                _ => kept(format!("{} on a pin that has none", bus.word())),
            };
        }
    };
    kept(words)
}

/// Whether something on the net works with more than the chip does.
fn is_too_high(nets: &Nets, view: &View, chip: &Chip, net: usize) -> bool {
    let volts = |c: &Chip, highest: bool| {
        let supplies = c.pins.iter().filter(|p| p.kind == PinKind::PowerIn).filter_map(|p| nets.all.get(p.net?));
        let all = supplies.filter_map(|n| ecad_intent::volts(&n.name)).filter(|v| *v > 0.0);
        all.reduce(if highest { f64::max } else { f64::min })
    };
    let own = volts(chip, true).unwrap_or(3.3) * 1.2;
    let is_on = |c: &&Chip| c.part != chip.part && c.pins.iter().any(|p| p.net == Some(net));
    let pulls = view.supports.iter().filter(|s| s.kind == Kind::Resistor && s.nets.contains(&net));
    let mut pulls = pulls.flat_map(|s| s.nets).filter_map(|n| ecad_intent::volts(&nets.all.get(n)?.name));
    view.chips.iter().filter(is_on).any(|c| volts(c, false).is_some_and(|v| v > own)) || pulls.any(|v| v > own)
}

/// What is on the other ends of a net.
#[derive(Default, Debug)]
struct Ends {
    /// Something that is only on or off.
    digital: bool,
    analog: bool,
    /// Resistors to two sides, which make a voltage in between.
    divider: bool,
    button: bool,
    /// A lamp, a transistor or something else that a program may want to dim.
    driven: bool,
    crystal: bool,
    /// The names of pins of other chips.
    pins: Vec<String>,
}

impl Ends {
    fn of(nets: &Nets, view: &View, chip: &Chip, net: usize) -> Ends {
        let mut out = Ends::default();
        out.look(nets, view, chip, net);
        let resistors = |n: usize| {
            let on = view.supports.iter().filter(move |s| s.kind == Kind::Resistor && s.nets.contains(&n));
            on.map(move |s| if s.nets[0] == n { s.nets[1] } else { s.nets[0] })
        };
        let has = |kind| resistors(net).any(|n| view.kinds[n] == kind);
        let ways = resistors(net).count();
        out.divider = ways > 1 && has(NetKind::Ground) && !out.digital && !out.button;
        for n in resistors(net) {
            if view.kinds[n] == NetKind::Signal {
                out.look(nets, view, chip, n);
            }
        }
        // Slows down a signal, which is made for measuring if no button bounces there.
        let slows = view.supports.iter().any(|s| s.kind == Kind::Capacitor && s.nets.contains(&net));
        out.analog |= slows && !out.button;
        out
    }

    fn look(&mut self, nets: &Nets, view: &View, chip: &Chip, net: usize) {
        for node in nets.all[net].nodes.iter().filter(|n| n.reference != chip.reference) {
            let r = node.reference.as_str();
            let letters = &r[..r.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(r.len())];
            match letters {
                "SW" | "S" | "BTN" | "KEY" => (self.button, self.digital) = (true, true),
                "D" | "LED" | "Q" | "BZ" | "LS" | "M" => (self.driven, self.digital) = (true, true),
                "K" => self.digital = true,
                "Y" | "X" => self.crystal = true,
                "RT" | "TH" | "RV" | "BT" | "MK" => self.analog = true,
                _ => {}
            }
            if view.chips.iter().any(|c| c.reference == node.reference) {
                self.pins.push(node.name.clone());
                let is_analog = has_word(&node.name, ANALOG) && !matches!(node.kind, PinKind::Input);
                let is_logic = matches!(
                    node.kind,
                    PinKind::Input
                        | PinKind::Output
                        | PinKind::Bidirectional
                        | PinKind::TriState
                        | PinKind::OpenCollector
                );
                self.analog |= is_analog;
                self.digital |= is_logic && !is_analog;
            }
        }
    }
}

/// Lines that only make sense together stay: many to one chip, or `D0` to `D3`.
fn keep_together(nets: &Nets, chip: &Chip, pins: &mut [Pin]) {
    let mut to: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (i, pin) in pins.iter().enumerate() {
        let Some(n) = pin.net.filter(|_| pin.job == Job::Plain) else { continue };
        for node in nets.all[n].nodes.iter().filter(|n| n.reference != chip.reference) {
            let name = node.name.to_uppercase();
            to.entry((node.reference.clone(), String::new())).or_default().push(i);
            if let Some(stem) = row(&name) {
                to.entry((node.reference.clone(), stem.to_owned())).or_default().push(i);
            }
        }
    }
    for ((reference, stem), all) in to {
        let is_plug = reference.starts_with('J') || reference.starts_with('P');
        if (stem.is_empty() && all.len() > 8 && !is_plug) || (!stem.is_empty() && all.len() > 2) {
            all.iter().for_each(|i| pins[*i].job = unsure(format!("one of many lines to {reference}")));
        }
    }
}
