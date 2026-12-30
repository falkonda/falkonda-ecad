//! ODB++Design: a folder of text files for each layer, the nets and the parts, packed into one.
//! Written from the specification that Siemens publishes, version 8.1.
//!
//! Lengths are millimetres, sizes of symbols micrometres, and turns go clockwise.

use crate::design::{
    Design, P2, Part, Run, degrees, dielectrics, facts, flat, is_fitted, length, lines, middle, mm, number,
};
use ecad_board::{Layer, PadKind, ViaKind};
use ecad_fab::gerber::seen::{Object, Path, Purpose, Shape, Step, What};
use ecad_fab::{DrillTool, Job};
use ecad_geom::{Nm, Pt};
use ecad_poly::{PolySet, Polygon};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

const STEP: &str = "pcb";
const TOP: &str = "comp_+_top";
const BOTTOM: &str = "comp_+_bot";
/// The net of everything that is on none.
const NO_NET: &str = "$NONE$";
/// The radius by which readers know a pad without a hole.
const NO_HOLE: &str = "0.002";

/// A file by its place in the folder.
pub type Files = Vec<(String, String)>;

/// For names of layers, steps and symbols: small letters, digits and a few signs.
fn legal(name: &str, taken: &mut HashSet<String>) -> String {
    // So short that every path fits into the old form of an archive.
    const LONGEST: usize = 28;
    let sign = |c: char| match c.to_ascii_lowercase() {
        c @ ('a'..='z' | '0'..='9' | '-' | '_' | '.' | '+') => c,
        _ => '_',
    };
    let clean: String = name.trim().chars().map(sign).take(LONGEST).collect();
    let clean = clean.trim_start_matches(['.', '-', '+']).trim_end_matches('.');
    let clean = if clean.is_empty() { "_" } else { clean };
    free(clean, taken)
}

fn free(name: &str, taken: &mut HashSet<String>) -> String {
    let mut out = name.to_owned();
    let mut n = 1;
    while !taken.insert(out.clone()) {
        n += 1;
        out = format!("{name}_{n}");
    }
    out
}

/// For names of nets, parts and pins: one word of plain letters.
fn word(text: &str) -> String {
    let sign = |c: char| if c.is_ascii_graphic() && c != ';' { c } else { '_' };
    let out: String = text.trim().chars().map(sign).collect();
    if out.is_empty() { "_".to_owned() } else { out }
}

/// For the value of a field, between quotes.
fn quoted(text: &str) -> String {
    let sign = |c: char| match c {
        '\'' => '"',
        'µ' | 'μ' => 'u',
        c if c == ' ' || c.is_ascii_graphic() => c,
        _ => '_',
    };
    // Longer lines may be cut off.
    text.chars().map(sign).take(1000).collect()
}

fn micron(v: Nm) -> String {
    number(f64::from(v) / 1e3)
}

fn clockwise(turn: f64) -> String {
    degrees(-turn)
}

/// Twice the area, positive if it goes counter-clockwise.
fn area(points: &[P2]) -> f64 {
    let next = points.iter().cycle().skip(1);
    points.iter().zip(next).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum()
}

/// One closed line of an area: islands go clockwise and holes the other way.
fn ring(out: &mut String, points: &[P2], is_hole: bool) {
    if points.len() < 3 {
        return;
    }
    let mut points = points.to_vec();
    if (area(&points) > 0.0) != is_hole {
        points.reverse();
    }
    let line = |out: &mut String, what: &str, p: &P2, more: &str| {
        let _ = writeln!(out, "{what} {} {}{more}", number(p[0]), number(p[1]));
    };
    line(out, "OB", &points[0], if is_hole { " H" } else { " I" });
    for p in points[1..].iter().chain([&points[0]]) {
        line(out, "OS", p, "");
    }
    out.push_str("OE\n");
}

fn polygon(out: &mut String, p: &Polygon) {
    let points = |r: &[Pt]| r.iter().map(|p| flat(*p)).collect::<Vec<_>>();
    ring(out, &points(&p.outline), false);
    p.holes.iter().for_each(|h| ring(out, &points(h), true));
}

/// One closed line with arcs in it.
fn curved(out: &mut String, path: &Path) {
    // Where each step starts and what it is.
    let mut steps: Vec<(Pt, Step)> = Vec::new();
    let mut from = path.start;
    for s in &path.steps {
        steps.push((from, *s));
        from = s.to;
    }
    if from != path.start {
        steps.push((from, Step { to: path.start, arc: None }));
    }
    let corners = steps.iter().flat_map(|(from, s)| {
        let bulge = s.arc.map(|(center, clockwise)| halfway(*from, s.to, center, clockwise));
        [Some(flat(*from)), bulge].into_iter().flatten()
    });
    if area(&corners.collect::<Vec<_>>()) > 0.0 {
        steps.reverse();
        for (from, s) in &mut steps {
            std::mem::swap(from, &mut s.to);
            s.arc = s.arc.map(|(center, clockwise)| (center, !clockwise));
        }
    }
    let at = |p: Pt| format!("{} {}", number(flat(p)[0]), number(flat(p)[1]));
    let _ = writeln!(out, "OB {} I", at(steps[0].0));
    for (_, s) in &steps {
        let _ = match s.arc {
            None => writeln!(out, "OS {}", at(s.to)),
            Some((center, clockwise)) => writeln!(out, "OC {} {} {}", at(s.to), at(center), yes(clockwise)),
        };
    }
    out.push_str("OE\n");
}

fn yes(is: bool) -> &'static str {
    if is { "Y" } else { "N" }
}

/// The middle of an arc's way.
fn halfway(from: Pt, to: Pt, center: Pt, clockwise: bool) -> P2 {
    let [a, b, c] = [from, to, center].map(flat);
    let angle = |p: P2| (p[1] - c[1]).atan2(p[0] - c[0]);
    let turn = std::f64::consts::TAU;
    let way = if clockwise { angle(a) - angle(b) } else { angle(b) - angle(a) }.rem_euclid(turn);
    let way = if way < 1e-9 { turn } else { way } / 2.0;
    let middle = angle(a) + if clockwise { -way } else { way };
    let r = (a[0] - c[0]).hypot(a[1] - c[1]);
    [c[0] + r * middle.cos(), c[1] + r * middle.sin()]
}

/// Shapes without a name in the format, each once.
#[derive(Default)]
struct Symbols {
    names: HashMap<Vec<Pt>, String>,
    list: Vec<(String, String)>,
}

impl Symbols {
    fn name(&mut self, shape: &Shape) -> String {
        let pair = |p: &Pt| format!("{}x{}", micron(p.x), micron(p.y));
        match shape {
            Shape::Circle(d) => format!("r{}", micron(*d)),
            Shape::Diamond(d) => format!("di{0}x{0}", micron(*d)),
            Shape::Oval(p) if p.x == p.y => format!("r{}", micron(p.x)),
            Shape::Oval(p) => format!("oval{}", pair(p)),
            Shape::RoundRect(p, r) if *r > 0 => {
                format!("rect{}xr{}", pair(p), micron((*r).min(p.x / 2).min(p.y / 2)))
            }
            Shape::Rect(p) | Shape::RoundRect(p, _) => format!("rect{}", pair(p)),
            Shape::Outline(corners) => {
                let next = self.list.len() + 1;
                let name = self.names.entry(corners.clone()).or_insert_with(|| format!("shape_{next}"));
                if *name == format!("shape_{next}") {
                    let mut text = "UNITS=MM\nF 1\nS P 0\n".to_owned();
                    polygon(&mut text, &Polygon::new(corners.clone()));
                    text.push_str("SE\n");
                    self.list.push((name.clone(), text));
                }
                name.clone()
            }
        }
    }
}

/// What a feature is, for the table of attributes at the head of its file.
#[derive(Clone, Copy)]
enum Use {
    None,
    /// The number of a choice of `.pad_usage`, and whether it is a pad without a hole.
    Pad(u8, bool),
    /// The number of a choice of `.drill`, and whether light makes it.
    Hole(u8, bool),
}

impl Use {
    fn text(self) -> String {
        match self {
            Use::None => String::new(),
            Use::Pad(n, false) => format!(";0={n}"),
            Use::Pad(n, true) => format!(";0={n},1"),
            Use::Hole(n, false) => format!(";2={n}"),
            Use::Hole(n, true) => format!(";2={n},3=1"),
        }
    }
}

/// The drawing of one layer.
#[derive(Default)]
struct Features {
    symbols: Vec<String>,
    index: HashMap<String, usize>,
    text: String,
    count: usize,
}

impl Features {
    fn symbol(&mut self, name: String) -> usize {
        let symbols = &mut self.symbols;
        *self.index.entry(name).or_insert_with_key(|name| {
            symbols.push(name.clone());
            symbols.len() - 1
        })
    }

    fn pad(&mut self, at: Pt, symbol: String, turn: f64, tool: usize, what: Use) {
        let symbol = self.symbol(symbol);
        let [x, y] = flat(at).map(number);
        let _ = writeln!(self.text, "P {x} {y} {symbol} P {tool} 8 {}{}", clockwise(turn), what.text());
        self.count += 1;
    }

    fn line(&mut self, from: Pt, to: Pt, arc: Option<(Pt, bool)>, width: Nm, tool: usize, what: Use) {
        let round = Shape::Circle(width);
        if from == to && arc.is_none() {
            return self.pad(from, Symbols::default().name(&round), 0.0, tool, what);
        }
        let symbol = self.symbol(Symbols::default().name(&round));
        let ([a, b], [c, d]) = (flat(from).map(number), flat(to).map(number));
        let _ = match arc {
            None => writeln!(self.text, "L {a} {b} {c} {d} {symbol} P {tool}{}", what.text()),
            Some((center, clockwise)) => {
                let [x, y] = flat(center).map(number);
                let way = yes(clockwise);
                writeln!(self.text, "A {a} {b} {c} {d} {x} {y} {symbol} P {tool} {way}{}", what.text())
            }
        };
        self.count += 1;
    }

    fn surface(&mut self, rings: &str) {
        let _ = writeln!(self.text, "S P 0\n{rings}SE");
        self.count += 1;
    }

    fn add(&mut self, object: &Object, symbols: &mut Symbols, what: Use) {
        match &object.what {
            What::Flash(f) => self.pad(f.at, symbols.name(&f.shape), f.turn, 0, what),
            What::Line(width, path) => {
                let mut from = path.start;
                for s in &path.steps {
                    self.line(from, s.to, s.arc, *width, 0, what);
                    from = s.to;
                }
            }
            What::Area(path) if path.steps.iter().any(|s| s.arc.is_some()) => {
                let mut rings = String::new();
                curved(&mut rings, path);
                self.surface(&rings);
            }
            What::Area(path) => {
                // One area for each piece, as pieces that do not touch do not conduct.
                for p in whole(path).polygons.iter().filter(|p| p.outline.len() > 2) {
                    let mut rings = String::new();
                    polygon(&mut rings, p);
                    self.surface(&rings);
                }
            }
        }
    }

    fn finish(self) -> String {
        let mut out = format!("UNITS=MM\nF {}\n", self.count);
        for (i, name) in self.symbols.iter().enumerate() {
            let _ = writeln!(out, "${i} {name}");
        }
        out.push_str("@0 .pad_usage\n@1 .smd\n@2 .drill\n@3 .via_type\n");
        out + &self.text
    }
}

/// Filled areas without the lines that join holes to the edge.
fn whole(path: &Path) -> PolySet {
    let mut set = PolySet::new();
    set.push(std::iter::once(path.start).chain(path.steps.iter().map(|s| s.to)).collect());
    set.unfracture();
    set
}

/// A piece of a net.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Piece {
    /// A pin of a part.
    Pin(usize, usize),
    Via(Pt),
    /// The tracks on a layer.
    Tracks(usize),
    /// The areas on a layer.
    Areas(usize),
}

struct Net {
    name: String,
    /// How a piece starts, and the features it is made of.
    pieces: Vec<(String, String)>,
}

struct Nets {
    list: Vec<Net>,
    of: HashMap<(usize, Piece), usize>,
}

impl Nets {
    fn piece(&mut self, net: usize, piece: Piece, head: impl FnOnce() -> String) -> usize {
        let pieces = &mut self.list[net].pieces;
        *self.of.entry((net, piece)).or_insert_with(|| {
            pieces.push((head(), String::new()));
            pieces.len() - 1
        })
    }

    /// `kind` is C for copper and H for a hole.
    fn feature(&mut self, net: usize, piece: usize, kind: char, layer: usize, feature: usize) {
        let _ = writeln!(self.list[net].pieces[piece].1, "FID {kind} {layer} {feature}");
    }
}

/// The pins of all parts with the nets they are on.
struct Pins<'a> {
    design: &'a Design<'a>,
    /// The same for all pads of a part with one number.
    by_number: HashMap<(&'a str, &'a str), Vec<usize>>,
    part_of: HashMap<&'a str, usize>,
    /// For each part and pin.
    nets: Vec<Vec<usize>>,
}

impl<'a> Pins<'a> {
    fn new(design: &'a Design<'a>, net_of: &HashMap<&str, usize>) -> Pins<'a> {
        let part_of = design.parts.iter().enumerate().map(|(i, p)| (p.name.as_str(), i)).collect();
        let mut by_number: HashMap<_, Vec<usize>> = HashMap::new();
        for part in &design.parts {
            for (i, pin) in design.packages[part.package].pins.iter().enumerate() {
                by_number.entry((part.name.as_str(), pin.number.as_str())).or_default().push(i);
            }
        }
        let nets = design.parts.iter().map(|p| vec![0; design.packages[p.package].pins.len()]).collect();
        let mut pins = Pins { design, by_number, part_of, nets };
        for (i, part) in design.parts.iter().enumerate() {
            for pad in &part.footprint.pads {
                let name = design.board.nets.get(pad.net.0 as usize).map_or("", String::as_str);
                let at = middle(pad, part.footprint.side);
                if let (Some(&net), Some(pin)) = (net_of.get(name), pins.nearest(i, &pad.number, at)) {
                    pins.nets[i][pin] = net;
                }
            }
        }
        pins
    }

    fn at(&self, part: usize, pin: usize) -> P2 {
        let part = &self.design.parts[part];
        on_board(part, self.design.packages[part.package].pins[pin].at)
    }

    /// The pin of this number that lies closest, as several can have it.
    fn nearest(&self, part: usize, number: &str, at: Pt) -> Option<usize> {
        let all = self.by_number.get(&(self.design.parts[part].name.as_str(), number))?;
        let [x, y] = flat(at);
        let far = |pin: usize| {
            let [a, b] = self.at(part, pin);
            (a - x).hypot(b - y)
        };
        all.iter().copied().min_by(|a, b| far(*a).total_cmp(&far(*b)))
    }
}

fn is_back(part: &Part) -> bool {
    part.footprint.side == Layer::B_CU
}

/// A place in a package as it lies on the board: turned first, then mirrored on the back.
fn on_board(part: &Part, [x, y]: P2) -> P2 {
    let (sin, cos) = part.turn.to_radians().sin_cos();
    let (a, b) = (x * cos - y * sin, x * sin + y * cos);
    [part.at[0] + if is_back(part) { -a } else { a }, part.at[1] + b]
}

/// A layer in the table of layers.
struct Row {
    name: String,
    kind: &'static str,
    /// More lines of its entry.
    more: String,
    is_board: bool,
}

fn matrix(rows: &[Row]) -> String {
    let mut out = format!("STEP {{\n   COL=1\n   NAME={STEP}\n}}\n");
    for (i, r) in rows.iter().enumerate() {
        let context = if r.is_board { "BOARD" } else { "MISC" };
        let _ = write!(
            out,
            "LAYER {{\n   ROW={}\n   CONTEXT={context}\n   TYPE={}\n   NAME={}\n   OLD_NAME=\n   POLARITY=POSITIVE\n",
            i + 1,
            r.kind,
            r.name
        );
        for line in r.more.lines() {
            let _ = writeln!(out, "   {line}");
        }
        out.push_str("}\n");
    }
    out
}

/// Letters for whoever writes on the layers later. Ours are drawn as lines.
fn font() -> String {
    let style = ecad_text::Style {
        size: Pt { x: 200_000, y: 200_000 },
        pen: 0,
        angle: ecad_geom::Angle(0.0),
        mirror: false,
        italic: false,
        h_align: ecad_text::Align::Start,
        v_align: ecad_text::Align::End,
        line_spacing: 1.0,
    };
    let mut out = "XSIZE 0.24\nYSIZE 0.24\nOFFSET 0\n".to_owned();
    for c in '!'..='~' {
        let _ = writeln!(out, "CHAR {c}");
        ecad_text::layout(&c.to_string(), Pt::default(), &style, |stroke| {
            let at = |i: usize| [number(stroke[i].x / 1e6), number(-stroke[i].y / 1e6)];
            for i in 0..stroke.len().saturating_sub(1).max(1) {
                let ([a, b], [c, d]) = (at(i), at((i + 1).min(stroke.len() - 1)));
                let _ = writeln!(out, "LINE {a} {b} {c} {d} P R 0.03");
            }
        });
        out.push_str("ECHAR\n");
    }
    out
}

fn tools(run: &Run) -> String {
    let mut out = "UNITS=MM\nTHICKNESS=0\nUSER_PARAMS=\n".to_owned();
    for (i, tool) in run.run.tools.iter().enumerate() {
        let kind = match (tool.plated, tool.usage) {
            (true, "Vias") => "VIA",
            (true, _) => "PLATED",
            (false, _) => "NON_PLATED",
        };
        let kind2 = if tool.usage == "Press-fit pads" { "PRESS_FIT" } else { "STANDARD" };
        let size = micron(tool.diameter);
        let _ = write!(
            out,
            "TOOLS {{\n   NUM={}\n   TYPE={kind}\n   TYPE2={kind2}\n   MIN_TOL=0\n   MAX_TOL=0\n   BIT=\n   \
             FINISH_SIZE={size}\n   DRILL_SIZE={size}\n}}\n",
            i + 1
        );
    }
    out
}

fn hole_use(tool: &DrillTool, is_light: bool) -> Use {
    match (tool.plated, tool.usage) {
        (true, "Vias") => Use::Hole(2, is_light),
        (true, _) => Use::Hole(0, false),
        (false, _) => Use::Hole(1, false),
    }
}

fn packages(out: &mut String, d: &Design) {
    for (i, p) in d.packages.iter().enumerate() {
        let between = |(i, a): (usize, &crate::design::Pin)| {
            let rest = p.pins[i + 1..].iter().map(|b| (a.at[0] - b.at[0]).hypot(a.at[1] - b.at[1]));
            rest.filter(|d| *d > 1e-6).min_by(f64::total_cmp)
        };
        let pitch = p.pins.iter().enumerate().filter_map(between).min_by(f64::total_cmp).unwrap_or(0.0);
        let [a, b] = p.body;
        let corners = [a[0], a[1], b[0], b[1]].map(number).join(" ");
        let _ = writeln!(out, "# PKG {i}\nPKG {} {} {corners}", word(&p.name), number(pitch));
        let size = [a[0], a[1], b[0] - a[0], b[1] - a[1]].map(number).join(" ");
        let _ = writeln!(out, "RC {size}");
        p.pins.iter().for_each(|pin| pin_shape(out, pin));
    }
}

fn pin_shape(out: &mut String, pin: &crate::design::Pin) {
    let (kind, mount) = if pin.is_through { ("T", "T") } else { ("S", "S") };
    let [x, y] = pin.at.map(number);
    let _ = writeln!(out, "PIN {} {kind} {x} {y} 0 E {mount}", word(&pin.number));
    if let Shape::Circle(d) = pin.pad.shape {
        let _ = writeln!(out, "CR {x} {y} {}", number(mm(d) / 2.0));
        return;
    }
    let (sin, cos) = pin.pad.turn.to_radians().sin_cos();
    let place = |[x, y]: P2| [pin.at[0] + x * cos - y * sin, pin.at[1] + x * sin + y * cos];
    out.push_str("CT\n");
    ring(out, &corners(&pin.pad.shape).into_iter().map(place).collect::<Vec<_>>(), false);
    out.push_str("CE\n");
}

/// The corners of a shape around its middle, with round ones as short lines.
fn corners(shape: &Shape) -> Vec<P2> {
    let (size, radius) = match shape {
        Shape::Outline(ring) => return ring.iter().map(|p| flat(*p)).collect(),
        Shape::Diamond(d) => {
            let r = mm(*d) / 2.0;
            return vec![[r, 0.0], [0.0, r], [-r, 0.0], [0.0, -r]];
        }
        Shape::Circle(d) => (Pt { x: *d, y: *d }, d / 2),
        Shape::Rect(p) => (*p, 0),
        Shape::Oval(p) => (*p, p.x.min(p.y) / 2),
        Shape::RoundRect(p, r) => (*p, (*r).min(p.x / 2).min(p.y / 2)),
    };
    let (w, h, r) = (mm(size.x) / 2.0, mm(size.y) / 2.0, mm(radius));
    let steps: u32 = if radius > 0 { 8 } else { 0 };
    let mut out: Vec<P2> = Vec::new();
    for (i, (x, y)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].into_iter().enumerate() {
        for step in 0..=steps {
            let part = f64::from(step) / f64::from(steps.max(1));
            let (sin, cos) = ((i as f64 + part) * std::f64::consts::FRAC_PI_2).sin_cos();
            let p = [x * (w - r) + r * cos, y * (h - r) + r * sin];
            // Where a side has no length left, two corners meet.
            if out.last().is_none_or(|q| (q[0] - p[0]).hypot(q[1] - p[1]) > 1e-6) {
                out.push(p);
            }
        }
    }
    if out.len() > 1 && (out[0][0] - out[out.len() - 1][0]).hypot(out[0][1] - out[out.len() - 1][1]) < 1e-6 {
        out.pop();
    }
    out
}

/// The parts of one side, in the order in which the nets count them.
fn components(d: &Design, side: &[usize], pins: &Pins, nets: &Nets, order: &[String], names: &[String]) -> String {
    let mut out = "UNITS=MM\n@0 .comp_mount_type\n@1 .no_pop\n".to_owned();
    for (n, &i) in side.iter().enumerate() {
        let part = &d.parts[i];
        let f = part.footprint;
        let has = |kind| f.pads.iter().any(|p| p.kind == kind);
        let mount = match () {
            () if f.has_attribute("smd") => 1,
            () if f.has_attribute("through_hole") || has(PadKind::ThroughHole) => 2,
            () if has(PadKind::Smd) => 1,
            () => 0,
        };
        let missing = if is_fitted(d, i) { "" } else { ",1" };
        let [x, y] = part.at.map(number);
        let (turn, mirror) = (clockwise(part.turn), if is_back(part) { "M" } else { "N" });
        let (package, name, number_) = (part.package, &names[i], word(&order[i]));
        let _ = writeln!(out, "# CMP {n}\nCMP {package} {x} {y} {turn} {mirror} {name} {number_} ;0={mount}{missing}");
        let facts = facts(d, f);
        for (name, value) in &facts {
            let _ = writeln!(out, "PRP {} '{}'", word(name), quoted(value));
        }
        for (p, pin) in d.packages[part.package].pins.iter().enumerate() {
            let net = pins.nets[i][p];
            let piece = nets.of.get(&(net, Piece::Pin(i, p))).copied().unwrap_or(0);
            let [x, y] = pins.at(i, p).map(number);
            let _ = writeln!(out, "TOP {p} {x} {y} {turn} {mirror} {net} {piece} {}", word(&pin.number));
        }
        let fact = |names: &[&str]| {
            let found = facts.iter().find(|(n, _)| names.iter().any(|m| n.eq_ignore_ascii_case(m)));
            found.map_or(String::new(), |(_, v)| quoted(v))
        };
        let maker = fact(&["Manufacturer", "MFR", "Vendor"]);
        let mpn = fact(&["MPN", "Manufacturer Part Number", "Manufacturer_Part_Number", "Part Number"]);
        if !mpn.is_empty() {
            let (package, value) = (word(&d.packages[part.package].name), fact(&["Value"]));
            let _ = writeln!(out, "CPN {number_}\nPKG {package}\nIPN\nDSC {value}\nVPL_VND\nVPL_MPN");
            let _ = writeln!(out, "VND {maker}\nMPN 0 Y {mpn}");
        }
    }
    out
}

/// Where a tester can touch each net.
fn points(d: &Design, nets: &Nets, net_of: &HashMap<&str, usize>) -> String {
    let mut out = "UNITS=MM\nH optimize n staggered n\n".to_owned();
    for (i, n) in nets.list.iter().enumerate() {
        let _ = writeln!(out, "${i} {}", n.name);
    }
    let on = |layer: Layer| d.layers.iter().position(|(l, _)| *l == layer).map(|i| d.objects[i].as_slice());
    let flashed = |layer| {
        let all = on(layer).into_iter().flatten().filter_map(|o| if let What::Flash(f) = &o.what { Some(f.at) } else { None });
        all.collect::<HashSet<Pt>>()
    };
    let open = [Layer::F_MASK, Layer::B_MASK].map(flashed);
    let number_of = |net: ecad_board::NetId| {
        d.board.nets.get(net.0 as usize).and_then(|n| net_of.get(n.as_str())).copied().unwrap_or(0)
    };
    let mut drilled = HashSet::new();
    let mut hole = |out: &mut String, net: usize, at: Pt, size: Nm, (first, last): (bool, bool), more: &str| {
        let side = match (first, last) {
            (true, true) => "B",
            (true, false) => "T",
            (false, true) => "D",
            // Nobody reaches one that lies inside.
            (false, false) => return,
        };
        if !drilled.insert(at) {
            return;
        }
        let shown = [first && open[0].contains(&at), last && open[1].contains(&at)];
        let cover = match (side, shown) {
            ("B", [true, true]) | ("T", [true, _]) | ("D", [_, true]) => "e",
            ("B", [false, true]) => "p",
            ("B", [true, false]) => "s",
            _ => "c",
        };
        let [x, y] = flat(at).map(number);
        let _ = writeln!(out, "{net} {} {x} {y} {side} e {cover} staggered 0 0 0{more}", number(mm(size) / 2.0));
    };
    for f in &d.board.footprints {
        for p in f.pads.iter().filter(|p| p.kind == PadKind::ThroughHole) {
            if let Some(drill) = &p.drill {
                hole(&mut out, number_of(p.net), p.position, drill.size.x.min(drill.size.y), (true, true), "");
            }
        }
    }
    for v in &d.board.vias {
        let ends = (v.top == Layer::F_CU, v.bottom == Layer::B_CU);
        hole(&mut out, number_of(v.net), v.position, v.drill, ends, " v");
    }
    for (layer, side, open) in [(Layer::F_CU, "T", &open[0]), (Layer::B_CU, "D", &open[1])] {
        for o in on(layer).into_iter().flatten() {
            let What::Flash(f) = &o.what else { continue };
            let Some(net) = net_of.get(o.net.as_str()) else { continue };
            if drilled.contains(&f.at) {
                continue;
            }
            let [x, y] = flat(f.at).map(number);
            let cover = if open.contains(&f.at) { "e" } else { "c" };
            let _ = writeln!(out, "{net} {NO_HOLE} {x} {y} {side} e {cover} staggered 0 0 0");
        }
    }
    out
}

/// All files of the folder, for a board with settled nets.
pub fn odb_files(job: &Job) -> Files {
    let design = Design::new(job.board);
    let d = &design;
    let mut taken = HashSet::from([TOP.to_owned(), BOTTOM.to_owned()]);
    let layers: Vec<String> = d.layers.iter().map(|(_, n)| legal(n, &mut taken)).collect();
    let runs: Vec<String> = d.runs.iter().map(|r| legal(&r.name, &mut taken)).collect();

    let mut net_names = HashSet::from([NO_NET.to_owned()]);
    let mut nets = Nets { list: vec![Net { name: NO_NET.to_owned(), pieces: Vec::new() }], of: HashMap::new() };
    let mut net_of: HashMap<&str, usize> = HashMap::new();
    for net in d.board.nets.iter().filter(|n| !n.is_empty()) {
        let Some(name) = d.nets.name(net) else { continue };
        net_of.entry(net).or_insert_with(|| {
            nets.list.push(Net { name: free(&word(name), &mut net_names), pieces: Vec::new() });
            nets.list.len() - 1
        });
    }

    let sides = [false, true].map(|back| (0..d.parts.len()).filter(|i| is_back(&d.parts[*i]) == back).collect::<Vec<_>>());
    let pins = Pins::new(d, &net_of);
    for (letter, side) in ["T", "B"].into_iter().zip(&sides) {
        for (n, &part) in side.iter().enumerate() {
            for (pin, &net) in pins.nets[part].iter().enumerate() {
                nets.piece(net, Piece::Pin(part, pin), || format!("SNT TOP {letter} {n} {pin}"));
            }
        }
    }

    let root = legal(job.name, &mut HashSet::new());
    let step = format!("{root}/steps/{STEP}");
    let mut files: Files = Vec::new();
    let mut symbols = Symbols::default();
    for (i, ((layer, _), objects)) in d.layers.iter().zip(&d.objects).enumerate() {
        let mut drawing = Features::default();
        for o in objects {
            let first = drawing.count;
            let owner = o.pad.as_ref().and_then(|(part, number)| {
                let (&part, What::Flash(f)) = (pins.part_of.get(part.as_str())?, &o.what) else { return None };
                Some((part, pins.nearest(part, number, f.at)?))
            });
            let what = match o.purpose {
                Purpose::Pad => {
                    let is_flat = owner.is_none_or(|(p, n)| !d.packages[d.parts[p].package].pins[n].is_through);
                    Use::Pad(0, is_flat)
                }
                Purpose::Via => Use::Pad(1, false),
                Purpose::Fiducial => Use::Pad(2, true),
                Purpose::Conductor | Purpose::Other => Use::None,
            };
            drawing.add(o, &mut symbols, what);
            if !layer.is_copper() {
                continue;
            }
            let net = net_of.get(o.net.as_str()).copied().unwrap_or(0);
            let (net, piece) = match (&o.what, owner) {
                (_, Some((part, pin))) => {
                    let net = pins.nets[part][pin];
                    (net, nets.of[&(net, Piece::Pin(part, pin))])
                }
                _ if net == 0 => continue,
                (What::Flash(f), None) => (net, nets.piece(net, Piece::Via(f.at), || "SNT VIA".to_owned())),
                (What::Line(..), None) => (net, nets.piece(net, Piece::Tracks(i), || "SNT TRC".to_owned())),
                (What::Area(_), None) => (net, nets.piece(net, Piece::Areas(i), || "SNT PLN S E 0".to_owned())),
            };
            for n in first..drawing.count {
                nets.feature(net, piece, 'C', i, n);
            }
        }
        files.push((format!("{step}/layers/{}/features", layers[i]), drawing.finish()));
    }

    // Whose hole it is, by where it lies.
    let mut owners: HashMap<Pt, (usize, Piece)> = HashMap::new();
    for v in &d.board.vias {
        let name = d.board.nets.get(v.net.0 as usize).map_or("", String::as_str);
        if let Some(&net) = net_of.get(name) {
            owners.insert(v.position, (net, Piece::Via(v.position)));
        }
    }
    for (i, part) in d.parts.iter().enumerate() {
        for pad in part.footprint.pads.iter().filter(|p| p.drill.is_some()) {
            if let Some(pin) = pins.nearest(i, &pad.number, middle(pad, part.footprint.side)) {
                owners.insert(pad.position, (pins.nets[i][pin], Piece::Pin(i, pin)));
            }
        }
    }
    let light: HashSet<Pt> = d.board.vias.iter().filter(|v| v.kind == ViaKind::Micro).map(|v| v.position).collect();
    for (r, (run, name)) in d.runs.iter().zip(&runs).enumerate() {
        let mut drawing = Features::default();
        for (t, tool) in run.run.tools.iter().enumerate() {
            for &(a, b) in &tool.holes {
                let middle = Pt { x: a.x / 2 + b.x / 2, y: a.y / 2 + b.y / 2 };
                if let Some(&(net, piece)) = owners.get(&middle).or_else(|| owners.get(&a)).filter(|_| tool.plated)
                    && let Some(&at) = nets.of.get(&(net, piece))
                {
                    nets.feature(net, at, 'H', layers.len() + r, drawing.count);
                }
                drawing.line(a, b, None, tool.diameter, t + 1, hole_use(tool, light.contains(&a)));
            }
        }
        files.push((format!("{step}/layers/{name}/features"), drawing.finish()));
        files.push((format!("{step}/layers/{name}/tools"), tools(run)));
    }

    let mut part_names = HashSet::new();
    let names: Vec<String> = d.parts.iter().map(|p| free(&word(&p.name), &mut part_names)).collect();
    let mut order = vec![String::new(); d.parts.len()];
    for (name, parts) in lines(d) {
        parts.into_iter().for_each(|i| order[i].clone_from(&name));
    }
    for (name, side) in [TOP, BOTTOM].into_iter().zip(&sides) {
        let text = components(d, side, &pins, &nets, &order, &names);
        files.push((format!("{step}/layers/{name}/components"), text));
    }

    let mut data = format!("HDR Falkonda\nUNITS=MM\nLYR {}\n", [&layers[..], &runs[..]].concat().join(" "));
    for (i, net) in nets.list.iter().enumerate() {
        let _ = writeln!(data, "# NET {i}\nNET {}", net.name);
        for (head, features) in &net.pieces {
            let _ = write!(data, "{head}\n{features}");
        }
    }
    packages(&mut data, d);
    files.push((format!("{step}/eda/data"), data));
    files.push((format!("{step}/netlists/cadnet/netlist"), points(d, &nets, &net_of)));

    let (rows, attributes) = rows(d, &layers, &runs, &mut taken);
    for (name, text) in attributes {
        // A layer has to have a drawing, also one that is only a sheet of material.
        if rows.iter().any(|r| r.name == name && r.kind == "DIELECTRIC") {
            files.push((format!("{step}/layers/{name}/features"), Features::default().finish()));
        }
        files.push((format!("{step}/layers/{name}/attrlist"), text));
    }
    files.push((format!("{root}/matrix/matrix"), matrix(&rows)));
    files.push((format!("{root}/fonts/standard"), font()));
    for (name, text) in symbols.list {
        files.push((format!("{root}/symbols/{name}/features"), text));
    }

    let mut outline = String::new();
    d.area.polygons.iter().for_each(|p| polygon(&mut outline, p));
    if !outline.is_empty() {
        files.push((format!("{step}/profile"), format!("UNITS=MM\nF 1\nS P 0\n{outline}SE\n")));
    }
    let head = "UNITS=MM\nX_DATUM=0\nY_DATUM=0\nX_ORIGIN=0\nY_ORIGIN=0\nAFFECTING_BOM=\nAFFECTING_BOM_CHANGED=0\n";
    files.push((format!("{step}/stephdr"), head.to_owned()));
    let thick: i64 = d.stack.levels.iter().flat_map(|l| &l.sheets).map(|s| i64::from(s.thickness)).sum();
    let thick = number(thick as f64 / 1e6);
    files.push((format!("{step}/attrlist"), format!("UNITS=MM\n.board_thickness = {thick}\n")));

    let time: String = job.stamp.time.chars().take(19).filter(char::is_ascii_digit).collect();
    let (day, clock) = time.split_at(time.len().min(8));
    let app = format!("Falkonda {}", env!("CARGO_PKG_VERSION"));
    let info = format!(
        "UNITS=MM\nPRODUCT_MODEL_NAME={root}\nODB_VERSION_MAJOR=8\nODB_VERSION_MINOR=1\nODB_SOURCE=Falkonda\n\
         CREATION_DATE={day}.{clock}\nSAVE_DATE={day}.{clock}\nSAVE_APP={app}\nSAVE_USER=\n"
    );
    files.push((format!("{root}/misc/info"), info));
    files
}

/// Whether a sheet can be bent.
fn form(material: &str) -> &'static str {
    let sheet = ecad_flex::Sheet { layer: None, material: material.to_owned(), thickness: 0 };
    if sheet.is_film() { "FLEX" } else { "RIGID" }
}

/// The table of layers from the front to the back, and the attributes of those that have some.
fn rows(d: &Design, layers: &[String], runs: &[String], taken: &mut HashSet<String>) -> (Vec<Row>, Files) {
    use Layer as L;
    let row = |name: &str, kind| Row { name: name.to_owned(), kind, more: String::new(), is_board: true };
    let name = |l: Layer| d.layers.iter().position(|(o, _)| *o == l).map(|i| layers[i].as_str());
    let mut out = vec![row(TOP, "COMPONENT")];
    let mut attributes = Files::new();
    let mut outer = |out: &mut Vec<Row>, l: Layer, kind: &'static str| {
        let Some(name) = name(l) else { return };
        out.push(row(name, kind));
        let sheet = d.stack.levels.iter().find(|s| s.layer == Some(l)).and_then(|s| s.sheets.first());
        if let Some(s) = sheet.filter(|s| kind == "SOLDER_MASK" && s.thickness > 0) {
            attributes.push((name.to_owned(), material(s)));
        }
    };
    for (l, kind) in [(L::F_PASTE, "SOLDER_PASTE"), (L::F_SILK, "SILK_SCREEN"), (L::F_MASK, "SOLDER_MASK")] {
        outer(&mut out, l, kind);
    }
    let between = dielectrics(d);
    let mut inner = Files::new();
    for (i, level) in d.stack.levels.iter().enumerate() {
        match level.layer {
            Some(l) if l.is_copper() => {
                let Some(name) = name(l) else { continue };
                out.push(row(name, "SIGNAL"));
                let thick: Nm = level.sheets.iter().map(|s| s.thickness).sum();
                inner.push((name.to_owned(), format!("UNITS=MM\n.copper_weight = {}\n", micron(thick))));
            }
            Some(_) => {}
            None => {
                for (_, sheet, name) in between.iter().filter(|b| b.0 == i) {
                    let sheet = &level.sheets[*sheet];
                    let name = legal(name, taken);
                    let kind = if level.kind.eq_ignore_ascii_case("prepreg") { "PREPREG" } else { "CORE" };
                    let more = format!("DIELECTRIC_TYPE={kind}\nDIELECTRIC_NAME={}\nFORM={}\n", quoted(&sheet.material), form(&sheet.material));
                    out.push(Row { more, ..row(&name, "DIELECTRIC") });
                    inner.push((name, material(sheet)));
                }
            }
        }
    }
    for (l, kind) in [(L::B_MASK, "SOLDER_MASK"), (L::B_SILK, "SILK_SCREEN"), (L::B_PASTE, "SOLDER_PASTE")] {
        outer(&mut out, l, kind);
    }
    out.push(row(BOTTOM, "COMPONENT"));
    for (r, run_name) in d.runs.iter().zip(runs) {
        let ends = [r.run.from, r.run.to].map(|l| name(l).unwrap_or_default());
        let kind = if r.run.is_backdrill { "ADD_TYPE=BACKDRILL\n" } else { "" };
        // The table counts from the front, whichever side the drill comes from.
        let from_back = r.run.from.copper_depth() > r.run.to.copper_depth();
        let [start, end] = if from_back { [ends[1], ends[0]] } else { ends };
        out.push(Row { more: format!("START_NAME={start}\nEND_NAME={end}\n{kind}"), ..row(run_name, "DRILL") });
        if from_back {
            inner.push((run_name.clone(), "UNITS=MM\n.drill_layer_direction = bottom2top\n".to_owned()));
        }
    }
    if let Some(name) = name(L::EDGE) {
        out.push(Row { is_board: false, ..row(name, "DOCUMENT") });
    }
    attributes.extend(inner);
    (out, attributes)
}

fn material(s: &ecad_fab::gerber::stackup::Sheet) -> String {
    let mut out = format!("UNITS=MM\n.layer_dielectric = {}\n", length(s.thickness));
    if s.permittivity > 1.0 {
        let _ = write!(out, ".dielectric_constant = {}\n.loss_tangent = {}\n", number(s.permittivity), number(s.loss));
    }
    out
}

/// The folder packed into one file, `NAME-odb.tgz`.
pub fn odb(job: &Job) -> (String, Vec<u8>) {
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    let mut all = tar::Builder::new(gz);
    let mut folders = HashSet::new();
    let mut add = |name: &str, bytes: &[u8], kind: tar::EntryType, mode: u32| {
        let mut head = tar::Header::new_ustar();
        head.set_entry_type(kind);
        head.set_size(bytes.len() as u64);
        head.set_mode(mode);
        // Writing into memory cannot fail, and `legal` keeps the names short enough.
        all.append_data(&mut head, name, bytes).expect("fits into an archive");
    };
    for (name, text) in odb_files(job) {
        for (i, _) in name.match_indices('/') {
            if folders.insert(name[..=i].to_owned()) {
                add(&name[..=i], &[], tar::EntryType::Directory, 0o755);
            }
        }
        add(&name, text.as_bytes(), tar::EntryType::Regular, 0o644);
    }
    let bytes = all.into_inner().and_then(flate2::write::GzEncoder::finish).expect("fits into memory");
    (format!("{}-odb.tgz", job.name), bytes)
}
