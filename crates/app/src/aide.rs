//! An AI program works on the design that is open, and the person watches. It comes in through a door
//! (`ecad_link`) that a person has to open first, and each program is asked about once. What it wants
//! done goes the way of the script panel: on a copy in the background, then taken over as one step to
//! undo. What a person does with their hands always comes first.

mod panel;

use crate::app::{App, Command, Drag};
use crate::change::Mark;
use crate::document::{Document, Target};
use crate::drawing::Drawing;
use crate::prefs::Prefs;
use ecad_board::Board;
use ecad_cli::serve::{edited, picture_of_board, picture_of_sheet};
use ecad_geom::Rect;
use ecad_link::door::{Call, Design as Behind, Door, What};
use ecad_link::mcp::{Answer, Content};
use ecad_link::programs::Program;
use ecad_schematic::{Design, Nets};
use ecad_sexpr::{Doc, NodeId};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// So long something waits for a person before the program hears that it has to come again. Some
/// programs give up on a tool after a minute.
const PATIENCE: f64 = 45.0;
/// So long what changed stays lit, and then so long until that is gone.
const LIT: f64 = 5.0;
const FADES: f64 = 1.2;
/// A script may call itself many times, and needs room for that.
const STACK: usize = 64 << 20;
/// The longest words for a step.
const WORDS: usize = 160;
/// So many selected things are named.
const NAMED: usize = 20;

const STOPPED: &str = "the person stopped you\n  fix: ask them what they want, and wait until they press 'Go on' in Falkonda";
const UNDECIDED: &str = "the person has not decided yet whether to keep your last step\n  fix: ask them to press 'Keep' or 'Take back' in Falkonda, then try again";

/// Whether a program may come in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Leave {
    /// Nobody was asked yet, or not answered.
    Open,
    Given,
    Refused,
}

struct Guest {
    from: u64,
    name: String,
    leave: Leave,
    /// The script that it ran last, on which half, and the step it made.
    last: Option<Last>,
    /// How the two halves were when it last heard of them: schematic, board.
    seen: [Option<Mark>; 2],
}

#[derive(Clone)]
struct Last {
    script: String,
    on_page: bool,
    says: String,
    step: Option<u64>,
}

/// Something that an AI did.
pub(crate) struct Step {
    id: u64,
    from: u64,
    pub says: String,
    pub on_page: bool,
    mark: Mark,
    /// What it touched, with the page of each.
    nodes: Vec<(usize, Vec<NodeId>)>,
    /// That in words, such as "3 parts and 1 track".
    what: String,
    /// The AI knows that it was taken back.
    is_told: bool,
}

/// What another program did, by writing the files.
pub(crate) struct Outside {
    pub on_page: bool,
    pub says: String,
    pub nodes: Vec<(usize, Vec<NodeId>)>,
    /// Written with a command of ours, as an AI does, and not by another program for boards.
    pub(crate) is_ours: bool,
}

/// How a step stands now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stands {
    Done,
    /// Undone. It can be made again.
    TakenBack,
    Gone,
}

struct Waiting {
    from: u64,
    call: Call,
    until: f64,
}

/// What a script worked on. It takes over only if that is still there.
enum Before {
    Board(Arc<Board>),
    Sheets(Arc<Nets>),
}

enum After {
    Board(Box<Board>),
    /// With the pages that changed.
    Sheets(Box<Design>, Vec<usize>),
}

struct Done {
    answer: ecad_script::Answer,
    /// `None` if the design stays as it was.
    after: Option<After>,
    /// The step from before went first.
    replaces: bool,
    nodes: Vec<(usize, Vec<NodeId>)>,
}

struct Running {
    waiting: Waiting,
    last: Last,
    before: Before,
    result: Receiver<Done>,
    done: Option<Done>,
}

/// What shines on the design for a while.
struct Lit {
    on_page: bool,
    nodes: Vec<(usize, Vec<NodeId>)>,
    since: f64,
}

/// The programs of this computer, whether each knows us, and what went wrong at the last one.
#[derive(Default)]
struct Programs {
    found: Vec<(Program, bool)>,
    looking: Option<Receiver<Found>>,
    /// Its name, while it is being told of us.
    busy: Option<&'static str>,
    said: Option<Result<String, String>>,
}

type Found = (Vec<(Program, bool)>, Option<Result<String, String>>);

#[derive(Default)]
pub struct Aide {
    pub(crate) open: bool,
    /// Where doors are listed. Without it nobody can come in.
    pub folder: Option<PathBuf>,
    /// An AI began this design or had it opened, so it may knock here. Only for this one design.
    pub(crate) invited: bool,
    /// How an AI program starts us: a program and its words.
    pub server: Vec<String>,
    /// The folder of the person, in which AI programs keep what they know.
    pub home: Option<PathBuf>,
    door: Option<Door>,
    /// What the door was last told to be for.
    is_for: Option<(PathBuf, bool, bool)>,
    trouble: Option<String>,
    guests: Vec<Guest>,
    /// Names of programs that may work on this design.
    allowed: HashSet<String>,
    queue: VecDeque<Waiting>,
    running: Option<Running>,
    pub(crate) steps: Vec<Step>,
    count: u64,
    /// The view goes where the AI works.
    pub(crate) follows: bool,
    /// The view is on its way to where all of the design is seen again.
    widens: bool,
    /// The view was just moved because of that, and not by the person.
    pub(crate) leads: bool,
    /// Each step waits until the person says that it is fine.
    pub(crate) asks_first: bool,
    /// The step that waits for that.
    undecided: Option<u64>,
    pub(crate) stopped: bool,
    lit: Option<Lit>,
    /// What is lit has to be drawn anew.
    relit: bool,
    /// The step that is picked in the list.
    picked: Option<u64>,
    /// A click more takes back changes of the person, too.
    warned: Option<u64>,
    /// The list of steps goes down to the newest, once it is drawn.
    is_longer: bool,
    programs: Programs,
}

/// The items of a file that are new or not as they were.
fn touched(old: &Doc, new: &Doc) -> Vec<NodeId> {
    let before: HashSet<NodeId> = old.args(old.root()).collect();
    let is_other = |n: &NodeId| !before.contains(n) || !is_same(old, new, *n, *n);
    new.args(new.root()).filter(is_other).collect()
}

fn is_same(old: &Doc, new: &Doc, a: NodeId, b: NodeId) -> bool {
    if old.kind(a) != new.kind(b) {
        return false;
    }
    if old.kind(a) != ecad_sexpr::Kind::List {
        return old.raw(a) == new.raw(b);
    }
    let (mut x, mut y) = (old.children(a), new.children(b));
    loop {
        match (x.next(), y.next()) {
            (None, None) => return true,
            (Some(a), Some(b)) if is_same(old, new, a, b) => {}
            _ => return false,
        }
    }
}

/// Words of an AI as they can be shown: one line, not too long.
fn plain(words: &str) -> String {
    let words: String = words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.chars().count() > WORDS {
        true => format!("{}…", words.chars().take(WORDS - 1).collect::<String>().trim_end()),
        false => words,
    }
}

fn says(text: impl Into<String>) -> Answer {
    Ok(Content::Text(text.into()))
}

/// Does the work of a script on a copy. `again` takes the step before back first.
fn on_board(old: &Board, last: &Last, selected: &[NodeId], again: bool) -> Done {
    let mut new = Box::new(old.clone());
    let replaces = again && new.undo().is_some();
    let answer = ecad_script::run_as(&last.says, &mut new, &last.script, selected);
    let is_other = answer.ok && (answer.changed || replaces);
    let nodes = if is_other { vec![(0, touched(&old.doc, &new.doc))] } else { Vec::new() };
    Done { after: is_other.then_some(After::Board(new)), replaces, nodes, answer }
}

fn on_sheets(old: &Design, last: &Last, sheet: usize, selected: &[NodeId], again: bool) -> Done {
    let mut new = Box::new(old.clone());
    let mut changed = Vec::new();
    let mut replaces = false;
    if again && let Some((pages, _)) = new.undo() {
        (replaces, changed) = (true, pages);
    }
    let sheet = sheet.min(new.sheets.len() - 1);
    let answer = ecad_script::run_on_sheets_as(&last.says, &mut new, &last.script, sheet, selected);
    if !answer.ok || !(answer.changed || replaces) {
        return Done { answer, after: None, replaces, nodes: Vec::new() };
    }
    if answer.changed {
        // Taking it back and making it again tells which pages it is about.
        changed.extend(new.undo().map(|(pages, _)| pages).unwrap_or_default());
        new.redo();
    }
    changed.sort_unstable();
    changed.dedup();
    let nodes = changed.iter().filter_map(|&p| {
        let page = &new.pages.get(p)?.1.doc;
        let nodes = match old.pages.get(p) {
            Some((_, old)) => touched(&old.doc, page),
            None => page.args(page.root()).collect(),
        };
        Some((p, nodes))
    });
    let nodes = nodes.collect();
    Done { answer, after: Some(After::Sheets(new, changed)), replaces, nodes }
}

/// Things counted by their kind.
fn counted(kinds: &[String]) -> String {
    let mut all: Vec<(&str, usize)> = Vec::new();
    for kind in kinds {
        match all.iter_mut().find(|k| k.0 == kind) {
            Some(k) => k.1 += 1,
            None => all.push((kind, 1)),
        }
    }
    all.sort_by_key(|k| std::cmp::Reverse(k.1));
    let rest: usize = all.iter().skip(3).map(|k| k.1).sum();
    let mut words: Vec<String> = all.iter().take(3).map(|(kind, n)| {
        let kind = if kind.chars().skip(1).any(char::is_uppercase) { (*kind).to_owned() } else { kind.to_lowercase() };
        match (*n, kind.as_str()) {
            (1, _) => format!("1 {kind}"),
            (_, k) if k.ends_with('y') => format!("{n} {}ies", &k[..k.len() - 1]),
            (_, k) if k.ends_with('s') => format!("{n} {k}"),
            _ => format!("{n} {kind}s"),
        }
    }).collect();
    if rest > 0 {
        words.push(format!("{rest} more"));
    }
    match words.split_last() {
        Some((last, before)) if !before.is_empty() => format!("{} and {last}", before.join(", ")),
        _ => words.concat(),
    }
}

impl Document {
    /// Takes the place of the last change, or is one more.
    fn take_ai(&mut self, after: After, replaces: bool, changed: bool) {
        if replaces {
            self.versions.went_back();
        }
        match after {
            After::Board(new) => self.take_moved(*new, "Change"),
            After::Sheets(new, pages) => self.take_design(*new, &pages),
        }
        if !changed {
            // It is only taken back.
            self.versions.went_back();
        }
    }

    /// Those of these that are on the board, or on the sheet that is shown.
    fn touched_here(&self, nodes: &[(usize, Vec<NodeId>)]) -> Vec<Target> {
        let page = self.pages.as_ref().map(|p| p.design.sheets[p.sheet].page);
        let own = nodes.iter().find(|(p, _)| page.is_none_or(|page| page == *p));
        let Some((_, nodes)) = own else { return Vec::new() };
        match self.pages {
            Some(_) => self.nodes_on_page(nodes),
            None => self.found(&nodes.iter().map(|n| crate::change::Kept::Node(*n)).collect::<Vec<_>>()),
        }
    }
}

impl Aide {
    /// Another design has nothing to do with what was allowed for this one.
    pub(crate) fn forget(&mut self) {
        self.queue.clear();
        (self.running, self.undecided, self.picked, self.warned) = Default::default();
        (self.lit, self.stopped) = (None, false);
        self.steps.clear();
        self.allowed.clear();
        self.invited = false;
        for g in &mut self.guests {
            (g.leave, g.last, g.seen) = (Leave::Open, None, [None; 2]);
        }
    }

    /// The program that waits for an answer to whether it may come in.
    pub fn asks(&self) -> Option<&str> {
        self.asking().map(|g| self.guests[g].name.as_str())
    }

    fn asking(&self) -> Option<usize> {
        let waits = |g: &Guest| g.leave == Leave::Open && self.queue.iter().any(|w| w.from == g.from);
        self.guests.iter().position(waits)
    }

    fn guest(&mut self, from: u64) -> Option<&mut Guest> {
        self.guests.iter_mut().find(|g| g.from == from)
    }

    /// Whether something may still change by itself, and when.
    fn step(&self, id: u64) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether programs can come in at all.
    pub fn has_door(&self) -> bool {
        self.door.is_some()
    }

    /// Whether a program was let in and is still there.
    pub fn is_visited(&self) -> bool {
        self.guests.iter().any(|g| g.leave == Leave::Given)
    }

    pub fn is_working(&self) -> bool {
        self.running.is_some()
    }

    /// The steps in words, and whether each is still there.
    pub fn told(&self, app: &App) -> Vec<(String, bool)> {
        self.steps.iter().map(|s| (s.says.clone(), app.stands(s) == Stands::Done)).collect()
    }
}

/// Whatever an AI asks to see, a mistake while it is drawn must not end the window.
fn drawn(draw: impl FnOnce() -> Answer) -> Answer {
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(draw));
    done.unwrap_or_else(|_| Err("Falkonda could not draw this\n  fix: ask for the whole design, without x, y and width".to_owned()))
}

impl App {
    pub(crate) fn shows_aide(&self) -> bool {
        self.aide.open && !self.is_at_start() && self.doc.is_some() && !self.is_comparing()
    }

    pub(crate) fn aide_or_not(&mut self) {
        let was_whole = self.sees_all();
        self.aide.open = !self.aide.open;
        if self.aide.open {
            self.close_beside(Command::Aide);
            if self.aide.programs.found.is_empty() {
                self.look_for_programs(None);
            }
        }
        if was_whole && !self.sees_all() {
            self.run(Command::Fit);
        }
    }

    /// Whether AI programs may ask to work on the design that is open.
    pub(crate) fn lets_ai_in(&self) -> bool {
        self.prefs.lets_ai_in || self.aide.invited
    }

    /// Opens the door for AI programs, or closes it. It stays so for the next designs.
    pub fn let_ai_in(&mut self, is_in: bool) {
        self.set_prefs(Prefs { lets_ai_in: is_in, ..self.prefs.clone() });
        self.requests.push(crate::app::Request::Prefs);
        if !is_in {
            self.aide.forget();
        }
        self.look_at_door();
    }

    /// One half of the project.
    pub(crate) fn half(&self, on_page: bool) -> Option<&Document> {
        self.halves().find(|d| d.is_schematic() == on_page)
    }

    pub(crate) fn half_mut(&mut self, on_page: bool) -> Option<&mut Document> {
        let other = self.other.as_mut().map(|o| &mut o.doc);
        self.doc.iter_mut().chain(other).find(|d| d.is_schematic() == on_page)
    }

    pub(crate) fn stands(&self, step: &Step) -> Stands {
        match self.half(step.on_page) {
            Some(d) if d.versions.is_in(step.mark) => Stands::Done,
            Some(d) if d.versions.may_come_back(step.mark) => Stands::TakenBack,
            _ => Stands::Gone,
        }
    }

    /// Opens, closes and names the door as it should be now.
    fn look_at_door(&mut self) {
        let wanted = self.lets_ai_in() && self.aide.folder.is_some();
        let Some(doc) = self.doc.as_ref().filter(|_| wanted) else {
            if self.aide.door.take().is_some() {
                self.aide.guests.clear();
            }
            (self.aide.is_for, self.aide.trouble) = (None, None);
            return;
        };
        let has = |on_page| self.half(on_page).is_some();
        let is_for = (doc.path.with_extension(""), has(true), has(false));
        if self.aide.is_for.as_ref() == Some(&is_for) {
            return;
        }
        let kinds = [(is_for.1, "schematic"), (is_for.2, "board")];
        let behind = Behind {
            title: doc.name(),
            kinds: kinds.iter().filter(|k| k.0).map(|k| k.1.to_owned()).collect(),
            files: self.files_behind(),
            opens: Vec::new(),
        };
        let folder = self.aide.folder.clone().unwrap_or_default();
        let done = match &mut self.aide.door {
            Some(door) => door.is_for(behind),
            None => Door::open(&folder, behind, self.wake.clone()).map(|d| self.aide.door = Some(d)),
        };
        // It is tried once for each design, not with every picture.
        self.aide.is_for = Some(is_for);
        self.aide.trouble = done.err().map(|e| crate::unread::unwritten(&e));
    }

    pub(crate) fn look_at_aide(&mut self) {
        self.look_at_door();
        self.hear_programs();
        let now = self.now;
        while let Some(ask) = self.aide.door.as_ref().and_then(Door::hear) {
            let from = ask.guest;
            match ask.what {
                What::Came(name) => {
                    let name = plain(ecad_link::programs::known_as(&name));
                    let leave = if self.aide.allowed.contains(&name) { Leave::Given } else { Leave::Open };
                    self.aide.guests.push(Guest { from, name, leave, last: None, seen: [None; 2] });
                }
                What::Left => {
                    self.aide.guests.retain(|g| g.from != from);
                    self.aide.queue.retain(|w| w.from != from);
                }
                What::Call(call) => {
                    self.aide.queue.push_back(Waiting { from, call, until: now + PATIENCE });
                    if self.aide.asking().is_some() {
                        self.show_who_asks();
                    }
                }
            }
        }
        self.finish_ai_step();
        // Only one at a time changes the design, in the order in which they asked.
        let mut i = 0;
        while i < self.aide.queue.len() {
            let from = self.aide.queue[i].from;
            let leave = self.aide.guest(from).map_or(Leave::Refused, |g| g.leave);
            let wants = &self.aide.queue[i].call;
            let changes = matches!(wants.tool.as_str(), "run" | "edit" | "undo" | "save");
            let late = self.aide.queue[i].until <= now;
            let refusal = match leave {
                Leave::Refused => Some("the person did not let you work on this design in Falkonda".to_owned()),
                Leave::Open if late => Some("the person has not answered yet\n  fix: ask them to press 'Allow' in Falkonda, then try again".to_owned()),
                Leave::Open => {
                    i += 1;
                    continue;
                }
                Leave::Given if !changes => None,
                Leave::Given if self.aide.stopped => Some(STOPPED.to_owned()),
                Leave::Given if self.looks_only() => Some("the person only looks at the design, so nothing can be changed\n  fix: ask them to allow changes with Ctrl L".to_owned()),
                Leave::Given => match self.ai_has_to_wait() {
                    Some(why) if late => Some(why.to_owned()),
                    Some(_) => {
                        i += 1;
                        continue;
                    }
                    None => None,
                },
            };
            let Some(waiting) = self.aide.queue.remove(i) else { break };
            match refusal {
                Some(why) => waiting.call.reply.send(Err(why)),
                None => self.do_for_ai(waiting),
            }
        }
        if self.aide.lit.as_ref().is_some_and(|l| now - l.since > LIT + FADES) {
            self.aide.lit = None;
            self.aide.relit = true;
        }
    }

    /// Why nothing can be changed for an AI at this moment. That passes, or a person ends it.
    fn ai_has_to_wait(&self) -> Option<&'static str> {
        if self.aide.undecided.is_some() {
            return Some(UNDECIDED);
        }
        if self.aide.running.is_some() || self.is_loading() || self.is_loading_other() {
            return Some("Falkonda is still busy with something else\n  fix: try again");
        }
        if self.is_making_whole() || self.is_comparing() {
            return Some("Falkonda is making the board itself right now\n  fix: wait until that is done, or ask the person to stop it");
        }
        let hands = self.moving.is_some()
            || matches!(self.drag, Some(Drag::Press { .. } | Drag::Box { .. }))
            || self.is_dragging_copper()
            || self.drawing.as_ref().is_some_and(Drawing::is_busy)
            || self.typing.is_some()
            || self.menu.is_some();
        let asks = self.question.is_some() || self.review.is_some() || self.chooser.is_some();
        (hands || asks).then_some("the person is in the middle of a change of their own\n  fix: try again in a moment")
    }

    /// Brings the question to the person, unless something else is at its place.
    fn show_who_asks(&mut self) {
        if self.aide.open {
            return;
        }
        if self.beside().is_empty() && !self.is_comparing() && !self.is_at_start() {
            return self.aide_or_not();
        }
        let name = self.aide.asks().unwrap_or("An AI program").to_owned();
        self.tell(format!("{name} wants to work on this design. The star in the bar shows the question"), false);
    }

    /// Lets the program in that asks, or not.
    pub fn answer_ai(&mut self, is_in: bool) {
        let Some(i) = self.aide.asking() else { return };
        let guest = &mut self.aide.guests[i];
        guest.leave = if is_in { Leave::Given } else { Leave::Refused };
        if is_in {
            let name = guest.name.clone();
            self.aide.allowed.insert(name);
        }
    }

    fn do_for_ai(&mut self, waiting: Waiting) {
        let Waiting { from, call, .. } = &waiting;
        let on = match call.arguments["on"].as_str() {
            Some("schematic") => Some(true),
            Some("board") => Some(false),
            _ => None,
        };
        let on = on.ok_or_else(|| "say which half is meant\n  fix: on=\"board\" or on=\"schematic\"".to_owned());
        let on = on.and_then(|on_page| match self.half(on_page) {
            Some(_) => Ok(on_page),
            None if on_page => Err("this design has no schematic".to_owned()),
            None => Err("this design has no board yet\n  fix: ask the person to make it with 'Update the board from the schematic'".to_owned()),
        });
        let from = *from;
        let answer = match call.tool.as_str() {
            "look" => says(self.as_ai_sees_it(from)),
            "guide" => on.map(|on_page| match on_page {
                true => Content::Text(ecad_script::SHEET_GUIDE.to_owned()),
                false => Content::Text(ecad_script::GUIDE.to_owned()),
            }),
            "picture" => match on {
                Ok(on_page) => return self.picture_for_ai(waiting, on_page),
                Err(why) => Err(why),
            },
            "run" => match (on, call.arguments["script"].as_str()) {
                (Ok(on_page), Some(script)) => {
                    let words = plain(call.arguments["says"].as_str().unwrap_or_default());
                    let says = if words.is_empty() { ecad_script::label(script) } else { words };
                    let last = Last { script: script.to_owned(), on_page, says, step: None };
                    return self.begin_ai_step(waiting, last, false);
                }
                (Err(why), _) => Err(why),
                _ => Err("run needs the script".to_owned()),
            },
            "edit" => {
                let last = self.aide.guest(from).and_then(|g| g.last.clone());
                match last.ok_or("there is no script to edit\n  fix: send one with run".to_owned()).and_then(|last| {
                    let script = edited(&last.script, &call.arguments["edits"])?;
                    Ok(Last { script, ..last })
                }) {
                    Ok(last) => {
                        let step = last.step.and_then(|id| self.aide.step(id));
                        let stands = step.map(|s| (self.stands(s), self.is_last(s)));
                        // If the person went on from there, their work is not touched.
                        if stands == Some((Stands::Done, false)) {
                            Err("the design was changed since your last script, so it cannot be done over\n  fix: write a new script that goes on from how things are now".to_owned())
                        } else {
                            let again = stands == Some((Stands::Done, true));
                            return self.begin_ai_step(waiting, last, again);
                        }
                    }
                    Err(why) => Err(why),
                }
            }
            "undo" => self.undo_for_ai(from),
            "save" => self.save_for_ai(),
            _ => Err("this window does not know that".to_owned()),
        };
        waiting.call.reply.send(answer);
    }

    /// Whether nothing was changed since on that half.
    fn is_last(&self, step: &Step) -> bool {
        self.half(step.on_page).is_some_and(|d| d.versions.mark() == Some(step.mark))
    }

    fn undo_for_ai(&mut self, from: u64) -> Answer {
        let own = self.aide.steps.iter().rev().filter(|s| s.from == from);
        let done: Vec<&Step> = own.filter(|s| self.stands(s) == Stands::Done).collect();
        let Some(last) = done.first() else {
            return Err("there is no step of yours to take back".to_owned());
        };
        if !self.is_last(last) {
            return Err("the design was changed since your last step, so only the person can take it back".to_owned());
        }
        let (on_page, says) = (last.on_page, last.says.clone());
        self.take_one_back(on_page);
        if let Some(step) = self.aide.steps.iter_mut().rev().find(|s| s.from == from && !s.is_told) {
            step.is_told = true;
        }
        Ok(Content::Text(format!("took back: {says}")))
    }

    /// Takes the last change of a half back. The view stays where it is.
    fn take_one_back(&mut self, on_page: bool) {
        if self.on_schematic() != on_page {
            if let Some(doc) = self.half_mut(on_page) {
                doc.undo();
            }
            self.behind |= on_page;
            self.changed.all();
            self.unsettle();
            return self.retitle();
        }
        let path = |app: &App| app.doc.as_ref()?.pages.as_ref().map(|p| p.path().to_owned());
        let before = path(self);
        self.undo_or_redo(true);
        let Some(before) = before.filter(|b| path(self).as_ref() != Some(b)) else { return };
        let pages = self.doc.as_ref().and_then(|d| d.pages.as_ref());
        let sheet = pages.and_then(|p| p.design.sheets.iter().position(|s| s.path == before));
        if let Some(sheet) = sheet {
            self.show_sheet(sheet);
        }
    }

    fn save_for_ai(&mut self) -> Answer {
        if !self.is_unsaved() {
            return says("nothing changed since it was saved");
        }
        self.save(None);
        match self.is_unsaved() {
            false => says("saved"),
            true if self.question.is_some() => {
                Err("the files were changed by another program, so the window asks the person what to do".to_owned())
            }
            true if self.saving.is_some() => says("it is saved as soon as the copper areas are filled"),
            true => Err("the window could not save it, and tells the person why".to_owned()),
        }
    }

    fn picture_for_ai(&mut self, waiting: Waiting, on_page: bool) {
        let Some(doc) = self.half(on_page) else { return };
        let arguments = waiting.call.arguments.clone();
        let reply = waiting.call.reply;
        match &doc.pages {
            Some(pages) => {
                let design = pages.design.clone();
                self.compute.pool.spawn(move || reply.send(drawn(|| picture_of_sheet(&design, &arguments))));
            }
            None => {
                let board = doc.board.clone();
                self.compute.pool.spawn(move || reply.send(drawn(|| picture_of_board(&board, &arguments))));
            }
        }
    }

    /// Begins with a script in the background. `again` puts it in the place of the last step.
    fn begin_ai_step(&mut self, waiting: Waiting, last: Last, again: bool) {
        let Some(doc) = self.half(last.on_page) else { return };
        // What the person selected can be meant by "these".
        let is_shown = self.on_schematic() == last.on_page;
        let things = doc.selection.iter().filter(|t| is_shown && !matches!(t, Target::Net(_)));
        let selected: Vec<NodeId> = things.map(|t| doc.node(*t)).collect();
        let (send, result) = channel();
        let wake = self.wake.clone();
        let work = last.clone();
        let (before, work): (Before, Box<dyn FnOnce() -> Done + Send>) = match &doc.pages {
            None => {
                let board = doc.board.clone();
                let before = Before::Board(board.clone());
                (before, Box::new(move || on_board(&board, &work, &selected, again)))
            }
            Some(pages) => {
                let (design, sheet) = (pages.design.clone(), pages.sheet);
                let before = Before::Sheets(pages.nets.clone());
                (before, Box::new(move || on_sheets(&design, &work, sheet, &selected, again)))
            }
        };
        let run = move || {
            let done = work();
            if send.send(done).is_ok() {
                wake();
            }
        };
        match std::thread::Builder::new().stack_size(STACK).spawn(run) {
            Ok(_) => self.aide.running = Some(Running { waiting, last, before, result, done: None }),
            Err(e) => waiting.call.reply.send(Err(format!("the script could not start: {e}"))),
        }
    }

    /// Takes over what a script did, once it is done and the person has their hands free.
    fn finish_ai_step(&mut self) {
        let Some(running) = &mut self.aide.running else { return };
        if running.done.is_none() {
            match running.result.try_recv() {
                Ok(done) => running.done = Some(done),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    let Some(running) = self.aide.running.take() else { return };
                    let why = "the script stopped because of a fault in Falkonda, and nothing was changed";
                    return running.waiting.call.reply.send(Err(why.to_owned()));
                }
            }
        }
        let Some(mut running) = self.aide.running.take() else { return };
        let Some(done) = running.done.take() else { return };
        if done.after.is_some() {
            if let Some(why) = self.ai_has_to_wait() {
                if running.waiting.until <= self.now {
                    return running.waiting.call.reply.send(Err(format!("{why}. Nothing was changed")));
                }
                running.done = Some(done);
                self.aide.running = Some(running);
                return;
            }
            let is_same = self.half(running.last.on_page).is_some_and(|d| match (&running.before, &d.pages) {
                (Before::Board(b), None) => Arc::ptr_eq(b, &d.board),
                (Before::Sheets(n), Some(p)) => Arc::ptr_eq(n, &p.nets),
                _ => false,
            });
            if !is_same {
                // The person was quicker. What they did stays, and the script runs on that.
                let Running { waiting, last, .. } = running;
                if waiting.until <= self.now {
                    let why = "the person changes the design right now, so nothing was done\n  fix: try again in a moment";
                    return waiting.call.reply.send(Err(why.to_owned()));
                }
                if done.replaces {
                    let why = "the person changed the design while your script ran, so nothing was done\n  fix: look at it, then write a new script";
                    return waiting.call.reply.send(Err(why.to_owned()));
                }
                return self.begin_ai_step(waiting, last, false);
            }
        }
        // The copy that is let go of would else make the board be copied once more.
        let Running { waiting, last, before, .. } = running;
        drop(before);
        let answer = self.take_ai_step(waiting.from, last, done);
        waiting.call.reply.send(answer);
    }

    fn take_ai_step(&mut self, from: u64, mut last: Last, done: Done) -> Answer {
        let Done { answer, after, replaces, nodes } = done;
        let mut text = answer.text;
        if !answer.ok {
            if let Some(g) = self.aide.guest(from) {
                // It can be mended with `edit`, and the step from before stays if there was one.
                g.last = Some(last);
            }
            text += "nothing was changed";
            return Err(text);
        }
        let on_page = last.on_page;
        if let Some(after) = after {
            let before = last.step.filter(|_| replaces);
            let is_shown = self.on_schematic() == on_page;
            let was_whole = self.shows_whole();
            if let Some(doc) = self.half_mut(on_page) {
                doc.take_ai(after, replaces, answer.changed);
            }
            self.behind |= on_page;
            if is_shown {
                self.after_change();
                self.keep_whole(was_whole);
            } else {
                self.changed.all();
                self.unsettle();
                self.retitle();
            }
            self.aide.steps.retain(|s| Some(s.id) != before);
            last.step = None;
            if answer.changed {
                let what = self.words_for(on_page, &nodes);
                let mark = self.half(on_page).and_then(|d| d.versions.mark());
                if let Some(mark) = mark {
                    self.aide.count += 1;
                    let id = self.aide.count;
                    let says = last.says.clone();
                    text += &format!("changed: {what}\n");
                    self.aide.steps.push(Step { id, from, says, on_page, mark, nodes, what, is_told: false });
                    last.step = Some(id);
                    self.aide.is_longer = true;
                    self.light_up(id);
                    if self.aide.follows {
                        self.go_to_step(id);
                    }
                    if self.aide.asks_first {
                        self.aide.undecided = Some(id);
                        text += "the person looks at it now and decides whether it stays\n";
                    }
                }
            }
        } else {
            last.step = None;
        }
        if let Some(g) = self.aide.guest(from) {
            g.last = Some(last);
        }
        let news = self.news_for(from);
        says(format!("{text}{news}"))
    }

    /// Puts what another program did among the steps.
    pub(crate) fn list_outside(&mut self, Outside { on_page, says, nodes, is_ours }: Outside) {
        let says = plain(&says);
        let what = self.words_for(on_page, &nodes);
        let Some(mark) = self.half(on_page).and_then(|d| d.versions.mark()) else { return };
        self.aide.count += 1;
        let id = self.aide.count;
        // The steps and how to follow them are shown once. Who closes them does not want them.
        if self.aide.steps.is_empty() && is_ours && !self.aide.open && self.beside().is_empty() && !self.is_comparing() && !self.is_at_start() {
            self.aide_or_not();
        }
        if !self.aide.open {
            self.tell(format!("{says}: {what}"), false);
        }
        self.aide.steps.push(Step { id, from: 0, says, on_page, mark, nodes, what, is_told: true });
        self.aide.is_longer = true;
        self.light_up(id);
        if self.aide.follows {
            self.go_to_step(id);
        }
    }

    /// What a step touched, in a few words.
    fn words_for(&self, on_page: bool, nodes: &[(usize, Vec<NodeId>)]) -> String {
        let Some(doc) = self.half(on_page) else { return String::new() };
        let count: usize = nodes.iter().map(|n| n.1.len()).sum();
        let targets = doc.touched_here(nodes);
        // Each part once, without its names and pads.
        let whole: Vec<Target> = targets.iter().copied().filter(|t| match *t {
            Target::Item(i) => doc.part_of(i).is_none_or(|p| !targets.contains(&Target::Part(p))),
            _ => true,
        }).take(2000).collect();
        let unit = self.unit;
        let kinds: Vec<String> = whole.iter().map(|&t| match t {
            Target::Part(_) if !on_page => "part".to_owned(),
            _ => doc.facts(t, unit).kind.to_string(),
        }).collect();
        match (kinds.is_empty(), count) {
            (false, _) => counted(&kinds),
            (true, 0) => "something was removed".to_owned(),
            (true, 1) => "1 thing on another sheet".to_owned(),
            (true, n) => format!("{n} things on other sheets"),
        }
    }

    /// What an AI has to know that happened without it.
    fn news_for(&mut self, from: u64) -> String {
        let mut out = String::new();
        let stands: Vec<Stands> = self.aide.steps.iter().map(|s| self.stands(s)).collect();
        for (s, stands) in self.aide.steps.iter_mut().zip(stands) {
            if s.from == from && stands != Stands::Done && !std::mem::replace(&mut s.is_told, true) {
                out += &format!("note: the person took back your step: {}\n", s.says);
            }
        }
        let own: HashSet<Mark> = self.aide.steps.iter().map(|s| s.mark).collect();
        for on_page in [true, false] {
            let now = self.half(on_page).and_then(|d| d.versions.mark());
            let since = self.aide.guest(from).map(|g| g.seen[usize::from(!on_page)]);
            let others = self.half(on_page).map_or(0, |d| d.versions.since(since.flatten(), &own));
            let what = if on_page { "schematic" } else { "board" };
            if others > 0 {
                out += &format!("note: the {what} was also changed by the person or by Falkonda itself since\n");
            }
            if let Some(g) = self.aide.guest(from) {
                g.seen[usize::from(!on_page)] = now;
            }
        }
        out
    }

    fn as_ai_sees_it(&mut self, from: u64) -> String {
        let Some(doc) = &self.doc else { return String::new() };
        let mut out = format!("The design '{}' is open in Falkonda.\n", doc.name());
        for d in self.halves() {
            out += &match &d.pages {
                Some(p) => {
                    let names: Vec<&str> = (0..p.design.sheets.len()).map(|i| p.sheet_name(i)).collect();
                    let parts = p.design.parts.iter().filter(|q| !q.reference.starts_with('#')).count();
                    format!("schematic: {parts} parts, sheets: {}\n", names.join(", "))
                }
                None => {
                    let b = &d.board;
                    let open = d.loose.as_ref().map_or(String::new(), |l| format!(", {} open connections", l.lines.len()));
                    let (parts, tracks, vias) = (b.footprints.len(), b.tracks.len(), b.vias.len());
                    format!("board: {parts} parts, {tracks} tracks, {vias} vias{open}\n")
                }
            };
        }
        out += &match &doc.pages {
            Some(p) => format!("The person looks at the schematic, sheet {}.\n", p.sheet_name(p.sheet)),
            None => "The person looks at the board.\n".to_owned(),
        };
        let selected = &doc.selection;
        if !selected.is_empty() {
            let names: Vec<String> = selected.iter().take(NAMED).map(|t| doc.brief(*t)).collect();
            let more = selected.len().saturating_sub(NAMED);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            out += &format!("Selected there (`selected` in scripts): {}{more}.\n", names.join("; "));
        }
        if self.is_unsaved() {
            out += "Not everything is saved yet.\n";
        }
        if self.looks_only() {
            out += "The person only looks: nothing can be changed until they allow it.\n";
        }
        if self.aide.stopped {
            out += "The person stopped you: wait until they let you go on.\n";
        }
        if self.aide.undecided.is_some() {
            out += "The person still decides whether your last step stays.\n";
        }
        out + &self.news_for(from)
    }

    /// Stops all work of AI programs, or lets them go on.
    pub fn stop_ai(&mut self, is_stopped: bool) {
        self.aide.stopped = is_stopped;
        if let Some(running) = self.aide.running.take_if(|_| is_stopped) {
            // Its thread ends by itself, and nobody takes what it did.
            running.waiting.call.reply.send(Err(STOPPED.to_owned()));
        }
    }

    /// Keeps the step that waits for it, or takes it back.
    pub fn decide_ai_step(&mut self, keeps: bool) {
        let Some(id) = self.aide.undecided.take() else { return };
        if !keeps {
            self.take_back_ai(id);
        }
    }

    /// How many changes go if this step is taken back, and how many of them are not of an AI.
    fn goes_with(&self, id: u64) -> (usize, usize) {
        let own: HashSet<Mark> = self.aide.steps.iter().map(|s| s.mark).collect();
        let Some(step) = self.aide.step(id) else { return (0, 0) };
        let Some(doc) = self.half(step.on_page) else { return (0, 0) };
        doc.versions.from(step.mark, &own)
    }

    /// Takes a step back, and all changes that came after it on that half.
    pub fn take_back_ai(&mut self, id: u64) {
        let (count, _) = self.goes_with(id);
        let Some((on_page, says)) = self.aide.step(id).map(|s| (s.on_page, s.says.clone())) else { return };
        if count == 0 || self.refuses() {
            return;
        }
        self.cancel_move();
        for _ in 0..count {
            self.take_one_back(on_page);
        }
        (self.aide.lit, self.aide.warned) = (None, None);
        self.aide.relit = true;
        if self.aide.undecided.is_some_and(|u| self.aide.step(u).is_none_or(|s| self.stands(s) != Stands::Done)) {
            self.aide.undecided = None;
        }
        let words = match count {
            1 => format!("Taken back: {says}"),
            n => format!("Taken back: {n} changes, from \"{says}\" on"),
        };
        self.tell(words, false);
    }

    /// Lets what a step touched shine on the design for a while.
    fn light_up(&mut self, id: u64) {
        let Some(step) = self.aide.step(id) else { return };
        self.aide.lit = Some(Lit { on_page: step.on_page, nodes: step.nodes.clone(), since: self.now });
        self.aide.relit = true;
    }

    /// Shows the place where a step did something, on whatever half and sheet that is.
    pub(crate) fn go_to_step(&mut self, id: u64) {
        let Some(step) = self.aide.step(id) else { return };
        let (on_page, nodes) = (step.on_page, step.nodes.clone());
        self.aide.leads = true;
        if self.on_schematic() != on_page {
            if self.half(on_page).is_none() {
                return;
            }
            self.switch();
        }
        let design = self.doc.as_ref().and_then(|d| d.pages.as_ref());
        if let Some(pages) = design {
            let page = pages.design.sheets[pages.sheet].page;
            let is_here = nodes.iter().any(|(p, n)| *p == page && !n.is_empty());
            let first = nodes.iter().find(|(_, n)| !n.is_empty()).map(|n| n.0);
            let sheet = first.and_then(|p| pages.design.sheets.iter().position(|s| s.page == p));
            if let Some(sheet) = sheet.filter(|_| !is_here) {
                self.show_sheet(sheet);
            }
        }
        let Some(doc) = &self.doc else { return };
        let area = doc.bounds_of(&doc.touched_here(&nodes));
        // What is well in view already stays where it is.
        if area != Rect::EMPTY && !area.is_empty() && !(self.sees(area) && self.sees_whole(area)) {
            self.zoom_to(area);
        }
    }

    /// Whether the design is in view as when it was opened, so that nobody looks at a certain place.
    pub(crate) fn shows_whole(&self) -> bool {
        let Some(doc) = self.doc.as_ref().filter(|_| !self.in_space()) else { return false };
        (self.camera.moving() && self.aide.widens) || self.sees_whole(doc.first_view())
    }

    /// Who saw all of a design goes on to see all of it while it grows. The view only ever becomes
    /// wider by that, so that it stays calm.
    pub(crate) fn keep_whole(&mut self, was_whole: bool) {
        let Some(area) = self.doc.as_ref().map(Document::outline).filter(|_| was_whole && !self.aide.follows) else { return };
        self.aide.widens = !self.sees_whole(area);
        if !self.aide.widens {
            return;
        }
        let ([left, top, right, bottom], [w, h]) = (self.insets(), self.camera.size());
        let corners = [[left, top], [w - right, h - bottom]].map(|p| {
            let [x, y] = self.camera.to_board(p);
            ecad_geom::pt(x as i32, y as i32)
        });
        self.camera.fly(area.union(Rect::of(corners)), self.insets(), 1.0);
    }

    /// The person moved the view, so it no longer goes where the AI works.
    pub(crate) fn stop_following_ai(&mut self) {
        if std::mem::take(&mut self.aide.follows) {
            self.tell("You moved the view, so it no longer follows the AI".to_owned(), false);
        }
    }

    /// New shapes for what is lit, if they are needed, and how bright it is.
    pub(crate) fn lit_by_ai(&mut self, is_changed: bool) -> (Option<Option<ecad_scene::Scene>>, f32) {
        let is_new = std::mem::take(&mut self.aide.relit) || is_changed;
        let on_page = self.on_schematic();
        let lit = self.aide.lit.as_ref().filter(|l| l.on_page == on_page);
        let (Some(lit), Some(doc)) = (lit, &self.doc) else {
            return (is_new.then_some(None), 0.0);
        };
        let left = LIT + FADES - (self.now - lit.since);
        let bright = (left / FADES).clamp(0.0, 1.0) as f32;
        let shapes = is_new.then(|| {
            let targets = doc.touched_here(&lit.nodes);
            (!targets.is_empty()).then(|| doc.extract(&targets))
        });
        (shapes, bright)
    }

    /// Whether what is lit gets darker right now.
    pub(crate) fn fades_ai(&self) -> bool {
        self.aide.lit.as_ref().is_some_and(|l| self.now - l.since >= LIT)
    }

    /// When something here changes by itself, in seconds from now.
    pub(crate) fn time_to_aide(&self) -> Option<f64> {
        let left = |at: f64| (at - self.now).max(0.0);
        let lit = self.aide.lit.as_ref().map(|l| left(l.since + LIT));
        let running = self.aide.running.iter().filter(|r| r.done.is_some()).map(|r| left(r.waiting.until));
        let waits = self.aide.queue.iter().map(|w| left(w.until));
        let own = waits.chain(running).chain(lit).reduce(f64::min);
        // The panel shows that something runs.
        let is_seen = self.shows_aide() && self.aide.running.is_some();
        own.into_iter().chain(is_seen.then_some(0.05)).reduce(f64::min)
    }

    /// Looks for AI programs on this computer, after telling one of them of us.
    fn look_for_programs(&mut self, connect: Option<Program>) {
        let Some(home) = self.aide.home.clone() else { return };
        let (send, looking) = channel();
        let (server, wake) = (self.aide.server.clone(), self.wake.clone());
        let programs = &mut self.aide.programs;
        (programs.busy, programs.said) = (connect.as_ref().map(|p| p.name), None);
        std::thread::spawn(move || {
            let said = connect.map(|p| match p.connect(&server) {
                Ok(()) => Ok(format!("{} knows Falkonda now. Start it again if it is open.", p.name)),
                Err(why) => Err(format!("{} could not be connected: {why}. Copy the setup below and add it by hand.", p.name)),
            });
            let found = ecad_link::programs::found(&home).into_iter();
            let found = found.map(|p| {
                let knows = p.knows(&server);
                (p, knows)
            });
            if send.send((found.collect(), said)).is_ok() {
                wake();
            }
        });
        programs.looking = Some(looking);
    }

    fn hear_programs(&mut self) {
        let programs = &mut self.aide.programs;
        let Some(Ok((found, said))) = programs.looking.as_ref().map(Receiver::try_recv) else { return };
        (programs.found, programs.said) = (found, said);
        (programs.looking, programs.busy) = (None, None);
    }
}

/// How AI programs start this one: by the command `ecad` if it is ours, as that stays when a new
/// version comes, or else by its file.
pub fn server() -> Vec<String> {
    let Ok(program) = std::env::current_exe() else { return Vec::new() };
    let real = program.canonicalize().ok();
    let command = crate::install::command_folder().map(|f| f.join("ecad"));
    let command = command.filter(|c| real.is_some() && c.canonicalize().ok() == real);
    let program = command.unwrap_or(program);
    vec![program.to_string_lossy().into_owned(), "serve".to_owned()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_are_counted_in_words() {
        let all = |kinds: &[&str]| counted(&kinds.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>());
        assert_eq!(all(&[]), "");
        assert_eq!(all(&["Track"]), "1 track");
        assert_eq!(all(&["Track", "part", "Track"]), "2 tracks and 1 part");
        assert_eq!(all(&["a", "a", "b", "c", "d"]), "2 as, 1 b, 1 c and 1 more");
    }

    #[test]
    fn words_of_an_ai_are_one_short_line() {
        assert_eq!(plain(" Move\nthe  plug\u{1b}[31m "), "Move the plug [31m");
        assert_eq!(plain(&"x".repeat(500)).chars().count(), WORDS);
    }

    #[test]
    fn only_what_changed_is_touched() {
        let old = Doc::parse("(kicad_pcb (a 1) (b (c 2)) (d 3))").unwrap();
        let mut new = old.clone();
        let c = new.find(new.find(new.root(), "b").unwrap(), "c").unwrap();
        new.set_atom(new.arg(c, 0).unwrap(), "5");
        let d = new.find(new.root(), "d").unwrap();
        new.remove(new.root(), d);
        let e = new.new_from_text("(e 1)").unwrap();
        new.append(new.root(), e);
        let heads: Vec<_> = touched(&old, &new).into_iter().map(|n| new.head(n).unwrap().to_owned()).collect();
        assert_eq!(heads, ["b", "e"]);
    }
}
