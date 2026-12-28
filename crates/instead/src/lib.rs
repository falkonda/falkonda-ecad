//! Parts that can stand in for another one, when that is sold out or too dear.
//!
//! A stand-in has the same package, the same pins with the same meaning, and does the same. Its
//! figures are compared as far as descriptions and data sheets tell them. What they don't tell is not
//! known here either, so a person still compares the two data sheets.

mod package;
mod words;

pub use package::is_same as is_same_package;

use ecad_library::{Facts, Libraries, Library, LibraryError, Symbol, SymbolInfo, facts};
use ecad_schematic::{Design, Edit, EditError, LibSymbol, PinKind, read_lib_symbol, stacked_numbers};
use ecad_sexpr::{Doc, NodeId};
use rayon::prelude::*;
use std::collections::BTreeMap;
use words::{Figure, Unit, figures, jobs, written};

/// One pin, by its number.
#[derive(Clone, PartialEq, Debug)]
struct Leg {
    name: String,
    kind: PinKind,
    /// Nothing is connected to it on this board.
    is_open: bool,
}

/// The part that something else is wanted for.
#[derive(Clone, Debug)]
pub struct Original {
    /// Its value or name.
    pub name: String,
    /// `Library:Name` of its symbol.
    pub id: String,
    package: String,
    info: SymbolInfo,
    legs: BTreeMap<String, Leg>,
}

/// How a stand-in compares in one thing.
#[derive(Clone, PartialEq, Debug)]
pub enum Note {
    /// It can take or do less, or loses more.
    Less(String),
    /// It is not the same, and may matter or not.
    Other(String),
}

impl Note {
    pub fn text(&self) -> &str {
        match self {
            Note::Less(t) | Note::Other(t) => t,
        }
    }
}

/// A part that can stand in.
#[derive(Clone, Debug)]
pub struct StandIn {
    /// `Library:Name`.
    pub id: String,
    pub name: String,
    pub description: String,
    pub datasheet: String,
    /// The library draws both from the same symbol, so they belong to one family.
    pub is_family: bool,
    pub notes: Vec<Note>,
    /// How much of the original's ratings it reaches, at the worst: 0.8 for 800 mA instead of 1 A.
    pub share: f64,
}

impl StandIn {
    /// Nothing that is known speaks against it.
    pub fn is_good(&self) -> bool {
        !self.notes.iter().any(|n| matches!(n, Note::Less(_)))
    }
}

/// Puts a stand-in into the place of a symbol on a page. `source` is its symbol, which is drawn if
/// all pins are where they were. What the old one was ordered by, in the fields `ordered`, goes.
pub fn put(
    page: &mut Edit,
    node: NodeId,
    new: &StandIn,
    source: &Doc,
    ordered: &[String],
) -> Result<(), EditError> {
    page.exchange_symbol(node, source, &new.id)?;
    page.set_field(node, "Value", &new.name)?;
    let has = |page: &Edit, name: &str| {
        let symbol = page.page().symbols.iter().find(|s| s.node == node);
        symbol.and_then(|s| s.fields.iter().find(|f| f.name == name)).map(|f| f.node)
    };
    for (name, value) in [("Datasheet", &new.datasheet), ("Description", &new.description)] {
        if has(page, name).is_some() {
            page.set_field(node, name, value)?;
        }
    }
    let old: Vec<NodeId> = ordered.iter().filter_map(|name| has(page, name)).collect();
    if old.is_empty() { Ok(()) } else { page.delete(&old) }
}

/// Why there is nothing to look for.
#[derive(Clone, PartialEq, Debug)]
pub enum Unknown {
    /// The design or the libraries have no such part.
    Missing,
    /// Resistors, connectors and the like: any of the same value and size will do.
    Plain,
    /// Nothing says what it does.
    NoWords,
    /// It gives a voltage, or keeps data, and nothing says how much.
    NoFigure,
    NoPackage,
}

impl std::fmt::Display for Unknown {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Unknown::Missing => "there is no such part",
            Unknown::Plain => "any part of the same value and size will do",
            Unknown::NoWords => "no library says what this part does",
            Unknown::NoFigure => "no library says its voltage or size, so nothing can be compared",
            Unknown::NoPackage => "this part has no footprint yet",
        })
    }
}

fn legs(symbol: &LibSymbol, open: &dyn Fn(&str) -> bool) -> BTreeMap<String, Leg> {
    let mut all = BTreeMap::new();
    for pin in symbol.pins.iter().filter(|p| p.body < 2) {
        for number in stacked_numbers(&pin.number) {
            let is_open = open(&number);
            all.insert(number, Leg { name: pin.name.clone(), kind: pin.kind, is_open });
        }
    }
    all
}

/// Names of pins that mean the same.
fn meaning(name: &str) -> String {
    let name = name.to_uppercase().replace(['{', '}', '_', ' '], "");
    let (name, is_low) = match name.strip_prefix('~') {
        Some(rest) => (rest.to_owned(), true),
        None => (name, false),
    };
    let same = [
        ("VCC", &["VDD", "V+", "VS", "VS+", "VCC+", "VDD+", "VSUP", "+VS", "+VCC"][..]),
        ("GND", &["VSS", "V-", "VEE", "VS-", "GNDA", "AGND", "0V", "-VS", "COM"][..]),
        ("IN", &["VIN", "VI", "INPUT"][..]),
        ("OUT", &["VOUT", "VO", "OUTPUT", "Q"][..]),
        ("FB", &["ADJ", "VFB", "ADJUST"][..]),
        ("EN", &["ENABLE", "ON", "CE", "ON/OFF"][..]),
        ("BYP", &["BP", "NR", "BYPASS", "CBYP"][..]),
        ("CS", &["SS", "NSS", "S#", "CS#", "CE#"][..]),
        ("CLK", &["SCK", "SCLK", "SCL", "C"][..]),
        ("SDA", &["SDI/SDA"][..]),
        ("TXD", &["TX", "D", "DI"][..]),
        ("RXD", &["RX", "R", "RO"][..]),
        ("NC", &["N.C.", "NIC", "DNC"][..]),
        ("EP", &["PAD", "EPAD", "THERMAL"][..]),
    ];
    // A switch that is off when low is one that is on when high.
    let name = if is_low && ["SHDN", "SD", "SHUTDOWN", "OFF"].contains(&&*name) { return "EN".to_owned() } else { name };
    let found = same.iter().find(|(_, others)| others.contains(&&*name));
    let name = found.map_or(name, |f| f.0.to_owned());
    if is_low && name != "CS" { format!("~{name}") } else { name }
}

/// Whether a leg of a stand-in can be where this one is.
fn fits(ours: &Leg, theirs: &Leg, is_family: bool) -> bool {
    let is_none = |l: &Leg| l.kind == PinKind::NoConnect || meaning(&l.name) == "NC";
    if ours.is_open && (is_none(ours) || is_none(theirs)) {
        return true;
    }
    if is_none(ours) || is_none(theirs) {
        return is_none(ours) && is_none(theirs);
    }
    let nameless = |l: &Leg| matches!(&*l.name, "" | "~");
    if nameless(ours) && nameless(theirs) {
        use PinKind::{Input, Output, PowerIn, PowerOut};
        let is_apart = |a, b| matches!((a, b), (Input | PowerIn, Output | PowerOut) | (Output | PowerOut, Input | PowerIn) | (Input, PowerIn) | (PowerIn, Input));
        return is_family || !is_apart(ours.kind, theirs.kind);
    }
    // Some libraries leave out what others write: the output of an amplifier.
    if nameless(ours) || nameless(theirs) {
        let is_out = |l: &Leg| l.kind == PinKind::Output || meaning(&l.name).starts_with("OUT");
        return is_out(ours) && is_out(theirs);
    }
    // `OUTA`, `1OUT` and `OUT1` of the same place.
    let (a, b) = (meaning(&ours.name), meaning(&theirs.name));
    let sorted = |s: &str| {
        let mut all: Vec<char> = s.chars().map(|c| match c {
            'A' if s.len() > 3 => '1',
            'B' if s.len() > 3 => '2',
            c => c,
        }).collect();
        all.sort_unstable();
        all
    };
    a == b || sorted(&a) == sorted(&b) || is_input_of_amplifier(&a, &b)
}

/// `+` and `+IN1` or `IN1+`.
fn is_input_of_amplifier(a: &str, b: &str) -> bool {
    let sign = |s: &str| {
        let is_input = s.len() == 1 || s.contains("IN");
        is_input.then(|| s.chars().find(|c| matches!(c, '+' | '-'))).flatten()
    };
    sign(a).is_some() && sign(a) == sign(b)
}

/// `74HC595` and `SN74LVC595A` are 595, `CD4011B` is 4011. Also gives the family, such as `HC`.
fn logic(name: &str) -> Option<(String, String)> {
    let name = name.to_uppercase();
    let digits = |s: &str| -> String { s.chars().take_while(char::is_ascii_digit).collect() };
    for start in ["74", "54"] {
        let Some(at) = name.find(start).filter(|at| *at <= 6) else { continue };
        let rest = &name[at + 2..];
        let family = rest.chars().take_while(char::is_ascii_uppercase).count();
        // Some have the number of gates in the middle: `74LVC1G04`.
        let number = digits(&rest[family..]);
        let after = &rest[family + number.len()..];
        if number.len() == 1 && after.starts_with('G') {
            return Some((format!("{number}G{}", digits(&after[1..])), rest[..family].to_owned()));
        }
        if number.len() >= 2 {
            return Some((number, rest[..family].to_owned()));
        }
    }
    let at = name.find(|c: char| c.is_ascii_digit())?;
    let known = ["", "CD", "HEF", "HCF", "MC1", "TC"].contains(&&name[..at]);
    let number = digits(&name[at..]);
    (known && number.len() == 4 && number.starts_with('4')).then_some((number, "4000".to_owned()))
}

/// What decides whether two parts do the same.
struct Nature {
    jobs: Vec<&'static str>,
    /// The number of its function and its family.
    logic: Option<(String, String)>,
    is_low_voltage: bool,
    figures: Vec<Figure>,
    /// The only voltage that a regulator or reference gives.
    gives: Option<f64>,
}

impl Nature {
    fn of(id: &str, info: &SymbolInfo) -> Nature {
        let library = id.split_once(':').map_or("", |(l, _)| l);
        let text = format!("{} , {} , {library}", info.keywords, info.description);
        let mut jobs = jobs(&text);
        let figures = figures(&info.description);
        let is_source = ["linear regulator", "step down", "step up", "charge pump", "reference"];
        let is_source = is_source.iter().any(|j| jobs.contains(j)) || library.contains("Regulator");
        let volts = |word: &str| {
            let of = figures.iter().filter(|f| f.unit == Unit::Volt && f.least.is_none());
            of.filter(|f| f.of.contains(word) && !f.of.contains(" input ")).map(|f| f.most).next()
        };
        let gives = [" output ", " fixed ", " reference ", " regulator ", " voltage "].iter().find_map(|w| volts(w));
        let gives = gives.or_else(|| jobs.contains(&"reference").then(|| volts(" "))?);
        // `LM2596S-5` with 5 V somewhere in its description.
        let ending = info.name.rsplit_once('-').and_then(|(_, n)| n.parse::<f64>().ok());
        let gives = gives.or_else(|| {
            let ending = ending?;
            figures.iter().find(|f| f.unit == Unit::Volt && f.most == ending).map(|f| f.most)
        });
        let gives = gives.filter(|_| is_source && !jobs.contains(&"adjustable"));
        if is_source && gives.is_none() && !jobs.contains(&"adjustable") {
            jobs.push("unknown voltage");
        }
        let is_memory = ["flash", "EEPROM", "FRAM", "SRAM"].iter().any(|j| jobs.contains(j));
        if is_memory && !figures.iter().any(|f| f.unit == Unit::Bits) {
            jobs.push("unknown size");
        }
        let words = words::plain(&info.description);
        let is_low_voltage = words.contains(" low voltage ") || info.name.starts_with("LMV");
        Nature { jobs, logic: logic(&info.name), is_low_voltage, figures, gives }
    }

    fn does(&self, job: &str) -> bool {
        self.jobs.contains(&job)
    }

    /// Whether anything tells what it does.
    fn is_known(&self) -> bool {
        self.logic.is_some() || self.jobs.iter().any(|j| !j.starts_with("unknown"))
    }

    /// A transistor or diode, whose voltage and current are always its limits.
    fn is_single(&self) -> bool {
        ["MOSFET", "JFET", "IGBT", "NPN", "PNP", "Schottky", "rectifier", "switching diode", "Zener"].iter().any(|j| self.does(j))
    }
}

/// What can take a fifth of the current is no stand-in for anybody.
const LEAST: f64 = 0.2;

/// What figures are of, by the words beside them.
const NAMED: &[(&str, &[&str])] = &[
    ("Id", &[" id "]),
    ("Vds", &[" vds "]),
    ("Ic", &[" ic "]),
    ("Vce", &[" vce ", " vceo "]),
    ("resistance when on", &[" rds ", " ron ", " rdson "]),
    ("If", &[" if "]),
    ("Vrrm", &[" vrrm ", " vr "]),
    ("input", &[" input "]),
    ("supply", &[" supply ", " vdd ", " vcc "]),
];

fn name_of(f: &Figure) -> Option<&'static str> {
    NAMED.iter().find(|(_, words)| words.iter().any(|w| f.of.contains(w))).map(|n| n.0)
}

/// Compares the figures in both descriptions. `None` if they can't be the same part.
fn compare(ours: &Nature, theirs: &Nature) -> Option<(Vec<Note>, f64)> {
    let (mut notes, mut share) = (Vec::new(), 1.0f64);
    if theirs.is_low_voltage && !ours.is_low_voltage {
        notes.push(Note::Less("made for low voltages".to_owned()));
    }
    if let (Some((_, a)), Some((_, b))) = (&ours.logic, &theirs.logic)
        && a != b
    {
        let own = |f: &str| if f.is_empty() { "the first family".to_owned() } else { format!("family {f}") };
        notes.push(Note::Other(format!("{} instead of {}: supply, levels and speed differ", own(b), own(a))));
    }
    if let Some(a) = ours.gives {
        // Another voltage would break what hangs on it.
        theirs.gives.filter(|b| (b / a - 1.0).abs() < 0.011)?;
    }
    let is_exact = |n: &Nature| n.does("Zener") || n.does("protection");
    let has_memory = |f: &&Figure| f.unit == Unit::Bits;
    if let (Some(a), Some(b)) = (ours.figures.iter().find(has_memory), theirs.figures.iter().find(has_memory)) {
        if b.most < a.most * 0.999 {
            return None;
        }
        if b.most > a.most * 1.001 {
            notes.push(Note::Other(format!("Holds {} instead of {}", written(b.most, b.unit), written(a.most, a.unit))));
        }
    }
    if is_exact(ours) {
        let volts = |n: &Nature| n.figures.iter().find(|f| f.unit == Unit::Volt).map(|f| f.most);
        let (a, b) = (volts(ours)?, volts(theirs)?);
        if (a / b - 1.0).abs() > 0.011 {
            return None;
        }
    }
    for a in &ours.figures {
        if a.unit == Unit::Bits || Some(a.most) == ours.gives && a.unit == Unit::Volt {
            continue;
        }
        let name = name_of(a);
        let same = |b: &&Figure| b.unit == a.unit && name_of(b) == name && !(b.unit == Unit::Volt && Some(b.most) == theirs.gives);
        let only = |n: &Nature| n.figures.iter().filter(|f| f.unit == a.unit).count() == 1;
        // Chips for 5 V and for 3.3 V, where only one says that it is the supply.
        let is_supply = |f: &Figure| f.unit == Unit::Volt && f.least.is_none() && f.most < 6.0 && matches!(name_of(f), None | Some("supply"));
        let any = || theirs.figures.iter().find(|b| b.unit == a.unit).filter(|_| ours.is_single() && (only(ours) || only(theirs)));
        let is_chip = !ours.is_single() && ours.gives.is_none() && only(ours) && only(theirs) && is_supply(a);
        let supply = || theirs.figures.iter().find(|b| is_chip && is_supply(b));
        let Some(b) = theirs.figures.iter().find(same).or_else(any).or_else(supply) else {
            // The voltage that it bears must be known.
            if ours.is_single() && matches!(a.unit, Unit::Volt | Unit::Amp) {
                notes.push(Note::Less(format!("nobody says if it bears {}", written(a.most, a.unit))));
            }
            continue;
        };
        let of = name.map_or(String::new(), |n| format!("{n} "));
        let range = |f: &Figure| match f.least {
            Some(l) => format!("{} to {}", written(l, f.unit), written(f.most, f.unit)),
            None => written(f.most, f.unit),
        };
        let words = format!("{of}{} instead of {}", range(b), range(a));
        let is_less = b.most < a.most * 0.99;
        let is_more = b.most > a.most * 1.01;
        let note = match a.unit {
            Unit::Ohm if is_more => Note::Less(words),
            Unit::Ohm => continue,
            // A supply of 5 V alone is not better than one of 3.3 V.
            Unit::Volt if a.least.is_some() || b.least.is_some() => {
                let (from, to) = (b.least.unwrap_or(b.most), b.most);
                let is_within = from <= a.least.unwrap_or(a.most) * 1.01 && to >= a.most * 0.99;
                if is_within { continue } else { Note::Less(words) }
            }
            Unit::Volt if (name == Some("supply") || is_chip) && (is_less || is_more) => Note::Less(words),
            _ if is_less => {
                share = share.min(b.most / a.most);
                Note::Less(words)
            }
            _ => continue,
        };
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    (share >= LEAST).then_some((notes, share))
}

/// Compares what data sheets say.
fn compare_facts(ours: &Facts, theirs: &Facts) -> Option<Vec<Note>> {
    if ours.way.is_some() && theirs.way.is_some() && ours.way != theirs.way {
        return None;
    }
    let mut notes = Vec::new();
    // Whether more is better, how much may be lost before it is told, and what it is called.
    let all: [(&str, bool, f64, &str, Unit); 11] = [
        ("iout", true, 1.05, "gives", Unit::Amp),
        ("drop", false, 1.1, "loses", Unit::Volt),
        ("vos", false, 1.5, "offset", Unit::Volt),
        ("gbw", true, 1.2, "bandwidth", Unit::Hertz),
        ("ron", false, 1.2, "resistance when on", Unit::Ohm),
        ("ron_high", false, 1.2, "resistance of the upper switch", Unit::Ohm),
        ("ron_low", false, 1.2, "resistance of the lower switch", Unit::Ohm),
        ("iq", false, 1.5, "needs", Unit::Amp),
        ("iq_each", false, 1.5, "needs for each", Unit::Amp),
        ("ioff", false, 3.0, "needs when off", Unit::Amp),
        ("ilim", true, 1.1, "stops at", Unit::Amp),
    ];
    for (key, is_more_better, slack, name, unit) in all {
        let value = |f: &Facts| {
            let limit = if is_more_better { f.get(key)?.usual } else { f.get(key)?.usual.or(f.get(key)?.most) };
            limit.or(f.get(key)?.most).or(f.get(key)?.least).map(f64::abs)
        };
        let (Some(a), Some(b)) = (value(ours), value(theirs)) else { continue };
        let is_worse = if is_more_better { b * slack < a } else { b > a * slack };
        if is_worse {
            notes.push(Note::Less(format!("{name} {} instead of {}", written(b, unit), written(a, unit))));
        }
    }
    let supply = |f: &Facts| (f.least("vin"), f.most("vin"));
    let ((a, z), (b, y)) = (supply(ours), supply(theirs));
    if let (Some(z), Some(y)) = (z, y)
        && y < z * 0.99
    {
        notes.push(Note::Less(format!("input up to {} instead of {}", written(y, Unit::Volt), written(z, Unit::Volt))));
    }
    if let (Some(a), Some(b)) = (a, b)
        && b > a * 1.01
    {
        notes.push(Note::Less(format!("input from {} instead of {}", written(b, Unit::Volt), written(a, Unit::Volt))));
    }
    if let (Some(a), Some(b)) = (ours.usual("vfb"), theirs.usual("vfb"))
        && (a / b - 1.0).abs() > 0.02
    {
        let words = format!("compares with {} instead of {}: its resistors change", written(b, Unit::Volt), written(a, Unit::Volt));
        notes.push(Note::Less(words));
    }
    Some(notes)
}

fn letters(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).collect()
}

/// Every symbol there is, with what is known about it.
pub struct Shelf {
    libraries: Libraries,
    /// With the place of its library.
    all: Vec<(usize, String, SymbolInfo)>,
}

/// Those that are only drawings, and those that every value and size tells enough about.
fn is_plain(library: &str, reference: &str) -> bool {
    let drawn = ["Device", "Connector", "Simulation", "power", "Mechanical", "Graphic", "Jumper", "Switch", "LED"];
    !matches!(reference, "U" | "Q" | "D" | "IC" | "VR" | "T" | "TR" | "V") || drawn.iter().any(|d| library.starts_with(d))
}

impl Shelf {
    /// Reads all libraries. Takes about a second.
    pub fn new(libraries: Libraries) -> Shelf {
        let read = |(i, l): (usize, &Library)| {
            let all = if l.disabled || l.hidden { Vec::new() } else { l.symbol_infos().unwrap_or_default() };
            all.into_iter().map(move |(name, info)| (i, name, info))
        };
        let all = libraries.symbols.par_iter().enumerate().flat_map_iter(read).collect();
        Shelf { libraries, all }
    }

    /// The symbol of a stand-in, for [`put`].
    pub fn symbol(&self, id: &str) -> Result<Symbol, LibraryError> {
        self.libraries.symbol(id)
    }

    fn each(&self) -> impl Iterator<Item = (&Library, &String, &SymbolInfo)> {
        self.all.iter().map(|(l, name, info)| (&self.libraries.symbols[*l], name, info))
    }

    /// `package` is the footprint if it is known.
    fn named(&self, name: &str, package: &str) -> Option<(&Library, &String, &SymbolInfo)> {
        let is_id = |(l, n, _): &(&Library, &String, &SymbolInfo)| name.split_once(':') == Some((&l.name, n));
        let wanted = letters(name);
        // Some libraries only draw it, and say nothing about it.
        let same = || {
            let of = self.each().filter(|(_, n, _)| letters(n) == wanted);
            of.min_by_key(|(.., i)| i.description.is_empty())
        };
        let is_number = |c: char| c.is_ascii_digit();
        // Order numbers have endings for the package and the reel.
        let begins = || {
            let first = letters(name.split([',', '/']).next().unwrap_or(name));
            let of = self.each().filter(|(l, n, i)| {
                let is_long = n.len() >= 5 && !is_plain(&l.name, &i.reference);
                // Other digits can be a voltage or another part.
                let is_end = |rest: &str| !rest.contains(is_number) || ["LT1G", "LT3G", "T1G", "T3G"].contains(&rest);
                is_long && first.strip_prefix(&letters(n)).is_some_and(is_end)
            });
            of.max_by_key(|(_, n, _)| n.len())
        };
        // `7805` for LM7805, and `LT1373` for LT1373CN8, if all of these do the same.
        let part_of = || {
            if wanted.len() < 4 || wanted.chars().filter(|c| is_number(*c)).count() < 3 {
                return None;
            }
            let extra = |n: &str| {
                let n = letters(n);
                let start = if wanted.starts_with(is_number) { n.find(is_number).filter(|at| *at < 4)? } else { 0 };
                let rest = n[start..].strip_prefix(&wanted)?;
                (!rest.starts_with(is_number)).then_some(rest.len())
            };
            let of = self.each().filter(|(l, _, i)| {
                let is_told = !i.description.is_empty() && !is_plain(&l.name, &i.reference);
                is_told && (package.is_empty() || fits_package(i, package))
            });
            let mut all: Vec<_> = of.filter_map(|p| Some((extra(p.1)?, p))).collect();
            all.sort_by_key(|(extra, _)| *extra);
            let nature = |p: &(&Library, &String, &SymbolInfo)| Nature::of(&format!("{}:{}", p.0.name, p.1), p.2);
            let first = nature(&all.first()?.1);
            let is_same = |n: Nature| n.gives == first.gives && n.jobs == first.jobs;
            all.iter().all(|(_, p)| is_same(nature(p))).then(|| all[0].1)
        };
        let tells = |p: &(&Library, &String, &SymbolInfo)| !p.2.description.is_empty();
        let own = self.each().find(is_id);
        let known = own.filter(tells).or_else(|| same().filter(tells)).or_else(begins).or_else(part_of);
        known.or(own).or_else(same)
    }

    /// A part by its name in a library, or its order number.
    pub fn original(&self, name: &str) -> Result<Original, Unknown> {
        let (library, own, info) = self.named(name, "").ok_or(Unknown::Missing)?;
        let symbol = library.symbol(own).map_err(|_| Unknown::Missing)?;
        let (symbol, _) = read_lib_symbol(&symbol.doc).ok_or(Unknown::Missing)?;
        Ok(Original {
            name: info.name.clone(),
            id: format!("{}:{own}", library.name),
            package: info.footprint.clone(),
            info: info.clone(),
            legs: legs(&symbol, &|_| false),
        })
    }

    /// A part of a design, by its reference.
    pub fn original_of(&self, design: &Design, reference: &str) -> Result<Original, Unknown> {
        let part = design.parts.iter().find(|p| p.reference == reference).ok_or(Unknown::Missing)?;
        let symbol = design.symbol(part);
        let drawn = design.page(part.sheet).lib(symbol).ok_or(Unknown::Missing)?;
        let field = |name: &str| symbol.field(name).map(str::trim).filter(|v| !matches!(*v, "" | "~"));
        let value = field("Value").unwrap_or_default().to_owned();
        let nets = ecad_schematic::Nets::new(design);
        let all = design.components(&nets, ecad_schematic::Audience::PartsList);
        let ends = |net: &str| all.iter().flat_map(|c| &c.terminals).filter(|t| t.net == net).count();
        let ours = all.iter().find(|c| c.reference == reference).ok_or(Unknown::Missing)?;
        let alone: Vec<&str> =
            ours.terminals.iter().filter(|t| ends(&t.net) < 2).map(|t| t.number.as_str()).collect();
        let footprint = field("Footprint").unwrap_or_default();
        let known = self.named(&value, footprint).filter(|_| value.len() > 3);
        let known = known.or_else(|| self.named(&symbol.lib_id, footprint));
        let library = symbol.lib_id.split_once(':').map_or("", |(l, _)| l);
        let known = known.filter(|(l, _, i)| !is_plain(&l.name, &i.reference));
        let info = match known {
            Some((_, _, info)) => info.clone(),
            None if is_plain(library, &drawn.reference) => return Err(Unknown::Plain),
            None => SymbolInfo {
                name: value.clone(),
                description: drawn.description.clone(),
                keywords: drawn.keywords.clone(),
                reference: drawn.reference.clone(),
                ..SymbolInfo::default()
            },
        };
        let package = footprint.to_owned();
        if package.is_empty() {
            return Err(Unknown::NoPackage);
        }
        let id = known.map_or(symbol.lib_id.clone(), |(l, n, _)| format!("{}:{n}", l.name));
        let legs = legs(drawn, &|number| alone.contains(&number));
        Ok(Original { name: value, id, package, info, legs })
    }

    /// What can stand in, the best first.
    pub fn find(&self, part: &Original) -> Result<Vec<StandIn>, Unknown> {
        let library = part.id.split_once(':').map_or("", |(l, _)| l);
        if is_plain(library, &part.info.reference) {
            return Err(Unknown::Plain);
        }
        if part.package.is_empty() {
            return Err(Unknown::NoPackage);
        }
        let nature = Nature::of(&part.id, &part.info);
        if !nature.is_known() {
            return Err(Unknown::NoWords);
        }
        if nature.does("unknown voltage") || nature.does("unknown size") {
            return Err(Unknown::NoFigure);
        }
        let own = facts(&format!("{} {}", part.name, part.info.name));
        let family = |i: &SymbolInfo| i.based_on.clone().unwrap_or(i.name.clone());
        let ours = family(&part.info);
        let names = [letters(&part.name), letters(&part.info.name)];
        let look = |(l, name, info): &(usize, String, SymbolInfo)| -> Option<StandIn> {
            let l = &self.libraries.symbols[*l];
            // Drawings without a number, such as `Q_NMOS_GSD`, can't be bought.
            let is_wrong = is_plain(&l.name, &info.reference)
                || info.name.starts_with("Q_")
                || !info.name.contains(|c: char| c.is_ascii_digit())
                || names.contains(&letters(&info.name))
                || info.pins.abs_diff(part.legs.len()) > 6
                || info.description.to_lowercase().contains("obsolete");
            // Logic comes in all usual packages, and its symbols name only some.
            let is_logic = nature.logic.is_some() && info.footprint.is_empty() && info.pins == part.info.pins;
            let is_named = fits_package(info, &part.package);
            if is_wrong || !is_named && !is_logic {
                return None;
            }
            let id = format!("{}:{name}", l.name);
            let theirs = Nature::of(&id, info);
            let is_family = l.name == library && family(info) == ours;
            let number = |n: &Nature| n.logic.as_ref().map(|l| l.0.clone());
            // The number says it all.
            let is_job = number(&theirs) == number(&nature)
                && (nature.logic.is_some()
                    || theirs.jobs.iter().all(|j| nature.does(j)) && nature.jobs.iter().all(|j| theirs.does(j)));
            if !is_job {
                return None;
            }
            // A processor of another family runs no program of this one.
            if (l.name.starts_with("MCU") || nature.does("processor")) && !is_family {
                return None;
            }
            let (mut notes, share) = compare(&nature, &theirs)?;
            if let (Some(a), Some(b)) = (own, facts(&info.name)) {
                notes.extend(compare_facts(a, b)?);
            }
            if !is_named {
                notes.push(Note::Other("look whether it comes in this package".to_owned()));
            }
            let symbol = l.symbol(name).ok()?;
            let (symbol, _) = read_lib_symbol(&symbol.doc)?;
            let legs = legs(&symbol, &|_| false);
            let is_fit = legs.len() == part.legs.len()
                && part.legs.iter().all(|(n, a)| legs.get(n).is_some_and(|b| fits(a, b, is_family)));
            is_fit.then(|| StandIn {
                id,
                name: info.name.clone(),
                description: info.description.clone(),
                datasheet: info.datasheet.clone(),
                is_family,
                notes,
                share,
            })
        };
        let mut all: Vec<StandIn> = self.all.par_iter().filter_map(look).collect();
        let less = |s: &StandIn| s.notes.iter().filter(|n| matches!(n, Note::Less(_))).count();
        let alike = |s: &StandIn| {
            let (a, b) = (letters(&s.name), &names[1]);
            a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count()
        };
        all.sort_by(|a, b| {
            let key = |s: &StandIn| (less(s), s.notes.len(), std::cmp::Reverse(alike(s)), !s.is_family);
            let by_share = || b.share.total_cmp(&a.share);
            less(a).cmp(&less(b)).then_with(by_share).then_with(|| key(a).cmp(&key(b))).then_with(|| a.name.cmp(&b.name))
        });
        // The same part can be in two libraries.
        let mut seen = std::collections::HashSet::new();
        all.retain(|s| seen.insert(letters(&s.name)));
        Ok(all)
    }
}

impl Original {
    /// What only the data sheets tell, and matters for a part of this kind.
    pub fn to_compare(&self) -> &'static str {
        let nature = Nature::of(&self.id, &self.info);
        let all = [
            ("MOSFET", "the gate voltage it needs, and its resistance when on"),
            ("NPN", "its gain, and how it bears heat"),
            ("PNP", "its gain, and how it bears heat"),
            ("Zener", "its tolerance and power"),
            ("Schottky", "the voltage it loses, its leakage and how fast it is"),
            ("rectifier", "the voltage it loses, its leakage and how fast it is"),
            ("switching diode", "the voltage it loses, its leakage and how fast it is"),
            ("protection", "its clamping voltage and capacitance"),
            ("reference", "its tolerance"),
            ("linear regulator", "the voltage it loses, and the capacitors it needs"),
            ("step down", "its coil, capacitors and compensation"),
            ("step up", "its coil, capacitors and compensation"),
            ("operational amplifier", "its supply, and how near its inputs and outputs come to it"),
            ("comparator", "its supply and kind of output"),
            ("CAN", "its supply and the voltage of its logic pins"),
            ("RS-485", "its supply and speed"),
            ("flash", "its commands and speed"),
            ("processor", "its memory, and whether your program must be built again"),
        ];
        let known = all.iter().find(|(job, _)| nature.does(job)).map(|a| a.1);
        known.unwrap_or("its supply, limits and timing")
    }

    /// Looks for another package than the usual one of the library.
    pub fn in_package(self, package: &str) -> Original {
        Original { package: package.to_owned(), ..self }
    }
}

fn fits_package(info: &SymbolInfo, package: &str) -> bool {
    if !info.footprint.is_empty() {
        return is_same_package(package, &info.footprint);
    }
    let name = package.split_once(':').map_or(package, |(_, n)| n);
    info.footprint_filters.iter().any(|f| is_like(f.split_once(':').map_or(f, |(_, n)| n), name))
}

/// Whether a name follows a pattern with `*` and `?`.
fn is_like(pattern: &str, name: &str) -> bool {
    fn at(p: &[u8], n: &[u8]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some((b'*', rest)) => (0..=n.len()).any(|i| at(rest, &n[i..])),
            Some((b'?', rest)) => !n.is_empty() && at(rest, &n[1..]),
            Some((c, rest)) => n.first().is_some_and(|d| d.eq_ignore_ascii_case(c)) && at(rest, &n[1..]),
        }
    }
    at(pattern.as_bytes(), name.as_bytes())
}
