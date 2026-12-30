//! What is printed where people plug in, press or measure: "+" and "-" at a battery, "GND", "TX" and "RX"
//! at a header, "RESET" at a button. A new board has only names such as J3 there, and a battery the wrong
//! way round destroys it.
//!
//! The words come from the schematic: the nets at the pins and the value of the part. Where these say
//! nothing, nothing is printed, as a guess is worse than no label.

mod check;
mod place;

pub use check::{Stray, half_marked, straighten, strays};
pub use place::{Printed, print};

use crate::labels::letters;
use crate::loose::Loose;
use ecad_board::{Board, Footprint, Layer, NetId};
use ecad_geom::{MM, Nm, Rect, pt};
use ecad_roles::{Kind, NetKind, Part, Roles, is_voltage, own_name};
use ecad_sexpr::NodeId;
use std::collections::{HashMap, HashSet};

/// What belongs at one part.
#[derive(Clone, Debug, PartialEq)]
pub struct Sign {
    pub part: NodeId,
    /// A word for each of these pads.
    pub pins: Vec<(NodeId, String)>,
    /// A word for the whole part, such as "BAT" or "RESET".
    pub title: Option<String>,
    /// Two pins that must not be mixed up, and the words say which is plus.
    pub is_polar: bool,
}

/// The longest word at a pin and at a part.
const LONGEST: [usize; 2] = [12, 12];
/// Pins nearer to each other have no room for a word each.
const PITCH: f64 = 1.9 * MM as f64;
/// How much room words at pins take outside the courtyard of their part.
const HIGH: Nm = 800_000;
/// The same for the word of a lamp or button. With less, it is as near to the next lamp and could be its word.
const HIGH_AT_LAMPS: Nm = 1_500_000;
/// How wide a letter of it is.
const LETTER: Nm = 800_000;
/// Parts with more pins have a sheet of paper that tells what they are.
const MANY: usize = 40;

// Words in the names of libraries and values, in capitals.
/// Nobody has to know a pin of these, as only one plug fits, and everybody knows which.
const KNOWN: [&str; 19] = [
    "USB", "HDMI", "RJ45", "RJ11", "RJ12", "MICROSD", "MICRO_SD", "SD_CARD", "SDCARD", "SIM_CARD", "PCIE", "PCI_E", "M.2", "NGFF", "DIMM",
    "SFP", "CARD_EDGE", "DISPLAYPORT", "MODULE_PLUG",
];
/// These have one signal, or a plug that sorts its pins. Only a word for the whole helps there.
const WHOLE: [&str; 17] = [
    "COAX", "SMA", "SMB", "BNC", "U.FL", "UFL", "MMCX", "MCX", "ANTENNA", "JACK", "DSUB", "D-SUB", "FPC", "FFC", "XLR", "BARREL", "DIN",
];
/// A value that begins so is what a library calls the part.
const NAMELESS: [&str; 30] = [
    "CONN", "JST", "MOLEX", "SCREW", "TERMINAL", "BARREL", "HEADER", "PIN", "PINHEADER", "PINSOCKET", "TESTPOINT", "TP", "SW", "PUSH", "JUMPER",
    "PHOENIX", "HIROSE", "SAMTEC", "TYCO", "BUTTON", "SWITCH", "SPST", "SPDT", "LED", "HDR", "KEY",
    "HARTING", "HARWIN", "PICOBLADE", "WURTH",
];
/// Say nothing in a title.
const SORTS: [&str; 21] = [
    "PAD", "PADS", "CONNECTOR", "CONN", "SOCKET", "PLUG", "HEADER", "TERMINAL", "JACK", "BNC", "SMA", "SMB", "UFL", "MMCX", "MCX", "XLR", "BUTTON",
    "SWITCH", "THE", "TO", "BANANA",
];
const BATTERIES: [&str; 13] = ["BAT", "BATT", "BATTERY", "VBAT", "VBATT", "LIPO", "LI-ION", "LIION", "LI-PO", "LIFEPO4", "18650", "CR2032", "NIMH"];
/// Things that supply a board.
const SOURCES: [&str; 14] = ["SOLAR", "PANEL", "POWER", "PWR", "SUPPLY", "DC", "VIN", "PSU", "ADAPTER", "CHARGER", "MAINS", "INPUT", "FAN", "PUMP"];
/// Say nothing at a pin.
const FILLERS: [&str; 11] = ["PAD", "PADS", "RAW", "CONN", "PIN", "EXT", "NET", "LED", "BTN", "BUTTON", "KEY"];
/// A voltage beside one of these is that of a signal.
const SIGNALS: [&str; 14] = ["TACH", "PWM", "SIG", "SIGNAL", "DATA", "CLK", "RX", "TX", "RXD", "TXD", "LOGIC", "FLAG", "SDA", "SCL"];
const RESETS: [&str; 14] = ["RESET", "RST", "NRST", "RSTN", "RESETN", "NRESET", "RUN", "MCLR", "CHIP_PU", "EN", "AGAIN", "RST_N", "RESET_N", "SRST"];
const BOOTS: [&str; 8] = ["BOOT", "BOOT0", "BOOTSEL", "IO0", "GPIO0", "IO9", "GPIO9", "BOOT_N"];

fn is_in(all: &[&str], word: &str) -> bool {
    all.contains(&word)
}

fn has(text: &str, all: &[&str]) -> bool {
    all.iter().any(|w| text.contains(w))
}

/// The parts of a name between spaces and lines.
fn split(name: &str) -> Vec<&str> {
    name.split(['_', ' ']).filter(|w| !w.is_empty()).collect()
}

/// Bars over signals that are low when they are on, as KiCad writes them.
fn plain(name: &str) -> String {
    name.replace("~{", "").replace(['{', '}', '~'], "")
}

/// Whether it says how many rows and pins there are, such as "1x05".
fn has_rows(word: &str) -> bool {
    word.as_bytes().windows(3).any(|w| w[0].is_ascii_digit() && w[1] == b'X' && w[2].is_ascii_digit())
}

/// What a value says to people, such as "SOLAR 5V" for "SOLAR 5V 1W". Nothing for order numbers and
/// names of symbols.
fn title_of(value: &str) -> Option<String> {
    let value = value.trim().to_uppercase().replace('_', " ");
    let words: Vec<&str> = value.split_whitespace().collect();
    if words.iter().any(|w| is_in(&BATTERIES, w)) {
        return Some("BAT".into());
    }
    let begins = words.first()?.trim_end_matches(|c: char| c.is_ascii_digit());
    if NAMELESS.iter().any(|n| begins == *n || (n.len() > 3 && begins.starts_with(n))) || words.iter().any(|w| has_rows(w)) {
        return None;
    }
    let is_word = |w: &str| {
        let letters = w.trim_end_matches(|c: char| c.is_ascii_digit());
        let plain = (2..=9).contains(&letters.len()) && letters.bytes().all(|b| b.is_ascii_uppercase());
        // "OUT6" and "CH1" are names of sockets, "PCM12" and "NEMA17" are parts.
        (plain && (w.len() == letters.len() || (w.len() == letters.len() + 1 && letters.len() <= 4))) || is_voltage(w) || is_in(&["I2C", "I2C1", "I2C2", "1WIRE"], w)
    };
    // "10k NTC" and "2.5A FUSE": how much comes first.
    let is_number = |w: &str| w.bytes().all(|b| b.is_ascii_digit());
    let words = words.into_iter().skip_while(|w| w.starts_with(|c: char| c.is_ascii_digit()) && !is_voltage(w) && !is_number(w));
    let mut words: Vec<&str> = words.enumerate().take_while(|(i, w)| is_word(w) || (*i == 0 && is_number(w))).map(|w| w.1).filter(|w| !is_in(&SORTS, w)).collect();
    while words.iter().map(|w| w.len() + 1).sum::<usize>() > LONGEST[1] + 1 {
        words.pop();
    }
    words.iter().any(|w| !is_number(w)).then(|| words.join(" "))
}

/// What is known about the net at a pin.
#[derive(Clone, Debug)]
struct Wire {
    kind: NetKind,
    /// In capitals, and nothing if nobody gave it a name.
    name: String,
}

struct Reader<'a> {
    board: &'a Board,
    roles: &'a Roles,
}

impl Reader<'_> {
    fn own(&self, net: NetId) -> Option<Wire> {
        let name = own_name(self.board.nets.get(net.0 as usize)?).map(|n| plain(&n)).filter(|n| !n.is_empty())?;
        Some(Wire { kind: self.roles.nets[net.0 as usize].kind, name })
    }

    /// The net at a pin, or if it has no name of its own, what is behind a fuse, a diode or a resistor or
    /// what the chip there calls it.
    fn wire(&self, part: usize, net: NetId) -> Option<Wire> {
        if net == NetId::NONE {
            return None;
        }
        self.own(net).or_else(|| {
            let pads = &self.roles.nets[net.0 as usize].pads;
            let others = || pads.iter().filter(|p| p.part as usize != part).map(|p| (&self.roles.parts[p.part as usize], p.pad as usize));
            let mut chips = others().filter(|(p, _)| p.kind.is_chip()).map(|(p, pad)| {
                plain(&p.pads[pad].function).split(['/', '_']).next().unwrap_or("").to_uppercase()
            });
            let mut series = others().filter(|(p, _)| p.pads.len() == 2 && matches!(p.kind, Kind::Resistor | Kind::Ferrite | Kind::Fuse | Kind::Diode | Kind::Inductor));
            let behind = |(p, pad): (&Part, usize)| self.own(p.pads[1 - pad].net).filter(|w| w.kind != NetKind::Ground);
            let named = chips.find(|n| n.starts_with(|c: char| c.is_ascii_alphabetic())).map(|name| Wire { kind: self.roles.nets[net.0 as usize].kind, name });
            let mut far = series.by_ref().filter_map(behind);
            // A pin such as VIN says less than the name of the supply before it.
            far.next().filter(|w| w.kind == NetKind::Supply || named.is_none()).or(named)
        })
    }

    /// The voltage in the name of a supply, or another word for it.
    fn supply(&self, wire: &Wire) -> String {
        // "U1_VBAT" is a name that was made from a pin.
        let is_part = |w: &str| self.board.footprints.iter().any(|f| f.reference() == w);
        let own = wire.name.split_once('_').filter(|(part, rest)| is_part(part) && !rest.is_empty());
        let name = own.map_or(wire.name.as_str(), |o| o.1);
        let words = split(name);
        let volts = words.iter().find(|w| is_voltage(w)).filter(|_| !words.iter().any(|w| is_in(&SIGNALS, w)));
        volts.map_or(name, |v| v).to_owned()
    }
}

/// Whether a net is the minus of something, by its name.
fn is_minus(w: &Wire) -> bool {
    w.kind == NetKind::Ground || w.name.ends_with('-') || ["_N", "NEG", "MINUS"].iter().any(|e| w.name.ends_with(e))
}

fn is_plus(w: &Wire) -> bool {
    w.kind != NetKind::Ground && (w.kind == NetKind::Supply || w.name.ends_with('+') || ["_P", "POS", "PLUS"].iter().any(|e| w.name.ends_with(e)))
}

/// Words for pins of one part, without what they have in common.
fn pin_words(wires: &[Option<Wire>], reader: &Reader) -> Vec<Option<String>> {
    let is_signal = |w: &&Wire| w.kind == NetKind::Signal || split(&w.name).iter().any(|p| is_in(&SIGNALS, p));
    let mut names: Vec<&str> = wires.iter().flatten().filter(is_signal).map(|w| w.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let lists: Vec<Vec<&str>> = names.iter().map(|n| split(n)).collect();
    let mut common = 0;
    while lists.len() > 1 && lists.iter().all(|l| l.len() > common + 1 && l[common] == lists[0][common]) {
        common += 1;
    }
    let has_minus = wires.iter().flatten().any(|w| w.kind == NetKind::Supply && w.name.starts_with('-'));
    let word = |w: &Wire| -> Option<String> {
        if w.kind == NetKind::Ground {
            return Some(if w.name.len() <= 5 && w.name.contains("GND") { w.name.clone() } else { "GND".into() });
        }
        if !is_signal(&w) {
            let word = reader.supply(w);
            return Some(if has_minus { word } else { word.trim_start_matches('+').to_owned() });
        }
        let all = split(&w.name);
        let mut own: Vec<&str> = all[common.min(all.len() - 1)..].to_vec();
        let is_way = |w: &&str| is_in(&["IN", "OUT", "SW", "EXT"], w);
        if let ([volts], true) = (&own.iter().copied().filter(|w| !is_way(w)).collect::<Vec<_>>()[..], own.len() > 1)
            && is_voltage(volts)
        {
            return Some((*volts).to_owned());
        }
        if own.iter().any(|w| !is_in(&FILLERS, w)) {
            own.retain(|w| !is_in(&FILLERS, w));
        }
        while own.len() > 1 && own.join("_").len() > LONGEST[0] {
            own.remove(0);
        }
        let word = own.join("_");
        // Only a number is not a name: "COIL1" for "LOAD_COIL_1".
        let is_number = word.bytes().all(|b| b.is_ascii_digit());
        Some(if is_number && common > 0 { format!("{}{word}", all[common - 1]) } else { word })
    };
    let is_good = |w: &String| (1..=LONGEST[0]).contains(&w.len()) && !w.bytes().all(|b| b.is_ascii_digit());
    let mut out: Vec<Option<String>> = wires.iter().map(|w| w.as_ref().and_then(word).filter(is_good)).collect();
    // The usual short words, if there is only one such line: "TX" for "U0TXD".
    for (word, short) in [("TXD", "TX"), ("RXD", "RX")] {
        let is_one = |w: &&mut Option<String>| w.as_ref().is_some_and(|w| w.trim_end_matches(|c: char| c.is_ascii_digit()).trim_start_matches(['U', '0']) == word);
        let mut found: Vec<&mut Option<String>> = out.iter_mut().filter(is_one).collect();
        if let [one] = &mut found[..] {
            **one = Some(short.to_owned());
        }
    }
    out
}

/// Whether the pins stand far enough apart to give each a word.
fn is_wide(f: &Footprint, pads: &[usize]) -> bool {
    let at = |i: &usize| f.pads[*i].position;
    pads.iter().enumerate().all(|(n, a)| pads[..n].iter().all(|b| at(a).distance(at(b)) >= PITCH))
}

/// What a button does, in the word that people look for.
fn button(name: &str) -> String {
    let all = split(name).into_iter().filter(|w| !is_in(&FILLERS, w)).collect::<Vec<_>>().join("_");
    match all.as_str() {
        w if is_in(&RESETS, w) => "RESET".into(),
        w if is_in(&BOOTS, w) => "BOOT".into(),
        _ => all,
    }
}

fn sign(board: &Board, reader: &Reader, i: usize) -> Option<Sign> {
    let (f, part) = (&board.footprints[i], &reader.roles.parts[i]);
    let library = f.lib_id.to_uppercase();
    let nets = |i: &usize| f.pads[*i].net;
    let used: Vec<usize> = (0..f.pads.len()).filter(|i| nets(i) != NetId::NONE && !f.pads[*i].number.is_empty()).collect();
    let mut different: Vec<NetId> = used.iter().map(nets).collect();
    different.sort_unstable();
    different.dedup();
    let wires: Vec<Option<Wire>> = different.iter().map(|&n| reader.wire(i, n)).collect();
    let short = |w: String| Some(w).filter(|w| (2..=LONGEST[1]).contains(&w.len()) && !w.bytes().all(|b| b.is_ascii_digit()));
    let from_value = title_of(f.value());
    let signal = || {
        let mut all = wires.iter().flatten().filter(|w| w.kind != NetKind::Ground);
        all.next().filter(|_| all.next().is_none())
    };
    let mut out = Sign { part: f.node, pins: Vec::new(), title: None, is_polar: false };
    match part.kind {
        Kind::Switch => {
            let is_power = different.len() >= 2 && wires.iter().flatten().filter(|w| w.kind == NetKind::Supply).count() >= 2;
            let named = || signal().filter(|w| w.kind == NetKind::Signal).map(|w| button(&w.name));
            // What it is called says more than its pin, unless that is an order number.
            out.title = from_value.map(|v| button(&v)).or_else(named).or_else(|| is_power.then(|| "POWER".to_owned())).and_then(short);
        }
        Kind::Led if f.pads.len() == 2 => {
            let words = pin_words(&wires, reader);
            // Not every supply is known as one, and every lamp has it.
            let is_supply = |w: &Wire| w.kind == NetKind::Supply || is_voltage(w.name.trim_start_matches('+'));
            let of = |supply: bool| wires.iter().zip(&words).find(|(w, _)| w.as_ref().is_some_and(|w| w.kind != NetKind::Ground && is_supply(w) == supply)).and_then(|(_, w)| w.clone());
            out.title = of(false).or_else(|| of(true)).and_then(short).filter(|w| w != "K" && w != "A");
        }
        Kind::TestPoint if letters(f.reference()) == Some("TP") => {
            out.title = pin_words(&wires, reader).pop().flatten().and_then(short);
        }
        Kind::Connector | Kind::Battery => {
            if has(&library, &KNOWN) {
                return None;
            }
            // One signal in a ring of ground is a cable for radio, whatever it is called.
            let grounds = used.iter().filter(|i| reader.roles.nets[nets(i).0 as usize].kind == NetKind::Ground).count();
            let is_whole = has(&library, &WHOLE) || (different.len() == 2 && grounds + 1 == used.len() && used.len() > 3);
            let is_battery = part.kind == Kind::Battery || from_value.as_deref() == Some("BAT")
                || wires.iter().flatten().any(|w| split(&w.name).iter().any(|p| is_in(&BATTERIES, p.trim_matches(['+', '-']))));
            if let ([Some(a), Some(b)], false) = (&wires[..], is_whole) {
                // Which one is plus. A name can say so, or that something is a source of power.
                let is_source = is_battery || from_value.iter().flat_map(|t| t.split(' ')).chain(split(&a.name)).chain(split(&b.name)).any(|w| is_in(&SOURCES, w));
                let is_first = |a: &Wire, b: &Wire| is_minus(b) && !is_minus(a) && (is_plus(a) || is_source);
                let plus = if is_first(a, b) { Some((a, different[0])) } else if is_first(b, a) { Some((b, different[1])) } else { None };
                // The name may be that of another net, behind a fuse. The pin is the one that counts.
                if let Some((plus, at_plus)) = plus {
                    out.is_polar = true;
                    // One word per pin, also where a holder has several pads for it.
                    out.pins = different.iter().filter_map(|n| {
                        let pad = used.iter().find(|i| nets(i) == *n)?;
                        Some((f.pads[*pad].node, if *n == at_plus { "+" } else { "-" }.to_owned()))
                    }).collect();
                    let stem = plus.name.trim_end_matches('+').to_owned();
                    let stem = split(&stem).into_iter().filter(|w| !is_in(&["IN", "P", "POS", "PLUS", "CONN"], w)).collect::<Vec<_>>().join(" ");
                    let named = if plus.kind == NetKind::Supply { reader.supply(plus).trim_start_matches('+').to_owned() } else { stem };
                    out.title = if is_battery { Some("BAT".into()) } else { from_value.clone().or(short(named)) };
                }
            }
            let is_row = !is_whole && used.len() <= MANY && used.len() >= 2 && different.len() >= 2 && is_wide(f, &used);
            if !out.is_polar && is_row {
                let words = pin_words(&wires, reader);
                let word = |i: &usize| words[different.binary_search(&nets(i)).ok()?].clone();
                out.pins = used.iter().filter_map(|i| Some((f.pads[*i].node, word(i)?))).collect();
                // Only "GND" three times helps nobody, and a word at one of several pins neither.
                let words: HashSet<&str> = out.pins.iter().map(|p| p.1.as_str()).collect();
                if words.len() < 2 || 2 * out.pins.len() < used.len() {
                    out.pins.clear();
                }
            }
            if !out.is_polar {
                let named = || signal().filter(|_| is_whole || out.pins.is_empty()).map(|w| match w.kind {
                    NetKind::Supply => reader.supply(w).trim_start_matches('+').to_owned(),
                    _ => split(&w.name).join(" "),
                });
                out.title = from_value.or_else(|| named().and_then(short));
            }
        }
        _ => return None,
    }
    if out.title.as_deref() == Some(f.reference()) || out.pins.iter().any(|p| Some(&p.1) == out.title.as_ref()) {
        out.title = None;
    }
    (out.title.is_some() || !out.pins.is_empty()).then_some(out)
}

/// Where the pins stand that get a word each, in the coordinates of the footprints. Only for parts whose pins are
/// all in one line.
pub(crate) fn rows(board: &Board, roles: &Roles) -> HashMap<NodeId, Rect> {
    let mut out = HashMap::new();
    for s in signs(board, roles).iter().filter(|s| s.pins.len() > 1) {
        let Some(f) = board.footprints.iter().find(|f| f.node == s.part) else { continue };
        let pads = f.pads.iter().filter(|p| s.pins.iter().any(|w| w.0 == p.node));
        let row = Rect::of(pads.map(|p| f.transform.invert(p.position)));
        if row.size().0.min(row.size().1) < i64::from(MM) / 2 {
            out.insert(f.node, row);
        }
    }
    out
}

/// How long the words at lamps and buttons are, that need room beside them.
pub(crate) fn lamps(board: &Board, roles: &Roles) -> HashMap<NodeId, Nm> {
    let is_lamp: HashSet<NodeId> = board.footprints.iter().zip(&roles.parts).filter(|(_, r)| matches!(r.kind, Kind::Led | Kind::Switch)).map(|(f, _)| f.node).collect();
    let all = signs(board, roles).into_iter().filter(|s| is_lamp.contains(&s.part) && s.pins.is_empty());
    all.filter_map(|s| Some((s.part, s.title?.chars().count() as Nm * LETTER + LETTER))).collect()
}

/// The room for the word of a lamp or button, along its long side.
pub(crate) fn lamp_room(long: Nm, yard: &Rect) -> Rect {
    let (w, h) = yard.size();
    let half = |of: i64| (of.max(i64::from(long)) / 2) as Nm;
    let at = pt(yard.min.x / 2 + yard.max.x / 2, yard.min.y / 2 + yard.max.y / 2);
    match w >= h {
        true => Rect { min: pt(at.x - half(w), yard.min.y - HIGH_AT_LAMPS), max: pt(at.x + half(w), yard.min.y) },
        false => Rect { min: pt(yard.max.x, at.y - half(h)), max: pt(yard.max.x + HIGH_AT_LAMPS, at.y + half(h)) },
    }
}

/// The room for such words beside a part, on the side that does not look off the board.
pub(crate) fn room(row: &Rect, yard: &Rect, front: Option<u8>) -> Rect {
    let row = row.grown(MM);
    let is_level = row.size().0 >= row.size().1;
    match (is_level, front) {
        (true, Some(3)) => Rect { min: pt(row.min.x, yard.min.y - HIGH), max: pt(row.max.x, yard.min.y) },
        (true, _) => Rect { min: pt(row.min.x, yard.max.y), max: pt(row.max.x, yard.max.y + HIGH) },
        (false, Some(0)) => Rect { min: pt(yard.min.x - HIGH, row.min.y), max: pt(yard.min.x, row.max.y) },
        (false, _) => Rect { min: pt(yard.max.x, row.min.y), max: pt(yard.max.x + HIGH, row.max.y) },
    }
}

/// Whether people connect, press or measure something there. Stitching vias count as test points elsewhere.
pub(crate) fn is_for_people(f: &Footprint, kind: Kind) -> bool {
    match kind {
        Kind::Connector | Kind::Battery | Kind::Switch | Kind::Jumper => true,
        Kind::TestPoint => letters(f.reference()) == Some("TP") || f.lib_id.to_uppercase().contains("TESTPOINT"),
        _ => false,
    }
}

/// Whether the footprint itself has words printed, besides numbers of pins.
fn has_words(f: &Footprint) -> bool {
    let printed = f.texts.iter().filter(|t| t.visible && [Layer::F_SILK, Layer::B_SILK].contains(&t.layer));
    let mut words = printed.filter(|t| t.field.is_none() && !t.text.contains("${")).map(|t| t.text.trim());
    words.any(|w| w != f.reference() && w.bytes().any(|b| !b.is_ascii_digit()))
}

/// The parts that something is printed about on the board itself.
pub fn labelled(board: &Board) -> HashSet<NodeId> {
    Loose::new(board, &HashSet::new()).labelled().collect()
}

/// What is missing at the parts that people connect, press or measure at. Where something is printed
/// already, somebody thought about it, so nothing is added.
pub fn signs(board: &Board, roles: &Roles) -> Vec<Sign> {
    let reader = Reader { board, roles };
    let labelled = labelled(board);
    let all = board.footprints.iter().enumerate().filter(|(_, f)| !labelled.contains(&f.node) && !has_words(f));
    let mut out: Vec<Sign> = all.filter_map(|(i, _)| sign(board, &reader, i)).collect();
    check::without_marked(board, &mut out);
    tell_apart(board, &mut out);
    // The part may print its own value, such as "USB5", and once is enough.
    let says = |s: &Sign| {
        let own = board.footprints.iter().find(|f| f.node == s.part).into_iter().flat_map(crate::labels::names_of);
        s.title.as_ref().is_some_and(|t| own.map(|n| n.text.trim()).any(|n| n.eq_ignore_ascii_case(t)))
    };
    out.iter_mut().filter(|s| says(s)).for_each(|s| s.title = None);
    out.retain(|s| s.title.is_some() || !s.pins.is_empty());
    out
}

/// A page that is used several times gives all its sockets one value, such as "CH1". The name of the page in
/// use says which one it is. Without that, a number that is on several parts is wrong on most of them.
fn tell_apart(board: &Board, signs: &mut [Sign]) {
    let is_numbered = |t: &String| t.ends_with(|c: char| c.is_ascii_digit()) && !is_voltage(t);
    let mut same: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, s) in signs.iter().enumerate() {
        if let Some(title) = s.title.clone().filter(is_numbered) {
            same.entry(title).or_default().push(i);
        }
    }
    for (title, all) in same.into_iter().filter(|(_, all)| all.len() > 1) {
        let letters = |t: &str| t.trim_end_matches(|c: char| c.is_ascii_digit()).to_owned();
        let pages: Vec<Option<String>> = all.iter().map(|&i| page_of(board, signs[i].part).filter(|p| letters(p) == letters(&title) && *p != letters(p))).collect();
        let is_clear = pages.iter().flatten().collect::<HashSet<_>>().len() == all.len();
        for (&i, page) in all.iter().zip(pages) {
            signs[i].title = page.filter(|_| is_clear);
        }
    }
}

/// The name of the page that a part is on, as in "CH2" for `/CH2/`, in capitals.
fn page_of(board: &Board, part: NodeId) -> Option<String> {
    let doc = &board.doc;
    let name = doc.args(part).find(|&a| doc.head(a) == Some("sheetname")).and_then(|a| doc.arg(a, 0))?;
    let name = doc.text(name);
    name.trim_end_matches('/').rsplit('/').next().filter(|n| !n.is_empty()).map(str::to_uppercase)
}
