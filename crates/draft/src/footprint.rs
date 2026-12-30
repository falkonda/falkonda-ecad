//! The footprint of a part: its pads, its lines and texts, and what it says about the part.

use crate::history::{length, number, point, set_number, set_point, set_text, text_of};
use crate::picture::Picture;
use crate::{Draft, Mistake, Wrong, wrong};
use ecad_board::{Board, PadKind};
use ecad_geom::{Angle, Nm, Pt, Rect, format_mm, pt};
use ecad_sexpr::{Doc, NodeId, Style};

/// Files before this version are brought to a newer one when they are opened. Words and flags are the
/// same since then.
const PLAIN: u32 = 20_240_108;
/// The free room around a part, as KiCad's library has it for most.
pub const ROOM: Nm = 250_000;
/// Free rooms have their lines on this grid, as in KiCad's library.
const ROOM_GRID: Nm = 10_000;
/// Copper around a hole that no factory has trouble with.
const RING: Nm = 250_000;

/// The forms of pads, as files name them.
pub const SHAPES: [&str; 6] = ["roundrect", "rect", "circle", "oval", "trapezoid", "custom"];

/// A pad as it is in the file.
#[derive(Clone, PartialEq, Debug)]
pub struct DrawnPad {
    pub node: NodeId,
    pub number: String,
    pub kind: PadKind,
    /// One of [`SHAPES`].
    pub shape: String,
    pub at: Pt,
    /// In degrees, to the left.
    pub angle: f64,
    pub size: Pt,
    /// Width and height of the hole. Both are the same if it is round.
    pub hole: Option<Pt>,
    /// The part of the shorter side that a corner takes, from 0 to 0.5.
    pub round: f64,
    pub layers: Vec<String>,
    /// How much larger than the pad the opening of the mask is, if the pad says so.
    pub mask_margin: Option<Nm>,
    /// The same for solder paste. Mostly negative.
    pub paste_margin: Option<Nm>,
    pub clearance: Option<Nm>,
    pub join: Join,
}

impl DrawnPad {
    fn is_on(&self, kind: &str) -> bool {
        self.layers.iter().any(|l| l.ends_with(kind))
    }

    pub fn has_paste(&self) -> bool {
        self.is_on(".Paste")
    }

    /// Whether the mask has an opening, so that it can be soldered.
    pub fn is_open(&self) -> bool {
        self.is_on(".Mask")
    }

    pub fn has_copper(&self) -> bool {
        self.is_on(".Cu")
    }

    /// Only on the back of the board, seen from the part.
    pub fn is_back(&self) -> bool {
        !self.layers.is_empty() && self.layers.iter().all(|l| l.starts_with("B."))
    }
}

/// How a pad is joined to an area of copper.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Join {
    /// As the area says.
    #[default]
    Usual,
    Apart,
    /// By spokes, which are easy to solder.
    Spokes,
    Solid,
}

impl Join {
    fn read(word: &str) -> Join {
        match word {
            "0" => Join::Apart,
            "1" => Join::Spokes,
            "2" => Join::Solid,
            _ => Join::Usual,
        }
    }

    fn in_file(self) -> Option<&'static str> {
        match self {
            Join::Usual => None,
            Join::Apart => Some("0"),
            Join::Spokes => Some("1"),
            Join::Solid => Some("2"),
        }
    }
}

/// What is to be changed at a pad. The rest stays.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PadChange {
    pub number: Option<String>,
    pub kind: Option<PadKind>,
    pub shape: Option<String>,
    pub at: Option<Pt>,
    pub angle: Option<f64>,
    pub size: Option<Pt>,
    pub hole: Option<Pt>,
    pub round: Option<f64>,
    pub is_back: Option<bool>,
    pub has_paste: Option<bool>,
    pub is_open: Option<bool>,
    pub mask_margin: Option<Option<Nm>>,
    pub paste_margin: Option<Option<Nm>>,
    pub clearance: Option<Option<Nm>>,
    pub join: Option<Join>,
}

/// A line, a shape or a text of the footprint.
#[derive(Clone, PartialEq, Debug)]
pub struct Drawn {
    pub node: NodeId,
    /// `line`, `rect`, `circle`, `arc`, `poly`, `curve`, `text` or another word of the file.
    pub what: String,
    pub layer: String,
    /// Those that can be moved one by one. A circle has its middle and a place on its line.
    pub points: Vec<Pt>,
    /// Of the line, or of the pen of a text.
    pub width: Nm,
    pub is_filled: bool,
    pub text: Option<String>,
    /// `Reference` or `Value`, for texts that the board fills in.
    pub field: Option<String>,
    /// How high letters are.
    pub height: Nm,
    pub angle: f64,
    pub is_hidden: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum NewDrawing {
    Line(Pt, Pt),
    Rect(Pt, Pt),
    /// Its middle, and a place on its line.
    Circle(Pt, Pt),
    /// Start, a place on it, and end.
    Arc(Pt, Pt, Pt),
    Poly(Vec<Pt>),
    Text(Pt, String),
}

/// How pads are counted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    /// In the order they were given.
    Given,
    /// From the top left, down the left side and up the right one, as the pins of a chip.
    Around,
    /// Each row from left to right, from the top one down.
    Rows,
}

/// How the part is put on the board.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mounting {
    Surface,
    Through,
    /// Neither, such as a logo or a mounting hole.
    Other,
}

pub struct FootprintDraft {
    pub draft: Draft,
}

/// Words of a file that stand for a kind of pad.
pub(crate) fn kind_in_file(kind: PadKind) -> &'static str {
    match kind {
        PadKind::ThroughHole => "thru_hole",
        PadKind::Smd => "smd",
        PadKind::Connector => "connect",
        PadKind::NonComponent => "non_component",
        PadKind::Mechanical => "np_thru_hole",
    }
}

fn kind_of(word: &str) -> Option<PadKind> {
    let all =
        [PadKind::ThroughHole, PadKind::Smd, PadKind::Connector, PadKind::NonComponent, PadKind::Mechanical];
    all.into_iter().find(|k| kind_in_file(*k) == word)
}

/// The pen that KiCad's library uses on a layer.
pub fn usual_pen(layer: &str) -> Nm {
    match layer.rsplit('.').next().unwrap_or_default() {
        "SilkS" => 120_000,
        "CrtYd" | "Cuts" => 50_000,
        "Cu" => 200_000,
        _ => 100_000,
    }
}

fn degrees(angle: f64) -> String {
    let angle = angle.rem_euclid(360.0);
    let text = format!("{angle:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "360" { "0".to_owned() } else { text.to_owned() }
}

fn set_angle(doc: &mut Doc, node: NodeId, angle: f64) {
    if doc.find(node, "at").is_some_and(|at| doc.arg(at, 2).is_some() || angle != 0.0) {
        set_number(doc, node, "at", 2, &degrees(angle));
    }
}

fn read_text(doc: &mut Doc, text: &str) -> Result<NodeId, Wrong> {
    doc.new_from_text(text).map_err(|e| Wrong(e.to_string()))
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", ecad_sexpr::escape(text))
}

fn xy(p: Pt) -> String {
    format!("{} {}", format_mm(p.x), format_mm(p.y))
}

/// Parts of a footprint that have a place of their own.
pub(crate) fn is_thing(doc: &Doc, node: NodeId) -> bool {
    doc.head(node).is_some_and(|h| {
        let own = ["pad", "zone", "dimension", "table", "barcode", "image", "point"];
        own.contains(&h) || h.starts_with("fp_") || h == "property" && doc.find(node, "at").is_some()
    })
}

/// Does something to each place in a part of the file, in the coordinates of the footprint.
fn each_place(doc: &mut Doc, node: NodeId, to: &impl Fn(Pt) -> Pt) {
    let is_pad = doc.head(node) == Some("pad");
    let inside: Vec<NodeId> = doc.args(node).filter(|n| doc.head(*n).is_some()).collect();
    for n in inside {
        match doc.head(n) {
            Some("at" | "start" | "mid" | "end" | "center" | "xy") => {
                if let (Some(x), Some(y)) = (length(doc, n, 0), length(doc, n, 1)) {
                    set_point(doc, n, to(pt(x, y)));
                }
            }
            // What a pad is drawn with counts from the pad.
            _ if is_pad => {}
            Some("effects" | "stroke" | "uuid" | "layer" | "layers" | "model") => {}
            _ => each_place(doc, n, to),
        }
    }
}

fn read_pad(doc: &Doc, node: NodeId) -> Option<DrawnPad> {
    let word = |i| doc.arg(node, i).map(|a| doc.text(a).into_owned());
    let at = doc.find(node, "at")?;
    let hole = doc.find(node, "drill").and_then(|d| {
        let mut sizes = doc.args(d).filter_map(|a| ecad_geom::parse_mm(&doc.text(a)));
        let first = sizes.next().filter(|s| *s > 0)?;
        Some(pt(first, sizes.next().unwrap_or(first)))
    });
    let own = |head: &str| doc.find(node, head).and_then(|l| length(doc, l, 0));
    let layers = doc.find(node, "layers").map(|l| doc.args(l).map(|a| doc.text(a).into_owned()).collect());
    Some(DrawnPad {
        node,
        number: word(0)?,
        kind: kind_of(&word(1)?)?,
        shape: word(2)?,
        at: pt(length(doc, at, 0)?, length(doc, at, 1)?),
        angle: number(doc, at, 2).unwrap_or(0.0),
        size: point(doc, node, "size")?,
        hole,
        round: doc.find(node, "roundrect_rratio").and_then(|r| number(doc, r, 0)).unwrap_or(0.25),
        layers: layers.unwrap_or_default(),
        mask_margin: own("solder_mask_margin"),
        paste_margin: own("solder_paste_margin"),
        clearance: own("clearance"),
        join: text_of(doc, node, "zone_connect").map_or(Join::Usual, |w| Join::read(&w)),
    })
}

fn read_drawn(doc: &Doc, node: NodeId) -> Option<Drawn> {
    if !is_thing(doc, node) || doc.head(node) == Some("pad") {
        return None;
    }
    let head = doc.head(node)?;
    let at = |name| point(doc, node, name);
    let (mut text, mut field) = (None, None);
    let mut what = head.strip_prefix("fp_").unwrap_or(head);
    let points = match what {
        "line" | "rect" => vec![at("start")?, at("end")?],
        "circle" => vec![at("center")?, at("end")?],
        "arc" => vec![at("start")?, at("mid")?, at("end")?],
        "poly" | "curve" => {
            let all = doc.find(node, "pts")?;
            let xy = |p| Some(pt(length(doc, p, 0)?, length(doc, p, 1)?));
            doc.find_all(all, "xy").filter_map(xy).collect()
        }
        "property" => {
            let word = |i| doc.arg(node, i).map(|a| doc.text(a).into_owned());
            (field, text, what) = (word(0), word(1), "text");
            vec![at("at")?]
        }
        "text" => {
            let words = doc.args(node).filter(|a| doc.head(*a).is_none());
            text = words.last().map(|a| doc.text(a).into_owned());
            vec![at("at")?]
        }
        "text_box" => {
            text = doc.arg(node, 0).map(|a| doc.text(a).into_owned());
            match (at("start"), at("end")) {
                (Some(a), Some(b)) => vec![a, b],
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    };
    let font = doc.find(node, "effects").and_then(|e| doc.find(e, "font"));
    let of_font = |head: &str| font.and_then(|f| doc.find(f, head)).and_then(|l| length(doc, l, 0));
    let pen = doc.find(node, "stroke").unwrap_or(node);
    let pen = doc.find(pen, "width").and_then(|w| length(doc, w, 0));
    let on = |n| crate::history::is_on(doc, n, "hide");
    Some(Drawn {
        node,
        what: what.to_owned(),
        layer: text_of(doc, node, "layer").or_else(|| text_of(doc, node, "layers")).unwrap_or_default(),
        points,
        width: of_font("thickness").filter(|_| text.is_some()).or(pen).unwrap_or(0),
        is_filled: text_of(doc, node, "fill").is_some_and(|f| !matches!(&*f, "no" | "none")),
        text,
        field,
        height: of_font("size").unwrap_or(1_000_000),
        angle: doc.find(node, "at").and_then(|a| number(doc, a, 2)).unwrap_or(0.0),
        is_hidden: on(node) || doc.find(node, "effects").is_some_and(on),
    })
}

/// `A7` is `A` and 7, and `7` only has a number.
fn split_number(number: &str) -> Option<(&str, u32)> {
    let end = number.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    Some((&number[..end], number[end..].parse().ok()?))
}

/// The number of a pad that comes `by` later.
pub fn later(number: &str, by: i64) -> String {
    match split_number(number) {
        Some((letters, n)) => format!("{letters}{}", (i64::from(n) + by).max(0)),
        None => number.to_owned(),
    }
}

impl FootprintDraft {
    /// Takes the footprint of a library file.
    pub fn read(text: &str) -> Result<FootprintDraft, Wrong> {
        let doc = Doc::parse(text).map_err(|e| Wrong(e.to_string()))?;
        if !matches!(doc.head(doc.root()), Some("footprint" | "module")) {
            return wrong("There is no footprint in this file");
        }
        let version = doc.find(doc.root(), "version").and_then(|v| doc.text(doc.arg(v, 0)?).parse::<u32>().ok());
        let doc = if version.unwrap_or(0) < PLAIN { newer(&doc)? } else { doc };
        Ok(FootprintDraft { draft: Draft::new(doc) })
    }

    /// One with nothing but its name and the texts that all have.
    pub fn new(name: &str) -> FootprintDraft {
        let name = quoted(name);
        let field = |field: &str, text: &str, y: i32, layer: &str, more: &str| {
            format!(
                "(property \"{field}\" {text} (at 0 {y} 0) (layer \"{layer}\") {more} \
                 (effects (font (size 1 1) (thickness 0.15))))"
            )
        };
        let text = format!(
            "(footprint {name} (version {PLAIN}) (generator \"ecad\") (generator_version \"8.0\") (layer \"F.Cu\") \
             (descr \"\") (tags \"\") {} {} {} {} (attr smd))",
            field("Reference", "\"REF**\"", -3, "F.SilkS", ""),
            field("Value", &name, 3, "F.Fab", ""),
            field("Datasheet", "\"\"", 0, "F.Fab", "(hide yes)"),
            field("Description", "\"\"", 0, "F.Fab", "(hide yes)"),
        );
        let doc = Doc::parse(text).expect("brackets are in pairs");
        FootprintDraft { draft: Draft::new(doc) }
    }

    fn doc(&self) -> &Doc {
        &self.draft.doc
    }

    fn root(&self) -> NodeId {
        self.doc().root()
    }

    /// Several steps that a person sees as one. If one fails, none is done.
    fn together<T>(&mut self, name: &str, work: impl FnOnce(&mut Self) -> Result<T, Wrong>) -> Result<T, Wrong> {
        let depth = self.draft.depth();
        let result = work(self);
        self.draft.as_one(depth, name, result)
    }

    pub fn name(&self) -> String {
        let doc = self.doc();
        let name = doc.arg(self.root(), 0).map(|a| doc.text(a).into_owned()).unwrap_or_default();
        name.rsplit(':').next().unwrap_or_default().to_owned()
    }

    /// Another name. The value that only repeats it goes along.
    pub fn rename(&mut self, name: &str) -> Result<(), Wrong> {
        let (name, old) = (name.trim(), self.name());
        if name.is_empty() {
            return wrong("The footprint needs a name");
        }
        let value = self.drawn().into_iter().find(|d| d.field.as_deref() == Some("Value"));
        let value = value.filter(|v| v.text.as_deref() == Some(&*old));
        let root = self.root();
        self.draft.step("Rename", |doc| {
            if let Some(a) = doc.arg(root, 0) {
                doc.set_str(a, name);
            }
            if let Some(a) = value.and_then(|v| doc.arg(v.node, 1)) {
                doc.set_str(a, name);
            }
            Ok(())
        })
    }

    /// What it says about itself: `descr`, or `tags` for the words to find it.
    pub fn about(&self, head: &str) -> String {
        text_of(self.doc(), self.root(), head).unwrap_or_default()
    }

    pub fn set_about(&mut self, head: &str, text: &str) -> Result<(), Wrong> {
        let root = self.root();
        self.draft.step("Change a text", |doc| {
            if doc.find(root, head).is_some() {
                set_text(doc, root, head, text);
                return Ok(());
            }
            let new = read_text(doc, &format!("({head} {})", quoted(text)))?;
            match doc.find(root, "layer").or_else(|| doc.arg(root, 0)) {
                Some(before) => doc.insert_after(before, new),
                None => doc.append(root, new),
            }
            Ok(())
        })
    }

    /// The file of its 3D model, if it has one.
    pub fn model(&self) -> String {
        text_of(self.doc(), self.root(), "model").unwrap_or_default()
    }

    /// Gives it another 3D model, in the place of the first. Without a path there is none.
    pub fn set_model(&mut self, path: &str) -> Result<(), Wrong> {
        let (root, path) = (self.root(), path.trim());
        self.draft.step("Change the 3D model", |doc| {
            match doc.find(root, "model") {
                Some(old) if path.is_empty() => drop(doc.remove(root, old)),
                Some(old) => {
                    if let Some(a) = doc.arg(old, 0) {
                        doc.set_str(a, path);
                    }
                }
                None if path.is_empty() => {}
                None => {
                    let text = format!(
                        "(model {} (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0)))",
                        quoted(path)
                    );
                    let new = read_text(doc, &text)?;
                    doc.append(root, new);
                }
            }
            Ok(())
        })
    }

    pub fn mounting(&self) -> Mounting {
        let doc = self.doc();
        let Some(attr) = doc.find(self.root(), "attr") else { return Mounting::Other };
        let has = |word| doc.args(attr).any(|a| doc.text(a) == word);
        match () {
            _ if has("smd") => Mounting::Surface,
            _ if has("through_hole") => Mounting::Through,
            _ => Mounting::Other,
        }
    }

    pub fn set_mounting(&mut self, to: Mounting) -> Result<(), Wrong> {
        self.draft.step("Change how it is put on", |doc| {
            write_mounting(doc, to);
            Ok(())
        })
    }

    pub fn pads(&self) -> Vec<DrawnPad> {
        let doc = self.doc();
        doc.find_all(doc.root(), "pad").filter_map(|p| read_pad(doc, p)).collect()
    }

    pub fn drawn(&self) -> Vec<Drawn> {
        let doc = self.doc();
        doc.args(doc.root()).filter_map(|n| read_drawn(doc, n)).collect()
    }

    pub fn pad(&self, node: NodeId) -> Option<DrawnPad> {
        read_pad(self.doc(), node)
    }

    /// The pads with this number: a large one is often made of several.
    pub fn numbered(&self, number: &str) -> Vec<DrawnPad> {
        self.pads().into_iter().filter(|p| p.number == number).collect()
    }

    /// The number that the next pad gets.
    pub fn next_number(&self) -> String {
        let pads = self.pads();
        let last = pads.iter().rev().find_map(|p| Some((p, split_number(&p.number)?)));
        let Some((_, (letters, _))) = last else { return "1".to_owned() };
        let of_row = pads.iter().filter_map(|p| split_number(&p.number)).filter(|n| n.0 == letters);
        format!("{letters}{}", of_row.map(|n| n.1).max().unwrap_or(0) + 1)
    }

    /// Changes several pads in the same way.
    pub fn change(&mut self, pads: &[NodeId], change: &PadChange) -> Result<(), Wrong> {
        let all: Vec<DrawnPad> = pads.iter().filter_map(|n| self.pad(*n)).collect();
        for p in &all {
            check(p, change)?;
        }
        self.draft.step("Change a pad", |doc| {
            for p in &all {
                write_pad(doc, p, change)?;
            }
            Ok(())
        })
    }

    /// Adds a pad. What is not said is as at the last pad, or as most are.
    pub fn add_pad(&mut self, change: &PadChange) -> Result<NodeId, Wrong> {
        let kind = change.kind;
        let like = self.pads().into_iter().rev().find(|p| p.shape != "custom" && kind.is_none_or(|k| k == p.kind));
        let number = match kind {
            Some(PadKind::Mechanical) => String::new(),
            _ => self.next_number(),
        };
        let is_first = self.pads().is_empty();
        let root = self.root();
        self.together("Add a pad", |s| {
            let node = s.draft.step("Add a pad", |doc| {
                let node = match &like {
                    Some(like) => {
                        let copy = doc.copy(like.node);
                        doc.remove_where(copy, |d, n| matches!(d.head(n), Some("uuid" | "tstamp")));
                        copy
                    }
                    None => read_text(doc, &first_pad(kind.unwrap_or(PadKind::Smd)))?,
                };
                if let Some(a) = doc.arg(node, 0) {
                    doc.set_str(a, &number);
                }
                match last_of(doc, root, &["pad"]) {
                    Some(last) => doc.insert_after(last, node),
                    None => add_thing(doc, root, node),
                }
                Ok(node)
            })?;
            if *change != PadChange::default() {
                s.change(&[node], change)?;
            }
            // The first pad says how the part is put on.
            let through = s.pad(node).is_some_and(|p| p.kind == PadKind::ThroughHole);
            if is_first && through && s.mounting() == Mounting::Surface {
                s.set_mounting(Mounting::Through)?;
            }
            Ok(node)
        })
    }

    /// Draws something new on a layer.
    pub fn add(&mut self, new: &NewDrawing, layer: &str, pen: Nm) -> Result<NodeId, Wrong> {
        let root = self.root();
        let line = format!("(stroke (width {}) (type solid))", format_mm(pen));
        let end = format!("{line} (fill no) (layer {}))", quoted(layer));
        let text = match new {
            NewDrawing::Line(a, b) if a == b => return wrong("A line needs two places"),
            NewDrawing::Line(a, b) => {
                format!("(fp_line (start {}) (end {}) {line} (layer {}))", xy(*a), xy(*b), quoted(layer))
            }
            NewDrawing::Rect(a, b) if a.x == b.x || a.y == b.y => return wrong("A box needs width and height"),
            NewDrawing::Rect(a, b) => format!("(fp_rect (start {}) (end {}) {end}", xy(*a), xy(*b)),
            NewDrawing::Circle(m, on) if m == on => return wrong("A circle needs a size"),
            NewDrawing::Circle(m, on) => format!("(fp_circle (center {}) (end {}) {end}", xy(*m), xy(*on)),
            NewDrawing::Arc(a, m, b) if a == m || m == b || a == b => return wrong("An arc needs three places"),
            NewDrawing::Arc(a, m, b) => format!(
                "(fp_arc (start {}) (mid {}) (end {}) {line} (layer {}))",
                xy(*a),
                xy(*m),
                xy(*b),
                quoted(layer)
            ),
            NewDrawing::Poly(all) if all.len() < 3 => return wrong("An area needs three corners"),
            NewDrawing::Poly(all) => {
                let points: String = all.iter().map(|p| format!("(xy {})", xy(*p))).collect();
                format!("(fp_poly (pts {points}) {line} (fill yes) (layer {}))", quoted(layer))
            }
            NewDrawing::Text(at, words) => format!(
                "(fp_text user {} (at {} 0) (layer {}) (effects (font (size 1 1) (thickness 0.15)){}))",
                quoted(words),
                xy(*at),
                quoted(layer),
                if layer.starts_with("B.") { " (justify mirror)" } else { "" },
            ),
        };
        self.draft.step("Draw", |doc| {
            let node = read_text(doc, &text)?;
            let before = last_of(doc, root, &["pad"]).is_none();
            match last_drawing(doc, root) {
                Some(last) => doc.insert_after(last, node),
                None if before => add_thing(doc, root, node),
                None => doc.append(root, node),
            }
            Ok(node)
        })
    }

    /// Puts drawings on another layer, with another pen, filled or not.
    pub fn redraw(
        &mut self,
        nodes: &[NodeId],
        layer: Option<&str>,
        pen: Option<Nm>,
        fill: Option<bool>,
    ) -> Result<(), Wrong> {
        if pen.is_some_and(|p| p < 0) {
            return wrong("A line can't be thinner than nothing");
        }
        let all: Vec<Drawn> = self.drawn().into_iter().filter(|d| nodes.contains(&d.node)).collect();
        self.draft.step("Change a drawing", |doc| {
            for d in &all {
                if let Some(layer) = layer.filter(|_| doc.find(d.node, "layer").is_some()) {
                    set_text(doc, d.node, "layer", layer);
                    let is_turned = |l: &str| l.starts_with("B.");
                    if d.text.is_some() && is_turned(layer) != is_turned(&d.layer) {
                        mirror_text(doc, d.node, is_turned(layer));
                    }
                }
                if let Some(pen) = pen {
                    let font = doc.find(d.node, "effects").and_then(|e| doc.find(e, "font"));
                    match (font.filter(|_| d.text.is_some()), doc.find(d.node, "stroke")) {
                        (Some(font), _) => set_number(doc, font, "thickness", 0, &format_mm(pen)),
                        (None, Some(stroke)) => set_number(doc, stroke, "width", 0, &format_mm(pen)),
                        (None, None) => set_number(doc, d.node, "width", 0, &format_mm(pen)),
                    }
                }
                if let Some(fill) = fill.filter(|_| matches!(&*d.what, "rect" | "circle" | "poly")) {
                    set_number(doc, d.node, "fill", 0, if fill { "yes" } else { "no" });
                }
            }
            Ok(())
        })
    }

    /// Other words, or another size of the letters.
    pub fn set_words(&mut self, node: NodeId, words: Option<&str>, height: Option<Nm>) -> Result<(), Wrong> {
        let Some(old) = self.drawn().into_iter().find(|d| d.node == node && d.text.is_some()) else {
            return wrong("This is no text");
        };
        if height.is_some_and(|h| h <= 0) {
            return wrong("Letters need a height");
        }
        self.draft.step("Change a text", |doc| {
            if let Some(words) = words {
                let last = doc.args(node).filter(|a| doc.head(*a).is_none()).last();
                if let Some(a) = last {
                    doc.set_str(a, words);
                }
            }
            let font = doc.find(node, "effects").and_then(|e| doc.find(e, "font"));
            if let (Some(height), Some(font)) = (height, font) {
                let grown = |v: Nm| (f64::from(v) * f64::from(height) / f64::from(old.height.max(1))).round() as Nm;
                let wide = doc.find(font, "size").and_then(|s| length(doc, s, 1)).unwrap_or(old.height);
                set_number(doc, font, "size", 0, &format_mm(height));
                set_number(doc, font, "size", 1, &format_mm(grown(wide)));
                if doc.find(font, "thickness").is_some() {
                    set_number(doc, font, "thickness", 0, &format_mm(grown(old.width)));
                }
            }
            Ok(())
        })
    }

    /// Shows or hides texts.
    pub fn hide(&mut self, nodes: &[NodeId], hide: bool) -> Result<(), Wrong> {
        let all: Vec<Drawn> =
            self.drawn().into_iter().filter(|d| nodes.contains(&d.node) && d.text.is_some()).collect();
        self.draft.step("Show or hide words", |doc| {
            for d in all {
                let effects = doc.find(d.node, "effects");
                if let Some(e) = effects.filter(|e| crate::history::is_on(doc, *e, "hide")) {
                    crate::history::switch(doc, e, "hide", false);
                }
                crate::history::switch(doc, d.node, "hide", hide);
            }
            Ok(())
        })
    }

    /// Moves one point of a drawing.
    pub fn move_point(&mut self, node: NodeId, index: usize, to: Pt) -> Result<(), Wrong> {
        let Some(d) = self.drawn().into_iter().find(|d| d.node == node) else {
            return wrong("This drawing is gone");
        };
        if d.points.get(index).is_none() {
            return wrong("This drawing has no such point");
        }
        self.draft.step("Change a drawing", |doc| {
            let heads: &[&str] = match &*d.what {
                "line" | "rect" | "text_box" => &["start", "end"],
                "circle" => &["center", "end"],
                "arc" => &["start", "mid", "end"],
                "text" => &["at"],
                _ => &[],
            };
            let list = match heads.get(index) {
                Some(head) => doc.find(node, head),
                None => doc.find(node, "pts").and_then(|p| doc.find_all(p, "xy").nth(index)),
            };
            if let Some(list) = list {
                set_point(doc, list, to);
            }
            // The size of a circle stays when its middle is moved.
            if let ("circle", 0, Some(end)) = (&*d.what, index, doc.find(node, "end")) {
                set_point(doc, end, d.points[1] + (to - d.points[0]));
            }
            Ok(())
        })
    }

    pub fn shift(&mut self, nodes: &[NodeId], by: Pt) -> Result<(), Wrong> {
        self.draft.step("Move", |doc| {
            nodes.iter().for_each(|n| each_place(doc, *n, &|p| p + by));
            Ok(())
        })
    }

    /// The middle of what is chosen.
    fn middle(&self, nodes: &[NodeId]) -> Option<Pt> {
        let pads = self.pads().into_iter().filter(|p| nodes.contains(&p.node)).map(|p| p.at);
        let drawn = self.drawn().into_iter().filter(|d| nodes.contains(&d.node)).flat_map(|d| d.points);
        let r = Rect::of(pads.chain(drawn));
        (!r.is_empty()).then(|| pt(r.min.x / 2 + r.max.x / 2, r.min.y / 2 + r.max.y / 2))
    }

    /// Turns things to the left by a quarter, around their middle.
    pub fn turn(&mut self, nodes: &[NodeId]) -> Result<(), Wrong> {
        let Some(m) = self.middle(nodes) else { return Ok(()) };
        self.draft.step("Turn", |doc| {
            for &n in nodes {
                each_place(doc, n, &|p| m + pt(p.y - m.y, m.x - p.x));
                if let Some(at) = doc.find(n, "at") {
                    let angle = number(doc, at, 2).unwrap_or(0.0);
                    set_angle(doc, n, angle + 90.0);
                }
            }
            Ok(())
        })
    }

    /// Mirrors things from left to right, around `x` or around their middle.
    pub fn mirror(&mut self, nodes: &[NodeId], x: Option<Nm>) -> Result<(), Wrong> {
        let Some(m) = x.or_else(|| self.middle(nodes).map(|m| m.x)) else { return Ok(()) };
        self.draft.step("Mirror", |doc| {
            for &n in nodes {
                each_place(doc, n, &|p| pt(2 * m - p.x, p.y));
                if doc.head(n) == Some("pad") {
                    if let Some(angle) = doc.find(n, "at").and_then(|at| number(doc, at, 2)) {
                        set_angle(doc, n, -angle);
                    }
                    mirror_inside(doc, n);
                }
            }
            Ok(())
        })
    }

    pub fn remove(&mut self, nodes: &[NodeId]) -> Result<(), Wrong> {
        let fixed = |d: &Drawn| d.field.is_some() && nodes.contains(&d.node);
        if self.drawn().iter().any(fixed) {
            return wrong("Every footprint has a name and a value on it. Hide the text instead");
        }
        let root = self.root();
        self.draft.step("Delete", |doc| {
            doc.remove_where(root, |_, c| nodes.contains(&c));
            Ok(())
        })
    }

    /// Copies things `count` times, each one `by` further, with numbers that go on by `step`. Gives the
    /// copies.
    pub fn repeat(&mut self, nodes: &[NodeId], count: u32, by: Pt, step: i64) -> Result<Vec<NodeId>, Wrong> {
        if count == 0 || count > 2000 {
            return wrong("It can be copied up to 2000 times");
        }
        let far = |v: Nm| i64::from(v).abs() * i64::from(count) > i64::from(Nm::MAX / 4);
        if far(by.x) || far(by.y) {
            return wrong("The copies would lie too far away");
        }
        let fields: Vec<NodeId> =
            self.drawn().iter().filter(|d| d.field.is_some()).map(|d| d.node).collect();
        self.draft.step("Copy", |doc| {
            let mut new = Vec::new();
            let mut last: Vec<NodeId> = nodes.iter().copied().filter(|n| !fields.contains(n)).collect();
            let Some(mut end) = last.last().copied() else { return wrong("Choose what to copy") };
            for i in 1..=count {
                last = last.clone();
                for &n in nodes.iter().filter(|n| !fields.contains(n)) {
                    let copy = doc.copy(n);
                    doc.remove_where(copy, |d, n| matches!(d.head(n), Some("uuid" | "tstamp")));
                    each_place(doc, copy, &|p| p + pt(by.x * i as Nm, by.y * i as Nm));
                    if let Some(a) = doc.arg(copy, 0).filter(|_| doc.head(copy) == Some("pad")) {
                        let number = later(&doc.text(a), step * i64::from(i));
                        doc.set_str(a, &number);
                    }
                    doc.insert_after(end, copy);
                    end = copy;
                    new.push(copy);
                }
            }
            Ok(new)
        })
    }

    /// Counts pads anew from a first number, such as `1` or `A1`. Holes without copper have none.
    pub fn count(&mut self, nodes: &[NodeId], first: &str, order: Order) -> Result<(), Wrong> {
        let first = first.trim();
        if split_number(first).is_none() {
            return wrong("The first number has to end with a digit, such as 1 or A1");
        }
        let mut pads: Vec<DrawnPad> = nodes.iter().filter_map(|n| self.pad(*n)).collect();
        pads.retain(|p| p.kind != PadKind::Mechanical);
        in_order(&mut pads, order);
        self.draft.step("Count the pads", |doc| {
            for (p, i) in pads.iter().zip(0..) {
                if let Some(a) = doc.arg(p.node, 0) {
                    doc.set_str(a, &later(first, i));
                }
            }
            Ok(())
        })
    }

    /// Exchanges the numbers of two pads.
    pub fn swap(&mut self, a: NodeId, b: NodeId) -> Result<(), Wrong> {
        let (Some(one), Some(other)) = (self.pad(a), self.pad(b)) else { return wrong("Choose two pads") };
        self.draft.step("Swap two pads", |doc| {
            for (node, number) in [(a, &other.number), (b, &one.number)] {
                if let Some(old) = doc.arg(node, 0) {
                    doc.set_str(old, number);
                }
            }
            Ok(())
        })
    }

    /// Everything that is drawn, as on a board.
    pub fn picture(&self) -> Result<Picture, Wrong> {
        Picture::new(self.doc())
    }

    /// Draws the free room around pads and body, in place of the old one. The name goes above it and the
    /// value below, as in KiCad's library.
    pub fn draw_room(&mut self, by: Nm) -> Result<(), Wrong> {
        if by < 0 {
            return wrong("The room can't be smaller than the part");
        }
        let picture = self.picture()?;
        let (pads, drawn) = (self.pads(), self.drawn());
        let mut done = false;
        let (mut plan, mut whole) = (Vec::new(), None);
        for (side, room, fab) in [("F.", "F.CrtYd", "F.Fab"), ("B.", "B.CrtYd", "B.Fab")] {
            let there = drawn.iter().any(|d| d.layer == room);
            let is_here = |p: &&DrawnPad| p.layers.iter().any(|l| l.starts_with(side) || l.starts_with('*'));
            // Pads that go through count at the back only if somebody drew a room there.
            let counts = side == "F." || there || pads.iter().any(|p| p.is_back());
            if !counts {
                continue;
            }
            let body = drawn.iter().filter(|d| d.layer == fab && d.text.is_none()).map(|d| d.node);
            let all = pads.iter().filter(is_here).map(|p| p.node).chain(body);
            let area = all.map(|n| picture.bounds(n)).fold(Rect::EMPTY, Rect::union);
            if area.is_empty() {
                continue;
            }
            let area = area.grown(by);
            let less = |v: Nm| v.div_euclid(ROOM_GRID) * ROOM_GRID;
            let (a, b) = (pt(less(area.min.x), less(area.min.y)), pt(-less(-area.max.x), -less(-area.max.y)));
            let old: Vec<NodeId> = drawn.iter().filter(|d| d.layer == room).map(|d| d.node).collect();
            if side == "F." {
                whole = Some((a, b));
            }
            plan.push((room, a, b, old));
            done = true;
        }
        if !done {
            return wrong("Draw pads or the body first");
        }
        self.together("Draw the free room", |s| {
            for (room, a, b, old) in plan {
                s.remove(&old)?;
                s.add(&NewDrawing::Rect(a, b), room, usual_pen(room))?;
            }
            if let Some((a, b)) = whole {
                s.place_names(a, b)?;
            }
            Ok(())
        })
    }

    /// Puts name and value above and below a box. Those that somebody turned or put on another layer stay.
    fn place_names(&mut self, a: Pt, b: Pt) -> Result<(), Wrong> {
        for (field, layer) in [("Reference", "F.SilkS"), ("Value", "F.Fab")] {
            let all = self.drawn();
            let Some(d) = all.iter().find(|d| d.field.as_deref() == Some(field)) else { continue };
            if d.layer != layer || d.angle != 0.0 || d.is_hidden {
                continue;
            }
            let off = d.height / 2 + 200_000;
            let y = if field == "Reference" { a.y - off } else { b.y + off };
            self.move_point(d.node, 0, pt(a.x / 2 + b.x / 2, y))?;
        }
        Ok(())
    }

    /// Shifts everything so that the middle of the numbered pads is the place where the part is held. The
    /// 3D model goes along.
    pub fn centre(&mut self) -> Result<(), Wrong> {
        let mut pads = self.pads();
        if pads.iter().any(|p| !p.number.is_empty()) {
            pads.retain(|p| !p.number.is_empty());
        }
        let area = Rect::of(pads.iter().map(|p| p.at));
        if area.is_empty() {
            return wrong("There are no pads yet");
        }
        self.set_origin(pt(area.min.x / 2 + area.max.x / 2, area.min.y / 2 + area.max.y / 2))
    }

    /// Makes this place the one that the footprint is held by.
    pub fn set_origin(&mut self, at: Pt) -> Result<(), Wrong> {
        let root = self.root();
        self.draft.step("Move the origin", |doc| {
            let all: Vec<NodeId> = doc.args(root).filter(|n| is_thing(doc, *n)).collect();
            all.into_iter().for_each(|n| each_place(doc, n, &|p| p - at));
            let models: Vec<NodeId> = doc.find_all(root, "model").collect();
            for m in models {
                let Some(place) = doc.find(m, "offset").and_then(|o| doc.find(o, "xyz")) else { continue };
                // Models have their second axis upwards.
                if let (Some(x), Some(y)) = (length(doc, place, 0), length(doc, place, 1)) {
                    set_point(doc, place, pt(x - at.x, y + at.y));
                }
            }
            Ok(())
        })
    }

    /// Joins drawings on copper with a pad, for a pad of any form.
    pub fn join(&mut self, nodes: &[NodeId]) -> Result<NodeId, Wrong> {
        let pads: Vec<DrawnPad> = nodes.iter().filter_map(|n| self.pad(*n)).collect();
        let [pad] = &pads[..] else { return wrong("Choose one pad and the drawings to join with it") };
        let drawn: Vec<Drawn> = self.drawn().into_iter().filter(|d| nodes.contains(&d.node)).collect();
        if drawn.is_empty() {
            return wrong("Choose a drawing too, to join with the pad");
        }
        let known = ["line", "rect", "circle", "arc", "poly", "curve"];
        if drawn.iter().any(|d| !known.contains(&&*d.what)) {
            return wrong("Texts and areas can't be a part of a pad");
        }
        let (root, node) = (self.root(), pad.node);
        self.draft.step("Join with the pad", |doc| {
            let inside = |p: Pt| (p - pad.at).rotated(Angle(-pad.angle));
            let is_level = pad.angle.rem_euclid(90.0) == 0.0;
            let list = match doc.find(node, "primitives") {
                Some(list) => list,
                None => {
                    let anchor = if pad.shape == "circle" { "circle" } else { "rect" };
                    for text in [format!("(options (clearance outline) (anchor {anchor}))"), "(primitives)".into()] {
                        let new = read_text(doc, &text)?;
                        doc.append(node, new);
                    }
                    if let Some(a) = doc.arg(node, 2) {
                        doc.set_atom(a, "custom");
                    }
                    doc.remove_where(node, |d, n| {
                        matches!(d.head(n), Some("roundrect_rratio" | "chamfer_ratio" | "chamfer" | "rect_delta"))
                    });
                    doc.find(node, "primitives").ok_or(Wrong("The pad can't be changed".into()))?
                }
            };
            for d in &drawn {
                let places: Vec<Pt> = match (&*d.what, &d.points[..]) {
                    // A box stands upright, so with a turned pad it has to be drawn by its corners.
                    ("rect", &[a, b]) if !is_level => vec![a, pt(b.x, a.y), b, pt(a.x, b.y)],
                    (_, all) => all.to_vec(),
                };
                let places: Vec<Pt> = places.into_iter().map(inside).collect();
                let p = |i: usize| xy(places[i]);
                let fill = if d.is_filled { "yes" } else { "no" };
                let end = format!("(width {}) (fill {fill}))", format_mm(d.width));
                let pts = || places.iter().map(|p| format!("(xy {})", xy(*p))).collect::<String>();
                let text = match &*d.what {
                    "line" => format!("(gr_line (start {}) (end {}) (width {}))", p(0), p(1), format_mm(d.width)),
                    "rect" if is_level => format!("(gr_rect (start {}) (end {}) {end}", p(0), p(1)),
                    "circle" => format!("(gr_circle (center {}) (end {}) {end}", p(0), p(1)),
                    "arc" => format!(
                        "(gr_arc (start {}) (mid {}) (end {}) (width {}))",
                        p(0),
                        p(1),
                        p(2),
                        format_mm(d.width)
                    ),
                    "curve" => format!("(gr_curve (pts {}) (width {}))", pts(), format_mm(d.width)),
                    _ => format!("(gr_poly (pts {}) {end}", pts()),
                };
                let new = read_text(doc, &text)?;
                doc.append(list, new);
            }
            doc.remove_where(root, |_, c| drawn.iter().any(|d| d.node == c));
            Ok(node)
        })
    }

    /// What is wrong with it, as far as one can see without the data sheet.
    pub fn mistakes(&self) -> Vec<Mistake> {
        match self.picture() {
            Ok(picture) => self.mistakes_in(&picture),
            Err(e) => vec![Mistake { text: e.0, at: Vec::new(), is_bad: true }],
        }
    }

    /// The same, for those who have the picture already.
    pub fn mistakes_in(&self, picture: &Picture) -> Vec<Mistake> {
        let mut out = Vec::new();
        let (pads, drawn) = (self.pads(), self.drawn());
        let mut add = |text: String, at: Vec<NodeId>, is_bad| out.push(Mistake { text, at, is_bad });
        if pads.is_empty() {
            add("There are no pads yet".to_owned(), Vec::new(), false);
        }
        for p in &pads {
            let name = pad_name(p);
            if p.kind == PadKind::ThroughHole
                && let Some(hole) = p.hole
                && !picture.covers_hole(p.node)
            {
                let more = if hole.x >= p.size.x && hole.y >= p.size.y { "is as large as the pad" } else { "breaks out of the pad" };
                add(format!("The hole of {name} {more}, so no copper is left around it"), vec![p.node], true);
            }
            if matches!(p.kind, PadKind::ThroughHole | PadKind::Mechanical) && p.hole.is_none() {
                add(format!("{} has no hole", capital(&name)), vec![p.node], true);
            }
            if p.layers.is_empty() {
                add(format!("{} is on no layer", capital(&name)), vec![p.node], true);
            }
            let is_soldered = p.kind == PadKind::Smd && p.has_copper() && !p.number.is_empty();
            // Copper on the other side of a pad that is open is meant to be covered.
            let is_one = |o: &DrawnPad| o.number == p.number && (o.is_open() || picture.has_opening(o.node));
            if is_soldered && !pads.iter().any(is_one) {
                add(format!("The mask covers {name}, so it can't be soldered"), vec![p.node], false);
            }
        }
        // Some are drawn so on purpose, as the supply of a USB-C socket, where both have the same net.
        let mut shorts: Vec<(String, Vec<NodeId>)> = Vec::new();
        for (a, b) in picture.shorts() {
            let find = |n| pads.iter().find(|p| p.node == n);
            if let (Some(a), Some(b)) = (find(a), find(b)) {
                let (one, other) = if a.number <= b.number { (a, b) } else { (b, a) };
                let text = format!("The pads {} and {} touch", one.number, other.number);
                match shorts.iter_mut().find(|s| s.0 == text) {
                    Some(s) => s.1.extend([a.node, b.node]),
                    None => shorts.push((text, vec![a.node, b.node])),
                }
            }
        }
        shorts.into_iter().for_each(|(text, at)| add(text, at, false));
        if !pads.is_empty() && !drawn.iter().any(|d| d.layer.ends_with(".CrtYd")) {
            add("Nothing says how much room the part needs".to_owned(), Vec::new(), false);
        } else if let Some(open) = picture.open_room() {
            add("The line around the free room has a gap".to_owned(), open, false);
        }
        let plated = pads.iter().filter(|p| p.kind == PadKind::ThroughHole && !p.number.is_empty()).count();
        let flat = pads.iter().filter(|p| p.kind == PadKind::Smd && p.has_paste()).count();
        match self.mounting() {
            Mounting::Surface if plated > 0 && flat == 0 => {
                add("It says that the part is soldered on the surface, but its pads go through".to_owned(), Vec::new(), false);
            }
            Mounting::Through if plated == 0 && flat > 0 => {
                add("It says that the part goes through the board, but no pad does".to_owned(), Vec::new(), false);
            }
            _ => {}
        }
        out.sort_by_key(|m| !m.is_bad);
        out
    }

    /// The numbers in `pins` that no pad has.
    pub fn missing<'a>(&self, pins: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        let pads = self.pads();
        pins.into_iter().filter(|n| !pads.iter().any(|p| p.number == *n)).collect()
    }

    /// Tries something and looks at it. Nothing of it stays.
    pub fn trial<T, R>(
        &mut self,
        work: impl FnOnce(&mut Self) -> Result<T, Wrong>,
        see: impl FnOnce(&Self) -> R,
    ) -> Option<R> {
        let trial = self.draft.begin_trial();
        let seen = work(self).ok().map(|_| see(self));
        self.draft.end_trial(trial);
        seen
    }

    /// Whether both have the same pads at the same places.
    pub fn has_same_pads(&self, other: &FootprintDraft) -> bool {
        let all = |f: &FootprintDraft| {
            let mut all: Vec<DrawnPad> = f.pads();
            all.iter_mut().for_each(|p| {
                p.node = self.root();
                p.angle = p.angle.rem_euclid(360.0);
                p.layers.sort();
            });
            all.sort_by(|a, b| (&a.number, a.at.x, a.at.y).cmp(&(&b.number, b.at.x, b.at.y)));
            all
        };
        all(self) == all(other)
    }

    pub fn write(&self) -> String {
        self.doc().write(Style::Normal)
    }
}

fn capital(name: &str) -> String {
    let mut all = name.chars();
    all.next().map_or_else(String::new, |c| c.to_uppercase().chain(all).collect())
}

fn pad_name(p: &DrawnPad) -> String {
    match (&*p.number, p.kind) {
        ("", PadKind::Mechanical) => "a hole".to_owned(),
        ("", _) => "a pad without a number".to_owned(),
        (n, _) => format!("pad {n}"),
    }
}

/// Puts pads in the order in which they are counted.
fn in_order(pads: &mut [DrawnPad], order: Order) {
    if order == Order::Given || pads.is_empty() {
        return;
    }
    let r = Rect::of(pads.iter().map(|p| p.at));
    let least = pads.iter().map(|p| p.size.x.min(p.size.y)).min().unwrap_or(1).max(2);
    // Pads of one row are often not quite in a line.
    let row = |v: Nm| (i64::from(v) * 2 + i64::from(least)).div_euclid(2 * i64::from(least));
    if order == Order::Rows {
        pads.sort_by_key(|p| (row(p.at.y - r.min.y), p.at.x));
        return;
    }
    let near = least / 2;
    let on = |a: Nm, b: Nm| (a - b).abs() <= near;
    let (is_wide, is_high) = (!on(r.min.x, r.max.x), !on(r.min.y, r.max.y));
    // The left side downwards, the lower one to the right, the right one upwards, the upper one to the left.
    let sides = |p: &DrawnPad| {
        let left = is_high && on(p.at.x, r.min.x);
        let right = is_wide && is_high && on(p.at.x, r.max.x);
        match () {
            _ if left => (0, i64::from(p.at.y)),
            _ if right => (2, -i64::from(p.at.y)),
            _ if is_high && on(p.at.y, r.max.y) => (1, i64::from(p.at.x)),
            _ if is_high && on(p.at.y, r.min.y) => (3, -i64::from(p.at.x)),
            // One in the middle comes last, as the metal under a chip.
            _ if is_high => (4, i64::from(p.at.y)),
            _ => (0, i64::from(p.at.x)),
        }
    };
    pads.sort_by_key(sides);
}

fn first_pad(kind: PadKind) -> String {
    let word = kind_in_file(kind);
    match kind {
        PadKind::ThroughHole => {
            format!("(pad \"1\" {word} circle (at 0 0) (size 1.7 1.7) (drill 1) (layers \"*.Cu\" \"*.Mask\"))")
        }
        PadKind::Mechanical => {
            format!("(pad \"\" {word} circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers \"*.Cu\" \"*.Mask\"))")
        }
        PadKind::Smd => format!(
            "(pad \"1\" {word} roundrect (at 0 0) (size 1 1.2) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\") \
             (roundrect_rratio 0.25))"
        ),
        PadKind::Connector | PadKind::NonComponent => {
            format!("(pad \"1\" {word} rect (at 0 0) (size 1 2) (layers \"F.Cu\" \"F.Mask\"))")
        }
    }
}

/// The last of these words, behind which others of its kind go.
fn last_of(doc: &Doc, root: NodeId, heads: &[&str]) -> Option<NodeId> {
    doc.args(root).filter(|n| doc.head(*n).is_some_and(|h| heads.contains(&h))).last()
}

fn last_drawing(doc: &Doc, root: NodeId) -> Option<NodeId> {
    doc.args(root).filter(|n| doc.head(*n).is_some_and(|h| h.starts_with("fp_"))).last()
}

/// Adds the first thing of its kind: before the 3D model, which files have last.
fn add_thing(doc: &mut Doc, root: NodeId, node: NodeId) {
    let is_end = |n: &NodeId| doc.head(*n).is_some_and(|h| matches!(h, "model" | "embedded_fonts" | "embedded_files" | "group"));
    let before = doc.args(root).take_while(|n| !is_end(n)).last();
    match before {
        Some(before) => doc.insert_after(before, node),
        None => doc.append(root, node),
    }
}

fn write_mounting(doc: &mut Doc, to: Mounting) {
    let root = doc.root();
    let word = match to {
        Mounting::Surface => Some("smd"),
        Mounting::Through => Some("through_hole"),
        Mounting::Other => None,
    };
    let attr = match (doc.find(root, "attr"), word) {
        (Some(attr), _) => attr,
        (None, None) => return,
        (None, Some(_)) => {
            let head = doc.new_atom("attr");
            let new = doc.new_list(&[head]);
            match last_of(doc, root, &["property", "descr", "tags", "layer"]) {
                Some(before) => doc.insert_after(before, new),
                None => doc.append(root, new),
            }
            new
        }
    };
    let head = doc.children(attr).next();
    doc.remove_where(attr, |d, a| Some(a) != head && matches!(d.raw(a), "smd" | "through_hole"));
    if let (Some(word), Some(head)) = (word, head) {
        let word = doc.new_atom(word);
        doc.insert_after(head, word);
    }
    if doc.args(attr).next().is_none() {
        doc.remove(root, attr);
    }
}

/// Letters on the back are written the other way round.
fn mirror_text(doc: &mut Doc, node: NodeId, on: bool) {
    let Some(effects) = doc.find(node, "effects") else { return };
    let mirror = |d: &Doc, a: NodeId| d.head(a).is_none() && d.raw(a) == "mirror";
    match (doc.find(effects, "justify"), on) {
        (Some(j), true) if !doc.args(j).any(|a| mirror(doc, a)) => {
            let word = doc.new_atom("mirror");
            doc.append(j, word);
        }
        (None, true) => {
            let (head, word) = (doc.new_atom("justify"), doc.new_atom("mirror"));
            let new = doc.new_list(&[head, word]);
            doc.append(effects, new);
        }
        (Some(j), false) => {
            doc.remove_where(j, mirror);
            if doc.args(j).next().is_none() {
                doc.remove(effects, j);
            }
        }
        _ => {}
    }
}

/// Mirrors what a pad is made of, in its own coordinates.
fn mirror_inside(doc: &mut Doc, pad: NodeId) {
    if let Some(list) = doc.find(pad, "primitives") {
        each_place(doc, list, &|p| pt(-p.x, p.y));
    }
    if let Some(offset) = doc.find(pad, "drill").and_then(|d| doc.find(d, "offset"))
        && let (Some(x), Some(y)) = (length(doc, offset, 0), length(doc, offset, 1))
    {
        set_point(doc, offset, pt(-x, y));
    }
    if let Some(cut) = doc.find(pad, "chamfer") {
        let all: Vec<NodeId> = doc.args(cut).collect();
        for a in all {
            let word = doc.text(a).into_owned();
            let other = match word.split_once('_') {
                Some((side, "left")) => format!("{side}_right"),
                Some((side, "right")) => format!("{side}_left"),
                _ => continue,
            };
            doc.set_atom(a, &other);
        }
    }
}

fn check(p: &DrawnPad, change: &PadChange) -> Result<(), Wrong> {
    if change.size.is_some_and(|s| s.x <= 0 || s.y <= 0) {
        return wrong("A pad needs a width and a height");
    }
    if change.hole.is_some_and(|h| h.x <= 0 || h.y <= 0) {
        return wrong("A hole needs a size");
    }
    let kind = change.kind.unwrap_or(p.kind);
    if change.hole.is_some() && !matches!(kind, PadKind::ThroughHole | PadKind::Mechanical) {
        return wrong("Only pads that go through the board have a hole");
    }
    if change.round.is_some_and(|r| !(0.0..=0.5).contains(&r)) {
        return wrong("Corners take from 0 to 50 % of the shorter side");
    }
    if let Some(shape) = &change.shape {
        if !SHAPES.contains(&&**shape) {
            return wrong(format!("{shape} is no form of a pad. There are {}", SHAPES.join(", ")));
        }
        if shape == "custom" && p.shape != "custom" {
            return wrong("For a pad of its own form, draw it on copper and join it with the pad");
        }
    }
    Ok(())
}

fn write_pad(doc: &mut Doc, p: &DrawnPad, change: &PadChange) -> Result<(), Wrong> {
    let node = p.node;
    if let (Some(number), Some(a)) = (&change.number, doc.arg(node, 0)) {
        doc.set_str(a, number.trim());
    }
    let kind = change.kind.unwrap_or(p.kind);
    let is_hole = |k| matches!(k, PadKind::ThroughHole | PadKind::Mechanical);
    let mut size = change.size.unwrap_or(p.size);
    let mut shape = change.shape.clone().unwrap_or_else(|| p.shape.clone());
    let mut hole = change.hole.or(p.hole);
    let mut layers = p.layers.clone();
    if kind != p.kind {
        if let Some(a) = doc.arg(node, 1) {
            doc.set_atom(a, kind_in_file(kind));
        }
        let side = if p.is_back() { "B" } else { "F" };
        let all: &[&str] = match kind {
            PadKind::ThroughHole | PadKind::Mechanical => &["*.Cu", "*.Mask"],
            PadKind::Smd => &["Cu", "Paste", "Mask"],
            PadKind::Connector | PadKind::NonComponent => &["Cu", "Mask"],
        };
        let name = |l: &&str| if l.contains('.') { (*l).to_owned() } else { format!("{side}.{l}") };
        layers = all.iter().map(name).collect();
        match kind {
            PadKind::Mechanical => {
                // Without copper, the hole is all there is.
                let own = hole.unwrap_or(pt(size.x.min(size.y), size.x.min(size.y)));
                (hole, size) = (Some(own), own);
                shape = if own.x == own.y { "circle" } else { "oval" }.to_owned();
                if let Some(a) = doc.arg(node, 0) {
                    doc.set_str(a, "");
                }
            }
            PadKind::ThroughHole => {
                let least = size.x.min(size.y);
                let own = hole.unwrap_or_else(|| {
                    let d = (least - 2 * RING).max(least / 2) / 50_000 * 50_000;
                    let d = if d > 0 { d } else { least / 2 };
                    pt(d, d)
                });
                hole = Some(own);
                if change.size.is_none() {
                    // A hole without copper becomes one with a ring.
                    size = pt(size.x.max(own.x + 2 * RING), size.y.max(own.y + 2 * RING));
                }
            }
            _ => hole = None,
        }
        if !is_hole(kind) {
            doc.remove_where(node, |d, n| {
                matches!(d.head(n), Some("remove_unused_layers" | "keep_end_layers" | "backdrill" | "tertiary_drill"))
            });
        }
    }
    if let Some(back) = change.is_back.filter(|b| *b != p.is_back() && !is_hole(kind)) {
        for l in &mut layers {
            if let Some((_, rest)) = l.split_once('.') {
                *l = format!("{}.{rest}", if back { "B" } else { "F" });
            }
        }
    }
    let side = if layers.iter().any(|l| l.starts_with("B.")) { "B" } else { "F" };
    for (what, on) in [("Paste", change.has_paste), ("Mask", change.is_open)] {
        let Some(on) = on else { continue };
        let ending = format!(".{what}");
        layers.retain(|l| !l.ends_with(&ending));
        if on {
            let all = what == "Mask" && is_hole(kind);
            layers.push(format!("{}.{what}", if all { "*" } else { side }));
        }
    }
    if layers != p.layers {
        write_layers(doc, node, &layers)?;
    }
    if shape != p.shape {
        // Round pads have one size, and boxes take it over.
        if let Some(a) = doc.arg(node, 2) {
            doc.set_atom(a, &shape);
        }
        doc.remove_where(node, |d, n| {
            matches!(
                d.head(n),
                Some("roundrect_rratio" | "chamfer_ratio" | "chamfer" | "rect_delta" | "options" | "primitives")
            )
        });
        if shape == "trapezoid" {
            let slant = format!("(rect_delta 0 {})", format_mm(size.x / 3));
            let new = read_text(doc, &slant)?;
            doc.append(node, new);
        }
    }
    if shape == "roundrect" && (p.shape != shape || change.round.is_some()) {
        let ratio = change.round.unwrap_or(p.round);
        set_number(doc, node, "roundrect_rratio", 0, &degrees(ratio));
    }
    if shape == "circle" && size.x != size.y {
        let d = match change.size {
            Some(s) if s.x == p.size.x => s.y,
            Some(s) => s.x,
            None => size.x.min(size.y),
        };
        size = pt(d, d);
    }
    if size != p.size
        && let Some(list) = doc.find(node, "size")
    {
        set_point(doc, list, size);
    }
    if hole != p.hole {
        write_hole(doc, node, hole)?;
    }
    if let (Some(at), Some(list)) = (change.at, doc.find(node, "at")) {
        set_point(doc, list, at);
    }
    if let Some(angle) = change.angle {
        set_angle(doc, node, angle);
    }
    let margins = [
        ("solder_mask_margin", change.mask_margin),
        ("solder_paste_margin", change.paste_margin),
        ("clearance", change.clearance),
    ];
    for (head, value) in margins {
        match value {
            Some(Some(v)) => set_number(doc, node, head, 0, &format_mm(v)),
            Some(None) => doc.remove_where(node, |d, n| d.head(n) == Some(head)),
            None => {}
        }
    }
    match change.join.map(Join::in_file) {
        Some(Some(word)) => set_number(doc, node, "zone_connect", 0, word),
        Some(None) => doc.remove_where(node, |d, n| d.head(n) == Some("zone_connect")),
        None => {}
    }
    Ok(())
}

fn write_layers(doc: &mut Doc, pad: NodeId, layers: &[String]) -> Result<(), Wrong> {
    let text: String = layers.iter().map(|l| format!(" {}", quoted(l))).collect();
    let new = read_text(doc, &format!("(layers{text})"))?;
    match doc.find(pad, "layers") {
        Some(old) => {
            doc.insert_after(old, new);
            doc.remove(pad, old);
        }
        None => doc.append(pad, new),
    }
    Ok(())
}

fn write_hole(doc: &mut Doc, pad: NodeId, hole: Option<Pt>) -> Result<(), Wrong> {
    let old = doc.find(pad, "drill");
    // How far the copper is beside the hole stays.
    let offset = old.and_then(|d| doc.find(d, "offset"));
    if let Some(h) = hole {
        let size = if h.x == h.y { format_mm(h.x) } else { format!("oval {}", xy(h)) };
        let new = read_text(doc, &format!("(drill {size})"))?;
        if let Some(offset) = offset {
            let copy = doc.copy(offset);
            doc.append(new, copy);
        }
        match old.or_else(|| doc.find(pad, "size")) {
            Some(before) => doc.insert_after(before, new),
            None => doc.append(pad, new),
        }
    }
    if let Some(old) = old {
        doc.remove(pad, old);
    }
    Ok(())
}

/// The footprint in the words of a newer version, read and written by the part that puts footprints on
/// boards.
fn newer(old: &Doc) -> Result<Doc, Wrong> {
    let mut board = Board::blank();
    let name = old.arg(old.root(), 0).map(|a| old.text(a).into_owned()).unwrap_or_default();
    let node = board.edit("", |e| e.add_footprint(old, &format!("x:{name}"))).map_err(|e| Wrong(e.to_string()))?;
    board.as_library(node).map_err(|e| Wrong(e.to_string()))
}
