//! Pads and shapes of one footprint, changed by hand. Places are in nanometres, with y down as in the
//! file.

use crate::history::{Draft, length, number, point, set_number, set_point, set_text, text_of};
use crate::{Mistake, Wrong, wrong};
use ecad_geom::{Pt, format_mm, pt};
use ecad_sexpr::{Doc, NodeId};
use std::collections::HashSet;

/// Closer pads are hard to make.
const CLOSE: f64 = 100_000.0;
/// Between the outermost of a part and its courtyard.
const COURT: i32 = 250_000;
const SHAPES: [&str; 4] = ["roundrect", "rect", "circle", "oval"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PadKind {
    /// Copper on one side.
    Surface,
    /// A hole with copper in it.
    Through,
    /// A hole without copper.
    Hole,
    /// Copper without paste, such as a contact at the edge.
    Edge,
}

impl PadKind {
    pub const ALL: [PadKind; 4] = [PadKind::Surface, PadKind::Through, PadKind::Hole, PadKind::Edge];

    pub fn in_file(self) -> &'static str {
        match self {
            PadKind::Surface => "smd",
            PadKind::Through => "thru_hole",
            PadKind::Hole => "np_thru_hole",
            PadKind::Edge => "connect",
        }
    }

    pub fn read(word: &str) -> Option<PadKind> {
        PadKind::ALL.into_iter().find(|k| k.in_file() == word)
    }

    pub fn has_hole(self) -> bool {
        matches!(self, PadKind::Through | PadKind::Hole)
    }

    fn layers(self, is_back: bool) -> &'static [&'static str] {
        match (self, is_back) {
            (PadKind::Surface, false) => &["F.Cu", "F.Mask", "F.Paste"],
            (PadKind::Surface, true) => &["B.Cu", "B.Mask", "B.Paste"],
            (PadKind::Edge, false) => &["F.Cu", "F.Mask"],
            (PadKind::Edge, true) => &["B.Cu", "B.Mask"],
            _ => &["*.Cu", "*.Mask"],
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct FootPad {
    pub node: NodeId,
    pub number: String,
    pub kind: PadKind,
    /// `roundrect`, `rect`, `circle`, `oval`, or one that is only kept.
    pub shape: String,
    pub at: Pt,
    pub angle: f64,
    pub size: Pt,
    pub drill: Option<Pt>,
    /// Radius of the corners, as part of the shorter side.
    pub round: f64,
    pub layers: Vec<String>,
}

type Corner = [f64; 2];

fn float(p: Pt) -> Corner {
    [f64::from(p.x), f64::from(p.y)]
}

impl FootPad {
    pub fn is_back(&self) -> bool {
        self.layers.iter().any(|l| l == "B.Cu") && !self.layers.iter().any(|l| l == "F.Cu")
    }

    pub fn has_copper(&self) -> bool {
        self.kind != PadKind::Hole && self.layers.iter().any(|l| l.ends_with(".Cu"))
    }

    fn shares_side(&self, other: &FootPad) -> bool {
        self.kind.has_hole() || other.kind.has_hole() || self.is_back() == other.is_back()
    }

    fn turned(&self, [x, y]: Corner) -> Corner {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        [f64::from(self.at.x) + x * cos + y * sin, f64::from(self.at.y) - x * sin + y * cos]
    }

    fn rounded(&self, [w, h]: Corner, r: f64) -> Vec<Corner> {
        let corners = [(1.0, 1.0, 0), (-1.0, 1.0, 1), (-1.0, -1.0, 2), (1.0, -1.0, 3)];
        let steps = if r > 0.0 { 8 } else { 0 };
        let mut out = Vec::new();
        for (sx, sy, quarter) in corners {
            for i in 0..=steps {
                let turn = f64::from(quarter) + if steps > 0 { f64::from(i) / f64::from(steps) } else { 0.5 };
                let (sin, cos) = (turn * std::f64::consts::FRAC_PI_2).sin_cos();
                out.push(self.turned([sx * (w / 2.0 - r) + r * cos, sy * (h / 2.0 - r) + r * sin]));
            }
        }
        out
    }

    /// The corners of its copper, rounded ones in small steps.
    pub fn outline(&self) -> Vec<Corner> {
        let size = float(self.size);
        let short = size[0].min(size[1]);
        match &*self.shape {
            "circle" => self.rounded([size[0]; 2], size[0] / 2.0),
            "oval" => self.rounded(size, short / 2.0),
            "roundrect" => self.rounded(size, short * self.round.clamp(0.0, 0.5)),
            _ => self.rounded(size, 0.0),
        }
    }

    /// The edge of its hole.
    pub fn hole(&self) -> Option<Vec<Corner>> {
        let size = float(self.drill?);
        Some(self.rounded(size, size[0].min(size[1]) / 2.0))
    }
}

/// Something that is drawn or written.
#[derive(Clone, PartialEq, Debug)]
pub struct FootMark {
    pub node: NodeId,
    /// `line`, `rect`, `circle`, `arc`, `poly` or `text`.
    pub what: &'static str,
    pub layer: String,
    /// Of a circle its middle and a place on it, of an arc its start, a place on it and its end.
    pub points: Vec<Pt>,
    pub width: i32,
    pub is_filled: bool,
    pub text: Option<String>,
    /// The number or the value of the part. It can be moved, but the part needs it.
    pub is_needed: bool,
}

/// What to change about pads. What is `None` stays.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PadChange {
    pub number: Option<String>,
    pub at: Option<Pt>,
    pub size: Option<Pt>,
    pub shape: Option<String>,
    pub kind: Option<PadKind>,
    pub angle: Option<f64>,
    pub drill: Option<Pt>,
    pub round: Option<f64>,
    pub is_back: Option<bool>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum FootShape {
    Line(Pt, Pt),
    Rectangle(Pt, Pt),
    /// Its middle, and a place on its line.
    Circle(Pt, Pt),
    /// Start, a place on it, and end.
    Arc(Pt, Pt, Pt),
    Area(Vec<Pt>),
    Text(Pt, String),
}

pub struct FootprintDraft {
    pub draft: Draft,
}

fn read_pad(doc: &Doc, node: NodeId) -> Option<FootPad> {
    let word = |i| doc.arg(node, i).map(|a| doc.text(a).into_owned());
    let at = doc.find(node, "at")?;
    let drill = doc.find(node, "drill").and_then(|d| {
        let is_long = doc.arg(d, 0).is_some_and(|a| doc.text(a) == "oval");
        let from = usize::from(is_long);
        let x = length(doc, d, from)?;
        let y = if is_long { length(doc, d, from + 1).unwrap_or(x) } else { x };
        Some(pt(x, y))
    });
    let layers = doc.find(node, "layers").map(|l| doc.args(l).map(|a| doc.text(a).into_owned()).collect());
    Some(FootPad {
        node,
        number: word(0)?,
        kind: PadKind::read(&word(1)?)?,
        shape: word(2)?,
        at: pt(length(doc, at, 0)?, length(doc, at, 1)?),
        angle: number(doc, at, 2).unwrap_or(0.0),
        size: point(doc, node, "size")?,
        drill,
        round: doc.find(node, "roundrect_rratio").and_then(|r| number(doc, r, 0)).unwrap_or(0.25),
        layers: layers.unwrap_or_default(),
    })
}

fn read_mark(doc: &Doc, node: NodeId) -> Option<FootMark> {
    let at = |head| point(doc, node, head);
    let word = |i| doc.arg(node, i).map(|a| doc.text(a).into_owned());
    let (mut text, mut is_needed) = (None, false);
    let (what, points) = match doc.head(node)? {
        "fp_line" => ("line", vec![at("start")?, at("end")?]),
        "fp_rect" => ("rect", vec![at("start")?, at("end")?]),
        "fp_circle" => ("circle", vec![at("center")?, at("end")?]),
        "fp_arc" => ("arc", vec![at("start")?, at("mid")?, at("end")?]),
        "fp_poly" => {
            let list = doc.find(node, "pts")?;
            let xy = |p| Some(pt(length(doc, p, 0)?, length(doc, p, 1)?));
            ("poly", doc.find_all(list, "xy").filter_map(xy).collect())
        }
        "fp_text" => {
            // In older files the number and the value of the part are texts, too.
            is_needed = word(0)? != "user";
            text = word(1);
            ("text", vec![at("at")?])
        }
        "property" if ["Reference", "Value"].contains(&&*word(0)?) => {
            if crate::history::is_on(doc, node, "hide") {
                return None;
            }
            is_needed = true;
            text = word(1);
            ("text", vec![at("at")?])
        }
        _ => return None,
    };
    let stroke = doc.find(node, "stroke").unwrap_or(node);
    Some(FootMark {
        node,
        what,
        layer: text_of(doc, node, "layer")?,
        points,
        width: doc.find(stroke, "width").and_then(|w| length(doc, w, 0)).unwrap_or(0),
        is_filled: text_of(doc, node, "fill").is_some_and(|f| f == "yes" || f == "solid"),
        text,
        is_needed,
    })
}

fn write_points(doc: &mut Doc, mark: &FootMark, to: &[Pt]) {
    let heads: &[&str] = match mark.what {
        "line" | "rect" => &["start", "end"],
        "circle" => &["center", "end"],
        "arc" => &["start", "mid", "end"],
        "text" => &["at"],
        _ => {
            let Some(list) = doc.find(mark.node, "pts") else { return };
            let points: Vec<NodeId> = doc.find_all(list, "xy").collect();
            points.into_iter().zip(to).for_each(|(p, at)| set_point(doc, p, *at));
            return;
        }
    };
    for (head, at) in heads.iter().zip(to) {
        if let Some(list) = doc.find(mark.node, head) {
            set_point(doc, list, *at);
        }
    }
}

/// How far two convex areas are apart, or 0 if they touch.
fn apart(a: &[Corner], b: &[Corner]) -> f64 {
    let edges = |p: &[Corner]| -> Vec<[Corner; 2]> { (0..p.len()).map(|i| [p[i], p[(i + 1) % p.len()]]).collect() };
    let (one, other) = (edges(a), edges(b));
    let is_between = |[p, q]: &[Corner; 2]| {
        let normal = [q[1] - p[1], p[0] - q[0]];
        let range = |all: &[Corner]| {
            let along = all.iter().map(|c| c[0] * normal[0] + c[1] * normal[1]);
            along.fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)))
        };
        let ((al, ah), (bl, bh)) = (range(a), range(b));
        ah < bl || bh < al
    };
    if !one.iter().chain(&other).any(is_between) {
        return 0.0;
    }
    let to_line = |c: &Corner, [p, q]: &[Corner; 2]| {
        let d = [q[0] - p[0], q[1] - p[1]];
        let long = d[0] * d[0] + d[1] * d[1];
        let t = if long > 0.0 { ((c[0] - p[0]) * d[0] + (c[1] - p[1]) * d[1]) / long } else { 0.0 };
        let t = t.clamp(0.0, 1.0);
        (c[0] - p[0] - t * d[0]).hypot(c[1] - p[1] - t * d[1])
    };
    let least = |points: &[Corner], edges: &[[Corner; 2]]| {
        points.iter().flat_map(|p| edges.iter().map(|e| to_line(p, e))).fold(f64::MAX, f64::min)
    };
    least(a, &other).min(least(b, &one))
}

impl FootprintDraft {
    pub fn read(text: &str) -> Result<FootprintDraft, Wrong> {
        let doc = Doc::parse(text).map_err(|e| Wrong(e.to_string()))?;
        if !matches!(doc.head(doc.root()), Some("footprint" | "module")) {
            return wrong("There is no footprint in this file");
        }
        Ok(FootprintDraft { draft: Draft::new(doc) })
    }

    fn doc(&self) -> &Doc {
        &self.draft.doc
    }

    fn together<T>(&mut self, name: &str, work: impl FnOnce(&mut Self) -> Result<T, Wrong>) -> Result<T, Wrong> {
        let depth = self.draft.depth();
        let result = work(self);
        self.draft.as_one(depth, name, result)
    }

    pub fn name(&self) -> String {
        let doc = self.doc();
        let own = doc.arg(doc.root(), 0).map(|a| doc.text(a).into_owned()).unwrap_or_default();
        own.rsplit(':').next().unwrap_or_default().to_owned()
    }

    pub fn description(&self) -> String {
        text_of(self.doc(), self.doc().root(), "descr").unwrap_or_default()
    }

    pub fn pads(&self) -> Vec<FootPad> {
        let doc = self.doc();
        doc.find_all(doc.root(), "pad").filter_map(|p| read_pad(doc, p)).collect()
    }

    pub fn marks(&self) -> Vec<FootMark> {
        let doc = self.doc();
        doc.args(doc.root()).filter_map(|n| read_mark(doc, n)).collect()
    }

    pub fn rename(&mut self, name: &str) -> Result<(), Wrong> {
        let name = name.trim();
        if name.is_empty() {
            return wrong("The footprint needs a name");
        }
        if name.contains([':', '/', '\\', '"', '<', '>', '|', '*', '?']) {
            return wrong("The name becomes the name of a file, so it can't have any of : / \\ \" < > | * ?");
        }
        let old = self.name();
        self.draft.step("Rename", |doc| {
            let root = doc.root();
            if let Some(a) = doc.arg(root, 0) {
                doc.set_str(a, name);
            }
            let all: Vec<NodeId> = doc.find_all(root, "property").collect();
            for p in all {
                let is_value = doc.arg(p, 0).is_some_and(|a| doc.text(a) == "Value");
                if let Some(value) = doc.arg(p, 1).filter(|v| is_value && doc.text(*v) == old) {
                    doc.set_str(value, name);
                }
            }
            Ok(())
        })
    }

    pub fn describe(&mut self, text: &str) -> Result<(), Wrong> {
        self.draft.step("Change a text", |doc| {
            let root = doc.root();
            set_text(doc, root, "descr", text);
            Ok(())
        })
    }

    pub fn change(&mut self, pads: &[NodeId], change: &PadChange) -> Result<(), Wrong> {
        let mut to: Vec<FootPad> = self.pads();
        to.retain(|p| pads.contains(&p.node));
        for p in &mut to {
            apply(p, change)?;
        }
        self.draft.step("Change pads", |doc| {
            to.iter().for_each(|p| write_pad(doc, p, change));
            Ok(())
        })
    }

    /// The number after the highest one.
    pub fn next_number(&self) -> String {
        let highest = self.pads().iter().filter_map(|p| p.number.parse::<u32>().ok()).max();
        (highest.unwrap_or(0) + 1).to_string()
    }

    /// Adds a pad that looks like the last one, unless something else is said.
    pub fn add_pad(&mut self, change: &PadChange) -> Result<NodeId, Wrong> {
        let last = self.pads().pop();
        let is_hole = change.kind.or(last.as_ref().map(|p| p.kind)) == Some(PadKind::Hole);
        let mut new = last.unwrap_or(FootPad {
            node: self.doc().root(),
            number: String::new(),
            kind: PadKind::Surface,
            shape: "roundrect".to_owned(),
            at: Pt::default(),
            angle: 0.0,
            size: pt(1_000_000, 1_000_000),
            drill: None,
            round: 0.25,
            layers: Vec::new(),
        });
        // Forms that are only kept can't be made anew.
        if !SHAPES.contains(&&*new.shape) {
            "rect".clone_into(&mut new.shape);
        }
        new.number = if is_hole { String::new() } else { self.next_number() };
        apply(&mut new, change)?;
        let is_back = new.is_back();
        new.layers = new.kind.layers(is_back).iter().map(|l| (*l).to_owned()).collect();
        let layers: String = new.layers.iter().map(|l| format!(" \"{l}\"")).collect();
        let text = format!(
            "(pad \"\" {} {} (at 0 0) (size 1 1) (layers{layers}))",
            new.kind.in_file(),
            new.shape
        );
        let all = PadChange {
            number: Some(new.number.clone()),
            at: Some(new.at),
            size: Some(new.size),
            shape: Some(new.shape.clone()),
            kind: None,
            angle: Some(new.angle),
            drill: new.drill,
            round: Some(new.round),
            is_back: None,
        };
        self.draft.step("Add a pad", |doc| {
            let node = doc.new_from_text(&text).map_err(|e| Wrong(e.to_string()))?;
            let last = doc.find_all(doc.root(), "pad").last();
            match last {
                Some(last) => doc.insert_after(last, node),
                None => doc.append(doc.root(), node),
            }
            write_pad(doc, &FootPad { node, ..new }, &all);
            Ok(node)
        })
    }

    /// Adds copies of a pad in a row, each a step further, with the next numbers.
    pub fn row(&mut self, pad: NodeId, copies: u32, step: Pt) -> Result<Vec<NodeId>, Wrong> {
        let Some(first) = self.pads().into_iter().find(|p| p.node == pad) else { return wrong("Choose a pad first") };
        if !(1..=500).contains(&copies) {
            return wrong("A row can have 1 to 500 more pads");
        }
        if step == pt(0, 0) {
            return wrong("The pads would all lie on each other");
        }
        let taken: HashSet<String> = self.pads().into_iter().map(|p| p.number).collect();
        let start: Option<u32> = first.number.parse().ok();
        self.together("Add a row of pads", |s| {
            let mut out = Vec::new();
            for i in 1..=copies {
                let number = match start {
                    Some(n) => (n + i).to_string(),
                    None if first.number.is_empty() => String::new(),
                    None => return wrong("Counting on needs a number at the first pad"),
                };
                if !number.is_empty() && taken.contains(&number) {
                    return wrong(format!("Pad {number} is there already"));
                }
                let n = i as i32;
                let by = step.x.checked_mul(n).zip(step.y.checked_mul(n));
                let Some((x, y)) = by else { return wrong("This row is too long") };
                let change = PadChange {
                    number: Some(number),
                    at: Some(first.at + pt(x, y)),
                    size: Some(first.size),
                    shape: Some(first.shape.clone()).filter(|f| SHAPES.contains(&&**f)),
                    kind: Some(first.kind),
                    angle: Some(first.angle),
                    drill: first.drill,
                    round: Some(first.round),
                    is_back: Some(first.is_back()),
                };
                out.push(s.add_pad(&change)?);
            }
            Ok(out)
        })
    }

    pub fn add_shape(&mut self, layer: &str, width: i32, shape: &FootShape) -> Result<NodeId, Wrong> {
        let xy = |p: Pt| format!("{} {}", format_mm(p.x), format_mm(p.y));
        let line = format!("(stroke (width {}) (type solid))", format_mm(width));
        let size = if layer.ends_with(".Fab") { "0.5" } else { "1" };
        let text = match shape {
            FootShape::Line(a, b) | FootShape::Rectangle(a, b) | FootShape::Circle(a, b) if a == b => {
                return wrong("This has no size");
            }
            FootShape::Line(a, b) => format!("(fp_line (start {}) (end {}) {line}", xy(*a), xy(*b)),
            FootShape::Rectangle(a, b) => format!("(fp_rect (start {}) (end {}) {line} (fill no)", xy(*a), xy(*b)),
            FootShape::Circle(m, on) => format!("(fp_circle (center {}) (end {}) {line} (fill no)", xy(*m), xy(*on)),
            FootShape::Arc(a, m, b) => format!("(fp_arc (start {}) (mid {}) (end {}) {line}", xy(*a), xy(*m), xy(*b)),
            FootShape::Area(all) if all.len() < 3 => return wrong("An area has three corners or more"),
            FootShape::Area(all) => {
                let points: String = all.iter().map(|p| format!("(xy {})", xy(*p))).collect();
                format!("(fp_poly (pts {points}) {line} (fill yes)")
            }
            FootShape::Text(_, text) if text.trim().is_empty() => return wrong("There is no text"),
            FootShape::Text(at, _) => {
                format!("(fp_text user \"\" (at {} 0) (effects (font (size {size} {size}) (thickness 0.15)))", xy(*at))
            }
        };
        let words = if let FootShape::Text(_, text) = shape { Some(text) } else { None };
        self.draft.step("Draw", |doc| {
            let node = doc.new_from_text(&format!("{text})")).map_err(|e| Wrong(e.to_string()))?;
            set_text(doc, node, "layer", layer);
            if let (Some(words), Some(a)) = (words, doc.arg(node, 1)) {
                doc.set_str(a, words);
            }
            // Before the pads, where such files have them.
            let root = doc.root();
            let before = doc.args(root).take_while(|n| doc.head(*n) != Some("pad")).last();
            match before {
                Some(last) => doc.insert_after(last, node),
                None => doc.append(root, node),
            }
            Ok(node)
        })
    }

    pub fn set_words(&mut self, node: NodeId, text: &str) -> Result<(), Wrong> {
        self.draft.step("Change a text", |doc| {
            let Some(a) = doc.arg(node, 1).filter(|_| doc.head(node) == Some("fp_text")) else {
                return wrong("These words come from the part");
            };
            doc.set_str(a, text);
            Ok(())
        })
    }

    /// Puts shapes on another layer.
    pub fn set_layer(&mut self, nodes: &[NodeId], layer: &str) -> Result<(), Wrong> {
        let marks = self.marks();
        self.draft.step("Change the layer", |doc| {
            for m in marks.iter().filter(|m| nodes.contains(&m.node)) {
                set_text(doc, m.node, "layer", layer);
            }
            Ok(())
        })
    }

    pub fn set_width(&mut self, nodes: &[NodeId], width: i32) -> Result<(), Wrong> {
        let marks = self.marks();
        self.draft.step("Change the lines", |doc| {
            for m in marks.iter().filter(|m| nodes.contains(&m.node) && m.what != "text") {
                let list = doc.find(m.node, "stroke").unwrap_or(m.node);
                set_number(doc, list, "width", 0, &format_mm(width.max(0)));
            }
            Ok(())
        })
    }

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
        let (pads, marks) = (self.pads(), self.marks());
        self.draft.step("Move", |doc| {
            for p in pads.iter().filter(|p| nodes.contains(&p.node)) {
                if let Some(at) = doc.find(p.node, "at") {
                    set_point(doc, at, p.at + by);
                }
            }
            for m in marks.iter().filter(|m| nodes.contains(&m.node)) {
                let to: Vec<Pt> = m.points.iter().map(|p| *p + by).collect();
                write_points(doc, m, &to);
            }
            Ok(())
        })
    }

    /// Turns to the left by a quarter, around the common middle.
    pub fn turn(&mut self, nodes: &[NodeId]) -> Result<(), Wrong> {
        let (mut pads, mut marks) = (self.pads(), self.marks());
        pads.retain(|p| nodes.contains(&p.node));
        marks.retain(|m| nodes.contains(&m.node));
        let all = || pads.iter().map(|p| p.at).chain(marks.iter().flat_map(|m| m.points.iter().copied()));
        let Some(first) = all().next() else { return Ok(()) };
        let (low, high) =
            all().fold((first, first), |(l, h), p| (pt(l.x.min(p.x), l.y.min(p.y)), pt(h.x.max(p.x), h.y.max(p.y))));
        let middle = pt(low.x / 2 + high.x / 2, low.y / 2 + high.y / 2);
        let turn = |p: Pt| {
            let d = p - middle;
            middle + pt(d.y, d.x.saturating_neg())
        };
        let quarter = |a: f64| format!("{}", (a + 90.0).rem_euclid(360.0));
        self.draft.step("Turn", |doc| {
            for p in &pads {
                if let Some(at) = doc.find(p.node, "at") {
                    set_point(doc, at, turn(p.at));
                }
                set_number(doc, p.node, "at", 2, &quarter(p.angle));
            }
            for m in &marks {
                let to: Vec<Pt> = m.points.iter().map(|p| turn(*p)).collect();
                write_points(doc, m, &to);
                if m.what == "text" {
                    let angle = doc.find(m.node, "at").and_then(|a| number(doc, a, 2)).unwrap_or(0.0);
                    set_number(doc, m.node, "at", 2, &quarter(angle));
                }
            }
            Ok(())
        })
    }

    pub fn remove(&mut self, nodes: &[NodeId]) -> Result<(), Wrong> {
        if self.marks().iter().any(|m| m.is_needed && nodes.contains(&m.node)) {
            return wrong("The number and the value of the part stay. You can move them");
        }
        self.draft.step("Delete", |doc| {
            let root = doc.root();
            doc.remove_where(root, |_, c| nodes.contains(&c));
            Ok(())
        })
    }

    pub fn swap(&mut self, a: NodeId, b: NodeId) -> Result<(), Wrong> {
        let pads = self.pads();
        let number = |n| pads.iter().find(|p| p.node == n).map(|p| p.number.clone());
        let (Some(one), Some(other)) = (number(a), number(b)) else { return wrong("Choose two pads") };
        self.draft.step("Swap two pads", |doc| {
            for (pad, number) in [(a, other), (b, one)] {
                if let Some(old) = doc.arg(pad, 0) {
                    doc.set_str(old, &number);
                }
            }
            Ok(())
        })
    }

    /// Draws the room that the part needs: around all pads and its body, with a little air.
    pub fn courtyard(&mut self) -> Result<(), Wrong> {
        let (pads, marks) = (self.pads(), self.marks());
        let corners = pads.iter().flat_map(FootPad::outline);
        let body = marks.iter().filter(|m| m.layer.ends_with(".Fab") && m.what != "text");
        let body = body.flat_map(|m| match (m.what, &m.points[..]) {
            ("circle", &[c, on]) => {
                let (c, on) = (float(c), float(on));
                let r = (on[0] - c[0]).hypot(on[1] - c[1]);
                vec![[c[0] - r, c[1] - r], [c[0] + r, c[1] + r]]
            }
            (_, all) => all.iter().copied().map(float).collect(),
        });
        let all = corners.chain(body).fold(None, |all: Option<[f64; 4]>, [x, y]| {
            let [a, b, c, d] = all.unwrap_or([x, y, x, y]);
            Some([a.min(x), b.min(y), c.max(x), d.max(y)])
        });
        let Some([a, b, c, d]) = all else { return wrong("There is nothing yet to draw it around") };
        let low = |v: f64| ((v - f64::from(COURT)) / 1e4).floor() as i32 * 10_000;
        let high = |v: f64| ((v + f64::from(COURT)) / 1e4).ceil() as i32 * 10_000;
        let old: Vec<NodeId> = marks.iter().filter(|m| m.layer == "F.CrtYd").map(|m| m.node).collect();
        self.together("Draw the courtyard", |s| {
            s.remove(&old)?;
            let shape = FootShape::Rectangle(pt(low(a), low(b)), pt(high(c), high(d)));
            s.add_shape("F.CrtYd", 50_000, &shape).map(drop)
        })
    }

    /// What is wrong with it, as far as one can see without the data sheet.
    pub fn mistakes(&self) -> Vec<Mistake> {
        let mut out = Vec::new();
        let (pads, marks) = (self.pads(), self.marks());
        let mut add = |text: String, at: Vec<NodeId>, is_bad| out.push(Mistake { text, at, is_bad });
        if pads.is_empty() {
            add("There are no pads yet".to_owned(), Vec::new(), true);
        }
        let shapes: Vec<Vec<Corner>> = pads.iter().map(FootPad::outline).collect();
        let mm = |v: f64| format!("{}", (v / 1e4).round() / 100.0);
        for (i, a) in pads.iter().enumerate() {
            let name = if a.number.is_empty() { "without a number" } else { &a.number };
            if a.size.x <= 0 || a.size.y <= 0 {
                add(format!("The pad {name} has no size"), vec![a.node], true);
                continue;
            }
            match a.drill {
                None if a.kind.has_hole() => add(format!("The hole of pad {name} has no size"), vec![a.node], true),
                Some(d) if a.kind == PadKind::Through => {
                    let ring = (a.size.x - d.x).min(a.size.y - d.y) / 2;
                    if ring <= 0 {
                        add(format!("The hole of pad {name} leaves no copper around it"), vec![a.node], true);
                    } else if ring < 100_000 {
                        let text = format!("Pad {name} has only {} mm of copper around its hole", format_mm(ring));
                        add(text, vec![a.node], false);
                    }
                }
                _ => {}
            }
            if a.number.is_empty() && a.has_copper() {
                add("A pad has no number, so no pin can reach it".to_owned(), vec![a.node], false);
            }
            for (b, shape) in pads[..i].iter().zip(&shapes) {
                let is_copper = a.has_copper() && b.has_copper() && a.shares_side(b);
                let far = f64::from((a.at.x - b.at.x).abs().max((a.at.y - b.at.y).abs()));
                let reach = f64::from(a.size.x.max(a.size.y)) + f64::from(b.size.x.max(b.size.y));
                if !is_copper || a.number == b.number || far > reach + CLOSE {
                    continue;
                }
                let gap = apart(&shapes[i], shape);
                if gap <= 0.0 {
                    add(format!("The pads {} and {} touch", b.number, a.number), vec![b.node, a.node], true);
                } else if gap < CLOSE - 1.0 {
                    let text = format!(
                        "The pads {} and {} are only {} mm apart, which not every factory can make",
                        b.number,
                        a.number,
                        mm(gap)
                    );
                    add(text, vec![b.node, a.node], false);
                }
            }
        }
        let has = |layer: &str| marks.iter().any(|m| m.layer.ends_with(layer) && m.what != "text");
        if !pads.is_empty() && !has(".CrtYd") {
            add("Nothing says yet how much room the part needs".to_owned(), Vec::new(), false);
        }
        for m in marks.iter().filter(|m| m.layer == "F.SilkS" && m.what == "line") {
            let line = [float(m.points[0]), float(m.points[1])];
            let over = pads.iter().zip(&shapes).find(|(p, s)| {
                p.has_copper() && !p.is_back() && apart(s, &line) < f64::from(m.width) / 2.0
            });
            if let Some((p, _)) = over {
                add(format!("A printed line lies on pad {}", p.number), vec![m.node, p.node], false);
            }
        }
        out.sort_by_key(|m| !m.is_bad);
        out
    }
}

/// The pad as it will be. Fails if that makes no sense.
fn apply(p: &mut FootPad, change: &PadChange) -> Result<(), Wrong> {
    if let Some(kind) = change.kind.filter(|k| *k != p.kind) {
        p.kind = kind;
        if !kind.has_hole() {
            p.drill = None;
        }
        if kind == PadKind::Hole {
            p.number.clear();
        }
    }
    if let Some(shape) = &change.shape {
        if !SHAPES.contains(&&**shape) {
            return wrong(format!("{shape} is no shape of a pad. There are {}", SHAPES.join(", ")));
        }
        p.shape.clone_from(shape);
    }
    if let Some(size) = change.size {
        if size.x <= 0 || size.y <= 0 {
            return wrong("A pad needs a size above 0");
        }
        p.size = size;
    }
    if p.shape == "circle" {
        p.size.y = p.size.x;
    }
    if let Some(drill) = change.drill.filter(|_| p.kind.has_hole()) {
        if drill.x <= 0 || drill.y <= 0 {
            return wrong("A hole needs a size above 0");
        }
        p.drill = Some(drill);
    }
    if p.kind.has_hole() && p.drill.is_none() {
        let short = p.size.x.min(p.size.y);
        let part = if p.kind == PadKind::Hole { 1.0 } else { 0.6 };
        let hole = (f64::from(short) * part / 1e4).round() as i32 * 10_000;
        p.drill = Some(pt(hole.max(10_000), hole.max(10_000)));
    }
    if let Some(round) = change.round {
        if !(0.0..=0.5).contains(&round) {
            return wrong("Corners are rounded by 0 to 50 %");
        }
        p.round = round;
    }
    if let Some(number) = &change.number {
        number.trim().clone_into(&mut p.number);
    }
    p.at = change.at.unwrap_or(p.at);
    p.angle = change.angle.unwrap_or(p.angle).rem_euclid(360.0);
    if change.kind.is_some() || change.is_back.is_some() {
        let is_back = change.is_back.unwrap_or(p.is_back());
        p.layers = p.kind.layers(is_back).iter().map(|l| (*l).to_owned()).collect();
    }
    Ok(())
}

/// Writes what `change` names, as it is in `p`.
fn write_pad(doc: &mut Doc, p: &FootPad, change: &PadChange) {
    if (change.number.is_some() || change.kind.is_some())
        && let Some(a) = doc.arg(p.node, 0)
        && doc.text(a) != p.number
    {
        doc.set_str(a, &p.number);
    }
    for (i, word, is_new) in
        [(1, p.kind.in_file(), change.kind.is_some()), (2, &*p.shape, change.shape.is_some())]
    {
        if let Some(a) = doc.arg(p.node, i).filter(|a| is_new && doc.text(*a) != word) {
            doc.set_atom(a, word);
        }
    }
    if change.at.is_some()
        && let Some(at) = doc.find(p.node, "at")
    {
        set_point(doc, at, p.at);
    }
    if change.angle.is_some() {
        let has_angle = doc.find(p.node, "at").is_some_and(|a| doc.arg(a, 2).is_some());
        if has_angle || p.angle != 0.0 {
            set_number(doc, p.node, "at", 2, &format!("{}", p.angle));
        }
    }
    if (change.size.is_some() || change.shape.is_some())
        && let Some(size) = doc.find(p.node, "size")
    {
        set_point(doc, size, p.size);
    }
    if change.shape.is_some() || change.round.is_some() {
        if p.shape == "roundrect" {
            set_number(doc, p.node, "roundrect_rratio", 0, &format!("{}", p.round));
        } else {
            doc.remove_where(p.node, |d, c| d.head(c) == Some("roundrect_rratio"));
        }
    }
    if change.kind.is_some() || change.is_back.is_some() {
        let words: Vec<NodeId> = p.layers.iter().map(|l| doc.new_str(l)).collect();
        match doc.find(p.node, "layers") {
            Some(list) => {
                let old: Vec<NodeId> = doc.args(list).collect();
                doc.remove_where(list, |_, c| old.contains(&c));
                words.into_iter().for_each(|w| doc.append(list, w));
            }
            None => {
                let head = doc.new_atom("layers");
                let all: Vec<NodeId> = std::iter::once(head).chain(words).collect();
                let list = doc.new_list(&all);
                doc.append(p.node, list);
            }
        }
    }
    let was = doc.find(p.node, "drill");
    if p.drill.is_none() {
        doc.remove_where(p.node, |d, c| d.head(c) == Some("drill"));
    } else if let Some(d) = p.drill.filter(|_| was.is_none() || change.drill.is_some() || change.kind.is_some()) {
        let mut parts = vec![doc.new_atom("drill")];
        if d.x == d.y {
            parts.push(doc.new_atom(&format_mm(d.x)));
        } else {
            parts.extend(["oval".to_owned(), format_mm(d.x), format_mm(d.y)].map(|w| doc.new_atom(&w)));
        }
        // How far the copper is off the middle of the hole stays.
        if let Some(off) = was.and_then(|w| point(doc, w, "offset")) {
            let words = ["offset".to_owned(), format_mm(off.x), format_mm(off.y)].map(|w| doc.new_atom(&w));
            parts.push(doc.new_list(&words));
        }
        let new = doc.new_list(&parts);
        match was {
            Some(was) => {
                doc.insert_after(was, new);
                doc.remove_where(p.node, |_, c| c == was);
            }
            None => match doc.find(p.node, "size") {
                Some(size) => doc.insert_after(size, new),
                None => doc.append(p.node, new),
            },
        }
    }
}
