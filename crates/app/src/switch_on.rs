//! "First switch-on": the real board lies on the table. Step by step the panel says what to look at and where to
//! measure, marks both tips of the meter on the board, takes what was read, and says what is probably broken.

use crate::app::{App, Command};
use crate::document::{Document, Target};
use crate::icons::Icon;
use crate::input::Key;
use crate::line::Line;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, id, text};
use ecad_bench::{Act, First, Tips, Verdict, three};
use ecad_board::{Board, Layer, NetId};
use ecad_geom::{Pt, Rect};
use ecad_roles::PadRef;
use ecad_schematic::Design;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};

/// Between lines, and around what belongs together.
const STEP: f32 = 18.0;
const GAP: f32 = 8.0;
/// The field for what the meter shows.
const FIELD: f32 = 96.0;
/// What is shown around the tips, in nanometres.
const NEAR: i32 = 10_000_000;
/// Suspects that are shown.
const FEW: usize = 5;
/// The colours of the two leads of every meter.
const RED: Color = Color::hex(0xE5484D);
const BLACK: Color = Color::hex(0x101214);

/// Where one is.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Page {
    /// What to know before.
    #[default]
    Cautions,
    /// By its place in [`First::steps`].
    Step(usize),
    /// A net that tells suspects apart, and the step that it is for.
    Between(NetId, usize),
}

/// How a step went.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Went {
    Well,
    Badly,
}

#[derive(Default)]
pub struct SwitchOn {
    pub open: bool,
    first: Option<First>,
    trouble: Option<String>,
    seen: Weak<Board>,
    running: Option<Receiver<Result<First, String>>>,
    page: Page,
    went: Vec<Option<Went>>,
    /// What the meter showed, by the names of the nets.
    read: Vec<(String, f64)>,
    typing: Option<Line>,
    /// The page that the view was moved to.
    shown: Option<Page>,
}

enum Pressed {
    Close,
    Part(u32),
}

impl SwitchOn {
    pub fn first(&self) -> Option<&First> {
        self.first.as_ref()
    }

    pub fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    pub(crate) fn is_typing(&self) -> bool {
        self.open && self.typing.is_some()
    }

    /// The step that is shown.
    pub fn now(&self) -> Option<&ecad_bench::Step> {
        match self.page {
            Page::Cautions => None,
            Page::Step(i) | Page::Between(_, i) => self.first.as_ref()?.steps.get(i),
        }
    }

    /// What was read at a net.
    pub fn read_at(&self, net: &str) -> Option<f64> {
        self.read.iter().find(|r| r.0 == net).map(|r| r.1)
    }

    /// The net that is measured now.
    pub fn measures(&self) -> Option<NetId> {
        match self.page {
            Page::Cautions => None,
            Page::Step(i) => self.first.as_ref()?.steps.get(i)?.net,
            Page::Between(net, _) => Some(net),
        }
    }

    /// Where the tips of the meter go now.
    pub fn tips(&self) -> Option<Tips> {
        let first = self.first.as_ref()?;
        match self.page {
            Page::Cautions => None,
            Page::Step(i) => first.steps.get(i)?.tips,
            Page::Between(net, _) => first.tips.get(&net).copied(),
        }
    }

    fn leads(&self) -> [&'static str; 2] {
        let step = match self.page {
            Page::Step(i) => self.first.as_ref().and_then(|f| f.steps.get(i)),
            _ => None,
        };
        leads(step.map_or(Act::Volts, |s| s.act))
    }

    /// What readings tell so far.
    pub fn verdict(&self, doc: &Document) -> Verdict {
        let read: Vec<(NetId, f64)> = self.read.iter().filter_map(|r| Some((doc.net_named(&r.0)?, r.1))).collect();
        self.first.as_ref().map(|f| f.judge(&read)).unwrap_or_default()
    }

    fn take(&mut self, answer: Result<First, String>) {
        match answer {
            Ok(first) => {
                // A change of the board may have other steps.
                if self.first.as_ref().is_none_or(|f| f.steps.len() != first.steps.len()) {
                    self.went = vec![None; first.steps.len()];
                    self.page = Page::Cautions;
                }
                (self.first, self.trouble) = (Some(first), None);
            }
            Err(trouble) => (self.first, self.trouble) = (None, Some(trouble)),
        }
        self.shown = None;
    }

    fn go(&mut self, page: Page, first: &First) {
        self.page = page;
        self.typing = None;
        let measures = match page {
            Page::Step(i) => first.steps.get(i).is_some_and(|s| s.act == Act::Volts),
            Page::Between(..) => true,
            Page::Cautions => false,
        };
        if measures {
            self.typing = Some(Line::new(String::new()));
        }
    }

    /// Takes what was typed as what the meter shows.
    fn settle(&mut self, doc: &Document) {
        let Some(line) = &self.typing else { return };
        let words = line.text().trim().replace(',', ".").to_lowercase();
        let (bare, times) = match words.strip_suffix("mv") {
            Some(bare) => (bare.trim_end().to_owned(), 1e-3),
            None => (words.trim_end_matches('v').trim_end().to_owned(), 1.0),
        };
        let (Ok(volts), Some(net)) = (bare.parse::<f64>(), self.measures()) else { return };
        let name = doc.net_name(net).to_owned();
        self.read.retain(|r| r.0 != name);
        self.read.push((name, volts * times));
        self.typing = None;
        if let (Page::Step(i), Some(first)) = (self.page, &self.first) {
            let is_right = first.cases.is_right(net, volts * times);
            self.went[i] = Some(if is_right { Went::Well } else { Went::Badly });
        }
    }

    fn hear(&mut self, ui: &mut Ui, doc: &Document) {
        if self.typing.is_none() || ui.blocked {
            return;
        }
        let typed = std::mem::take(&mut ui.input.text);
        if let Some(line) = self.typing.as_mut().filter(|_| !typed.is_empty()) {
            line.insert(&typed);
        }
        for key in std::mem::take(&mut ui.input.keys) {
            match (key, &mut self.typing) {
                (Key::Escape, _) => self.typing = None,
                (Key::Enter | Key::Tab, _) => self.settle(doc),
                (key, Some(line)) => {
                    line.key(key, ui.input.mods);
                }
                _ => {}
            }
        }
    }
}

impl App {
    pub(crate) fn switch_on_or_not(&mut self) {
        let was_whole = self.sees_all();
        self.switch_on.open = !self.switch_on.open;
        self.switch_on.typing = None;
        self.switch_on.shown = None;
        if self.switch_on.open {
            self.close_beside(Command::FirstOn);
        }
        if was_whole && !self.sees_all() {
            self.run(Command::Fit);
        }
    }

    pub(crate) fn shows_switch_on(&self) -> bool {
        self.switch_on.open && !self.is_at_start() && self.doc.is_some() && !self.on_schematic()
    }

    pub(crate) fn forget_switch_on(&mut self) {
        self.switch_on = SwitchOn { open: self.switch_on.open, ..SwitchOn::default() };
    }

    /// Works the steps out in the background if the board has changed.
    pub(crate) fn look_at_switch_on(&mut self) {
        if !self.shows_switch_on() {
            return;
        }
        match self.switch_on.running.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return,
            Some(Err(TryRecvError::Disconnected)) => {
                self.switch_on.running = None;
                self.switch_on.take(Err("the simulation stopped because of a fault in this program".to_owned()));
            }
            Some(Ok(answer)) => {
                self.switch_on.running = None;
                self.switch_on.take(answer);
            }
            None => {}
        }
        let Some(doc) = &self.doc else { return };
        let is_same = std::ptr::eq(self.switch_on.seen.as_ptr(), Arc::as_ptr(&doc.board));
        if is_same || self.moving.is_some() || self.copper_is_coming() || self.auto.is_busy() {
            return;
        }
        let settings = self.power.settings(doc);
        let design: Option<Design> = self.halves().find_map(|d| Some(d.pages.as_ref()?.design.clone()));
        let board = doc.board.clone();
        let (send, running) = channel();
        let wake = self.wake.clone();
        self.switch_on.seen = Arc::downgrade(&board);
        self.switch_on.running = Some(running);
        self.compute.pool.spawn(move || {
            let own = Board::clone(&board);
            drop(board);
            if send.send(First::of(own, design.as_ref(), &settings)).is_ok() {
                wake();
            }
        });
    }

    /// Where a pad is, and whether on the back.
    fn place_of(&self, r: PadRef) -> Option<(Pt, bool)> {
        let part = self.doc.as_ref()?.board.footprints.get(r.part as usize)?;
        let pad = part.pads.get(r.pad as usize)?;
        // Through a hole one gets at it from both sides.
        let is_through = pad.drill.is_some();
        let is_back = if is_through { self.camera.flipped() } else { part.side == Layer::B_CU };
        Some((pad.position, is_back))
    }

    /// Brings the place where one measures into view, from the side where it is.
    fn go_to_tips(&mut self) {
        if self.switch_on.shown == Some(self.switch_on.page) || self.in_space() {
            return;
        }
        self.switch_on.shown = Some(self.switch_on.page);
        let Some(tips) = self.switch_on.tips() else { return };
        let (Some((red, is_back)), Some((black, _))) = (self.place_of(tips.red), self.place_of(tips.black)) else { return };
        if is_back != self.camera.flipped() {
            self.camera.flip();
        }
        let place = Rect::of([red, black]).grown(NEAR);
        self.camera.fly(place, self.insets(), f64::MAX);
    }

    /// Marks where the two tips of the meter go.
    pub(crate) fn mark_tips(&mut self) {
        if !self.shows_switch_on() || self.in_space() {
            return;
        }
        let Some(tips) = self.switch_on.tips() else { return };
        let k = self.ui.scale;
        // The names stand on the outer sides, so that they never cover each other or the other tip.
        let across = match (self.place_of(tips.red), self.place_of(tips.black)) {
            (Some((red, _)), Some((black, _))) => {
                let [a, b] = [red, black].map(|p| self.camera.to_screen([f64::from(p.x), f64::from(p.y)])[0]);
                a - b
            }
            _ => 0.0,
        };
        let [plus, minus] = self.switch_on.leads();
        for (r, words, color) in [(tips.black, minus, BLACK), (tips.red, plus, RED)] {
            let Some((at, is_back)) = self.place_of(r) else { continue };
            let [x, y] = self.camera.to_screen([f64::from(at.x), f64::from(at.y)]).map(|v| v as f32 / k);
            for (r, color) in [(11.0, theme::TEXT), (9.5, color), (4.0, theme::TEXT)] {
                self.ui.fill(Area::new(x - r, y - r, 2.0 * r, 2.0 * r), r, color);
            }
            let words = if is_back == self.camera.flipped() { words.to_owned() } else { format!("{words}, other side") };
            let style = text(theme::SMALL, theme::TEXT).medium();
            let w = self.ui.width(&words, style) + 12.0;
            let is_right = if color == RED { across >= 0.0 } else { across < 0.0 };
            let label = Area::new(if is_right { x + 15.0 } else { x - 15.0 - w }, y - 10.0, w, 20.0);
            self.ui.fill(label, theme::SMALL_RADIUS, theme::PANEL);
            self.ui.text(label, Side::Center, &words, style);
        }
    }

    pub(crate) fn show_switch_on(&mut self, area: Area) {
        if area.w <= 0.0 || !self.shows_switch_on() {
            return;
        }
        self.dock(area);
        let mut own = std::mem::take(&mut self.switch_on);
        let pressed = self.doc.as_ref().and_then(|doc| own.show(&mut self.ui, area, doc));
        self.switch_on = own;
        match pressed {
            Some(Pressed::Close) => self.switch_on_or_not(),
            Some(Pressed::Part(part)) => self.go_to_warm(Target::Part(part)),
            None => {}
        }
        self.go_to_tips();
    }
}

/// What goes to the two places that are marked: the tips of the meter, or the supply.
fn leads(act: Act) -> [&'static str; 2] {
    if act == Act::Feed { ["Plus", "Minus"] } else { ["Red tip", "Black tip"] }
}

/// `3.3`, with a unit that a person reads on the meter.
fn between((low, high): (f64, f64), unit: &str) -> String {
    match high.is_finite() {
        true => format!("{} to {} {unit}", three(low), three(high)),
        false => format!("More than {} {unit}", three(low)),
    }
}

fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect()
}

impl SwitchOn {
    fn show(&mut self, ui: &mut Ui, area: Area, doc: &Document) -> Option<Pressed> {
        let mut pressed = None;
        let mut rest = area;
        let note = match (&self.first, self.page) {
            (Some(f), Page::Step(i) | Page::Between(_, i)) => format!("{} of {}", i + 1, f.steps.len()),
            _ => String::new(),
        };
        if ui.closable(rest.cut_top(theme::HEAD_ROW), "First switch-on", &note, "close first switch-on") {
            pressed = Some(Pressed::Close);
        }
        self.hear(ui, doc);
        let first = self.first.take();
        ui.scrolled("first switch-on", rest, |ui, at| {
            let inner = at.inset(14.0, 0.0);
            let mut y = at.y + GAP;
            let small = text(theme::SMALL, theme::QUIET);
            let Some(first) = &first else {
                let words = match &self.trouble {
                    Some(trouble) => format!("{}.", capital(trouble.trim_end_matches('.'))),
                    None => "Working out what to measure, and what each broken part would do. Large boards take up to a minute.".to_owned(),
                };
                y += ui.paragraph(Area::new(inner.x, y, inner.w, 1e4), &words, STEP, small);
                return y - at.y;
            };
            match self.page {
                Page::Cautions => self.cautions(ui, inner, &mut y, first),
                Page::Step(i) => self.step(ui, inner, &mut y, doc, first, i, &mut pressed),
                Page::Between(net, i) => self.between(ui, inner, &mut y, doc, first, net, i, &mut pressed),
            }
            self.list(ui, at, &mut y, first);
            y - at.y
        });
        self.first = first;
        pressed
    }

    fn cautions(&mut self, ui: &mut Ui, at: Area, y: &mut f32, first: &First) {
        let body = text(theme::BODY, theme::TEXT);
        let words = "Your real board is here. Go through this once before you use it: it takes some minutes, a meter, and best a supply that limits its current.";
        *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), words, STEP, body) + GAP;
        for caution in &first.cautions {
            ui.text(Area::new(at.x, *y, 14.0, STEP), Side::Left, "!", text(theme::BODY, theme::WARNING).medium());
            *y += ui.paragraph(Area::new(at.x + 14.0, *y, at.w - 14.0, 1e4), caution, STEP, body) + GAP;
        }
        if ui.main_button("Begin", Area::new(at.x, *y, 90.0, theme::BUTTON)) {
            self.go(Page::Step(0), first);
        }
        *y += theme::BUTTON + GAP;
    }

    /// Where the tips go, in words.
    fn places(ui: &mut Ui, at: Area, y: &mut f32, doc: &Document, tips: &Tips, [plus, minus]: [&str; 2]) {
        for (r, words, color) in [(tips.red, plus, RED), (tips.black, minus, BLACK)] {
            let Some(part) = doc.board.footprints.get(r.part as usize) else { continue };
            let Some(pad) = part.pads.get(r.pad as usize) else { continue };
            let row = Area::new(at.x, *y, at.w, STEP);
            ui.frame(Area::new(row.x, row.y + 4.0, 10.0, 10.0), 5.0, color, theme::CONTROL);
            let side = if part.side == Layer::B_CU { ", on the back" } else { "" };
            let words = format!("{words} on {} pin {}{side}", part.reference(), pad.number);
            ui.text(Area { x: row.x + 16.0, w: row.w - 16.0, ..row }, Side::Left, &words, text(theme::BODY, theme::TEXT));
            *y += STEP;
        }
        *y += GAP;
    }

    /// The field for what the meter shows. Gives what was read before, if it isn't being typed.
    fn field(&mut self, ui: &mut Ui, at: Area, y: &mut f32, doc: &Document, net: NetId) -> Option<f64> {
        let body = text(theme::BODY, theme::TEXT);
        let name = doc.net_name(net);
        let read = self.read.iter().find(|r| r.0 == name).map(|r| r.1);
        let mut row = Area::new(at.x, *y, at.w, theme::BUTTON);
        *y += theme::BUTTON + GAP;
        let field = row.cut_right(FIELD);
        ui.text(row, Side::Left, "Your meter shows", body);
        let r = ui.sense(id("meter shows"), field);
        let is_now = self.typing.is_some();
        ui.frame(field, theme::SMALL_RADIUS, theme::FIELD, if is_now { ui.light } else { theme::CONTROL });
        let mut inside = field.inset(8.0, 0.0);
        ui.text(inside.cut_right(12.0), Side::Right, "V", text(theme::BODY, theme::QUIET));
        match &mut self.typing {
            Some(line) => ui.typed(id("meter typed"), inside, line, 20.0, body),
            None => {
                let words = read.map_or(String::new(), three);
                ui.text(inside, Side::Right, &words, body);
                if r.clicked {
                    self.typing = Some(Line::new(words));
                }
            }
        }
        read.filter(|_| self.typing.is_none())
    }

    /// The buttons that lead on.
    fn onward(&mut self, ui: &mut Ui, at: Area, y: &mut f32, first: &First, i: usize, is_well: bool) {
        let mut row = Area::new(at.x, *y, at.w, theme::BUTTON);
        *y += theme::BUTTON + GAP;
        let is_last = i + 1 >= first.steps.len();
        let words = match (is_well, is_last) {
            (_, true) => "Finish",
            (true, false) => "Next step",
            (false, false) => "Repaired, go on",
        };
        let w = ui.width(words, text(theme::BODY, theme::TEXT).medium()) + 28.0;
        if ui.main_button(words, row.cut_left(w)) {
            self.went[i] = Some(Went::Well);
            self.go(if is_last { Page::Cautions } else { Page::Step(i + 1) }, first);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step(&mut self, ui: &mut Ui, at: Area, y: &mut f32, doc: &Document, first: &First, i: usize, pressed: &mut Option<Pressed>) {
        let Some(step) = first.steps.get(i) else { return };
        let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
        *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), &step.title, 21.0, text(theme::TITLE, theme::TEXT).medium()) + 4.0;
        *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), &step.text, STEP, body) + GAP;
        if let Some(tips) = &step.tips {
            SwitchOn::places(ui, at, y, doc, tips, leads(step.act));
        }
        if let Some(range) = step.range {
            let mut row = Area::new(at.x, *y, at.w, STEP);
            *y += STEP + GAP;
            let words = between(range, if step.act == Act::Ohms { "Ω" } else { "V" });
            let w = ui.width(&words, body.medium()) + 4.0;
            ui.text(row.cut_right(w), Side::Right, &words, body.medium());
            ui.text(row, Side::Left, "Should be", body);
        }
        if let (Act::Volts, Some(net)) = (step.act, step.net) {
            let Some(read) = self.field(ui, at, y, doc, net) else {
                let words = "Type what you read and press Enter.";
                *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), words, STEP, small) + GAP;
                return;
            };
            if first.cases.is_right(net, read) {
                self.fine(ui, at, y);
                self.onward(ui, at, y, first, i, true);
            } else {
                self.suspects(ui, at, y, doc, first, i, pressed);
                self.onward(ui, at, y, first, i, false);
            }
            return;
        }
        if self.went[i] == Some(Went::Badly) {
            for words in &step.wrong {
                *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), &format!("{}.", words.trim_end_matches('.')), STEP, body) + 4.0;
            }
            *y += GAP - 4.0;
            return self.onward(ui, at, y, first, i, false);
        }
        let (good, bad) = match step.act {
            Act::Ohms => ("It does", "It shows less"),
            Act::Feed => ("It has power", "It goes to its limit"),
            Act::Warm => ("Nothing gets hot", "Something gets hot"),
            _ => ("All is right", "Something is wrong"),
        };
        let mut row = Area::new(at.x, *y, at.w, theme::BUTTON);
        *y += theme::BUTTON + GAP;
        let w = |ui: &mut Ui, words: &str| ui.width(words, text(theme::BODY, theme::TEXT).medium()) + 28.0;
        let wide = w(ui, good);
        if ui.main_button(good, row.cut_left(wide)) {
            self.went[i] = Some(Went::Well);
            let is_last = i + 1 >= first.steps.len();
            self.go(if is_last { Page::Cautions } else { Page::Step(i + 1) }, first);
        }
        row.cut_left(8.0);
        let wide = w(ui, bad).min(row.w);
        if ui.side_button("step went badly", row.cut_left(wide), bad) {
            self.went[i] = Some(Went::Badly);
        }
    }

    fn fine(&self, ui: &mut Ui, at: Area, y: &mut f32) {
        let row = Area::new(at.x, *y, at.w, STEP);
        ui.icon(Area { w: 16.0, ..row }, Icon::Check, 14.0, theme::TEXT);
        ui.text(Area { x: row.x + 20.0, w: row.w - 20.0, ..row }, Side::Left, "As it should be", text(theme::BODY, theme::TEXT).medium());
        *y += STEP + GAP;
    }

    /// What is probably broken, and where to measure next.
    #[allow(clippy::too_many_arguments)]
    fn suspects(&mut self, ui: &mut Ui, at: Area, y: &mut f32, doc: &Document, first: &First, i: usize, pressed: &mut Option<Pressed>) {
        let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
        let read: Vec<(NetId, f64)> = self.read.iter().filter_map(|r| Some((doc.net_named(&r.0)?, r.1))).collect();
        let verdict = first.judge(&read);
        ui.text(Area::new(at.x, *y, at.w, STEP), Side::Left, "Not as it should be", text(theme::BODY, theme::ERROR).medium());
        *y += STEP + 4.0;
        if verdict.suspects.is_empty() {
            let words = first.otherwise(&read);
            *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), &words, STEP, body) + GAP;
            return;
        }
        *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), "Switch off. Probably one of these, the likeliest first:", STEP, small) + 4.0;
        for (n, s) in verdict.suspects.iter().take(FEW).enumerate() {
            let case = &first.cases.all[s.case];
            let words = format!("{}. {}.", n + 1, capital(&case.says));
            let h = ui.wrapped(&words, at.w, 8, body).len() as f32 * STEP + 4.0;
            let place = Area::new(at.x, *y, at.w, h);
            let r = ui.sense(id(("suspect", n)), place);
            if r.hovered {
                ui.fill(Area { x: at.x - 14.0, w: at.w + 28.0, ..place }, 0.0, theme::HOVER);
            }
            ui.paragraph(place.inset(0.0, 2.0), &words, STEP, body);
            if let Some(part) = case.fault.part().filter(|_| r.clicked) {
                *pressed = Some(Pressed::Part(part));
            }
            *y += h;
        }
        if verdict.suspects.len() > FEW {
            ui.text(Area::new(at.x, *y, at.w, STEP), Side::Left, &format!("{} more would fit too", verdict.suspects.len() - FEW), small);
            *y += STEP;
        }
        *y += GAP;
        if let Some(next) = verdict.next {
            let words = format!("Measure {} next", doc.net_shown(next));
            let w = (ui.width(&words, body.medium()) + 28.0).min(at.w);
            if ui.side_button("measure next", Area::new(at.x, *y, w, theme::BUTTON), &words) {
                self.go(Page::Between(next, i), first);
            }
            *y += theme::BUTTON + 4.0;
            *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), "That tells them apart.", STEP, small) + GAP;
        }
    }

    /// One more place to measure, which tells what is broken.
    #[allow(clippy::too_many_arguments)]
    fn between(&mut self, ui: &mut Ui, at: Area, y: &mut f32, doc: &Document, first: &First, net: NetId, i: usize, pressed: &mut Option<Pressed>) {
        let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
        let title = format!("Measure {}", doc.net_shown(net));
        *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), &title, 21.0, text(theme::TITLE, theme::TEXT).medium()) + 4.0;
        let words = "Switch on again, with little current, and measure here. The meter stays on direct volts.";
        *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), words, STEP, body) + GAP;
        if let Some(tips) = first.tips.get(&net) {
            SwitchOn::places(ui, at, y, doc, tips, leads(Act::Volts));
        }
        let mut row = Area::new(at.x, *y, at.w, STEP);
        *y += STEP + GAP;
        let words = between(first.cases.range(net), "V");
        let w = ui.width(&words, body.medium()) + 4.0;
        ui.text(row.cut_right(w), Side::Right, &words, body.medium());
        ui.text(row, Side::Left, "On a good board", body);
        if self.field(ui, at, y, doc, net).is_none() {
            *y += ui.paragraph(Area::new(at.x, *y, at.w, 1e4), "Type what you read and press Enter.", STEP, small) + GAP;
            return;
        }
        self.suspects(ui, at, y, doc, first, i, pressed);
        self.onward(ui, at, y, first, i, false);
    }

    /// All steps, with how they went.
    fn list(&mut self, ui: &mut Ui, at: Area, y: &mut f32, first: &First) {
        *y += GAP;
        ui.fill(Area::new(at.x, *y, at.w, 1.0), 0.0, theme::PANEL_EDGE);
        *y += GAP;
        let now = match self.page {
            Page::Step(i) | Page::Between(_, i) => Some(i),
            Page::Cautions => None,
        };
        for (i, step) in first.steps.iter().enumerate() {
            let (mut inner, clicked) = crate::power::row(ui, at, y, theme::ROW, ("switch-on step", i));
            let sign = inner.cut_left(18.0);
            match self.went[i] {
                Some(Went::Well) => ui.icon(Area { w: 14.0, ..sign }, Icon::Check, 13.0, theme::QUIET),
                Some(Went::Badly) => {
                    ui.text(sign, Side::Left, "!", text(theme::BODY, theme::ERROR).medium());
                }
                None => {}
            };
            let style = text(theme::BODY, if now == Some(i) { theme::TEXT } else { theme::QUIET });
            ui.text(inner, Side::Left, &step.title, if now == Some(i) { style.medium() } else { style });
            if clicked {
                self.go(Page::Step(i), first);
            }
        }
        if first.is_stopped {
            let words = "This help ends here, as the rest is work on the mains. Leave that to somebody who is trained.";
            *y += GAP + ui.paragraph(Area::new(at.x + 14.0, *y + GAP, at.w - 28.0, 1e4), words, STEP, text(theme::SMALL, theme::WARNING));
        }
        *y += GAP;
    }
}
