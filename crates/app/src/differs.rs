//! "What has changed": the design beside an earlier state of itself or another file. Each difference in words, and on
//! the design in two colours: what is new, and what was there before.

use crate::app::{App, Command, Request};
use crate::checks::Seen;
use crate::document::{Document, Target};
use crate::theme::{self, Color};
use crate::ui::{Area, Side, id, text};
use ecad_board::Board;
use ecad_diff::{Change, Commit, Did, Kind, Place, State, What, commits, summary};
use ecad_earlier::Version;
use ecad_geom::Rect;
use ecad_merge::{Clash, Winner};
use ecad_render::Paint;
use ecad_scene::Scene;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, UNIX_EPOCH};

const STEP: f32 = 16.0;
const GAP: f32 = 7.0;
const ROW: f32 = 50.0;
/// How many commits are offered.
const COMMITS: usize = 30;

/// What the design is compared with.
#[derive(Clone)]
enum Base {
    /// The files as they are.
    Saved,
    Version(Version),
    Commit(Commit),
    /// What git could not merge by itself.
    Other(String),
    File(PathBuf),
}

impl Base {
    /// As a title, and what more there is to know.
    fn words(&self) -> (String, String) {
        match self {
            Base::Saved => ("The last save".to_owned(), "Without what you did since".to_owned()),
            Base::Version(v) => (v.age(), v.then()),
            Base::Commit(c) => {
                (c.title.clone(), format!("{}, git {}", ecad_earlier::ago(UNIX_EPOCH + Duration::from_secs(c.when)), c.id))
            }
            Base::Other(id) => ("The other side of the merge".to_owned(), format!("git {id}. The file has yours where both changed the same")),
            Base::File(f) => (f.file_name().unwrap_or_default().to_string_lossy().into_owned(), "Another file".to_owned()),
        }
    }

    fn read(&self, path: &Path) -> Result<State, String> {
        match self {
            Base::Saved => State::open(path),
            Base::Version(v) => State::of_texts(path, v.read().map_err(|e| e.to_string())?),
            Base::Commit(c) => State::of_git(path, &c.id),
            Base::Other(id) => State::of_git(path, id),
            Base::File(f) => State::open(f),
        }
    }

    fn texts(&self, path: &Path) -> Result<Vec<Content>, String> {
        match self {
            Base::Saved => ecad_diff::file_texts(path),
            Base::Version(v) => v.read().map_err(|e| e.to_string()),
            Base::Commit(c) => ecad_diff::git_texts(path, &c.id),
            Base::Other(id) => ecad_diff::git_texts(path, id),
            Base::File(f) => ecad_diff::file_texts(f),
        }
    }

    /// Somebody else's work, and not an earlier state of this one.
    fn is_theirs(&self) -> bool {
        matches!(self, Base::File(_) | Base::Other(_))
    }
}

/// What the design was like, ready to be drawn.
struct Old {
    base: Base,
    doc: Document,
    project: Option<String>,
}

type Content = (PathBuf, String);

/// Two states put together.
struct Joined {
    what: What,
    files: Vec<PathBuf>,
    note: Note,
}

/// What there is to say about it.
struct Note {
    /// The state that both started from.
    base: String,
    clashes: Vec<Clash>,
    twice: Vec<String>,
    /// What was in the list before. A name that is no longer there is settled.
    listed: HashSet<String>,
}

/// What the work in the background sends.
enum News {
    Choices(Vec<Base>),
    Old(Box<Old>),
    Found(Box<Old>, Vec<Change>, Vec<(usize, usize)>),
    No(Base, String),
    Joined(Box<Old>, Result<Box<Joined>, String>),
}

#[derive(Default)]
pub(crate) struct Differs {
    pub open: bool,
    /// The design that all of this is about.
    path: PathBuf,
    choices: Vec<Base>,
    /// The list to choose from is shown.
    chooses: bool,
    work: Option<Receiver<News>>,
    old: Option<Box<Old>>,
    seen: Seen,
    found: Option<Vec<Change>>,
    /// The sheets that are the same one: before, and now.
    sheets: Vec<(usize, usize)>,
    trouble: Option<String>,
    shown: Option<usize>,
    also_looks: bool,
    /// The next file is to be compared with.
    asks: bool,
    drawn: Option<Lit>,
    /// After putting two together.
    note: Option<Note>,
    is_joining: bool,
}

/// The shapes of what differs, on the sheet that is shown.
struct Lit {
    sheet: usize,
    new: Option<Scene>,
    gone: Option<Scene>,
    fills: [bool; 2],
}

enum Pressed {
    Close,
    Choose,
    Take(Base),
    File,
    Show(usize),
    Looks,
    Back(usize),
    Join,
}

/// A copy of what is open, for another thread.
enum Now {
    Board(Arc<Board>),
    Pages(Box<ecad_schematic::Design>),
}

fn compare(old: &Old, now: &Now, path: &Path) -> (Vec<Change>, Vec<(usize, usize)>) {
    match (now, &old.doc.pages) {
        (Now::Pages(new), Some(p)) => (ecad_diff::designs(&p.design, new), ecad_diff::same_sheets(&p.design, new)),
        (Now::Board(new), None) => {
            let mut all = ecad_diff::boards(&old.doc.board, new);
            let project = std::fs::read_to_string(path.with_extension("kicad_pro")).ok();
            if let (Some(a), Some(b)) = (&old.project, &project) {
                all.extend(ecad_diff::rules(a, b));
            }
            (ecad_diff::in_order(all), vec![(0, 0)])
        }
        _ => (Vec::new(), Vec::new()),
    }
}

fn load(base: Base, path: &Path) -> Result<Box<Old>, (Base, String)> {
    let state = match base.read(path) {
        Ok(state) => state,
        Err(e) => return Err((base, e)),
    };
    let doc = match state.what {
        What::Board(b) => Document::new(path.to_owned(), *b),
        What::Pages(d) => Document::schematic(path.to_owned(), *d),
    };
    Ok(Box::new(Old { base, doc, project: state.project }))
}

/// Files by their places beside the first one, which can have another name on the other side.
fn by_place(top: &Path, all: Vec<Content>) -> Vec<(PathBuf, String)> {
    let whole = |p: &Path| dunce::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    let top = whole(top);
    let folder = top.parent().unwrap_or(Path::new("")).to_owned();
    let ending = top.extension().unwrap_or_default().to_owned();
    let all = all.into_iter().filter(|f| f.0.extension() == Some(&ending));
    all.map(|(path, text)| {
        let path = whole(&path);
        let place = if path == top { PathBuf::new() } else { path.strip_prefix(&folder).unwrap_or(&path).to_owned() };
        (place, text)
    })
    .collect()
}

/// Puts the work of two people together. The state that both started from is that of which the other one has
/// changed the least.
fn join(old: &Old, choices: &[Base], mine: Vec<Content>, path: &Path) -> Result<Box<Joined>, String> {
    let theirs = old.base.texts(path)?;
    let far = |b: &Base| -> Option<usize> {
        let state = b.read(path).ok()?;
        Some(match (&state.what, &old.doc.pages) {
            (What::Pages(d), Some(p)) => ecad_diff::designs(d, &p.design).len(),
            (What::Board(b), None) => ecad_diff::boards(b, &old.doc.board).len(),
            _ => return None,
        })
    };
    let known = choices.iter().filter(|b| !b.is_theirs());
    let (base, _) = known.filter_map(|b| Some((b, far(b)?))).min_by_key(|b| b.1).ok_or(
        "nobody knows what both started from, as no earlier state is kept. Click the changes below one by one to take them",
    )?;
    let their_top = if let Base::File(f) = &old.base { f.as_path() } else { path };
    let before = by_place(path, base.texts(path)?);
    let (mine, theirs) = (by_place(path, mine), by_place(their_top, theirs));
    let of = |all: &[Content], place: &Path| all.iter().find(|f| f.0 == place).map_or(String::new(), |f| f.1.clone());
    let mut note = Note { base: base.words().0, clashes: Vec::new(), twice: Vec::new(), listed: HashSet::new() };
    let mut texts = Vec::new();
    let top = dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let name = path.to_string_lossy();
    for (place, mine) in &mine {
        let theirs = of(&theirs, place);
        // A page that they no longer have goes with its sheet.
        let text = if theirs.is_empty() {
            mine.clone()
        } else {
            let done = ecad_merge::merge(&name, &of(&before, place), mine, &theirs, Winner::Mine)?;
            note.clashes.extend(done.clashes);
            note.twice.extend(done.twice);
            done.text
        };
        let own = if place.as_os_str().is_empty() { top.clone() } else { top.with_file_name("").join(place) };
        texts.push((own, text));
    }
    for (place, text) in theirs.iter().filter(|t| !mine.iter().any(|m| m.0 == t.0)) {
        texts.push((top.with_file_name("").join(place), text.clone()));
    }
    let files = texts.iter().map(|t| t.0.clone()).collect();
    let mut what = State::of_texts(path, texts)?.what;
    if let What::Board(board) = &mut what
        && !board.zones.is_empty()
    {
        let new = ecad_fill::refill(Board::clone(board));
        board.edit("Fill zones", |e| new.store(e)).map_err(|e| e.to_string())?;
    }
    Ok(Box::new(Joined { what, files, note }))
}

impl Document {
    /// What these nodes of its page or board are drawn as.
    fn drawn_as(&self, nodes: &HashSet<ecad_sexpr::NodeId>) -> Vec<Target> {
        let parts = (0..self.part_total() as u32).map(Target::Part);
        let items = (0..self.scene.items.len() as u32).map(Target::Item);
        parts.chain(items).filter(|t| nodes.contains(&self.node(*t))).collect()
    }
}

impl Differs {
    /// What both changed otherwise and still is as I have it.
    fn unsettled(&self) -> Vec<&Clash> {
        let Some(note) = &self.note else { return Vec::new() };
        let is_settled = |c: &&Clash| {
            let name = c.what.split(": ").next().unwrap_or_default();
            note.listed.contains(name) && self.found.as_ref().is_some_and(|all| all.iter().all(|f| f.name != name))
        };
        note.clashes.iter().filter(|c| !is_settled(c)).collect()
    }

    fn visible(&self, c: &Change) -> bool {
        self.also_looks || !c.only_looks
    }

    /// The places that are lit: of the change that is shown, or of all.
    fn places(&self, sheet: usize, is_new: bool) -> HashSet<ecad_sexpr::NodeId> {
        let all = self.found.iter().flatten().enumerate();
        let all = all.filter(|(i, c)| self.shown.map_or(self.visible(c), |s| s == *i));
        let places = all.flat_map(|(_, c)| if is_new { &c.new } else { &c.old });
        places.filter(|p| p.sheet == sheet).map(|p| p.node).collect()
    }
}

impl App {
    pub(crate) fn differs_or_not(&mut self) {
        let was_whole = self.sees_all();
        self.differs.open = !self.differs.open;
        if self.differs.open {
            self.close_beside(Command::Differs);
            self.differs = Differs { open: true, ..Differs::default() };
        } else {
            self.differs = Differs::default();
        }
        self.changed.all();
        if was_whole && !self.sees_all() {
            self.run(Command::Fit);
        }
    }

    pub(crate) fn shows_differs(&self) -> bool {
        self.differs.open && !self.is_at_start() && self.doc.is_some() && !self.in_space()
    }

    /// Whether the design is dark, with what differs in light.
    pub(crate) fn lights_differs(&self) -> bool {
        self.shows_differs() && self.differs.drawn.is_some()
    }

    /// The differences that are listed, once they are known.
    pub fn differences(&self) -> Option<Vec<&Change>> {
        let found = self.differs.found.as_ref()?;
        Some(found.iter().filter(|c| self.differs.visible(c)).collect())
    }

    pub(crate) fn forget_differs(&mut self) {
        self.differs = Differs { open: self.differs.open, ..Differs::default() };
    }

    /// Compares with this file, if one was asked for.
    pub(crate) fn take_other(&mut self, file: &Path) -> bool {
        let is_design = file.extension().is_some_and(|e| e == "kicad_pcb" || e == "kicad_sch");
        if !std::mem::take(&mut self.differs.asks) || !self.shows_differs() || !is_design {
            return false;
        }
        self.begin_differs(Some(Base::File(file.to_owned())));
        true
    }

    pub(crate) fn asks_no_more(&mut self) {
        self.differs.asks = false;
    }

    /// Reads what to compare with in the background. `None` takes what fits best.
    fn begin_differs(&mut self, base: Option<Base>) {
        let Some(doc) = &self.doc else { return };
        let (send, work) = channel();
        let (path, wake, store) = (doc.path.clone(), self.wake.clone(), self.store.clone());
        let is_unsaved = doc.is_unsaved();
        let first = base.is_none();
        self.differs.path = path.clone();
        (self.differs.chooses, self.differs.shown, self.differs.trouble) = (false, None, None);
        (self.differs.found, self.differs.old, self.differs.drawn) = (None, None, None);
        (self.differs.note, self.differs.is_joining) = (None, false);
        self.changed.all();
        std::thread::spawn(move || {
            let base = base.or_else(|| {
                let versions = store.map_or(Vec::new(), |s| s.versions(&path));
                let versions = versions.into_iter().filter(|v| !v.is_now()).map(Base::Version);
                let other = ecad_diff::other_side(&path).map(Base::Other);
                let saved = is_unsaved.then_some(Base::Saved).filter(|_| path.is_file());
                let commits = commits(&path, COMMITS).into_iter().map(Base::Commit);
                let all: Vec<Base> = other.into_iter().chain(saved).chain(versions).chain(commits).collect();
                let best = all.first().cloned();
                let _ = send.send(News::Choices(all));
                best
            });
            if let Some(base) = base {
                let _ = send.send(match load(base, &path) {
                    Ok(old) => News::Old(old),
                    Err((base, why)) => News::No(base, why),
                });
            }
            // That it is over is news too.
            drop(send);
            wake();
        });
        self.differs.work = Some(work);
        if first {
            self.differs.choices.clear();
        }
    }

    /// Follows the design: takes what was found, and compares again after a change.
    pub(crate) fn look_at_differs(&mut self) {
        if !self.differs.open {
            return;
        }
        let Some(doc) = &self.doc else { return };
        if self.differs.path != doc.path {
            return self.begin_differs(None);
        }
        while let Some(work) = &self.differs.work {
            match work.try_recv() {
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    let d = &mut self.differs;
                    d.work = None;
                    if d.old.is_none() && d.trouble.is_none() && !d.chooses {
                        d.is_joining = false;
                        d.trouble = Some(format!("This cannot be compared: {}", crate::parts::FAULT));
                    }
                }
                Ok(News::Choices(all)) => {
                    // With nothing to compare with one has to choose.
                    self.differs.chooses |= all.is_empty();
                    self.differs.choices = all;
                }
                Ok(News::Old(old)) => self.differs.old = Some(old),
                Ok(News::Found(old, found, sheets)) => {
                    let d = &mut self.differs;
                    // The one that is shown stays, if it is still there.
                    let kept = d.shown.and_then(|i| d.found.as_ref()?.get(i));
                    d.shown = kept.and_then(|k| found.iter().position(|c| c.kind == k.kind && c.name == k.name));
                    (d.old, d.found, d.sheets, d.drawn) = (Some(old), Some(found), sheets, None);
                }
                Ok(News::Joined(old, joined)) => {
                    (self.differs.old, self.differs.is_joining) = (Some(old), false);
                    match joined {
                        Ok(j) => self.take_joined(*j),
                        Err(why) => self.tell(format!("This cannot be put together: {why}"), true),
                    }
                }
                Ok(News::No(base, why)) => {
                    let name = base.words().0;
                    self.differs.trouble = Some(format!("“{name}” cannot be compared: {why}"));
                }
            }
        }
        let Some(doc) = &self.doc else { return };
        let is_new = self.differs.found.is_none() || !self.differs.seen.is(doc, None);
        if is_new
            && !self.has_hands_full()
            && let Some(old) = self.differs.old.take()
        {
            if old.doc.is_schematic() != doc.is_schematic() {
                self.differs.trouble = Some("A board and a schematic cannot be compared".to_owned());
                return;
            }
            self.differs.seen = Seen::of(doc, None);
            let now = match &doc.pages {
                Some(p) => Now::Pages(Box::new(p.design.clone())),
                None => Now::Board(doc.board.clone()),
            };
            let (send, work) = channel();
            let (wake, path) = (self.wake.clone(), doc.path.clone());
            std::thread::spawn(move || {
                let (found, sheets) = compare(&old, &now, &path);
                // Whoever changes the board next need not copy it.
                drop(now);
                let _ = send.send(News::Found(old, found, sheets));
                drop(send);
                wake();
            });
            self.differs.work = Some(work);
            return;
        }
        self.light_differs();
    }

    /// Puts the other one's changes to mine, in the background.
    pub fn join_theirs(&mut self) {
        if self.refuses() || self.differs.work.is_some() {
            return;
        }
        let (Some(doc), Some(old)) = (&self.doc, self.differs.old.take()) else { return };
        let (choices, path) = (self.differs.choices.clone(), doc.path.clone());
        let mine = doc.texts().into_iter().map(|(p, t)| (p, String::from_utf8_lossy(&t).into_owned())).collect();
        let (send, work) = channel();
        let wake = self.wake.clone();
        self.differs.seen = Seen::of(doc, None);
        std::thread::spawn(move || {
            let joined = join(&old, &choices, mine, &path);
            let _ = send.send(News::Joined(old, joined));
            drop(send);
            wake();
        });
        (self.differs.work, self.differs.is_joining) = (Some(work), true);
    }

    fn take_joined(&mut self, joined: Joined) {
        const LABEL: &str = "Put two versions together";
        let is_same = self.doc.as_ref().is_some_and(|d| self.differs.seen.is(d, None));
        if !is_same || self.has_hands_full() {
            return self.tell("The design has changed meanwhile, so nothing was put together. Try again".to_owned(), true);
        }
        self.drop_tool();
        let Some(doc) = &mut self.doc else { return };
        let done = match joined.what {
            What::Board(board) => {
                let old = Board::clone(&doc.board);
                doc.take_board(board.in_place_of(old, LABEL));
                Ok("Both are in it now. Undo brings back yours alone")
            }
            What::Pages(design) => {
                let done = doc.take_pages(*design, &joined.files, self.store.as_ref(), LABEL);
                done.map(|()| "Both are in it now. Yours alone is under Earlier versions")
            }
        };
        match done {
            Ok(words) => {
                let listed = self.differs.found.iter().flatten().map(|c| c.name.clone()).collect();
                self.differs.note = Some(Note { listed, ..joined.note });
                self.after_change();
                self.tell(words.to_owned(), false);
            }
            Err(e) => self.tell(format!("This cannot be put together: {e}"), true),
        }
    }

    /// What both changed otherwise, after two were put together.
    pub fn both_changed(&self) -> Vec<String> {
        self.differs.unsettled().iter().map(|c| format!("{}: yours {}, theirs {}", c.what, c.mine, c.theirs)).collect()
    }

    /// Picks out the shapes of what differs, on the sheet that is shown now.
    fn light_differs(&mut self) {
        let Some(doc) = &self.doc else { return };
        let sheet = doc.pages.as_ref().map_or(0, |p| p.sheet);
        let d = &mut self.differs;
        if d.found.is_none() || d.drawn.as_ref().is_some_and(|l| l.sheet == sheet) {
            return;
        }
        let new = doc.drawn_as(&d.places(sheet, true));
        let before = d.sheets.iter().find(|s| s.1 == sheet).map(|s| s.0);
        let nodes = before.map(|s| d.places(s, false)).unwrap_or_default();
        let mut gone = Vec::new();
        if let Some(old) = &mut d.old {
            if let Some(s) = before.filter(|_| !nodes.is_empty()) {
                old.doc.show_sheet(s);
            }
            gone = old.doc.drawn_as(&nodes);
        }
        let scene = |doc: &Document, t: &[Target]| (!t.is_empty()).then(|| doc.extract(t));
        let fills = |doc: &Document, t: &[Target]| t.iter().any(|t| doc.is_fill(*t));
        let old = d.old.as_ref().map(|o| &o.doc);
        d.drawn = Some(Lit {
            sheet,
            new: scene(doc, &new),
            gone: old.and_then(|o| scene(o, &gone)),
            fills: [old.is_some_and(|o| fills(o, &gone)), fills(doc, &new)],
        });
        self.changed.all();
    }

    /// What was there before and what is new, as shapes.
    pub(crate) fn lit_differs(&self) -> [Option<&Scene>; 2] {
        match self.differs.drawn.as_ref().filter(|_| self.shows_differs()) {
            Some(l) => [l.gone.as_ref(), l.new.as_ref()],
            None => [None, None],
        }
    }

    /// How strongly each of them covers what is below.
    pub(crate) fn differs_opacity(&self) -> [f32; 2] {
        let fills = self.differs.drawn.as_ref().map_or([false; 2], |l| l.fills);
        fills.map(|f| if f { 0.45 } else { 0.9 })
    }

    /// Shows one difference on the design, or all again.
    pub fn show_difference(&mut self, i: usize) {
        let d = &mut self.differs;
        d.shown = if d.shown == Some(i) { None } else { Some(i) };
        d.drawn = None;
        self.changed.all();
        let Some(c) = d.shown.and_then(|i| d.found.as_ref()?.get(i)).cloned() else { return };
        let now_of = |p: &Place| d.sheets.iter().find(|s| s.0 == p.sheet).map(|s| s.1);
        let sheet = c.new.first().map(|p| p.sheet).or_else(|| c.old.first().and_then(now_of));
        let Some(sheet) = sheet else {
            if !c.old.is_empty() {
                self.tell("The sheet it was on is gone".to_owned(), false);
            }
            return;
        };
        self.cancel_move();
        self.show_sheet(sheet);
        self.light_differs();
        let (Some(doc), Some(old)) = (&self.doc, &self.differs.old) else { return };
        let nodes = self.differs.places(sheet, true);
        let mut area = doc.bounds_of(&doc.drawn_as(&nodes));
        if let Some(before) = self.differs.sheets.iter().find(|s| s.1 == sheet) {
            let nodes = self.differs.places(before.0, false);
            area = Rect::union(area, old.doc.bounds_of(&old.doc.drawn_as(&nodes)));
        }
        self.zoom_to(area);
    }

    /// Whether one difference can be taken back alone: it is about things that lie on the board or page themselves.
    fn can_bring_back(&self, c: &Change) -> bool {
        let (Some(doc), Some(old)) = (&self.doc, &self.differs.old) else { return false };
        let is_item = |doc: &Document, p: &Place| {
            let tree = match &doc.pages {
                Some(pages) => &pages.design.page(p.sheet).doc,
                None => &doc.board.doc,
            };
            tree.args(tree.root()).any(|n| n == p.node)
        };
        let has_page = |p: &Place| self.differs.sheets.iter().any(|s| s.0 == p.sheet);
        !matches!(c.kind, Kind::Connections | Kind::Sheets | Kind::Rules | Kind::Build)
            && !(c.old.is_empty() && c.new.is_empty())
            && c.old.iter().all(|p| is_item(&old.doc, p) && has_page(p))
            && c.new.iter().all(|p| is_item(doc, p))
    }

    /// Makes one difference as it was before, as a change that can be undone.
    pub fn take_back(&mut self, i: usize) {
        if self.refuses() {
            return;
        }
        let d = &self.differs;
        let Some(c) = d.found.as_ref().and_then(|f| f.get(i)).cloned() else { return };
        // The list may be from before the last change.
        if !self.can_bring_back(&c) || !self.doc.as_ref().is_some_and(|doc| d.seen.is(doc, None)) {
            return;
        }
        self.cancel_move();
        let (Some(doc), Some(old)) = (&mut self.doc, &self.differs.old) else { return };
        let label = "Bring back what was before";
        let done = match (&doc.pages, &old.doc.pages) {
            (Some(now), Some(before)) => {
                let new = c.new.iter().map(|p| (now.design.sheets[p.sheet].page, p.sheet, true, p.node));
                let sheets = &self.differs.sheets;
                let gone = c.old.iter().filter_map(|p| {
                    let sheet = sheets.iter().find(|s| s.0 == p.sheet)?.1;
                    Some((now.design.sheets[sheet].page, p.sheet, false, p.node))
                });
                let all: Vec<_> = new.chain(gone).collect();
                let mut pages: Vec<usize> = all.iter().map(|a| a.0).collect();
                pages.sort_unstable();
                pages.dedup();
                doc.change_many(label, &pages, |edit| {
                    for &page in &pages {
                        let of = |is_new: bool| all.iter().filter(move |a| a.0 == page && a.2 == is_new);
                        let nodes: Vec<_> = of(true).map(|a| a.3).collect();
                        edit.page(page).delete(&nodes)?;
                        if let Some(from) = of(false).next() {
                            let nodes: Vec<_> = of(false).map(|a| a.3).collect();
                            edit.page(page).restore(before.design.page(from.1), &nodes)?;
                        }
                    }
                    Ok(())
                })
            }
            _ => doc.change(label, |edit| {
                let nodes = |all: &[Place]| all.iter().map(|p| p.node).collect::<Vec<_>>();
                edit.delete(&nodes(&c.new))?;
                edit.restore(&old.doc.board, &nodes(&c.old)).map(Some)
            }),
        };
        match done {
            Ok(()) => {
                self.differs.shown = None;
                self.after_change();
                self.tell(format!("{} is as it was before. Undo takes that back", c.name), false);
            }
            Err(e) => self.tell(format!("This cannot be brought back: {e}"), true),
        }
    }

    pub(crate) fn show_differs(&mut self, area: Area) {
        if area.w <= 0.0 || !self.shows_differs() {
            return;
        }
        self.dock(area);
        let pressed = self.differs_panel(area);
        match pressed {
            None => {}
            Some(Pressed::Close) => self.differs_or_not(),
            Some(Pressed::Choose) => self.differs.chooses = !self.differs.chooses,
            Some(Pressed::Take(base)) => self.begin_differs(Some(base)),
            Some(Pressed::File) => {
                self.differs.asks = true;
                self.requests.push(Request::ChooseOther);
            }
            Some(Pressed::Show(i)) => self.show_difference(i),
            Some(Pressed::Join) => self.join_theirs(),
            Some(Pressed::Back(i)) => self.take_back(i),
            Some(Pressed::Looks) => {
                self.differs.also_looks = !self.differs.also_looks;
                (self.differs.shown, self.differs.drawn) = (None, None);
                self.changed.all();
            }
        }
    }

    fn differs_panel(&mut self, area: Area) -> Option<Pressed> {
        let shown = self.differs.shown.and_then(|i| self.differs.found.as_ref()?.get(i));
        let can_back = !self.looks_only() && shown.is_some_and(|c| self.can_bring_back(c));
        let looks_only = self.looks_only();
        let mut rest = area;
        let (ui, d) = (&mut self.ui, &self.differs);
        let mut pressed = None;
        let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
        if ui.closable(rest.cut_top(theme::HEAD_ROW), "What has changed", "", "close differences") {
            pressed = Some(Pressed::Close);
        }
        rest.cut_top(GAP);
        let mut foot = rest.cut_bottom(theme::BUTTON + 2.0 * GAP).inset(14.0, GAP);
        if d.chooses {
            let wide = if d.old.is_some() { (foot.w - GAP) / 2.0 } else { foot.w };
            if ui.side_button("compare with a file", foot.cut_left(wide), "Another file") {
                pressed = Some(Pressed::File);
            }
            foot.cut_left(GAP);
            if d.old.is_some() && ui.side_button("compare no more", foot, "Back") {
                pressed = Some(Pressed::Choose);
            }
            let words = match d.choices.is_empty() {
                true => "There is no earlier state yet. Each time you save, what was there before is kept. Until then, take another file.",
                false => "Compare with which state?",
            };
            let h = ui.paragraph(rest.inset(14.0, 0.0), words, STEP, small);
            rest.cut_top(h + GAP);
            ui.scrolled("states to compare", rest, |ui, at| {
                for (i, base) in d.choices.iter().enumerate() {
                    let place = Area::new(at.x, at.y + i as f32 * ROW, at.w, ROW);
                    if place.bottom() < rest.y || place.y > rest.bottom() {
                        continue;
                    }
                    let r = ui.sense(id(("state to compare", i)), place);
                    if r.hovered {
                        ui.fill(place, 0.0, theme::HOVER);
                    }
                    if r.clicked {
                        pressed = Some(Pressed::Take(base.clone()));
                    }
                    let (title, more) = base.words();
                    let mut inner = place.inset(14.0, 7.0);
                    ui.text(inner.cut_top(18.0), Side::Left, &title, body.medium());
                    ui.text(inner.cut_top(18.0), Side::Left, &more, small);
                }
                d.choices.len() as f32 * ROW
            });
            return pressed;
        }
        if ui.side_button("choose a state", foot, "Compare with something else") {
            pressed = Some(Pressed::Choose);
        }
        let mut says = |ui: &mut crate::ui::Ui, words: &str, style| {
            let h = ui.paragraph(rest.inset(14.0, 0.0), words, STEP, style);
            rest.cut_top(h + GAP);
        };
        if let Some(why) = &d.trouble {
            says(ui, why, text(theme::SMALL, theme::WARNING.on_panel()));
            return pressed;
        }
        if let Some(old) = &d.old {
            let (title, more) = old.base.words();
            let title = if old.base.is_theirs() { format!("Compared with: {title}") } else { format!("Since: {title}") };
            says(ui, &title, body.medium());
            if !more.is_empty() {
                says(ui, &more, small);
            }
        }
        let is_theirs = d.old.as_ref().is_some_and(|o| o.base.is_theirs());
        let Some(found) = d.found.as_ref().filter(|_| !d.is_joining) else {
            says(ui, if d.is_joining { "Putting both together…" } else { "Comparing…" }, small);
            return pressed;
        };
        if let Some(note) = &d.note {
            says(ui, &format!("Both are in it. You both started from “{}”. Below is what you have and they don't.", note.base), small);
            let warning = text(theme::SMALL, theme::WARNING.on_panel());
            let clashes = d.unsettled();
            if !clashes.is_empty() {
                says(ui, "Both of you changed these, and yours stayed. Click one below to take theirs:", warning);
            }
            for c in clashes.iter().take(6) {
                says(ui, &format!("{}: yours {}, theirs {}", c.what, c.mine, c.theirs), small);
            }
            if clashes.len() > 6 {
                says(ui, &format!("And {} more.", clashes.len() - 6), small);
            }
            if !note.twice.is_empty() {
                says(ui, &format!("Two parts are called {} now. Number them again.", note.twice.join(", ")), warning);
            }
        }
        let shown: Vec<(usize, &Change)> = found.iter().enumerate().filter(|(_, c)| d.visible(c)).collect();
        let quiet = found.iter().filter(|c| c.only_looks).count();
        let words = summary(&shown.iter().map(|c| c.1.clone()).collect::<Vec<_>>());
        says(ui, &words, small);
        if quiet > 0 {
            let row = rest.cut_top(theme::BUTTON).inset(14.0, 0.0);
            rest.cut_top(GAP);
            if ui.check("also looks", row, "Also what only looks different", d.also_looks) {
                pressed = Some(Pressed::Looks);
            }
        }
        if shown.is_empty() {
            return pressed;
        }
        if matches!(&d.old, Some(o) if matches!(o.base, Base::File(_))) && d.note.is_none() && !looks_only {
            let row = rest.cut_top(theme::BUTTON).inset(14.0, 0.0);
            rest.cut_top(GAP);
            if ui.side_button("put together", row, "Put both together") {
                pressed = Some(Pressed::Join);
            }
        }
        let mut key = rest.cut_top(STEP).inset(14.0, 0.0);
        rest.cut_top(GAP);
        let labels = if is_theirs { ["Yours", "Theirs"] } else { ["New", "As it was"] };
        for (color, label) in [theme::FRESH, theme::GONE].into_iter().zip(labels) {
            let dot = key.cut_left(16.0);
            ui.fill(Area::new(dot.x, dot.y + 4.0, 8.0, 8.0), 2.0, color.on_panel());
            let wide = ui.width(label, small) + 16.0;
            ui.text(key.cut_left(wide), Side::Left, label, small);
        }
        ui.scrolled("differences", rest, |ui, at| {
            let mut y = at.y;
            let mut kind = None;
            for (i, c) in shown {
                if kind != Some(c.kind) {
                    kind = Some(c.kind);
                    y += GAP;
                    ui.text(Area::new(at.x + 14.0, y, at.w - 28.0, 22.0), Side::Left, c.kind.name(), body.semibold());
                    y += 24.0;
                }
                let is_shown = d.shown == Some(i);
                let wide = at.w - 44.0;
                let most = if is_shown { 40 } else { 2 };
                let names = ui.wrapped(&c.name, wide, most, body);
                let words = if c.words.is_empty() { Vec::new() } else { ui.wrapped(&c.words, wide, most, small) };
                let has_back = is_shown && can_back;
                let back = if has_back { theme::BUTTON + GAP } else { 0.0 };
                let h = (names.len() + words.len()) as f32 * STEP + 10.0 + back;
                let place = Area::new(at.x, y, at.w, h);
                y += h;
                if place.bottom() < rest.y || place.y > rest.bottom() {
                    continue;
                }
                let r = ui.sense(id(("difference", i)), place);
                if is_shown || r.hovered {
                    ui.fill(place, 0.0, if is_shown { theme::PRESSED } else { theme::HOVER });
                }
                if r.clicked {
                    pressed = Some(Pressed::Show(i));
                }
                let mut inner = Area::new(at.x + 14.0, place.y + 5.0, at.w - 28.0, h - 10.0);
                let sign = inner.cut_left(16.0).cut_top(STEP);
                let (mark, color) = match c.did {
                    Did::Added => ("+", theme::FRESH),
                    Did::Removed => ("−", theme::GONE),
                    Did::Changed => ("", theme::QUIET),
                };
                let on_row = color.on(if is_shown { theme::PRESSED } else { theme::PANEL });
                ui.text(sign, Side::Left, mark, text(theme::BODY, on_row).semibold());
                for line in &names {
                    ui.text(inner.cut_top(STEP), Side::Left, line, if is_shown { body.medium() } else { body });
                }
                for line in &words {
                    ui.text(inner.cut_top(STEP), Side::Left, line, small);
                }
                if has_back {
                    inner.cut_top(GAP);
                    let label = match (is_theirs, c.did) {
                        (true, Did::Added) => "Take it out, as they have it",
                        (true, _) => "Take theirs",
                        (_, Did::Added) => "Take it out again",
                        _ => "Bring this back",
                    };
                    let place = Area { h: theme::BUTTON, w: ui.width(label, body) + 24.0, ..inner };
                    if ui.side_button("bring back", place, label) {
                        pressed = Some(Pressed::Back(i));
                    }
                }
            }
            y - at.y
        });
        pressed
    }
}

/// What it is painted like. What is only filled lets through what is drawn on it.
pub(crate) fn paint(p: &Paint, [r, g, b, a]: [f32; 4]) -> Paint {
    let a = if crate::pages::is_fill(p.surface) { 0.15 } else { a };
    Paint { color: [r, g, b, a], ..*p }
}

/// The colours of what was there before and of what is new, on what is behind the design.
pub(crate) fn colors(back: Color) -> [[f32; 4]; 2] {
    [theme::GONE, theme::FRESH].map(|c| c.on(back).rgba())
}
