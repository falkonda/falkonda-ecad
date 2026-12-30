//! Several boards that are one product, on one page: the boards with their plugs and what joins them, what is wrong
//! between them, and what seems to belong together. Every change is in the file at once, and can be undone.

use crate::app::{App, Request};
use crate::document::{Document, Goal, Target};
use crate::icons::Icon;
use crate::in_case::{Did, InCase};
use crate::input::Key;
use crate::line::Line;
use crate::mini::{Mini, Seen as Drawn};
use crate::parts::{FAULT, answered};
use crate::question::Next;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, id, text};
use ecad_product::{
    By, Cable, End, Finding, Fix, Folder, Level, Link, Member, Place, Product, Seen, Sort, Spot, Suggestion, Whole, family, judge, make, nearby, partners,
    place_for, product_of, suggest, wires,
};
use ecad_mate::{Begun, Size};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

/// The column at the right.
const SIDE: f32 = 372.0;
const STEP: f32 = 18.0;
const GAP: f32 = 8.0;
/// Between two boards, for what joins them.
const BETWEEN: f32 = 56.0;
/// A board with more plugs has names only at those that count.
const NAMED: usize = 9;
/// So many plugs are offered for a picked one.
const BEST: usize = 6;
/// So many projects are offered.
const NEAR: usize = 24;
const LENGTHS: [f64; 14] = [30.0, 50.0, 75.0, 100.0, 150.0, 200.0, 300.0, 500.0, 750.0, 1000.0, 1500.0, 2000.0, 3000.0, 5000.0];

/// What was read of a project.
#[derive(Clone)]
struct Read {
    project: PathBuf,
    member: Result<Arc<Member>, String>,
    mini: Option<Arc<Mini>>,
}

/// The page.
pub struct Joined {
    file: PathBuf,
    /// Whether the file is there, or will be with the first change.
    is_kept: bool,
    product: Product,
    /// Before each change.
    before: Vec<Product>,
    /// Boards that have just come. Their plugs are joined once it is sure where they go.
    fresh: Vec<String>,
    read: Vec<Read>,
    reading: Option<Receiver<Vec<Read>>>,
    near: Vec<PathBuf>,
    /// The project that is open in the window.
    own: Option<PathBuf>,
    now: Now,
    chosen: Option<usize>,
    /// A plug that waits for its other end.
    picked: Option<End>,
    making: Option<Receiver<Result<Folder, String>>>,
    made: Option<Folder>,
    trouble: Option<String>,
    /// The same in 3D, and the board that is chosen there.
    pub(crate) case: InCase,
    board: Option<usize>,
    saving: Option<Receiver<Result<(PathBuf, usize), String>>>,
    /// A new board for the plug that is picked, while it is described and made, and then what came of it.
    start: Option<Start>,
    starting: Option<Receiver<Result<(Product, Begun), String>>>,
    begun: Option<Begun>,
}

/// A board that is to begin at a plug.
struct Start {
    board: String,
    /// Those of the other board, and whether it goes to them.
    plugs: Vec<(String, bool)>,
    name: Line,
    size: Size,
    /// It sits in the other board, not at a cable.
    is_plugged: bool,
}

/// All that follows from the product and its boards.
#[derive(Default)]
struct Now {
    findings: Vec<Finding>,
    offers: Vec<Suggestion>,
    links: Vec<Seen>,
    /// For the plug that is picked.
    partners: Vec<Suggestion>,
}

/// Something that was clicked.
enum Deed {
    Join(Vec<Link>),
    Cut(usize),
    Choose(Option<usize>),
    Pick(Option<End>),
    Mend(Finding),
    Accept(String, bool),
    /// Opens a board, at these places.
    Open(usize, Vec<Place>),
    TakeOut(String),
    Add(PathBuf),
    AddOther,
    By(usize, By),
    ByName(usize, Option<Vec<[String; 2]>>),
    /// So far two boards are from each other that are plugged together.
    Gap(usize, Option<f64>),
    ChooseBoard(Option<usize>),
    /// Puts boards somewhere: for each group which are in it, and where one of them is.
    Put(Vec<(Vec<usize>, usize, Spot)>),
    /// Back to where its plugs or its cable want it.
    Free(usize),
    /// Describes a new board for the plug that is picked, or not after all.
    Start(bool),
    StartWith(String, bool),
    StartSize(Size),
    Begin,
    /// What was said about the new board has been read.
    Read,
}

impl Joined {
    pub(crate) fn is_typing(&self) -> bool {
        self.start.is_some() && self.starting.is_none()
    }

    /// What a new board for the plug that is picked would be.
    fn new_start(&self) -> Option<Start> {
        let end = self.picked.as_ref()?;
        let members = self.members();
        let member = members.get(self.product.place_of(&end.board)?)?.as_ref()?;
        let kind = |p: &ecad_product::Part| family::family(p).filter(|f| f.stacks).map(|f| f.name);
        let own = kind(&member.parts[member.part(&end.plug)?]);
        // A board that sits on one row of pins mostly sits on the others, too.
        let is_like = |p: &&ecad_product::Part| own.is_some() && kind(p) == own && p.reference != end.plug && self.product.link_of(&End::new(&end.board, &p.reference)).is_none();
        let others = member.plugs().filter(is_like).map(|p| (p.reference.clone(), p.contacts().count() > 4));
        let name = self.product.free_name(&if own.is_some() { format!("{}-addon", end.board) } else { format!("{}-{}", end.board, end.plug) });
        Some(Start {
            board: end.board.clone(),
            plugs: std::iter::once((end.plug.clone(), true)).chain(others).collect(),
            name: Line::new(name),
            size: Size::default(),
            is_plugged: own.is_some(),
        })
    }

    fn members(&self) -> Vec<Option<Arc<Member>>> {
        let one = |b: &ecad_product::Used| {
            let project = Product::project_of(&self.file, b);
            self.read_of(&project).and_then(|r| r.member.clone().ok())
        };
        self.product.boards.iter().map(one).collect()
    }

    fn read_of(&self, project: &Path) -> Option<&Read> {
        self.read.iter().find(|r| is_same(&r.project, project))
    }

    fn is_own(&self, board: usize) -> bool {
        self.own.as_ref().is_some_and(|o| is_same(o, &Product::project_of(&self.file, &self.product.boards[board])))
    }

    /// Works out everything anew.
    fn follow(&mut self) {
        let whole = Whole::new(&self.product, self.members());
        let partners = self.picked.as_ref().map(|p| partners(&whole, p)).unwrap_or_default();
        let mut findings = judge(&whole);
        findings.extend(self.case.findings(&self.product));
        findings.sort_by_key(|f| f.level);
        self.now = Now { findings, offers: suggest(&whole), partners, links: whole.links.clone() };
        self.chosen = self.chosen.filter(|c| *c < self.product.links.len());
        self.board = self.board.filter(|b| *b < self.product.boards.len());
    }

    fn change(&mut self, change: impl FnOnce(&mut Product)) {
        let before = self.product.clone();
        change(&mut self.product);
        if before == self.product {
            return;
        }
        self.before.push(before);
        self.keep();
    }

    /// Writes the file. One board alone needs none.
    fn keep(&mut self) {
        self.made = None;
        if self.is_kept || self.product.boards.len() > 1 {
            let done = self.product.save(&self.file);
            self.is_kept |= done.is_ok();
            self.trouble = done.err().map(|e| format!("It could not be saved: {}", crate::unread::unwritten(&e)));
        }
        self.follow();
    }
}

/// Two ways to one file are the same.
fn is_same(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| p.parent().and_then(|f| f.canonicalize().ok()).map(|f| f.join(p.file_name().unwrap_or_default()));
    a == b || full(a).is_some_and(|a| full(b) == Some(a))
}

impl App {
    /// The product of what is open, or a new one with it.
    pub(crate) fn open_product(&mut self) {
        let Some(own) = self.doc.as_ref().map(|d| d.path.with_extension("kicad_pro")) else { return };
        match product_of(&own) {
            Some(file) => self.open_product_file(&file),
            None => {
                let file = place_for(&[&own]);
                let mut product = Product::new(file.file_stem().unwrap_or_default().to_string_lossy());
                product.add(&file, &own, None);
                self.begin_product(file, product, false);
            }
        }
    }

    /// Shows a product by its file.
    pub fn open_product_file(&mut self, file: &Path) {
        match Product::open(file) {
            Ok(product) => self.begin_product(file.to_owned(), product, true),
            Err(why) => self.tell(format!("Could not open {}", why.trim_end_matches('.')), true),
        }
    }

    fn begin_product(&mut self, file: PathBuf, product: Product, is_kept: bool) {
        self.palette = None;
        let own = self.doc.as_ref().map(|d| d.path.with_extension("kicad_pro"));
        let first = own.clone().or_else(|| product.boards.first().map(|b| Product::project_of(&file, b)));
        let near = first.map(|p| nearby(&p, NEAR)).unwrap_or_default();
        let mut page = Joined {
            file,
            is_kept,
            product,
            before: Vec::new(),
            fresh: Vec::new(),
            read: Vec::new(),
            reading: None,
            near,
            own,
            now: Now::default(),
            chosen: None,
            picked: None,
            making: None,
            made: None,
            trouble: None,
            case: InCase::default(),
            board: None,
            saving: None,
            start: None,
            starting: None,
            begun: None,
        };
        // What is open counts as it is now, also what isn't saved yet.
        if let Some(own) = page.own.clone() {
            let design = self.halves().find_map(|d| d.pages.as_ref()).map(|p| &p.design);
            let board = self.halves().find(|d| !d.is_schematic()).map(|d| &*d.board);
            let mini = board.and_then(Mini::of_board).or_else(|| design.and_then(Mini::of_design)).map(Arc::new);
            page.read.push(Read { project: own, member: Ok(Arc::new(Member::new(design, board))), mini });
        }
        page.follow();
        self.joined = Some(page);
    }

    /// The product that the page shows, and what is wrong with it. `None` while its boards are read.
    pub fn shown_product(&self) -> Option<(&Product, &[Finding])> {
        let page = self.joined.as_ref().filter(|p| p.reading.is_none() && !p.case.is_busy())?;
        let is_read = page.product.boards.iter().all(|b| page.read_of(&Product::project_of(&page.file, b)).is_some());
        is_read.then_some((&page.product, &page.now.findings))
    }

    /// Where the middle of a board of the product is on screen, while all are shown in 3D.
    pub fn board_in_case(&self, board: usize) -> Option<[f32; 2]> {
        self.joined.as_ref()?.case.middle_of(board)
    }

    /// The folder with everything for the factory, once it was written.
    pub fn made_product(&self) -> Option<PathBuf> {
        let page = self.joined.as_ref()?;
        page.made.as_ref().map(|_| folder_of(&page.file))
    }

    /// A board that was chosen in a dialog, or dropped on the page.
    pub(crate) fn take_board(&mut self, path: &Path) -> bool {
        let is_board = path.extension().is_some_and(|e| ["kicad_pro", "kicad_sch", "kicad_pcb"].iter().any(|k| e == *k));
        let Some(mut page) = self.joined.take_if(|_| is_board) else { return false };
        add(&mut page, path);
        self.joined = Some(page);
        true
    }

    /// Reads boards that are not known yet, in the background.
    fn read_boards(&self, page: &mut Joined) {
        let mut wanted: Vec<PathBuf> = Vec::new();
        for b in &page.product.boards {
            let project = Product::project_of(&page.file, b);
            if page.read_of(&project).is_none() && !wanted.contains(&project) {
                wanted.push(project);
            }
        }
        if wanted.is_empty() {
            return;
        }
        let (send, reading) = channel();
        let wake = self.wake.clone();
        self.compute.pool.spawn(move || {
            use rayon::prelude::*;
            let one = |project: PathBuf| {
                let (member, mini) = rayon::join(
                    || Member::open(&project).map(Arc::new),
                    || match crate::mini_file::of(&project) {
                        Drawn::Drawn(mini) => Some(mini),
                        _ => None,
                    },
                );
                Read { project, member, mini }
            };
            if send.send(wanted.into_par_iter().map(one).collect()).is_ok() {
                wake();
            }
        });
        page.reading = Some(reading);
    }

    fn make_product(&self, page: &mut Joined) {
        let (product, members, file) = (page.product.clone(), page.members(), page.file.clone());
        let (send, making) = channel();
        let wake = self.wake.clone();
        self.compute.pool.spawn(move || {
            if send.send(make(&product, &members, &file, &folder_of(&file))).is_ok() {
                wake();
            }
        });
        page.making = Some(making);
    }

    /// Makes the project of a new board, and joins it.
    fn begin_board(&mut self, page: &mut Joined) {
        // It goes beside the first one, as a folder of its own.
        let first = Product::project_of(&page.file, &page.product.boards[0]);
        if let Some(beside) = first.parent().and_then(Path::parent) {
            settle(page, &beside.join("new/new.kicad_pro"));
        }
        let Some(start) = &page.start else { return };
        let Some(place) = page.product.place_of(&start.board) else { return };
        let Some(member) = page.members().swap_remove(place) else { return };
        // The one that is open counts as it is now.
        let board = self.halves().find(|d| !d.is_schematic()).map(|d| d.board.clone()).filter(|_| page.is_own(place));
        let plugs: Vec<String> = start.plugs.iter().filter(|p| p.1).map(|p| p.0.clone()).collect();
        let (name, size, from) = (start.name.text().trim().to_owned(), start.size, start.board.clone());
        let (mut product, file) = (page.product.clone(), page.file.clone());
        let (send, starting) = channel();
        let wake = self.wake.clone();
        self.compute.pool.spawn(move || {
            let plugs: Vec<&str> = plugs.iter().map(|p| &**p).collect();
            let from = ecad_mate::From { board: &from, member: &member, other: board.as_deref() };
            let done = ecad_mate::begin(&mut product, &file, from, &plugs, &name, size);
            if send.send(done.map(|b| (product, b))).is_ok() {
                wake();
            }
        });
        page.trouble = None;
        page.starting = Some(starting);
    }

    /// All boards as they stand, in one file for the case.
    fn save_product_for_case(&mut self, page: &mut Joined) {
        let Some(shown) = page.case.shown.clone() else { return };
        let file = crate::case_file::free(&page.file);
        let (send, saving) = channel();
        let wake = self.wake.clone();
        self.compute.pool.spawn(move || {
            let done = shown.write(&file).map_err(|e| crate::unread::unwritten(&e));
            if send.send(done.map(|parts| (file, parts))).is_ok() {
                wake();
            }
        });
        page.saving = Some(saving);
    }

    pub(crate) fn show_joined(&mut self, window: Area) {
        let Some(mut page) = self.joined.take() else { return };
        match page.reading.as_ref().and_then(answered) {
            Some(Some(read)) => {
                page.reading = None;
                page.read.extend(read);
                page.follow();
            }
            Some(None) => return self.tell(format!("The boards could not be read: {FAULT}"), true),
            None => {}
        }
        if page.reading.is_none() {
            self.read_boards(&mut page);
        }
        if page.reading.is_none() && !page.fresh.is_empty() {
            self.join_what_is_sure(&mut page);
        }
        if page.reading.is_none() {
            let board = self.halves().find(|d| !d.is_schematic()).map(|d| d.board.clone());
            let own = page.own.clone().zip(board);
            if page.case.follow(&page.product, &page.file, page.members(), own, self.tools_for_case()) {
                page.follow();
            }
        }
        if let Some(done) = page.starting.as_ref().and_then(answered) {
            page.starting = None;
            match done.unwrap_or_else(|| Err(FAULT.to_owned())) {
                Ok((product, begun)) => {
                    page.change(|p| *p = product);
                    (page.start, page.picked, page.begun) = (None, None, Some(begun));
                    page.follow();
                    self.ui.scroll_by("product side", -1e9);
                }
                Err(why) => page.trouble = Some(format!("The new board could not begin: {why}")),
            }
        }
        if let Some(done) = page.saving.as_ref().and_then(answered) {
            page.saving = None;
            match done.unwrap_or_else(|| Err(FAULT.to_owned())) {
                Ok((file, parts)) => {
                    let name = file.file_name().unwrap_or_default().to_string_lossy();
                    self.tell(format!("“{name}” is written next to the product, with {parts} parts"), false);
                    self.requests.push(Request::Show(file));
                }
                Err(why) => page.trouble = Some(format!("The STEP file could not be written: {why}")),
            }
        }
        if let Some(done) = page.making.as_ref().and_then(answered) {
            page.making = None;
            match done.unwrap_or_else(|| Err(FAULT.to_owned())) {
                Ok(folder) => page.made = Some(folder),
                Err(e) => page.trouble = Some(format!("The files could not be written: {e}")),
            }
        }
        self.ui.covered = true;
        self.ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        let (mut close, mut undo) = (false, false);
        let mods = self.ui.input.mods;
        let typed = std::mem::take(&mut self.ui.input.text);
        let is_typing = page.is_typing();
        let mut begins = false;
        if let Some(start) = page.start.as_mut().filter(|_| is_typing && !typed.is_empty()) {
            start.name.insert(&typed);
        }
        for key in std::mem::take(&mut self.ui.input.keys) {
            match key {
                Key::Escape if page.start.is_some() => page.start = page.start.take().filter(|_| !is_typing),
                Key::Enter if is_typing => begins = true,
                key if is_typing => {
                    if let Some(start) = &mut page.start {
                        start.name.key(key, mods);
                    }
                }
                // Back to where one was, step by step.
                Key::Escape if page.picked.is_some() => (page.picked, page.now.partners) = (None, Vec::new()),
                Key::Escape if page.chosen.is_some() => page.chosen = None,
                Key::Escape if page.board.is_some() => page.board = None,
                Key::Escape => close = true,
                Key::Letter('z') if mods.command => undo = true,
                Key::Delete | Key::Backspace => {
                    if let Some(i) = page.chosen.take() {
                        page.change(|p| drop(p.links.remove(i)));
                    }
                }
                _ => {}
            }
        }
        let (w, h) = (1320.0f32.min(window.w - 24.0), 860.0f32.min(window.h - 16.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        self.ui.panel(area);
        let mut rest = area.inset(24.0, 18.0);
        let mut head = rest.cut_top(22.0);
        if self.ui.icon_button("Close the product", head.cut_right(22.0), Icon::Close, false) {
            close = true;
        }
        head.cut_right(16.0);
        if page.product.boards.len() > 1 {
            let ways = [("Plugs".to_owned(), false), ("In 3D".to_owned(), true)];
            let place = Area { h: 28.0, ..head.cut_right(170.0) };
            if let Some(to) = self.ui.one_of("the product as", place, &ways, page.case.is_open) {
                page.case.is_open = to;
                (page.picked, page.now.partners, page.board) = (None, Vec::new(), None);
            }
        } else {
            page.case.is_open = false;
        }
        self.ui.text(head, Side::Left, "Several boards in one product", text(theme::TITLE, theme::TEXT).semibold());
        let quiet = text(theme::BODY, theme::QUIET);
        let words = match page.picked {
            Some(ref end) => format!("{end} is picked. Click the plug it goes to"),
            None if page.case.is_open => "As they stand in their case. What is in the way of something else is told at the right".to_owned(),
            None => "Click a plug, then the one it goes to. Each board stays a project of its own".to_owned(),
        };
        self.ui.text(rest.cut_top(22.0), Side::Left, &words, quiet);
        rest.cut_top(10.0);
        let mut foot = rest.cut_bottom(34.0);
        rest.cut_bottom(12.0);
        let side = rest.cut_right(SIDE.min(rest.w * 0.5));
        rest.cut_right(16.0);
        let mut deeds: Vec<Deed> = if begins { vec![Deed::Begin] } else { Vec::new() };
        self.ui.frame(rest, theme::SMALL_RADIUS, theme::GROUND, theme::PANEL_EDGE);
        if page.case.is_open {
            let (board, now) = (page.board, self.now);
            match page.case.show(&mut self.ui, rest.inset(1.0, 1.0), board, now) {
                Some(Did::Chose(board)) => deeds.push(Deed::ChooseBoard(board)),
                Some(Did::Put(all)) => deeds.push(Deed::Put(all)),
                None => {}
            }
        } else {
            self.ui.clipped(rest, |ui| boards(ui, rest.inset(20.0, 14.0), &page, &mut deeds));
        }
        self.ui.scrolled("product side", side, |ui, inside| {
            let mut y = inside.y;
            let at = Area { w: inside.w - 10.0, ..inside };
            match page.start.take() {
                Some(mut start) => {
                    new_board(ui, at, &mut y, &mut start, page.starting.is_some(), &mut deeds);
                    page.start = Some(start);
                }
                None => what_there_is(ui, at, &mut y, &page, &mut deeds),
            }
            y - inside.y
        });

        let is_wrong = page.now.findings.iter().any(|f| f.level == Level::Wrong && !f.is_accepted);
        if page.made.is_some() {
            close |= self.ui.main_button("Done", foot.cut_right(90.0));
            foot.cut_right(GAP);
            if self.ui.side_button("Show the product folder", foot.cut_right(124.0), "Show the folder") {
                self.requests.push(Request::Show(folder_of(&page.file)));
            }
        } else if page.making.is_none() && page.reading.is_none() && page.product.boards.len() > 1 {
            let label = if is_wrong { "Make them anyway" } else { "Make all files" };
            if self.ui.main_button(label, foot.cut_right(150.0)) {
                self.make_product(&mut page);
            }
        }
        if page.case.is_open && page.case.shown.is_some() && !page.case.is_busy() {
            foot.cut_right(GAP);
            let is_free = page.saving.is_none();
            if self.ui.side_button("Save the product as STEP", foot.cut_right(112.0), if is_free { "Save as STEP" } else { "Saving…" }) && is_free {
                self.save_product_for_case(&mut page);
            }
        }
        foot.cut_right(GAP);
        if !page.before.is_empty() {
            undo |= self.ui.side_button("Undo in the product", foot.cut_right(70.0), "Undo");
            foot.cut_right(GAP);
        }
        let name = page.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (words, color) = match (&page.trouble, page.making.is_some(), &page.made) {
            (Some(why), ..) => (why.clone(), theme::ERROR),
            (_, true, _) => ("Writing the files of all boards…".to_owned(), theme::QUIET),
            (_, _, Some(made)) => match made.doubts.first() {
                Some(first) if made.doubts.len() > 1 => {
                    (format!("{} files. Not finished: {first}, and {} more", made.files, made.doubts.len() - 1), theme::WARNING)
                }
                Some(first) => (format!("{} files. Not finished: {first}", made.files), theme::WARNING),
                None => (format!("{} files: each board, one parts list, and the cables", made.files), theme::QUIET),
            },
            _ if page.is_kept => (format!("Each change is in “{name}” at once"), theme::QUIET),
            _ => (String::new(), theme::QUIET),
        };
        self.ui.text(foot, Side::Left, &words, text(theme::SMALL, color));

        if undo && page.starting.is_none() && let Some(before) = page.before.pop() {
            page.product = before;
            (page.picked, page.begun, page.start) = (None, None, None);
            page.keep();
        }
        // What is made just now begins with the product as it is.
        let deeds = if page.starting.is_some() { Vec::new() } else { deeds };
        for deed in deeds {
            if self.do_in_product(&mut page, deed) {
                close = true;
            }
        }
        if !close {
            self.joined = Some(page);
        }
    }

    /// Joins the plugs of a new board that clearly belong to others, and only then: what somebody took apart stays so.
    fn join_what_is_sure(&mut self, page: &mut Joined) {
        let fresh = std::mem::take(&mut page.fresh);
        let is_new = |o: &&Suggestion| o.is_sure && o.link.ends.iter().any(|e| fresh.contains(&e.board));
        let known: Vec<Link> = page.now.offers.iter().filter(is_new).map(|o| o.link.clone()).collect();
        if known.is_empty() {
            return;
        }
        page.change(|p| {
            for link in &known {
                p.join(link.clone());
            }
        });
        let words = match &known[..] {
            [one] => format!("{} go together, so they are joined", one.title()),
            all => format!("{} pairs of plugs go together, so they are joined", all.len()),
        };
        self.tell(words, false);
    }

    /// Whether the page is done with.
    fn do_in_product(&mut self, page: &mut Joined, deed: Deed) -> bool {
        match deed {
            Deed::Join(links) => {
                page.change(|p| {
                    for link in links {
                        p.join(link);
                    }
                });
                (page.picked, page.now.partners) = (None, Vec::new());
                page.chosen = Some(page.product.links.len().saturating_sub(1));
            }
            Deed::Cut(i) => {
                page.chosen = None;
                page.change(|p| drop(p.links.remove(i)));
            }
            Deed::Choose(link) => {
                (page.chosen, page.picked) = (link, None);
                self.ui.scroll_by("product side", -1e9);
            }
            Deed::Pick(end) => {
                (page.picked, page.chosen, page.start, page.begun) = (end, None, None, None);
                page.follow();
                self.ui.scroll_by("product side", -1e9);
            }
            Deed::Mend(finding) => page.change(|p| _ = p.mend(&finding)),
            Deed::Accept(key, is_fine) => page.change(|p| {
                p.accepted.retain(|k| *k != key);
                if is_fine {
                    p.accepted.push(key);
                }
            }),
            Deed::By(i, by) => page.change(|p| {
                if by == By::Plugged {
                    p.links[i].pins = None;
                }
                p.links[i].by = by;
            }),
            Deed::Gap(i, gap) => page.change(|p| p.links[i].gap_mm = gap),
            Deed::ChooseBoard(board) => {
                (page.board, page.chosen) = (board, None);
                self.ui.scroll_by("product side", -1e9);
            }
            Deed::Put(all) => page.change(|p| {
                for (group, board, spot) in all {
                    group.into_iter().for_each(|b| p.boards[b].spot = None);
                    p.boards[board].spot = Some(spot);
                }
            }),
            Deed::Free(board) => {
                let groups = page.case.shown.as_ref().map(|s| s.stood.groups.clone()).unwrap_or_default();
                page.change(|p| {
                    for (b, used) in p.boards.iter_mut().enumerate() {
                        if b == board || groups.get(b).is_some_and(|g| Some(g) == groups.get(board)) {
                            used.spot = None;
                        }
                    }
                });
            }
            Deed::Start(is_on) => page.start = if is_on { page.new_start() } else { None },
            Deed::StartWith(plug, is_on) => {
                if let Some(p) = page.start.as_mut().and_then(|s| s.plugs.iter_mut().find(|p| p.0 == plug)) {
                    p.1 = is_on;
                }
            }
            Deed::StartSize(size) => {
                if let Some(start) = &mut page.start {
                    start.size = size;
                }
            }
            Deed::Begin => self.begin_board(page),
            Deed::Read => page.begun = None,
            Deed::ByName(i, pins) => page.change(|p| p.links[i].pins = pins),
            Deed::TakeOut(name) => {
                page.chosen = None;
                page.change(|p| p.remove(&name));
            }
            Deed::Add(project) => add(page, &project),
            Deed::AddOther => self.requests.push(Request::ChooseBoard(page.file.parent().map(Path::to_owned))),
            Deed::Open(board, places) => {
                if page.is_own(board) {
                    self.go_to_places(&places);
                } else {
                    let project = Product::project_of(&page.file, &page.product.boards[board]);
                    let file = crate::project::file_of(project);
                    self.wanted_places = Some((file.clone(), places));
                    self.leave(Next::Open(file));
                }
                return true;
            }
        }
        false
    }

    /// Selects parts and nets by their names, as far as what is shown has them.
    pub(crate) fn go_to_places(&mut self, places: &[Place]) {
        let Some(doc) = &self.doc else { return };
        // The parts are where one looks. The nets alone would light up half the board.
        let parts: Vec<Goal> = places.iter().filter_map(|p| if let Place::Part(r) = p { part_named(doc, r) } else { None }).collect();
        let nets = || places.iter().filter_map(|p| if let Place::Net(n) = p { doc.net_named(n).map(|n| Goal::Here(Target::Net(n))) } else { None });
        let goals = if parts.is_empty() { nets().take(1).collect() } else { parts };
        self.go_to_all(goals);
    }

    /// Once a board is open that was opened for a place on it.
    pub(crate) fn go_to_wanted_places(&mut self) {
        let is_it = |w: &mut (PathBuf, Vec<Place>)| self.doc.as_ref().is_some_and(|d| d.path.with_extension("") == w.0.with_extension(""));
        if let Some((_, places)) = self.wanted_places.take_if(is_it) {
            self.go_to_places(&places);
        }
    }
}

fn part_named(doc: &Document, reference: &str) -> Option<Goal> {
    match &doc.pages {
        Some(pages) => {
            let part = pages.design.parts.iter().find(|p| p.reference == reference)?;
            Some(pages.part_goal(part))
        }
        None => {
            let i = doc.board.footprints.iter().position(|f| f.reference() == reference)?;
            Some(Goal::Here(Target::Part(i as u32)))
        }
    }
}

fn folder_of(file: &Path) -> PathBuf {
    file.with_extension("").with_file_name(format!("{}-factory", file.file_stem().unwrap_or_default().to_string_lossy()))
}

/// Puts the file where it is above both boards, once the second one is known.
fn settle(page: &mut Joined, project: &Path) {
    // Before the first change nobody has seen the file, so it can still lie where all boards are.
    if !page.is_kept && page.product.boards.len() == 1 {
        let first = Product::project_of(&page.file, &page.product.boards[0]);
        let file = place_for(&[&first, project]);
        if !file.exists() {
            let name = page.product.boards[0].name.clone();
            page.product = Product::new(file.file_stem().unwrap_or_default().to_string_lossy());
            page.product.add(&file, &first, Some(&name));
            page.file = file;
        }
    }
}

fn add(page: &mut Joined, project: &Path) {
    let project = project.with_extension("kicad_pro");
    settle(page, &project);
    let file = page.file.clone();
    let mut name = String::new();
    page.change(|p| name = p.add(&file, &project, None));
    page.fresh.push(name);
}

/// How bad the worst is that is still to be looked at.
fn worst<'a>(all: impl Iterator<Item = &'a Finding>) -> Option<Level> {
    all.filter(|f| !f.is_accepted).map(|f| f.level).min().filter(|l| *l != Level::Note)
}

fn color_of(level: Option<Level>) -> Color {
    match level {
        Some(Level::Wrong) => theme::ERROR,
        Some(Level::Doubt) => theme::WARNING,
        _ => theme::QUIET,
    }
}

/// Parts the room among so many boards, so that they are as large as they can be.
fn rooms(n: usize, area: Area) -> Vec<Area> {
    let size = |across: usize| {
        let down = n.div_ceil(across);
        [(area.w - BETWEEN * (across - 1) as f32) / across as f32, (area.h - BETWEEN * (down - 1) as f32) / down as f32]
    };
    let worth = |across: &usize| {
        let [w, h] = size(*across);
        (w / 1.4).min(h)
    };
    let across = (1..=n.max(1)).max_by(|a, b| worth(a).total_cmp(&worth(b))).unwrap_or(1);
    let [w, h] = size(across);
    let place = |i: usize| Area::new(area.x + (i % across) as f32 * (w + BETWEEN), area.y + (i / across) as f32 * (h + BETWEEN), w, h);
    (0..n).map(place).collect()
}

/// The boards with their plugs, and what joins them.
fn boards(ui: &mut Ui, area: Area, page: &Joined, deeds: &mut Vec<Deed>) {
    let product = &page.product;
    let rooms = rooms(product.boards.len(), area);
    let mut spots: Vec<(End, [f32; 2])> = Vec::new();
    let body = text(theme::BODY, theme::TEXT);
    for (i, (board, room)) in product.boards.iter().zip(rooms).enumerate() {
        let mut room = room;
        let mut head = room.cut_top(theme::BUTTON);
        room.cut_top(4.0);
        if product.boards.len() > 1 {
            if ui.icon_button(&format!("Take {} out", board.name), head.cut_right(22.0).inset(0.0, 2.0), Icon::Close, false) {
                deeds.push(Deed::TakeOut(board.name.clone()));
            }
            head.cut_right(4.0);
        }
        if !page.is_own(i) && ui.side_button(&format!("Open {}", board.name), head.cut_right(52.0).inset(0.0, 1.0), "Open") {
            deeds.push(Deed::Open(i, Vec::new()));
        }
        head.cut_right(GAP);
        ui.clipped(head, |ui| ui.text(head, Side::Left, &board.name, body.semibold()));
        let read = page.read_of(&Product::project_of(&page.file, board));
        let quiet = text(theme::BODY, theme::QUIET);
        let Some(read) = read else {
            ui.text(room, Side::Center, "Reading…", quiet);
            continue;
        };
        let member = match &read.member {
            Ok(member) => member,
            Err(why) => {
                ui.paragraph(room, why, STEP, text(theme::BODY, theme::ERROR));
                continue;
            }
        };
        let plugs: Vec<_> = member.plugs().filter(|p| p.contacts().next().is_some()).collect();
        let is_flat = plugs.iter().any(|p| p.stands.is_some());
        let foot = if is_flat { Area::default() } else { room.cut_bottom(30.0) };
        if let Some(mini) = &read.mini {
            mini.draw(ui, room);
            // The plugs and what joins them come first here.
            ui.fill(room, 0.0, theme::GROUND.fade(0.4));
        } else {
            ui.frame(room, theme::SMALL_RADIUS, theme::PANEL, theme::PANEL_EDGE);
        }
        if plugs.is_empty() {
            ui.text(room, Side::Center, "No plugs on it yet", quiet);
        }
        for (k, plug) in plugs.iter().enumerate() {
            let at = match (&plug.stands, &read.mini) {
                (Some(s), Some(mini)) if is_flat => {
                    let [w, h] = mini.size.map(|v| v.max(1e-3));
                    let scale = (room.w / w).min(room.h / h);
                    // The middle of its pads, as its own place can be at pin 1.
                    let n = s.pads.len().max(1) as f64;
                    let sum = s.pads.iter().fold([0.0, 0.0], |a, p| [a[0] + p.at[0] / n, a[1] + p.at[1] / n]);
                    let own = [if s.is_behind { -sum[0] } else { sum[0] }, -sum[1]];
                    let (sin, cos) = s.degrees.to_radians().sin_cos();
                    let turned = [own[0] * cos + own[1] * sin, own[1] * cos - own[0] * sin];
                    let part = |v: f64, i: usize| ((v * f64::from(ecad_geom::MM) - mini.middle[i]) / mini.long) as f32 * scale;
                    [room.x + room.w / 2.0 + part(s.at[0] + turned[0], 0), room.y + room.h / 2.0 + part(s.at[1] + turned[1], 1)]
                }
                _ if is_flat => continue,
                _ => [foot.x + foot.w * (k as f32 + 0.5) / plugs.len() as f32, foot.y + foot.h / 2.0],
            };
            spots.push((End::new(&board.name, &plug.reference), at));
        }
    }
    // The lines first, so that they end below the plugs.
    let place = |e: &End| spots.iter().find(|s| s.0 == *e).map(|s| s.1);
    let mut signs: Vec<(usize, [f32; 2], Color)> = Vec::new();
    for (i, link) in product.links.iter().enumerate() {
        let (Some(a), Some(b)) = (place(&link.ends[0]), place(&link.ends[1])) else { continue };
        let level = worst(page.now.findings.iter().filter(|f| f.link == Some(i)));
        let is_chosen = page.chosen == Some(i);
        let color = if is_chosen { theme::TEXT } else { color_of(level) };
        ui.line(a, b, 5.0, theme::GROUND);
        ui.line(a, b, if is_chosen { 2.5 } else { 1.6 }, color);
        let t = 0.5 + 0.14 * ((i % 3) as f32 - 1.0);
        signs.push((i, [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t], color));
    }
    for offer in &page.now.offers {
        if let (Some(a), Some(b)) = (place(&offer.link.ends[0]), place(&offer.link.ends[1])) {
            dashes(ui, a, b, theme::QUIET);
        }
    }
    for (end, at) in &spots {
        let link = product.link_of(end);
        let count = spots.iter().filter(|s| s.0.board == end.board).count();
        let is_offered = page.now.offers.iter().any(|o| o.link.has(end));
        let is_picked = page.picked.as_ref() == Some(end);
        let is_named = count <= NAMED || link.is_some() || is_offered || is_picked;
        let style = text(theme::SMALL, if is_picked { theme::INK } else { theme::TEXT });
        let size = if is_named { [ui.width(&end.plug, style) + 10.0, 18.0] } else { [10.0, 10.0] };
        let place = Area::new(at[0] - size[0] / 2.0, at[1] - size[1] / 2.0, size[0], size[1]);
        let r = ui.sense(id(&*format!("plug {end}")), place.inset(-3.0, -3.0));
        let edge = if link.is_some() || r.hovered { theme::TEXT } else { theme::CONTROL };
        let fill = if is_picked { theme::TEXT } else if r.hovered { theme::PRESSED } else { theme::PANEL };
        ui.frame(place, theme::SMALL_RADIUS, fill, edge);
        if is_named {
            ui.text(place, Side::Center, &end.plug, style);
        }
        if r.clicked {
            deeds.push(match (&page.picked, link) {
                (_, Some(link)) => Deed::Choose(Some(link)),
                (Some(p), None) if p == end => Deed::Pick(None),
                (Some(p), None) if p.board != end.board => {
                    let known = page.now.partners.iter().find(|o| o.link.has(end));
                    let new = || Link::new(p.clone(), end.clone(), By::Cable(Cable::default()));
                    Deed::Join(vec![known.map_or_else(new, |o| o.link.clone())])
                }
                _ => Deed::Pick(Some(end.clone())),
            });
        }
        if !is_named && r.hovered {
            let w = ui.width(&end.plug, style) + 10.0;
            let tip = Area::new(at[0] - w / 2.0, at[1] - 28.0, w, 18.0);
            ui.frame(tip, theme::SMALL_RADIUS, theme::PANEL, theme::PANEL_EDGE);
            ui.text(tip, Side::Center, &end.plug, style);
        }
    }
    for (i, at, color) in signs {
        let words = match &product.links[i].by {
            By::Plugged => "plugged".to_owned(),
            By::Cable(c) => length(c.length_mm),
        };
        let style = text(theme::SMALL, theme::TEXT);
        let w = ui.width(&words, style) + 12.0;
        let place = Area::new(at[0] - w / 2.0, at[1] - 9.0, w, 18.0);
        let r = ui.sense(id(("link", i)), place);
        ui.frame(place, 9.0, if r.hovered { theme::PRESSED } else { theme::PANEL }, color);
        ui.text(place, Side::Center, &words, style);
        if r.clicked {
            deeds.push(Deed::Choose(Some(i).filter(|_| page.chosen != Some(i))));
        }
    }
}

fn dashes(ui: &mut Ui, a: [f32; 2], b: [f32; 2], color: Color) {
    let long = (b[0] - a[0]).hypot(b[1] - a[1]);
    let n = (long / 9.0).ceil().clamp(1.0, 300.0) as usize;
    let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    for i in 0..n {
        ui.line(at(i as f32 / n as f32), at((i as f32 + 0.5) / n as f32), 1.4, color);
    }
}

fn length(mm: f64) -> String {
    if mm >= 1000.0 { format!("{} m", mm / 1000.0) } else { format!("{mm} mm") }
}

fn section(ui: &mut Ui, at: Area, y: &mut f32, title: &str) {
    if *y > at.y + 1.0 {
        *y += 10.0;
    }
    ui.text(Area { y: *y, h: 22.0, ..at }, Side::Left, title, text(theme::BODY, theme::TEXT).semibold());
    *y += 26.0;
}

fn says(ui: &mut Ui, at: Area, y: &mut f32, words: &str, color: Color) {
    *y += ui.paragraph(Area { y: *y, h: 1e4, ..at }, words, STEP, text(theme::BODY, color)) + 4.0;
}

/// Buttons beside each other. Gives the place of the one that was clicked.
fn buttons(ui: &mut Ui, at: Area, y: &mut f32, all: &[(String, String)]) -> Option<usize> {
    let mut row = Area { y: *y, h: theme::BUTTON, ..at };
    let mut clicked = None;
    for (i, (name, label)) in all.iter().enumerate() {
        let w = ui.width(label, text(theme::BODY, theme::TEXT)) + 22.0;
        if w > row.w {
            *y += theme::BUTTON + 6.0;
            row = Area { y: *y, h: theme::BUTTON, ..at };
        }
        if ui.side_button(name, row.cut_left(w.min(row.w)), label) {
            clicked = Some(i);
        }
        row.cut_left(6.0);
    }
    *y += theme::BUTTON + GAP;
    clicked
}

/// The column at the right.
fn what_there_is(ui: &mut Ui, at: Area, y: &mut f32, page: &Joined, deeds: &mut Vec<Deed>) {
    if page.picked.is_some() {
        return goes_to(ui, at, y, page, deeds);
    }
    if let Some(i) = page.chosen {
        return about_link(ui, at, y, page, i, deeds);
    }
    if let (Some(b), true) = (page.board, page.case.is_open) {
        return about_board(ui, at, y, page, b, deeds);
    }
    if let Some(begun) = &page.begun {
        section(ui, at, y, &format!("{} has begun", begun.name));
        for words in &begun.doubts {
            says(ui, at, y, words, theme::WARNING);
        }
        for words in &begun.notes {
            says(ui, at, y, words, theme::QUIET);
        }
        let all = [("open the new board".to_owned(), format!("Open {}", begun.name)), ("new board read".to_owned(), "Good".to_owned())];
        match buttons(ui, at, y, &all) {
            Some(0) => deeds.extend(page.product.place_of(&begun.name).map(|b| Deed::Open(b, Vec::new()))),
            Some(_) => deeds.push(Deed::Read),
            None => {}
        }
    }
    let offers = &page.now.offers;
    if !offers.is_empty() {
        section(ui, at, y, if offers.len() == 1 { "These seem to belong together" } else { "Pairs that seem to belong together" });
        for o in offers {
            pair(ui, at, y, &o.link.title(), o, deeds);
        }
        if offers.len() > 1 && buttons(ui, at, y, &[("join all".to_owned(), format!("Join all {}", offers.len()))]).is_some() {
            deeds.push(Deed::Join(offers.iter().map(|o| o.link.clone()).collect()));
        }
    }
    let (fine, open): (Vec<&Finding>, Vec<&Finding>) = page.now.findings.iter().partition(|f| f.is_accepted);
    let is_joined = !page.product.links.is_empty();
    // Boards that wait to be joined need no reproach.
    let open: Vec<&Finding> = open.into_iter().filter(|f| is_joined || f.kind != "alone").collect();
    if !open.is_empty() {
        section(ui, at, y, "Between the boards");
        for f in open {
            finding(ui, at, y, page, f, deeds);
        }
    } else if is_joined && page.reading.is_none() {
        section(ui, at, y, "Between the boards");
        says(ui, at, y, "Nothing wrong was found: supplies, grounds, signals, and what the wires carry", theme::QUIET);
    }
    if is_joined {
        section(ui, at, y, "What is joined");
        for (i, link) in page.product.links.iter().enumerate() {
            let level = worst(page.now.findings.iter().filter(|f| f.link == Some(i)));
            let note = match &link.by {
                By::Plugged => "plugged".to_owned(),
                By::Cable(c) => length(c.length_mm),
            };
            if line(ui, at, y, "about", &link.title(), &note, level) {
                deeds.push(Deed::Choose(Some(i)));
            }
        }
    }
    if !fine.is_empty() {
        section(ui, at, y, "Said to be fine");
        for f in fine {
            says(ui, at, y, &f.says, theme::QUIET);
            if buttons(ui, at, y, &[(format!("not fine {}", f.key), "Not fine after all".to_owned())]).is_some() {
                deeds.push(Deed::Accept(f.key.clone(), false));
            }
        }
    }
    section(ui, at, y, if page.product.boards.len() < 2 { "Add the other boards" } else { "Add a board" });
    let is_used = |p: &PathBuf| page.product.boards.iter().any(|b| is_same(p, &Product::project_of(&page.file, b)));
    let mut is_offered = false;
    for p in page.near.iter().filter(|p| !is_used(p)) {
        is_offered = true;
        let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let folder = p.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
        if line(ui, at, y, "add", &name, &folder, None) {
            deeds.push(Deed::Add(p.clone()));
        }
    }
    if !is_offered && page.product.boards.len() < 2 {
        says(ui, at, y, "No other project is beside this one", theme::QUIET);
    }
    *y += 4.0;
    if buttons(ui, at, y, &[("other board".to_owned(), "Choose a file…".to_owned())]).is_some() {
        deeds.push(Deed::AddOther);
    }
}

/// A line of a list that can be clicked.
fn line(ui: &mut Ui, at: Area, y: &mut f32, name: &str, words: &str, note: &str, level: Option<Level>) -> bool {
    let row = Area { y: *y, h: theme::ROW, ..at };
    *y += theme::ROW;
    let r = ui.sense(id(&*format!("{name} {words}")), row);
    let lit = ui.glide(id((name, words, "lit")), r.hovered as u8 as f32);
    ui.fill(row, theme::SMALL_RADIUS, theme::HOVER.fade(lit));
    let mut inner = row.inset(6.0, 0.0);
    if let Some(level) = level {
        ui.text(inner.cut_left(12.0), Side::Left, "!", text(theme::BODY, color_of(Some(level))).semibold());
    }
    let used = ui.text(inner, Side::Right, note, text(theme::SMALL, theme::QUIET));
    inner.cut_right(used + GAP);
    ui.clipped(inner, |ui| ui.text(inner, Side::Left, words, text(theme::BODY, theme::TEXT)));
    r.clicked
}

fn pair(ui: &mut Ui, at: Area, y: &mut f32, words: &str, o: &Suggestion, deeds: &mut Vec<Deed>) {
    let mut row = Area { y: *y, h: theme::BUTTON, ..at };
    *y += theme::BUTTON + 2.0;
    if ui.side_button(&format!("join {}", o.link.title()), row.cut_right(52.0), "Join") {
        deeds.push(Deed::Join(vec![o.link.clone()]));
    }
    row.cut_right(GAP);
    ui.clipped(row, |ui| ui.text(row, Side::Left, words, text(theme::BODY, theme::TEXT)));
    let way = if o.link.pins.is_some() { "With a cable that crosses the wires" } else if o.link.cable().is_some() { "With a cable" } else { "Plugged together" };
    let words = match (o.agree, o.named) {
        (_, 0) => way.to_owned(),
        (a, n) => format!("{way}. {a} of {n} named pins agree"),
    };
    says(ui, Area { w: at.w - 60.0, ..at }, y, &words, theme::QUIET);
}

/// Where a picked plug can go.
fn goes_to(ui: &mut Ui, at: Area, y: &mut f32, page: &Joined, deeds: &mut Vec<Deed>) {
    let Some(end) = &page.picked else { return };
    section(ui, at, y, &format!("Where does {end} go?"));
    if let Some(words) = about_plug(page, end) {
        says(ui, at, y, &words, theme::QUIET);
    }
    if page.now.partners.is_empty() {
        let words = if page.product.boards.len() < 2 { "Add the other board first" } else { "The other boards have no free plug" };
        says(ui, at, y, words, theme::TEXT);
    }
    for o in page.now.partners.iter().take(BEST) {
        let other = if o.link.ends[0] == *end { &o.link.ends[1] } else { &o.link.ends[0] };
        pair(ui, at, y, &other.to_string(), o, deeds);
    }
    if page.now.partners.len() > BEST {
        let words = format!("{} more plugs fit less well. Click one on its board to take it", page.now.partners.len() - BEST);
        says(ui, at, y, &words, theme::QUIET);
    }
    says(ui, at, y, "No board for it yet? A new one gets the plug that fits, with the same nets", theme::QUIET);
    let all = [("begin a board".to_owned(), "Begin a new board…".to_owned()), ("pick none".to_owned(), "Cancel".to_owned())];
    match buttons(ui, at, y, &all) {
        Some(0) => deeds.push(Deed::Start(true)),
        Some(_) => deeds.push(Deed::Pick(None)),
        None => {}
    }
}

/// What the new board is called, and which plugs it goes to.
fn new_board(ui: &mut Ui, at: Area, y: &mut f32, start: &mut Start, is_busy: bool, deeds: &mut Vec<Deed>) {
    section(ui, at, y, &format!("A new board for {}.{}", start.board, start.plugs[0].0));
    let body = text(theme::BODY, theme::TEXT);
    let mut row = Area { y: *y, h: 30.0, ..at };
    *y += 30.0 + GAP;
    ui.text(row.cut_left(60.0), Side::Left, "Name", body);
    ui.frame(row, theme::SMALL_RADIUS, theme::FIELD, ui.light);
    ui.typed(id("name of the new board"), row.inset(8.0, 0.0), &mut start.name, 20.0, body);
    if start.plugs.len() > 1 {
        says(ui, at, y, "It goes to these plugs at once", theme::QUIET);
        for (plug, is_on) in start.plugs.iter().skip(1) {
            let row = Area { y: *y, h: theme::ROW, ..at };
            *y += theme::ROW;
            if ui.check(&format!("also {plug}"), row, plug, *is_on) {
                deeds.push(Deed::StartWith(plug.clone(), !is_on));
            }
        }
        *y += GAP;
    }
    if start.is_plugged {
        let sizes = [("Fitting".to_owned(), Size::Fitting), ("Same size".to_owned(), Size::Same), ("Small".to_owned(), Size::Around)];
        if let Some(to) = ui.one_of("new board", Area { y: *y, h: 30.0, ..at }, &sizes, start.size) {
            deeds.push(Deed::StartSize(to));
        }
        *y += 30.0 + GAP;
        let words = match start.size {
            Size::Fitting => "As large as the other board if the plugs reach over most of it, or else just around them",
            Size::Same => "With the edge and the screw holes of the other board",
            Size::Around => "Just around the plugs",
        };
        says(ui, at, y, words, theme::QUIET);
        says(ui, at, y, "Its plugs lie where they meet the other ones, so nothing has to be measured", theme::QUIET);
    } else {
        says(ui, at, y, "It gets the same plug with the same nets, and a cable joins the two", theme::QUIET);
    }
    if is_busy {
        return says(ui, at, y, "Making the new board…", theme::QUIET);
    }
    let all = [("begin it".to_owned(), "Begin the board".to_owned()), ("don't begin".to_owned(), "Cancel".to_owned())];
    match buttons(ui, at, y, &all) {
        Some(0) => deeds.push(Deed::Begin),
        Some(_) => deeds.push(Deed::Start(false)),
        None => {}
    }
}

/// `JST PH, 4 pins: GND, +3V3, SDA, SCL`.
fn about_plug(page: &Joined, end: &End) -> Option<String> {
    let members = page.members();
    let member = members.get(page.product.place_of(&end.board)?)?.as_ref()?;
    let part = &member.parts[member.part(&end.plug)?];
    let kind = family::family(part).map_or_else(|| part.value.clone(), |f| f.name.to_owned());
    let nets: Vec<String> = part.contacts().filter_map(|(_, p)| member.net_of(p)?.title()).collect();
    let more = if nets.len() > 12 { "…" } else { "" };
    let nets = nets[..nets.len().min(12)].join(", ");
    let pins = part.contacts().count();
    debug_assert_eq!(part.sort, Sort::Plug);
    Some(format!("{kind}, {pins} pins: {nets}{more}").trim_start_matches(", ").to_owned())
}

fn finding(ui: &mut Ui, at: Area, y: &mut f32, page: &Joined, f: &Finding, deeds: &mut Vec<Deed>) {
    let sign = Area { y: *y, h: STEP, w: 14.0, ..at };
    let color = if f.level == Level::Note { theme::QUIET } else { color_of(Some(f.level)) };
    ui.text(sign, Side::Left, if f.level == Level::Note { "·" } else { "!" }, text(theme::BODY, color).semibold());
    let at = Area { x: at.x + 14.0, w: at.w - 14.0, ..at };
    says(ui, at, y, &f.says, theme::TEXT);
    says(ui, at, y, &f.help, theme::QUIET);
    let mut all: Vec<(String, String, Deed)> = Vec::new();
    match &f.fix {
        Some(Fix::Pins(_)) => all.push((format!("fix {}", f.key), "Cross the wires".to_owned(), Deed::Mend(f.clone()))),
        Some(Fix::Wire(w)) => all.push((format!("fix {}", f.key), format!("Take {w} mm²"), Deed::Mend(f.clone()))),
        None => {}
    }
    let mut boards: Vec<usize> = Vec::new();
    f.places.iter().filter(|p| !boards.contains(&p.0)).map(|p| p.0).collect::<Vec<_>>().into_iter().for_each(|b| {
        if !boards.contains(&b) {
            boards.push(b);
        }
    });
    for b in boards.into_iter().take(2) {
        let name = &page.product.boards[b].name;
        let places = f.places.iter().filter(|p| p.0 == b).map(|p| p.1.clone()).collect();
        all.push((format!("show {name} {}", f.key), format!("Show in {name}"), Deed::Open(b, places)));
    }
    all.push((format!("fine {}", f.key), "This is fine".to_owned(), Deed::Accept(f.key.clone(), true)));
    let labels: Vec<(String, String)> = all.iter().map(|a| (a.0.clone(), a.1.clone())).collect();
    if let Some(i) = buttons(ui, at, y, &labels) {
        deeds.push(all.swap_remove(i).2);
    }
}

/// A name, and its value between two buttons. Tells whether it goes up or down.
fn stepper(ui: &mut Ui, at: Area, y: &mut f32, name: &str, value: &str) -> Option<f64> {
    let mut row = Area { y: *y, h: 30.0, ..at };
    *y += 34.0;
    let body = text(theme::BODY, theme::TEXT);
    let up = ui.side_button(&format!("more {name}"), row.cut_right(30.0).inset(2.0, 2.0), "+");
    ui.text(row.cut_right(84.0), Side::Center, value, body.semibold());
    let down = ui.side_button(&format!("less {name}"), row.cut_right(30.0).inset(2.0, 2.0), "−");
    ui.text(row, Side::Left, name, body);
    up.then_some(1.0).or(down.then_some(-1.0))
}

/// One board in 3D: where it stands, and how it goes elsewhere.
fn about_board(ui: &mut Ui, at: Area, y: &mut f32, page: &Joined, board: usize, deeds: &mut Vec<Deed>) {
    let used = &page.product.boards[board];
    if buttons(ui, at, y, &[("all boards".to_owned(), "Back to all".to_owned())]).is_some() {
        deeds.push(Deed::ChooseBoard(None));
    }
    section(ui, at, y, &used.name);
    let Some(shown) = &page.case.shown else { return };
    if let Some(Err(why)) = shown.bodies.get(board) {
        return says(ui, at, y, why, theme::WARNING);
    }
    let Some(Some(place)) = shown.stood.places.get(board) else { return };
    let group = shown.stood.groups[board];
    let others: Vec<&str> = (0..page.product.boards.len())
        .filter(|b| *b != board && shown.stood.groups.get(*b) == Some(&group))
        .map(|b| &*page.product.boards[b].name)
        .collect();
    let is_put = (0..page.product.boards.len()).any(|b| shown.stood.groups.get(b) == Some(&group) && page.product.boards[b].spot.is_some());
    if !others.is_empty() {
        says(ui, at, y, &format!("Plugged to {}, so they move together", others.join(" and ")), theme::QUIET);
    }
    let words = if is_put { "It stays where it was put" } else { "Its place was found by itself. Drag the board to put it elsewhere" };
    says(ui, at, y, words, theme::QUIET);
    let Some(spot) = ecad_together::spot_of(place) else {
        return says(ui, at, y, "It stands on its edge, as its plug wants it. Move the board that it is plugged to", theme::QUIET);
    };
    *y += 4.0;
    let step = if ui.input.mods.shift { 0.1 } else { 1.0 };
    let mut to = spot;
    for (axis, name) in ["To the right", "To the back", "Height"].into_iter().enumerate() {
        if let Some(way) = stepper(ui, at, y, name, &format!("{:.1} mm", spot.at[axis] + 0.0)) {
            to.at[axis] = ((spot.at[axis] + way * step) * 100.0).round() / 100.0;
        }
    }
    if let Some(way) = stepper(ui, at, y, "Turned", &format!("{}°", spot.turn)) {
        to.turn = (spot.turn + way * if step < 1.0 { 1.0 } else { 90.0 }).rem_euclid(360.0);
    }
    says(ui, at, y, "With Shift the steps are small", theme::FAINT);
    let mut all = vec![("turn over".to_owned(), "Turn it over".to_owned())];
    if is_put {
        all.push(("find its place".to_owned(), "Find its place again".to_owned()));
    }
    match buttons(ui, at, y, &all) {
        Some(0) => to.is_over = !to.is_over,
        Some(_) => return deeds.push(Deed::Free(board)),
        None => {}
    }
    if to != spot && !page.case.is_busy() {
        let mut all = shown.put(board, [0.0; 3]);
        if let Some(own) = all.iter_mut().find(|a| a.1 == board) {
            own.2 = to;
        }
        deeds.push(Deed::Put(all));
    }
}

/// One connection: how, and what each pin meets.
fn about_link(ui: &mut Ui, at: Area, y: &mut f32, page: &Joined, i: usize, deeds: &mut Vec<Deed>) {
    let link = &page.product.links[i];
    let Some(seen) = page.now.links.get(i) else { return };
    if buttons(ui, at, y, &[("all links".to_owned(), "Back to all".to_owned())]).is_some() {
        deeds.push(Deed::Choose(None));
    }
    section(ui, at, y, &link.title());
    let ways = [("Plugged together".to_owned(), false), ("Cable".to_owned(), true)];
    let is_cable = link.cable().is_some();
    if let Some(to) = ui.one_of("joined by", Area { y: *y, h: 30.0, ..at }, &ways, is_cable) {
        deeds.push(Deed::By(i, if to { By::Cable(Cable::default()) } else { By::Plugged }));
    }
    *y += 30.0 + GAP;
    let whole = Whole::new(&page.product, page.members());
    let body = text(theme::BODY, theme::TEXT);
    if let Some(cable) = link.cable() {
        let mut row = Area { y: *y, h: 30.0, ..at };
        *y += 34.0;
        let other = |up: bool| {
            let next = if up { LENGTHS.iter().find(|l| **l > cable.length_mm) } else { LENGTHS.iter().rev().find(|l| **l < cable.length_mm) };
            next.map(|l| Deed::By(i, By::Cable(Cable { length_mm: *l, ..*cable })))
        };
        if ui.side_button("longer", row.cut_right(30.0).inset(2.0, 2.0), "+") {
            deeds.extend(other(true));
        }
        ui.text(row.cut_right(70.0), Side::Center, &length(cable.length_mm), body.semibold());
        if ui.side_button("shorter", row.cut_right(30.0).inset(2.0, 2.0), "−") {
            deeds.extend(other(false));
        }
        ui.text(row, Side::Left, "Length", body);
        if let Some(used) = wires::used(&whole, i) {
            let mut words = used.wire.map(|w| format!("Wires of {}", family::wire_name(w))).unwrap_or_default();
            if cable.wire_mm2.is_none() && !words.is_empty() {
                words += if used.amps > 0.0 { ", enough for what flows" } else { ", the usual ones" };
            }
            if used.amps > 0.0 {
                words += &format!(". Up to {:.2} A", used.amps);
            }
            if let (Some(wire), true) = (used.wire, used.amps > 0.0) {
                words += &format!(", {:.2} V are lost", used.lost(cable.length_mm, wire));
            }
            if !words.is_empty() {
                says(ui, at, y, &words, theme::QUIET);
            }
        }
    }
    if let Some(joint) = page.case.shown.as_ref().filter(|_| !is_cable).and_then(|s| *s.stood.joints.get(i)?)
        && let Some(gap) = link.gap_mm.or(joint.gap.map(f64::from))
    {
        if let Some(way) = stepper(ui, at, y, "Between the boards", &format!("{gap:.1} mm")) {
            let step = if ui.input.mods.shift { 0.1 } else { 0.5 };
            deeds.push(Deed::Gap(i, Some(((gap + way * step).max(0.0) * 10.0).round() / 10.0)));
        }
        let words = match (link.gap_mm.is_some(), joint.is_guess) {
            (true, _) => "This was set by hand",
            (_, true) => "The usual height of such plugs. Look it up in their datasheets",
            _ => "From the 3D models of the plugs",
        };
        says(ui, at, y, words, theme::QUIET);
        if link.gap_mm.is_some() && buttons(ui, at, y, &[("usual gap".to_owned(), "Take the usual one".to_owned())]).is_some() {
            deeds.push(Deed::Gap(i, None));
        }
    }
    if let Some(why) = &seen.trouble {
        says(ui, at, y, why, theme::ERROR);
    }
    for f in page.now.findings.iter().filter(|f| f.link == Some(i) && !f.is_accepted) {
        finding(ui, at, y, page, f, deeds);
    }
    section(ui, at, y, "What each pin meets");
    let wrong: Vec<usize> = page.now.findings.iter().filter(|f| f.link == Some(i) && f.level == Level::Wrong).flat_map(|f| f.wires.clone()).collect();
    let half = at.w / 2.0;
    for (k, wire) in seen.wires.iter().enumerate() {
        let nets = whole.nets_of(seen, wire);
        let is_wrong = wrong.contains(&k);
        for side in 0..2 {
            let mut place = Area { x: at.x + side as f32 * half, y: *y, w: half - 6.0, h: 20.0 };
            ui.text(place.cut_left(34.0), Side::Left, &wire.numbers[side], text(theme::BODY, theme::QUIET));
            let (words, color) = match nets[side] {
                Some(at) => (whole.title(at), if is_wrong { theme::ERROR } else { theme::TEXT }),
                None => ("open".to_owned(), theme::FAINT),
            };
            ui.clipped(place, |ui| ui.text(place, Side::Left, &words, text(theme::BODY, color)));
        }
        *y += 20.0;
    }
    *y += GAP;
    let mut all: Vec<(String, String, Deed)> = Vec::new();
    if is_cable && let Some(pins) = wires::by_name(&whole, seen) {
        all.push(("pins by name".to_owned(), "Join pins by their names".to_owned(), Deed::ByName(i, Some(pins))));
    }
    if is_cable && link.pins.is_some() {
        all.push(("pins by number".to_owned(), "Join pins by their numbers".to_owned(), Deed::ByName(i, None)));
    }
    all.push(("take apart".to_owned(), "Take apart".to_owned(), Deed::Cut(i)));
    let labels: Vec<(String, String)> = all.iter().map(|a| (a.0.clone(), a.1.clone())).collect();
    if let Some(k) = buttons(ui, at, y, &labels) {
        deeds.push(all.swap_remove(k).2);
    }
}
