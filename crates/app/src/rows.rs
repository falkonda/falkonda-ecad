//! The tool for rows of vias: on both sides of a track, along a line, inside the board's edge, or all over an
//! area. What it found lies on the board as a picture until one takes it.

use crate::app::{App, Wake};
use crate::beside::{self, News};
use crate::camera::Point;
use crate::document::{Document, Target};
use crate::drawing::Drawing;
use crate::input::Key;
use crate::lane::{blank_like, draw};
use crate::routing::{Ghost, VIAS, step};
use crate::theme;
use crate::ui::{Area, Side, Ui, text};
use ecad_board::{Board, NetId};
use ecad_draft::{board_edge, likely_net};
use ecad_geom::{Nm, Pt, pt};
use ecad_route::{Along, Place, Router, Row, Rowed, Settings};
use ecad_rules::Rules;
use ecad_scene::{Scene, Source};
use ecad_shape::Places;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const LABEL: &str = "Rows of vias";
/// How long a frame waits, so that short rows are there at once.
const WAIT: Duration = Duration::from_millis(8);
const APART: [Nm; 10] = [
    800_000, 1_000_000, 1_200_000, 1_500_000, 2_000_000, 2_500_000, 3_000_000, 4_000_000, 5_000_000,
    10_000_000,
];
const GAP: [Nm; 9] =
    [100_000, 150_000, 200_000, 300_000, 400_000, 500_000, 800_000, 1_000_000, 2_000_000];
/// So many nets are offered.
const NETS: usize = 5;

/// Where they are to go.
#[derive(Clone, PartialEq)]
enum Where {
    /// Beside all tracks of a net, and of the other net of its pair.
    Net(NetId),
    /// Beside these only.
    Tracks(Vec<Place>),
    Line(Vec<Pt>),
    Area(Vec<Pt>),
    Edge,
}

#[derive(Clone, PartialEq, Default)]
struct Wish {
    net: NetId,
    apart: Option<Nm>,
    gap: Option<Nm>,
    size: Option<(Nm, Nm)>,
}

/// The tool in use.
pub(crate) struct Rows {
    to: Option<Where>,
    wish: Wish,
    lane: beside::Lane<(Where, Wish), Found, ()>,
    found: Option<Found>,
    /// The corners of a line so far, and the pointer.
    corners: Vec<Pt>,
    at: Option<Pt>,
    /// The button is down since the first corner, so an area is pulled open.
    is_held: bool,
}

/// What came out.
struct Found {
    row: Rowed,
    head: Scene,
}

enum Pressed {
    Close,
    Put,
    Edge,
    Wish(Wish),
}

fn work(board: &Board, asked: &Receiver<(Where, Wish)>, tell: &mut dyn FnMut(Found, usize) -> bool) {
    let rules = Rules::load(board, &Places::new(board));
    let places = Places::with_rules(board, &rules);
    let router = Router::new(rules.on(board, &places), Settings::default());
    let mut blank = blank_like(board);
    let of_nets = |nets: &[NetId]| -> Vec<Place> {
        let tracks = (0..).zip(&board.tracks).filter(|(_, t)| nets.contains(&t.net));
        let vias = (0..).zip(&board.vias).filter(|(_, v)| nets.contains(&v.net));
        tracks.map(|(i, _)| Place::Track(i)).chain(vias.map(|(i, _)| Place::Via(i))).collect()
    };
    let mut count = 0;
    while let Ok(first) = asked.recv() {
        let all = std::iter::once(first).chain(asked.try_iter());
        let Some((to, wish)) = all.inspect(|_| count += 1).last() else { return };
        let along = match to {
            Where::Net(net) => {
                let nets: Vec<NetId> = [Some(net), rules.coupled_net(net)].into_iter().flatten().collect();
                Along::Tracks(of_nets(&nets))
            }
            Where::Tracks(places) => Along::Tracks(places),
            Where::Line(points) => Along::Line(points),
            Where::Area(corners) => Along::Area(corners),
            Where::Edge => Along::Edge,
        };
        let row = Row { along, net: wish.net, apart: wish.apart, gap: wish.gap, size: wish.size };
        let row = router.row(&row);
        let head = draw(&mut blank, row.changes.shown().cloned().collect());
        if !tell(Found { row, head }, count) {
            return;
        }
    }
}

impl Rows {
    fn new(board: Arc<Board>, net: NetId, wake: Wake) -> Rows {
        let lane = beside::Lane::new(wake, move |asked, tell| {
            work(&board, asked, tell);
            None
        });
        let wish = Wish { net, ..Wish::default() };
        Rows { to: None, wish, lane, found: None, corners: Vec::new(), at: None, is_held: false }
    }

    pub fn is_due(&self) -> bool {
        !self.lane.waiting().is_empty()
    }

    /// Whether what is found counts more now than the rest of the board.
    pub fn is_focused(&self) -> bool {
        self.found.as_ref().is_some_and(|f| !f.row.changes.is_empty())
    }

    pub fn ghost(&self) -> Ghost<'_> {
        let head = self.found.as_ref().map(|f| &f.head);
        Ghost { head, pushed: None, hidden: &[], is_ok: true, is_on: head.is_some() }
    }

    fn ask(&mut self) {
        if let Some(to) = &self.to {
            self.lane.ask((to.clone(), self.wish.clone()));
        }
    }

    fn go(&mut self, to: Where) {
        (self.corners, self.is_held) = (Vec::new(), false);
        self.to = Some(to);
        self.ask();
    }

    /// The corners of the area that is pulled open.
    fn pulled(&self) -> Option<Vec<Pt>> {
        let (&[a], Some(b), true) = (&*self.corners, self.at, self.is_held) else { return None };
        (a.x != b.x && a.y != b.y).then(|| vec![a, pt(b.x, a.y), b, pt(a.x, b.y)])
    }
}

/// The nets that vias could be for: those with areas of copper, and the likeliest one first.
fn choices(board: &Board) -> Vec<NetId> {
    let likely = likely_net(board);
    let likely = board.nets.iter().position(|n| *n == likely && !n.is_empty()).map(|i| NetId(i as u32));
    let mut size: Vec<(NetId, i64)> = Vec::new();
    for z in board.zones.iter().filter(|z| z.keepout.is_none() && z.net != NetId::NONE) {
        let (w, h) = z.outline.first().map_or((0, 0), |o| o.bounds().size());
        match size.iter_mut().find(|s| s.0 == z.net) {
            Some(s) => s.1 += w * h / 1_000_000,
            None => size.push((z.net, w * h / 1_000_000)),
        }
    }
    size.sort_by_key(|s| std::cmp::Reverse(s.1));
    let mut all: Vec<NetId> = likely.into_iter().chain(size.into_iter().map(|s| s.0)).collect();
    let mut seen = std::collections::HashSet::new();
    all.retain(|n| seen.insert(*n));
    all.truncate(NETS);
    all
}

impl App {
    pub(crate) fn rows(&self) -> Option<&Rows> {
        self.drawing.as_ref()?.rows.as_ref()
    }

    fn rows_mut(&mut self) -> Option<&mut Rows> {
        self.drawing.as_mut()?.rows.as_mut()
    }

    /// Takes up the tool, for the selected tracks if there are some, or puts it away.
    pub(crate) fn take_rows(&mut self) {
        if self.rows().is_some() {
            self.drop_tool();
            return;
        }
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else { return };
        let Some(&net) = choices(&doc.board).first() else {
            return self.tell("Vias need a net, such as ground, and this board has none yet".to_owned(), false);
        };
        let chosen = doc.selection.iter().filter_map(|t| match *t {
            Target::Item(i) => match doc.item(i).source {
                Source::Track(i) => Some(Place::Track(i)),
                Source::Via(i) => Some(Place::Via(i)),
                _ => None,
            },
            _ => None,
        });
        let chosen: Vec<Place> = chosen.collect();
        let board = doc.board.clone();
        self.select(Vec::new());
        self.hover(None);
        self.drag = None;
        self.panels = true;
        let mut rows = Rows::new(board, net, self.wake.clone());
        if chosen.iter().any(|p| matches!(p, Place::Track(_))) {
            rows.go(Where::Tracks(chosen));
        }
        self.drawing = Some(Drawing::rowing(rows));
        self.changed.all();
    }

    /// The track or via at a place on the screen that a row could go along.
    fn wire_at(&self, p: Point) -> Option<(u32, NetId)> {
        let (doc, rows) = (self.doc.as_ref()?, self.rows()?);
        self.pick(p).into_iter().find_map(|t| match t {
            Target::Item(i) => match doc.item(i).source {
                Source::Track(n) => Some((i, doc.board.tracks[n as usize].net)),
                Source::Via(n) => Some((i, doc.board.vias[n as usize].net)),
                _ => None,
            },
            _ => None,
        }).filter(|(_, net)| *net != rows.wish.net)
    }

    pub(crate) fn row_point(&self, p: Point) -> Pt {
        let at = self.board_point(p);
        if self.ui.input.mods.alt {
            return at;
        }
        let step = self.snap_step();
        let round = |v: i32| crate::change::nearest(v as f64, step);
        pt(round(at.x), round(at.y))
    }

    pub(crate) fn row_to(&mut self, p: Point) {
        let at = self.row_point(p);
        let is_begun = self.rows().is_some_and(|r| !r.corners.is_empty());
        let under = self.wire_at(p).filter(|_| !is_begun);
        self.hover(under.map(|(i, _)| Target::Item(i)));
        if let Some(r) = self.rows_mut() {
            r.at = Some(at);
        }
    }

    pub(crate) fn row_down(&mut self, p: Point) {
        self.row_to(p);
        let under = self.wire_at(p);
        let Some(r) = self.rows_mut() else { return };
        let Some(at) = r.at else { return };
        match (&*r.corners, under) {
            ([], Some((_, net))) => {
                r.go(Where::Net(net));
                self.hover(None);
            }
            ([], None) => {
                (r.corners, r.is_held) = (vec![at], true);
                // Another row, so the one that was only shown goes.
                (r.to, r.found) = (None, None);
                self.changed.all();
            }
            (all, _) if all.last() == Some(&at) => self.end_line(),
            _ => r.corners.push(at),
        }
    }

    pub(crate) fn row_up(&mut self) {
        let Some(r) = self.rows_mut() else { return };
        if let Some(area) = r.pulled() {
            return r.go(Where::Area(area));
        }
        r.is_held = false;
        // Pulled along a level or upright line.
        if let (&[a], Some(b)) = (&*r.corners, r.at)
            && a != b
        {
            r.go(Where::Line(vec![a, b]));
        }
    }

    fn end_line(&mut self) {
        let Some(r) = self.rows_mut() else { return };
        let corners = std::mem::take(&mut r.corners);
        if corners.len() > 1 {
            r.go(Where::Line(corners));
        }
    }

    fn row_at_edge(&mut self) {
        if self.doc.as_ref().is_some_and(|d| board_edge(&d.board).is_empty()) {
            return self.tell("Draw the board's outline first, with O".to_owned(), false);
        }
        if let Some(r) = self.rows_mut() {
            r.go(Where::Edge);
        }
    }

    /// Gives `false` for keys that mean nothing here.
    pub(crate) fn row_key(&mut self, key: Key) -> bool {
        let Some(r) = self.rows_mut() else { return false };
        match key {
            Key::Escape if !r.corners.is_empty() => r.corners.clear(),
            Key::Escape => drop(self.drop_tool()),
            Key::Backspace | Key::Delete if !r.corners.is_empty() => drop(r.corners.pop()),
            Key::Enter if !r.corners.is_empty() => {
                r.corners.extend(r.at.filter(|at| r.corners.last() != Some(at)));
                self.end_line();
            }
            Key::Enter if r.to.is_some() => self.put_row(),
            Key::Enter => self.row_at_edge(),
            _ => return false,
        }
        true
    }

    /// Takes over what was found.
    pub(crate) fn hear_rows(&mut self) {
        let until = Instant::now() + WAIT;
        let mut heard = false;
        while let Some(r) = self.rows_mut() {
            match r.lane.hear(until) {
                Ok(News::Now(found, _)) => r.found = r.to.is_some().then_some(found),
                Ok(News::Done(..)) | Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => {
                    self.drop_tool();
                    self.tell("The search for places stopped unexpectedly".to_owned(), true);
                }
            }
            heard = true;
        }
        if heard {
            self.changed.all();
            self.pass(0.0);
        }
    }

    /// Puts what is shown on the board. The tool stays for the next row.
    fn put_row(&mut self) {
        let Some(r) = self.rows_mut() else { return };
        if r.is_due() {
            return self.tell("Still looking for places".to_owned(), false);
        }
        let Some(found) = r.found.take() else { return };
        let words = found.row.says();
        if found.row.changes.is_empty() {
            r.found = Some(found);
            return self.tell(words, false);
        }
        let wish = r.wish.clone();
        self.drop_tool();
        self.change("Row of vias", |e| {
            found.row.changes.apply(e)?;
            Ok(Some(Vec::new()))
        });
        self.take_rows();
        if let Some(r) = self.rows_mut() {
            r.wish = wish;
        }
        self.tell(words, false);
    }

    fn wish_row(&mut self, wish: Wish) {
        if let Some(r) = self.rows_mut() {
            r.wish = wish;
            r.ask();
        }
    }

    /// What the foot says about the tool.
    pub fn row_note(&self) -> String {
        let Some(r) = self.rows() else { return String::new() };
        match (&*r.corners, &r.found) {
            ([], None) => "Rows of vias   Click a track, or along a line. Pull an area open. Enter goes round the board",
            ([], Some(f)) if f.row.changes.is_empty() => "Click somewhere else   Esc puts the tool away",
            ([], Some(_)) => "Enter puts them on the board   Esc leaves it as it was",
            _ => "Click for a corner, double click ends",
        }
        .to_owned()
    }

    /// The line that is begun, or the area.
    pub(crate) fn row_mark(&mut self) {
        let Some(r) = self.rows() else { return };
        let k = self.ui.scale as f64;
        let on = |p: Pt| self.camera.to_screen([p.x as f64, p.y as f64]).map(|v| (v / k) as f32);
        let line: Vec<[f32; 2]> = match r.pulled() {
            Some(area) => area.iter().chain(area.first()).map(|p| on(*p)).collect(),
            None if r.corners.is_empty() => return,
            None => r.corners.iter().copied().chain(r.at).map(on).collect(),
        };
        let light = self.ui.light;
        for w in line.windows(2) {
            self.ui.line(w[0], w[1], 2.0, light);
        }
    }

    pub(crate) fn rows_panel(&mut self, area: Area) {
        let mut rest = area;
        let (Some(r), Some(doc)) = (self.drawing.as_ref().and_then(|d| d.rows.as_ref()), &self.doc) else {
            return;
        };
        let mut pressed = None;
        if self.ui.closable(rest.cut_top(theme::HEAD_ROW), LABEL, "", "no rows") {
            pressed = Some(Pressed::Close);
        }
        let title = rest.cut_top(theme::TOOL_TITLE).inset(theme::PADDING, 0.0);
        let name = match &r.to {
            None => "Where?".to_owned(),
            Some(Where::Net(net)) => format!("Beside {}", doc.net_shown(*net)),
            Some(Where::Tracks(_)) => "Beside the tracks".to_owned(),
            Some(Where::Line(_)) => "Along the line".to_owned(),
            Some(Where::Area(_)) => "All over the area".to_owned(),
            Some(Where::Edge) => "At the board's edge".to_owned(),
        };
        self.ui.text(title, Side::Left, &name, text(theme::TITLE, theme::TEXT).semibold());
        let (looks_only, unit) = (self.looks_only(), self.unit);
        self.ui.scrolled("rows of vias", rest, |ui, at| {
            let mut view = View { ui, doc, r, rest: Area { h: f32::MAX, ..at }, pressed: None };
            view.outcome(looks_only);
            view.choices(|v| unit.length(f64::from(v)));
            view.rest.cut_top(8.0);
            let bottom = view.rest.y - at.y;
            pressed = view.pressed.or(pressed.take());
            bottom
        });
        match pressed {
            None => {}
            Some(Pressed::Close) => drop(self.drop_tool()),
            Some(Pressed::Put) => self.put_row(),
            Some(Pressed::Edge) => self.row_at_edge(),
            Some(Pressed::Wish(wish)) => self.wish_row(wish),
        }
    }
}

/// What the panel shows, from top to bottom.
struct View<'a> {
    ui: &'a mut Ui,
    doc: &'a Document,
    r: &'a Rows,
    rest: Area,
    pressed: Option<Pressed>,
}

impl View<'_> {
    fn words(&mut self, words: &str, size: f32, color: theme::Color) {
        let place = Area { h: 400.0, ..self.rest.inset(theme::PADDING, 0.0) };
        let step = if size > theme::SMALL { 20.0 } else { 18.0 };
        let used = self.ui.paragraph(place, words, step, text(size, color));
        self.rest.cut_top(used + 6.0);
    }

    fn outcome(&mut self, looks_only: bool) {
        let Some(found) = self.r.found.as_ref().map(|f| &f.row) else {
            if self.r.to.is_none() {
                self.words(
                    "Click a track for a wall on both sides of it, which keeps its waves in. Click along a \
                     line, or pull an area open to fill it. They join the ground of all layers.",
                    theme::SMALL,
                    theme::QUIET,
                );
                let row = self.rest.cut_top(theme::BUTTON).inset(theme::PADDING, 0.0);
                if self.ui.side_button("vias at the edge", row, "All around the board's edge") {
                    self.pressed = Some(Pressed::Edge);
                }
                self.rest.cut_top(8.0);
            }
            return;
        };
        let is_empty = found.changes.is_empty();
        let color = if found.idle > 0 || is_empty { theme::WARNING } else { theme::TEXT };
        self.words(&format!("{}.", found.says()), theme::BODY, color);
        if !is_empty && !looks_only && !self.r.is_due() {
            let row = self.rest.cut_top(theme::BUTTON).inset(theme::PADDING, 0.0);
            if self.ui.main_button("Put them on the board", row) {
                self.pressed = Some(Pressed::Put);
            }
            self.rest.cut_top(8.0);
        }
        if !is_empty {
            let words = format!(
                "So close together they are a wall for waves up to about {:.1} GHz.",
                found.good_to()
            );
            self.words(&words, theme::SMALL, theme::QUIET);
        }
    }

    fn choices(&mut self, say: impl Fn(Nm) -> String) {
        let wish = &self.r.wish;
        let mut new = wish.clone();
        if let Some(found) = self.r.found.as_ref().map(|f| &f.row) {
            if let Some(to) = self.size("Apart", wish.apart.is_some(), &say(found.apart)) {
                new.apart = to.and_then(|up| step(&APART, found.apart, up).or(wish.apart));
            }
            if matches!(self.r.to, Some(Where::Net(_) | Where::Tracks(_) | Where::Edge)) {
                let shown = wish.gap.map_or("Auto".to_owned(), &say);
                if let Some(to) = self.size("Gap", wish.gap.is_some(), &shown) {
                    let now = wish.gap.unwrap_or(300_000);
                    new.gap = to.and_then(|up| step(&GAP, now, up).or(wish.gap));
                }
            }
            let bare = say(found.size.0);
            let bare = bare.split(' ').next().unwrap_or("");
            let value = format!("{bare} / {}", say(found.size.1));
            if let Some(to) = self.size("Via", wish.size.is_some(), &value) {
                new.size = to.and_then(|up| step(&VIAS, found.size, up).or(wish.size));
            }
        }
        let nets = choices(&self.doc.board);
        if nets.len() > 1 {
            let row = self.rest.cut_top(26.0).inset(theme::PADDING, 0.0);
            let row = Area { y: row.y + 3.0, ..row };
            self.ui.text(row, Side::Left, "They are on", text(theme::SMALL, theme::QUIET));
            for net in nets {
                let row = self.rest.cut_top(theme::ROW).inset(theme::PADDING, 0.0);
                let name = self.doc.net_shown(net);
                if self.ui.check(&format!("vias on {name}"), row, &name, wish.net == net) {
                    new.net = net;
                }
            }
        }
        if new != *wish {
            self.pressed = Some(Pressed::Wish(new));
        }
    }

    fn size(&mut self, label: &str, is_chosen: bool, value: &str) -> Option<Option<bool>> {
        let row = self.rest.cut_top(theme::BUTTON).inset(theme::PADDING, 1.0);
        crate::fanout::size_row(self.ui, row, label, is_chosen, value)
    }
}

/// For those who test it.
impl App {
    /// The vias that are shown and not on the board yet.
    pub fn rows_shown(&self) -> Option<&Rowed> {
        self.rows()?.found.as_ref().map(|f| &f.row)
    }
}
