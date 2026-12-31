//! What a board does when it is powered up: how warm it gets, drawn on the board itself, and a
//! list of what needs a look, the warmest parts and the supplies. It follows each change.

use crate::app::{App, Command};
use crate::course;
use crate::document::{Document, Target};
use crate::hum::{self, Asked};
use crate::icons::Icon;
use crate::input::Key;
use crate::line::Line;
use crate::plot::{seconds, volts};
use crate::settings::Setting;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, id, text};
use ecad_bench::{Change, Course, During, Fed, Hot, Note, Rail, Report, Settings, Spread, Story, Strain, amps, three};
use ecad_board::{Board, Layer, NetId};
use ecad_geom::{Pt, pt};
use ecad_project::Picture;
use ecad_render::{Only, Paint};
use ecad_scene::{Ink, Item, Scene, Sheet, Source, Surface, Tile};
use ecad_schematic::Design;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};

/// What the map is drawn on.
const MAP: Surface = Surface::Ink(Ink::Picture, None);
/// Between lines of a note, and around it.
const STEP: f32 = 19.0;
const GAP: f32 = 7.0;
/// Rows of each list, as long as nobody asks for more.
const FEW: usize = 6;
/// From this share of its limit on, a part is in the list.
const HALF: f64 = 0.5;
/// Lines of a note that is not picked.
const SHORT: usize = 2;
/// What is shown around a part that is gone to, in nanometres.
const NEAR: i32 = 12_000_000;
/// The value of a condition, and its field.
const FIELD: f32 = 84.0;
/// Of the scale, in points.
const PIECES: usize = 64;
/// How much of the copper and of the print is seen on the map.
const COPPER: f32 = 0.14;
const PRINT: f32 = 0.6;

/// Something that one can know better than the program.
#[derive(Clone, PartialEq, Debug)]
enum Spot {
    /// The voltage of a net that brings power, by its name.
    Volts(String),
    Around,
    Wind,
    /// How much the current of a part changes at once, by its name.
    Step(String),
    /// By how many percent a supply may shake.
    Allowed,
}

/// What the person said about where the board is used.
#[derive(Clone, PartialEq, Debug)]
struct Conditions {
    volts: Vec<(String, f64)>,
    around: f64,
    wind: f64,
    steps: Vec<(String, f64)>,
    allowed: f64,
}

impl Default for Conditions {
    fn default() -> Conditions {
        let usual = Settings::default();
        Conditions {
            volts: Vec::new(),
            around: usual.around,
            wind: usual.wind,
            steps: Vec::new(),
            allowed: usual.allowed,
        }
    }
}

/// Parts of the list that can be opened.
#[derive(Clone, Copy, PartialEq, Debug)]
enum List {
    Notes,
    Hot,
    Strains,
    Choices,
    Spreads,
    Rails,
    Guessed,
}

#[derive(Default)]
pub struct Power {
    pub open: bool,
    /// Of the board that is shown, or of the one before the last change.
    report: Option<Report>,
    /// Why there is none.
    trouble: Option<String>,
    /// The front and the back, ready to be drawn.
    scenes: Option<[Scene; 2]>,
    /// The side that is on the graphics card. True for the back.
    drawn: Option<bool>,
    /// The state of the board that was looked at last.
    seen: Weak<Board>,
    running: Option<Receiver<Result<Report, String>>>,
    /// Whether the board has changed, but its copper or a move isn't finished yet.
    waits: bool,
    conditions: Conditions,
    /// The project that they belong to.
    project: PathBuf,
    typing: Option<(Spot, Line)>,
    /// Where the voltages of supplies can be typed, in pixels.
    places: Vec<(String, [f64; 2])>,
    /// Where a click shows a supply over time.
    rails: Vec<(String, [f64; 2])>,
    /// The note that is shown whole.
    picked: Option<usize>,
    /// The supply that is shown over time, by its name. None at first: then it is the largest.
    watched: Option<String>,
    whole: Vec<List>,
}

/// What a click in the list asks for.
enum Goal {
    /// Other values for capacitors.
    Values(Vec<Change>),
    Part(u32),
    Net(NetId),
}

impl From<Asked> for Goal {
    fn from(asked: Asked) -> Goal {
        match asked {
            Asked::Part(part) => Goal::Part(part),
            Asked::Values(all) => Goal::Values(all),
        }
    }
}

impl Power {
    pub fn report(&self) -> Option<&Report> {
        self.report.as_ref()
    }

    pub fn trouble(&self) -> Option<&str> {
        self.trouble.as_deref()
    }

    /// Whether the answer for the board that is shown is still to come.
    pub fn is_busy(&self) -> bool {
        self.running.is_some() || self.waits
    }

    /// The name of the supply that is shown over time.
    pub fn watched(&self, doc: &Document) -> Option<String> {
        let largest = || {
            let rail = self.report.as_ref()?.rails.first()?;
            doc.board.nets.get(rail.net.0 as usize).cloned()
        };
        self.watched.clone().or_else(largest)
    }

    /// Where a click changes the voltage of a net that brings power, in pixels.
    pub fn place_of_volts(&self, net: &str) -> Option<[f64; 2]> {
        self.places.iter().find(|p| p.0 == net).map(|p| p.1)
    }

    /// Where a click shows a supply over time, in pixels.
    pub fn place_of_supply(&self, net: &str) -> Option<[f64; 2]> {
        self.rails.iter().find(|p| p.0 == net).map(|p| p.1)
    }

    /// What the person said about how the board is used.
    pub(crate) fn settings(&self, doc: &Document) -> Settings {
        let now = &self.conditions;
        let known = now.volts.iter().filter_map(|(net, v)| Some((doc.net_named(net)?, *v)));
        let volts = known.collect();
        let part = |name: &str| doc.board.footprints.iter().position(|f| f.reference() == name);
        let steps = now.steps.iter().filter_map(|(name, amps)| Some((part(name)? as u32, *amps)));
        let steps = steps.collect();
        let allowed = now.allowed;
        Settings { around: now.around, wind: now.wind, volts, steps, allowed, ..Settings::default() }
    }

    pub(crate) fn is_typing(&self) -> bool {
        self.open && self.typing.is_some()
    }

    fn settle(&mut self) {
        let Some((spot, line)) = self.typing.take() else { return };
        let words = line.text().trim().replace(',', ".");
        let bare = words.trim_end_matches(|c: char| !c.is_ascii_digit());
        let before = self.conditions.clone();
        // Amperes, unless it says something else.
        let unit = match words.trim_end_matches(['A', 'a']).chars().last() {
            Some('m') => 1e-3,
            Some('u' | 'µ' | 'μ') => 1e-6,
            _ => 1.0,
        };
        let now = &mut self.conditions;
        match (spot, bare.parse::<f64>()) {
            (Spot::Volts(net), value) => {
                now.volts.retain(|v| v.0 != net);
                // An empty field goes back to what the program thinks.
                now.volts.extend(value.ok().map(|v| (net, v)));
            }
            (Spot::Around, Ok(celsius)) => now.around = celsius.clamp(-60.0, 200.0),
            (Spot::Wind, Ok(speed)) => now.wind = speed.clamp(0.0, 50.0),
            (Spot::Wind, Err(_)) => now.wind = 0.0,
            (Spot::Step(part), value) => {
                now.steps.retain(|s| s.0 != part);
                now.steps.extend(value.ok().filter(|v| *v > 0.0).map(|v| (part, v * unit)));
            }
            (Spot::Allowed, Ok(percent)) if percent > 0.0 => now.allowed = percent.min(50.0) / 100.0,
            (Spot::Allowed, _) => now.allowed = Settings::default().allowed,
            (Spot::Around, Err(_)) => {}
        }
        if self.conditions != before {
            self.seen = Weak::new();
        }
    }

    fn take(&mut self, answer: Result<Report, String>) {
        match answer {
            Ok(mut report) => {
                self.scenes = Some(report.maps.each_mut().map(|map| {
                    let picture = &mut map.picture;
                    let dots = std::mem::take(&mut picture.dots);
                    let (wide, tall) = (picture.width as u32, picture.height as u32);
                    let half = |a: i32, b: i32| ((f64::from(b) - f64::from(a)) / 2.0) as f32;
                    let area = map.area;
                    let size = [half(area.min.x, area.max.x), half(area.min.y, area.max.y)];
                    let tile = Tile {
                        surface: MAP,
                        center: [area.min.x + size[0] as i32, area.min.y + size[1] as i32],
                        across: [size[0], 0.0],
                        down: [0.0, size[1]],
                        opacity: 1.0,
                        picture: Arc::new(Picture::of_pixels(wide, tall, dots)),
                        item: 0,
                    };
                    let (bars, vertices, indices) = (Vec::new(), Vec::new(), Vec::new());
                    Scene {
                        sheets: vec![Sheet { surface: MAP, bars, vertices, indices }],
                        tiles: vec![tile],
                        items: vec![Item { source: Source::Frame(0), net: NetId::NONE }],
                        bounds: area,
                        bad_outlines: Vec::new(),
                    }
                }));
                (self.report, self.trouble) = (Some(report), None);
            }
            Err(trouble) => {
                (self.report, self.scenes, self.trouble) = (None, None, Some(trouble));
            }
        }
        (self.drawn, self.picked) = (None, None);
    }
}

fn watts(watts: f64) -> String {
    amps(watts).replace('A', "W")
}

/// What a supply does over time.
fn course_of(report: &Report, net: NetId) -> Option<(&Story, &Course)> {
    let story = report.story.as_ref()?;
    Some((story, story.courses.iter().find(|c| c.net == net)?))
}

fn degrees(celsius: f64) -> String {
    // Beyond what is real, the number says nothing.
    ecad_bench::degrees(celsius).replace("about ", "").replace("over ", "> ")
}

fn on_scale(celsius: f64, (low, high): (f64, f64)) -> Color {
    let [r, g, b] = ecad_heat::color((celsius - low) / (high - low).max(1e-9)).map(|v| v as f32);
    Color::of([r, g, b, 1.0])
}

impl App {
    pub(crate) fn power_up_or_not(&mut self) {
        // A board that was seen whole is still seen whole beside the list.
        let was_whole = self.sees_all();
        self.power.open = !self.power.open;
        if self.power.open {
            self.close_beside(Command::Simulate);
        }
        self.power.typing = None;
        if was_whole && !self.sees_all() {
            self.run(Command::Fit);
        }
        // The copper under it is drawn in other colours now.
        self.changed.all();
    }

    /// The panels that are open beside the board.
    pub fn beside(&self) -> Vec<Command> {
        let all = [
            (self.checks.open, Command::Check),
            (self.wanted.open, Command::Wanted),
            (self.ruled.open, Command::Rules),
            (self.bends.open, Command::Flex),
            (self.differs.open, Command::Differs),
            (self.power.open, Command::Simulate),
            (self.live.open, Command::Live),
            (self.switch_on.open, Command::FirstOn),
            (self.analyzer.open, Command::Analyzer),
            (self.signals.open, Command::Signals),
            (self.aide.open, Command::Aide),
        ];
        all.into_iter().filter(|a| a.0).map(|a| a.1).collect()
    }

    /// There is room for one panel beside the board. Closes all but one.
    pub(crate) fn close_beside(&mut self, keep: Command) {
        self.checks.open &= keep == Command::Check;
        self.wanted.open &= keep == Command::Wanted;
        self.aide.open &= keep == Command::Aide;
        self.ruled.open &= keep == Command::Rules;
        if self.bends.open && keep != Command::Flex {
            self.bends_or_not();
        }
        self.switch_on.open &= keep == Command::FirstOn;
        if self.differs.open && keep != Command::Differs {
            self.differs = Default::default();
            self.changed.all();
        }
        if self.power.open && keep != Command::Simulate {
            self.power_up_or_not();
        }
        if self.live.open && keep != Command::Live {
            self.plug_in_or_not();
        }
        if self.analyzer.open && keep != Command::Analyzer {
            self.analyzer_or_not();
        }
        if self.signals.open && keep != Command::Signals {
            self.signals_or_not();
        }
    }

    /// Whether all of the board is in view.
    pub(crate) fn sees_all(&self) -> bool {
        let Some(doc) = self.doc.as_ref().filter(|_| !self.in_space()) else { return false };
        let area = doc.outline();
        let [w, h] = self.camera.size();
        let [left, top, right, bottom] = self.insets();
        [area.min, area.max].iter().all(|p| {
            let [x, y] = self.camera.to_screen([f64::from(p.x), f64::from(p.y)]);
            (left..=w - right).contains(&x) && (top..=h - bottom).contains(&y)
        })
    }

    pub(crate) fn shows_power(&self) -> bool {
        self.power.open && !self.is_at_start() && self.doc.is_some() && !self.on_schematic()
    }

    /// Whether the warmth is drawn on the board.
    pub(crate) fn shows_map(&self) -> bool {
        self.shows_power() && self.power.scenes.is_some() && !self.in_space()
    }

    /// Lets go of what was found on another board.
    pub(crate) fn forget_power(&mut self) {
        let path = self.doc.as_ref().map(|d| d.path.with_extension("")).unwrap_or_default();
        let old = std::mem::take(&mut self.power);
        let conditions = if old.project == path { old.conditions } else { Conditions::default() };
        self.power = Power { open: old.open, conditions, project: path, ..Power::default() };
    }

    /// Powers the board up in the background if it has changed.
    pub(crate) fn look_at_power(&mut self) {
        if !self.shows_power() {
            return;
        }
        let answer = self.power.running.as_ref().map(Receiver::try_recv);
        match answer {
            Some(Err(TryRecvError::Empty)) => return,
            Some(Err(TryRecvError::Disconnected)) => {
                self.power.running = None;
                let words = "the simulation stopped because of a fault in this program";
                self.power.take(Err(words.to_owned()));
            }
            Some(Ok(answer)) => {
                self.power.running = None;
                self.power.take(answer);
                self.changed.all();
            }
            None => {}
        }
        let Some(doc) = &self.doc else { return };
        let is_same = std::ptr::eq(self.power.seen.as_ptr(), Arc::as_ptr(&doc.board));
        let is_early = self.moving.is_some() || self.copper_is_coming() || self.auto.is_busy();
        self.power.waits = !is_same && is_early;
        if is_same || is_early {
            return;
        }
        let settings = self.power.settings(doc);
        let design: Option<Design> =
            self.halves().find_map(|d| Some(d.pages.as_ref()?.design.clone()));
        let board = doc.board.clone();
        let (send, running) = channel();
        let wake = self.wake.clone();
        self.power.seen = Arc::downgrade(&board);
        self.power.running = Some(running);
        self.compute.pool.spawn(move || {
            let own = Board::clone(&board);
            // Whoever changes the board next need not copy it.
            drop(board);
            if send.send(Report::of(own, design.as_ref(), &settings)).is_ok() {
                wake();
            }
        });
    }

    /// The picture of the warmth, if the side that is seen is another than before.
    pub(crate) fn new_map(&mut self) -> Option<&Scene> {
        let side = self.camera.flipped();
        if !self.shows_map() || self.power.drawn.replace(side) == Some(side) {
            return None;
        }
        self.power.scenes.as_ref().map(|s| &s[usize::from(side)])
    }

    pub(crate) fn map_paints() -> Vec<Paint> {
        vec![Paint::new(MAP, [1.0; 4])]
    }

    /// The board as it is drawn over the warmth, which needs all colours for itself.
    pub(crate) fn over_map(&self, paints: &[Paint]) -> Vec<Paint> {
        let [copper, print] = match self.camera.flipped() {
            false => [Layer::F_CU, Layer::F_SILK],
            true => [Layer::B_CU, Layer::B_SILK],
        };
        let paint = |p: &Paint| {
            let [r, g, b, _] = theme::TEXT.rgba();
            let part = match p.surface {
                Surface::Layer(l) if l == copper => COPPER,
                Surface::Layer(l) if l == print => PRINT,
                Surface::Layer(l) if l == Layer::EDGE => 1.0,
                Surface::PlatedHoles | Surface::BareHoles => {
                    let [r, g, b, _] = theme::GROUND.rgba();
                    return Some(Paint { color: [r, g, b, 0.7], ..*p });
                }
                _ => return None,
            };
            (p.only == Only::All).then_some(Paint { color: [r, g, b, part], ..*p })
        };
        paints.iter().filter_map(paint).collect()
    }

    /// How warm the board is under the pointer.
    pub fn warmth_here(&self) -> Option<f64> {
        let p = self.pointer.filter(|_| self.shows_map() && !self.over_ui())?;
        let [x, y] = self.camera.to_board(p);
        let map = &self.power.report.as_ref()?.maps[usize::from(self.camera.flipped())];
        let place = pt(x as i32, y as i32);
        map.area.contains(place).then(|| map.at(place)).flatten()
    }

    /// Marks the warmest place of the side that is seen.
    pub(crate) fn mark_warmest(&mut self) {
        if !self.shows_map() {
            return;
        }
        let side = usize::from(self.camera.flipped());
        let warmest = self.power.report.as_ref().and_then(|r| r.maps[side].warmest);
        let Some((Pt { x, y }, celsius)) = warmest else { return };
        let k = self.ui.scale;
        let [x, y] = self.camera.to_screen([f64::from(x), f64::from(y)]).map(|v| v as f32 / k);
        for (r, color) in [(9.0, theme::GROUND), (7.5, theme::TEXT)] {
            let ring = Area::new(x - r, y - r, 2.0 * r, 2.0 * r);
            self.ui.frame(ring, r, Color::CLEAR, color);
        }
        let words = degrees(celsius);
        let style = text(theme::SMALL, theme::TEXT).medium();
        let w = self.ui.width(&words, style) + 12.0;
        let label = Area::new(x + 13.0, y - 10.0, w, 20.0);
        self.ui.fill(label, theme::SMALL_RADIUS, theme::PANEL);
        self.ui.text(label, Side::Center, &words, style);
    }

    pub(crate) fn show_power(&mut self, area: Area) {
        if area.w <= 0.0 || !self.shows_power() {
            return;
        }
        self.dock(area);
        let here = self.warmth_here();
        let mut power = std::mem::take(&mut self.power);
        let mut goal = None;
        if let Some(doc) = &self.doc {
            goal = power.show(&mut self.ui, doc, area, here);
        }
        let was_open = std::mem::replace(&mut self.power, power).open;
        debug_assert!(!was_open);
        if !self.power.open {
            self.changed.all();
        }
        match goal {
            Some(Goal::Part(part)) => self.go_to_warm(Target::Part(part)),
            Some(Goal::Values(all)) => self.change_values(&all),
            Some(Goal::Net(net)) => self.select(vec![Target::Net(net)]),
            None => {}
        }
    }

    /// Gives capacitors other values, on the board and in the schematic.
    fn change_values(&mut self, all: &[Change]) {
        let mut done = Vec::new();
        for change in all {
            let Some(f) = self.doc.as_ref().and_then(|d| d.board.footprints.get(change.part() as usize)) else {
                continue;
            };
            let (name, new) = (f.reference().to_owned(), change.value(f.value()));
            self.select(vec![Target::Part(change.part())]);
            if !self.set(&Setting::Value, &new) {
                return;
            }
            done.push(format!("{name} is {new} now"));
        }
        self.tell(done.join(", "), false);
    }

    pub(crate) fn go_to_warm(&mut self, target: Target) {
        let Some(doc) = &self.doc else { return };
        let Target::Part(part) = target else { return };
        if part as usize >= doc.board.footprints.len() {
            return;
        }
        // Parts on the other side are only seen from there.
        let is_back = doc.board.footprints[part as usize].side == Layer::B_CU;
        let place = doc.body(part).grown(NEAR);
        if is_back != self.camera.flipped() && !self.in_space() {
            self.camera.flip();
        }
        self.select(vec![target]);
        self.camera.fly(place, self.insets(), f64::MAX);
    }
}

/// The head of a part of the list, with how many there are.
fn head(ui: &mut Ui, at: Area, y: &mut f32, words: &str, count: Option<usize>) {
    *y += GAP;
    let row = Area::new(at.x, *y, at.w, theme::ROW).inset(14.0, 0.0);
    *y += theme::ROW;
    ui.text(row, Side::Left, words, text(theme::SMALL, theme::QUIET).medium());
    if let Some(count) = count {
        ui.text(row, Side::Right, &count.to_string(), text(theme::SMALL, theme::FAINT));
    }
}

/// A row that can be clicked. Gives its inside, and whether it was.
pub(crate) fn row(
    ui: &mut Ui,
    at: Area,
    y: &mut f32,
    h: f32,
    name: impl std::hash::Hash,
) -> (Area, bool) {
    let row = Area::new(at.x, *y, at.w, h);
    *y += h;
    let r = ui.sense(id(name), row);
    if r.hovered {
        ui.fill(row, 0.0, theme::HOVER);
    }
    (row.inset(14.0, 0.0), r.clicked)
}

impl Power {
    /// How many of a list are shown, with a row for the rest.
    fn shown(&self, list: List, all: usize) -> usize {
        if all <= FEW + 1 || self.whole.contains(&list) { all } else { FEW }
    }

    fn rest(&mut self, ui: &mut Ui, at: Area, y: &mut f32, list: List, all: usize) {
        let shown = self.shown(list, all);
        if shown < all {
            let (inner, clicked) = row(ui, at, y, theme::ROW, ("more power", list as u8));
            let words = format!("{} more", all - shown);
            ui.text(inner, Side::Left, &words, text(theme::SMALL, theme::QUIET));
            if clicked {
                self.whole.push(list);
            }
        }
    }

    fn show(&mut self, ui: &mut Ui, doc: &Document, area: Area, here: Option<f64>) -> Option<Goal> {
        let mut goal = None;
        let mut rest = area;
        let top = rest.cut_top(theme::HEAD_ROW);
        let note = if self.is_busy() { "Working…" } else { "" };
        if ui.closable(top, "Power and heat", note, "close power") {
            self.open = false;
        }
        rest.cut_top(8.0);
        self.hear(ui);
        let watched = self.watched(doc);
        let report = self.report.take();
        if let Some(r) = &report {
            scale(ui, rest.cut_top(52.0).inset(14.0, 0.0), r.scale, here);
        }
        ui.scrolled("power", rest, |ui, at| {
            let mut y = at.y;
            let says = |ui: &mut Ui, y: &mut f32, words: &str| {
                let place = Area::new(at.x + 14.0, *y, at.w - 28.0, 1e4);
                *y += ui.paragraph(place, words, STEP, text(theme::SMALL, theme::QUIET)) + GAP;
            };
            let Some(report) = &report else {
                let words = match &self.trouble {
                    Some(trouble) => {
                        let mut letters = trouble.chars();
                        let first = letters.next().into_iter().flat_map(char::to_uppercase);
                        format!("{}{}.", first.collect::<String>(), letters.as_str())
                    }
                    None => "Powering the board up. Large boards take some seconds.".to_owned(),
                };
                says(ui, &mut y, &words);
                return y - at.y;
            };
            let name = |part: u32| doc.board.footprints[part as usize].reference();
            let label = |part: u32| {
                doc.board.footprints.get(part as usize).map_or("", |f| f.reference()).to_owned()
            };
            // The board may have lost parts since.
            let is_there = |part: u32| (part as usize) < doc.board.footprints.len();
            let has_net = |net: NetId| (net.0 as usize) < doc.board.nets.len();
            let own_name = |net: NetId| doc.board.nets[net.0 as usize].as_str();

            if !report.notes.is_empty() {
                head(ui, at, &mut y, "To look at", Some(report.notes.len()));
                let few = self.shown(List::Notes, report.notes.len());
                for (i, note) in report.notes[..few].iter().enumerate() {
                    let was_clicked = self.note(ui, at, &mut y, i, note);
                    if self.picked == Some(i) {
                        let asked = self.drawing(ui, at.inset(14.0, 0.0), &mut y, report, note, label);
                        if let Some(asked) = asked {
                            goal = Some(asked.into());
                        }
                    }
                    if was_clicked {
                        goal = match (note.part, note.net) {
                            (Some(p), _) if is_there(p) => Some(Goal::Part(p)),
                            (_, Some(n)) if has_net(n) => Some(Goal::Net(n)),
                            _ => None,
                        };
                    }
                }
                self.rest(ui, at, &mut y, List::Notes, report.notes.len());
            }

            let hot: Vec<&Hot> = report.hot.iter().filter(|h| is_there(h.part)).collect();
            head(ui, at, &mut y, "Warmest inside, all at their most", Some(hot.len()));
            for h in &hot[..self.shown(List::Hot, hot.len())] {
                let (mut inner, clicked) = row(ui, at, &mut y, theme::ROW, ("hot", h.part));
                if clicked {
                    goal = Some(Goal::Part(h.part));
                }
                let sign = inner.cut_left(18.0);
                let dot = Area::new(sign.x, sign.y + sign.h / 2.0 - 5.0, 10.0, 10.0);
                ui.frame(dot, 2.0, on_scale(h.celsius, report.scale), theme::CONTROL);
                let (body, small) =
                    (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
                ui.text(inner.cut_right(54.0), Side::Right, &degrees(h.celsius), body);
                ui.text(inner.cut_right(62.0), Side::Right, &watts(h.most), small);
                ui.text(inner.cut_left(50.0), Side::Left, name(h.part), body);
                inner.cut_right(4.0);
                let value = doc.board.footprints[h.part as usize].value();
                ui.text(inner, Side::Left, value, small);
            }
            self.rest(ui, at, &mut y, List::Hot, hot.len());

            self.strains(ui, at, &mut y, doc, report, &mut goal);

            head(ui, at, &mut y, "Power comes from", None);
            self.places.clear();
            for f in report.fed.iter().filter(|f| has_net(f.net)) {
                self.fed(ui, at, &mut y, doc, f);
            }

            let rails: Vec<&Rail> = report.rails.iter().filter(|r| has_net(r.net)).collect();
            head(ui, at, &mut y, "Supplies, at most", Some(rails.len()));
            self.rails.clear();
            for r in &rails[..self.shown(List::Rails, rails.len())] {
                let course = course_of(report, r.net);
                let hum = hum::of(&report.noise, r.net);
                let can_open = course.is_some() || hum.is_some();
                let is_watched = can_open && watched.as_deref() == Some(own_name(r.net));
                let lost = r.lost.filter(|l| l.0 > 0.01 * r.volts.abs() && is_there(l.1));
                let mut words: Vec<String> = Vec::new();
                match course.map(|c| c.1.up) {
                    Some(Some(up)) => words.push(format!("Up after {}", seconds(up))),
                    Some(None) => words.push("Doesn't come up".to_owned()),
                    None => {}
                }
                let loud = hum.and_then(hum::worst).filter(|c| c.is_over() && is_there(c.part));
                words.extend(loud.map(|c| format!("Not quiet enough for {}", name(c.part))));
                words.extend(lost.map(|(v, part)| format!("{} less at {}", volts(v), name(part))));
                let h = theme::ROW + if words.is_empty() { 0.0 } else { STEP - 3.0 };
                let (mut inner, clicked) = row(ui, at, &mut y, h, ("rail", r.net.0));
                let middle = [inner.x + inner.w / 2.0, inner.y + inner.h / 2.0];
                let place = middle.map(|v| f64::from(v * ui.scale));
                self.rails.push((own_name(r.net).to_owned(), place));
                if clicked {
                    goal = Some(Goal::Net(r.net));
                    // An empty name is that of no supply.
                    let now = if is_watched { "" } else { own_name(r.net) };
                    self.watched = Some(now.to_owned());
                }
                let (body, small) =
                    (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
                let sign = inner.cut_left(16.0);
                if can_open {
                    let icon = if is_watched { Icon::Below } else { Icon::After };
                    ui.icon(Area { h: theme::ROW, ..sign }, icon, 14.0, theme::QUIET);
                }
                let mut line = inner.cut_top(theme::ROW);
                ui.text(line.cut_right(62.0), Side::Right, &amps(r.most), small);
                let value = format!("{} V", three(r.volts));
                ui.text(line.cut_right(66.0), Side::Right, &value, body);
                line.cut_right(6.0);
                ui.text(line, Side::Left, &doc.net_shown(r.net), body);
                if !words.is_empty() {
                    let line = Area { y: inner.y - 4.0, h: STEP, ..inner };
                    ui.text(line, Side::Left, &words.join(". "), small);
                }
                if !is_watched {
                    continue;
                }
                y += 2.0;
                let place = at.inset(14.0, 0.0);
                if let Some((story, course)) = course {
                    course::show(ui, place, &mut y, (story, course), None, label);
                    let own = story.plugged.iter().find(|p| p.net == r.net);
                    let first = own.map_or(0.0, |p| p.peak);
                    if first > 1.5 * r.most {
                        let words = format!("Takes up to {} at first.", amps(first));
                        let place = Area { y, h: STEP, ..place };
                        ui.text(place, Side::Left, &words, small);
                        y += STEP + GAP;
                    }
                }
                if let Some(hum) = hum {
                    let parts = doc.selection.iter().filter_map(|t| match t {
                        Target::Part(part) => Some(*part),
                        _ => None,
                    });
                    let mut parts = parts.filter(|p| hum.chips.iter().any(|c| c.part == *p));
                    let part = parts.next();
                    let asked = hum::show(ui, place, &mut y, (&report.noise, hum), None, part, label);
                    if let Some(asked) = asked {
                            goal = Some(asked.into());
                        }
                    if let Some(part) = part.or(hum::worst(hum).map(|c| c.part)).filter(|p| is_there(*p)) {
                        self.steps(ui, at, &mut y, report, part, name(part));
                    }
                }
            }
            self.rest(ui, at, &mut y, List::Rails, rails.len());

            self.spreads(ui, at, &mut y, doc, report, &mut goal);

            head(ui, at, &mut y, "Around the board", None);
            let now = &self.conditions;
            let around = (Spot::Around, "Air", degrees(now.around));
            let wind =
                if now.wind > 0.0 { format!("{} m/s", three(now.wind)) } else { "None".into() };
            for (spot, words, value) in [around, (Spot::Wind, "Wind from a fan", wind)] {
                let mut line = Area::new(at.x, y, at.w, theme::BUTTON + 4.0).inset(14.0, 2.0);
                y += theme::BUTTON + 4.0;
                self.field(ui, line.cut_right(FIELD), spot, &value);
                ui.text(line, Side::Left, words, text(theme::BODY, theme::TEXT));
            }
            y += GAP;

            self.models(ui, at, &mut y, doc, report);
            y - at.y
        });
        self.report = report;
        goal
    }

    /// Takes what is typed into the field.
    fn hear(&mut self, ui: &mut Ui) {
        if self.typing.is_none() || ui.blocked {
            return;
        }
        let typed = std::mem::take(&mut ui.input.text);
        if let Some((_, line)) = self.typing.as_mut().filter(|_| !typed.is_empty()) {
            line.insert(&typed);
        }
        for key in std::mem::take(&mut ui.input.keys) {
            match key {
                Key::Escape => self.typing = None,
                Key::Enter | Key::Tab => self.settle(),
                key => {
                    if let Some((_, line)) = &mut self.typing {
                        line.key(key, ui.input.mods);
                    }
                }
            }
        }
    }

    /// A value that can be typed over.
    fn field(&mut self, ui: &mut Ui, area: Area, spot: Spot, value: &str) {
        let name = format!("{spot:?}");
        let r = ui.sense(id(("power field", &name)), area);
        let is_now = self.typing.as_ref().is_some_and(|t| t.0 == spot);
        let edge = if is_now { ui.light } else { theme::CONTROL };
        ui.frame(area, theme::SMALL_RADIUS, theme::FIELD, edge);
        let inner = area.inset(8.0, 0.0);
        let style = text(theme::BODY, theme::TEXT);
        if let Some((_, line)) = self.typing.as_mut().filter(|_| is_now) {
            ui.typed(id(("power typed", &name)), inner, line, 20.0, style);
            // A click elsewhere is an answer, too.
            if ui.input.pressed.is_some() && !r.hovered {
                self.settle();
            }
            return;
        }
        ui.text(inner, Side::Right, value, style);
        if r.clicked {
            self.settle();
            // Currents are of any size, so their unit stays.
            let has_unit = matches!(spot, Spot::Step(_));
            let bare = if has_unit { value } else { value.trim_end_matches(|c: char| !c.is_ascii_digit()) };
            self.typing = Some((spot, Line::new(bare.to_owned())));
        }
    }

    /// Where power comes in, with its voltage, which is often a guess.
    fn fed(&mut self, ui: &mut Ui, at: Area, y: &mut f32, doc: &Document, f: &Fed) {
        let net = doc.net_name(f.net).to_owned();
        let known = self.conditions.volts.iter().find(|v| v.0 == net).map(|v| v.1);
        let h = theme::BUTTON + STEP;
        let mut place = Area::new(at.x, *y, at.w, h).inset(14.0, 2.0);
        *y += h;
        let field = Area { h: theme::BUTTON - 4.0, ..place.cut_right(FIELD) };
        let value = format!("{} V", three(known.unwrap_or(f.volts)));
        // The USB socket on a ready board always has the same voltage.
        let is_usb = f.net == NetId::NONE;
        if is_usb {
            ui.text(field, Side::Right, &value, text(theme::BODY, theme::TEXT));
        } else {
            let middle = [field.x + field.w / 2.0, field.y + field.h / 2.0];
            self.places.push((net.clone(), middle.map(|v| f64::from(v * ui.scale))));
            self.field(ui, field, Spot::Volts(net.clone()), &value);
        }
        place.cut_right(8.0);
        let from = f.part.filter(|&p| (p as usize) < doc.board.footprints.len());
        let from = from.map(|p| doc.board.footprints[p as usize].reference().to_owned());
        let shown = if is_usb { "USB".to_owned() } else { doc.net_shown(f.net) };
        let name = match &from {
            Some(part) if shown.starts_with(&format!("{part} pin ")) => shown,
            Some(part) => format!("{shown} at {part}"),
            None => shown,
        };
        ui.text(
            place.cut_top(theme::BUTTON - 4.0),
            Side::Left,
            &name,
            text(theme::BODY, theme::TEXT),
        );
        let is_guess = f.is_guess && known.is_none();
        let color = if is_guess { theme::WARNING } else { theme::QUIET };
        let sure = match (is_guess, f.is_mains && known.is_none()) {
            (true, _) => ". The voltage is a guess",
            (_, true) => ". The mains, 120 V in some countries",
            _ => "",
        };
        let words = format!("{} at most{sure}", amps(f.amps.abs()));
        let line = Area { h: STEP - 3.0, w: at.w - 28.0, ..place };
        ui.text(line, Side::Left, &words, text(theme::SMALL, color));
    }

    /// One thing to look at. Gives whether it was clicked.
    fn note(&mut self, ui: &mut Ui, at: Area, y: &mut f32, i: usize, note: &Note) -> bool {
        let body = text(theme::SMALL, theme::TEXT);
        let is_picked = self.picked == Some(i);
        let mut lines = ui.wrapped(&note.text, at.w - 44.0, 12, body);
        if !is_picked && lines.len() > SHORT {
            // The last line ends in dots.
            let rest = lines.split_off(SHORT - 1).join(" ");
            lines.push(rest);
        }
        let h = lines.len() as f32 * STEP + GAP;
        let (inner, clicked) = row(ui, at, y, h, ("power note", i));
        if is_picked {
            ui.fill(Area { x: at.x, w: at.w, ..inner }, 0.0, theme::PRESSED);
        }
        let mut inner = inner.inset(0.0, GAP / 2.0);
        let sign = inner.cut_left(16.0);
        let color = if note.is_bad { theme::ERROR } else { theme::WARNING };
        ui.fill(Area::new(sign.x, sign.y + 6.0, 7.0, 7.0), 3.5, color);
        for line in &lines {
            ui.text(inner.cut_top(STEP), Side::Left, line, body);
        }
        if clicked {
            self.picked = if is_picked { None } else { Some(i) };
        }
        clicked && !is_picked
    }

    /// What a note tells about, over time or over frequency.
    fn drawing(
        &self,
        ui: &mut Ui,
        area: Area,
        y: &mut f32,
        report: &Report,
        note: &Note,
        name: impl Fn(u32) -> String,
    ) -> Option<Asked> {
        let (net, during) = (note.net?, note.during?);
        match during {
            During::Start | During::Burst => {
                let course = course_of(report, net)?;
                *y += 4.0;
                course::show(ui, area, y, course, Some(during), name);
                None
            }
            During::Steps | During::Switching => {
                let hum = hum::of(&report.noise, net)?;
                *y += 4.0;
                hum::show(ui, area, y, (&report.noise, hum), Some(during), note.part, name)
            }
        }
    }

    /// How much a chip asks of its supply, which one may know better.
    fn steps(&mut self, ui: &mut Ui, at: Area, y: &mut f32, report: &Report, part: u32, name: &str) {
        let known = self.conditions.steps.iter().find(|s| s.0 == name).map(|s| s.1);
        let all = report.noise.supplies.iter().flat_map(|s| &s.chips).filter(|c| c.part == part);
        let step = known.unwrap_or_else(|| all.map(|c| c.step).sum());
        let rows = [
            (Spot::Step(name.to_owned()), format!("Steps of the current of {name}"), amps(step)),
            (Spot::Allowed, "May shake by".to_owned(), format!("{} %", three(100.0 * self.conditions.allowed))),
        ];
        for (spot, words, value) in rows {
            let mut line = Area::new(at.x, *y, at.w, theme::BUTTON + 4.0).inset(14.0, 2.0);
            *y += theme::BUTTON + 4.0;
            self.field(ui, line.cut_right(FIELD), spot, &value);
            ui.text(line, Side::Left, &words, text(theme::BODY, theme::TEXT));
        }
        *y += GAP;
    }

    /// What parts have to bear, and which voltage to buy where the drawing tells none.
    fn strains(
        &mut self,
        ui: &mut Ui,
        at: Area,
        y: &mut f32,
        doc: &Document,
        report: &Report,
        goal: &mut Option<Goal>,
    ) {
        let is_there = |part: u32| (part as usize) < doc.board.footprints.len();
        // Those that use less than half of what they bear need no look.
        let near: Vec<&Strain> =
            report.strains.iter().filter(|s| is_there(s.part) && s.share() >= HALF).collect();
        let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
        if !report.strains.is_empty() {
            head(ui, at, y, "Closest to what they are made for", Some(near.len()));
        }
        if near.is_empty() && !report.strains.is_empty() {
            let place = Area::new(at.x + 14.0, *y, at.w - 28.0, 1e4);
            let words = format!("None of the {} limits that are known is used by more than half.", report.strains.len());
            *y += ui.paragraph(place, &words, STEP, small) + GAP;
        }
        for (i, s) in near[..self.shown(List::Strains, near.len())].iter().enumerate() {
            let (mut inner, clicked) = row(ui, at, y, theme::ROW, ("strain", i));
            if clicked {
                *goal = Some(Goal::Part(s.part));
            }
            let share = match s.share() {
                share if share.is_finite() => format!("{:.0} %", 100.0 * share),
                _ => String::new(),
            };
            let color = if s.share() > 1.0 { theme::ERROR } else { theme::TEXT };
            ui.text(inner.cut_right(54.0), Side::Right, &share, text(theme::BODY, color));
            let name = doc.board.footprints[s.part as usize].reference();
            ui.text(inner.cut_left(50.0), Side::Left, name, body);
            inner.cut_right(4.0);
            ui.text(inner, Side::Left, &format!("{} {}", s.shown(), s.about()), small);
        }
        self.rest(ui, at, y, List::Strains, near.len());

        if report.choices.is_empty() {
            return;
        }
        head(ui, at, y, "Buy capacitors for this voltage or more", None);
        let is_whole = self.whole.contains(&List::Choices);
        for c in &report.choices {
            let parts: Vec<&str> =
                c.parts.iter().filter(|p| is_there(**p)).map(|p| doc.board.footprints[*p as usize].reference()).collect();
            let shown = if is_whole { parts.len() } else { parts.len().min(12) };
            let more = if shown < parts.len() { format!(" and {} more", parts.len() - shown) } else { String::new() };
            let top = *y;
            ui.text(Area::new(at.x + 14.0, top, 50.0, STEP), Side::Left, &format!("{} V", three(c.volts)), body);
            let place = Area::new(at.x + 64.0, top, at.w - 78.0, 1e4);
            *y += ui.paragraph(place, &(parts[..shown].join(", ") + &more), STEP, small);
            if shown < parts.len() && ui.sense(id(("choice", c.volts.to_bits())), Area { h: *y - top, ..place }).clicked {
                self.whole.push(List::Choices);
            }
            *y += GAP;
        }
    }

    /// How far voltages can be off, as no part has exactly its value.
    fn spreads(
        &mut self,
        ui: &mut Ui,
        at: Area,
        y: &mut f32,
        doc: &Document,
        report: &Report,
        goal: &mut Option<Goal>,
    ) {
        let has_net = |net: NetId| (net.0 as usize) < doc.board.nets.len();
        let own: Vec<&Spread> =
            report.spreads.nets.iter().filter(|s| has_net(s.net) && !s.is_only_fed()).collect();
        if own.is_empty() {
            return;
        }
        head(ui, at, y, "How far off they can be, as parts differ", Some(own.len()));
        let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
        let range = |s: &Spread, off: f64| format!("{} to {} V", three(s.volts - off), three(s.volts + off));
        for s in &own[..self.shown(List::Spreads, own.len())] {
            let (inner, clicked) = row(ui, at, y, theme::ROW + STEP - 3.0, ("spread", s.net.0));
            if clicked {
                *goal = Some(Goal::Net(s.net));
            }
            let mut line = Area { h: theme::ROW, ..inner };
            ui.text(line.cut_right(118.0), Side::Right, &range(s, s.likely), body);
            line.cut_right(6.0);
            ui.text(line, Side::Left, &doc.net_shown(s.net), body);
            let by = s.by.iter().filter(|b| b.1 > 0.1).filter_map(|b| match b.0 {
                Some(part) => doc.board.footprints.get(part as usize).map(|f| f.reference()),
                None => Some("what comes in"),
            });
            let mut words = match s.knob.and_then(|k| doc.board.footprints.get(k as usize)) {
                Some(knob) => format!("Turn {} to set it", knob.reference()),
                None => format!("Because of {}", by.collect::<Vec<_>>().join(", ")),
            };
            if s.worst > 1.02 * s.likely {
                words += &format!("; at worst {}", range(s, s.worst));
            }
            let line = Area { y: inner.y + theme::ROW - 4.0, h: STEP, ..inner };
            ui.text(line, Side::Left, &words, small);
        }
        self.rest(ui, at, y, List::Spreads, own.len());
        let place = Area::new(at.x + 14.0, *y, at.w - 28.0, 1e4);
        let words = format!(
            "997 of 1,000 boards stay within this. {} parts don't say their tolerance, so a usual one is taken. Write it into the value, such as 10k 1%.",
            report.spreads.guessed
        );
        *y += ui.paragraph(place, &words, STEP, small) + GAP;
    }

    /// How much of this to believe.
    fn models(&mut self, ui: &mut Ui, at: Area, y: &mut f32, doc: &Document, report: &Report) {
        let names = |parts: &[u32]| {
            let all = parts.iter().filter_map(|&p| doc.board.footprints.get(p as usize));
            all.map(|f| f.reference()).collect::<Vec<_>>().join(", ")
        };
        let lists = [
            ("Take a guessed current", &report.guessed),
            (
                "Have typical values that nobody has checked against their data sheet",
                &report.typical,
            ),
            ("Left out", &report.left_out),
            ("Run a program, which is not simulated", &report.programs),
        ];
        let is_open = self.whole.contains(&List::Guessed);
        let (mut inner, clicked) = row(ui, at, y, theme::ROW, "power models");
        let sign = if is_open { Icon::Below } else { Icon::After };
        ui.icon(inner.cut_left(16.0), sign, 14.0, theme::QUIET);
        let small = text(theme::SMALL, theme::QUIET);
        ui.text(inner, Side::Left, "How sure this is", small);
        match (clicked, is_open) {
            (true, true) => self.whole.retain(|l| *l != List::Guessed),
            (true, false) => self.whole.push(List::Guessed),
            _ => {}
        }
        if !is_open {
            return;
        }
        for (words, parts) in lists.into_iter().filter(|l| !l.1.is_empty()) {
            let place = Area::new(at.x + 30.0, *y, at.w - 44.0, 1e4);
            let words = format!("{words}: {}", names(parts));
            *y += ui.paragraph(place, &words, STEP, small) + GAP;
        }
    }
}

/// The colours with their temperatures, and a mark at that under the pointer.
fn scale(ui: &mut Ui, area: Area, (low, high): (f64, f64), here: Option<f64>) {
    let mut rest = area;
    let bar = rest.cut_top(22.0);
    let bar = Area { y: bar.y + 8.0, h: 12.0, ..bar };
    let step = bar.w / PIECES as f32;
    for i in 0..PIECES {
        let celsius = low + (high - low) * (i as f64 + 0.5) / PIECES as f64;
        // A little over the next one, so that no seam is seen.
        let w = if i + 1 < PIECES { step + 0.5 } else { step };
        let piece = Area { x: bar.x + i as f32 * step, w, ..bar };
        ui.fill(piece, 0.0, on_scale(celsius, (low, high)));
    }
    let place = |celsius: f64| {
        let part = ((celsius - low) / (high - low).max(1e-9)).clamp(0.0, 1.0);
        bar.x + bar.w * part as f32
    };
    let small = text(theme::SMALL, theme::QUIET);
    if let Some(here) = here {
        let x = place(here);
        let mark = Area::new(x - 1.5, bar.y - 4.0, 3.0, bar.h + 8.0);
        ui.fill(mark.inset(-1.0, -1.0), 0.0, theme::PANEL);
        ui.fill(mark, 0.0, theme::TEXT);
        let words = format!("{} here", degrees(here));
        let w = ui.width(&words, small) + 4.0;
        let x = (x - w / 2.0).min(area.right() - w).max(area.x);
        ui.text(Area::new(x, bar.bottom() + 4.0, w, 18.0), Side::Center, &words, small);
        return;
    }
    let steps = ecad_heat::steps(low, high);
    for celsius in steps {
        let words = format!("{celsius:.0}");
        let w = ui.width(&words, small) + 2.0;
        let x = (place(celsius) - w / 2.0).min(area.right() - w).max(area.x);
        ui.text(Area::new(x, bar.bottom() + 4.0, w, 18.0), Side::Center, &words, small);
    }
}
