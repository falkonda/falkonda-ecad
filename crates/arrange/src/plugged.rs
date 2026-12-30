//! Ready boards that plug into rows of pins, such as an ESP32 on two long headers. The rows are parts of
//! their own, so nothing but this tells that they have to keep their distance, and that what stands between
//! them lies under the board that is plugged in.
//!
//! Such rows are known by their names (`U1A` and `U1B`), by what they are said to hold, by the field
//! [`FIELD`], or because they lie on the board as the rows of a module do. How far apart they have to be is
//! taken from the field, from what is known of the module, or from the board as it is. If nothing says it,
//! a usual distance is taken, and the board says that it is a guess until somebody settles it.

use crate::problem::pad_box;
use ecad_board::{Board, Footprint, Layer, NetId, PadKind};
use ecad_geom::{Angle, MM, Nm, Pt, Rect, pt};
use ecad_roles::{Kind, Roles};
use ecad_sexpr::NodeId;
use ecad_shape::closed::board_area;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::str::FromStr;

/// The field of a symbol or footprint that says how far apart the rows are, such as "25.4 mm from U1A".
pub const FIELD: &str = "Rows apart";

/// What the field says.
#[derive(Clone, PartialEq, Debug)]
pub struct Apart {
    /// From the middle of one row to that of the other, in millimetres.
    pub mm: f64,
    /// The other row, if it is named.
    pub from: Option<String>,
    /// Nobody said it: it is what most such modules have.
    pub is_guess: bool,
}

impl FromStr for Apart {
    type Err = String;

    fn from_str(text: &str) -> Result<Apart, String> {
        let lower = text.to_uppercase().replace([',', ';', '(', ')'], " ");
        let mut words = lower.split_whitespace();
        let bad = || format!("\"{text}\" says no distance; write it as 25.4 from U1A");
        let first = words.next().ok_or_else(bad)?;
        let mm = first.trim_end_matches("MM").parse::<f64>().ok().filter(|n| (2.0..=300.0).contains(n)).ok_or_else(bad)?;
        let (mut from, mut is_guess) = (None, false);
        while let Some(word) = words.next() {
            match word {
                "FROM" => from = Some(words.next().ok_or_else(bad)?.to_owned()),
                "GUESS" => is_guess = true,
                "MM" | "A" | "AN" | "THE" => {}
                _ => return Err(bad()),
            }
        }
        Ok(Apart { mm, from, is_guess })
    }
}

impl fmt::Display for Apart {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} mm", self.mm)?;
        if let Some(from) = &self.from {
            write!(f, " from {from}")?;
        }
        if self.is_guess { f.write_str(", a guess") } else { Ok(()) }
    }
}

/// Says in the field that nothing is plugged into a row of pins together with others.
pub const ALONE: &str = "alone";

/// What the field of a footprint says, if it has one.
pub fn apart(f: &Footprint) -> Option<Result<Apart, String>> {
    f.field(FIELD).filter(|t| !t.trim().is_empty() && !is_alone(f)).map(str::parse)
}

fn is_alone(f: &Footprint) -> bool {
    f.field(FIELD).is_some_and(|t| t.trim().eq_ignore_ascii_case(ALONE))
}

/// Modules whose rows are always so many millimetres apart, by what is in their names, without anything
/// between the letters and digits. The distances are those of KiCad's footprints, and for the DevKitC that
/// of its maker's drawing. Boards called only "ESP32" are sold with 22.86 and 25.4 mm.
const KNOWN: [(&[&str], f64); 8] = [
    (&["ESP32DEVKITC"], 25.4),
    (&["ESP32C3DEVKITM"], 22.86),
    (&["ARDUINONANO", "NANOV3"], 15.24),
    (&["RASPBERRYPIPICO", "RPIPICO", "PIPICO"], 17.78),
    (&["FEATHER"], 20.32),
    (&["XIAO"], 15.24),
    (&["D1MINI", "WEMOSC3MINI", "LOLINC3MINI"], 22.86),
    (&["MAPLEMINI"], 15.24),
];
/// What such a module is called, and how far apart its rows are most often.
const USUAL: [(&str, f64); 17] = [
    ("ESP32", 25.4), ("ESP8266", 22.86), ("NODEMCU", 22.86), ("BLUEPILL", 15.24), ("PROMINI", 15.24), ("PROMICRO", 15.24),
    ("TEENSY", 15.24), ("PICO", 17.78), ("NANO", 15.24), ("DEVKIT", 22.86), ("WEMOS", 22.86), ("LOLIN", 22.86),
    ("STM32", 15.24), ("ARDUINO", 15.24), ("NUCLEO", 15.24), ("DEVBOARD", 22.86), ("MODULE", 22.86),
];
const MOST_USUAL: f64 = 22.86;

/// The pins of the usual ESP32 boards from the end with the antenna on, seen from above with the antenna at
/// the top: the left row and the right one. All sizes of them have the same order.
const ESP32: [&[&str]; 2] = [
    &["EN", "VP", "VN", "34", "35", "32", "33", "25", "26", "27", "14", "12", "13"],
    &["23", "22", "TX", "RX", "21", "19", "18", "5", "17", "16", "4", "2", "15"],
];
/// So many of these pins have to be in a row to know which one it is.
const ENOUGH: usize = 4;

/// Rows of fewer pins hold no module by themselves.
const LEAST_PINS: usize = 4;
/// Without a name that says it, rows need at least so many pins and are so far apart, in millimetres.
const SEEN_PINS: usize = 7;
const SEEN_APART: (f64, f64) = (10.0, 60.0);
/// Rows of modules are a multiple of this apart, and all but nobody's stand closer than the second number.
const STEP: f64 = 1.27;
const CLOSEST: f64 = 5.0;
/// A pin goes into its socket if it is this near to its middle, in millimetres.
const GOES_IN: f64 = 0.3;
/// The board that is plugged in is longer than its rows and a little wider, in millimetres.
const LONGER: Nm = 4 * MM;
const WIDER: Nm = 3 * MM / 2;
/// So much room is under a module in usual sockets, in millimetres.
const UNDER: f64 = 8.5;

/// Pins in a line, or in two lines side by side, in the footprint's own directions.
#[derive(Clone, Debug)]
struct Row {
    /// The place of the first pin and of the last one, in the middle between two lines.
    ends: [Pt; 2],
    /// From one pin to the next, in millimetres.
    pitch: f64,
    count: usize,
    /// The number of the first pin, if the pins have numbers.
    first: Option<u32>,
    /// What the pins are called, from the first one on, such as "23" for IO23.
    names: Vec<String>,
}

const fn quarter(turn: u8) -> Angle {
    Angle(90.0 * turn as f64)
}

fn mm(v: Nm) -> f64 {
    f64::from(v) / f64::from(MM)
}

fn nm(mm: f64) -> Nm {
    (mm * f64::from(MM)).round() as Nm
}

/// `IO23`, `GPIO23`, `D23` and `23` are the same pin.
fn plain(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name).to_uppercase();
    let bare = ["GPIO", "SENSOR_", "IO", "D", "P"].iter().find_map(|p| name.strip_prefix(p)).unwrap_or(&name);
    let bare = bare.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
    match bare {
        "TX0" | "TXD0" | "TXD" => "TX".into(),
        "RX0" | "RXD0" | "RXD" => "RX".into(),
        "RX2" => "16".into(),
        "TX2" => "17".into(),
        _ => bare.to_owned(),
    }
}

fn row(board: &Board, roles: &Roles, i: usize) -> Option<Row> {
    let f = &board.footprints[i];
    let copper = f.pads.iter().zip(&roles.parts[i].pads).filter(|(p, _)| p.kind != PadKind::Mechanical && !p.number.is_empty());
    let pads: Vec<(Pt, &ecad_roles::Pad, NetId)> = copper.map(|(p, r)| (f.transform.invert(p.position), r, p.net)).collect();
    let all = Rect::of(pads.iter().map(|p| p.0));
    let library = f.lib_id.to_uppercase();
    // Resistors and chips come in rows of pins too.
    let is_socket = roles.parts[i].kind == Kind::Connector || ["HEADER", "SOCKET", "CONN", "STRIP"].iter().any(|w| library.contains(w));
    if pads.len() < LEAST_PINS || !is_socket || library.contains("HORIZONTAL") {
        return None;
    }
    let (w, h) = all.size();
    let is_level = w > h;
    let along = |p: Pt| if is_level { p.x } else { p.y };
    let mut places: Vec<Nm> = pads.iter().map(|p| along(p.0)).collect();
    places.sort_unstable();
    places.dedup_by(|a, b| (*a - *b).abs() < MM / 10);
    let long = places[places.len() - 1] - places[0];
    let pitch = mm(long) / (places.len() - 1).max(1) as f64;
    let is_even = places.windows(2).all(|p| (mm(p[1] - p[0]) - pitch).abs() < 0.05);
    let across = mm(w.min(h) as Nm);
    let is_double = across > 0.1;
    let is_row = is_even && (1.0..3.0).contains(&pitch) && across < pitch * 1.6 && pads.len() == places.len() * if is_double { 2 } else { 1 };
    if !is_row || places.len() < LEAST_PINS {
        return None;
    }
    let number = |p: &ecad_roles::Pad| p.number.parse::<u32>().ok();
    // Pins with names only are in the order of the file.
    let first = pads.iter().min_by_key(|(_, p, _)| number(p).unwrap_or(u32::MAX))?;
    let middle = crate::state::middle(&all);
    let end = |v: Nm| if is_level { pt(v, middle.y) } else { pt(middle.x, v) };
    let (low, high) = (places[0], places[places.len() - 1]);
    let is_forward = (along(first.0) - low).abs() < (along(first.0) - high).abs();
    let ends = if is_forward { [end(low), end(high)] } else { [end(high), end(low)] };
    let text = |p: &ecad_roles::Pad, net: NetId| {
        // Headers call their pins only Pin_1 and so on.
        let is_name = !p.function.is_empty() && !p.function.starts_with("Pin_") && p.function != p.number;
        if is_name { p.function.clone() } else { board.nets.get(net.0 as usize).cloned().unwrap_or_default() }
    };
    let mut names: Vec<(Nm, String)> = pads.iter().map(|(at, p, net)| ((along(*at) - along(ends[0])).abs(), plain(&text(p, *net)))).collect();
    names.sort();
    Some(Row { ends, pitch, count: places.len(), first: first.1.number.parse().ok(), names: names.into_iter().map(|n| n.1).collect() })
}

impl Row {
    /// From the first pin to the last one, as a step of one.
    fn way(&self) -> Pt {
        let by = self.ends[1] - self.ends[0];
        pt(by.x.signum(), by.y.signum())
    }

    /// In another frame.
    fn moved(&self, by: Pt, turn: u8) -> [Pt; 2] {
        self.ends.map(|p| p.rotated(quarter(turn)) + by)
    }

    /// Which row of a known board it is, the left one or the right one, and whether its first pin is at the top.
    fn on(&self, known: &[&[&str]; 2]) -> Option<(usize, bool)> {
        let ranks = |side: usize| {
            let rank = |(i, n): (usize, &String)| Some((i as f64, known[side].iter().position(|k| k == n)? as f64));
            self.names.iter().enumerate().filter_map(rank).collect::<Vec<_>>()
        };
        let all = [ranks(0), ranks(1)];
        let side = usize::from(all[1].len() > all[0].len());
        let (own, other) = (&all[side], &all[1 - side]);
        if own.len() < ENOUGH || other.len() * 2 > own.len() {
            return None;
        }
        let mean = |k: fn(&(f64, f64)) -> f64| own.iter().map(k).sum::<f64>() / own.len() as f64;
        let (x, y) = (mean(|p| p.0), mean(|p| p.1));
        let slope: f64 = own.iter().map(|p| (p.0 - x) * (p.1 - y)).sum();
        let spread = |k: &dyn Fn(&(f64, f64)) -> f64| own.iter().map(|p| k(p).powi(2)).sum::<f64>().sqrt();
        // The order has to be right too, or it is quite another board.
        (slope.abs() > 0.9 * spread(&|p| p.0 - x) * spread(&|p| p.1 - y)).then_some((side, slope > 0.0))
    }
}

/// How a row lies against another one, in the frame of that one's footprint.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lie {
    pub by: Pt,
    /// In quarter turns counterclockwise.
    pub turn: u8,
}

/// How two rows lie on a board.
#[derive(Clone, Copy, Debug)]
struct Seen {
    lie: Lie,
    is_parallel: bool,
    /// Between their middle lines, and how far the pins of one are from being level with those of the other,
    /// in millimetres.
    apart: f64,
    off: f64,
    /// How much of the shorter one lies beside the other, from 0 to 1.
    beside: f64,
}

impl Seen {
    fn of(a: (&Footprint, &Row), b: (&Footprint, &Row)) -> Option<Seen> {
        if a.0.side != b.0.side {
            return None;
        }
        let turn = (b.0.transform.rotate.0 - a.0.transform.rotate.0).rem_euclid(360.0) / 90.0;
        let is_straight = (turn - turn.round()).abs() < 0.002;
        let turn = turn.round() as u8 % 4;
        let by = a.0.transform.invert(b.0.transform.translate);
        let (own, other) = (a.1.ends, b.1.moved(by, turn));
        let is_level = a.1.way().y == 0;
        let split = |p: Pt| if is_level { (mm(p.x), mm(p.y)) } else { (mm(p.y), mm(p.x)) };
        let is_parallel = is_straight && b.1.way().rotated(quarter(turn)).x.abs() == a.1.way().x.abs();
        let (own, other) = (own.map(split), other.map(split));
        let span = |e: [(f64, f64); 2]| (e[0].0.min(e[1].0), e[0].0.max(e[1].0));
        let (s, t) = (span(own), span(other));
        let steps = (t.0 - s.0) / a.1.pitch;
        let common = (s.1.min(t.1) - s.0.max(t.0)) / (s.1 - s.0).min(t.1 - t.0);
        Some(Seen {
            lie: Lie { by, turn },
            is_parallel,
            apart: (other[0].1 - own[0].1).abs(),
            off: (steps - steps.round()).abs() * a.1.pitch,
            beside: common.max(0.0),
        })
    }

    /// Whether one board can be plugged into both.
    fn fits(&self) -> bool {
        let is_step = (self.apart / STEP - (self.apart / STEP).round()).abs() * STEP < 0.16;
        let is_beside = self.beside >= 0.5 && self.apart > CLOSEST;
        // Such as the two headers behind each other at an edge of an Arduino.
        let is_behind = self.beside == 0.0 && self.apart < 0.16;
        self.is_parallel && (is_beside && self.off < 0.16 && is_step || is_behind)
    }
}

/// Where the distance is from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Known {
    /// A person said it.
    Said,
    /// All modules of this kind have it.
    Kind,
    /// The rows are as they were on the board.
    Board,
    /// Most such modules have it.
    Guess,
}

/// Rows that hold one module.
#[derive(Clone, Debug)]
pub struct Plugged {
    /// Places in [`Board::footprints`]. The first one leads.
    pub rows: Vec<usize>,
    /// How the others have to lie against the first one.
    pub lies: Vec<Lie>,
    pub known: Known,
    /// How far apart two rows have to be, in millimetres.
    pub apart: Option<f64>,
    /// Around the pins of all rows, in the frame of the first one's footprint, and whether the rows run from left
    /// to right in it.
    pub between: Rect,
    pub is_level: bool,
    /// Names say that something is plugged in there, and not only how the rows lie.
    pub is_sure: bool,
    /// Whether what is under it has to be low.
    pub covers: bool,
    /// The rows are on the board as they have to be.
    pub is_there: bool,
}

impl Plugged {
    /// Around the board that is plugged in, about.
    pub fn over(&self) -> Rect {
        let (x, y) = if self.is_level { (LONGER, WIDER) } else { (WIDER, LONGER) };
        Rect { min: self.between.min - pt(x, y), max: self.between.max + pt(x, y) }
    }

    /// Parts that cannot stay where they are: the rows if no module fits into them, and what is under it that
    /// people have to reach. The kinds are those of [`is_flat`].
    pub(crate) fn in_the_way(&self, board: &Board, roles: &Roles) -> Vec<usize> {
        let is_flat = |i: &usize| is_flat(&board.footprints[*i], roles.parts[*i].kind);
        if self.is_there {
            return under(board, self).filter(|i| self.covers && !is_flat(i)).collect();
        }
        // What stands between them now would be in the way again.
        let all = &board.footprints;
        let around = self.rows.iter().map(|&i| pads(&all[i])).fold(Rect::EMPTY, Rect::union);
        let is_near = self.apart.is_some_and(|mm| around.size().0.min(around.size().1) < i64::from(nm(2.0 * mm)));
        let is_between = |i: &usize| {
            let own = pads(&all[*i]);
            is_near && !own.is_empty() && around.contains(crate::state::middle(&own)) && all[*i].side == all[self.rows[0]].side
        };
        let between = (0..all.len()).filter(|i| !self.rows.contains(i) && is_between(i) && !is_flat(i));
        self.rows.iter().copied().chain(between).collect()
    }
}

/// The name without what tells one row from the other, and that: `U1` and `B` for `U1B`.
fn split(reference: &str) -> Option<(String, String)> {
    let name = reference.to_uppercase();
    let is_gap = |c: char| matches!(c, '-' | '_' | '.' | ' ' | '/');
    let end = |rest: &str, side: &str| {
        let stem = rest.trim_end_matches(is_gap);
        (stem.chars().any(|c| c.is_ascii_alphabetic())).then(|| (stem.to_owned(), side.to_owned()))
    };
    if let Some((rest, side)) = ["LEFT", "RIGHT"].iter().find_map(|s| Some((name.strip_suffix(s)?, *s))) {
        return end(rest, side);
    }
    let last = name.chars().last()?;
    let rest = &name[..name.len() - last.len_utf8()];
    let before = rest.chars().last()?;
    let is_side = match last {
        'A'..='H' | 'L' | 'R' => before.is_ascii_digit() || is_gap(before),
        '1'..='4' => is_gap(before),
        _ => false,
    };
    if is_side { end(rest, &last.to_string()) } else { None }
}

/// All that a part is called, as letters and digits alone.
fn called(f: &Footprint) -> String {
    let words = [f.value(), f.lib_id.rsplit(':').next().unwrap_or(""), f.field("Description").unwrap_or("")];
    let bare = |w: &str| w.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase();
    words.map(bare).join(" ")
}

/// What a module is called without the side that a row is on.
fn module_of(f: &Footprint) -> Option<String> {
    let value = f.value().to_uppercase();
    if ["BLADE", "FIT", "LOCK", "MATE", "MOLEX", "JST", "CLASP"].iter().any(|w| value.contains(w)) {
        return None;
    }
    let is_module = |w: &str| {
        let bare: String = w.chars().filter(char::is_ascii_alphanumeric).collect();
        KNOWN.iter().flat_map(|k| k.0).chain(USUAL.iter().map(|u| &u.0)).any(|k| bare.contains(k))
    };
    if !is_module(&value) {
        return None;
    }
    let words = value.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    let sides = ["LEFT", "RIGHT", "L", "R", "A", "B", "1", "2", "TOP", "BOTTOM", "ROW", "SIDE", "PINS", "HEADER", "SOCKET"];
    Some(words.filter(|w| !sides.contains(w)).collect::<Vec<_>>().join(" "))
}

/// The letters of plugs for cables, of which two with nearly the same name may well stand apart.
fn is_plug(stem: &str) -> bool {
    let letters: String = stem.chars().take_while(char::is_ascii_alphabetic).collect();
    ["J", "P", "CN", "CON", "CONN", "X", "JP", "H", "HDR", "K", "TB", "SV", "PL", "SK"].contains(&letters.as_str())
}

/// Whether both rows have the same nets in the same order, as two equal plugs do.
fn is_alike(a: &Footprint, b: &Footprint) -> bool {
    let nets = |f: &Footprint| f.pads.iter().map(|p| (p.number.clone(), p.net)).filter(|p| p.1 != NetId::NONE).collect::<HashMap<_, _>>();
    let (a, b) = (nets(a), nets(b));
    let same = a.iter().filter(|(n, net)| b.get(*n) == Some(*net)).count();
    same * 2 > a.len().min(b.len())
}

/// What may lie under a module that sits in sockets: flat parts that nobody has to reach or to see. `kind` is
/// what the part is.
pub(crate) fn is_flat(f: &Footprint, kind: Kind) -> bool {
    use Kind::*;
    let is_for_people = matches!(kind, Connector | Switch | Battery | Led | TestPoint | Relay | Transformer | Shield | MountingHole | Jumper);
    let name = f.lib_id.to_uppercase();
    let is_tall = ["ELEC", "TANTAL", "RADIAL"].iter().any(|w| name.contains(w));
    !is_for_people && !is_tall && f.pads.iter().all(|p| p.kind != PadKind::ThroughHole)
}

/// Around the pads of a part, as they are on the board.
fn pads(f: &Footprint) -> Rect {
    let of = |p| pad_box(f, Angle::ZERO, p);
    let own = f.pads.iter().map(of).fold(Rect::EMPTY, Rect::union);
    let corners = [own.min, pt(own.max.x, own.min.y), own.max, pt(own.min.x, own.max.y)];
    if own.is_empty() { own } else { Rect::of(corners.map(|p| f.transform.apply(p))) }
}

/// Parts under the module, on its side of the board.
fn under<'a>(board: &'a Board, found: &'a Plugged) -> impl Iterator<Item = usize> + 'a {
    let lead = &board.footprints[found.rows[0]];
    let r = found.between.grown(-MM / 2);
    let area = Rect::of([r.min, pt(r.max.x, r.min.y), r.max, pt(r.min.x, r.max.y)].map(|p| lead.transform.apply(p)));
    let is_there = move |i: &usize| {
        let f = &board.footprints[*i];
        let own = pads(f);
        let middle = crate::state::middle(&own);
        f.side == lead.side && !found.rows.contains(i) && !own.is_empty() && area.contains(middle)
    };
    (0..board.footprints.len()).filter(is_there)
}

struct Finder<'a> {
    board: &'a Board,
    roles: &'a Roles,
    rows: BTreeMap<usize, Row>,
    /// Nobody gave the parts a place yet.
    is_heap: bool,
}

/// What names say about some rows.
struct Group {
    rows: Vec<usize>,
    is_sure: bool,
}

impl Finder<'_> {
    fn seen(&self, a: usize, b: usize) -> Option<Seen> {
        let f = |i: usize| (&self.board.footprints[i], &self.rows[&i]);
        Seen::of(f(a), f(b))
    }

    /// Rows that belong together by what they are called.
    fn by_name(&self) -> Vec<Group> {
        let parts = &self.board.footprints;
        let mut out: Vec<Group> = Vec::new();
        let mut left: Vec<usize> = self.rows.keys().copied().collect();
        // What a field names comes first.
        for &i in self.rows.keys() {
            let Some(Ok(Apart { from: Some(from), .. })) = apart(&parts[i]) else { continue };
            let other = self.rows.keys().copied().find(|&j| j != i && parts[j].reference().eq_ignore_ascii_case(&from));
            let Some(j) = other.filter(|j| left.contains(j) && left.contains(&i)) else { continue };
            left.retain(|k| *k != i && *k != j);
            out.push(Group { rows: vec![j, i], is_sure: true });
        }
        let mut stems: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
        for &i in &left {
            if let Some((stem, side)) = split(parts[i].reference()) {
                stems.entry(stem).or_default().push((side, i));
            }
        }
        // Copies of a circuit give all of their parts such letters.
        let is_row = |i: &usize| self.rows.contains_key(i);
        let lettered = (0..parts.len()).filter(|i| !is_row(i) && split(parts[*i].reference()).is_some()).count();
        for (stem, mut all) in stems {
            all.sort();
            all.dedup_by(|a, b| a.0 == b.0);
            if all.len() < 2 || all.len() > 4 || lettered >= 2 * all.len() {
                continue;
            }
            let rows: Vec<usize> = all.into_iter().map(|a| a.1).collect();
            let says = rows.iter().any(|&i| module_of(&parts[i]).is_some());
            left.retain(|i| !rows.contains(i));
            out.push(Group { rows, is_sure: says || !is_plug(&stem) });
        }
        let mut modules: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
        for &i in &left {
            // Plugs for cables have such names as well, such as PicoBlade and Nano-Fit.
            let row = &self.rows[&i];
            let is_long = row.count >= SEEN_PINS && row.pitch > 1.9;
            if let Some(name) = module_of(&parts[i]).filter(|_| is_long) {
                modules.entry((crate::unit::sheet(self.board, &parts[i]), name)).or_default().push(i);
            }
        }
        for mut rows in modules.into_values().filter(|r| r.len() == 2) {
            // The one on the left goes by that name.
            let is_right = |i: &usize| parts[*i].value().to_uppercase().contains("RIGHT");
            rows.sort_by_key(|i| (is_right(i), parts[*i].reference().to_owned()));
            left.retain(|i| !rows.contains(i));
            out.push(Group { rows, is_sure: true });
        }
        // Whatever they are called, the pins of such a board are on them.
        let sides = |side: usize| {
            let is_it = move |i: &&usize| self.rows[*i].on(&ESP32).is_some_and(|o| o.0 == side);
            left.iter().filter(is_it).copied().collect::<Vec<_>>()
        };
        if let ([a], [b]) = (&*sides(0), &*sides(1))
            && self.rows[a].count == self.rows[b].count
        {
            out.push(Group { rows: vec![*a, *b], is_sure: true });
        }
        out
    }

    /// Rows that lie as those of a module do, though nothing else says it.
    fn by_sight(&self, taken: &[Group]) -> Vec<Group> {
        if self.is_heap {
            return Vec::new();
        }
        let parts = &self.board.footprints;
        let is_free = |i: &usize| self.rows[i].count >= SEEN_PINS && taken.iter().all(|g| !g.rows.contains(i));
        let left: Vec<usize> = self.rows.keys().copied().filter(is_free).collect();
        let mut pairs: Vec<(Nm, usize, usize)> = Vec::new();
        for (k, &i) in left.iter().enumerate() {
            for &j in &left[k + 1..] {
                let (a, b) = (&self.rows[&i], &self.rows[&j]);
                let Some(seen) = self.seen(i, j).filter(Seen::fits) else { continue };
                let is_apart = seen.apart > SEEN_APART.0 && seen.apart < SEEN_APART.1;
                let is_level = seen.off < 0.02 && seen.beside > 0.99 && a.count == b.count && (a.pitch - b.pitch).abs() < 0.01;
                if is_apart && is_level && !is_alike(&parts[i], &parts[j]) {
                    pairs.push((nm(seen.apart), i, j));
                }
            }
        }
        pairs.sort_unstable();
        let mut out: Vec<Group> = Vec::new();
        for (_, i, j) in pairs {
            if out.iter().all(|g| !g.rows.contains(&i) && !g.rows.contains(&j)) {
                out.push(Group { rows: vec![i, j], is_sure: false });
            }
        }
        out
    }

    /// The distance that the names of a module stand for, and whether all of that name have it.
    fn usual(&self, rows: &[usize]) -> (f64, bool) {
        let names = rows.iter().map(|&i| called(&self.board.footprints[i])).collect::<Vec<_>>().join(" ");
        let known = KNOWN.iter().find(|k| k.0.iter().any(|w| names.contains(w))).map(|k| (k.1, true));
        let usual = || USUAL.iter().find(|u| names.contains(u.0)).map(|u| u.1);
        let is_esp = || rows.iter().all(|i| self.rows[i].on(&ESP32).is_some());
        known.unwrap_or_else(|| (usual().unwrap_or(if is_esp() { USUAL[0].1 } else { MOST_USUAL }), false))
    }

    /// How the second row lies if the pins of both are where modules have them.
    fn lie(&self, a: usize, b: usize, apart: f64) -> Option<Lie> {
        let (one, two) = (&self.rows[&a], &self.rows[&b]);
        let is_on_back = self.board.footprints[a].side == Layer::B_CU;
        // By the pins of a board that we know, or else the first row is on the left and begins at the top. The
        // second one does so too, unless its numbers go on from the first one, as they do around a chip.
        let goes_on = two.first.is_some_and(|n| n as usize == one.count + 1);
        let known = one.on(&ESP32).zip(two.on(&ESP32)).filter(|(a, b)| a.0 != b.0);
        let (is_left, ways) = match known {
            Some((a, b)) => (a.0 == 0, [a.1, b.1]),
            None => (true, [true, !goes_on]),
        };
        let down = |row: &Row, is_down: bool| if is_down { row.way() } else { -row.way() };
        let top = |ends: [Pt; 2], is_down: bool| ends[usize::from(!is_down)];
        let own = down(one, ways[0]);
        let right = if is_left != is_on_back { pt(own.y, -own.x) } else { pt(-own.y, own.x) };
        let turn = (0..4).find(|&t| down(two, ways[1]).rotated(quarter(t)) == own)?;
        let far = nm(apart);
        let to = top(one.ends, ways[0]) + pt(right.x * far, right.y * far);
        Some(Lie { by: to - top(two.moved(pt(0, 0), turn), ways[1]), turn })
    }

    /// The distance that somebody said, or that all modules of this kind have.
    fn wants(&self, rows: &[usize], said: Option<&Apart>) -> Option<f64> {
        let known = || Some(self.usual(rows)).filter(|u| u.1 && rows.len() == 2).map(|u| u.0);
        said.filter(|s| !s.is_guess).map(|s| s.mm).or_else(known).or(said.map(|s| s.mm))
    }

    /// Whether the pins of a board that we know stand the wrong way round, though the distance is right.
    fn is_mirrored(&self, rows: &[usize], seen: &[Seen]) -> bool {
        let ([a, b], [s]) = (rows, seen) else { return false };
        let is_known = [a, b].iter().all(|i| self.rows[i].on(&ESP32).is_some());
        is_known && self.lie(*a, *b, s.apart).is_some_and(|l| l.turn != s.lie.turn || l.by.distance(s.lie.by) > f64::from(nm(GOES_IN)))
    }

    /// From the middle of the last row straight to the line of the first one, on the board.
    fn line(&self, rows: &[usize]) -> Option<[Pt; 2]> {
        let ends = |i: usize| self.rows[&i].ends.map(|p| self.board.footprints[i].transform.apply(p));
        let ([a, b], [c, d]) = (ends(rows[0]), ends(*rows.last()?));
        let middle = pt(((i64::from(c.x) + i64::from(d.x)) / 2) as Nm, ((i64::from(c.y) + i64::from(d.y)) / 2) as Nm);
        let (dx, dy) = (f64::from(b.x) - f64::from(a.x), f64::from(b.y) - f64::from(a.y));
        let (px, py) = (f64::from(middle.x) - f64::from(a.x), f64::from(middle.y) - f64::from(a.y));
        let t = (px * dx + py * dy) / (dx * dx + dy * dy).max(1.0);
        Some([middle, pt(a.x + (t * dx) as Nm, a.y + (t * dy) as Nm)])
    }

    fn settle(&self, group: Group) -> Option<Plugged> {
        let Group { rows, is_sure } = group;
        let parts = &self.board.footprints;
        let said = rows.iter().find_map(|&i| apart(&parts[i]).and_then(Result::ok));
        let seen: Option<Vec<Seen>> = rows[1..].iter().map(|&j| self.seen(rows[0], j).filter(|s| !self.is_heap && s.fits())).collect();
        let wants = self.wants(&rows, said.as_ref());
        let is_right = |seen: &[Seen]| wants.is_none_or(|mm| seen.iter().all(|r| (r.apart - mm).abs() < GOES_IN)) && !self.is_mirrored(&rows, seen);
        let is_there = seen.as_ref().is_some_and(|s| is_right(s));
        let (lies, known, apart) = match (seen, rows[..].len()) {
            (Some(seen), n) if is_right(&seen) => {
                let known = match &said {
                    Some(s) if s.is_guess => Known::Guess,
                    Some(_) => Known::Said,
                    None => Known::Board,
                };
                let apart = (n == 2).then(|| seen[0].apart);
                (seen.iter().map(|s| s.lie).collect(), known, apart)
            }
            (_, 2) => {
                let (usual, is_known) = self.usual(&rows);
                let (apart, known) = match &said {
                    Some(s) if !s.is_guess => (s.mm, Known::Said),
                    // What we know now counts more than what was guessed once.
                    _ if is_known => (usual, Known::Kind),
                    Some(s) => (s.mm, Known::Guess),
                    None => (usual, Known::Guess),
                };
                (vec![self.lie(rows[0], rows[1], apart)?], known, Some(apart))
            }
            _ => return None,
        };
        let mut between = Rect::of(self.rows[&rows[0]].ends);
        for (j, lie) in rows[1..].iter().zip(&lies) {
            between = between.union(Rect::of(self.rows[j].moved(lie.by, lie.turn)));
        }
        let is_level = self.rows[&rows[0]].way().y == 0;
        let mut found = Plugged { rows, lies, known, apart, between, is_level, is_sure, covers: is_sure, is_there };
        if !is_sure {
            // As long as nobody put something else there, it is kept free.
            let is_free = under(self.board, &found).all(|i| is_flat(&parts[i], self.roles.parts[i].kind));
            found.covers = is_free;
        }
        Some(found)
    }
}

impl<'a> Finder<'a> {
    fn new(board: &'a Board, roles: &'a Roles) -> Finder<'a> {
        let all = (0..board.footprints.len()).filter(|&i| !is_alone(&board.footprints[i]));
        let rows = all.filter_map(|i| Some((i, row(board, roles, i)?))).collect();
        Finder { board, roles, rows, is_heap: crate::frame::heaped(board).into_iter().any(|h| h) || is_beside(board) }
    }
}

/// Whether the parts stand beside the board that was drawn for them.
fn is_beside(board: &Board) -> bool {
    let closed = board_area(board, 50_000);
    if !closed.is_good || closed.area.is_empty() {
        return false;
    }
    let is_off = |f: &&Footprint| !f.pads.is_empty() && !closed.area.contains(crate::state::middle(&pads(f)));
    board.footprints.iter().filter(is_off).count() * 2 > board.footprints.len()
}

/// The modules that are plugged into rows of pins, by the names of the rows and by how they lie.
pub fn plugged(board: &Board, roles: &Roles) -> Vec<Plugged> {
    let finder = Finder::new(board, roles);
    if finder.rows.len() < 2 {
        return Vec::new();
    }
    let mut groups = finder.by_name();
    groups.extend(finder.by_sight(&groups));
    groups.into_iter().filter_map(|g| finder.settle(g)).collect()
}

/// What each guess has to be written down as, so that the finished board asks for it.
pub(crate) fn guesses(board: &Board, found: &[Plugged]) -> Vec<(NodeId, String)> {
    let guessed = found.iter().filter(|p| p.known == Known::Guess && p.is_sure);
    guessed.filter_map(|p| {
        let from = Some(board.footprints[p.rows[0]].reference().to_owned());
        let text = Apart { mm: p.apart?, from, is_guess: true }.to_string();
        let f = &board.footprints[p.rows[1]];
        (f.field(FIELD) != Some(text.as_str())).then_some((f.node, text))
    }).collect()
}

/// Names one after the other: "U1A and U1B".
fn list(names: &[&str]) -> String {
    match names {
        [all @ .., last] if !all.is_empty() => format!("{} and {last}", all.join(", ")),
        _ => names.concat(),
    }
}

/// Why a module cannot be plugged in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Misfit {
    /// Its rows are not where its pins are.
    Rows,
    /// Nobody said how far apart they have to be.
    Guess,
    /// Something is under it that is too tall there, or that people have to reach.
    Under,
}

/// Something that keeps a module from being plugged in.
#[derive(Clone, Debug)]
pub struct Fault {
    pub why: Misfit,
    /// The part that it is said of, and in words.
    pub node: NodeId,
    pub text: String,
    /// What was measured or is to be measured: from the middle of one row of pins to that of the other.
    pub line: Option<[Pt; 2]>,
}

/// What keeps a module from being plugged in on a finished board: rows that do not stand where its pins are,
/// and parts under it that are too tall or that somebody has to reach.
pub fn misfits(board: &Board) -> Vec<Fault> {
    let mut out = Vec::new();
    for f in &board.footprints {
        if let Some(Err(e)) = apart(f) {
            out.push(Fault { why: Misfit::Rows, node: f.node, text: format!("The field {FIELD} of {} cannot be read: {e}", f.reference()), line: None });
        }
    }
    let roles = Roles::of(board);
    let finder = Finder::new(board, &roles);
    if finder.rows.len() < 2 || finder.is_heap {
        return out;
    }
    let mut heights = None;
    for group in finder.by_name().into_iter().filter(|g| g.is_sure) {
        let names: Vec<&str> = group.rows.iter().map(|&i| board.footprints[i].reference()).collect();
        let rows = list(&names);
        let node = board.footprints[group.rows[group.rows.len() - 1]].node;
        let said = group.rows.iter().find_map(|&i| apart(&board.footprints[i]).and_then(Result::ok));
        let seen: Vec<Option<Seen>> = group.rows[1..].iter().map(|&j| finder.seen(group.rows[0], j)).collect();
        let line = finder.line(&group.rows);
        let mut tell = |why: Misfit, text: String| out.push(Fault { why, node, text, line });
        let is_guess = said.as_ref().is_some_and(|s| s.is_guess);
        let wants = finder.wants(&group.rows, said.as_ref());
        let needs = wants.map_or(String::new(), |mm| format!(", with {}{mm} mm between its rows", if is_guess { "about " } else { "" }));
        let says_sides = seen.iter().any(Option::is_none);
        let fault = seen.iter().flatten().find_map(|s| {
            let is_far = wants.filter(|_| group.rows.len() == 2).is_some_and(|mm| (mm - s.apart).abs() >= GOES_IN);
            if !s.is_parallel {
                Some("they do not lie the same way".to_owned())
            } else if s.fits() && !is_far {
                let words = "one of them stands the wrong way round or on the wrong side of the other";
                finder.is_mirrored(&group.rows, &[*s]).then(|| words.to_owned())
            } else if s.beside < 0.5 || s.off >= 0.16 {
                Some(format!("they are {:.1} mm apart and not level with each other", s.apart))
            } else {
                Some(format!("they are {:.1} mm apart", s.apart))
            }
        });
        if says_sides {
            tell(Misfit::Rows, format!("{rows} hold one module{needs}, but they are on different sides of the board"));
            continue;
        }
        if let Some(fault) = fault {
            tell(Misfit::Rows, format!("{rows} hold one module{needs}, which does not fit there: {fault}"));
            continue;
        }
        if let Some(s) = said.filter(|s| s.is_guess && wants == Some(s.mm)) {
            tell(Misfit::Guess, format!(
                "{} mm between {rows} is a guess. Measure it on the module, from the middle of one row of pins to that of the other",
                s.mm
            ));
        }
        let Some(found) = finder.settle(group) else { continue };
        let heights = heights.get_or_insert_with(|| ecad_space::heights(board));
        for i in under(board, &found) {
            let f = &board.footprints[i];
            // Somebody wants it there.
            if f.locked || crate::wish::wish(f).is_some_and(|w| w.is_ok_and(|w| w.spot.is_some())) {
                continue;
            }
            let name = f.reference();
            let kind = roles.parts[i].kind;
            if matches!(kind, Kind::Connector | Kind::Switch | Kind::Battery) {
                out.push(Fault { why: Misfit::Under, node: f.node, text: format!("{name} is under the module on {rows}, where nobody can reach it"), line: None });
            } else if heights[i].mm > UNDER {
                let about = if heights[i].is_guess { "about " } else { "" };
                out.push(Fault { why: Misfit::Under, node: f.node, text: format!("{name} is under the module on {rows} and {about}{:.1} mm tall, but usual sockets leave only {UNDER} mm there", heights[i].mm), line: None });
            }
        }
    }
    out
}

