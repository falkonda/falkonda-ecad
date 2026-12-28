//! The symbol of a part: its pins, its shapes and what it says about the part.
//!
//! Places are as on a page: down is positive. Files of symbols have it the other way round.

use crate::history::{is_on, length, number, point, set_number, set_point, set_text, switch, text_of};
use crate::{Draft, Mistake, Wrong, wrong};
use ecad_geom::{Pt, format_mm, parse_mm, pt};
use ecad_package::{Kind, Pin, Side, Symbol};
use ecad_sexpr::{Doc, NodeId};
use std::collections::{BTreeSet, HashMap};

/// The usual distance of pins, and the grid that wires need, in nanometres.
pub(crate) const STEP: i32 = 2_540_000;
const GRID: i32 = 1_270_000;

/// Kinds of pins that only files have.
const OTHERS: [&str; 2] = ["unspecified", "free"];
const LOOKS: [&str; 9] = [
    "line",
    "inverted",
    "clock",
    "inverted_clock",
    "input_low",
    "clock_low",
    "output_low",
    "edge_clock_high",
    "non_logic",
];

/// A pin as it is in the file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SymbolPin {
    pub node: NodeId,
    pub number: String,
    pub name: String,
    /// As in files: `power_in`.
    pub kind: String,
    /// `line`, or `inverted` and others.
    pub look: String,
    /// Where wires meet it.
    pub at: Pt,
    /// At which side of the body it stands.
    pub side: Side,
    pub length: i32,
    /// 0 is in all units.
    pub unit: u32,
    /// 0 is in all ways to draw it, 2 is the other one.
    pub body: u32,
    pub is_hidden: bool,
}

impl SymbolPin {
    /// The end at the body.
    pub fn inner(&self) -> Pt {
        let l = self.length;
        self.at
            + match self.side {
                Side::Left => pt(l, 0),
                Side::Right => pt(-l, 0),
                Side::Top => pt(0, l),
                Side::Bottom => pt(0, -l),
            }
    }
}

/// What is to be changed at a pin. The rest stays.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PinChange {
    pub number: Option<String>,
    pub name: Option<String>,
    pub kind: Option<String>,
    pub look: Option<String>,
    /// Another side: it goes to the next free place there.
    pub side: Option<Side>,
    pub at: Option<Pt>,
    pub length: Option<i32>,
    pub is_hidden: Option<bool>,
}

/// A line, a shape or a text of the symbol.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mark {
    pub node: NodeId,
    /// `rectangle`, `circle`, `arc`, `polyline`, `text` or another word of the file.
    pub what: String,
    pub unit: u32,
    pub body: u32,
    /// Those that can be moved one by one. A circle has its middle and a place on its line.
    pub points: Vec<Pt>,
    pub text: Option<String>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum NewShape {
    Rectangle(Pt, Pt),
    /// Its middle, and a place on its line.
    Circle(Pt, Pt),
    /// Start, a place on it, and end.
    Arc(Pt, Pt, Pt),
    Line(Vec<Pt>),
    Text(Pt, String),
}

/// What a symbol says about the part.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Text {
    pub name: String,
    pub value: String,
}

/// Words at the pins that a symbol can hide.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Words {
    Names,
    Numbers,
}

impl Words {
    fn in_file(self) -> &'static str {
        match self {
            Words::Names => "pin_names",
            Words::Numbers => "pin_numbers",
        }
    }
}

pub struct SymbolDraft {
    pub draft: Draft,
    symbol: NodeId,
}

fn angle_of(side: Side) -> &'static str {
    match side {
        Side::Left => "0",
        Side::Right => "180",
        Side::Top => "270",
        Side::Bottom => "90",
    }
}

fn side_of(angle: f64) -> Side {
    match (angle.rem_euclid(360.0) / 90.0).round() as i32 % 4 {
        1 => Side::Bottom,
        2 => Side::Right,
        3 => Side::Top,
        _ => Side::Left,
    }
}

fn turned(side: Side) -> Side {
    match side {
        Side::Left => Side::Bottom,
        Side::Bottom => Side::Right,
        Side::Right => Side::Top,
        Side::Top => Side::Left,
    }
}

fn flip(p: Pt) -> Pt {
    pt(p.x, p.y.saturating_neg())
}

/// Unit and way to draw it, from a name such as `LM358_2_1`.
fn unit_of(name: &str) -> Option<(u32, u32)> {
    let mut parts = name.rsplitn(3, '_');
    let body = parts.next()?.parse().ok()?;
    Some((parts.next()?.parse().ok()?, body)).filter(|_| parts.next().is_some())
}

/// The words of a file for a kind of pin that a person wrote.
pub(crate) fn kind_in_file(kind: &str) -> Result<String, Wrong> {
    let word = kind.trim().to_lowercase().replace([' ', '-'], "_");
    if OTHERS.contains(&&*word) {
        return Ok(word);
    }
    match Kind::read(&word).or_else(|| Kind::read(kind)) {
        Some(kind) => Ok(kind.in_file().to_owned()),
        None => {
            let all: Vec<&str> = Kind::ALL.iter().map(|k| k.in_file()).chain(OTHERS).collect();
            wrong(format!("{kind} is no kind of pin. There are {}", all.join(", ")))
        }
    }
}

fn read_pin(doc: &Doc, node: NodeId, (unit, body): (u32, u32)) -> Option<SymbolPin> {
    let word = |i| doc.arg(node, i).map(|a| doc.text(a).into_owned());
    let at = doc.find(node, "at")?;
    Some(SymbolPin {
        node,
        number: text_of(doc, node, "number").unwrap_or_default(),
        name: text_of(doc, node, "name").filter(|n| n != "~").unwrap_or_default(),
        kind: word(0)?,
        look: word(1)?,
        at: flip(pt(length(doc, at, 0)?, length(doc, at, 1)?)),
        side: side_of(number(doc, at, 2).unwrap_or(0.0)),
        length: doc.find(node, "length").and_then(|l| length(doc, l, 0)).unwrap_or(STEP),
        unit,
        body,
        is_hidden: is_on(doc, node, "hide"),
    })
}

fn read_mark(doc: &Doc, node: NodeId, (unit, body): (u32, u32)) -> Option<Mark> {
    let what = doc.head(node)?;
    let at = |head| point(doc, node, head).map(flip);
    let mut text = None;
    let points = match what {
        "rectangle" => vec![at("start")?, at("end")?],
        "circle" => {
            let middle = at("center")?;
            let radius = doc.find(node, "radius").and_then(|r| length(doc, r, 0))?;
            vec![middle, middle + pt(radius, 0)]
        }
        "arc" => vec![at("start")?, at("mid")?, at("end")?],
        "polyline" | "bezier" => {
            let all = doc.find(node, "pts")?;
            let xy = |p| Some(flip(pt(length(doc, p, 0)?, length(doc, p, 1)?)));
            doc.find_all(all, "xy").filter_map(xy).collect()
        }
        "text" => {
            text = Some(doc.text(doc.arg(node, 0)?).into_owned());
            vec![at("at")?]
        }
        "text_box" => {
            text = Some(doc.text(doc.arg(node, 0)?).into_owned());
            let (from, size) = (at("at")?, point(doc, node, "size")?);
            vec![from, from + flip(size)]
        }
        _ => return None,
    };
    Some(Mark { node, what: what.to_owned(), unit, body, points, text })
}

fn write_points(doc: &mut Doc, mark: &Mark, to: &[Pt]) {
    let node = mark.node;
    let mut set = |head: &str, at: Pt| {
        if let Some(list) = doc.find(node, head) {
            set_point(doc, list, flip(at));
        }
    };
    match (&*mark.what, to) {
        ("rectangle", &[a, b]) => {
            set("start", a);
            set("end", b);
        }
        ("arc", &[a, m, b]) => {
            set("start", a);
            set("mid", m);
            set("end", b);
        }
        ("circle", &[m, on]) => {
            set("center", m);
            let radius = f64::from(on.x - m.x).hypot(f64::from(on.y - m.y)).round() as i32;
            set_number(doc, node, "radius", 0, &format_mm(radius.max(1)));
        }
        ("text", &[a]) => set("at", a),
        ("text_box", &[a, b]) => {
            set("at", a);
            // The size counts from the place, which is flipped already.
            set("size", b - a);
        }
        ("polyline" | "bezier", all) => {
            let Some(list) = doc.find(node, "pts") else { return };
            let points: Vec<NodeId> = doc.find_all(list, "xy").collect();
            points.into_iter().zip(all).for_each(|(p, at)| set_point(doc, p, flip(*at)));
        }
        _ => {}
    }
}

impl SymbolDraft {
    /// Takes the only symbol of a library file, or the one with this name.
    pub fn read(text: &str, name: Option<&str>) -> Result<SymbolDraft, Wrong> {
        let doc = Doc::parse(text).map_err(|e| Wrong(e.to_string()))?;
        let all: Vec<NodeId> = doc.find_all(doc.root(), "symbol").collect();
        let is_it = |s: &&NodeId| {
            let own = doc.arg(**s, 0).map(|a| doc.text(a));
            name.is_none_or(|n| own.is_some_and(|o| o == n))
        };
        let Some(&symbol) = all.iter().find(is_it) else { return wrong("There is no symbol in this file") };
        if doc.find(symbol, "extends").is_some() {
            return wrong("This symbol only refers to another one. Copy it into your parts first");
        }
        Ok(SymbolDraft { draft: Draft::new(doc), symbol })
    }

    /// Several steps that a person sees as one. If one fails, none is done.
    fn together<T>(&mut self, name: &str, work: impl FnOnce(&mut Self) -> Result<T, Wrong>) -> Result<T, Wrong> {
        let depth = self.draft.depth();
        let result = work(self);
        self.draft.as_one(depth, name, result)
    }

    fn doc(&self) -> &Doc {
        &self.draft.doc
    }

    pub fn name(&self) -> String {
        self.doc().arg(self.symbol, 0).map(|a| self.doc().text(a).into_owned()).unwrap_or_default()
    }

    /// The name as people write it: files have other words for the signs that separate libraries.
    pub fn title(&self) -> String {
        self.name().replace("{slash}", "/").replace("{colon}", ":")
    }

    /// Whether names or numbers of pins are written on the page.
    pub fn shows(&self, what: Words) -> bool {
        self.doc().find(self.symbol, what.in_file()).is_none_or(|n| !is_on(self.doc(), n, "hide"))
    }

    /// How far names stand from the ends of their pins. Without room they stand over the pins, and the
    /// numbers below them.
    pub fn name_offset(&self) -> i32 {
        let doc = self.doc();
        let own = doc.find(self.symbol, "pin_names").and_then(|n| doc.find(n, "offset"));
        own.and_then(|o| parse_mm(&doc.text(doc.arg(o, 0)?))).unwrap_or(508_000)
    }

    pub fn show(&mut self, what: Words, on: bool) -> Result<(), Wrong> {
        let symbol = self.symbol;
        self.draft.step("Show or hide words", |doc| {
            let node = match doc.find(symbol, what.in_file()) {
                Some(node) => node,
                None => {
                    let text = format!("({})", what.in_file());
                    let new = doc.new_from_text(&text).map_err(|e| Wrong(e.to_string()))?;
                    match doc.arg(symbol, 0) {
                        Some(name) => doc.insert_after(name, new),
                        None => doc.append(symbol, new),
                    }
                    new
                }
            };
            switch(doc, node, "hide", !on);
            Ok(())
        })
    }

    /// The parts of the file for one unit and one way to draw it.
    fn pieces(&self) -> Vec<(NodeId, (u32, u32))> {
        let doc = self.doc();
        let unit = |s| Some((s, unit_of(&doc.text(doc.arg(s, 0)?))?));
        doc.find_all(self.symbol, "symbol").filter_map(unit).collect()
    }

    pub fn units(&self) -> u32 {
        self.pieces().iter().map(|(_, (u, _))| *u).max().unwrap_or(1).max(1)
    }

    pub fn pins(&self) -> Vec<SymbolPin> {
        let doc = self.doc();
        let of = |(s, unit)| doc.find_all(s, "pin").filter_map(move |p| read_pin(doc, p, unit));
        self.pieces().into_iter().flat_map(of).collect()
    }

    pub fn marks(&self) -> Vec<Mark> {
        let doc = self.doc();
        let of = |(s, unit)| doc.args(s).filter_map(move |p| read_mark(doc, p, unit));
        self.pieces().into_iter().flat_map(of).collect()
    }

    pub fn pin(&self, node: NodeId) -> Option<SymbolPin> {
        self.pins().into_iter().find(|p| p.node == node)
    }

    /// The pin with this number.
    pub fn numbered(&self, number: &str) -> Option<SymbolPin> {
        self.pins().into_iter().find(|p| p.number == number)
    }

    pub fn texts(&self) -> Vec<Text> {
        let doc = self.doc();
        let read = |p| {
            let word = |i| doc.arg(p, i).map(|a| doc.text(a).into_owned());
            Some(Text { name: word(0)?, value: word(1)? })
        };
        doc.find_all(self.symbol, "property").filter_map(read).collect()
    }

    pub fn text(&self, name: &str) -> String {
        self.texts().into_iter().find(|t| t.name == name).map_or_else(String::new, |t| t.value)
    }

    pub fn set_text(&mut self, name: &str, value: &str) -> Result<(), Wrong> {
        let symbol = self.symbol;
        self.draft.step("Change a text", |doc| {
            let all: Vec<NodeId> = doc.find_all(symbol, "property").collect();
            let is_it = |p: &&NodeId| doc.arg(**p, 0).is_some_and(|a| doc.text(a) == name);
            if let Some(old) = all.iter().find(is_it).and_then(|p| doc.arg(*p, 1)) {
                doc.set_str(old, value);
                return Ok(());
            }
            let text = "(property \"\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))";
            let new = doc.new_from_text(text).map_err(|e| Wrong(e.to_string()))?;
            for (i, word) in [name, value].into_iter().enumerate() {
                if let Some(a) = doc.arg(new, i) {
                    doc.set_str(a, word);
                }
            }
            match all.last() {
                Some(last) => doc.insert_after(*last, new),
                None => doc.append(symbol, new),
            }
            Ok(())
        })
    }

    /// Another name for the part.
    pub fn rename(&mut self, name: &str) -> Result<(), Wrong> {
        let (name, old) = (name.trim(), self.title());
        if name.is_empty() {
            return wrong("The part needs a name");
        }
        let (symbol, pieces) = (self.symbol, self.pieces());
        // As files write it, where the same signs separate libraries.
        let own = name.replace('/', "{slash}").replace(':', "{colon}");
        self.together("Rename", |s| s.rename_all(name, &old, symbol, &pieces, &own))
    }

    fn rename_all(
        &mut self,
        name: &str,
        old: &str,
        symbol: NodeId,
        pieces: &[(NodeId, (u32, u32))],
        own: &str,
    ) -> Result<(), Wrong> {
        self.draft.step("Rename", |doc| {
            let mut set = |node: NodeId, text: &str| {
                if let Some(a) = doc.arg(node, 0) {
                    doc.set_str(a, text);
                }
            };
            set(symbol, own);
            pieces.iter().for_each(|(s, (unit, body))| set(*s, &format!("{own}_{unit}_{body}")));
            Ok(())
        })?;
        if self.text("Value") == old {
            self.set_text("Value", name)?;
        }
        Ok(())
    }

    /// Changes several pins in the same way.
    pub fn change(&mut self, pins: &[NodeId], change: &PinChange) -> Result<(), Wrong> {
        self.together("Change a pin", |s| s.change_all(pins, change))
    }

    fn change_all(&mut self, pins: &[NodeId], change: &PinChange) -> Result<(), Wrong> {
        if pins.len() > 1 && change.number.is_some() {
            return wrong("Each pin has its own number");
        }
        if let Some(number) = &change.number {
            if number.trim().is_empty() {
                return wrong("A pin needs a number");
            }
            let own = self.pins();
            let me = own.iter().find(|p| pins.contains(&p.node));
            let same = |p: &&SymbolPin| p.number == *number && !pins.contains(&p.node);
            // In the other way to draw it, the same pin is there again.
            let is_twin = |p: &SymbolPin| me.is_some_and(|m| m.body != p.body && m.body * p.body != 0);
            if let Some(other) = own.iter().find(same).filter(|p| !is_twin(p)) {
                return wrong(format!("Pin {number} is there already, as {}", shown(&other.name)));
            }
        }
        let kind = change.kind.as_deref().map(kind_in_file).transpose()?;
        if let Some(look) = change.look.as_ref().filter(|l| !LOOKS.contains(&&***l)) {
            return wrong(format!("{look} is no form of a pin. There are {}", LOOKS.join(", ")));
        }
        if change.length.is_some_and(|l| l < 0) {
            return wrong("A pin can't be shorter than nothing");
        }
        self.draft.step("Change a pin", |doc| {
            for &pin in pins {
                for (i, word) in [&kind, &change.look].into_iter().enumerate() {
                    if let (Some(word), Some(old)) = (word, doc.arg(pin, i)) {
                        doc.set_atom(old, word);
                    }
                }
                if let Some(number) = &change.number {
                    set_text(doc, pin, "number", number.trim());
                }
                if let Some(name) = &change.name {
                    set_text(doc, pin, "name", name.trim());
                }
                if let Some(length) = change.length {
                    set_number(doc, pin, "length", 0, &format_mm(length));
                }
                if let (Some(at), Some(list)) = (change.at, doc.find(pin, "at")) {
                    set_point(doc, list, flip(at));
                }
                if let Some(hidden) = change.is_hidden {
                    switch(doc, pin, "hide", hidden);
                }
            }
            Ok(())
        })?;
        if let Some(side) = change.side {
            for &node in pins {
                let Some(pin) = self.pin(node).filter(|p| p.side != side) else { continue };
                self.to_side(&pin, side)?;
            }
        }
        Ok(())
    }

    /// The box that pins stand around.
    fn body(&self, unit: u32) -> Option<Mark> {
        let size = |m: &Mark| {
            let d = m.points[1] - m.points[0];
            i64::from(d.x).abs() * i64::from(d.y).abs()
        };
        let mine = |m: &Mark| m.what == "rectangle" && (m.unit == unit || m.unit == 0);
        self.marks().into_iter().filter(mine).max_by_key(size)
    }

    /// The next free place at a side of the box, and how much the box has to grow for it.
    fn free(&self, unit: u32, side: Side, length: i32, but: Option<NodeId>) -> (Pt, Option<(Mark, Pt)>) {
        let pins: Vec<SymbolPin> =
            self.pins().into_iter().filter(|p| (p.unit == unit || p.unit == 0) && Some(p.node) != but).collect();
        let Some(body) = self.body(unit) else {
            // Without a box, below the others.
            let low = pins.iter().map(|p| p.at.y).max().map_or(0, |y| y + STEP);
            let x = pins.iter().find(|p| p.side == side).map_or(0, |p| p.at.x);
            return (pt(x, low), None);
        };
        let (a, b) = (body.points[0], body.points[1]);
        let (low, high) = (pt(a.x.min(b.x), a.y.min(b.y)), pt(a.x.max(b.x), a.y.max(b.y)));
        let is_beside = matches!(side, Side::Left | Side::Right);
        let (from, to) = if is_beside { (low.y, high.y) } else { (low.x, high.x) };
        let place = |v: i32| match side {
            Side::Left => pt(low.x - length, v),
            Side::Right => pt(high.x + length, v),
            Side::Top => pt(v, low.y - length),
            Side::Bottom => pt(v, high.y + length),
        };
        let along = |p: &SymbolPin| if is_beside { p.at.y } else { p.at.x };
        let taken: Vec<i32> = pins.iter().filter(|p| p.side == side).map(along).collect();
        // In line with those that are there, or on the grid.
        let first = taken.iter().min().copied().unwrap_or(from + STEP).rem_euclid(STEP);
        let start = from + (first - from).rem_euclid(STEP);
        let mut at = if start == from { start + STEP } else { start };
        // Behind the last one there is, if there is room, as numbers often count on.
        let last = taken.iter().max().copied().filter(|l| *l + STEP < to);
        if let Some(last) = last {
            at = last + STEP;
        }
        while taken.contains(&at) {
            at += STEP;
        }
        let grown = (at + STEP / 2 > to).then(|| {
            let by = at + STEP - to;
            (body, if is_beside { pt(0, by) } else { pt(by, 0) })
        });
        (place(at), grown)
    }

    /// Makes the box larger, with the pins at the far side.
    fn grow(&mut self, unit: u32, body: &Mark, by: Pt) -> Result<(), Wrong> {
        let far = if by.x > 0 { Side::Right } else { Side::Bottom };
        let edge = body.points[0].x.max(body.points[1].x);
        let pins: Vec<SymbolPin> =
            self.pins().into_iter().filter(|p| (p.unit == unit || p.unit == 0) && p.side == far).collect();
        // Fields to the right or below move along, as the pins do.
        let mut points = body.points.clone();
        if by.x > 0 {
            let i = usize::from(points[1].x == edge);
            points[i].x += by.x;
        } else {
            let i = usize::from(points[1].y >= points[0].y);
            points[i].y += by.y;
        }
        self.draft.step("Grow", |doc| {
            write_points(doc, body, &points);
            for p in &pins {
                if let Some(at) = doc.find(p.node, "at") {
                    set_point(doc, at, flip(p.at + by));
                }
            }
            Ok(())
        })
    }

    fn to_side(&mut self, pin: &SymbolPin, side: Side) -> Result<(), Wrong> {
        let (at, grown) = self.free(pin.unit.max(1), side, pin.length, Some(pin.node));
        self.draft.step("Move a pin", |doc| {
            let Some(list) = doc.find(pin.node, "at") else { return wrong("This pin has no place") };
            set_point(doc, list, flip(at));
            set_number(doc, pin.node, "at", 2, angle_of(side));
            Ok(())
        })?;
        if let Some((body, by)) = grown {
            self.grow(pin.unit.max(1), &body, by)?;
        }
        Ok(())
    }

    /// The first number that no pin has.
    pub fn next_number(&self) -> String {
        let taken: BTreeSet<u32> = self.pins().iter().filter_map(|p| p.number.parse().ok()).collect();
        taken.last().map_or(1, |l| l + 1).to_string()
    }

    fn piece(&self, unit: u32, body: u32) -> Option<NodeId> {
        let all = self.pieces();
        all.iter().find(|(_, u)| *u == (unit, body)).map(|(s, _)| *s)
    }

    /// Adds something to a unit, which is made if it is not there yet.
    fn put(&mut self, name: &str, unit: u32, text: &str) -> Result<NodeId, Wrong> {
        let bodies = self.pieces();
        let body = bodies.iter().filter(|(_, u)| u.0 == unit).map(|(_, u)| u.1).min().unwrap_or(1);
        let (piece, own, symbol) = (self.piece(unit, body), self.name(), self.symbol);
        self.draft.step(name, |doc| {
            let failed = |e: ecad_sexpr::Error| Wrong(e.to_string());
            let new = doc.new_from_text(text).map_err(failed)?;
            let piece = match piece {
                Some(p) => p,
                None => {
                    let p = doc.new_from_text("(symbol \"\")").map_err(failed)?;
                    if let Some(a) = doc.arg(p, 0) {
                        doc.set_str(a, &format!("{own}_{unit}_{body}"));
                    }
                    doc.append(symbol, p);
                    p
                }
            };
            doc.append(piece, new);
            Ok(new)
        })
    }

    /// Adds a pin at the next free place of a side, or where it is said. Kind and side follow from the
    /// name unless they are given.
    pub fn add_pin(&mut self, unit: u32, change: &PinChange) -> Result<NodeId, Wrong> {
        self.together("Add a pin", |s| s.new_pin(unit, change))
    }

    fn new_pin(&mut self, unit: u32, change: &PinChange) -> Result<NodeId, Wrong> {
        let number = change.number.clone().unwrap_or_else(|| self.next_number());
        let usual = Pin::new(&number, change.name.as_deref().unwrap_or_default());
        if self.numbered(&number).is_some() {
            return wrong(format!("Pin {number} is there already"));
        }
        let kind = match &change.kind {
            Some(kind) => kind_in_file(kind)?,
            None => usual.kind.in_file().to_owned(),
        };
        let pins = self.pins();
        let long = change.length.unwrap_or_else(|| pins.last().map_or(STEP, |p| p.length));
        let count = |side| pins.iter().filter(|p| p.side == side && p.unit == unit).count();
        let roomy = if count(Side::Right) < count(Side::Left) { Side::Right } else { Side::Left };
        let side = change.side.or(usual.side).unwrap_or(roomy);
        let (free, grown) = self.free(unit, side, long, None);
        let at = flip(change.at.unwrap_or(free));
        let grown = grown.filter(|_| change.at.is_none());
        let text = format!(
            "(pin {kind} {} (at {} {} {}) (length {}) (name \"\" (effects (font (size 1.27 1.27)))) \
             (number \"\" (effects (font (size 1.27 1.27)))))",
            change.look.as_deref().filter(|l| LOOKS.contains(l)).unwrap_or("line"),
            format_mm(at.x),
            format_mm(at.y),
            angle_of(side),
            format_mm(long)
        );
        let node = self.put("Add a pin", unit, &text)?;
        let own = PinChange {
            number: Some(number),
            name: Some(usual.name),
            is_hidden: change.is_hidden,
            ..PinChange::default()
        };
        self.change(&[node], &own)?;
        if let Some((body, by)) = grown {
            self.grow(unit, &body, by)?;
        }
        Ok(node)
    }

    pub fn add_shape(&mut self, unit: u32, shape: &NewShape) -> Result<NodeId, Wrong> {
        self.together("Draw", |s| s.new_shape(unit, shape))
    }

    fn new_shape(&mut self, unit: u32, shape: &NewShape) -> Result<NodeId, Wrong> {
        let xy = |p: Pt| format!("{} {}", format_mm(p.x), format_mm(p.y.saturating_neg()));
        let line = "(stroke (width 0.254) (type default)) (fill (type none))";
        let text = match shape {
            NewShape::Rectangle(a, b) if a.x == b.x || a.y == b.y => return wrong("This box has no size"),
            NewShape::Rectangle(a, b) => {
                let is_first = self.body(unit).is_none();
                // The first one is the body, which is filled like all others.
                let fill = if is_first { "background" } else { "none" };
                let line = line.replace("none", fill);
                format!("(rectangle (start {}) (end {}) {line})", xy(*a), xy(*b))
            }
            NewShape::Circle(m, on) => {
                let radius = f64::from(on.x - m.x).hypot(f64::from(on.y - m.y)).round() as i32;
                if radius == 0 {
                    return wrong("This circle has no size");
                }
                format!("(circle (center {}) (radius {}) {line})", xy(*m), format_mm(radius))
            }
            NewShape::Arc(a, m, b) => format!("(arc (start {}) (mid {}) (end {}) {line})", xy(*a), xy(*m), xy(*b)),
            NewShape::Line(all) if all.len() < 2 => return wrong("A line has two ends"),
            NewShape::Line(all) => {
                let points: String = all.iter().map(|p| format!("(xy {})", xy(*p))).collect();
                format!("(polyline (pts {points}) {line})")
            }
            NewShape::Text(_, text) if text.trim().is_empty() => return wrong("There is no text"),
            NewShape::Text(at, _) => format!("(text \"\" (at {} 0) (effects (font (size 1.27 1.27))))", xy(*at)),
        };
        let node = self.put("Draw", unit, &text)?;
        if let NewShape::Text(_, text) = shape {
            self.set_words(node, text)?;
        }
        Ok(node)
    }

    /// Other words for a text.
    pub fn set_words(&mut self, node: NodeId, text: &str) -> Result<(), Wrong> {
        self.draft.step("Change a text", |doc| {
            let Some(a) = doc.arg(node, 0) else { return wrong("This is no text") };
            doc.set_str(a, text);
            Ok(())
        })
    }

    /// Moves one point of a shape.
    pub fn move_point(&mut self, node: NodeId, index: usize, to: Pt) -> Result<(), Wrong> {
        let Some(mark) = self.marks().into_iter().find(|m| m.node == node) else {
            return wrong("This shape is gone");
        };
        let mut points = mark.points.clone();
        let Some(point) = points.get_mut(index) else { return wrong("This shape has no such point") };
        *point = to;
        self.draft.step("Change a shape", |doc| {
            write_points(doc, &mark, &points);
            Ok(())
        })
    }

    pub fn shift(&mut self, nodes: &[NodeId], by: Pt) -> Result<(), Wrong> {
        let (pins, marks) = (self.pins(), self.marks());
        self.draft.step("Move", |doc| {
            for p in pins.iter().filter(|p| nodes.contains(&p.node)) {
                if let Some(at) = doc.find(p.node, "at") {
                    set_point(doc, at, flip(p.at + by));
                }
            }
            for m in marks.iter().filter(|m| nodes.contains(&m.node)) {
                let to: Vec<Pt> = m.points.iter().map(|p| *p + by).collect();
                write_points(doc, m, &to);
            }
            Ok(())
        })
    }

    /// Turns pins and shapes to the left by a quarter, around their middle on the grid.
    pub fn turn(&mut self, nodes: &[NodeId]) -> Result<(), Wrong> {
        let mut pins = self.pins();
        let mut marks = self.marks();
        pins.retain(|p| nodes.contains(&p.node));
        marks.retain(|m| nodes.contains(&m.node));
        let all = || pins.iter().map(|p| p.at).chain(marks.iter().flat_map(|m| m.points.iter().copied()));
        let Some(first) = all().next() else { return Ok(()) };
        let (low, high) = all().fold((first, first), |(l, h), p| {
            (pt(l.x.min(p.x), l.y.min(p.y)), pt(h.x.max(p.x), h.y.max(p.y)))
        });
        let snap = |a: i32, b: i32| (a / 2 + b / 2).div_euclid(GRID) * GRID;
        let middle = pt(snap(low.x, high.x), snap(low.y, high.y));
        let turn = |p: Pt| {
            let d = p - middle;
            middle + pt(d.y, d.x.saturating_neg())
        };
        self.draft.step("Turn", |doc| {
            for p in &pins {
                if let Some(at) = doc.find(p.node, "at") {
                    set_point(doc, at, flip(turn(p.at)));
                }
                set_number(doc, p.node, "at", 2, angle_of(turned(p.side)));
            }
            for m in &marks {
                let mut to: Vec<Pt> = m.points.iter().map(|p| turn(*p)).collect();
                if m.what == "circle" {
                    to[1] = to[0] + (m.points[1] - m.points[0]);
                }
                write_points(doc, m, &to);
            }
            Ok(())
        })
    }

    pub fn remove(&mut self, nodes: &[NodeId]) -> Result<(), Wrong> {
        let pieces = self.pieces();
        self.draft.step("Delete", |doc| {
            for (piece, _) in &pieces {
                doc.remove_where(*piece, |_, c| nodes.contains(&c));
            }
            Ok(())
        })
    }

    /// Exchanges the numbers of two pins, as when names were read in the wrong order.
    pub fn swap(&mut self, a: NodeId, b: NodeId) -> Result<(), Wrong> {
        let (Some(one), Some(other)) = (self.pin(a), self.pin(b)) else { return wrong("Choose two pins") };
        self.draft.step("Swap two pins", |doc| {
            set_text(doc, a, "number", &other.number);
            set_text(doc, b, "number", &one.number);
            Ok(())
        })
    }

    /// Draws box and pins anew, each pin where one expects it. Shapes that were drawn by hand go.
    pub fn arrange(&mut self) -> Result<(), Wrong> {
        self.together("Arrange", Self::arrange_all)
    }

    fn arrange_all(&mut self) -> Result<(), Wrong> {
        let old = self.pins();
        if old.iter().any(|p| p.body > 1) {
            return wrong("This symbol can be drawn in two ways. Arrange it by hand");
        }
        let doc = self.doc();
        let pin = |p: &SymbolPin| {
            let mut new = Pin::with_kind(&p.number, &p.name, Kind::read(&p.kind));
            new.name.clone_from(&p.name);
            let others = doc.find_all(p.node, "alternate").filter_map(|a| doc.arg(a, 0));
            new.alternates = others.map(|a| doc.text(a).into_owned()).collect();
            new
        };
        let made = Symbol { name: self.name(), pins: old.iter().map(pin).collect(), ..Symbol::default() };
        let made = made.make().map_err(|e| Wrong(e.0))?;
        let new = Doc::parse(made.text).map_err(|e| Wrong(e.to_string()))?;
        let (symbol, pieces) = (self.symbol, self.pieces());
        let from = new.find(new.root(), "symbol").ok_or(Wrong("There is no symbol".to_owned()))?;
        self.draft.step("Arrange", |doc| {
            doc.remove_where(symbol, |_, c| pieces.iter().any(|(s, _)| *s == c));
            for piece in new.find_all(from, "symbol") {
                let piece = doc.import(&new, piece);
                doc.append(symbol, piece);
            }
            Ok(())
        })?;
        // Forms and rare kinds are not known to the one that draws.
        let kept: HashMap<&str, &SymbolPin> = old.iter().map(|p| (&*p.number, p)).collect();
        for pin in self.pins() {
            let Some(was) = kept.get(&*pin.number) else { continue };
            let change = PinChange {
                look: (was.look != pin.look).then(|| was.look.clone()),
                kind: OTHERS.contains(&&*was.kind).then(|| was.kind.clone()),
                ..PinChange::default()
            };
            if change != PinChange::default() {
                self.change(&[pin.node], &change)?;
            }
        }
        Ok(())
    }

    /// What is wrong with it, as far as one can see without the data sheet.
    pub fn mistakes(&self) -> Vec<Mistake> {
        let mut out = Vec::new();
        let pins = self.pins();
        if pins.is_empty() {
            out.push(Mistake { text: "There are no pins yet".to_owned(), at: Vec::new(), is_bad: true });
        }
        let mut add = |text: String, at: Vec<NodeId>, is_bad| out.push(Mistake { text, at, is_bad });
        let is_same_drawing = |a: &SymbolPin, b: &SymbolPin| a.body == b.body || a.body * b.body == 0;
        for (i, a) in pins.iter().enumerate() {
            // A pin that several units share is drawn in each of them.
            let is_shared = |b: &SymbolPin| a.unit != b.unit && a.name == b.name;
            let is_twice = |b: &&SymbolPin| b.number == a.number && is_same_drawing(a, b) && !is_shared(b);
            if a.number.trim().is_empty() {
                add(format!("The pin {} has no number", shown(&a.name)), vec![a.node], true);
            } else if let Some(b) = pins[..i].iter().find(is_twice) {
                add(format!("Two pins have the number {}", a.number), vec![b.node, a.node], true);
            }
            if a.at.x % GRID != 0 || a.at.y % GRID != 0 {
                add(format!("Wires can't meet pin {}: it is off the grid", a.number), vec![a.node], true);
            }
            let is_joined = |b: &&SymbolPin| {
                let is_together = b.unit == a.unit || b.unit * a.unit == 0;
                b.at == a.at && is_together && is_same_drawing(a, b) && b.name != a.name
            };
            if a.kind != "no_connect"
                && let Some(b) = pins[..i].iter().find(is_joined).filter(|b| b.kind != "no_connect")
            {
                let text = format!("The pins {} and {} lie on each other, so a wire joins them", b.number, a.number);
                add(text, vec![b.node, a.node], true);
            }
            if a.kind == "unspecified" {
                add(format!("Nobody said what kind of pin {} is", a.number), vec![a.node], false);
            }
        }
        out.sort_by_key(|m| !m.is_bad);
        out
    }
}

/// A name for people. Some pins have none.
pub(crate) fn shown(name: &str) -> &str {
    if name.is_empty() { "without a name" } else { name }
}
