//! The jobs in their order, from the schematic to the files, in a row of their own under the bar.
//! Each one opens a list of all it can do, in plain words, so that nothing has to be known by its
//! key. What is not a job of its own is under "More".

use crate::app::{App, Command};
use crate::document::{Document, Target};
use crate::icons::Icon;
use crate::input::Key;
use crate::theme;
use crate::ui::{Area, Side, TextStyle, Ui, id, text};
use ecad_guide::{Stage, State};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Job {
    Schematic,
    Place,
    Route,
    Check,
    Simulate,
    Make,
    More,
}

/// What a line of a list does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Does {
    Run(Command),
    /// All parts, whatever is selected.
    PlaceAll,
    /// Only the selected ones.
    PlaceSome,
}

pub struct Entry {
    pub does: Does,
    title: &'static str,
    says: &'static str,
}

const fn run(command: Command, title: &'static str, says: &'static str) -> Entry {
    Entry { does: Does::Run(command), title, says }
}

const SCHEMATIC: &[Entry] = &[
    run(
        Command::Part,
        "Place a part",
        "Search for LED, USB or anything else, and click where it goes",
    ),
    run(Command::Wire, "Draw a wire", "Click on one pin, then on the other"),
    run(
        Command::Around,
        "Draw what a chip needs",
        "Its capacitors and resistors, with their wires",
    ),
    run(Command::Power, "Place a power symbol", "Ground, 3V3 and other supplies"),
    run(Command::Feed, "Draw a connector for the power", "For each supply that nothing feeds yet"),
    run(Command::Label, "Name a net", "Wires with the same name belong together"),
    run(Command::Unused, "Mark a pin as unused", "It stays open on purpose"),
    run(
        Command::Blocks,
        "Make or place a block",
        "A circuit to use again, such as a USB plug with all it needs",
    ),
    run(Command::Number, "Number the parts", "R? becomes R1, R2 and so on"),
    run(Command::Tidy, "Tidy up the page", "Parts and wires in good order"),
    run(Command::Signal, "Follow a signal", "Through all sheets, from its source to its end"),
    run(Command::MakePart, "Make a part from its datasheet", "Reads pins and size from the PDF"),
    run(Command::DrawSymbol, "Draw or change a symbol", "Of the chosen part, of one of yours, or a new one"),
    run(Command::DrawFootprint, "Draw or change a footprint", "Its pads, holes and print, or a new one"),
    run(Command::AddParts, "Add downloaded parts", "Files from a maker or a library site"),
    run(
        Command::Packs,
        "Your parts and packs",
        "What you added, packs from others, and sharing your own",
    ),
    run(Command::Give, "Give a part to everyone", "It goes into Falkonda’s collection, once it was checked"),
];

const PLACE: &[Entry] = &[
    Entry {
        does: Does::PlaceAll,
        title: "Place all parts",
        says: "Finds the best place for each one. Lays no tracks",
    },
    Entry {
        does: Does::PlaceSome,
        title: "Place only the selected parts",
        says: "All others stay where they are",
    },
    run(
        Command::Whole,
        "Place and route in one go",
        "Places the parts, lays the tracks and checks the board",
    ),
    run(
        Command::Update,
        "Bring over what changed in the schematic",
        "New parts wait beside the board",
    ),
    run(
        Command::Pins,
        "Better pins for the processor",
        "Which ones are free to choose, so that tracks get short. Writes them down for the program",
    ),
    run(Command::Usual, "Choose the usual footprints", "For all parts that have none yet"),
    run(
        Command::Outline,
        "Shape and size of the board",
        "Round, square or any other, also from a drawing of the case",
    ),
    run(
        Command::Flex,
        "Flexible parts and bends",
        "Rigid boards joined by film that bends, or a board that is film all over",
    ),
    run(Command::Keep, "Keep the selected part here", "All others go around it"),
    run(
        Command::Repeat,
        "Lay equal circuits out like this one",
        "Select a part of the finished one. The others get the same places and tracks",
    ),
    run(
        Command::Compare,
        "Smaller, cheaper or cooler boards",
        "Makes some and shows them side by side",
    ),
];

const ROUTE: &[Entry] = &[
    run(Command::Route, "Route all connections", "Lays the tracks that are missing. Moves no part"),
    run(
        Command::Wanted,
        "What I want of the tracks",
        "Layers, order, nets to leave alone. Nothing has to be set",
    ),
    run(
        Command::Rules,
        "Rules of this board",
        "Track widths, gaps, vias, net classes, and who can make it",
    ),
    run(
        Command::Track,
        "Lay a track by hand",
        "Click on a pad and lead the track to the other one",
    ),
    run(Command::Pair, "Lay a pair by hand", "Two lines side by side, as USB needs them"),
    run(
        Command::Stroke,
        "Draw a line for many tracks",
        "From one part to another. All that connects them goes along your line",
    ),
    run(
        Command::Lengths,
        "Match the lengths of tracks",
        "For signals that have to arrive together",
    ),
    run(
        Command::Fanout,
        "Lead all pads of a chip out",
        "For chips with rows of pads below them. Then the rest is easy to route",
    ),
    run(
        Command::Rows,
        "Rows of vias",
        "A wall beside a fast track or at the board's edge, or all over an area",
    ),
    run(Command::Zone, "Fill an area with copper", "Mostly for ground"),
    run(
        Command::KeepOut,
        "Keep an area free",
        "No tracks, vias or copper there. Around antennas, or below something high",
    ),
    run(Command::Fill, "Fill all copper areas again", "After tracks or parts have moved"),
    run(Command::NextLoose, "Go to the next open connection", "What is not joined yet"),
    run(Command::Loose, "Hide or show open connections", "The thin lines from pad to pad"),
];

const CHECK: &[Entry] = &[
    run(
        Command::Check,
        "Look for mistakes",
        "Distances, holes and connections, with a way to put them right",
    ),
    run(Command::Repair, "Repair mistakes", "All that the app can put right by itself"),
    run(
        Command::Signals,
        "Signals and radio noise",
        "Do clocks ring, does fast data arrive, and how loud is it for FCC and CE",
    ),
    run(Command::What, "What is this, and why?", "For the part, track or place under the pointer"),
    run(
        Command::Many,
        "Several boards on one sheet",
        "A panel, with strips and marks for the machine, to break apart later",
    ),
    run(
        Command::Product,
        "Several boards in one product",
        "Which plug goes to which, over which cable, and whether they fit together",
    ),
    run(Command::Space, "See the board in 3D", "As it will look when it is made"),
];

const SIMULATE: &[Entry] = &[
    run(
        Command::Live,
        "Switch the board on and try it out",
        "Press its buttons, see its lights, measure its voltages",
    ),
    run(Command::Plots, "The circuit, in plots", "Voltages and currents over time and frequency, from the schematic"),
    run(Command::Simulate, "Power and heat", "How warm it gets, and where voltage is lost"),
    run(Command::Analyzer, "Network analyzer", "Measures antennas, coils and fast lines"),
];

const MAKE: &[Entry] = &[
    run(
        Command::Make,
        "Make the files for the board house",
        "Copper, holes, mask and part places in one folder",
    ),
    run(
        Command::FirstOn,
        "First switch-on",
        "The real board is here: where to measure, and what is broken",
    ),
    run(Command::Space, "See the board in 3D", "As it will look when it is made"),
    run(
        Command::Names,
        "Choose the names printed on the board",
        "All, or without those of small resistors and capacitors where there is no room",
    ),
    run(
        Command::Measure,
        "Write sizes on the board",
        "With arrows, for whoever makes it or its case. Also all at once",
    ),
    run(Command::Note, "Write a note with an arrow", "What somebody has to know about one place"),
    run(
        Command::ForCase,
        "Save it as a STEP file",
        "The board with all parts, for whoever draws its case",
    ),
    run(
        Command::Buy,
        "Parts to buy",
        "What they cost, who has them, and lists to order by",
    ),
    run(Command::Print, "Print or export a PDF", "The schematic, or layers of the board"),
    run(Command::Variants, "Choose or make a variant", "The same board with other parts on it"),
];

/// What is not a job of its own, in columns.
const MORE: [(&str, &[Command]); 5] = [
    (
        "File",
        &[
            Command::New,
            Command::Open,
            Command::Window,
            Command::Start,
            Command::Save,
            Command::Earlier,
            Command::Differs,
            Command::Reload,
            Command::Bring,
            Command::Script,
            Command::Aide,
            Command::Look,
            Command::Units,
            Command::Colors,
            Command::Preferences,
            Command::About,
            Command::Newer,
            Command::Guide,
            Command::Search,
        ],
    ),
    (
        "Edit",
        &[
            Command::Undo,
            Command::Redo,
            Command::Copy,
            Command::Cut,
            Command::Paste,
            Command::Duplicate,
            Command::Delete,
            Command::Lock,
            Command::Follow,
            Command::SelectAll,
            Command::SelectNet,
            Command::Alike,
            Command::Repeat,
            Command::Replace,
            Command::Table,
        ],
    ),
    (
        "Selection",
        &[
            Command::Move,
            Command::Turn,
            Command::TurnBack,
            Command::Swap,
            Command::Edit,
            Command::Value,
            Command::Footprint,
            Command::Fields,
            Command::ZoomToSelection,
            Command::OpenSheet,
        ],
    ),
    (
        "Line up",
        &[
            Command::LineLeft,
            Command::LineMiddle,
            Command::LineRight,
            Command::LineTop,
            Command::LineCentre,
            Command::LineBottom,
            Command::SpreadAcross,
            Command::SpreadDown,
        ],
    ),
    (
        "View",
        &[
            Command::Switch,
            Command::Fit,
            Command::Closer,
            Command::Further,
            Command::Flip,
            Command::Front,
            Command::Back,
            Command::Copper,
            Command::Default,
            Command::OnFront,
            Command::OnBack,
            Command::Panels,
            Command::SheetAbove,
            Command::NextSheet,
            Command::PreviousSheet,
        ],
    ),
];

const ROW: f32 = 46.0;
const WIDE: f32 = 460.0;
const COLUMN: f32 = 292.0;

impl Job {
    pub const ALL: [Job; 7] =
        [Job::Schematic, Job::Place, Job::Route, Job::Check, Job::Simulate, Job::Make, Job::More];

    fn name(self) -> &'static str {
        match self {
            Job::Schematic => "Schematic",
            Job::Place => "Place",
            Job::Route => "Route",
            Job::Check => "Check",
            Job::Simulate => "Simulate",
            Job::Make => "Make",
            Job::More => "More",
        }
    }

    /// All it can do, what one most likely wants first.
    pub fn entries(self) -> &'static [Entry] {
        match self {
            Job::Schematic => SCHEMATIC,
            Job::Place => PLACE,
            Job::Route => ROUTE,
            Job::Check => CHECK,
            Job::Simulate => SIMULATE,
            Job::Make => MAKE,
            Job::More => &[],
        }
    }

    /// The commands that can be reached from the lists.
    pub fn commands() -> impl Iterator<Item = Command> {
        let own = |e: &Entry| match e.does {
            Does::Run(c) => c,
            Does::PlaceAll | Does::PlaceSome => Command::Arrange,
        };
        let more = MORE.iter().flat_map(|(_, all)| all.iter().copied());
        Job::ALL.into_iter().flat_map(Job::entries).map(own).chain(more)
    }

    /// The steps of the way that belong to it.
    fn stages(self) -> &'static [Stage] {
        match self {
            Job::Schematic => &[Stage::Schematic],
            Job::Place => &[Stage::Parts, Stage::Placement],
            Job::Route => &[Stage::Tracks],
            Job::Check => &[Stage::Check],
            Job::Make => &[Stage::Make],
            Job::Simulate | Job::More => &[],
        }
    }
}

#[derive(Default)]
pub(crate) struct Jobs {
    pub open: Option<Job>,
    /// The line that the keys are on.
    chosen: usize,
    /// What the open list shows. It stays while the list is open, so that no line moves away under a
    /// hand when work in the background ends.
    lines: Vec<Option<usize>>,
    /// Where each one was drawn last.
    places: Vec<(Job, Area)>,
}

/// How a job stands.
struct Shown {
    job: Job,
    stage: Option<Stage>,
    state: State,
    note: String,
}

/// One job in the row, as it is drawn.
struct Tab {
    job: Job,
    sign: Option<Sign>,
    /// It is what one is at.
    is_at: bool,
    named: bool,
    /// Without an arrow, as there is little room.
    is_close: bool,
    w: f32,
}

/// How far a job is, as a shape and not only as a colour.
#[derive(Clone, Copy)]
enum Sign {
    Done,
    /// Something is open.
    Open,
    /// The board runs.
    On,
    /// Its turn has not come.
    Ahead,
}

/// Beside the words of a job, and for the sign before them, which is always there. So nothing moves when
/// something is done or open: one would click on the wrong job.
const GAP: f32 = 10.0;
const SIGN: f32 = 18.0;
/// The same where the window is small.
const CLOSE: f32 = 7.0;

/// How the jobs share the room.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    Wide,
    /// All names, without the arrows.
    Close,
    /// Only the sign, except where one is.
    Signs,
}

fn name_style() -> TextStyle {
    text(theme::BODY, theme::TEXT).medium()
}

impl App {
    /// Opens the list of a job, or closes it.
    pub fn open_job(&mut self, job: Option<Job>) {
        (self.jobs.open, self.jobs.chosen) = (job, 0);
        self.jobs.lines = job.map_or(Vec::new(), |j| self.lines(j));
        self.watch(None);
    }

    /// Whether the list of a job is open.
    pub(crate) fn has_list(&self) -> bool {
        self.jobs.open.is_some()
    }

    fn how_it_stands(&self, job: Job) -> Option<Shown> {
        let shown = |stage, state, note| Some(Shown { job, stage, state, note });
        let Some(path) = self.guide.path() else {
            return shown(None, State::Ahead, String::new());
        };
        let own = job.stages().iter().map(|s| path.step(*s));
        let mut there = own.filter(|s| s.state != State::Missing).peekable();
        if job.stages().is_empty() {
            let is_on = job == Job::Simulate
                && (self.shows_live() || self.shows_power() || self.shows_analyzer() || self.shows_plots());
            return shown(None, State::Ahead, if is_on { "on".to_owned() } else { String::new() });
        }
        // A project without a file for it has nothing to do there.
        there.peek()?;
        let mut all = there.collect::<Vec<_>>();
        // What is open comes first, then what has a tip.
        let first = all.iter().position(|s| s.state == State::Open);
        let first = first.or_else(|| all.iter().position(|s| !s.tips.is_empty()));
        let step = all.swap_remove(first.unwrap_or(all.len() - 1));
        if let Some(making) = self.whole_stage() {
            // The board on the way is further than the one that is shown.
            let state = match step.stage {
                _ if job.stages().contains(&making) => State::Open,
                // Making a board mends nothing in its schematic.
                Stage::Schematic if step.problems() > 0 => step.state,
                s if s < making => State::Done,
                _ => State::Ahead,
            };
            return shown(Some(step.stage), state, String::new());
        }
        let is_done = step.state == State::Done && step.tips.is_empty();
        shown(Some(step.stage), step.state, if is_done { String::new() } else { step.note() })
    }

    /// What the jobs need, if there is so much room for them.
    pub(crate) fn jobs_width(&mut self, room: f32) -> f32 {
        self.lay_jobs(room).1
    }

    /// Whether all their names fit into so much room.
    pub(crate) fn jobs_keep_names(&mut self, room: f32) -> bool {
        let (tabs, w) = self.lay_jobs(room);
        w <= room && tabs.iter().all(|t| t.named)
    }

    /// The jobs with what is said about each, and how wide they are together.
    fn lay_jobs(&mut self, room: f32) -> (Vec<Tab>, f32) {
        let all: Vec<Shown> = Job::ALL.into_iter().filter_map(|j| self.how_it_stands(j)).collect();
        let current = self.whole_stage().or(self.guide.path().and_then(|p| p.stage()));
        // On a schematic one works on that, whatever is still to do on the board.
        let on_page = self.on_schematic();
        let first_of_board = all.iter().find(|s| s.stage.is_some() && s.job != Job::Schematic);
        let first_of_board = first_of_board.map(|s| s.job);
        let is_at = |s: &Shown| match (on_page, current) {
            (true, _) => s.job == Job::Schematic,
            (false, Some(Stage::Schematic)) => Some(s.job) == first_of_board,
            (false, now) => s.stage.is_some() && s.stage == now,
        };
        let mut tabs = Vec::new();
        // All names if they fit, then closer together, and at last only signs for the others. What is open
        // is said in the list.
        for fit in [Fit::Wide, Fit::Close, Fit::Signs] {
            let is_close = fit == Fit::Close;
            tabs.clear();
            let mut whole = 0.0;
            for s in &all {
                let is_at = is_at(s);
                let named = fit != Fit::Signs || is_at || s.job == Job::More;
                let mut w = if is_close { 2.0 * CLOSE } else { 2.0 * GAP + 4.0 };
                if s.job != Job::More {
                    w += SIGN;
                }
                if named {
                    w += self.ui.width(s.job.name(), name_style().semibold());
                    w += if is_close { 0.0 } else { 14.0 };
                }
                whole += w;
                let sign = match s.state {
                    _ if s.job == Job::More => None,
                    State::Done => Some(Sign::Done),
                    State::Open => Some(Sign::Open),
                    _ if !s.note.is_empty() => Some(Sign::On),
                    _ => Some(Sign::Ahead),
                };
                tabs.push(Tab { job: s.job, sign, is_at, named, is_close, w });
            }
            if whole <= room || fit == Fit::Signs {
                return (tabs, whole);
            }
        }
        (tabs, 0.0)
    }

    fn sign(&mut self, at: Area, sign: Sign) {
        let dot = |d: f32| Area::new(at.x + (at.w - d) / 2.0, at.y + (at.h - d) / 2.0, d, d);
        match sign {
            Sign::Done => self.ui.icon(at, Icon::Check, 13.0, theme::QUIET),
            Sign::Open => {
                self.ui.frame(dot(9.0), 4.5, theme::WARNING.fade(0.25), theme::WARNING);
            }
            Sign::On => self.ui.fill(dot(8.0), 4.0, self.ui.light),
            Sign::Ahead => self.ui.frame(dot(9.0), 4.5, theme::HEAD, theme::FAINT),
        }
    }

    /// The jobs in a row, each with the sign how far it is.
    pub(crate) fn jobs_row(&mut self, area: Area) {
        self.jobs.places.clear();
        if area.w <= 0.0 || area.h <= 0.0 {
            return;
        }
        let mut rest = area;
        for tab in self.lay_jobs(area.w).0 {
            let own = rest.cut_left(tab.w);
            if own.w <= 0.0 || own.right() > area.right() + 0.5 {
                break;
            }
            self.jobs.places.push((tab.job, own));
            let r = self.ui.sense(id(("job", tab.job as u8)), own);
            let lit = self.ui.glide(id(("job lit", tab.job as u8)), r.hovered as u8 as f32);
            let is_open = self.jobs.open == Some(tab.job);
            let back = match (is_open, tab.is_at) {
                (true, _) => theme::PRESSED,
                (_, true) => theme::FIELD,
                _ => theme::HOVER.fade(lit),
            };
            self.ui.fill(own, 0.0, back);
            if tab.is_at {
                self.ui.fill(Area { y: own.bottom() - 2.0, h: 2.0, ..own }, 0.0, theme::TEXT);
            }
            let mut inner = own.inset(if tab.is_close { CLOSE } else { GAP }, 0.0);
            if let Some(sign) = tab.sign {
                self.sign(inner.cut_left(12.0), sign);
                inner.cut_left(SIGN - 12.0);
            }
            let color = if tab.is_at { theme::TEXT } else { theme::QUIET.mix(theme::TEXT, lit) };
            let style = TextStyle { color, ..name_style() };
            let style = if tab.is_at { style.semibold() } else { style };
            if tab.named {
                let used = self.ui.text(inner, Side::Left, tab.job.name(), style);
                inner.cut_left(used + 6.0);
            }
            if tab.named && !tab.is_close {
                let color = theme::FAINT.mix(theme::TEXT, lit);
                self.ui.icon(inner.cut_left(12.0), Icon::Below, 11.0, color);
            }
            if r.clicked && !self.goes_across(tab.job) {
                self.open_job(if is_open { None } else { Some(tab.job) });
            }
        }
    }

    /// The jobs of the other half of a project lead there. Gives `true` if it was so.
    fn goes_across(&mut self, job: Job) -> bool {
        let on_page = self.on_schematic();
        let is_there = match job {
            Job::Schematic => on_page,
            Job::Place | Job::Route => !on_page,
            _ => true,
        };
        if is_there || !self.has_other_half() {
            return false;
        }
        self.open_job(None);
        self.run(Command::Switch);
        true
    }

    /// Why this cannot be done now, if so.
    pub(crate) fn what_lacks(&self, does: Does) -> Option<&'static str> {
        let board = self.halves().find(|d| !d.is_schematic());
        let has_pages = self.halves().any(Document::is_schematic) || self.is_loading_other();
        let has_parts = board.is_some_and(|d| !d.board.footprints.is_empty());
        let is_part = |t: &Target| matches!(t, Target::Part(_));
        let on_board = !self.on_schematic();
        let picked = self.doc.as_ref().is_some_and(|d| d.selection.iter().any(is_part));
        let command = match does {
            Does::Run(c) => c,
            _ => Command::Arrange,
        };
        if self.looks_only() && !command.only_looks() {
            return Some("You only look now. Under More changes are allowed again");
        }
        match does {
            Does::PlaceAll => (!has_parts && !has_pages).then_some("There are no parts yet"),
            Does::PlaceSome | Does::Run(Command::Keep) => {
                (!on_board || !picked).then_some("Select one on the board first")
            }
            Does::Run(c) if c.is_for_schematic() || c == Command::Whole => {
                (!has_pages).then_some("This board has no schematic beside it")
            }
            Does::Run(Command::Outline | Command::Zone) => {
                board.is_none().then_some("There is no board yet. Place the parts first")
            }
            Does::Run(c) if c.is_for_board() || c == Command::Space => {
                (!has_parts && !self.is_loading_other()).then_some("Place the parts first")
            }
            Does::Run(_) => None,
        }
    }

    fn does(&mut self, does: Does) {
        match does {
            Does::Run(c) => self.do_next(c),
            Does::PlaceAll => {
                if !self.on_schematic() {
                    self.select(Vec::new());
                }
                self.run(Command::Arrange);
            }
            Does::PlaceSome => self.run(Command::Arrange),
        }
    }

    /// What the list of a job shows: its entries, and `None` for what is left to do there.
    fn lines(&self, job: Job) -> Vec<Option<usize>> {
        let left = self.how_it_stands(job).filter(|s| s.stage.is_some() && !s.note.is_empty());
        // What is open comes first. Tips can wait.
        let is_urgent = left.as_ref().is_some_and(|l| l.state != State::Done);
        let count = job.entries().len();
        let mut lines: Vec<Option<usize>> = (0..count).map(Some).collect();
        if left.is_some() {
            lines.insert(if is_urgent { 0 } else { count }, None);
        }
        lines
    }

    /// The middle of a line in the open list, on the screen.
    pub fn place_of_line(&self, does: Does) -> Option<[f64; 2]> {
        let job = self.jobs.open?;
        let entry = job.entries().iter().position(|e| e.does == does)?;
        let i = self.jobs.lines.iter().position(|l| *l == Some(entry))?;
        let r = self.ui.place(id(("job row", job as u8, i)))?;
        Some([r.x + r.w / 2.0, r.y + r.h / 2.0].map(|v| f64::from(v * self.ui.scale)))
    }

    /// The list that is open, over everything else.
    pub(crate) fn show_job(&mut self, window: Area) {
        let Some(mut job) = self.jobs.open else { return };
        // As in any menu, the pointer leads from one list to the next.
        let over = self.jobs.places.iter().find(|(_, a)| self.ui.hovers(*a)).map(|p| p.0);
        if let Some(other) = over.filter(|o| *o != job) {
            self.open_job(Some(other));
            job = other;
        }
        let place = self.jobs.places.iter().find(|p| p.0 == job).map(|p| p.1);
        let Some(under) = place.filter(|_| self.panels) else {
            return self.open_job(None);
        };
        self.ui.covered = true;
        let is_long = job == Job::More;
        let own = job.entries();
        let left = self.how_it_stands(job).filter(|s| s.stage.is_some() && !s.note.is_empty());
        let lines = self.jobs.lines.clone();
        let is_urgent = lines.first() == Some(&None);
        let columns =
            if is_long { ((window.w - 24.0) / COLUMN).floor().clamp(1.0, 4.0) } else { 1.0 };
        let shown: Vec<(&str, Vec<Command>)> = if is_long {
            let doc = self.doc.as_ref();
            let fits = |all: &[Command]| all.iter().copied().filter(|c| c.fits(doc)).collect();
            MORE.iter().map(|(name, all)| (*name, fits(all))).collect()
        } else {
            Vec::new()
        };
        let group = |n: usize| (n as f32 + 1.0) * theme::ROW + 8.0;
        let tall = if is_long && columns < 4.0 {
            shown.iter().map(|g| group(g.1.len())).sum()
        } else if is_long {
            shown.iter().map(|g| group(g.1.len())).fold(0.0, f32::max)
        } else {
            lines.len() as f32 * ROW
        };
        // Where not all columns fit, one below the other is easier to follow than two halves.
        let columns = if columns < 4.0 { 1.0 } else { columns };
        let w = if is_long { columns * COLUMN + 10.0 } else { WIDE }.min(window.w - 12.0);
        let y = under.bottom() + 2.0;
        let h = (tall + 10.0).min(window.h - y - 8.0);
        let x = (under.x - 4.0).min(window.w - 6.0 - w).max(6.0);
        if w < 40.0 || h < 20.0 {
            return self.open_job(None);
        }
        let area = Area::new(x, y, w, h);
        let mut commands: Vec<Command> = Vec::new();
        for (_, all) in &shown {
            commands.extend(all);
        }
        let count = if is_long { commands.len() } else { lines.len() };
        let last = count.saturating_sub(1);
        let (mut take, mut done, mut step) = (false, false, 0);
        let mut pointed = None;
        let before = self.jobs.chosen;
        for key in std::mem::take(&mut self.ui.input.keys) {
            match key {
                Key::Escape => done = true,
                Key::Enter => take = true,
                Key::Down => self.jobs.chosen = (self.jobs.chosen + 1).min(last),
                Key::Up => self.jobs.chosen = self.jobs.chosen.saturating_sub(1),
                Key::Right => step = 1,
                Key::Left => step = self.jobs.places.len() - 1,
                _ => {}
            }
        }
        std::mem::take(&mut self.ui.input.text);
        let mut chosen = self.jobs.chosen.min(last);
        if !is_long {
            let top = chosen as f32 * ROW;
            self.ui.reveal(job.name(), h - 10.0, top, top + ROW);
        }
        self.ui.panel(area);
        let title = text(theme::BODY, theme::TEXT).medium();
        let quiet = text(theme::SMALL, theme::QUIET);
        let faint = text(theme::SMALL, theme::FAINT);
        let lacks: Vec<Option<&str>> = own.iter().map(|e| self.what_lacks(e.does)).collect();
        let keys = |c: Command| self.keys_for(c);
        let of_own: Vec<&'static str> = own
            .iter()
            .map(|e| match e.does {
                Does::Run(c) => keys(c),
                Does::PlaceAll => keys(Command::Arrange),
                Does::PlaceSome => "",
            })
            .collect();
        let of_more: Vec<&'static str> = commands.iter().map(|c| keys(*c)).collect();
        let doc = self.doc.as_ref();
        let place = area.inset(0.0, 5.0);
        self.ui.scrolled(job.name(), place, |ui, at| {
            let mut row = |ui: &mut Ui, i: usize, row: Area| {
                let r = ui.sense(id(("job row", job as u8, i)), row);
                if r.hovered {
                    pointed = Some(i);
                }
                if r.hovered || i == chosen {
                    let back = if r.hovered { theme::PRESSED } else { theme::HOVER };
                    ui.fill(row, theme::SMALL_RADIUS, back);
                }
                if r.clicked {
                    (chosen, take) = (i, true);
                }
                row.inset(12.0, 0.0)
            };
            if is_long {
                let mut i = 0;
                let mut top = at.y;
                for (n, (name, all)) in shown.iter().enumerate() {
                    let x = if columns > 1.0 { at.x + n as f32 * COLUMN } else { at.x };
                    let mut y = if columns > 1.0 { at.y } else { top };
                    let head = Area::new(x + 5.0, y, COLUMN - 10.0, theme::ROW);
                    ui.text(head.inset(12.0, 0.0), Side::Left, name, quiet);
                    y += theme::ROW;
                    for c in all {
                        let line = Area::new(x + 5.0, y, (at.w / columns) - 10.0, theme::ROW);
                        let mut inner = row(ui, i, line);
                        let used = ui.text(inner, Side::Right, of_more[i], faint);
                        inner.cut_right(used + 8.0);
                        ui.text(inner, Side::Left, c.title(doc), text(theme::BODY, theme::TEXT));
                        y += theme::ROW;
                        i += 1;
                    }
                    top = y + 8.0;
                }
                return tall;
            }
            for (i, own_line) in lines.iter().enumerate() {
                let line = Area::new(at.x + 5.0, at.y + i as f32 * ROW, at.w - 10.0, ROW);
                let mut inner = row(ui, i, line).inset(0.0, 4.0);
                let (name, says, key, is_off) = match *own_line {
                    Some(i) => {
                        let says = lacks[i].unwrap_or(own[i].says);
                        (own[i].title, says, of_own[i], lacks[i].is_some())
                    }
                    None => {
                        let name = if is_urgent { "Show what to fix" } else { "Show the tips" };
                        (name, left.as_ref().map_or("Nothing any more", |l| &l.note), "", false)
                    }
                };
                let mut first = inner.cut_top(20.0);
                let used = ui.text(first, Side::Right, key, faint);
                first.cut_right(used + 8.0);
                let color = if is_off { theme::FAINT } else { theme::TEXT };
                ui.text(first, Side::Left, name, TextStyle { color, ..title });
                let is_warning = own_line.is_none() && is_urgent;
                let color = if is_warning { theme::WARNING } else { quiet.color };
                ui.text(inner.cut_top(17.0), Side::Left, says, TextStyle { color, ..quiet });
            }
            tall
        });
        // The picture goes with the pointer, and else with the keys.
        let by_keys = (chosen != before || self.watched().is_none()).then_some(chosen);
        if let Some(i) = pointed.or(by_keys)
            && !is_long
        {
            self.watch(lines.get(i).copied().flatten().map(|i| own[i].does));
        }
        self.jobs.chosen = chosen;
        self.film_at_list(area, window);
        if step > 0 {
            let all: Vec<Job> = self.jobs.places.iter().map(|p| p.0).collect();
            let i = all.iter().position(|j| *j == job).unwrap_or(0);
            return self.open_job(Some(all[(i + step) % all.len()]));
        }
        if take {
            if is_long {
                let command = commands.get(chosen).copied();
                self.open_job(None);
                if let Some(c) = command {
                    self.run(c);
                }
            } else if lines.get(chosen) == Some(&None) {
                let stage = left.and_then(|l| l.stage);
                self.open_job(None);
                if let Some(stage) = stage {
                    self.guide.shown = false;
                    self.look_at_stage(stage);
                }
            } else if let Some(Some(i)) = lines.get(chosen).copied()
                && lacks.get(i).is_some_and(Option::is_none)
            {
                self.open_job(None);
                self.does(own[i].does);
            }
            return;
        }
        if done || self.ui.input.pressed.is_some() && !self.ui.hovers(area) {
            self.open_job(None);
        }
    }
}
