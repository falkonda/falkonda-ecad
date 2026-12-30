//! The window to draw the symbol of a part, or to change it: pins, box, lines and texts. What it does
//! is done by `ecad-draft`, as in `ecad parts edit`.

use crate::app::App;
use crate::document::Target;
use crate::icons::Icon;
use crate::input::{Button, Key, Mods};
use crate::line::Line;
use crate::pages::Owner;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, id, text};
use ecad_draft::{Mark, Mistake, NewShape, PinChange, SymbolDraft, SymbolPin, Words, Wrong};
use ecad_geom::{Pt, format_mm, parse_mm, pt};
use ecad_package::{Kind, Pin, Side as Beside};
use ecad_parts::{Found, Same, Store};
use ecad_scene::{Ink, Surface};
use ecad_schematic::EditError;
use ecad_sexpr::{Doc, NodeId, Style};

const LINE: f32 = 18.0;
const GAP: f32 = 8.0;
const LIST: f32 = 232.0;
const FACTS: f32 = 268.0;
const NAMES: f32 = 78.0;
/// Pins stand on this grid, so that wires meet them. Shapes may stand between.
const GRID: i32 = 1_270_000;
const FINE: i32 = GRID / 5;
/// How near the pointer has to be, in points.
const NEAR: f32 = 7.0;
/// Of names and numbers of pins, in nanometres.
const LETTER: f64 = 1_270_000.0;

const EMPTY: &str = "(kicad_symbol_lib (version 20241209) (generator \"ecad\") (symbol \"New_part\" \
 (pin_names (offset 1.016)) (exclude_from_sim no) (in_bom yes) (on_board yes) \
 (property \"Reference\" \"U\" (at -7.62 6.35 0) (effects (font (size 1.27 1.27)) (justify left))) \
 (property \"Value\" \"New_part\" (at -7.62 -6.35 0) (effects (font (size 1.27 1.27)) (justify left))) \
 (property \"Footprint\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes))) \
 (property \"Datasheet\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes))) \
 (property \"Description\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes))) \
 (symbol \"New_part_1_1\" (rectangle (start -7.62 5.08) (end 7.62 -5.08) \
 (stroke (width 0.254) (type default)) (fill (type background))))))";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Choose,
    Pin,
    Rectangle,
    Line,
    Circle,
    Arc,
    Text,
}

impl Tool {
    /// What to click next, after so many clicks.
    fn asks(self, done: usize) -> &'static str {
        match (self, done) {
            (Tool::Choose, _) => "Click a pin or a shape to change it. Drag it to move it",
            (Tool::Pin, _) => "Click an edge of the box, or inside near it",
            (Tool::Rectangle, 0) => "Click a corner of the box",
            (Tool::Rectangle, _) => "Click the corner across",
            (Tool::Line, 0) => "Click where the line starts",
            (Tool::Line, _) => "Click the next corner. Enter ends the line",
            (Tool::Circle, 0) => "Click the middle of the circle",
            (Tool::Circle, _) => "Click a place on the circle",
            (Tool::Arc, 0) => "Click where the arc starts",
            (Tool::Arc, 1) => "Click where it ends",
            (Tool::Arc, _) => "Click a place that it goes through",
            (Tool::Text, _) => "Click where the text goes",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Field {
    Number,
    Name,
    Length,
    Words,
    /// Of the part.
    Part,
    Letter,
    What,
    Sheet,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Field::Number => "pin number",
            Field::Name => "pin name",
            Field::Length => "pin length",
            Field::Words => "drawn words",
            Field::Part => "symbol name",
            Field::Letter => "symbol letter",
            Field::What => "symbol about",
            Field::Sheet => "symbol sheet",
        }
    }

    /// The field of the file that it stands for.
    fn in_file(self) -> &'static str {
        match self {
            Field::Letter => "Reference",
            Field::What => "Description",
            _ => "Datasheet",
        }
    }
}

enum Drag {
    /// What is chosen, from here.
    Things(Pt),
    /// One corner of a shape.
    Corner(NodeId, usize),
    /// All in this frame will be chosen.
    Frame(Pt),
    /// The view.
    View([f32; 2]),
}

/// The symbol that is open.
struct Open {
    draft: SymbolDraft,
    /// `Library:Name` of what it was, if it was something.
    origin: Option<String>,
    /// It is in the own library already.
    is_own: bool,
    pins: Vec<SymbolPin>,
    marks: Vec<Mark>,
    mistakes: Vec<Mistake>,
    /// Whether names and numbers of pins are written.
    shows: [bool; 2],
    /// Between the end of a pin and its name.
    room: i32,
    unit: u32,
    chosen: Vec<NodeId>,
    tool: Tool,
    corners: Vec<Pt>,
    /// Points for a nanometre, and what is in the middle. `None` shows all of it.
    view: Option<(f64, [f64; 2])>,
    drag: Option<Drag>,
    /// The canvas, when it was drawn last.
    area: Area,
}

/// The window. Without a symbol it asks which one.
pub(crate) struct Desk {
    open: Option<Open>,
    /// Own parts to choose from.
    own: Vec<String>,
    typing: Option<(Field, Line)>,
    /// Where the field is that one types in.
    typed_in: Area,
    why: Option<String>,
    /// Closing would lose what was done, which was said once.
    is_warned: bool,
}

enum Pressed {
    Own(String),
    New,
    Save,
    Close,
}

fn kind_name(kind: &str) -> &str {
    match kind {
        "input" => "Input",
        "output" => "Output",
        "bidirectional" => "In and out",
        "tri_state" => "Three-state",
        "passive" => "Passive",
        "power_in" => "Power in",
        "power_out" => "Power out",
        "open_collector" => "Open drain",
        "open_emitter" => "Open emitter",
        "no_connect" => "Not joined",
        "unspecified" => "Unknown",
        other => other,
    }
}

const SIDES: [(&str, Beside); 4] =
    [("Left", Beside::Left), ("Right", Beside::Right), ("Top", Beside::Top), ("Bottom", Beside::Bottom)];

fn ink(i: Ink) -> Color {
    theme::surface(Surface::Ink(i, None))
}

fn far([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    (ax - bx).hypot(ay - by)
}

/// How far a place is from a line.
fn beside(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let long = dx * dx + dy * dy;
    let t = if long > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / long).clamp(0.0, 1.0) } else { 0.0 };
    far(p, [a[0] + t * dx, a[1] + t * dy])
}

/// Places on an arc through three points, or a straight line if they are in one.
fn on_arc(a: [f64; 2], m: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
    let d = 2.0 * (a[0] * (m[1] - b[1]) + m[0] * (b[1] - a[1]) + b[0] * (a[1] - m[1]));
    if d.abs() < 1.0 {
        return vec![a, b];
    }
    let s = |p: [f64; 2]| p[0] * p[0] + p[1] * p[1];
    let c = [
        (s(a) * (m[1] - b[1]) + s(m) * (b[1] - a[1]) + s(b) * (a[1] - m[1])) / d,
        (s(a) * (b[0] - m[0]) + s(m) * (a[0] - b[0]) + s(b) * (m[0] - a[0])) / d,
    ];
    let angle = |p: [f64; 2]| (p[1] - c[1]).atan2(p[0] - c[0]);
    let turn = std::f64::consts::TAU;
    let (from, r) = (angle(a), (a[0] - c[0]).hypot(a[1] - c[1]));
    let (to, over) = ((angle(b) - from).rem_euclid(turn), (angle(m) - from).rem_euclid(turn));
    let whole = if over <= to { to } else { to - turn };
    (0..=32).map(|i| from + whole * f64::from(i) / 32.0).map(|t| [c[0] + r * t.cos(), c[1] + r * t.sin()]).collect()
}

fn float(p: Pt) -> [f64; 2] {
    [f64::from(p.x), f64::from(p.y)]
}

/// The corners of what a shape looks like.
pub(crate) fn outline(what: &str, points: &[Pt]) -> Vec<[f64; 2]> {
    match (what, points) {
        ("rectangle" | "text_box", &[a, b]) => {
            [a, pt(b.x, a.y), b, pt(a.x, b.y), a].map(float).to_vec()
        }
        ("circle", &[m, on]) => {
            let (m, on) = (float(m), float(on));
            let r = (on[0] - m[0]).hypot(on[1] - m[1]);
            let at = |i| f64::from(i) / 48.0 * std::f64::consts::TAU;
            (0..=48).map(at).map(|t| [m[0] + r * t.cos(), m[1] + r * t.sin()]).collect()
        }
        ("arc", &[a, m, b]) => on_arc(float(a), float(m), float(b)),
        (_, all) => all.iter().copied().map(float).collect(),
    }
}

impl Open {
    fn new(draft: SymbolDraft, origin: Option<String>, is_own: bool) -> Open {
        let mut open = Open {
            draft,
            origin,
            is_own,
            pins: Vec::new(),
            marks: Vec::new(),
            mistakes: Vec::new(),
            shows: [true; 2],
            room: 0,
            unit: 1,
            chosen: Vec::new(),
            tool: Tool::Choose,
            corners: Vec::new(),
            view: None,
            drag: None,
            area: Area::default(),
        };
        open.look();
        open
    }

    /// Reads again what there is.
    fn look(&mut self) {
        (self.pins, self.marks, self.mistakes) = (self.draft.pins(), self.draft.marks(), self.draft.mistakes());
        self.shows = [Words::Names, Words::Numbers].map(|w| self.draft.shows(w));
        self.room = self.draft.name_offset();
        self.unit = self.unit.min(self.draft.units());
        let there: Vec<NodeId> = self.pins.iter().map(|p| p.node).chain(self.marks.iter().map(|m| m.node)).collect();
        self.chosen.retain(|n| there.contains(n));
    }

    fn is_seen(&self, unit: u32, body: u32) -> bool {
        (unit == 0 || unit == self.unit) && body < 2
    }

    fn seen_pins(&self) -> impl Iterator<Item = &SymbolPin> {
        self.pins.iter().filter(|p| self.is_seen(p.unit, p.body))
    }

    fn seen_marks(&self) -> impl Iterator<Item = &Mark> {
        self.marks.iter().filter(|m| self.is_seen(m.unit, m.body))
    }

    /// The view so that all is seen, with some room around it.
    fn whole(&self) -> (f64, [f64; 2]) {
        let points = self.seen_pins().flat_map(|p| [p.at, p.inner()]).chain(self.seen_marks().flat_map(|m| m.points.clone()));
        let all = points.map(float).fold(None, |all: Option<[f64; 4]>, [x, y]| {
            let [a, b, c, d] = all.unwrap_or([x, y, x, y]);
            Some([a.min(x), b.min(y), c.max(x), d.max(y)])
        });
        let [a, b, c, d] = all.unwrap_or([-1e7, -1e7, 1e7, 1e7]);
        let (w, h) = ((c - a).max(1e7) + 1e7, (d - b).max(1e7) + 1e7);
        let k = (f64::from(self.area.w) / w).min(f64::from(self.area.h) / h).min(16e-6);
        (k, [(a + c) / 2.0, (b + d) / 2.0])
    }

    fn view(&self) -> (f64, [f64; 2]) {
        self.view.unwrap_or_else(|| self.whole())
    }

    fn to_screen(&self, [x, y]: [f64; 2]) -> [f32; 2] {
        let (k, m) = self.view();
        let a = self.area;
        [((x - m[0]) * k) as f32 + a.x + a.w / 2.0, ((y - m[1]) * k) as f32 + a.y + a.h / 2.0]
    }

    fn on_symbol(&self, [x, y]: [f32; 2], grid: i32) -> Pt {
        let (k, m) = self.view();
        let a = self.area;
        let one = |v: f32, middle: f32, m: f64| {
            let v = f64::from(v - middle) / k + m;
            ((v / f64::from(grid)).round() * f64::from(grid)) as i32
        };
        pt(one(x, a.x + a.w / 2.0, m[0]), one(y, a.y + a.h / 2.0, m[1]))
    }

    /// The thing under the pointer. Pins come first, then what is nearest.
    fn under(&self, at: [f32; 2]) -> Option<NodeId> {
        let near = |d: &(f32, NodeId)| d.0 <= NEAR;
        let least = |a: &(f32, NodeId), b: &(f32, NodeId)| a.0.total_cmp(&b.0);
        let pin = |p: &SymbolPin| {
            (beside(at, self.to_screen(float(p.at)), self.to_screen(float(p.inner()))), p.node)
        };
        let mark = |m: &Mark| {
            let all: Vec<[f32; 2]> = outline(&m.what, &m.points).into_iter().map(|p| self.to_screen(p)).collect();
            let line = all.windows(2).map(|w| beside(at, w[0], w[1])).fold(f32::MAX, f32::min);
            let to_text = all.first().filter(|_| m.what == "text").map_or(f32::MAX, |t| far(at, *t) - 6.0);
            (line.min(to_text), m.node)
        };
        let pin = self.seen_pins().map(pin).filter(near).min_by(least);
        pin.or_else(|| self.seen_marks().map(mark).filter(near).min_by(least)).map(|(_, n)| n)
    }

    fn chosen_pins(&self) -> Vec<&SymbolPin> {
        self.pins.iter().filter(|p| self.chosen.contains(&p.node)).collect()
    }

    /// What is moved goes from point to point of this grid.
    fn grid(&self) -> i32 {
        if self.chosen_pins().is_empty() { FINE } else { GRID }
    }

    /// Puts a tool away, or what was begun with it.
    fn step_back(&mut self) -> bool {
        if !self.corners.is_empty() {
            self.corners.clear();
        } else if self.tool != Tool::Choose {
            self.tool = Tool::Choose;
        } else if !self.chosen.is_empty() {
            self.chosen.clear();
        } else {
            return false;
        }
        true
    }

    /// Where a pin goes that is put near a place: outside at the next edge of the box, or just there if
    /// there is no box near. Gives where a wire meets it, its side and its length.
    fn new_pin(&self, at: Pt) -> (Pt, Beside, i32) {
        let long = self.seen_pins().last().map_or(2 * GRID, |p| p.length);
        let boxes = self.seen_marks().filter(|m| m.what == "rectangle");
        let size = |m: &&Mark| {
            let d = m.points[1] - m.points[0];
            i64::from(d.x).abs() * i64::from(d.y).abs()
        };
        let Some(b) = boxes.max_by_key(size) else { return (at, Beside::Left, long) };
        let (p, q) = (b.points[0], b.points[1]);
        let (left, right, top, bottom) = (p.x.min(q.x), p.x.max(q.x), p.y.min(q.y), p.y.max(q.y));
        let edges = [
            (Beside::Left, at.x - left),
            (Beside::Right, right - at.x),
            (Beside::Top, at.y - top),
            (Beside::Bottom, bottom - at.y),
        ];
        // Below zero is outside, and then the edge it is outside of counts.
        let Some((side, deep)) = edges.into_iter().min_by_key(|e| e.1) else { return (at, Beside::Left, long) };
        if deep < -(long + 2 * GRID) {
            return (at, side, long);
        }
        // Wires meet pins on the grid only, wherever the edge is.
        let less = |v: i32| v.div_euclid(GRID) * GRID;
        let more = |v: i32| -less(-v);
        match side {
            Beside::Left => (pt(less(left - long), at.y), side, left - less(left - long)),
            Beside::Right => (pt(more(right + long), at.y), side, more(right + long) - right),
            Beside::Top => (pt(at.x, less(top - long)), side, top - less(top - long)),
            Beside::Bottom => (pt(at.x, more(bottom + long)), side, more(bottom + long) - bottom),
        }
    }

    /// A click with a tool in hand.
    fn put(&mut self, at: Pt) -> Result<Option<Field>, Wrong> {
        self.corners.push(at);
        let new = match (self.tool, &self.corners[..]) {
            (Tool::Pin, &[at]) => {
                let (at, side, length) = self.new_pin(at);
                let change = PinChange { at: Some(at), side: Some(side), length: Some(length), ..PinChange::default() };
                let new = self.draft.add_pin(self.unit, &change);
                self.corners.clear();
                self.chosen = vec![new?];
                return Ok(Some(Field::Name));
            }
            (Tool::Rectangle, &[a, b]) => NewShape::Rectangle(a, b),
            (Tool::Circle, &[a, b]) => NewShape::Circle(a, b),
            (Tool::Arc, &[a, b, m]) => NewShape::Arc(a, m, b),
            (Tool::Text, &[at]) => NewShape::Text(at, "Text".to_owned()),
            (Tool::Choose, _) => {
                self.corners.clear();
                return Ok(None);
            }
            // A second click at the same place ends a line.
            (Tool::Line, &[.., a, b]) if a == b => return self.end_line().map(|()| None),
            _ => return Ok(None),
        };
        self.corners.clear();
        let node = self.draft.add_shape(self.unit, &new)?;
        self.chosen = vec![node];
        if self.tool == Tool::Text {
            self.tool = Tool::Choose;
            return Ok(Some(Field::Words));
        }
        Ok(None)
    }

    fn end_line(&mut self) -> Result<(), Wrong> {
        let mut all = std::mem::take(&mut self.corners);
        all.dedup();
        if all.len() > 1 {
            self.chosen = vec![self.draft.add_shape(self.unit, &NewShape::Line(all))?];
        }
        Ok(())
    }

    /// Lets go of what was dragged.
    fn drop_at(&mut self, at: [f32; 2]) -> Result<(), Wrong> {
        match self.drag.take() {
            Some(Drag::Things(from)) => {
                let by = self.on_symbol(at, self.grid()) - from;
                if by != pt(0, 0) {
                    self.draft.shift(&self.chosen, by)?;
                }
            }
            Some(Drag::Corner(node, i)) => self.draft.move_point(node, i, self.on_symbol(at, FINE))?,
            Some(Drag::Frame(from)) => {
                let to = self.on_symbol(at, 1);
                let has = |p: Pt| {
                    (from.x.min(to.x)..=from.x.max(to.x)).contains(&p.x)
                        && (from.y.min(to.y)..=from.y.max(to.y)).contains(&p.y)
                };
                let pins = self.seen_pins().filter(|p| has(p.at) || has(p.inner())).map(|p| p.node);
                let marks = self.seen_marks().filter(|m| m.points.iter().all(|p| has(*p))).map(|m| m.node);
                let all: Vec<NodeId> = pins.chain(marks).collect();
                for n in all {
                    if !self.chosen.contains(&n) {
                        self.chosen.push(n);
                    }
                }
            }
            Some(Drag::View(_)) | None => {}
        }
        Ok(())
    }

    /// Everything the pointer does on the canvas. Gives a field to write into next.
    fn point(&mut self, ui: &mut Ui) -> Result<Option<Field>, Wrong> {
        let r = ui.feel(id("symbol canvas"), self.area);
        let Some(at) = ui.input.pointer else { return Ok(None) };
        let is_over = ui.hovers(self.area);
        if is_over && ui.input.scroll != 0.0 {
            let (k, m) = self.view();
            let to = (k * f64::from(ui.input.scroll / 240.0).exp()).clamp(3e-6, 120e-6);
            // What is under the pointer stays there.
            let off = [f64::from(at[0] - self.area.x - self.area.w / 2.0), f64::from(at[1] - self.area.y - self.area.h / 2.0)];
            let middle = [0, 1].map(|i| m[i] + off[i] / k - off[i] / to);
            self.view = Some((to, middle));
        }
        if is_over && ui.input.pressed == Some(Button::Middle) {
            self.drag = Some(Drag::View(at));
        }
        if let Some(Drag::View(from)) = &mut self.drag {
            let by = [at[0] - from[0], at[1] - from[1]];
            *from = at;
            let (k, m) = self.view();
            self.view = Some((k, [0, 1].map(|i| m[i] - f64::from(by[i]) / k)));
        }
        if is_over && ui.input.pressed == Some(Button::Left) {
            if self.tool != Tool::Choose {
                let grid = if self.tool == Tool::Pin { GRID } else { FINE };
                return self.put(self.on_symbol(at, grid));
            }
            let adds = ui.input.mods.shift || ui.input.mods.command;
            let corner = self.handles().into_iter().find(|(_, _, p)| far(at, self.to_screen(float(*p))) <= NEAR);
            let under = self.under(at);
            self.drag = Some(match (corner, under) {
                (Some((node, i, _)), _) if !adds => Drag::Corner(node, i),
                (_, Some(node)) => {
                    let is_in = self.chosen.contains(&node);
                    if adds && is_in {
                        self.chosen.retain(|n| *n != node);
                    } else if !is_in {
                        if !adds {
                            self.chosen.clear();
                        }
                        self.chosen.push(node);
                    }
                    Drag::Things(self.on_symbol(at, self.grid()))
                }
                _ => {
                    if !adds {
                        self.chosen.clear();
                    }
                    Drag::Frame(self.on_symbol(at, 1))
                }
            });
        }
        if ui.input.released.is_some() && self.drag.is_some() && !(r.held && ui.input.released != Some(Button::Left)) {
            self.drop_at(at)?;
        }
        Ok(None)
    }

    /// The corners of the one shape that is chosen.
    fn handles(&self) -> Vec<(NodeId, usize, Pt)> {
        let [node] = self.chosen[..] else { return Vec::new() };
        let Some(m) = self.marks.iter().find(|m| m.node == node && m.what != "text") else { return Vec::new() };
        m.points.iter().enumerate().map(|(i, p)| (node, i, *p)).collect()
    }

    fn draw(&self, ui: &mut Ui) {
        let area = self.area;
        let (k, middle) = self.view();
        let width = (0.254e6 * k).max(1.2) as f32;
        // A point where two lines of the grid meet, as on pages.
        let step = f64::from(GRID) * k;
        if step >= 7.0 {
            let dot = theme::QUIET.on(theme::PAGE).fade(0.45);
            let first = |from: f32, size: f32, m: f64| {
                let start = m - f64::from(size) / 2.0 / k;
                let at = (start / f64::from(GRID)).ceil() * f64::from(GRID);
                (from + ((at - start) * k) as f32, (f64::from(size) / step) as i32)
            };
            let ((x0, nx), (y0, ny)) = (first(area.x, area.w, middle[0]), first(area.y, area.h, middle[1]));
            for i in 0..=nx {
                for j in 0..=ny {
                    let at = [x0 + (f64::from(i) * step) as f32, y0 + (f64::from(j) * step) as f32];
                    ui.bar(at, [0.0, 0.0], 0.6, dot);
                }
            }
        }
        let pointer = ui.input.pointer.unwrap_or_default();
        let moved = match self.drag {
            Some(Drag::Things(from)) => self.on_symbol(pointer, self.grid()) - from,
            _ => pt(0, 0),
        };
        let lit = ui.light;
        let shift = |node: NodeId, p: Pt| if self.chosen.contains(&node) { p + moved } else { p };
        for m in self.seen_marks() {
            let is_chosen = self.chosen.contains(&m.node);
            let mut points: Vec<Pt> = m.points.iter().map(|p| shift(m.node, *p)).collect();
            if let Some(Drag::Corner(node, i)) = self.drag
                && node == m.node
            {
                points[i] = self.on_symbol(pointer, FINE);
            }
            let color = if is_chosen { lit } else { ink(Ink::Body) };
            if m.what == "rectangle" {
                let (a, b) = (self.to_screen(float(points[0])), self.to_screen(float(points[1])));
                let inside = Area::new(a[0].min(b[0]), a[1].min(b[1]), (a[0] - b[0]).abs(), (a[1] - b[1]).abs());
                ui.fill(inside, 0.0, ink(Ink::BodyFill).fade(0.6));
            }
            self.stroke(ui, &outline(&m.what, &points), width, color);
            if let (Some(words), Some(at)) = (&m.text, points.first()) {
                self.words(ui, float(*at), [1.0, 0.0], words, color);
            }
        }
        for p in self.seen_pins() {
            let is_chosen = self.chosen.contains(&p.node);
            let mut moved = p.clone();
            moved.at = shift(p.node, p.at);
            self.draw_pin(ui, &moved, width, is_chosen);
        }
        for (_, i, p) in self.handles() {
            let is_dragged = matches!(self.drag, Some(Drag::Corner(_, n)) if n == i);
            let at = if is_dragged { pointer } else { self.to_screen(float(p + moved)) };
            ui.frame(Area::new(at[0] - 4.0, at[1] - 4.0, 8.0, 8.0), 1.0, theme::PAGE, lit);
        }
        if let Some(Drag::Frame(from)) = self.drag {
            let (a, b) = (self.to_screen(float(from)), pointer);
            let frame = Area::new(a[0].min(b[0]), a[1].min(b[1]), (a[0] - b[0]).abs(), (a[1] - b[1]).abs());
            ui.frame(frame, 0.0, lit.fade(0.12), lit);
        }
        // What the next click makes.
        if self.tool == Tool::Pin && area.has(pointer) {
            let (at, side, length) = self.new_pin(self.on_symbol(pointer, GRID));
            let inner = match side {
                Beside::Left => pt(length, 0),
                Beside::Right => pt(-length, 0),
                Beside::Top => pt(0, length),
                Beside::Bottom => pt(0, -length),
            };
            self.stroke(ui, &[float(at), float(at + inner)], width * 1.6, lit);
        } else if self.tool != Tool::Choose && area.has(pointer) {
            let mut points = self.corners.clone();
            points.push(self.on_symbol(pointer, FINE));
            let what = match (self.tool, points.len()) {
                (Tool::Rectangle, 2) => "rectangle",
                (Tool::Circle, 2) => "circle",
                (Tool::Arc, 3) => {
                    points.swap(1, 2);
                    "arc"
                }
                _ => "polyline",
            };
            self.stroke(ui, &outline(what, &points), width, lit);
            let at = self.to_screen(float(self.on_symbol(pointer, FINE)));
            ui.frame(Area::new(at[0] - 3.0, at[1] - 3.0, 6.0, 6.0), 3.0, theme::PAGE, lit);
        }
    }

    fn stroke(&self, ui: &mut Ui, corners: &[[f64; 2]], width: f32, color: Color) {
        let all: Vec<[f32; 2]> = corners.iter().map(|p| self.to_screen(*p)).collect();
        all.windows(2).for_each(|w| ui.line(w[0], w[1], width, color));
    }

    fn words(&self, ui: &mut Ui, at: [f64; 2], along: [f32; 2], words: &str, color: Color) {
        let (k, _) = self.view();
        // Letters of a page are as high as their size, those of the window only two thirds of it.
        let size = (LETTER * k * 1.35) as f32;
        if size >= 5.0 {
            let at = self.to_screen(at).map(|v| v * ui.scale);
            ui.label(at, along, words, (size * ui.scale).round(), color);
        }
    }

    fn draw_pin(&self, ui: &mut Ui, p: &SymbolPin, width: f32, is_chosen: bool) {
        let lit = ui.light;
        let fade = if p.is_hidden { 0.45 } else { 1.0 };
        let color = |i| if is_chosen { lit } else { ink(i).fade(fade) };
        let (at, inner) = (float(p.at), float(p.inner()));
        self.stroke(ui, &[at, inner], if is_chosen { width * 1.6 } else { width }, color(Ink::Pin));
        // Where a wire meets it.
        let end = self.to_screen(at);
        ui.frame(Area::new(end[0] - 2.5, end[1] - 2.5, 5.0, 5.0), 2.5, theme::PAGE, color(Ink::Pin));
        let long = f64::from(p.length).max(1.0);
        let way = [(inner[0] - at[0]) / long, (inner[1] - at[1]) / long];
        if p.look.contains("inverted") {
            let r = 0.5e6;
            let m = [inner[0] - way[0] * r, inner[1] - way[1] * r];
            let ring = |i: i32| f64::from(i) / 16.0 * std::f64::consts::TAU;
            let ring: Vec<[f64; 2]> = (0..=16).map(ring).map(|t| [m[0] + r * t.cos(), m[1] + r * t.sin()]).collect();
            self.stroke(ui, &ring, width, color(Ink::Pin));
        }
        if p.look.contains("clock") {
            let (s, side) = (0.9e6, [-way[1], way[0]]);
            let corner = |f: f64| [inner[0] + side[0] * s * f, inner[1] + side[1] * s * f];
            let tip = [inner[0] + way[0] * s * 1.4, inner[1] + way[1] * s * 1.4];
            self.stroke(ui, &[corner(-1.0), tip, corner(1.0)], width, color(Ink::Pin));
        }
        let is_level = matches!(p.side, Beside::Left | Beside::Right);
        let along = if is_level { [1.0, 0.0] } else { [0.0, -1.0] };
        let (k, _) = self.view();
        let style = text((LETTER * k * 1.35) as f32, theme::TEXT).medium();
        let middle = |over: f64| {
            let over = if is_level { [0.0, over] } else { [over, 0.0] };
            [(at[0] + inner[0]) / 2.0 + over[0], (at[1] + inner[1]) / 2.0 + over[1]]
        };
        let is_over = self.room == 0 && self.shows[0] && !p.name.is_empty();
        if is_over && p.length > 0 {
            self.words(ui, middle(-0.95e6), along, &p.name, color(Ink::PinName));
        } else if self.shows[0] && !p.name.is_empty() && style.size >= 5.0 {
            // Names are written around their middle, but have to start at the box.
            let half = f64::from(ui.width(&p.name, style)) / 2.0 / k + f64::from(self.room);
            self.words(ui, [inner[0] + way[0] * half, inner[1] + way[1] * half], along, &p.name, color(Ink::PinName));
        }
        if self.shows[1] && p.length > 0 {
            let over = if is_over { 0.95e6 } else { -0.95e6 };
            self.words(ui, middle(over), along, &p.number, color(Ink::PinNumber));
        }
    }
}

impl Desk {
    pub fn line(&mut self) -> Option<&mut Line> {
        self.typing.as_mut().map(|t| &mut t.1)
    }

    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    fn kept(&self, field: Field) -> String {
        let Some(open) = &self.open else { return String::new() };
        let pins = open.chosen_pins();
        let pin = pins.first();
        match field {
            Field::Number => pin.map_or_else(String::new, |p| p.number.clone()),
            Field::Name => pin.map_or_else(String::new, |p| p.name.clone()),
            Field::Length if pins.iter().any(|p| p.length != pins[0].length) => String::new(),
            Field::Length => pin.map_or_else(String::new, |p| format_mm(p.length)),
            Field::Words => {
                let mark = open.marks.iter().find(|m| open.chosen.contains(&m.node));
                mark.and_then(|m| m.text.clone()).unwrap_or_default()
            }
            Field::Part => open.draft.title(),
            _ => open.draft.text(field.in_file()),
        }
    }

    /// Does something to the symbol, and says why if it can't be done.
    fn change<T>(&mut self, work: impl FnOnce(&mut Open) -> Result<T, Wrong>) -> Option<T> {
        let open = self.open.as_mut()?;
        let result = work(open);
        open.look();
        self.is_warned = false;
        match result {
            Ok(done) => {
                self.why = None;
                Some(done)
            }
            Err(e) => {
                self.why = Some(e.0);
                None
            }
        }
    }

    /// Takes what was typed.
    fn settle(&mut self) {
        let Some((field, line)) = self.typing.take() else { return };
        let new = line.text().trim().to_owned();
        if new == self.kept(field) {
            return;
        }
        self.change(|o| {
            let set = |change: PinChange, o: &mut Open| {
                let pins: Vec<NodeId> = o.chosen_pins().iter().map(|p| p.node).collect();
                o.draft.change(&pins, &change)
            };
            match field {
                Field::Number => set(PinChange { number: Some(new), ..PinChange::default() }, o),
                Field::Name => {
                    // What a pin does mostly follows from its name.
                    let is_open = |p: &&SymbolPin| p.name.is_empty() && p.kind == "passive";
                    let kind = o.chosen_pins().into_iter().next().filter(is_open).map(|p| Pin::new(&p.number, &new).kind);
                    let kind = kind.map(|k| k.in_file().to_owned());
                    set(PinChange { name: Some(new), kind, ..PinChange::default() }, o)
                }
                Field::Length => match parse_mm(&new) {
                    Some(length) => set(PinChange { length: Some(length), ..PinChange::default() }, o),
                    None => Err(Wrong("The length is a number of millimetres, such as 2.54".to_owned())),
                },
                Field::Words => match o.chosen[..] {
                    [node] => o.draft.set_words(node, &new),
                    _ => Ok(()),
                },
                Field::Part => o.draft.rename(&new),
                _ => o.draft.set_text(field.in_file(), &new),
            }
        });
    }

    fn begin(&mut self, field: Field) {
        self.settle();
        self.typing = Some((field, Line::new(self.kept(field))));
        self.typed_in = Area::default();
    }

    fn field(&mut self, ui: &mut Ui, area: Area, field: Field, hint: &str) {
        let r = ui.sense(id(field.name()), area);
        let is_now = self.typing.as_ref().is_some_and(|t| t.0 == field);
        let edge = if is_now { ui.light } else { theme::CONTROL };
        ui.frame(area, theme::SMALL_RADIUS, theme::FIELD, edge);
        let inner = area.inset(8.0, 0.0);
        let style = text(theme::BODY, theme::TEXT);
        if let Some((_, line)) = self.typing.as_mut().filter(|_| is_now) {
            ui.typed(id(("symbol typed", field)), inner, line, 20.0, style);
            self.typed_in = area;
            return;
        }
        let kept = self.kept(field);
        match kept.is_empty() {
            true => ui.text(inner, Side::Left, hint, text(theme::BODY, theme::QUIET)),
            false => ui.text(inner, Side::Left, &kept, style),
        };
        if r.clicked {
            self.begin(field);
        }
    }

    /// Takes the keys.
    fn hear(&mut self, ui: &mut Ui) -> Option<Pressed> {
        let typed = std::mem::take(&mut ui.input.text);
        if let Some((_, line)) = self.typing.as_mut().filter(|_| !typed.is_empty()) {
            line.insert(&typed);
        }
        let mods = ui.input.mods;
        let mut out = None;
        for key in std::mem::take(&mut ui.input.keys) {
            if let Some((field, line)) = &mut self.typing {
                let field = *field;
                match key {
                    Key::Escape => self.typing = None,
                    Key::Enter => self.settle(),
                    Key::Tab => {
                        let next = match field {
                            Field::Number => Field::Name,
                            Field::Name => Field::Number,
                            Field::Part => Field::What,
                            Field::What => Field::Sheet,
                            other => other,
                        };
                        self.begin(next);
                    }
                    key => drop(line.key(key, mods)),
                }
                continue;
            }
            out = self.key(key, mods).or(out);
        }
        out
    }

    fn key(&mut self, key: Key, mods: Mods) -> Option<Pressed> {
        let Some(open) = &mut self.open else { return (key == Key::Escape).then_some(Pressed::Close) };
        let by = |x: i32, y: i32| pt(x, y);
        let step = open.grid();
        match key {
            Key::Escape if open.step_back() => {}
            Key::Escape => return Some(Pressed::Close),
            Key::Letter('s') if mods.command => return Some(Pressed::Save),
            Key::Letter('z') if mods.command && mods.shift => self.back(false),
            Key::Letter('y') if mods.command => self.back(false),
            Key::Letter('z') if mods.command => self.back(true),
            Key::Letter('a') if mods.command => {
                let all = open.seen_pins().map(|p| p.node).chain(open.seen_marks().map(|m| m.node)).collect();
                open.chosen = all;
            }
            Key::Enter => drop(self.change(Open::end_line)),
            Key::Delete | Key::Backspace => self.delete(),
            Key::Letter('r') if !open.chosen.is_empty() => drop(self.change(|o| o.draft.turn(&o.chosen))),
            Key::Up => self.nudge(by(0, -step)),
            Key::Down => self.nudge(by(0, step)),
            Key::Left => self.nudge(by(-step, 0)),
            Key::Right => self.nudge(by(step, 0)),
            _ => {}
        }
        None
    }

    fn nudge(&mut self, by: Pt) {
        self.change(|o| o.draft.shift(&o.chosen, by));
    }

    fn delete(&mut self) {
        self.change(|o| o.draft.remove(&o.chosen));
    }

    fn back(&mut self, undo: bool) {
        self.change(|o| {
            o.corners.clear();
            if undo { o.draft.draft.undo() } else { o.draft.draft.redo() };
            Ok(())
        });
    }

    /// The tools above the canvas.
    fn tools(&mut self, ui: &mut Ui, mut row: Area) {
        let Some(open) = &mut self.open else { return };
        let before = open.tool;
        let choices = [
            ("Choose", Tool::Choose, 70.0),
            ("Pin", Tool::Pin, 50.0),
            ("Box", Tool::Rectangle, 50.0),
            ("Line", Tool::Line, 50.0),
            ("Circle", Tool::Circle, 60.0),
            ("Arc", Tool::Arc, 50.0),
            ("Text", Tool::Text, 50.0),
        ];
        for (name, tool, w) in choices {
            if ui.button(&format!("draw {name}"), row.cut_left(w), name, open.tool == tool) {
                open.tool = tool;
            }
            row.cut_left(2.0);
        }
        if open.tool != before {
            open.corners.clear();
            open.chosen.clear();
        }
        let (undo, redo) = (open.draft.draft.can_undo(), open.draft.draft.can_redo());
        let units = open.draft.units();
        let place = row.cut_right(28.0);
        if redo && ui.icon_button("redo symbol", place, Icon::Redo, false) {
            self.back(false);
        }
        let place = row.cut_right(28.0);
        if undo && ui.icon_button("undo symbol", place, Icon::Undo, false) {
            self.back(true);
        }
        let Some(open) = &mut self.open else { return };
        if ui.icon_button("fit symbol", row.cut_right(28.0), Icon::Fit, false) {
            open.view = None;
        }
        // Parts of a symbol that are placed one by one, such as the amplifiers of an LM358.
        if units > 1 {
            row.cut_right(GAP);
            if ui.icon_button("next unit", row.cut_right(24.0), Icon::After, false) {
                (open.unit, open.view) = (open.unit % units + 1, None);
                open.chosen.clear();
            }
            let words = format!("Unit {} of {units}", open.unit);
            ui.text(row.cut_right(84.0), Side::Center, &words, text(theme::BODY, theme::QUIET));
        }
    }

    /// All pins, by their numbers.
    fn list(&mut self, ui: &mut Ui, area: Area) {
        let Some(open) = &mut self.open else { return };
        let mut pins: Vec<&SymbolPin> = open.pins.iter().collect();
        let order = |p: &SymbolPin| (p.number.parse::<u32>().unwrap_or(u32::MAX), p.number.clone(), p.unit);
        pins.sort_by_cached_key(|p| order(p));
        let wrong: Vec<NodeId> = open.mistakes.iter().filter(|m| m.is_bad).flat_map(|m| m.at.clone()).collect();
        let mut taken = None;
        ui.scrolled("symbol pins", area, |ui, at| {
            let mut rest = Area { h: 1e6, ..at };
            for p in &pins {
                let row = rest.cut_top(theme::ROW);
                if row.bottom() < area.y || row.y > area.bottom() {
                    continue;
                }
                let is_chosen = open.chosen.contains(&p.node);
                let r = ui.sense(id(("symbol pin", p.node.index())), row);
                if is_chosen || r.hovered {
                    ui.fill(row, 0.0, if is_chosen { theme::PRESSED } else { theme::HOVER });
                }
                let mut cells = row.inset(10.0, 0.0);
                let color = if wrong.contains(&p.node) { theme::ERROR } else { theme::QUIET };
                ui.text(cells.cut_left(38.0), Side::Left, &p.number, text(theme::BODY, color));
                let quiet = text(theme::SMALL, theme::QUIET);
                ui.text(cells.cut_right(76.0), Side::Left, kind_name(&p.kind), quiet);
                let style = text(theme::BODY, theme::TEXT);
                ui.text(cells, Side::Left, &p.name, if is_chosen { style.semibold() } else { style });
                if r.clicked {
                    taken = Some((p.node, p.unit));
                }
            }
            rest.y - at.y
        });
        if let Some((node, unit)) = taken {
            let adds = ui.input.mods.shift || ui.input.mods.command;
            if !adds {
                open.chosen.clear();
            }
            open.tool = Tool::Choose;
            open.chosen.push(node);
            if unit > 0 && unit != open.unit {
                (open.unit, open.view) = (unit, None);
            }
        }
    }

    /// What is chosen, or the part itself.
    fn facts(&mut self, ui: &mut Ui, area: Area) {
        let Some(open) = &self.open else { return };
        let pins: Vec<SymbolPin> = open.chosen_pins().into_iter().cloned().collect();
        let count = open.chosen.len();
        let (shows, is_box) = (open.shows, open.marks.iter().all(|m| m.what == "rectangle"));
        let has_words = open.marks.iter().any(|m| open.chosen.contains(&m.node) && m.what == "text");
        let mut rest = area;
        let head = text(theme::BODY, theme::TEXT).semibold();
        let quiet = text(theme::BODY, theme::QUIET);
        let ask = |desk: &mut Desk, ui: &mut Ui, rest: &mut Area, name: &str, field, hint: &str| {
            let mut row = rest.cut_top(theme::BUTTON);
            rest.cut_top(6.0);
            ui.text(row.cut_left(NAMES), Side::Left, name, quiet);
            desk.field(ui, row, field, hint);
        };
        if pins.is_empty() {
            let title = match count {
                0 => "The part",
                1 if has_words => "A text",
                1 => "A shape",
                _ => "Several shapes",
            };
            ui.text(rest.cut_top(24.0), Side::Left, title, head);
            if count == 0 {
                ask(self, ui, &mut rest, "Name", Field::Part, "Such as TPS54331");
                ask(self, ui, &mut rest, "Letter", Field::Letter, "Such as U");
                ask(self, ui, &mut rest, "What it is", Field::What, "Such as a step-down converter");
                ask(self, ui, &mut rest, "Datasheet", Field::Sheet, "Its address on the web");
                let words = [("Names at the pins", Words::Names), ("Numbers at the pins", Words::Numbers)];
                for ((name, what), on) in words.into_iter().zip(shows) {
                    if ui.check(name, rest.cut_top(24.0), name, on) {
                        self.change(|o| o.draft.show(what, !on));
                    }
                }
                rest.cut_top(6.0);
                // Others, such as transistors, have a form that people know.
                if !is_box {
                    return;
                }
                if ui.side_button("arrange symbol", rest.cut_top(theme::BUTTON), "Arrange the pins for me") {
                    self.change(|o| {
                        o.view = None;
                        o.draft.arrange()
                    });
                }
                rest.cut_top(4.0);
                let words = "Supplies go to the top, grounds to the bottom, inputs to the left and outputs to the right.";
                ui.paragraph(rest, words, LINE, text(theme::SMALL, theme::QUIET));
                return;
            }
            if has_words && count == 1 {
                ask(self, ui, &mut rest, "Words", Field::Words, "Text");
            }
            self.last_buttons(ui, rest);
            return;
        }
        let title = if pins.len() == 1 { format!("Pin {}", pins[0].number) } else { format!("{} pins", pins.len()) };
        ui.text(rest.cut_top(24.0), Side::Left, &title, head);
        if pins.len() == 1 {
            ask(self, ui, &mut rest, "Number", Field::Number, "1");
            ask(self, ui, &mut rest, "Name", Field::Name, "Such as VIN");
        }
        ask(self, ui, &mut rest, "Length", Field::Length, if pins.len() == 1 { "2.54" } else { "Not all the same" });
        let same = |f: &dyn Fn(&SymbolPin) -> String| {
            let first = f(&pins[0]);
            pins.iter().all(|p| f(p) == first).then_some(first)
        };
        let mut change = PinChange::default();
        if pins.len() == 1 {
            let bare = pins[0].name.strip_prefix("~{").and_then(|n| n.strip_suffix('}'));
            let on = bare.is_some_and(|b| !b.contains('}'));
            if ui.check("line over name", rest.cut_top(24.0), "Active when low: a line over its name", on) {
                change.name = Some(bare.filter(|_| on).map_or_else(|| format!("~{{{}}}", pins[0].name), str::to_owned));
            }
        }
        rest.cut_top(4.0);
        ui.text(rest.cut_top(20.0), Side::Left, "What it does", quiet);
        let kind = same(&|p| p.kind.clone());
        let all: Vec<&str> = Kind::ALL.iter().map(|k| k.in_file()).collect();
        for some in all.chunks(3) {
            let mut row = rest.cut_top(24.0);
            let w = row.w / 3.0;
            for one in some {
                let place = row.cut_left(w).inset(1.0, 1.0);
                if ui.button(&format!("pin is {one}"), place, kind_name(one), kind.as_deref() == Some(one)) {
                    change.kind = Some((*one).to_owned());
                }
            }
        }
        rest.cut_top(6.0);
        ui.text(rest.cut_top(20.0), Side::Left, "Side of the box", quiet);
        let now = same(&|p| format!("{:?}", p.side));
        let mut row = rest.cut_top(24.0);
        for (name, side) in SIDES {
            let place = row.cut_left(area.w / 4.0).inset(1.0, 1.0);
            if ui.button(&format!("pin at {name}"), place, name, now == Some(format!("{side:?}"))) {
                change.side = Some(side);
            }
        }
        rest.cut_top(6.0);
        ui.text(rest.cut_top(20.0), Side::Left, "Form", quiet);
        let look = same(&|p| p.look.clone());
        let mut row = rest.cut_top(24.0);
        for (name, one) in [("Plain", "line"), ("Circle", "inverted"), ("Clock", "clock")] {
            let place = row.cut_left(area.w / 3.0).inset(1.0, 1.0);
            if ui.button(&format!("pin form {name}"), place, name, look.as_deref() == Some(one)) {
                change.look = Some(one.to_owned());
            }
        }
        rest.cut_top(4.0);
        let is_hidden = pins.iter().all(|p| p.is_hidden);
        if ui.check("hidden pin", rest.cut_top(24.0), "Hidden on the page", is_hidden) {
            change.is_hidden = Some(!is_hidden);
        }
        rest.cut_top(4.0);
        if change != PinChange::default() {
            self.settle();
            let nodes: Vec<NodeId> = pins.iter().map(|p| p.node).collect();
            self.change(|o| o.draft.change(&nodes, &change));
        }
        self.last_buttons(ui, rest);
    }

    fn last_buttons(&mut self, ui: &mut Ui, mut rest: Area) {
        let two = self.open.as_ref().map(|o| o.chosen_pins().iter().map(|p| p.node).collect::<Vec<_>>());
        if let Some([a, b]) = two.as_deref() {
            if ui.side_button("swap pins", rest.cut_top(theme::BUTTON), "Swap their numbers") {
                self.change(|o| o.draft.swap(*a, *b));
            }
            rest.cut_top(6.0);
        }
        let mut row = rest.cut_top(theme::BUTTON);
        if ui.side_button("turn chosen", row.cut_left(row.w / 2.0 - 3.0), "Turn") {
            self.change(|o| o.draft.turn(&o.chosen));
        }
        row.cut_left(6.0);
        if ui.side_button("delete chosen", row, "Delete") {
            self.delete();
        }
    }

    /// Which symbol it is about.
    fn ask(&self, ui: &mut Ui, area: Area) -> Option<Pressed> {
        let mut out = None;
        let mut rest = area;
        let words = "Draw a new symbol, or change one of yours. To change another one, choose it in the schematic first.";
        let h = ui.paragraph(rest, words, LINE, text(theme::BODY, theme::QUIET));
        rest.cut_top(h + 10.0);
        if ui.main_button("Draw a new one", rest.cut_top(30.0).cut_left(160.0)) {
            out = Some(Pressed::New);
        }
        rest.cut_top(14.0);
        if self.own.is_empty() {
            return out;
        }
        ui.text(rest.cut_top(24.0), Side::Left, "Your parts", text(theme::BODY, theme::TEXT).semibold());
        ui.scrolled("own symbols", rest, |ui, at| {
            let mut rest = Area { h: 1e6, ..at };
            for name in &self.own {
                let row = rest.cut_top(theme::ROW);
                let r = ui.sense(id(("own symbol", name)), row);
                if r.hovered {
                    ui.fill(row, 0.0, theme::HOVER);
                }
                ui.text(row.inset(8.0, 0.0), Side::Left, name, text(theme::BODY, theme::TEXT));
                if r.clicked {
                    out = Some(Pressed::Own(name.clone()));
                }
            }
            rest.y - at.y
        });
        out
    }
}

impl App {
    /// Opens the window: with the symbol that is chosen in the schematic, or with the question which.
    pub(crate) fn draw_symbol(&mut self) {
        self.drop_tool();
        (self.palette, self.chooser) = (None, None);
        let own = self.own_parts().map(|s| s.names()).unwrap_or_default();
        let mut desk = Desk { open: None, own, typing: None, typed_in: Area::default(), why: None, is_warned: false };
        if let Some((lib_id, text)) = self.chosen_symbol() {
            let store = self.own_parts();
            let own = store.as_ref().and_then(|s| Some((s, lib_id.strip_prefix(&format!("{}:", s.name()))?)));
            // The library may have a newer one than the page.
            let mine = own.and_then(|(s, name)| std::fs::read_to_string(s.symbol_file(name)).ok());
            let is_own = mine.is_some();
            match SymbolDraft::read(mine.as_ref().unwrap_or(&text), None) {
                Ok(draft) => desk.open = Some(Open::new(draft, Some(lib_id), is_own)),
                Err(e) => return self.tell(e.0, true),
            }
        }
        self.desk = Some(desk);
        self.hover(None);
    }

    /// The part of the schematic that is chosen, if it is only one: its name in the library, and the
    /// symbol as the page has it.
    pub(crate) fn chosen_symbol(&self) -> Option<(String, String)> {
        let doc = self.doc.as_ref()?;
        let pages = doc.pages.as_ref()?;
        let [Target::Part(p)] = doc.selection[..] else { return None };
        let Owner::Symbol(s) = pages.owner(p) else { return None };
        let (_, page) = &pages.design.pages[pages.design.sheets[pages.sheet].page];
        let symbol = page.symbols.get(s as usize)?;
        let lib = page.library.get(symbol.lib?)?;
        let mut file = Doc::parse("(kicad_symbol_lib (version 20241209) (generator \"ecad\"))").ok()?;
        let copy = file.import(&page.doc, lib.node);
        // On a page the library stands before the name.
        let bare = symbol.lib_id.rsplit(':').next()?.to_owned();
        let own = file.arg(copy, 0)?;
        file.set_str(own, &bare);
        file.append(file.root(), copy);
        Some((symbol.lib_id.clone(), file.write(Style::Normal)))
    }

    /// Whether one part is chosen whose symbol can be changed. Those of supplies and grounds are left
    /// alone, as their name is the net.
    pub(crate) fn has_own_symbol(&self) -> bool {
        let one = || {
            let doc = self.doc.as_ref()?;
            let pages = doc.pages.as_ref()?;
            let [Target::Part(p)] = doc.selection[..] else { return None };
            let Owner::Symbol(s) = pages.owner(p) else { return None };
            let page = &pages.design.pages[pages.design.sheets[pages.sheet].page].1;
            Some(!reference(page.symbols.get(s as usize)?).starts_with('#'))
        };
        one().unwrap_or(false)
    }

    /// What the window says is wrong with the symbol. `None` if it is closed, or asks which symbol.
    pub fn wrong_with_symbol(&self) -> Option<Vec<String>> {
        let desk = self.desk.as_ref()?;
        let open = desk.open.as_ref()?;
        let all = open.mistakes.iter().filter(|m| m.is_bad).map(|m| m.text.clone());
        Some(desk.why.iter().cloned().chain(all).collect())
    }

    /// Where a pin of the open symbol meets its wire, in pixels.
    pub fn place_of_pin(&self, number: &str) -> Option<[f64; 2]> {
        let open = self.desk.as_ref()?.open.as_ref()?;
        let pin = open.pins.iter().find(|p| p.number == number)?;
        let at = open.to_screen([
            f64::from(pin.at.x / 2 + pin.inner().x / 2),
            f64::from(pin.at.y / 2 + pin.inner().y / 2),
        ]);
        Some(at.map(|v| f64::from(v * self.ui.scale)))
    }

    /// Where the open symbol is drawn, in pixels: left, top, width and height.
    pub fn place_of_symbol(&self) -> Option<[f64; 4]> {
        let a = self.desk.as_ref()?.open.as_ref()?.area;
        Some([a.x, a.y, a.w, a.h].map(|v| f64::from(v * self.ui.scale)))
    }

    /// The pins of the open symbol, as number and name.
    pub fn drawn_pins(&self) -> Vec<(String, String)> {
        let open = self.desk.as_ref().and_then(|d| d.open.as_ref());
        open.into_iter().flat_map(|o| &o.pins).map(|p| (p.number.clone(), p.name.clone())).collect()
    }

    pub(crate) fn show_desk(&mut self, window: Area) {
        let Some(mut desk) = self.desk.take() else { return };
        let ui = &mut self.ui;
        ui.covered = true;
        ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        // First of all: what was typed belongs to what is still chosen.
        let is_outside = ui.input.pointer.is_some_and(|p| !desk.typed_in.has(p));
        if ui.input.pressed.is_some() && is_outside {
            desk.settle();
        }
        let mut pressed = desk.hear(ui);
        let is_open = desk.open.is_some();
        let (w, h) = if is_open { (1240.0_f32, 860.0_f32) } else { (560.0, 460.0) };
        let (w, h) = (w.min(window.w - 24.0), h.min(window.h - 24.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        ui.panel(area);
        let mut rest = area.inset(20.0, 16.0);
        let mut row = rest.cut_top(28.0);
        let title = desk.open.as_ref().map_or("Draw a symbol".to_owned(), |o| o.draft.title());
        let style = text(theme::TITLE, theme::TEXT).semibold();
        let used = ui.text(row, Side::Left, &title, style);
        if let Some(o) = &desk.open {
            row.cut_left(used + 14.0);
            let words = match (&o.origin, o.is_own) {
                (Some(_), true) => "One of your own parts".to_owned(),
                (Some(from), false) => format!("From {}. Your change is saved as a part of your own", from.split(':').next().unwrap_or_default()),
                (None, _) => "A new part".to_owned(),
            };
            ui.text(row, Side::Left, &words, text(theme::BODY, theme::QUIET));
        }
        rest.cut_top(8.0);
        let mut foot = rest.cut_bottom(30.0);
        rest.cut_bottom(10.0);
        if is_open {
            let list = rest.cut_left(LIST);
            rest.cut_left(12.0);
            let facts = rest.cut_right(FACTS);
            rest.cut_right(12.0);
            desk.tools(ui, rest.cut_top(theme::BUTTON));
            rest.cut_top(GAP);
            let hint = rest.cut_bottom(22.0);
            ui.frame(rest, theme::SMALL_RADIUS, theme::PAGE, theme::PANEL_EDGE);
            if let Some(open) = &mut desk.open {
                open.area = rest.inset(1.0, 1.0);
                // It stays while one draws, and would jump with each new pin otherwise.
                open.view = Some(open.view());
            }
            let next = desk.change_by_pointer(ui);
            if let Some(field) = next {
                desk.begin(field);
            }
            if let Some(open) = &desk.open {
                theme::over(Some(theme::Over::Page));
                ui.clipped(open.area, |ui| open.draw(ui));
                theme::over(None);
                let quiet = text(theme::SMALL, theme::QUIET);
                ui.text(hint, Side::Left, open.tool.asks(open.corners.len()), quiet);
            }
            ui.frame(list, theme::SMALL_RADIUS, theme::FIELD, theme::PANEL_EDGE);
            desk.list(ui, list.inset(1.0, 1.0));
            desk.facts(ui, facts);
            let can_save = desk.open.as_ref().is_some_and(|o| o.draft.draft.is_changed() && !o.mistakes.iter().any(|m| m.is_bad));
            if can_save && ui.main_button("Save the symbol", foot.cut_right(140.0)) {
                pressed = Some(Pressed::Save);
            }
            foot.cut_right(8.0);
            let word = if desk.is_warned { "Close without saving" } else { "Close" };
            if ui.side_button("close symbol", foot.cut_right(if desk.is_warned { 160.0 } else { 80.0 }), word) {
                pressed = Some(Pressed::Close);
            }
            // The worst thing first, in one line.
            let bad = desk.open.as_ref().and_then(|o| o.mistakes.first());
            let words = desk.why.as_deref().map(|w| (w, true)).or(bad.map(|m| (&*m.text, m.is_bad)));
            if let Some((words, is_bad)) = words {
                let color = if is_bad { theme::ERROR } else { theme::WARNING };
                ui.text(foot, Side::Left, words, text(theme::BODY, color));
            } else {
                ui.text(foot, Side::Left, "Compare each pin with the datasheet", text(theme::BODY, theme::QUIET));
            }
        } else {
            pressed = desk.ask(ui, rest).or(pressed);
            if ui.side_button("close symbol", foot.cut_right(80.0), "Close") {
                pressed = Some(Pressed::Close);
            }
        }
        self.desk = Some(desk);
        if let Some(pressed) = pressed {
            self.press_on_desk(pressed);
        }
    }

    fn press_on_desk(&mut self, pressed: Pressed) {
        let store = self.own_parts();
        let Some(desk) = &mut self.desk else { return };
        desk.settle();
        match pressed {
            Pressed::New => {
                desk.open = SymbolDraft::read(EMPTY, None).ok().map(|d| Open::new(d, None, false));
                desk.begin(Field::Part);
            }
            Pressed::Own(name) => {
                let Some(store) = store else { return };
                let text = std::fs::read_to_string(store.symbol_file(&name)).map_err(|e| Wrong(e.to_string()));
                match text.and_then(|t| SymbolDraft::read(&t, None)) {
                    Ok(draft) => {
                        let id = format!("{}:{}", store.name(), draft.name());
                        desk.open = Some(Open::new(draft, Some(id), true));
                    }
                    Err(e) => self.tell(format!("{name} could not be opened: {e}"), true),
                }
            }
            Pressed::Close => {
                let is_changed = desk.open.as_ref().is_some_and(|o| o.draft.draft.is_changed());
                if is_changed && !desk.is_warned {
                    desk.is_warned = true;
                    desk.why = Some("What you changed is not saved yet".to_owned());
                } else {
                    self.desk = None;
                }
            }
            Pressed::Save => self.save_symbol(),
        }
    }

    /// Puts the symbol into the own library, and into the schematic in place of what it was.
    fn save_symbol(&mut self) {
        let store = self.own_parts();
        let (Some(desk), Some(store)) = (&mut self.desk, store) else { return };
        let Some(open) = &desk.open else { return };
        if open.mistakes.iter().any(|m| m.is_bad) {
            return;
        }
        let name = open.draft.name();
        let was = open.origin.as_ref().and_then(|o| o.rsplit(':').next());
        let is_same = open.is_own && was == Some(&*name);
        let mut found = Found::default();
        found.add("drawn.kicad_sym", open.draft.draft.write().as_bytes());
        let added = store.add(&found, if is_same { Same::Replace } else { Same::KeepBoth });
        let added = match added {
            Ok(added) => added.into_iter().next(),
            Err(e) => {
                desk.why = Some(format!("It could not be saved: {}", crate::unread::unwritten(&e)));
                return;
            }
        };
        let Some(id) = added.and_then(|a| a.symbol) else { return };
        let origin = open.origin.clone();
        self.desk = None;
        self.shelves.renew(self.own_parts.as_deref(), &self.compute, &self.wake);
        let (changed, kept) = origin.map(|o| self.put_drawn(&store, &o, &id)).unwrap_or_default();
        let mut words = format!("{id} is saved");
        if !changed.is_empty() {
            words += &format!(". {} now {} it", few(&changed), if changed.len() == 1 { "has" } else { "have" });
        }
        if !kept.is_empty() {
            words += &format!(
                ". {} {} the old symbol, as pins moved and wires would end in the open. Place the new one there",
                few(&kept),
                if kept.len() == 1 { "keeps" } else { "keep" }
            );
        }
        self.tell(words, !kept.is_empty());
    }

    /// Gives all symbols of the schematic that were drawn from `old` the new one. Gives those that have
    /// it now, and those whose wires would not meet the pins any more.
    fn put_drawn(&mut self, store: &Store, old: &str, id: &str) -> (Vec<String>, Vec<String>) {
        let none = || (Vec::new(), Vec::new());
        let name = id.rsplit(':').next().unwrap_or_default();
        let source = std::fs::read_to_string(store.symbol_file(name)).ok().and_then(|t| Doc::parse(t).ok());
        let Some(source) = source else { return none() };
        if self.refuses() {
            return none();
        }
        let Some(doc) = self.doc.as_mut().filter(|d| d.is_schematic()) else { return none() };
        let (mut changed, mut kept) = none();
        let done = doc.change_design("Change a symbol", |all, _| {
            for i in 0..all.design().pages.len() {
                let page = &all.design().pages[i].1;
                let mine: Vec<(NodeId, String)> = page
                    .symbols
                    .iter()
                    .filter(|s| s.lib_id == old)
                    .map(|s| (s.node, reference(s)))
                    .collect();
                for (node, reference) in mine {
                    let is_done = all.page(i).exchange_symbol(node, &source, id)?;
                    if is_done { &mut changed } else { &mut kept }.push(reference);
                }
            }
            Ok::<_, EditError>(None)
        });
        match done {
            Ok(()) if !changed.is_empty() => {
                self.behind = true;
                self.after_change();
            }
            Ok(()) => {}
            Err(e) => {
                self.tell(format!("The schematic could not be changed: {e}"), true);
                return none();
            }
        }
        (changed, kept)
    }
}

fn reference(s: &ecad_schematic::Symbol) -> String {
    s.fields.iter().find(|f| f.name == "Reference").map_or_else(String::new, |f| f.value.clone())
}

pub(crate) fn few(all: &[String]) -> String {
    let mut all = all.to_vec();
    all.sort();
    all.dedup();
    match all.len() {
        0..=4 => all.join(", "),
        n => format!("{} and {} more", all[..4].join(", "), n - 4),
    }
}

impl Desk {
    fn change_by_pointer(&mut self, ui: &mut Ui) -> Option<Field> {
        let is_acting = ui.input.pressed.is_some() || ui.input.released.is_some();
        if !is_acting {
            // Only the view changes, which needs no new look at the symbol.
            return self.open.as_mut().and_then(|o| o.point(ui).ok().flatten());
        }
        self.change(|o| o.point(ui)).flatten()
    }
}
