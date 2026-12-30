//! "Flexible parts": which parts of the board bend, how, and what is glued behind them. The page stays beside the
//! board, flat or in 3D, so that one sees what each choice does. What one draws here are rule areas with names, so the
//! board stays one that KiCad knows, and all that moves and deletes areas works on them, too.

use crate::app::{App, Command};
use crate::camera::Point;
use crate::document::{Document, Target};
use crate::drawing::Drawing;
use crate::facts::Unit;
use crate::input::Key;
use crate::line::Line;
use crate::measure;
use crate::routing::step;
use crate::theme;
use crate::ui::{Area, Side, Ui, id, text};
use ecad_board::{Board, Layer};
use ecad_flex::{Bend, FILMS, Fault, Film, Flex, MOST_ANGLE, Material, Plan, STIFF, Severity, Stiffener, Way};
use ecad_geom::{Nm, Pt, Vec2, pt};
use ecad_poly::PolySet;
use ecad_scene::Source;
use ecad_sexpr::NodeId;
use std::sync::{Arc, Weak};

const LABEL: &str = "Flexible parts";
/// How far one has to pull for a bend at a slant.
const PULLED: f64 = 800_000.0;
/// A bend at a slant goes in steps of so many degrees.
const SLANT: f64 = 5.0;
const ANGLES: [Nm; 12] = [15, 30, 45, 60, 75, 90, 105, 120, 135, 150, 165, 180];
const RADII: [Nm; 20] = [
    300_000, 500_000, 800_000, 1_000_000, 1_200_000, 1_500_000, 2_000_000, 2_500_000, 3_000_000, 4_000_000, 5_000_000,
    6_000_000, 8_000_000, 10_000_000, 12_000_000, 15_000_000, 20_000_000, 25_000_000, 30_000_000, 50_000_000,
];
/// So many mistakes are told here. The others are in the list of all.
const FAULTS: usize = 5;

/// What is drawn next.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Pen {
    Area,
    Bend,
    Stiffener,
}

/// The tool in use.
pub(crate) struct Flexing {
    pen: Pen,
    corners: Vec<Pt>,
    at: Option<Pt>,
    /// The button is down since the first corner.
    is_held: bool,
    /// Where the bend would go.
    line: Option<[Pt; 2]>,
}

/// What can be typed over.
#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Angle,
    Radius,
    Thickness,
}

#[derive(Default)]
pub(crate) struct Bends {
    pub open: bool,
    board: Weak<Board>,
    known: Option<Arc<Known>>,
    typing: Option<(What, Line)>,
}

/// What is known about the board that is open.
struct Known {
    flex: Flex,
    faults: Vec<Fault>,
    copper: Vec<Layer>,
}

/// What was pressed or typed on the page.
enum Pressed {
    Close,
    Pen(Pen),
    FourLayers,
    Whole(Film),
    Choose(Option<NodeId>),
    Layers(NodeId, Vec<Layer>),
    Way(NodeId, Way),
    Stiffener(NodeId, Layer, Material, Nm),
    Remove(NodeId),
    Repair(usize),
    Mistakes,
    Fold(f64),
    Space,
    Wrong(String),
}

/// A value with buttons for less and more.
enum Turned {
    Auto,
    Step(bool),
    To(f64),
    Wrong(String),
}

impl Flexing {
    fn new(pen: Pen) -> Flexing {
        Flexing { pen, corners: Vec::new(), at: None, is_held: false, line: None }
    }

    pub fn is_busy(&self) -> bool {
        !self.corners.is_empty()
    }

    /// The corners of what is pulled open.
    fn pulled(&self) -> Option<Vec<Pt>> {
        let (&[a], Some(b), true) = (&*self.corners, self.at, self.is_held && self.pen != Pen::Bend) else { return None };
        (a.x != b.x && a.y != b.y).then(|| vec![a, pt(b.x, a.y), b, pt(a.x, b.y)])
    }

    /// The way that a bend at a slant is pulled.
    fn slant(&self) -> Option<Vec2> {
        let (&[a], Some(b)) = (&*self.corners, self.at) else { return None };
        let way = b.vec() - a.vec();
        if way.length() < PULLED {
            return None;
        }
        let degrees = (way.y.atan2(way.x).to_degrees() / SLANT).round() * SLANT;
        Some(Vec2::new(degrees.to_radians().cos(), degrees.to_radians().sin()))
    }
}

fn full(b: &Bend) -> Way {
    Way { radius: Some(b.radius), ..b.way }
}

/// `90° up`.
fn turn(way: &Way) -> String {
    let to = if way.angle < 0.0 { "down" } else { "up" };
    format!("{}° {to}", (way.angle.abs() * 10.0).round() / 10.0)
}

impl Known {
    fn of(board: &Board) -> Known {
        let copper = board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).collect();
        Known { flex: Flex::of(board), faults: ecad_flex::check(board), copper }
    }
}

impl App {
    pub(crate) fn bends_or_not(&mut self) {
        let was_whole = self.sees_all();
        self.bends.open = !self.bends.open;
        self.bends.typing = None;
        if self.bends.open {
            self.close_beside(Command::Flex);
        } else if self.flexing().is_some() {
            self.drop_tool();
        }
        if was_whole && !self.sees_all() && !self.in_space() {
            self.run(Command::Fit);
        }
    }

    pub(crate) fn shows_bends(&self) -> bool {
        self.bends.open && !self.is_at_start() && self.doc.is_some() && !self.on_schematic()
    }

    pub(crate) fn flexing(&self) -> Option<&Flexing> {
        self.drawing.as_ref()?.flexing.as_ref()
    }

    fn flexing_mut(&mut self) -> Option<&mut Flexing> {
        self.drawing.as_mut()?.flexing.as_mut()
    }

    /// What bends of the board as it is now.
    fn know_bends(&mut self) -> Option<Arc<Known>> {
        let board = &self.doc.as_ref().filter(|d| !d.is_schematic())?.board;
        if !std::ptr::eq(self.bends.board.as_ptr(), Arc::as_ptr(board)) || self.bends.known.is_none() {
            self.bends.board = Arc::downgrade(board);
            self.bends.known = Some(Arc::new(Known::of(board)));
        }
        self.bends.known.clone()
    }

    /// Takes up a pen, or puts it away.
    pub(crate) fn take_pen(&mut self, pen: Pen) {
        if self.refuses() {
            return;
        }
        self.leave_space();
        let is_same = self.flexing().is_some_and(|f| f.pen == pen);
        self.cancel_move();
        self.drop_tool();
        if is_same {
            return;
        }
        self.select(Vec::new());
        self.hover(None);
        self.drag = None;
        self.drawing = Some(Drawing::flexing(Flexing::new(pen)));
        self.changed.all();
    }

    pub(crate) fn flex_to(&mut self, p: Point) {
        let (at, is_free) = (self.row_point(p), self.ui.input.mods.alt);
        let Some(f) = self.flexing() else { return };
        let (pen, is_begun) = (f.pen, f.is_busy());
        let part = self.chip_at(p).filter(|_| pen == Pen::Stiffener && !is_begun);
        self.hover(part.map(Target::Part));
        let known = self.know_bends();
        let raw = self.board_point(p);
        let Some(f) = self.flexing_mut() else { return };
        f.at = Some(if pen == Pen::Bend && is_begun && is_free { raw } else { at });
        if pen == Pen::Bend {
            let from = f.corners.first().copied().unwrap_or(at);
            f.line = known.and_then(|k| ecad_flex::across(&k.flex, from, f.slant(), &Way::default()));
        }
    }

    pub(crate) fn flex_down(&mut self, p: Point) {
        self.flex_to(p);
        let part = self.chip_at(p);
        let Some(f) = self.flexing_mut() else { return };
        let Some(at) = f.at else { return };
        match (f.pen, &*f.corners, part) {
            (Pen::Stiffener, [], Some(part)) => {
                let plan = self.doc.as_ref().map(|d| ecad_flex::stiffen(&d.board, part as usize));
                self.put_flex(plan);
            }
            (_, [], _) => (f.corners, f.is_held) = (vec![at], true),
            (Pen::Bend, ..) => self.end_flex(),
            (_, all, _) if all.last() == Some(&at) || all.len() > 2 && all[0] == at => self.end_flex(),
            _ => f.corners.push(at),
        }
    }

    pub(crate) fn flex_up(&mut self) {
        let Some(f) = self.flexing_mut() else { return };
        if f.pen == Pen::Bend && f.is_held {
            return self.end_flex();
        }
        if let Some(area) = f.pulled() {
            f.corners = area;
            return self.end_flex();
        }
        f.is_held = false;
    }

    /// Puts what is drawn on the board.
    fn end_flex(&mut self) {
        let Some(f) = self.flexing_mut() else { return };
        let (pen, line) = (f.pen, f.line.take());
        let corners = std::mem::take(&mut f.corners);
        f.is_held = false;
        let Some(board) = self.doc.as_ref().map(|d| d.board.clone()) else { return };
        let plan = match pen {
            Pen::Bend => {
                let line = line.ok_or("The board is not flexible there from one edge to the other".to_owned());
                line.and_then(|line| ecad_flex::add_bend(&board, line, Way::default()))
            }
            _ if corners.len() < 3 => return,
            Pen::Area => ecad_flex::add_area(&board, &corners, &ecad_flex::usual_layers(&board)),
            Pen::Stiffener => ecad_flex::add_stiffener(&board, &corners, Layer::B_CU, Material::default(), STIFF),
        };
        self.put_flex(Some(plan));
    }

    /// Does what was drawn, and shows what one can choose about it.
    fn put_flex(&mut self, plan: Option<Result<Plan, String>>) {
        match plan {
            None => {}
            Some(Err(words)) => self.tell(words, false),
            Some(Ok(plan)) => {
                self.drop_tool();
                self.carry_out(&plan);
            }
        }
    }

    fn carry_out(&mut self, plan: &Plan) {
        self.change(plan.label, |e| {
            let added = plan.apply(e)?;
            Ok(Some(added).filter(|a| !a.is_empty()))
        });
    }

    /// Puts a mistake with a bend right that is told in these words.
    pub(crate) fn put_bend_right(&mut self, says: &str) {
        let Some(known) = self.know_bends() else { return };
        if let Some(i) = known.faults.iter().position(|f| f.text == says) {
            self.repair_bend(&known, i);
        }
    }

    fn repair_bend(&mut self, known: &Known, i: usize) {
        let Some(board) = self.doc.as_ref().map(|d| d.board.clone()) else { return };
        let Some(repair) = known.faults.get(i).and_then(|f| f.repair.as_ref()) else { return };
        match ecad_flex::repair(&board, repair) {
            Ok(plan) => self.carry_out(&plan),
            Err(words) => self.tell(words, true),
        }
    }

    /// Gives `false` for keys that mean nothing here.
    pub(crate) fn flex_key(&mut self, key: Key) -> bool {
        let Some(f) = self.flexing_mut() else { return false };
        match key {
            Key::Escape if f.is_busy() => (f.corners, f.is_held) = (Vec::new(), false),
            Key::Escape => drop(self.drop_tool()),
            Key::Backspace | Key::Delete if f.is_busy() => drop(f.corners.pop()),
            Key::Enter if f.is_busy() => {
                f.corners.extend(f.at.filter(|at| f.corners.last() != Some(at)));
                self.end_flex();
            }
            _ => return false,
        }
        true
    }

    /// What the foot says about the tool.
    pub(crate) fn flex_note(&self) -> String {
        let words = match self.flexing().map(|f| (f.pen, f.is_busy())) {
            None => "",
            Some((Pen::Area, false)) => "Flexible part   Pull it open, or click its corners   Esc puts the tool away",
            Some((Pen::Bend, _)) => "Bend   Click on the flexible part. Pull for one at a slant   Esc puts the tool away",
            Some((Pen::Stiffener, false)) => "Stiffener   Click a part, or pull a plate open   Esc puts the tool away",
            Some((_, true)) => "Click for a corner, double click ends",
        };
        words.to_owned()
    }

    /// All that bends, on the flat board, and what is being drawn.
    pub(crate) fn bend_marks(&mut self) {
        if !self.shows_bends() && self.flexing().is_none() || self.in_space() {
            return;
        }
        let Some(known) = self.know_bends() else { return };
        let chosen = self.chosen_node();
        let k = self.ui.scale as f64;
        let camera = &self.camera;
        let on = |p: Pt| camera.to_screen([p.x as f64, p.y as f64]).map(|v| (v / k) as f32);
        let (light, plain) = (self.ui.light, theme::TEXT.fade(0.55));
        let paint = |node: Option<NodeId>| if node.is_some() && node == chosen { light } else { plain };
        let ui = &mut self.ui;
        let around = |ui: &mut Ui, area: &PolySet, width: f32, color| {
            for ring in area.rings() {
                for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    ui.line(on(*a), on(*b), width, color);
                }
            }
        };
        let name = |ui: &mut Ui, at: [f32; 2], words: &str, color: theme::Color| {
            let w = ui.width(words, text(theme::SMALL, color)) + 10.0;
            let place = Area::new(at[0] - w / 2.0, at[1] - 9.0, w, 18.0);
            ui.fill(place, theme::SMALL_RADIUS, theme::PANEL.fade(0.85));
            ui.text(place, Side::Center, words, text(theme::SMALL, color));
        };
        for a in known.flex.areas.iter().filter(|a| a.node.is_some()) {
            around(ui, &a.area, 1.5, paint(a.node));
            let b = a.area.bounds();
            let [low, high] = [on(b.min), on(b.max)];
            // The names of its bends are below.
            name(ui, [(low[0] + high[0]) / 2.0, low[1].min(high[1]) - 12.0], &a.name(), paint(a.node));
        }
        for s in &known.flex.stiffeners {
            around(ui, &s.area, 1.0, paint(Some(s.node)));
            let b = s.area.bounds();
            let (low, high) = (on(b.min), on(b.max));
            name(ui, [(low[0] + high[0]) / 2.0, low[1].max(high[1]) + 12.0], &s.name(), paint(Some(s.node)));
        }
        let bend = |ui: &mut Ui, line: [Pt; 2], width: Nm, words: &str, color: theme::Color| {
            let way = line[1].vec() - line[0].vec();
            let aside = Vec2::new(-way.y, way.x).scaled(f64::from(width) / 2.0 / way.length().max(1.0));
            for side in [-1.0, 1.0] {
                let ends = line.map(|p| (p.vec() + aside.scaled(side)).round());
                ui.line(on(ends[0]), on(ends[1]), 1.0, color);
            }
            let mut ends = line.map(on);
            dashes(ui, ends[0], ends[1], color);
            // Beyond the lower end, or the one on the right.
            let is_level = (ends[1][0] - ends[0][0]).abs() > 2.0 * (ends[1][1] - ends[0][1]).abs();
            ends.sort_by(|a, b| if is_level { a[0].total_cmp(&b[0]) } else { a[1].total_cmp(&b[1]) });
            let [x, y] = ends[1];
            let at = if is_level { [x + ui.width(words, text(theme::SMALL, color)) / 2.0 + 11.0, y] } else { [x, y + 13.0] };
            name(ui, at, words, color);
        };
        for b in &known.flex.bends {
            bend(ui, b.line, b.width, &format!("{} {}", b.name(), turn(&b.way)), paint(Some(b.node)));
        }
        let Some(f) = self.drawing.as_ref().and_then(|d| d.flexing.as_ref()) else { return };
        if let (Pen::Bend, Some(line)) = (f.pen, f.line) {
            let middle = ((line[0].vec() + line[1].vec()).scaled(0.5)).round();
            let area = known.flex.areas.iter().position(|a| a.area.contains(middle));
            bend(ui, line, known.flex.sizes(area, &Way::default()).1, &turn(&Way::default()), light);
        }
        let line: Vec<Pt> = match f.pulled() {
            Some(area) => area.iter().chain(area.first()).copied().collect(),
            None if f.pen == Pen::Bend || f.corners.is_empty() => return,
            None => f.corners.iter().copied().chain(f.at).collect(),
        };
        for w in line.windows(2) {
            ui.line(on(w[0]), on(w[1]), 2.0, light);
        }
    }

    /// The area, bend or stiffener that is selected on the board.
    fn chosen_node(&self) -> Option<NodeId> {
        let doc = self.doc.as_ref()?;
        let mut nodes = doc.selection.iter().map(|t| match *t {
            Target::Item(i) if matches!(doc.item(i).source, Source::Zone(_)) => Some(doc.node(*t)),
            _ => None,
        });
        let first = nodes.next()??;
        nodes.all(|n| n == Some(first)).then_some(first)
    }

    /// Whether what is selected can be changed on the page, and the page is not open.
    pub(crate) fn has_bend(&self) -> bool {
        let is_it = |z: &ecad_board::Zone, n: NodeId| z.node == n && z.keepout.is_some() && ecad_flex::heading(&z.name).is_some();
        let Some(node) = self.chosen_node().filter(|_| !self.bends.open) else { return false };
        self.doc.as_ref().is_some_and(|d| !d.is_schematic() && d.board.zones.iter().any(|z| is_it(z, node)))
    }

    /// The button beside it that opens the page.
    pub(crate) fn offer_bends(&mut self, row: Area) {
        if self.ui.side_button("change how it bends", row, "Change how it bends") {
            self.run(Command::Flex);
        }
    }

    pub(crate) fn show_bends(&mut self, area: Area) {
        if area.w <= 0.0 || !self.shows_bends() {
            return;
        }
        self.dock(area);
        let Some(known) = self.know_bends() else { return };
        let chosen = self.chosen_node();
        let fold = self.in_space().then(|| self.depth.fold.goal());
        let pressed = {
            let Some(doc) = &self.doc else { return };
            let in_the_way = if fold.is_some() { self.depth.in_the_way(&doc.board) } else { None };
            let mut page = Page {
                doc,
                known: &known,
                chosen,
                pen: self.drawing.as_ref().and_then(|d| d.flexing.as_ref()).map(|f| f.pen),
                fold,
                in_the_way,
                unit: self.unit,
                typing: self.bends.typing.take(),
                pressed: None,
            };
            page.show(&mut self.ui, area);
            self.bends.typing = page.typing.take();
            page.pressed
        };
        if let Some(pressed) = pressed {
            self.do_on_bends(&known, pressed);
        }
    }

    fn do_on_bends(&mut self, known: &Known, pressed: Pressed) {
        let flex = &known.flex;
        let Some(board) = self.doc.as_ref().map(|d| d.board.clone()) else { return };
        match pressed {
            Pressed::Close => self.bends_or_not(),
            Pressed::Pen(pen) => self.take_pen(pen),
            Pressed::FourLayers => self.give_layers(4),
            Pressed::Whole(film) => self.carry_out(&ecad_flex::make_whole(&board, film)),
            Pressed::Choose(node) => {
                self.drop_tool();
                let targets = self.doc.as_ref().map(|d| d.found_nodes(&Vec::from_iter(node)));
                self.select(targets.unwrap_or_default());
            }
            Pressed::Layers(node, kept) => {
                let Some(area) = flex.areas.iter().find(|a| a.node == Some(node)) else { return };
                match ecad_flex::set_area(&board, flex, area, &kept) {
                    Ok(plan) => self.carry_out(&plan),
                    Err(words) => self.tell(words, false),
                }
            }
            Pressed::Way(node, way) => {
                let Some(bend) = flex.bends.iter().find(|b| b.node == node) else { return };
                self.carry_out(&ecad_flex::set_bend(flex, bend, way));
            }
            Pressed::Stiffener(node, side, material, thickness) => {
                let Some(s) = flex.stiffeners.iter().find(|s| s.node == node) else { return };
                self.carry_out(&ecad_flex::set_stiffener(s, side, material, thickness));
            }
            Pressed::Remove(node) => self.carry_out(&ecad_flex::remove(&[node])),
            Pressed::Repair(i) => self.repair_bend(known, i),
            Pressed::Mistakes => self.run(Command::Check),
            Pressed::Fold(far) => self.fold_to(far),
            Pressed::Space => self.run(Command::Space),
            Pressed::Wrong(words) => self.tell(words, true),
        }
    }

    /// For those who test it: takes up the tool for a flexible part, a bend or a stiffener.
    pub fn draw_flexible(&mut self, what: &str) {
        self.take_pen(match what {
            "bend" => Pen::Bend,
            "stiffener" => Pen::Stiffener,
            _ => Pen::Area,
        });
    }
}

/// The line that a board is folded along.
fn dashes(ui: &mut Ui, a: [f32; 2], b: [f32; 2], color: theme::Color) {
    let long = (b[0] - a[0]).hypot(b[1] - a[1]);
    // From very near only a part of it is on the screen, but no line gets so many.
    let count = (long / 12.0).clamp(1.0, 400.0) as usize;
    let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    for i in 0..count {
        let from = i as f32 / count as f32;
        ui.line(at(from), at(from + 0.6 / count as f32), 2.0, color);
    }
}

impl Bends {
    pub(crate) fn is_typing(&self) -> bool {
        self.open && self.typing.is_some()
    }
}

/// The page, from top to bottom.
struct Page<'a> {
    doc: &'a Document,
    known: &'a Known,
    chosen: Option<NodeId>,
    pen: Option<Pen>,
    /// How far the board is folded, if it is seen in 3D.
    fold: Option<f64>,
    /// See [`crate::space::InSpace::in_the_way`].
    in_the_way: Option<&'a [(bool, String)]>,
    unit: Unit,
    typing: Option<(What, Line)>,
    pressed: Option<Pressed>,
}

/// Where the next line of a page goes.
struct Flow<'a> {
    ui: &'a mut Ui,
    rest: Area,
}

impl Flow<'_> {
    fn words(&mut self, words: &str, size: f32, color: theme::Color) {
        let place = Area { h: 400.0, ..self.rest.inset(theme::PADDING, 0.0) };
        let step = if size > theme::SMALL { 20.0 } else { 17.0 };
        let used = self.ui.paragraph(place, words, step, text(size, color));
        self.rest.cut_top(used + 6.0);
    }

    fn quiet(&mut self, words: &str) {
        self.words(words, theme::SMALL, theme::QUIET);
    }

    fn head(&mut self, words: &str) {
        self.rest.cut_top(6.0);
        let row = self.rest.cut_top(theme::ROW).inset(theme::PADDING, 0.0);
        self.ui.text(row, Side::Left, words, text(theme::BODY, theme::TEXT).semibold());
    }

    fn row(&mut self, height: f32) -> Area {
        self.rest.cut_top(height).inset(theme::PADDING, 1.0)
    }

    fn gap(&mut self, height: f32) {
        self.rest.cut_top(height);
    }

    fn button(&mut self, name: &str, label: &str) -> bool {
        let row = self.row(theme::BUTTON + 2.0);
        self.ui.side_button(name, row, label)
    }
}

impl Page<'_> {
    fn length(&self, v: Nm) -> String {
        // Nobody bends a board to a thousandth of a millimetre.
        self.unit.length(f64::from((v + 5_000) / 10_000 * 10_000))
    }

    fn press(&mut self, what: Pressed) {
        self.pressed = Some(what);
    }

    fn show(&mut self, ui: &mut Ui, area: Area) {
        let mut rest = area;
        if ui.closable(rest.cut_top(theme::HEAD_ROW), LABEL, "", "close flexible parts") {
            self.press(Pressed::Close);
        }
        self.hear(ui);
        if !self.known.flex.is_none() {
            self.foot(ui, rest.cut_bottom(theme::BUTTON + 20.0).inset(theme::PADDING, 10.0));
        }
        ui.scrolled("flexible parts", rest, |ui, at| {
            let mut flow = Flow { ui, rest: Area { h: f32::MAX, ..at } };
            flow.gap(8.0);
            if self.known.flex.is_none() {
                self.rigid(&mut flow);
            } else {
                self.parts(&mut flow);
            }
            flow.gap(8.0);
            flow.rest.y - at.y
        });
    }

    /// What one can begin with.
    fn rigid(&mut self, flow: &mut Flow) {
        flow.words("This board is rigid", theme::TITLE, theme::TEXT);
        flow.quiet(
            "A flexible part joins rigid ones in place of plugs and cables. Its copper goes through from one to the \
             other, and it bends.",
        );
        let has_enough = self.known.copper.len() > 2;
        if !has_enough {
            flow.quiet("It needs four copper layers, as two of them go on in the flexible part.");
        }
        let row = flow.row(theme::BUTTON + 2.0);
        if has_enough {
            if flow.ui.main_button("Draw a flexible part", row) {
                self.press(Pressed::Pen(Pen::Area));
            }
        } else if flow.ui.main_button("Give it four layers", row) {
            self.press(Pressed::FourLayers);
        }
        flow.gap(14.0);
        flow.quiet("Or all of it is one thin film, which costs much less. Stiffeners make it hard where parts are.");
        if flow.button("all flexible", "Make all of it flexible") {
            self.press(Pressed::Whole(FILMS[1]));
        }
    }

    fn parts(&mut self, flow: &mut Flow) {
        let flex = &self.known.flex;
        let mut pens = vec![("Bend".to_owned(), Some(Pen::Bend)), ("Stiffener".to_owned(), Some(Pen::Stiffener))];
        if !flex.is_whole {
            pens.insert(0, ("Flexible".to_owned(), Some(Pen::Area)));
        }
        let row = flow.row(theme::BUTTON + 4.0);
        if let Some(Some(pen)) = flow.ui.one_of("pen", row, &pens, self.pen) {
            self.press(Pressed::Pen(pen));
        }
        flow.gap(6.0);
        let says = match self.pen {
            Some(Pen::Area) => "Pull it open over the part that is to bend, or click its corners.",
            Some(Pen::Bend) => "Click on the flexible part. Pull to bend it at a slant.",
            Some(Pen::Stiffener) => "Click a part to make the film hard under it, or pull a plate open.",
            None if flex.bends.is_empty() => "Now say where it bends.",
            None => "",
        };
        if !says.is_empty() {
            flow.quiet(says);
        }
        self.faults(flow);
        if flex.is_whole {
            self.film(flow);
        }
        let areas: Vec<_> = flex.areas.iter().filter_map(|a| Some((a, a.node?))).collect();
        if !areas.is_empty() {
            flow.head("Flexible parts");
        }
        for (a, node) in areas {
            let thick = a.layup.as_ref().map_or(String::new(), |l| self.length(l.thickness));
            if self.line(flow, node, &a.name(), &thick) {
                self.area(flow, node, &a.kept, a.limits(false).map(|l| l.round()));
            }
        }
        if !flex.bends.is_empty() {
            flow.head("Bends");
        }
        for b in &flex.bends {
            let note = format!("{}, {}", turn(&b.way), self.length(b.radius));
            if self.line(flow, b.node, &b.name(), &note) {
                self.bend(flow, b);
            }
        }
        if !flex.stiffeners.is_empty() {
            flow.head("Stiffeners");
        }
        for s in &flex.stiffeners {
            let note = format!("{} {}", s.material.name(), self.length(s.thickness));
            if self.line(flow, s.node, &s.name(), &note) {
                self.stiffener(flow, s);
            }
        }
    }

    /// One of the lists. Tells whether it is chosen, so that what one can choose about it follows.
    fn line(&mut self, flow: &mut Flow, node: NodeId, name: &str, note: &str) -> bool {
        let row = flow.rest.cut_top(theme::ROW);
        let is_chosen = self.chosen == Some(node);
        let r = flow.ui.sense(id(&*format!("flexible {name}")), row);
        if is_chosen || r.hovered {
            flow.ui.fill(row, 0.0, if is_chosen { theme::PRESSED } else { theme::HOVER });
        }
        let inner = row.inset(theme::PADDING, 0.0);
        let body = text(theme::BODY, theme::TEXT);
        flow.ui.text(inner, Side::Left, name, if is_chosen { body.semibold() } else { body });
        flow.ui.text(inner, Side::Right, note, text(theme::SMALL, theme::QUIET));
        if r.clicked {
            self.press(Pressed::Choose((!is_chosen).then_some(node)));
        }
        is_chosen
    }

    fn take_out(&mut self, flow: &mut Flow, node: NodeId) {
        if flow.button("take it out", "Take it out") {
            self.press(Pressed::Remove(node));
        }
        flow.gap(8.0);
    }

    fn area(&mut self, flow: &mut Flow, node: NodeId, kept: &[Layer], good: Option<Nm>) {
        flow.gap(4.0);
        flow.quiet("These copper layers go on through it:");
        for layer in &self.known.copper {
            let (on, name) = (kept.contains(layer), self.doc.layer_name(*layer).to_owned());
            let row = flow.row(theme::ROW);
            if flow.ui.check(&format!("goes on {name}"), row, &name, on) {
                let is_there = |l: &&Layer| if *l == layer { !on } else { kept.contains(l) };
                self.press(Pressed::Layers(node, self.known.copper.iter().filter(is_there).copied().collect()));
            }
        }
        flow.gap(4.0);
        if let Some(good) = good {
            flow.quiet(&format!("Good for bends with a radius of {} and more.", self.length(good)));
        }
        self.take_out(flow, node);
    }

    fn bend(&mut self, flow: &mut Flow, b: &Bend) {
        flow.gap(4.0);
        let way = full(b);
        let is_down = way.angle < 0.0;
        let turned = |angle: f64| if is_down { -angle } else { angle };
        let shown = format!("{}°", (way.angle.abs() * 10.0).round() / 10.0);
        match self.value(flow, What::Angle, "Angle", false, &shown) {
            Some(Turned::Step(up)) => {
                let now = if up { way.angle.abs().floor() } else { way.angle.abs().ceil() } as Nm;
                if let Some(to) = step(&ANGLES, now, up) {
                    self.press(Pressed::Way(b.node, Way { angle: turned(f64::from(to)), ..way }));
                }
            }
            Some(Turned::To(to)) if to > 0.0 && to <= MOST_ANGLE => {
                self.press(Pressed::Way(b.node, Way { angle: turned(to), ..way }));
            }
            Some(Turned::To(_)) => self.press(Pressed::Wrong(format!("A bend can turn by up to {MOST_ANGLE}°"))),
            Some(Turned::Wrong(words)) => self.press(Pressed::Wrong(words)),
            Some(Turned::Auto) | None => {}
        }
        let good = b.area.and_then(|a| self.known.flex.areas[a].limits(way.moves)).map(|l| l.round());
        let shown = self.length(b.radius);
        let set = |radius| Pressed::Way(b.node, Way { radius, ..way });
        match self.value(flow, What::Radius, "Radius inside", good.is_some_and(|g| g != b.radius), &shown) {
            Some(Turned::Auto) => self.press(set(None)),
            Some(Turned::Step(up)) => {
                if let Some(to) = step(&RADII, b.radius, up) {
                    self.press(set(Some(to)));
                }
            }
            Some(Turned::To(to)) => self.press(set(Some(to as Nm))),
            Some(Turned::Wrong(words)) => self.press(Pressed::Wrong(words)),
            None => {}
        }
        flow.gap(4.0);
        let row = flow.row(theme::BUTTON + 4.0);
        let sides = [("To the front".to_owned(), false), ("To the back".to_owned(), true)];
        if let Some(down) = flow.ui.one_of("bend to", row, &sides, is_down) {
            let angle = if down { -way.angle.abs() } else { way.angle.abs() };
            self.press(Pressed::Way(b.node, Way { angle, ..way }));
        }
        flow.gap(4.0);
        let row = flow.row(theme::ROW);
        if flow.ui.check("moves", row, "Bends again and again in use", way.moves) {
            // The radius that is good for one is not for the other.
            self.press(Pressed::Way(b.node, Way { moves: !way.moves, radius: None, ..way }));
        }
        flow.gap(2.0);
        flow.quiet(&format!("It takes {} of the board.", self.length(b.width)));
        self.take_out(flow, b.node);
    }

    fn stiffener(&mut self, flow: &mut Flow, s: &Stiffener) {
        flow.gap(4.0);
        let row = flow.row(theme::BUTTON + 4.0);
        let materials = Material::ALL.map(|m| (m.name().to_owned(), m));
        if let Some(material) = flow.ui.one_of("made of", row, &materials, s.material) {
            let near = material.sizes().iter().min_by_key(|t| (**t - s.thickness).abs());
            self.press(Pressed::Stiffener(s.node, s.side, material, near.copied().unwrap_or(s.thickness)));
        }
        flow.gap(2.0);
        let set = |to: Nm| Pressed::Stiffener(s.node, s.side, s.material, to);
        let shown = self.unit.length(f64::from(s.thickness));
        match self.value(flow, What::Thickness, "Thickness", false, &shown) {
            Some(Turned::Step(up)) => {
                if let Some(to) = step(s.material.sizes(), s.thickness, up) {
                    self.press(set(to));
                }
            }
            Some(Turned::To(to)) => self.press(set(to as Nm)),
            Some(Turned::Wrong(words)) => self.press(Pressed::Wrong(words)),
            Some(Turned::Auto) | None => {}
        }
        flow.gap(4.0);
        let row = flow.row(theme::BUTTON + 4.0);
        let sides = [("On the front".to_owned(), Layer::F_CU), ("On the back".to_owned(), Layer::B_CU)];
        if let Some(side) = flow.ui.one_of("stiffener side", row, &sides, s.side) {
            self.press(Pressed::Stiffener(s.node, side, s.material, s.thickness));
        }
        flow.gap(6.0);
        self.take_out(flow, s.node);
    }

    /// How thick a board is that is film all over.
    fn film(&mut self, flow: &mut Flow) {
        flow.head("The film");
        let layers = self.known.copper.len();
        let now = self.known.flex.areas.first().and_then(|a| a.layup.as_ref()).map_or(0, |l| l.thickness);
        let near = Film::nearest(layers, now);
        let choices = FILMS.map(|f| (self.length(f.thickness(layers)), f));
        let row = flow.row(theme::BUTTON + 4.0);
        if let Some(film) = flow.ui.one_of("film", row, &choices, near) {
            self.press(Pressed::Whole(film));
        }
        flow.gap(4.0);
        let good = self.known.flex.areas.first().and_then(|a| a.limits(false)).map(|l| self.length(l.round()));
        let good = good.map_or(String::new(), |g| format!(", good for bends with a radius of {g} and more"));
        flow.quiet(&format!("With {} µm of copper{good}.", near.copper / 1_000));
    }

    fn faults(&mut self, flow: &mut Flow) {
        let all = &self.known.faults;
        for (i, f) in all.iter().enumerate().take(FAULTS) {
            let color = if f.severity == Severity::Error { theme::ERROR } else { theme::WARNING };
            flow.words(&f.text, theme::SMALL, color);
            if let Some(repair) = &f.repair
                && flow.button(&format!("repair {i}"), repair.title())
            {
                self.press(Pressed::Repair(i));
            }
            flow.gap(4.0);
        }
        if all.len() > FAULTS && flow.button("more mistakes", &format!("{} more", all.len() - FAULTS)) {
            self.press(Pressed::Mistakes);
        }
        for (is_guess, says) in self.in_the_way.iter().copied().flatten().take(FAULTS) {
            flow.words(says, theme::SMALL, if *is_guess { theme::WARNING } else { theme::ERROR });
            flow.gap(4.0);
        }
        if all.is_empty() && !self.known.flex.bends.is_empty() && self.pen.is_none() {
            match self.in_the_way {
                None => flow.quiet("It bends like this, and can be made."),
                Some([]) => flow.quiet("It bends like this, can be made, and nothing is in the way when it is folded."),
                Some(_) => {}
            }
        }
    }

    fn foot(&mut self, ui: &mut Ui, area: Area) {
        let Some(fold) = self.fold else {
            let area = Area { h: theme::BUTTON, ..area };
            if ui.main_button("See it folded", area) {
                self.press(Pressed::Space);
            }
            return;
        };
        let mut row = area;
        ui.text(row.cut_left(26.0), Side::Left, "Flat", text(theme::BODY, theme::QUIET));
        ui.text(row.cut_right(46.0), Side::Right, "Folded", text(theme::BODY, theme::TEXT));
        if let Some(to) = ui.slider("fold here", row.inset(8.0, 0.0), fold as f32) {
            self.press(Pressed::Fold(f64::from(to)));
        }
    }

    /// Hands keys to what is typed over.
    fn hear(&mut self, ui: &mut Ui) {
        if self.typing.is_none() || ui.blocked {
            return;
        }
        let typed = std::mem::take(&mut ui.input.text);
        if let Some((_, line)) = self.typing.as_mut().filter(|_| !typed.is_empty()) {
            line.insert(&typed);
        }
    }

    /// What was typed, once it is ended.
    fn settle(&mut self) -> Option<Turned> {
        let (what, line) = self.typing.take()?;
        let words = line.text().trim();
        let value = match what {
            What::Angle => measure::angle(words),
            What::Radius | What::Thickness => measure::length(words, self.unit).filter(|v| *v > 0).map(f64::from),
        };
        Some(value.map_or_else(|| Turned::Wrong(format!("{words} is no {}", if what == What::Angle { "angle" } else { "length" })), Turned::To))
    }

    /// A value that can be typed over, with buttons for less and more, and one to go back to what is good.
    fn value(&mut self, flow: &mut Flow, what: What, label: &str, is_own: bool, shown: &str) -> Option<Turned> {
        let mut row = flow.row(theme::BUTTON + 2.0);
        let ui = &mut *flow.ui;
        let more = row.cut_right(24.0);
        let field = row.cut_right(66.0);
        let less = row.cut_right(24.0);
        let mut out = None;
        if is_own && ui.button(&format!("{label} auto"), row.cut_right(42.0), "Auto", false) {
            out = Some(Turned::Auto);
        }
        ui.text(row, Side::Left, label, text(theme::BODY, theme::QUIET));
        if ui.button(&format!("{label} less"), less, "−", false) {
            out = Some(Turned::Step(false));
        }
        if ui.button(&format!("{label} more"), more, "+", false) {
            out = Some(Turned::Step(true));
        }
        let r = ui.sense(id(("bend value", label)), field);
        let is_typed = self.typing.as_ref().is_some_and(|t| t.0 == what);
        if is_typed || r.hovered {
            ui.frame(field, theme::SMALL_RADIUS, theme::FIELD, if is_typed { ui.light } else { theme::CONTROL });
        }
        let inner = field.inset(8.0, 0.0);
        let body = text(theme::BODY, theme::TEXT);
        if !is_typed {
            ui.text(field, Side::Center, shown, body);
            if r.clicked {
                self.typing = Some((what, Line::new(shown.trim_end_matches(self.unit.name()).trim_end().to_owned())));
            }
            return out;
        }
        let mut ends = ui.input.pressed.is_some() && !r.hovered;
        for key in if ui.blocked { Vec::new() } else { std::mem::take(&mut ui.input.keys) } {
            match key {
                Key::Escape => {
                    self.typing = None;
                    return out;
                }
                Key::Enter | Key::Tab => ends = true,
                key => {
                    if let Some((_, line)) = &mut self.typing {
                        line.key(key, ui.input.mods);
                    }
                }
            }
        }
        if ends {
            return self.settle().or(out);
        }
        if let Some((_, line)) = &mut self.typing {
            ui.typed(id("bend typed"), inner, line, 20.0, body);
        }
        out
    }
}
