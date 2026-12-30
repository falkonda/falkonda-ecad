//! The window to draw the footprint of a part, or to change it: pads, holes, lines, texts and the free
//! room. What it does is done by `ecad-draft`, as in `ecad parts pads`.

use crate::app::App;
use crate::document::{Document, Target};
use crate::facts::Unit;
use crate::gpu;
use crate::icons::Icon;
use crate::input::{Button, Key, Mods};
use crate::line::Line;
use crate::measure;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, id, text};
use ecad_board::{Layer, PadKind};
use ecad_draft::{
    Drawn, DrawnPad, FootprintDraft, Join, Mistake, Mounting, NewDrawing, Order, PadChange, Picture, ROOM, Wrong,
    usual_pen,
};
use ecad_geom::{Nm, Pt, Rect, format_mm, pt};
use ecad_poly::{PolySet, Segment};
use ecad_render::{Paint, View};
use ecad_scene::{Scene, Surface};
use ecad_sexpr::{NodeId, Style};
use std::collections::HashMap;

const LINE: f32 = 18.0;
const GAP: f32 = 8.0;
const LIST: f32 = 232.0;
const FACTS: f32 = 280.0;
const NAMES: f32 = 78.0;
/// How near the pointer has to be, in points.
const NEAR: f32 = 6.0;
/// What one moves by, until somebody says another grid.
const GRID: Nm = 50_000;
/// Between the rows of facts.
const STEP: f32 = 6.0;

/// The layers one draws on, by what they are for. Those with a side can be on the back too.
const LAYERS: [(&str, &str); 8] = [
    ("Print", "F.SilkS"),
    ("Body", "F.Fab"),
    ("Free room", "F.CrtYd"),
    ("Copper", "F.Cu"),
    ("Mask open", "F.Mask"),
    ("Paste", "F.Paste"),
    ("Board edge", "Edge.Cuts"),
    ("Notes", "Dwgs.User"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Choose,
    Pad,
    Hole,
    Line,
    Rectangle,
    Circle,
    Arc,
    Shape,
    Text,
    Origin,
}

impl Tool {
    /// What to click next, after so many clicks.
    fn asks(self, done: usize) -> &'static str {
        match (self, done) {
            (Tool::Choose, _) => "Click a pad or a line to change it. Drag it to move it",
            (Tool::Pad, _) => "Click where the pad goes. It is like the last one, with the next number",
            (Tool::Hole, _) => "Click where the hole goes",
            (Tool::Line, 0) => "Click where the line starts",
            (Tool::Line, _) => "Click the next corner. Enter ends the line",
            (Tool::Rectangle, 0) => "Click a corner of the box",
            (Tool::Rectangle, _) => "Click the corner across",
            (Tool::Circle, 0) => "Click the middle of the circle",
            (Tool::Circle, _) => "Click a place on the circle",
            (Tool::Arc, 0) => "Click where the arc starts",
            (Tool::Arc, 1) => "Click where it ends",
            (Tool::Arc, _) => "Click a place that it goes through",
            (Tool::Shape, 0) => "Click the first corner of the filled shape",
            (Tool::Shape, _) => "Click the next corner. Enter closes the shape",
            (Tool::Text, _) => "Click where the text goes",
            (Tool::Origin, _) => "Click the place that the part is held by",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Field {
    Number,
    X,
    Y,
    Width,
    Height,
    HoleWidth,
    HoleHeight,
    Round,
    Turn,
    MaskMargin,
    PasteMargin,
    Clearance,
    Words,
    Letters,
    Pen,
    Copies,
    CopyX,
    CopyY,
    First,
    Grid,
    Name,
    About,
    Tags,
    Model,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Field::Number => "pad number",
            Field::X => "pad x",
            Field::Y => "pad y",
            Field::Width => "pad width",
            Field::Height => "pad height",
            Field::HoleWidth => "hole width",
            Field::HoleHeight => "hole height",
            Field::Round => "pad corners",
            Field::Turn => "pad turn",
            Field::MaskMargin => "mask margin",
            Field::PasteMargin => "paste margin",
            Field::Clearance => "pad clearance",
            Field::Words => "footprint words",
            Field::Letters => "letter height",
            Field::Pen => "line width",
            Field::Copies => "copies",
            Field::CopyX => "copies across",
            Field::CopyY => "copies down",
            Field::First => "first number",
            Field::Grid => "footprint grid",
            Field::Name => "footprint name",
            Field::About => "footprint about",
            Field::Tags => "footprint tags",
            Field::Model => "footprint model",
        }
    }

    /// Which one Tab goes to.
    fn next(self) -> Field {
        match self {
            Field::Number => Field::X,
            Field::X => Field::Y,
            Field::Y => Field::Width,
            Field::Width => Field::Height,
            Field::Height => Field::Number,
            Field::HoleWidth => Field::HoleHeight,
            Field::HoleHeight => Field::HoleWidth,
            Field::Copies => Field::CopyX,
            Field::CopyX => Field::CopyY,
            Field::CopyY => Field::Copies,
            Field::Words => Field::Letters,
            Field::Letters => Field::Words,
            Field::Name => Field::About,
            Field::About => Field::Tags,
            Field::Tags => Field::Model,
            Field::Model => Field::Name,
            other => other,
        }
    }
}

enum Drag {
    /// What is chosen, from here.
    Things(Pt),
    /// One point of a drawing.
    Point(NodeId, usize),
    /// All in this frame will be chosen.
    Frame(Pt),
    /// The view.
    View([f32; 2]),
}

/// What is drawn, with the outline of each thing to click on.
struct Seen {
    doc: Document,
    outlines: HashMap<NodeId, PolySet>,
}

/// The footprint that is open.
struct Open {
    draft: FootprintDraft,
    /// `Library:Name` of what it was, if it was something.
    origin: Option<String>,
    /// It is in the own library already.
    is_own: bool,
    /// It was taken from the board, as it is not the same as in its library.
    is_of_board: bool,
    pads: Vec<DrawnPad>,
    drawn: Vec<Drawn>,
    mistakes: Vec<Mistake>,
    /// The numbers of the pins of the part, if it is known.
    pins: Vec<String>,
    seen: Option<Seen>,
    /// The same while something is dragged, and how far it was then.
    trial: Option<(Pt, Seen)>,
    /// The picture has to go to the graphics card.
    is_fresh: bool,
    chosen: Vec<NodeId>,
    tool: Tool,
    corners: Vec<Pt>,
    /// What one draws on, as in files.
    layer: String,
    hidden: Vec<Layer>,
    /// Points for a nanometre, and what is in the middle. `None` shows all of it.
    view: Option<(f64, [f64; 2])>,
    drag: Option<Drag>,
    /// The canvas, when it was drawn last.
    area: Area,
    grid: Nm,
}

/// The window. Without a footprint it asks which one.
pub(crate) struct PadDesk {
    open: Option<Open>,
    /// Own footprints to choose from.
    own: Vec<String>,
    typing: Option<(Field, Line)>,
    /// Where the field is that one types in.
    typed_in: Area,
    why: Option<String>,
    /// Closing would lose what was done, which was said once.
    is_warned: bool,
    /// How many copies, and how far apart.
    copies: (u32, Pt),
    /// The number to count from.
    first: String,
    /// Shows what few people need.
    more: bool,
    /// How many parts of the design have the footprint, and whether all of them get the new one.
    others: usize,
    for_all: bool,
}

enum Pressed {
    Own(String),
    New,
    Save,
    Close,
}

fn far([ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    (ax - bx).hypot(ay - by)
}

fn float(p: Pt) -> [f64; 2] {
    [f64::from(p.x), f64::from(p.y)]
}

fn capital(name: &str) -> String {
    let mut all = name.chars();
    all.next().map_or_else(String::new, |c| c.to_uppercase().chain(all).collect())
}

/// In a library nobody has a name such as U5 yet.
fn without_a_name(mut f: FootprintDraft) -> Option<String> {
    let name = f.name();
    for d in f.drawn() {
        let words = match d.field.as_deref() {
            Some("Reference") => "REF**",
            Some("Value") => &*name,
            _ => continue,
        };
        f.set_words(d.node, Some(words), None).ok()?;
    }
    Some(f.write())
}

fn kind_name(kind: PadKind) -> &'static str {
    match kind {
        PadKind::Smd => "Flat",
        PadKind::ThroughHole => "Through",
        PadKind::Mechanical => "Hole",
        PadKind::Connector => "Edge",
        PadKind::NonComponent => "Copper",
    }
}

fn shape_name(shape: &str) -> &str {
    match shape {
        "roundrect" => "Rounded",
        "rect" => "Box",
        "oval" => "Oval",
        "circle" => "Round",
        "trapezoid" => "Slanted",
        _ => "Own form",
    }
}

impl Seen {
    fn new(picture: Picture, nodes: &[NodeId], hidden: &[Layer]) -> Seen {
        let outlines = nodes.iter().map(|n| (*n, picture.outline(*n))).collect();
        let mut doc = Document::new("footprint.kicad_pcb".into(), picture.board);
        for r in &mut doc.layers {
            r.visible = r.layer().is_none_or(|l| !hidden.contains(&l));
        }
        Seen { doc, outlines }
    }
}

impl Open {
    fn new(draft: FootprintDraft, origin: Option<String>, is_own: bool) -> Open {
        let mut open = Open {
            draft,
            origin,
            is_own,
            is_of_board: false,
            pads: Vec::new(),
            drawn: Vec::new(),
            mistakes: Vec::new(),
            pins: Vec::new(),
            seen: None,
            trial: None,
            is_fresh: true,
            chosen: Vec::new(),
            tool: Tool::Choose,
            corners: Vec::new(),
            layer: "F.SilkS".to_owned(),
            // They lie on the pads, and would hide them.
            hidden: ["F.Mask", "B.Mask", "F.Paste", "B.Paste"].into_iter().filter_map(Layer::from_name).collect(),
            view: None,
            drag: None,
            area: Area::default(),
            grid: GRID,
        };
        open.look();
        open
    }

    /// Reads again what there is.
    fn look(&mut self) {
        (self.pads, self.drawn) = (self.draft.pads(), self.draft.drawn());
        let there: Vec<NodeId> = self.pads.iter().map(|p| p.node).chain(self.drawn.iter().map(|d| d.node)).collect();
        self.chosen.retain(|n| there.contains(n));
        (self.trial, self.is_fresh) = (None, true);
        match self.draft.picture() {
            Ok(picture) => {
                self.mistakes = self.draft.mistakes_in(&picture);
                self.seen = Some(Seen::new(picture, &there, &self.hidden));
            }
            Err(e) => {
                self.mistakes = vec![Mistake { text: e.0, at: Vec::new(), is_bad: true }];
                self.seen = None;
            }
        }
        let missing = self.draft.missing(self.pins.iter().map(String::as_str));
        if !missing.is_empty() && !self.pads.is_empty() {
            let (few, more) = (missing.iter().take(6).copied().collect::<Vec<_>>().join(", "), missing.len() > 6);
            let words = if missing.len() == 1 { "Pin" } else { "Pins" };
            let has = if missing.len() == 1 { "has" } else { "have" };
            let text = format!("{words} {few}{} of the symbol {has} no pad", if more { " and more" } else { "" });
            self.mistakes.push(Mistake { text, at: Vec::new(), is_bad: false });
            self.mistakes.sort_by_key(|m| !m.is_bad);
        }
    }

    fn is_shown(&self, d: &Drawn) -> bool {
        !d.is_hidden && Layer::from_name(&d.layer).is_none_or(|l| !self.hidden.contains(&l))
    }

    fn seen_nodes(&self) -> Vec<NodeId> {
        let drawn = self.drawn.iter().filter(|d| self.is_shown(d)).map(|d| d.node);
        self.pads.iter().map(|p| p.node).chain(drawn).collect()
    }

    /// The view so that all is seen, with some room around it.
    fn whole(&self) -> (f64, [f64; 2]) {
        let outlines = self.seen.iter().flat_map(|s| self.seen_nodes().into_iter().filter_map(|n| s.outlines.get(&n)));
        let mut r = outlines.fold(Rect::EMPTY, |r, o| r.union(o.bounds()));
        if r.is_empty() || self.pads.is_empty() {
            r = r.union(Rect { min: pt(-4_000_000, -4_000_000), max: pt(4_000_000, 4_000_000) });
        }
        let (w, h) = r.size();
        let around = |v: i64| (v as f64 * 1.12).max(2e6);
        let k = (f64::from(self.area.w) / around(w)).min(f64::from(self.area.h) / around(h));
        // A window can be so small that nothing is left for the picture.
        let k = k.clamp(1e-9, 200e-6);
        let middle = |a: i32, b: i32| f64::midpoint(f64::from(a), f64::from(b));
        (k, [middle(r.min.x, r.max.x), middle(r.min.y, r.max.y)])
    }

    fn view(&self) -> (f64, [f64; 2]) {
        self.view.unwrap_or_else(|| self.whole())
    }

    fn to_screen(&self, [x, y]: [f64; 2]) -> [f32; 2] {
        let (k, m) = self.view();
        let a = self.area;
        [((x - m[0]) * k) as f32 + a.x + a.w / 2.0, ((y - m[1]) * k) as f32 + a.y + a.h / 2.0]
    }

    fn on_board(&self, [x, y]: [f32; 2], grid: Nm) -> Pt {
        let (k, m) = self.view();
        let a = self.area;
        let grid = f64::from(grid.max(1));
        let one = |v: f32, middle: f32, m: f64| {
            let v = f64::from(v - middle) / k + m;
            ((v / grid).round() * grid) as i32
        };
        pt(one(x, a.x + a.w / 2.0, m[0]), one(y, a.y + a.h / 2.0, m[1]))
    }

    /// The thing under the pointer. Of several, the smallest one that is hit.
    fn under(&self, at: [f32; 2]) -> Option<NodeId> {
        let seen = self.seen.as_ref()?;
        let (k, _) = self.view();
        let p = self.on_board(at, 1);
        let reach = f64::from(NEAR) / k;
        let hit = |n: NodeId| {
            let o = seen.outlines.get(&n).filter(|o| !o.is_empty())?;
            if o.contains(p) {
                return Some((o.area().abs(), n));
            }
            let d = (o.distance_sq(&Segment { a: p, b: p }) as f64).sqrt();
            // Beside something counts less than on it.
            (d <= reach).then_some((1e18 + d, n))
        };
        let all = self.seen_nodes().into_iter().filter_map(hit);
        all.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, n)| n)
    }

    fn chosen_pads(&self) -> Vec<&DrawnPad> {
        // In the order they were chosen, as they are counted so.
        self.chosen.iter().filter_map(|n| self.pads.iter().find(|p| p.node == *n)).collect()
    }

    fn chosen_drawn(&self) -> Vec<&Drawn> {
        self.drawn.iter().filter(|d| self.chosen.contains(&d.node)).collect()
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

    /// A click with a tool in hand.
    fn put(&mut self, at: Pt) -> Result<Option<Field>, Wrong> {
        self.corners.push(at);
        let new = match (self.tool, &self.corners[..]) {
            (Tool::Pad, _) => {
                self.corners.clear();
                self.chosen = vec![self.draft.add_pad(&PadChange { at: Some(at), ..self.last_kind() })?];
                return Ok(None);
            }
            (Tool::Hole, _) => {
                self.corners.clear();
                let hole = PadChange { at: Some(at), kind: Some(PadKind::Mechanical), ..PadChange::default() };
                self.chosen = vec![self.draft.add_pad(&hole)?];
                return Ok(Some(Field::HoleWidth));
            }
            (Tool::Origin, _) => {
                self.corners.clear();
                self.tool = Tool::Choose;
                return self.draft.set_origin(at).map(|()| None);
            }
            (Tool::Rectangle, &[a, b]) => NewDrawing::Rect(a, b),
            (Tool::Circle, &[a, b]) => NewDrawing::Circle(a, b),
            (Tool::Arc, &[a, b, m]) => NewDrawing::Arc(a, m, b),
            (Tool::Text, &[at]) => NewDrawing::Text(at, "Text".to_owned()),
            (Tool::Choose, _) => {
                self.corners.clear();
                return Ok(None);
            }
            // A second click at the same place ends it.
            (Tool::Line | Tool::Shape, &[.., a, b]) if a == b => return self.end_line().map(|()| None),
            _ => return Ok(None),
        };
        self.corners.clear();
        self.chosen = vec![self.draft.add(&new, &self.layer, usual_pen(&self.layer))?];
        if self.tool == Tool::Text {
            self.tool = Tool::Choose;
            return Ok(Some(Field::Words));
        }
        Ok(None)
    }

    /// A new pad is like the last one that carries current, not like a hole.
    fn last_kind(&self) -> PadChange {
        let kind = self.pads.iter().rev().map(|p| p.kind).find(|k| *k != PadKind::Mechanical);
        PadChange { kind, ..PadChange::default() }
    }

    fn end_line(&mut self) -> Result<(), Wrong> {
        let mut all = std::mem::take(&mut self.corners);
        all.dedup();
        if self.tool == Tool::Shape {
            if all.len() > 1 {
                self.chosen = vec![self.draft.add(&NewDrawing::Poly(all), &self.layer, 0)?];
            }
            return Ok(());
        }
        let depth = self.draft.draft.depth();
        let pen = usual_pen(&self.layer);
        let add = |w: &[Pt]| self.draft.add(&NewDrawing::Line(w[0], w[1]), &self.layer, pen);
        let new: Result<Vec<NodeId>, Wrong> = all.windows(2).map(add).collect();
        self.chosen = self.draft.draft.as_one(depth, "Draw", new)?;
        Ok(())
    }

    /// What is dragged now would be moved by this, or its point would be there.
    fn way(&self, at: [f32; 2]) -> Option<Pt> {
        match self.drag {
            Some(Drag::Things(from)) => Some(self.on_board(at, self.grid) - from),
            Some(Drag::Point(..)) => Some(self.on_board(at, self.grid)),
            _ => None,
        }
    }

    /// Lets go of what was dragged.
    fn drop_at(&mut self, at: [f32; 2]) -> Result<(), Wrong> {
        let way = self.way(at);
        match (self.drag.take(), way) {
            (Some(Drag::Things(_)), Some(by)) if by != pt(0, 0) => self.draft.shift(&self.chosen, by)?,
            (Some(Drag::Point(node, i)), Some(to)) => self.draft.move_point(node, i, to)?,
            (Some(Drag::Frame(from)), _) => {
                let to = self.on_board(at, 1);
                let frame = Rect::of([from, to]);
                let is_in = |n: &NodeId| {
                    let o = self.seen.as_ref().and_then(|s| s.outlines.get(n)).map(PolySet::bounds);
                    o.is_some_and(|o| !o.is_empty() && frame.contains(o.min) && frame.contains(o.max))
                };
                // Pads count when their middle is inside, as one draws the frame along a row.
                let mut pads: Vec<&DrawnPad> = self.pads.iter().filter(|p| frame.contains(p.at)).collect();
                let is_level = to.x.abs_diff(from.x) > to.y.abs_diff(from.y);
                let key = |p: &&DrawnPad| if is_level { (p.at.x, p.at.y) } else { (p.at.y, p.at.x) };
                pads.sort_by_key(key);
                // Rows are chosen in the direction in which the frame was drawn.
                if if is_level { to.x < from.x } else { to.y < from.y } {
                    pads.reverse();
                }
                let drawn = self.drawn.iter().filter(|d| self.is_shown(d)).map(|d| d.node).filter(is_in);
                let all: Vec<NodeId> = pads.into_iter().map(|p| p.node).chain(drawn).collect();
                for n in all {
                    if !self.chosen.contains(&n) {
                        self.chosen.push(n);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Everything the pointer does on the canvas. Gives a field to write into next.
    fn point(&mut self, ui: &mut Ui) -> Result<Option<Field>, Wrong> {
        let r = ui.feel(id("footprint canvas"), self.area);
        let Some(at) = ui.input.pointer else { return Ok(None) };
        let is_over = ui.hovers(self.area);
        if is_over && ui.input.scroll != 0.0 {
            let (k, m) = self.view();
            let to = (k * f64::from(ui.input.scroll / 240.0).exp()).clamp(2e-6, 2000e-6);
            // What is under the pointer stays there.
            let off =
                [f64::from(at[0] - self.area.x - self.area.w / 2.0), f64::from(at[1] - self.area.y - self.area.h / 2.0)];
            self.view = Some((to, [0, 1].map(|i| m[i] + off[i] / k - off[i] / to)));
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
                return self.put(self.on_board(at, self.grid));
            }
            let adds = ui.input.mods.shift || ui.input.mods.command;
            let corner = self.handles().into_iter().find(|(_, _, p)| far(at, self.to_screen(float(*p))) <= NEAR);
            let under = self.under(at);
            self.drag = Some(match (corner, under) {
                (Some((node, i, _)), _) if !adds => Drag::Point(node, i),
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
                    Drag::Things(self.on_board(at, self.grid))
                }
                _ => {
                    if !adds {
                        self.chosen.clear();
                    }
                    Drag::Frame(self.on_board(at, 1))
                }
            });
        }
        if ui.input.released.is_some() && self.drag.is_some() && !(r.held && ui.input.released != Some(Button::Left)) {
            self.drop_at(at)?;
        }
        Ok(None)
    }

    /// Shows what is dragged as it would be, for as long as it is held.
    fn follow(&mut self, pointer: Option<[f32; 2]>) {
        let way = pointer.and_then(|p| self.way(p));
        let is_still = matches!((&self.drag, way), (Some(Drag::Things(_)), Some(by)) if by == pt(0, 0));
        let Some(way) = way.filter(|_| !is_still) else {
            self.is_fresh |= self.trial.take().is_some();
            return;
        };
        if self.trial.as_ref().is_some_and(|t| t.0 == way) {
            return;
        }
        let (chosen, hidden) = (&self.chosen, &self.hidden);
        let see = |f: &FootprintDraft| f.picture().ok().map(|p| Seen::new(p, chosen, hidden));
        let seen = match self.drag {
            Some(Drag::Point(node, i)) => self.draft.trial(|f| f.move_point(node, i, way), see),
            _ => self.draft.trial(|f| f.shift(chosen, way), see),
        };
        self.trial = seen.flatten().map(|s| (way, s));
        self.is_fresh = true;
    }

    /// The points of the one drawing that is chosen.
    fn handles(&self) -> Vec<(NodeId, usize, Pt)> {
        let [node] = self.chosen[..] else { return Vec::new() };
        let Some(d) = self.drawn.iter().find(|d| d.node == node && d.what != "text") else { return Vec::new() };
        d.points.iter().enumerate().map(|(i, p)| (node, i, *p)).collect()
    }

    /// What lies below the picture: the grid.
    fn draw_grid(&self, ui: &mut Ui) {
        let area = self.area;
        if area.w <= 0.0 || area.h <= 0.0 {
            return;
        }
        let (k, middle) = self.view();
        let mut grid = f64::from(self.grid.max(1));
        for by in [2.0, 2.5, 2.0].into_iter().cycle() {
            if grid * k >= 9.0 {
                break;
            }
            grid *= by;
        }
        let step = grid * k;
        let dot = theme::QUIET.fade(0.4);
        let first = |from: f32, size: f32, m: f64| {
            let start = m - f64::from(size) / 2.0 / k;
            let at = (start / grid).ceil() * grid;
            (from + ((at - start) * k) as f32, (f64::from(size) / step) as i32)
        };
        let ((x0, nx), (y0, ny)) = (first(area.x, area.w, middle[0]), first(area.y, area.h, middle[1]));
        for i in 0..=nx {
            for j in 0..=ny {
                let at = [x0 + (f64::from(i) * step) as f32, y0 + (f64::from(j) * step) as f32];
                ui.bar(at, [0.0, 0.0], 0.5, dot);
            }
        }
    }

    fn ring(&self, ui: &mut Ui, ring: &[Pt], width: f32, color: Color) {
        let all: Vec<[f32; 2]> = ring.iter().map(|p| self.to_screen(float(*p))).collect();
        if let (Some(first), Some(last)) = (all.first(), all.last()) {
            ui.line(*last, *first, width, color);
        }
        all.windows(2).for_each(|w| ui.line(w[0], w[1], width, color));
    }

    /// What lies on the picture: numbers, what is chosen, and what the next click makes.
    fn draw(&self, ui: &mut Ui) {
        let area = self.area;
        let (k, _) = self.view();
        let lit = ui.light;
        // Where the part is held.
        let zero = self.to_screen([0.0, 0.0]);
        for way in [[9.0, 0.0], [0.0, 9.0]] {
            let end = |s: f32| [zero[0] + way[0] * s, zero[1] + way[1] * s];
            ui.line(end(-1.0), end(1.0), 1.0, theme::WARNING);
        }
        let seen = self.trial.as_ref().map(|t| &t.1).or(self.seen.as_ref());
        
        let pads = seen.and_then(|s| s.doc.board.footprints.first()).map_or(&[][..], |f| &f.pads);
        for p in pads.iter().filter(|p| !p.number.is_empty()) {
            let layer = if p.layers.contains(Layer::F_CU) { Layer::F_CU } else { Layer::B_CU };
            let copper = p.stack.on(layer);
            let under = if p.drill.is_some() { theme::BOARD } else { theme::surface(Surface::Layer(layer)) };
            let ink = under.ink();
            let (w, h) = (f64::from(copper.size.x) * k, f64::from(copper.size.y) * k);
            // Along the longer side, and as large as fits.
            let is_level = (w >= h) == (p.angle.0.rem_euclid(180.0) < 45.0 || p.angle.0.rem_euclid(180.0) >= 135.0);
            let (long, thin) = (w.max(h), w.min(h));
            let size = (thin * 0.7).min(long / (0.62 * p.number.chars().count() as f64)).min(18.0) as f32;
            if size < 6.0 {
                continue;
            }
            let at = (p.position).vec() + copper.offset.vec().rotated(p.angle);
            let at = self.to_screen([at.x, at.y]).map(|v| v * ui.scale);
            let along = if is_level || (w - h).abs() < 0.2 * long { [1.0, 0.0] } else { [0.0, -1.0] };
            ui.label(at, along, &p.number, (size * ui.scale).round(), ink);
        }
        for n in &self.chosen {
            for ring in seen.and_then(|s| s.outlines.get(n)).iter().flat_map(|o| o.rings()) {
                self.ring(ui, ring, 1.6, lit);
            }
        }
        let bad: Vec<NodeId> = self.mistakes.iter().filter(|m| m.is_bad).flat_map(|m| m.at.clone()).collect();
        for n in bad.iter().filter(|n| !self.chosen.contains(n) && self.trial.is_none()) {
            for ring in seen.and_then(|s| s.outlines.get(n)).iter().flat_map(|o| o.rings()) {
                self.ring(ui, ring, 1.6, theme::ERROR);
            }
        }
        let pointer = ui.input.pointer.unwrap_or_default();
        for (_, i, p) in self.handles() {
            let at = match (&self.drag, self.way(pointer)) {
                (Some(Drag::Point(_, n)), Some(to)) if *n == i => to,
                (Some(Drag::Things(_)), Some(by)) => p + by,
                _ => p,
            };
            let at = self.to_screen(float(at));
            ui.frame(Area::new(at[0] - 4.0, at[1] - 4.0, 8.0, 8.0), 1.0, theme::PAGE, lit);
        }
        if let Some(Drag::Frame(from)) = self.drag {
            let (a, b) = (self.to_screen(float(from)), pointer);
            let frame = Area::new(a[0].min(b[0]), a[1].min(b[1]), (a[0] - b[0]).abs(), (a[1] - b[1]).abs());
            ui.frame(frame, 0.0, lit.fade(0.12), lit);
        }
        if self.tool == Tool::Choose || !area.has(pointer) {
            return;
        }
        // What the next click makes.
        let next = self.on_board(pointer, self.grid);
        let mut points = self.corners.clone();
        points.push(next);
        let like = |hole: bool| self.pads.iter().rev().find(|p| hole == (p.kind == PadKind::Mechanical));
        match self.tool {
            Tool::Pad | Tool::Hole => {
                let like = like(self.tool == Tool::Hole);
                let outline = like.and_then(|p| Some((p.at, self.seen.as_ref()?.outlines.get(&p.node)?)));
                match outline {
                    Some((at, o)) => {
                        for ring in o.rings() {
                            let moved: Vec<Pt> = ring.iter().map(|p| *p + (next - at)).collect();
                            self.ring(ui, &moved, 1.6, lit);
                        }
                    }
                    None => self.stroke(ui, "circle", &[next, next + pt(500_000, 0)]),
                }
            }
            Tool::Rectangle if points.len() == 2 => self.stroke(ui, "rect", &points),
            Tool::Circle if points.len() == 2 => self.stroke(ui, "circle", &points),
            Tool::Arc if points.len() == 3 => {
                points.swap(1, 2);
                self.stroke(ui, "arc", &points);
            }
            _ => self.stroke(ui, "line", &points),
        }
        let at = self.to_screen(float(next));
        ui.frame(Area::new(at[0] - 3.0, at[1] - 3.0, 6.0, 6.0), 3.0, theme::PAGE, lit);
    }

    /// The lines of something that is not there yet.
    fn stroke(&self, ui: &mut Ui, what: &str, points: &[Pt]) {
        let all = crate::draw_part::outline(what, points);
        let all: Vec<[f32; 2]> = all.into_iter().map(|p| self.to_screen(p)).collect();
        let light = ui.light;
        all.windows(2).for_each(|w| ui.line(w[0], w[1], 1.6, light));
    }

    /// Where the pointer is, or how far what is dragged goes.
    fn measures(&self, pointer: Option<[f32; 2]>) -> String {
        let mm = |v: Nm| format_mm(v);
        let Some(at) = pointer.filter(|p| self.area.has(*p)) else { return String::new() };
        match (&self.drag, self.way(at)) {
            (Some(Drag::Things(_)), Some(by)) => format!("Moved by {}, {} mm", mm(by.x), mm(by.y)),
            _ => {
                let p = self.on_board(at, self.grid);
                match self.corners.last() {
                    Some(from) => {
                        let d = p - *from;
                        format!("{}, {} mm further, {} mm long", mm(d.x), mm(d.y), mm(p.distance(*from).round() as Nm))
                    }
                    None => format!("{}, {} mm", mm(p.x), mm(p.y)),
                }
            }
        }
    }
}

/// The value that all of them have.
fn same<T: PartialEq + Clone>(pads: &[&DrawnPad], of: impl Fn(&DrawnPad) -> T) -> Option<T> {
    let first = of(pads.first()?);
    pads.iter().all(|p| of(p) == first).then_some(first)
}

impl PadDesk {
    pub fn line(&mut self) -> Option<&mut Line> {
        self.typing.as_mut().map(|t| &mut t.1)
    }

    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    /// The picture, if it is another one than before.
    pub fn new_scene(&mut self) -> Option<&Scene> {
        let open = self.open.as_mut().filter(|o| o.is_fresh)?;
        open.is_fresh = false;
        open.trial.as_ref().map(|t| &t.1).or(open.seen.as_ref()).map(|s| &s.doc.scene)
    }

    /// How the picture is shown, with so many pixels for a point.
    pub fn sample(&self, scale: f32) -> Option<gpu::Sample> {
        let open = self.open.as_ref().filter(|o| o.area.w >= 1.0)?;
        let seen = open.trial.as_ref().map(|t| &t.1).or(open.seen.as_ref())?;
        let a = open.area;
        let corner = [(a.x * scale).round(), (a.y * scale).round()];
        let (k, m) = open.view();
        let (width, height) = ((a.w * scale) as u32, (a.h * scale) as u32);
        // The corner lies on a whole pixel, which the middle has to follow.
        let k = k * f64::from(scale);
        let off = |corner: f32, start: f32, size: f32, pixels: u32| {
            (f64::from(corner) + f64::from(pixels) / 2.0 - f64::from((start + size / 2.0) * scale)) / k
        };
        let center = pt(
            (m[0] + off(corner[0], a.x, a.w, width)).round() as i32,
            (m[1] + off(corner[1], a.y, a.h, height)).round() as i32,
        );
        let view = View { center, scale: k, flipped: false, width, height, thinnest: 1.0 };
        let paints = seen.doc.paints(false);
        let paints = paints.iter().map(|p| Paint { color: theme::paint(p.surface), ..*p }).collect();
        Some(gpu::Sample { view, corner, paints })
    }

    fn kept(&self, field: Field) -> String {
        let Some(open) = &self.open else { return String::new() };
        let pads = open.chosen_pads();
        let drawn = open.chosen_drawn();
        let words = drawn.iter().find(|d| d.text.is_some());
        let length = |of: &dyn Fn(&DrawnPad) -> Option<Nm>| {
            same(&pads, of).flatten().map(format_mm).unwrap_or_default()
        };
        let place = |of: fn(Pt) -> Nm| match (pads.is_empty(), words) {
            (true, Some(d)) => d.points.first().map(|p| format_mm(of(*p))).unwrap_or_default(),
            _ => length(&|p| Some(of(p.at))),
        };
        match field {
            Field::Number => same(&pads, |p| p.number.clone()).unwrap_or_default(),
            Field::X => place(|p| p.x),
            Field::Y => place(|p| p.y),
            Field::Width => length(&|p| Some(p.size.x)),
            Field::Height => length(&|p| Some(p.size.y)),
            Field::HoleWidth => length(&|p| p.hole.map(|h| h.x)),
            Field::HoleHeight => length(&|p| p.hole.map(|h| h.y)),
            Field::Round => same(&pads, |p| p.round).map(|r| format!("{}", (r * 1000.0).round() / 10.0)).unwrap_or_default(),
            Field::Turn => same(&pads, |p| p.angle).map(|a| a.to_string()).unwrap_or_default(),
            Field::MaskMargin => length(&|p| p.mask_margin),
            Field::PasteMargin => length(&|p| p.paste_margin),
            Field::Clearance => length(&|p| p.clearance),
            Field::Words => words.and_then(|d| d.text.clone()).unwrap_or_default(),
            Field::Letters => words.map(|d| format_mm(d.height)).unwrap_or_default(),
            Field::Pen => match drawn.first() {
                Some(d) if drawn.iter().all(|o| o.width == d.width) => format_mm(d.width),
                _ => String::new(),
            },
            Field::Copies => self.copies.0.to_string(),
            Field::CopyX => format_mm(self.copies.1.x),
            Field::CopyY => format_mm(self.copies.1.y),
            Field::First => self.first.clone(),
            Field::Grid => format_mm(open.grid),
            Field::Name => open.draft.name(),
            Field::About => open.draft.about("descr"),
            Field::Tags => open.draft.about("tags"),
            Field::Model => open.draft.model(),
        }
    }

    /// Does something to the footprint, and says why if it can't be done.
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
        let is_place = matches!(field, Field::X | Field::Y | Field::CopyX | Field::CopyY);
        let length = || {
            let wrong = "This is no length. Write 1.27, 50 mil or 2.54 / 2".to_owned();
            measure::length(&new, Unit::Millimetre).filter(|l| is_place || field == Field::PasteMargin || *l >= 0).ok_or(Wrong(wrong))
        };
        // These are not part of the footprint.
        match field {
            Field::Copies => {
                match new.parse::<u32>().ok().filter(|n| (1..=2000).contains(n)) {
                    Some(n) => (self.copies.0, self.why) = (n, None),
                    None => self.why = Some("Say how many copies, from 1 to 2000".to_owned()),
                }
                return;
            }
            Field::CopyX | Field::CopyY | Field::Grid => {
                match length() {
                    Ok(l) => {
                        self.why = None;
                        match (field, &mut self.open) {
                            (Field::CopyX, _) => self.copies.1.x = l,
                            (Field::CopyY, _) => self.copies.1.y = l,
                            (_, Some(open)) => open.grid = l.clamp(1_000, 10_000_000),
                            _ => {}
                        }
                    }
                    Err(e) => self.why = Some(e.0),
                }
                return;
            }
            Field::First => {
                self.first = new;
                return;
            }
            _ => {}
        }
        self.change(|o| {
            let nodes: Vec<NodeId> = o.chosen_pads().iter().map(|p| p.node).collect();
            let none = PadChange::default;
            // Each keeps its other measure.
            let each = |o: &mut Open, of: &dyn Fn(&DrawnPad) -> PadChange| {
                let depth = o.draft.draft.depth();
                let pads: Vec<DrawnPad> = o.chosen_pads().into_iter().cloned().collect();
                let done = pads.iter().try_for_each(|p| o.draft.change(&[p.node], &of(p)));
                o.draft.draft.as_one(depth, "Change a pad", done)
            };
            match field {
                Field::X | Field::Y if nodes.is_empty() => {
                    let words = o.chosen_drawn().into_iter().find(|d| d.text.is_some()).cloned();
                    let (Some(d), l) = (words, length()?) else { return Ok(()) };
                    let at = d.points.first().copied().unwrap_or_default();
                    o.draft.move_point(d.node, 0, if field == Field::X { pt(l, at.y) } else { pt(at.x, l) })
                }
                Field::Number => o.draft.change(&nodes, &PadChange { number: Some(new.clone()), ..none() }),
                Field::X => {
                    let l = length()?;
                    each(o, &|p| PadChange { at: Some(pt(l, p.at.y)), ..none() })
                }
                Field::Y => {
                    let l = length()?;
                    each(o, &|p| PadChange { at: Some(pt(p.at.x, l)), ..none() })
                }
                Field::Width => {
                    let l = length()?;
                    each(o, &|p| PadChange { size: Some(pt(l, p.size.y)), ..none() })
                }
                Field::Height => {
                    let l = length()?;
                    each(o, &|p| PadChange { size: Some(pt(p.size.x, l)), ..none() })
                }
                Field::HoleWidth | Field::HoleHeight => {
                    let l = length()?;
                    each(o, &|p| {
                        let old = p.hole.unwrap_or(pt(l, l));
                        // A round hole stays round while its width is changed.
                        let hole = match field {
                            Field::HoleWidth if old.x == old.y => pt(l, l),
                            Field::HoleWidth => pt(l, old.y),
                            _ => pt(old.x, l),
                        };
                        // A hole without copper is as large as its pad.
                        let is_bare = p.kind == PadKind::Mechanical && Some(p.size) == p.hole;
                        let shape = if hole.x == hole.y { "circle" } else { "oval" }.to_owned();
                        PadChange {
                            hole: Some(hole),
                            size: is_bare.then_some(hole),
                            shape: is_bare.then_some(shape),
                            ..none()
                        }
                    })
                }
                Field::Round => {
                    let percent = new.trim_end_matches('%').trim().replace(',', ".").parse::<f64>();
                    let percent = percent.map_err(|_| Wrong("Say how round, from 0 to 50 %".to_owned()))?;
                    o.draft.change(&nodes, &PadChange { round: Some(percent / 100.0), ..none() })
                }
                Field::Turn => {
                    let angle = measure::angle(&new).ok_or(Wrong("This is no angle. Write 90 or 45".to_owned()))?;
                    o.draft.change(&nodes, &PadChange { angle: Some(angle), ..none() })
                }
                Field::MaskMargin | Field::PasteMargin | Field::Clearance => {
                    let l = if new.is_empty() { None } else { Some(length()?) };
                    let mut change = none();
                    match field {
                        Field::MaskMargin => change.mask_margin = Some(l),
                        Field::PasteMargin => change.paste_margin = Some(l),
                        _ => change.clearance = Some(l),
                    }
                    o.draft.change(&nodes, &change)
                }
                Field::Words | Field::Letters => {
                    let Some(node) = o.chosen_drawn().iter().find(|d| d.text.is_some()).map(|d| d.node) else {
                        return Ok(());
                    };
                    match field {
                        Field::Words => o.draft.set_words(node, Some(&new), None),
                        _ => o.draft.set_words(node, None, Some(length()?)),
                    }
                }
                Field::Pen => o.draft.redraw(&o.chosen, None, Some(length()?), None),
                Field::Name => o.draft.rename(&new),
                Field::About => o.draft.set_about("descr", &new),
                Field::Tags => o.draft.set_about("tags", &new),
                Field::Model => o.draft.set_model(&new),
                _ => Ok(()),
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
            ui.typed(id(("footprint typed", field)), inner, line, 20.0, style);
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

    /// A row with a name and one field, or two beside each other.
    fn ask(&mut self, ui: &mut Ui, rest: &mut Area, name: &str, fields: &[(Field, &str)]) {
        let mut row = rest.cut_top(theme::BUTTON);
        rest.cut_top(STEP);
        ui.text(row.cut_left(NAMES), Side::Left, name, text(theme::BODY, theme::QUIET));
        let w = (row.w - STEP * (fields.len() as f32 - 1.0)) / fields.len() as f32;
        for (field, hint) in fields {
            self.field(ui, row.cut_left(w), *field, hint);
            row.cut_left(STEP);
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
                    Key::Tab => self.begin(field.next()),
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
        let step = open.grid;
        match key {
            Key::Escape if open.step_back() => {}
            // Pressing it again and again must not lose anything.
            Key::Escape => return (!self.is_warned).then_some(Pressed::Close),
            Key::Letter('s') if mods.command => return Some(Pressed::Save),
            Key::Letter('z') if mods.command && mods.shift => self.back(false),
            Key::Letter('y') if mods.command => self.back(false),
            Key::Letter('z') if mods.command => self.back(true),
            Key::Letter('a') if mods.command => open.chosen = open.seen_nodes(),
            Key::Enter => drop(self.change(Open::end_line)),
            Key::Delete | Key::Backspace => self.delete(),
            Key::Letter('r') if !open.chosen.is_empty() => drop(self.change(|o| o.draft.turn(&o.chosen))),
            Key::Up => self.nudge(pt(0, -step)),
            Key::Down => self.nudge(pt(0, step)),
            Key::Left => self.nudge(pt(-step, 0)),
            Key::Right => self.nudge(pt(step, 0)),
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
            ("Choose", Tool::Choose, 62.0),
            ("Pad", Tool::Pad, 42.0),
            ("Hole", Tool::Hole, 46.0),
            ("Line", Tool::Line, 44.0),
            ("Box", Tool::Rectangle, 42.0),
            ("Circle", Tool::Circle, 52.0),
            ("Arc", Tool::Arc, 42.0),
            ("Shape", Tool::Shape, 54.0),
            ("Text", Tool::Text, 44.0),
        ];
        for (name, tool, w) in choices {
            if ui.button(&format!("footprint {name}"), row.cut_left(w), name, open.tool == tool) {
                open.tool = tool;
            }
            row.cut_left(1.0);
        }
        if open.tool != before {
            open.corners.clear();
            open.chosen.clear();
        }
        let (undo, redo) = (open.draft.draft.can_undo(), open.draft.draft.can_redo());
        let place = row.cut_right(28.0);
        if redo && ui.icon_button("redo footprint", place, Icon::Redo, false) {
            self.back(false);
        }
        let place = row.cut_right(28.0);
        if undo && ui.icon_button("undo footprint", place, Icon::Undo, false) {
            self.back(true);
        }
        let Some(open) = &mut self.open else { return };
        if ui.icon_button("fit footprint", row.cut_right(28.0), Icon::Fit, false) {
            open.view = None;
        }
        row.cut_right(GAP);
        self.field(ui, row.cut_right(52.0), Field::Grid, "0.05");
        ui.text(row.cut_right(38.0), Side::Left, "Grid", text(theme::BODY, theme::QUIET));
    }

    /// All pads, by their numbers.
    fn list(&mut self, ui: &mut Ui, area: Area) {
        let Some(open) = &mut self.open else { return };
        let mut pads: Vec<&DrawnPad> = open.pads.iter().collect();
        let order = |p: &DrawnPad| {
            let end = p.number.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            let (letters, digits) = p.number.split_at(end);
            (p.number.is_empty(), letters.to_owned(), digits.parse::<u32>().unwrap_or(0))
        };
        pads.sort_by_cached_key(|p| order(p));
        let wrong: Vec<NodeId> = open.mistakes.iter().filter(|m| m.is_bad).flat_map(|m| m.at.clone()).collect();
        let mut taken = None;
        ui.scrolled("footprint pads", area, |ui, at| {
            let mut rest = Area { h: 1e6, ..at };
            for p in &pads {
                let row = rest.cut_top(theme::ROW);
                if row.bottom() < area.y || row.y > area.bottom() {
                    continue;
                }
                let is_chosen = open.chosen.contains(&p.node);
                let r = ui.sense(id(("footprint pad", p.node.index())), row);
                if is_chosen || r.hovered {
                    ui.fill(row, 0.0, if is_chosen { theme::PRESSED } else { theme::HOVER });
                }
                let mut cells = row.inset(10.0, 0.0);
                let style = text(theme::BODY, if wrong.contains(&p.node) { theme::ERROR } else { theme::TEXT });
                let style = if is_chosen { style.semibold() } else { style };
                ui.text(cells.cut_left(52.0), Side::Left, &p.number, style);
                let quiet = text(theme::SMALL, theme::QUIET);
                ui.text(cells.cut_left(62.0), Side::Left, kind_name(p.kind), quiet);
                let size = match p.hole {
                    Some(h) if p.kind == PadKind::Mechanical && h.x == h.y => format!("{} mm", format_mm(h.x)),
                    _ => format!("{} × {}", format_mm(p.size.x), format_mm(p.size.y)),
                };
                ui.text(cells, Side::Right, &size, quiet);
                if r.clicked {
                    taken = Some(p.node);
                }
            }
            rest.y - at.y
        });
        if let Some(node) = taken {
            let adds = ui.input.mods.shift || ui.input.mods.command;
            if !adds {
                open.chosen.clear();
            }
            open.tool = Tool::Choose;
            open.corners.clear();
            open.chosen.retain(|n| *n != node);
            open.chosen.push(node);
        }
    }

    /// What is seen, and what one draws on.
    fn layers(&mut self, ui: &mut Ui, mut rest: Area) {
        let Some(open) = &mut self.open else { return };
        ui.text(rest.cut_top(24.0).inset(10.0, 0.0), Side::Left, "Draw on", text(theme::BODY, theme::TEXT).semibold());
        let is_back = open.layer.starts_with("B.");
        let mut toggled = None;
        for (name, layer) in LAYERS {
            let layer = if is_back { layer.replacen("F.", "B.", 1) } else { layer.to_owned() };
            let Some(l) = Layer::from_name(&layer) else { continue };
            let mut row = rest.cut_top(22.0);
            let end = row.cut_right(30.0);
            let r = ui.sense(id(("footprint layer", name)), row);
            let is_now = open.layer == layer;
            if is_now || r.hovered {
                ui.fill(row, 0.0, if is_now { theme::PRESSED } else { theme::HOVER });
            }
            let mut cells = row.inset(10.0, 0.0);
            let mark = cells.cut_left(18.0);
            let color = theme::surface(Surface::Layer(l));
            ui.fill(Area::new(mark.x, mark.y + 6.0, 10.0, 10.0), 2.0, color);
            let style = text(theme::BODY, if is_now { theme::TEXT } else { theme::QUIET });
            ui.text(cells, Side::Left, name, style);
            if r.clicked {
                open.layer = layer;
                open.hidden.retain(|h| *h != l);
                toggled = Some(());
            }
            let is_hidden = open.hidden.contains(&l);
            let icon = if is_hidden { Icon::EyeOff } else { Icon::Eye };
            if ui.icon_button(&format!("show {name}"), end, icon, false) {
                match is_hidden {
                    true => open.hidden.retain(|h| *h != l),
                    false => open.hidden.push(l),
                }
                toggled = Some(());
            }
        }
        if ui.check("draw on the back", rest.cut_top(26.0).inset(10.0, 0.0), "On the back", is_back) {
            open.layer = match open.layer.split_once('.') {
                Some(("F", rest)) => format!("B.{rest}"),
                Some(("B", rest)) => format!("F.{rest}"),
                _ => "B.SilkS".to_owned(),
            };
        }
        if toggled.is_some() {
            open.look();
        }
    }

    /// What is chosen, or the footprint itself.
    fn facts(&mut self, ui: &mut Ui, area: Area) {
        let Some(open) = &self.open else { return };
        let pads: Vec<DrawnPad> = open.chosen_pads().into_iter().cloned().collect();
        let drawn: Vec<Drawn> = open.chosen_drawn().into_iter().cloned().collect();
        ui.scrolled("footprint facts", area, |ui, at| {
            let mut rest = Area { h: 1e6, ..at };
            match (pads.is_empty(), drawn.is_empty()) {
                (true, true) => self.about(ui, &mut rest),
                (false, _) => self.about_pads(ui, &mut rest, &pads, !drawn.is_empty()),
                (true, false) => self.about_drawn(ui, &mut rest, &drawn),
            }
            rest.y - at.y
        });
    }

    fn head(ui: &mut Ui, rest: &mut Area, title: &str) {
        ui.text(rest.cut_top(24.0), Side::Left, title, text(theme::BODY, theme::TEXT).semibold());
    }

    fn about(&mut self, ui: &mut Ui, rest: &mut Area) {
        PadDesk::head(ui, rest, "The footprint");
        self.ask(ui, rest, "Name", &[(Field::Name, "Such as SOT-23")]);
        self.ask(ui, rest, "What it is", &[(Field::About, "Such as SOT-23, 3 pins")]);
        self.ask(ui, rest, "Found by", &[(Field::Tags, "Words to search for")]);
        self.ask(ui, rest, "3D model", &[(Field::Model, "A STEP file, if you have one")]);
        let mounting = self.open.as_ref().map(|o| o.draft.mounting());
        let choices = [("On top", Mounting::Surface), ("Through", Mounting::Through), ("Neither", Mounting::Other)];
        let choices = choices.map(|(n, m)| (n.to_owned(), m));
        let mut row = rest.cut_top(theme::BUTTON + 2.0);
        ui.text(row.cut_left(NAMES), Side::Left, "Soldered", text(theme::BODY, theme::QUIET));
        if let Some(to) = ui.one_of("mounting", row, &choices, mounting.unwrap_or(Mounting::Other)) {
            self.change(|o| o.draft.set_mounting(to));
        }
        rest.cut_top(14.0);
        let small = text(theme::SMALL, theme::QUIET);
        if ui.side_button("free room", rest.cut_top(theme::BUTTON), "Draw the free room for me") {
            self.change(|o| o.draft.draw_room(ROOM));
        }
        rest.cut_top(4.0);
        let words = "A line 0.25 mm around pads and body. No other part may stand inside.";
        let h = ui.paragraph(*rest, words, LINE, small);
        rest.cut_top(h + 10.0);
        let mut row = rest.cut_top(theme::BUTTON);
        if ui.side_button("origin to the middle", row.cut_left(row.w / 2.0 - 3.0), "Origin in the middle") {
            self.change(|o| o.draft.centre());
        }
        row.cut_left(6.0);
        if ui.side_button("click the origin", row, "Click the origin") {
            self.take(Tool::Origin);
        }
        rest.cut_top(4.0);
        let h = ui.paragraph(*rest, "The machine that puts parts on the board holds it there.", LINE, small);
        rest.cut_top(h + 10.0);
        self.counting(ui, rest, true);
    }

    fn take(&mut self, tool: Tool) {
        if let Some(open) = &mut self.open {
            open.tool = tool;
            open.corners.clear();
            open.chosen.clear();
        }
    }

    /// Numbers for many pads at once.
    fn counting(&mut self, ui: &mut Ui, rest: &mut Area, all: bool) {
        self.ask(ui, rest, "Count from", &[(Field::First, "1 or A1")]);
        let ways: &[(&str, Order)] = match all {
            true => &[("As a chip", Order::Around), ("Row by row", Order::Rows)],
            false => &[("As chosen", Order::Given), ("As a chip", Order::Around), ("Row by row", Order::Rows)],
        };
        let mut row = rest.cut_top(theme::BUTTON);
        let w = (row.w - 4.0 * (ways.len() as f32 - 1.0)) / ways.len() as f32;
        for (name, order) in ways {
            if ui.side_button(&format!("count {name}"), row.cut_left(w), name) {
                self.settle();
                let first = self.first.clone();
                self.change(|o| {
                    let nodes: Vec<NodeId> = match all {
                        true => o.pads.iter().map(|p| p.node).collect(),
                        false => o.chosen_pads().iter().map(|p| p.node).collect(),
                    };
                    o.draft.count(&nodes, &first, *order)
                });
            }
            row.cut_left(4.0);
        }
        rest.cut_top(4.0);
        let words = "As a chip: down the left side and up the right one.";
        let h = ui.paragraph(*rest, words, LINE, text(theme::SMALL, theme::QUIET));
        rest.cut_top(h + 10.0);
    }

    fn about_pads(&mut self, ui: &mut Ui, rest: &mut Area, all: &[DrawnPad], with_drawn: bool) {
        let refs: Vec<&DrawnPad> = all.iter().collect();
        let kind = same(&refs, |p| p.kind);
        let shape = same(&refs, |p| p.shape.clone());
        let title = match all {
            [p] if p.number.is_empty() => if p.kind == PadKind::Mechanical { "A hole" } else { "A pad" }.to_owned(),
            [p] => format!("Pad {}", p.number),
            _ => format!("{} pads", all.len()),
        };
        PadDesk::head(ui, rest, &title);
        let mut change = PadChange::default();
        let hint = if all.len() > 1 { "Several" } else { "0" };
        if kind != Some(PadKind::Mechanical) {
            self.ask(ui, rest, "Number", &[(Field::Number, if all.len() > 1 { "Several" } else { "None" })]);
        }
        self.ask(ui, rest, "Place", &[(Field::X, hint), (Field::Y, hint)]);
        let is_bare = kind == Some(PadKind::Mechanical);
        if !is_bare {
            self.ask(ui, rest, "Size", &[(Field::Width, hint), (Field::Height, hint)]);
        }
        if refs.iter().any(|p| matches!(p.kind, PadKind::ThroughHole | PadKind::Mechanical)) {
            self.ask(ui, rest, "Hole", &[(Field::HoleWidth, hint), (Field::HoleHeight, hint)]);
        }
        if let [a, b] = all {
            let d = b.at - a.at;
            let words = format!("{} mm across and {} mm down from one to the other", format_mm(d.x.abs()), format_mm(d.y.abs()));
            let h = ui.paragraph(*rest, &words, LINE, text(theme::SMALL, theme::QUIET));
            rest.cut_top(h + STEP);
        }
        let mut row = rest.cut_top(26.0);
        let w = row.w / 4.0;
        for k in [PadKind::Smd, PadKind::ThroughHole, PadKind::Mechanical, PadKind::Connector] {
            let place = row.cut_left(w).inset(1.0, 1.0);
            if ui.button(&format!("pad is {}", kind_name(k)), place, kind_name(k), kind == Some(k)) {
                change.kind = Some(k);
            }
        }
        if !is_bare {
            let mut row = rest.cut_top(26.0);
            for s in ["roundrect", "rect", "oval", "circle"] {
                let place = row.cut_left(w).inset(1.0, 1.0);
                if ui.button(&format!("pad form {}", shape_name(s)), place, shape_name(s), shape.as_deref() == Some(s)) {
                    change.shape = Some(s.to_owned());
                }
            }
            rest.cut_top(STEP);
            match shape.as_deref() {
                Some("roundrect") => self.ask(ui, rest, "Corners, turn", &[(Field::Round, "25 %"), (Field::Turn, "0°")]),
                _ => self.ask(ui, rest, "Turn", &[(Field::Turn, "0°")]),
            }
        }
        rest.cut_top(2.0);
        if refs.iter().all(|p| matches!(p.kind, PadKind::Smd | PadKind::Connector)) {
            let paste = refs.iter().all(|p| p.has_paste());
            if ui.check("pad paste", rest.cut_top(24.0), "Solder paste on it", paste) {
                change.has_paste = Some(!paste);
            }
            let back = refs.iter().all(|p| p.is_back());
            if ui.check("pad on the back", rest.cut_top(24.0), "On the back of the board", back) {
                change.is_back = Some(!back);
            }
        }
        let title = if self.more { "Less" } else { "Margins, copper areas" };
        rest.cut_top(4.0);
        if !is_bare && ui.button("more about pads", rest.cut_top(26.0), title, false) {
            self.more = !self.more;
        }
        if self.more && !is_bare {
            rest.cut_top(4.0);
            let open = refs.iter().all(|p| p.is_open());
            if ui.check("pad open", rest.cut_top(24.0), "Free of solder mask", open) {
                change.is_open = Some(!open);
            }
            rest.cut_top(4.0);
            let usual = "As the board";
            self.ask(ui, rest, "Mask", &[(Field::MaskMargin, usual)]);
            self.ask(ui, rest, "Paste", &[(Field::PasteMargin, usual)]);
            self.ask(ui, rest, "Clearance", &[(Field::Clearance, usual)]);
            ui.text(rest.cut_top(22.0), Side::Left, "Joined to copper areas", text(theme::BODY, theme::QUIET));
            let join = same(&refs, |p| p.join);
            let mut row = rest.cut_top(26.0);
            for (name, j) in [("Usual", Join::Usual), ("Spokes", Join::Spokes), ("Full", Join::Solid), ("Not", Join::Apart)] {
                if ui.button(&format!("pad joined {name}"), row.cut_left(w).inset(1.0, 1.0), name, join == Some(j)) {
                    change.join = Some(j);
                }
            }
            rest.cut_top(STEP);
        }
        if change != PadChange::default() {
            self.settle();
            let nodes: Vec<NodeId> = all.iter().map(|p| p.node).collect();
            self.change(|o| o.draft.change(&nodes, &change));
        }
        rest.cut_top(6.0);
        self.last_buttons(ui, rest);
        if let [a, b] = all
            && ui.side_button("swap pads", rest.cut_top(theme::BUTTON), "Swap their numbers")
        {
            self.change(|o| o.draft.swap(a.node, b.node));
        }
        if let [_, _] = all {
            rest.cut_top(6.0);
        }
        if with_drawn && all.len() == 1 {
            if ui.side_button("join to a pad", rest.cut_top(theme::BUTTON), "Join with the pad") {
                self.change(|o| o.draft.join(&o.chosen));
            }
            rest.cut_top(4.0);
            let h = ui.paragraph(*rest, "The drawing becomes a part of the pad, which can have any form so.", LINE, text(theme::SMALL, theme::QUIET));
            rest.cut_top(h + 8.0);
        }
        rest.cut_top(6.0);
        self.copying(ui, rest);
        if all.len() > 1 && !is_bare {
            self.counting(ui, rest, false);
        }
    }

    /// Rows of the same thing.
    fn copying(&mut self, ui: &mut Ui, rest: &mut Area) {
        PadDesk::head(ui, rest, "Copy in a row");
        self.ask(ui, rest, "Copies", &[(Field::Copies, "1")]);
        self.ask(ui, rest, "Apart", &[(Field::CopyX, "0"), (Field::CopyY, "1.27")]);
        if ui.side_button("make copies", rest.cut_top(theme::BUTTON), "Copy, and count on") {
            self.settle();
            let (count, by) = self.copies;
            let more = self.change(|o| {
                let step = o.chosen_pads().len().max(1) as i64;
                o.draft.repeat(&o.chosen, count, by, step)
            });
            if let (Some(more), Some(open)) = (more, &mut self.open) {
                open.chosen.extend(more);
            }
        }
        rest.cut_top(4.0);
        let h = ui.paragraph(*rest, "Across and down in mm. Below zero goes left or up.", LINE, text(theme::SMALL, theme::QUIET));
        rest.cut_top(h + 10.0);
    }

    fn about_drawn(&mut self, ui: &mut Ui, rest: &mut Area, all: &[Drawn]) {
        let title = match all {
            [d] if d.field.is_some() => match d.field.as_deref() {
                Some("Reference") => "The name of the part, such as R1".to_owned(),
                _ => format!("The {}", d.field.as_deref().unwrap_or_default().to_lowercase()),
            },
            [d] => match &*d.what {
                "text" => "A text",
                "line" => "A line",
                "rect" => "A box",
                "circle" => "A circle",
                "arc" => "An arc",
                "poly" => "A filled shape",
                "zone" => "An area",
                _ => "A drawing",
            }
            .to_owned(),
            _ => format!("{} drawings", all.len()),
        };
        PadDesk::head(ui, rest, &title);
        let is_text = all.iter().all(|d| d.text.is_some());
        if let ([d], true) = (all, is_text) {
            // The board fills in what the fields say.
            if d.field.is_none() {
                self.ask(ui, rest, "Words", &[(Field::Words, "Text")]);
            }
            self.ask(ui, rest, "Letters", &[(Field::Letters, "1")]);
            self.ask(ui, rest, "Place", &[(Field::X, "0"), (Field::Y, "0")]);
        }
        if all.iter().any(|d| d.width > 0) || is_text {
            self.ask(ui, rest, "Line width", &[(Field::Pen, "Several")]);
        }
        if all.iter().all(|d| matches!(&*d.what, "rect" | "circle" | "poly")) {
            let on = all.iter().all(|d| d.is_filled);
            if ui.check("filled drawing", rest.cut_top(24.0), "Filled", on) {
                self.change(|o| o.draft.redraw(&o.chosen, None, None, Some(!on)));
            }
        }
        if is_text {
            let on = all.iter().all(|d| d.is_hidden);
            if ui.check("hidden text", rest.cut_top(24.0), "Hidden on the board", on) {
                self.change(|o| o.draft.hide(&o.chosen, !on));
            }
        }
        rest.cut_top(4.0);
        ui.text(rest.cut_top(22.0), Side::Left, "Drawn on", text(theme::BODY, theme::QUIET));
        let layer = all.first().map(|d| d.layer.clone()).filter(|l| all.iter().all(|d| d.layer == *l));
        let is_back = layer.as_deref().is_some_and(|l| l.starts_with("B."));
        let mut to = None;
        for some in LAYERS.chunks(4) {
            let mut row = rest.cut_top(26.0);
            let w = row.w / 4.0;
            for (name, l) in some {
                let l = if is_back { l.replacen("F.", "B.", 1) } else { (*l).to_owned() };
                let is_it = layer.as_deref() == Some(&l);
                if ui.button(&format!("drawn on {name}"), row.cut_left(w).inset(1.0, 1.0), name, is_it) {
                    to = Some(l);
                }
            }
        }
        if ui.check("drawn on the back", rest.cut_top(24.0), "On the back", is_back) {
            to = layer.as_deref().and_then(|l| l.split_once('.')).and_then(|(side, l)| match side {
                "F" => Some(format!("B.{l}")),
                "B" => Some(format!("F.{l}")),
                _ => None,
            });
        }
        if let Some(to) = to {
            self.change(|o| o.draft.redraw(&o.chosen, Some(&to), None, None));
        }
        rest.cut_top(8.0);
        self.last_buttons(ui, rest);
        if all.iter().all(|d| d.field.is_none()) {
            rest.cut_top(6.0);
            self.copying(ui, rest);
        }
    }

    fn last_buttons(&mut self, ui: &mut Ui, rest: &mut Area) {
        let mut row = rest.cut_top(theme::BUTTON);
        let w = (row.w - 12.0) / 3.0;
        if ui.side_button("turn pads", row.cut_left(w), "Turn") {
            self.change(|o| o.draft.turn(&o.chosen));
        }
        row.cut_left(6.0);
        if ui.side_button("mirror pads", row.cut_left(w), "Mirror") {
            self.change(|o| o.draft.mirror(&o.chosen, None));
        }
        row.cut_left(6.0);
        if ui.side_button("delete pads", row, "Delete") {
            self.delete();
        }
        rest.cut_top(6.0);
    }

    /// Which footprint it is about.
    fn ask_which(&self, ui: &mut Ui, area: Area) -> Option<Pressed> {
        let mut out = None;
        let mut rest = area;
        let words = "Draw a new footprint, or change one of yours. To change that of a part, choose the part on the \
                     board first. If you have the measures of a usual package, \u{201c}Make a part from its \
                     datasheet\u{201d} is faster.";
        let h = ui.paragraph(rest, words, LINE, text(theme::BODY, theme::QUIET));
        rest.cut_top(h + 10.0);
        if ui.main_button("Draw a new one", rest.cut_top(30.0).cut_left(160.0)) {
            out = Some(Pressed::New);
        }
        rest.cut_top(14.0);
        if self.own.is_empty() {
            return out;
        }
        ui.text(rest.cut_top(24.0), Side::Left, "Your footprints", text(theme::BODY, theme::TEXT).semibold());
        ui.scrolled("own footprints", rest, |ui, at| {
            let mut rest = Area { h: 1e6, ..at };
            for name in &self.own {
                let row = rest.cut_top(theme::ROW);
                let r = ui.sense(id(("own footprint", name)), row);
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

    fn change_by_pointer(&mut self, ui: &mut Ui) -> Option<Field> {
        let is_acting = ui.input.pressed.is_some() || ui.input.released.is_some();
        if !is_acting {
            // Only the view changes, which needs no new look at the footprint.
            return self.open.as_mut().and_then(|o| o.point(ui).ok().flatten());
        }
        let before = self.open.as_ref()?.draft.draft.depth();
        let open = self.open.as_mut()?;
        match open.point(ui) {
            // Something was only chosen or begun.
            Ok(next) if open.draft.draft.depth() == before && open.trial.is_none() => next,
            result => self.change(|_| result).flatten(),
        }
    }
}

impl App {
    /// Opens the window: with the footprint of the part that is chosen, or with the question which.
    pub(crate) fn draw_footprint(&mut self) {
        self.drop_tool();
        (self.palette, self.chooser) = (None, None);
        let own = self.own_parts().map(|s| s.footprint_names()).unwrap_or_default();
        let mut desk = PadDesk {
            open: None,
            own,
            typing: None,
            typed_in: Area::default(),
            why: None,
            is_warned: false,
            copies: (1, pt(0, 1_270_000)),
            first: "1".to_owned(),
            more: false,
            others: 0,
            for_all: true,
        };
        if let Some(id) = self.chosen_footprint() {
            match self.open_footprint(&id) {
                Ok(open) => {
                    desk.others = self.with_footprint(&id).len();
                    desk.open = Some(open);
                }
                Err(e) => return self.tell(e, true),
            }
        }
        self.pad_desk = Some(desk);
        self.hover(None);
    }

    /// `Library:Name` of the footprint of the one part that is chosen.
    pub(crate) fn chosen_footprint(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        if let Some(pages) = &doc.pages {
            let [Target::Part(p)] = doc.selection[..] else { return None };
            let crate::pages::Owner::Symbol(s) = pages.owner(p) else { return None };
            let page = &pages.design.pages[pages.design.sheets[pages.sheet].page].1;
            let fields = &page.symbols.get(s as usize)?.fields;
            let id = fields.iter().find(|f| f.name == "Footprint")?.value.clone();
            return Some(id).filter(|i| i.contains(':'));
        }
        let [part] = doc.chosen_parts()[..] else { return None };
        let id = &doc.board.footprints.get(part as usize)?.lib_id;
        Some(id.clone()).filter(|i| !i.is_empty())
    }

    /// The parts of what is open that have this footprint, by their names.
    fn with_footprint(&self, id: &str) -> Vec<String> {
        let Some(doc) = &self.doc else { return Vec::new() };
        let mut all: Vec<String> = match &doc.pages {
            Some(_) => doc.components().into_iter().filter(|c| c.footprint == id).map(|c| c.reference).collect(),
            None => {
                let all = doc.board.footprints.iter().filter(|f| f.lib_id == id);
                all.map(|f| f.reference().to_owned()).collect()
            }
        };
        all.sort();
        all
    }

    fn open_footprint(&self, id: &str) -> Result<Open, String> {
        let store = self.own_parts();
        let own = store.as_ref().and_then(|s| Some((s, id.strip_prefix(&format!("{}:", s.name()))?)));
        let mine = own.and_then(|(s, name)| std::fs::read_to_string(s.footprint_file(name)).ok());
        let is_own = mine.is_some();
        let doc = self.doc.as_ref();
        let folder = doc.and_then(|d| d.path.parent()).unwrap_or(std::path::Path::new(""));
        let of_library = || {
            let all = crate::shelf::libraries(folder, self.own_parts.as_deref());
            all.footprint(id).map(|f| f.doc.write(Style::Normal)).map_err(|e| e.to_string())
        };
        let read = |text: String| FootprintDraft::read(&text).map_err(|e| e.0);
        let library = mine.map_or_else(of_library, Ok).and_then(read);
        // Somebody may have changed this one on the board, and then it is meant.
        let part = doc.filter(|d| !d.is_schematic()).and_then(|d| match d.chosen_parts()[..] {
            [p] => d.board.footprints.get(p as usize).filter(|f| f.lib_id == id).map(|f| (d, f)),
            _ => None,
        });
        let on_board = part.and_then(|(d, f)| d.board.as_library(f.node).ok()).map(|d| d.write(Style::Normal));
        let on_board = on_board.and_then(|t| read(t).ok()).and_then(|f| read(without_a_name(f)?).ok());
        let pins = part.map(|(_, f)| {
            let joined = f.pads.iter().filter(|p| p.net != ecad_board::NetId::NONE);
            let mut all: Vec<String> = joined.map(|p| p.number.clone()).collect();
            all.sort();
            all.dedup();
            all
        });
        let (draft, is_of_board) = match (library, on_board) {
            (Ok(l), Some(b)) if !l.has_same_pads(&b) => (b, true),
            (Ok(l), _) => (l, false),
            (Err(_), Some(b)) => (b, true),
            (Err(e), None) => return Err(format!("This footprint can't be opened: {e}")),
        };
        let mut open = Open::new(draft, Some(id.to_owned()), is_own);
        open.is_of_board = is_of_board;
        if let Some(pins) = pins.filter(|p| !p.is_empty()) {
            open.pins = pins;
            open.look();
        }
        Ok(open)
    }

    /// What the window says is wrong with the footprint. `None` if it is closed, or asks which one.
    pub fn wrong_with_footprint(&self) -> Option<Vec<String>> {
        let desk = self.pad_desk.as_ref()?;
        let open = desk.open.as_ref()?;
        Some(desk.why.iter().cloned().chain(open.mistakes.iter().map(|m| m.text.clone())).collect())
    }

    /// Where a place of the open footprint is on screen, in pixels.
    pub fn place_on_footprint(&self, x: f64, y: f64) -> Option<[f64; 2]> {
        let open = self.pad_desk.as_ref()?.open.as_ref()?;
        Some(open.to_screen([x * 1e6, y * 1e6]).map(|v| f64::from(v * self.ui.scale)))
    }

    /// The pads of the open footprint: number, place and size in millimetres.
    pub fn drawn_pads(&self) -> Vec<(String, [f64; 2], [f64; 2])> {
        let open = self.pad_desk.as_ref().and_then(|d| d.open.as_ref());
        let mm = |p: Pt| [f64::from(p.x) / 1e6, f64::from(p.y) / 1e6];
        open.into_iter().flat_map(|o| &o.pads).map(|p| (p.number.clone(), mm(p.at), mm(p.size))).collect()
    }

    pub(crate) fn show_pad_desk(&mut self, window: Area) {
        let Some(mut desk) = self.pad_desk.take() else { return };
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
        let (w, h) = if is_open { (1320.0_f32, 900.0_f32) } else { (560.0, if desk.own.is_empty() { 216.0 } else { 460.0 }) };
        let (w, h) = (w.min(window.w - 24.0), h.min(window.h - 24.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        ui.panel(area);
        let mut rest = area.inset(20.0, 16.0);
        let mut row = rest.cut_top(28.0);
        let title = desk.open.as_ref().map_or("Draw a footprint".to_owned(), |o| o.draft.name());
        let style = text(theme::TITLE, theme::TEXT).semibold();
        let used = ui.text(row, Side::Left, &title, style);
        if let Some(o) = &desk.open {
            row.cut_left(used + 14.0);
            let words = match (&o.origin, o.is_own) {
                _ if o.is_of_board => "As it is on this board. Your change is saved as a part of your own".to_owned(),
                (Some(_), true) => "One of your own parts".to_owned(),
                (Some(from), false) => {
                    let library = from.split(':').next().unwrap_or_default();
                    format!("From {library}. Your change is saved as a part of your own")
                }
                (None, _) => "A new footprint".to_owned(),
            };
            ui.text(row, Side::Left, &words, text(theme::BODY, theme::QUIET));
        }
        rest.cut_top(8.0);
        let mut foot = rest.cut_bottom(30.0);
        rest.cut_bottom(10.0);
        if is_open {
            let mut list = rest.cut_left(LIST);
            rest.cut_left(12.0);
            let facts = rest.cut_right(FACTS);
            rest.cut_right(12.0);
            desk.tools(ui, rest.cut_top(theme::BUTTON));
            rest.cut_top(GAP);
            let mut hint = rest.cut_bottom(22.0);
            ui.frame(rest, theme::SMALL_RADIUS, theme::BOARD, theme::PANEL_EDGE);
            if let Some(open) = &mut desk.open {
                open.area = rest.inset(1.0, 1.0);
                // It stays while one draws, and would jump with each new pad otherwise.
                if open.area.w > NEAR && open.area.h > NEAR {
                    open.view = Some(open.view());
                }
            }
            let next = desk.change_by_pointer(ui);
            if let Some(field) = next {
                desk.begin(field);
            }
            if let Some(open) = &mut desk.open {
                open.follow(ui.input.pointer);
                ui.clipped(open.area, |ui| open.draw_grid(ui));
                // The picture lies between.
                ui.picture_at = Some(ui.quads.len());
                ui.clipped(open.area, |ui| open.draw(ui));
                let quiet = text(theme::SMALL, theme::QUIET);
                ui.text(hint.cut_right(210.0), Side::Right, &open.measures(ui.input.pointer), quiet);
                ui.text(hint, Side::Left, open.tool.asks(open.corners.len()), quiet);
            }
            let layers = list.cut_bottom((24.0 + 22.0 * LAYERS.len() as f32 + 30.0).min(list.h * 0.6));
            list.cut_bottom(GAP);
            ui.frame(list, theme::SMALL_RADIUS, theme::FIELD, theme::PANEL_EDGE);
            desk.list(ui, list.inset(1.0, 1.0));
            ui.frame(layers, theme::SMALL_RADIUS, theme::FIELD, theme::PANEL_EDGE);
            ui.clipped(layers, |ui| desk.layers(ui, layers.inset(1.0, 2.0)));
            desk.facts(ui, facts);
            let can_save = desk.open.as_ref().is_some_and(|o| {
                o.draft.draft.is_changed() && !o.pads.is_empty() && !o.mistakes.iter().any(|m| m.is_bad)
            });
            if can_save && ui.main_button("Save the footprint", foot.cut_right(160.0)) {
                pressed = Some(Pressed::Save);
            }
            foot.cut_right(8.0);
            let word = if desk.is_warned { "Close without saving" } else { "Close" };
            if ui.side_button("close footprint", foot.cut_right(if desk.is_warned { 160.0 } else { 80.0 }), word) {
                pressed = Some(Pressed::Close);
            }
            if can_save && desk.others > 1 {
                foot.cut_right(14.0);
                let words = format!("For all {} parts that have it", desk.others);
                let w = ui.width(&words, text(theme::BODY, theme::TEXT)) + 30.0;
                if ui.check("footprint for all", foot.cut_right(w), &words, desk.for_all) {
                    desk.for_all = !desk.for_all;
                }
                foot.cut_right(14.0);
            }
            // The worst thing first, in one line.
            let bad = desk.open.as_ref().and_then(|o| o.mistakes.first());
            let words = desk.why.as_deref().map(|w| (w, true)).or(bad.map(|m| (&*m.text, m.is_bad)));
            if let Some((words, is_bad)) = words {
                let color = if is_bad { theme::ERROR } else { theme::WARNING };
                ui.text(foot, Side::Left, &capital(words), text(theme::BODY, color));
            } else {
                let words = "Compare it with the drawing in the datasheet";
                ui.text(foot, Side::Left, words, text(theme::BODY, theme::QUIET));
            }
        } else {
            pressed = desk.ask_which(ui, rest).or(pressed);
            if ui.side_button("close footprint", foot.cut_right(80.0), "Close") {
                pressed = Some(Pressed::Close);
            }
        }
        self.pad_desk = Some(desk);
        if let Some(pressed) = pressed {
            self.press_on_pad_desk(pressed);
        }
    }

    fn press_on_pad_desk(&mut self, pressed: Pressed) {
        let store = self.own_parts();
        let Some(desk) = &mut self.pad_desk else { return };
        desk.settle();
        match pressed {
            Pressed::New => {
                desk.open = Some(Open::new(FootprintDraft::new("New_footprint"), None, false));
                desk.begin(Field::Name);
            }
            Pressed::Own(name) => {
                let Some(store) = store else { return };
                match self.open_footprint(&format!("{}:{name}", store.name())) {
                    Ok(open) => {
                        let others = open.origin.as_deref().map_or(0, |o| self.with_footprint(o).len());
                        if let Some(desk) = &mut self.pad_desk {
                            (desk.open, desk.others) = (Some(open), others);
                        }
                    }
                    Err(e) => self.tell(e, true),
                }
            }
            Pressed::Close => {
                let is_changed = desk.open.as_ref().is_some_and(|o| o.draft.draft.is_changed());
                if is_changed && !desk.is_warned {
                    desk.is_warned = true;
                    desk.why = Some("What you changed is not saved yet".to_owned());
                } else {
                    self.pad_desk = None;
                }
            }
            Pressed::Save => self.save_footprint(),
        }
    }

    /// Puts the footprint into the own library, and on the board in place of what it was.
    fn save_footprint(&mut self) {
        let store = self.own_parts();
        let (Some(desk), Some(store)) = (&mut self.pad_desk, store) else { return };
        let Some(open) = &desk.open else { return };
        if open.pads.is_empty() || open.mistakes.iter().any(|m| m.is_bad) {
            return;
        }
        let name = open.draft.name();
        let was = open.origin.as_ref().and_then(|o| o.rsplit(':').next());
        let is_same = open.is_own && was == Some(&*name) && desk.for_all;
        let mut found = ecad_parts::Found::default();
        found.add(&format!("{name}.kicad_mod"), open.draft.write().as_bytes());
        let same = if is_same { ecad_parts::Same::Replace } else { ecad_parts::Same::KeepBoth };
        let added = match store.add(&found, same) {
            Ok(added) => added.into_iter().next(),
            Err(e) => {
                desk.why = Some(format!("It could not be saved: {}", crate::unread::unwritten(&e)));
                return;
            }
        };
        let Some(id) = added.and_then(|a| a.footprint) else { return };
        let (origin, for_all) = (open.origin.clone(), desk.for_all);
        self.pad_desk = None;
        self.shelves.renew(self.own_parts.as_deref(), &self.compute, &self.wake);
        match origin {
            Some(origin) => self.give_footprint(&origin, &id, for_all),
            None => self.tell(format!("{id} is saved. Choose a part and press Shift P to give it to it"), false),
        }
    }
}
