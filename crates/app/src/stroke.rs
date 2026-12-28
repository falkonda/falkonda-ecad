//! The tool that lays tracks along a line drawn by hand. The line says what to connect and where to
//! go along. Everything else is found by the router, beside the window.

use crate::app::{App, DOUBLE_CLICK, STEADY};
use crate::beside::{self, News};
use crate::camera::Point;
use crate::document::{Document, Target};
use crate::drawing::Drawing;
use crate::input::Key;
use crate::routing::{WIDTHS, Ways, step};
use crate::theme;
use crate::ui::{Area, Side, text};
use ecad_advice::{Advisor, Reason};
use ecad_board::{Board, Layer, NetId};
use ecad_geom::{Nm, Pt};
use ecad_roles::NetKind;
use ecad_route::{Changes, End, Meaning, Mode, NoTie, Place, Router, Settings, Sketch, Stroke, Wish};
use ecad_rules::Rules;
use ecad_scene::{Source, Surface};
use ecad_shape::Places;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const LABEL: &str = "Tracks along a line";
/// How long the largest buses may take.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long a frame waits, so that a few tracks are there at once.
const WAIT: Duration = Duration::from_millis(4);
/// A hand is not steadier than this, in points.
const SHAKY: f64 = 12.0;
/// The same on the board, at the least and at the most.
const NEAR: [f64; 2] = [300_000.0, 3_000_000.0];
/// The line gets a new point after so many points on the screen.
const GRAIN: f64 = 3.0;
/// Pads smaller than this on the screen are not meant by themselves, but as a part of their chip.
const AIMED: f64 = 9.0;
/// So many names are listed.
const NAMES: usize = 8;

/// What the user has chosen for these tracks, beside what holds for all.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Along {
    /// Tracks that have no way on the layer of the line may take others.
    pub may_change_layer: bool,
}

impl Default for Along {
    fn default() -> Along {
        Along { may_change_layer: true }
    }
}

#[derive(Clone, PartialEq, Debug)]
struct How {
    settings: Settings,
    width: Option<Nm>,
    may_change_layer: bool,
    near: Nm,
}

/// A line as it was drawn.
#[derive(Clone, PartialEq, Debug)]
struct Line {
    from: End,
    to: End,
    /// Starts at a pad, but is for all that connects its part with the other one.
    is_for_all: bool,
    strokes: Vec<Stroke>,
}

#[derive(Clone, Debug)]
enum Ask {
    /// What a line from here to there would connect.
    Look(End, End),
    Lay(Box<Line>, Box<How>),
}

enum Heard {
    Meant(Result<Shown, NoTie>),
    Laid(Result<Box<Done>, NoTie>),
}

/// What a line would connect.
#[derive(Clone, Default)]
struct Shown {
    nets: Vec<NetId>,
    lines: Vec<[Pt; 2]>,
    left_out: Vec<NetId>,
}

struct Done {
    changes: Changes,
    shown: Shown,
    laid: usize,
    changed_layer: usize,
    left: Vec<NetId>,
}

/// The tool in use.
#[derive(Default)]
pub(crate) struct Drawn {
    lane: Option<beside::Lane<Ask, Heard, ()>>,
    /// The line so far. Its last stroke goes on to the pointer.
    line: Option<Line>,
    /// The mouse button is down, and the line follows the hand.
    held: bool,
    /// It has got points since the button went down.
    has_drawn: bool,
    pressed: Point,
    at: Option<Pt>,
    /// What the ends were when it was last asked what they mean.
    asked: Option<(End, End)>,
    shown: Option<Result<Shown, NoTie>>,
    /// Being laid.
    lays: Option<Line>,
    last: Option<Last>,
    /// The pads that were selected before.
    chosen: Vec<Place>,
    /// The layer that was on top before.
    before: Option<Surface>,
}

/// The last line, to lay it again in another way.
struct Last {
    line: Line,
    shown: Shown,
    laid: usize,
    changed_layer: usize,
    left: Vec<NetId>,
    /// The version of the board with it. None if nothing was laid.
    version: Option<usize>,
}

fn shown(router: &Router, meant: &Meaning) -> Shown {
    let ends = meant.ties.iter().filter_map(|t| Some([t.from.at, t.to?.at]));
    let nets = meant.ties.iter().filter_map(|t| Some(router.net_of(t.from.item?)));
    Shown { nets: nets.collect(), lines: ends.collect(), left_out: meant.left_out.clone() }
}

/// Answers and lays until the window has what it needs.
fn work(board: &Board, asked: &Receiver<Ask>, tell: &mut dyn FnMut(Heard, usize) -> bool) {
    let rules = Rules::load(board, &Places::new(board));
    let places = Places::with_rules(board, &rules);
    let advisor = Advisor::new(board, &rules);
    let new = |settings: Settings| {
        let mut router = Router::new(rules.on(board, &places), settings);
        router.add_pairs(advisor.intent.pairs());
        router
    };
    let is_supply = |net: NetId| advisor.intent.net(net).kind != NetKind::Signal;
    let looks = new(Settings::default());
    let mut count = 0;
    while let Ok(ask) = asked.recv() {
        count += 1;
        let heard = match ask {
            Ask::Look(from, to) => {
                Heard::Meant(looks.meaning(&from, &to, &is_supply).map(|m| shown(&looks, &m)))
            }
            Ask::Lay(line, how) => {
                let mut line = *line;
                if line.is_for_all {
                    line.from.things.clear();
                }
                Heard::Laid(looks.meaning(&line.from, &line.to, &is_supply).map(|meant| {
                    let shown = shown(&looks, &meant);
                    let mut sketch = Sketch {
                        strokes: line.strokes,
                        near: how.near,
                        may_change_layer: how.may_change_layer,
                    };
                    if meant.is_reversed {
                        sketch = sketch.reversed();
                    }
                    let wish = |net: NetId, layer: Layer| {
                        let needed = advisor.sizes(net, layer);
                        let needed = Some(needed.width).filter(|_| needed.reason != Reason::Class);
                        Wish { width: how.width.or(needed), ..Wish::default() }
                    };
                    let mut router = new(how.settings);
                    let out = router.follow_sketch(&meant.ties, &sketch, &wish, PATIENCE);
                    Box::new(Done {
                        changes: router.changes(),
                        shown,
                        laid: out.laid.len(),
                        changed_layer: out.changed_layer,
                        left: out.left,
                    })
                }))
            }
        };
        if !tell(heard, count) {
            return;
        }
    }
}

/// Why a line connects nothing, and what to do.
fn why_not(why: NoTie) -> &'static str {
    match why {
        NoTie::Nowhere => "Start the line on a chip or a pad",
        NoTie::NoEnd => "End the line on another part, or start it on one pad",
        NoTie::SamePart => "End the line on another part",
        NoTie::NoNet => "This pad is connected to nothing in the schematic",
        NoTie::NotShared => "Nothing connects these two in the schematic",
    }
}

fn tracks(n: usize) -> String {
    if n == 1 { "1 track".to_owned() } else { format!("{n} tracks") }
}

impl Last {
    /// What came of it, in one line.
    fn headline(&self) -> String {
        let (laid, all) = (self.laid, self.laid + self.left.len());
        let mut words = match (laid, self.left.is_empty()) {
            (0, _) => return "No track has a way along this line".to_owned(),
            (_, true) => format!("{} laid along your line", tracks(laid)),
            (_, false) => format!("{laid} of {all} tracks laid along your line"),
        };
        match self.changed_layer {
            0 => {}
            1 => words += ", 1 with a way of its own through other layers",
            n => words += &format!(", {n} with ways of their own through other layers"),
        }
        words
    }
}

impl Drawn {
    pub fn is_due(&self) -> bool {
        self.lays.is_some() || self.lane.as_ref().is_some_and(|l| !l.waiting().is_empty())
    }

    pub fn is_busy(&self) -> bool {
        self.line.is_some()
    }

    /// Forgets the line that is being drawn, and what was found out about the board as it was.
    pub fn clear(&mut self) {
        (self.line, self.lays, self.shown, self.asked) = (None, None, None, None);
        (self.lane, self.held) = (None, false);
    }
}

impl App {
    pub(crate) fn drawn(&self) -> Option<&Drawn> {
        self.drawing.as_ref()?.drawn.as_ref()
    }

    fn drawn_mut(&mut self) -> Option<&mut Drawn> {
        self.drawing.as_mut()?.drawn.as_mut()
    }

    /// Takes up the tool, or puts it away. Pads that are selected are what the next line is for.
    pub(crate) fn take_stroke(&mut self) {
        if self.drawn().is_some() {
            self.drop_tool();
            return;
        }
        let Some(doc) = &self.doc else { return };
        let pad = |t: &Target| match *t {
            Target::Item(i) => match doc.item(i).source {
                Source::Pad { footprint, pad } => Some(Place::Pad(footprint, pad)),
                _ => None,
            },
            _ => None,
        };
        let chosen: Vec<Place> = doc.selection.iter().filter_map(pad).collect();
        let before = doc.active;
        self.select(Vec::new());
        self.hover(None);
        self.drag = None;
        self.panels = true;
        self.last_click = None;
        self.drawing = Some(Drawing::stroking(Drawn { chosen, before, ..Drawn::default() }));
        let layer = self.stroke_layer();
        self.show_stroke_layer(layer);
    }

    /// The layer that the line is drawn on: the one on top, or else the side one looks at.
    fn stroke_layer(&self) -> Layer {
        match self.doc.as_ref().and_then(|d| d.active) {
            Some(Surface::Layer(l)) if l.is_copper() => l,
            _ if self.camera.flipped() => Layer::B_CU,
            _ => Layer::F_CU,
        }
    }

    fn show_stroke_layer(&mut self, layer: Layer) {
        let Some(doc) = &mut self.doc else { return };
        let surface = Surface::Layer(layer);
        if doc.active != Some(surface) || !doc.is_visible(surface) {
            doc.active = None;
            doc.activate(surface);
        }
    }

    /// Another layer was brought to the top. A line that is begun goes on there after a via.
    pub(crate) fn keep_stroke_layer(&mut self) {
        let layer = self.stroke_layer();
        self.show_stroke_layer(layer);
        let Some(d) = self.drawn_mut() else { return };
        let at = d.at;
        let Some(line) = &mut d.line else { return };
        let Some(last) = line.strokes.last_mut().filter(|s| s.layer != layer) else { return };
        let Some(at) = at.or(last.points.last().copied()) else { return };
        last.points.push(at);
        // Without a way on the other layer there was no via.
        if last.points.windows(2).all(|w| w[0] == w[1]) && line.strokes.len() > 1 {
            line.strokes.pop();
        }
        line.strokes.push(Stroke { layer, points: vec![at] });
    }

    pub(crate) fn end_stroke(&mut self, d: &Drawn) {
        if let Some(doc) = &mut self.doc {
            doc.active = d.before;
        }
        self.changed.all();
    }

    /// What a line would start or end at here.
    fn end_at(&self, p: Point) -> End {
        let mut end = End { at: self.board_point(p), ..End::default() };
        let Some(doc) = &self.doc else { return end };
        for t in self.pick(p) {
            match t {
                Target::Part(p) => {
                    end.part = end.part.or(Some(p));
                }
                Target::Item(i) => {
                    let item = doc.item(i);
                    match item.source {
                        Source::Pad { footprint, pad } => {
                            end.part = end.part.or(Some(footprint));
                            let (w, h) = doc.bounds_of(&[t]).size();
                            let size = w.min(h) as f64 * self.camera.scale();
                            if end.things.is_empty() && size >= AIMED * self.ui.scale as f64 {
                                end.things.push(Place::Pad(footprint, pad));
                            }
                        }
                        // Tracks on the chip are not what somebody means who points at the chip.
                        Source::Track(n) if end.part.is_none() && end.things.is_empty() => {
                            end.things.push(Place::Track(n));
                        }
                        Source::Via(n) if end.part.is_none() && end.things.is_empty() => {
                            end.things.push(Place::Via(n));
                        }
                        _ => {}
                    }
                }
                Target::Net(_) => {}
            }
        }
        end
    }

    fn ask_stroke(&mut self, ask: Ask) {
        let Some(doc) = &self.doc else { return };
        let (board, wake) = (doc.board.clone(), self.wake.clone());
        let Some(d) = self.drawing.as_mut().and_then(|d| d.drawn.as_mut()) else { return };
        let new = || {
            beside::Lane::new(wake, move |asked, tell| {
                work(&board, asked, tell);
                None
            })
        };
        d.lane.get_or_insert_with(new).ask(ask);
    }

    /// Follows the pointer.
    pub(crate) fn stroke_to(&mut self, p: Point) {
        let end = self.end_at(p);
        // Lights what the line would start or end at.
        let light = match (end.things.first(), end.part) {
            (Some(&thing), _) => self.doc.as_ref().and_then(|d| d.item_of(thing)).map(Target::Item),
            (None, part) => part.map(Target::Part),
        };
        self.hover(light);
        let grain = GRAIN * self.ui.scale as f64 / self.camera.scale();
        let Some(d) = self.drawn_mut() else { return };
        d.at = Some(end.at);
        let held = d.held;
        let Some(line) = &mut d.line else { return };
        if held && let Some(stroke) = line.strokes.last_mut() {
            let is_new = |l: &Pt| (end.at.distance_sq(*l) as f64).sqrt() >= grain;
            if stroke.points.last().is_none_or(is_new) {
                stroke.points.push(end.at);
                d.has_drawn = true;
            }
        }
        // What it means only changes with what is at its end.
        let same = |a: &End| (&a.things, a.part) == (&end.things, end.part);
        if d.asked.as_ref().is_some_and(|(from, to)| *from == line.from && same(to)) {
            return;
        }
        let ends = (line.from.clone(), end);
        d.asked = Some(ends.clone());
        self.ask_stroke(Ask::Look(ends.0, ends.1));
    }

    pub(crate) fn stroke_down(&mut self, p: Point) {
        let steady = STEADY * self.ui.scale as f64;
        let before = self.last_click.take().filter(|(t, q)| {
            self.now - t < DOUBLE_CLICK && (p[0] - q[0]).hypot(p[1] - q[1]) <= steady
        });
        let double = before.is_some();
        self.last_click = (!double).then_some((self.now, p));
        let end = self.end_at(p);
        let layer = self.stroke_layer();
        let Some(d) = self.drawn_mut() else { return };
        if d.lays.is_some() {
            return self.tell("Still laying the last tracks".to_owned(), false);
        }
        (d.pressed, d.held, d.at) = (p, true, Some(end.at));
        d.has_drawn = false;
        let Some(line) = &mut d.line else {
            let points = vec![end.at];
            let mut from = end.clone();
            if !d.chosen.is_empty() {
                from.things.clone_from(&d.chosen);
            }
            d.line = Some(Line { from, to: end, is_for_all: false, strokes: vec![Stroke { layer, points }] });
            (d.shown, d.asked) = (None, None);
            return;
        };
        // Corner by corner. It ends on something else than where it began, or with two clicks.
        if let Some(stroke) = line.strokes.last_mut() {
            stroke.points.push(end.at);
        }
        let is_other = !end.things.is_empty() && end.things != line.from.things
            || end.part.is_some() && end.part != line.from.part;
        if is_other || double {
            self.finish_stroke(end);
        }
    }

    pub(crate) fn stroke_up(&mut self) {
        let steady = STEADY * self.ui.scale as f64;
        let p = self.pointer;
        let Some(d) = self.drawn_mut().filter(|d| d.held) else { return };
        d.held = false;
        let Some(p) = p.filter(|_| d.line.is_some()) else { return };
        let has_moved = (p[0] - d.pressed[0]).hypot(p[1] - d.pressed[1]) > steady
            || d.has_drawn;
        // A click only begins it, and further clicks lead it on.
        if has_moved {
            let end = self.end_at(p);
            if let Some(stroke) = self.drawn_mut().and_then(|d| d.line.as_mut()?.strokes.last_mut()) {
                stroke.points.push(end.at);
            }
            self.finish_stroke(end);
        }
    }

    /// The line is complete.
    fn finish_stroke(&mut self, to: End) {
        let Some(d) = self.drawn_mut() else { return };
        d.held = false;
        let Some(mut line) = d.line.take() else { return };
        line.to = to;
        d.chosen.clear();
        self.last_click = None;
        self.lay_stroke(line);
    }

    fn lay_stroke(&mut self, line: Line) {
        let reach = SHAKY * self.ui.scale as f64 / self.camera.scale();
        let near = reach.clamp(NEAR[0], NEAR[1]) as Nm;
        let ways = &self.habits.ways;
        // Ignoring what is in the way is for the one who leads each track by hand.
        let mode = if ways.mode == Mode::WalkAround { Mode::WalkAround } else { Mode::Shove };
        let settings = Ways { mode, ..ways.clone() }.settings();
        let may_change_layer = self.habits.along.may_change_layer;
        let how = How { settings, width: ways.wish.width, may_change_layer, near };
        if let Some(d) = self.drawn_mut() {
            d.lays = Some(line.clone());
        }
        self.ask_stroke(Ask::Lay(Box::new(line), Box::new(how)));
    }

    /// Lays the last line once more, after something else was chosen.
    fn lay_again(&mut self) {
        let now = self.doc.as_ref().map(|d| d.versions.now());
        let Some(last) = self.drawn().and_then(|d| d.last.as_ref()) else { return };
        let is_there = last.version.is_some();
        if is_there && last.version != now || self.drawn().is_some_and(Drawn::is_busy) {
            return;
        }
        let line = last.line.clone();
        if is_there {
            self.undo_or_redo(true);
            self.notice = None;
        }
        self.lay_stroke(line);
    }

    /// Takes over what was found.
    pub(crate) fn hear_stroke(&mut self) {
        let until = Instant::now() + WAIT;
        while let Some(d) = self.drawn_mut() {
            let Some(lane) = &mut d.lane else { break };
            match lane.hear(until) {
                Ok(News::Now(Heard::Meant(shown), _)) => {
                    // Only the last answer is for where the pointer is now.
                    if lane.waiting().is_empty() && d.line.is_some() {
                        d.shown = Some(shown);
                    }
                }
                Ok(News::Now(Heard::Laid(done), _)) => {
                    self.put_stroke(done);
                    break;
                }
                Ok(News::Done(..)) | Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    self.drop_tool();
                    self.tell("The router stopped unexpectedly".to_owned(), true);
                }
            }
            self.pass(0.0);
        }
    }

    fn put_stroke(&mut self, done: Result<Box<Done>, NoTie>) {
        let Some(d) = self.drawn_mut() else { return };
        let Some(line) = d.lays.take() else { return };
        d.shown = None;
        let done = match done {
            Ok(done) => done,
            Err(why) => return self.tell(why_not(why).to_owned(), false),
        };
        let Done { changes, shown, laid, changed_layer, left } = *done;
        // First, so that changing the board does not have to copy it.
        d.lane = None;
        if laid > 0 {
            let label = if laid == 1 { "Lay a track" } else { "Lay several tracks" };
            self.change(label, |e| {
                changes.apply(e)?;
                Ok(Some(Vec::new()))
            });
        }
        let version = self.doc.as_ref().filter(|_| laid > 0).map(|d| d.versions.now());
        let last = Last { line, shown, laid, changed_layer, left, version };
        let words = last.headline();
        self.tell(words, laid == 0);
        if let Some(d) = self.drawn_mut() {
            d.last = Some(last);
        }
        self.changed.all();
        self.pass(0.0);
    }

    /// Gives `false` for keys that mean nothing here.
    pub(crate) fn stroke_key(&mut self, key: Key) -> bool {
        let (shift, alt) = (self.ui.input.mods.shift, self.ui.input.mods.alt);
        let Some(d) = self.drawn_mut() else { return false };
        match key {
            Key::Escape if d.is_busy() => {
                (d.line, d.shown, d.asked, d.held) = (None, None, None, false);
            }
            Key::Escape => drop(self.drop_tool()),
            Key::Enter => {
                if let Some(p) = self.pointer.filter(|_| self.drawn().is_some_and(Drawn::is_busy)) {
                    self.stroke_to(p);
                    let end = self.end_at(p);
                    if let Some(stroke) =
                        self.drawn_mut().and_then(|d| d.line.as_mut()?.strokes.last_mut())
                    {
                        stroke.points.push(end.at);
                    }
                    self.finish_stroke(end);
                }
            }
            Key::Backspace | Key::Delete if d.is_busy() => {
                let Some(line) = &mut d.line else { return true };
                let count = line.strokes.len();
                match line.strokes.last_mut() {
                    Some(s) if s.points.len() > 1 => drop(s.points.pop()),
                    _ if count > 1 => {
                        line.strokes.pop();
                        let layer = line.strokes[line.strokes.len() - 1].layer;
                        self.show_stroke_layer(layer);
                    }
                    _ => d.line = None,
                }
            }
            _ if alt => return false,
            Key::Letter('v') => {
                let other =
                    if self.stroke_layer() == Layer::F_CU { Layer::B_CU } else { Layer::F_CU };
                if let Some(doc) = &mut self.doc {
                    doc.active = None;
                    doc.activate(Surface::Layer(other));
                }
                self.keep_stroke_layer();
            }
            Key::Letter('w') => self.widen_stroke(!shift),
            _ => return false,
        }
        true
    }

    fn widen_stroke(&mut self, wider: bool) {
        let now = self.habits.ways.wish.width.or(self.usual_width());
        let Some(next) = now.and_then(|now| step(&WIDTHS, now, wider)) else { return };
        self.habits.ways.wish.width = Some(next);
        self.lay_again();
    }

    /// The width of the tracks that were laid last, or of the first class of nets.
    fn usual_width(&self) -> Option<Nm> {
        let doc = self.doc.as_ref()?;
        let nets = &self.drawn()?.last.as_ref()?.shown.nets;
        doc.board.tracks.iter().rev().find(|t| nets.contains(&t.net)).map(|t| t.width)
    }

    /// Draws the line, and what it connects.
    pub(crate) fn stroke_mark(&mut self) {
        let Some(d) = self.drawn() else { return };
        let light = self.ui.light;
        let mut lines: Vec<([Pt; 2], f32, theme::Color)> = Vec::new();
        let mut vias = Vec::new();
        if let Some(Ok(shown)) = &d.shown {
            lines.extend(shown.lines.iter().map(|&l| (l, 1.25, light.fade(0.6))));
        }
        for (line, fade) in [(&d.line, 1.0), (&d.lays, 0.5)] {
            let Some(line) = line else { continue };
            for stroke in &line.strokes {
                let sides = stroke.points.windows(2).map(|w| [w[0], w[1]]);
                lines.extend(sides.map(|s| (s, 3.0, light.fade(fade))));
            }
            vias.extend(line.strokes.windows(2).filter_map(|w| w[1].points.first().copied()));
        }
        let last = d.line.as_ref().and_then(|l| l.strokes.last()?.points.last());
        lines.extend(last.zip(d.at).map(|(&a, b)| ([a, b], 3.0, light)));
        self.draw_lines(lines);
        let k = self.ui.scale as f64;
        for via in vias {
            let [x, y] = self.camera.to_screen([via.x as f64, via.y as f64]);
            let place = Area::new((x / k) as f32 - 6.0, (y / k) as f32 - 6.0, 12.0, 12.0);
            self.ui.frame(place, 6.0, theme::GROUND, light);
        }
    }

    /// What the foot says about the tool.
    pub fn stroke_note(&self) -> String {
        let Some(d) = self.drawn() else { return String::new() };
        if d.lays.is_some() {
            return "Laying the tracks along your line…".to_owned();
        }
        if d.line.is_none() {
            return "Tracks along a line   Hold the button and draw from one part to another   Esc puts the tool away"
                .to_owned();
        }
        let meant = match &d.shown {
            Some(Ok(shown)) => format!("{} if you end it here", tracks(shown.nets.len())),
            Some(Err(why)) => why_not(*why).to_owned(),
            None => "Lead it to another part".to_owned(),
        };
        let ends = if d.held { "letting go lays them" } else { "click for a corner" };
        format!("{meant}   V goes on on the other side, {ends}")
    }

    /// What the line connects, what came of it, and what can be chosen.
    pub(crate) fn stroke_panel(&mut self, area: Area) {
        let mut rest = area;
        if self.ui.closable(rest.cut_top(theme::HEAD_ROW), LABEL, "", "no line") {
            self.drop_tool();
            return;
        }
        let (Some(d), Some(doc)) =
            (self.drawing.as_ref().and_then(|d| d.drawn.as_ref()), &self.doc)
        else {
            return;
        };
        let title = |line: &Line| {
            let name = |end: &End| match (end.things.first(), end.part) {
                (Some(&place), _) if end.things.len() == 1 => name_of(doc, place),
                (Some(_), _) => format!("{} pads", end.things.len()),
                (None, Some(p)) => doc.board.footprints[p as usize].reference().to_owned(),
                (None, None) => "a free end".to_owned(),
            };
            let [mut from, mut to] = [line.from.clone(), line.to.clone()];
            if line.is_for_all {
                from.things.clear();
            }
            // From a whole part, the line goes to a whole part.
            if from.things.is_empty() && to.part.is_some() {
                to.things.clear();
            }
            format!("{} to {}", name(&from), name(&to))
        };
        let quiet = theme::QUIET;
        let (head, mut says, nets) = match (&d.line, &d.lays, &d.last) {
            (Some(line), _, _) => {
                let to = d.asked.as_ref().map_or(line.to.clone(), |a| a.1.clone());
                let is_same = to.things == line.from.things && to.part == line.from.part;
                let head = match is_same || to.things.is_empty() && to.part.is_none() {
                    true => "Lead it to another part".to_owned(),
                    false => title(&Line { to, ..line.clone() }),
                };
                match &d.shown {
                    Some(Ok(s)) => {
                        let words = format!("{} along your line", tracks(s.nets.len()));
                        (head, vec![(words, theme::TEXT)], Some((s, &[][..])))
                    }
                    Some(Err(why)) if !is_same => {
                        (head, vec![(format!("{}.", why_not(*why)), quiet)], None)
                    }
                    _ => (head, Vec::new(), None),
                }
            }
            (None, Some(line), _) => {
                (title(line), vec![("Laying the tracks…".to_owned(), quiet)], None)
            }
            (None, None, Some(last)) => {
                let color = if last.left.is_empty() { theme::TEXT } else { theme::WARNING };
                let says = vec![(last.headline(), color)];
                (title(&last.line), says, Some((&last.shown, &last.left[..])))
            }
            (None, None, None) => {
                let how = "Hold the mouse button and draw from one part to another. Everything that \
                           connects the two gets tracks along your line, side by side.";
                let one = "Start on a pad, seen large enough, to lay only that one.";
                let says = vec![(how.to_owned(), quiet), (one.to_owned(), quiet)];
                ("Draw a line".to_owned(), says, None)
            }
        };
        let mut names = Vec::new();
        if let Some((shown, left)) = nets {
            let list = |nets: &[NetId]| {
                let all = nets.iter().map(|&n| ecad_schematic::unescape(&doc.net_shown(n)));
                let mut words = all.take(NAMES).collect::<Vec<_>>().join(", ");
                if nets.len() > NAMES {
                    words += &format!(" and {} more", nets.len() - NAMES);
                }
                words
            };
            if !left.is_empty() {
                let words = "No room was left along the line for";
                says.push((format!("{words} {}.", list(left)), quiet));
            }
            if !shown.left_out.is_empty() {
                let is_one = shown.left_out.len() == 1;
                let what = if is_one { "belongs to a copper area" } else { "belong to copper areas" };
                says.push((format!("{} {what}, so no track is laid.", list(&shown.left_out)), quiet));
            }
            names.push(list(&shown.nets));
        }
        // A line that began at a pad may have been meant for all of its part.
        let scope = d.last.as_ref().filter(|_| d.line.is_none() && d.lays.is_none()).and_then(|l| {
            let [from, to] = [&l.line.from, &l.line.to];
            let is_one = from.things.len() == 1 && from.part.is_some();
            (is_one && to.part.is_some() && to.part != from.part).then_some(l.line.is_for_all)
        });
        let layer = doc.layer_name(self.stroke_layer()).to_owned();
        let width = self.habits.ways.wish.width;
        let shown_width = match width.or(self.usual_width()) {
            Some(w) => self.unit.length(f64::from(w)),
            None => "by the rules".to_owned(),
        };
        let place = rest.cut_top(theme::TOOL_TITLE).inset(theme::PADDING, 0.0);
        self.ui.text(place, Side::Left, &head, text(theme::TITLE, theme::TEXT).semibold());
        says.extend(names.into_iter().map(|n| (n, quiet)));
        for (words, color) in says {
            let place = Area { h: 200.0, ..rest.inset(theme::PADDING, 0.0) };
            let used = self.ui.paragraph(place, &words, 18.0, text(theme::SMALL, color));
            rest.cut_top(used + 6.0);
        }
        rest.cut_top(4.0);
        let row = rest.cut_top(theme::ROW).inset(theme::PADDING, 0.0);
        self.ui.text(row, Side::Left, "Layer", text(theme::BODY, quiet));
        self.ui.text(row, Side::Right, &layer, text(theme::BODY, theme::TEXT));

        let mut row = rest.cut_top(theme::BUTTON).inset(theme::PADDING, 1.0);
        let more = row.cut_right(24.0);
        let style = text(theme::BODY, theme::TEXT);
        let used = self.ui.text(row, Side::Left, "Width", text(theme::BODY, quiet));
        let w = self.ui.width(&shown_width, style) + 8.0;
        let value = row.cut_right(w);
        let less = row.cut_right(24.0);
        self.ui.text(value, Side::Center, &shown_width, style);
        row.cut_left(used + 10.0);
        let is_auto = width.is_some() && self.ui.button("line auto", row.cut_left(40.0), "Auto", false);
        if self.ui.button("line less", less, "−", false) {
            self.widen_stroke(false);
        } else if self.ui.button("line more", more, "+", false) {
            self.widen_stroke(true);
        } else if is_auto {
            self.habits.ways.wish.width = None;
            self.lay_again();
        }

        if let Some(is_all) = scope {
            let labels = ["Only from this pad", "All between them"];
            if let Some(i) = self.two(&mut rest, "What it connects", labels, is_all) {
                if let Some(last) = self.drawn_mut().and_then(|d| d.last.as_mut()) {
                    last.line.is_for_all = i == 1;
                }
                self.lay_again();
            }
        }
        let mode = self.habits.ways.mode;
        let modes = [(Mode::Shove, "Push"), (Mode::WalkAround, "Go around")];
        let is_around = mode == Mode::WalkAround;
        if let Some(i) = self.two(&mut rest, "What is in the way", modes.map(|m| m.1), is_around) {
            self.habits.ways.mode = modes[i].0;
            self.lay_again();
        }
        let labels = ["Take other layers", "Leave it open"];
        let stays = !self.habits.along.may_change_layer;
        if let Some(i) = self.two(&mut rest, "A track without a way on this layer", labels, stays) {
            self.habits.along.may_change_layer = i == 0;
            self.lay_again();
        }
    }

    /// Two buttons side by side below a caption. Gives the one that was pressed, if it is not
    /// chosen already.
    fn two(&mut self, rest: &mut Area, words: &str, labels: [&str; 2], second: bool) -> Option<usize> {
        let row = rest.cut_top(26.0).inset(theme::PADDING, 0.0);
        let row = Area { y: row.y + 3.0, ..row };
        self.ui.text(row, Side::Left, words, text(theme::SMALL, theme::QUIET));
        let mut row = rest.cut_top(theme::BUTTON).inset(theme::PADDING - 2.0, 0.0);
        let w = row.w / 2.0;
        let mut out = None;
        for (i, label) in labels.into_iter().enumerate() {
            let place = row.cut_left(w).inset(2.0, 0.0);
            let on = second == (i == 1);
            if self.ui.button(label, place, label, on) && !on {
                out = Some(i);
            }
        }
        out
    }
}

/// `U1.3` for a pad, or what it is.
fn name_of(doc: &Document, place: Place) -> String {
    match place {
        Place::Pad(f, i) => {
            let part = &doc.board.footprints[f as usize];
            format!("{}.{}", part.reference(), part.pads[i as usize].number)
        }
        Place::Via(_) => "a via".to_owned(),
        _ => "a track".to_owned(),
    }
}
