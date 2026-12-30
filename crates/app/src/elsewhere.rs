//! Another program writes the files of the open design, such as an AI that runs the command `ecad`. The
//! window goes along with it at once: each time is one step that can be taken back, and stands in the
//! same list as what an AI does here by itself (`aide.rs`).

use crate::aide::Outside;
use crate::app::{App, Wake};
use crate::change::Stamp;
use crate::document::Document;
use crate::question::Question;
use ecad_board::Board;
use ecad_schematic::Design;
use ecad_sexpr::{Doc, Kind, NodeId};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// So often the files are looked at. What is still being written looks different the next time.
const EVERY: Duration = Duration::from_millis(250);

type Stamps = Vec<(PathBuf, Option<Stamp>)>;

/// What the thread that looks at the files shares with the window.
#[derive(Default)]
struct Shared {
    /// The files as the window knows them, for the schematic and the board.
    known: [Stamps; 2],
    /// As they are now, where that is something else and did not change from one look to the next.
    new: [Option<Stamps>; 2],
}

#[derive(Default)]
pub(crate) struct Elsewhere {
    watch: Option<Arc<Mutex<Shared>>>,
    reading: Option<Reading>,
    /// Changes that the person did not want to see over their own.
    left: [Option<Stamps>; 2],
    /// The person wants to see them although that hides what they did.
    wanted: bool,
}

struct Reading {
    on_page: bool,
    stamps: Stamps,
    result: Receiver<Result<Read, String>>,
    read: Option<Read>,
}

/// A half of the project as its files are now.
struct Read {
    new: New,
    nodes: Vec<(usize, Vec<NodeId>)>,
}

enum New {
    Board(Box<Board>),
    Sheets(Box<Design>),
}

fn stamps_of(doc: &Document) -> Stamps {
    match &doc.pages {
        Some(p) => {
            let stamps = doc.versions.page_stamps.iter().chain(std::iter::repeat(&None));
            let all = p.design.pages.iter().zip(stamps).enumerate();
            all.filter(|(i, _)| p.design.is_used(*i)).map(|(_, ((path, _), s))| (path.clone(), *s)).collect()
        }
        None => vec![(doc.path.clone(), doc.versions.stamp)],
    }
}

fn now(files: &Stamps) -> Stamps {
    files.iter().map(|(f, _)| (f.clone(), Stamp::of(f))).collect()
}

/// Whether one of them was written since. Those that are gone or were never there say nothing.
fn is_other(known: &Stamps, now: &Stamps) -> bool {
    known.iter().zip(now).any(|(a, b)| a.1.is_some() && b.1.is_some() && a.1 != b.1)
}

fn watch(shared: &Weak<Mutex<Shared>>, wake: &Wake) {
    let mut last: [Stamps; 2] = Default::default();
    while let Some(shared) = shared.upgrade() {
        let known = match shared.lock() {
            Ok(s) => s.known.clone(),
            Err(_) => return,
        };
        for (i, known) in known.iter().enumerate() {
            let now = now(known);
            let is_new = is_other(known, &now) && now == last[i];
            if let Ok(mut s) = shared.lock() {
                let new = is_new.then(|| now.clone());
                if s.known[i] == *known && s.new[i] != new {
                    let tells = new.is_some();
                    s.new[i] = new;
                    drop(s);
                    if tells {
                        wake();
                    }
                }
            }
            last[i] = now;
        }
        drop(shared);
        std::thread::sleep(EVERY);
    }
}

/// The same for two items that say the same, in whatever file.
fn print(doc: &Doc, node: NodeId, to: &mut DefaultHasher) {
    if doc.kind(node) == Kind::List {
        '('.hash(to);
        doc.children(node).for_each(|c| print(doc, c, to));
        ')'.hash(to);
    } else {
        doc.raw(node).hash(to);
    }
}

/// The items of a file that the other one does not have. Both were read by themselves, so only what they
/// say tells that they are the same.
fn unlike(old: &Doc, new: &Doc) -> Vec<NodeId> {
    let print = |doc: &Doc, n| {
        let mut h = DefaultHasher::new();
        print(doc, n, &mut h);
        h.finish()
    };
    let mut there: HashMap<u64, usize> = HashMap::new();
    old.args(old.root()).for_each(|n| *there.entry(print(old, n)).or_default() += 1);
    let is_new = |n: &NodeId| match there.get_mut(&print(new, *n)) {
        Some(left) if *left > 0 => {
            *left -= 1;
            false
        }
        _ => true,
    };
    new.args(new.root()).filter(is_new).collect()
}

fn read(path: &Path, board: &Board, design: Option<&Design>) -> Result<Read, String> {
    let new = Document::open(path)?;
    match (new.pages, design) {
        (Some(pages), Some(old)) => {
            let nodes = pages.design.pages.iter().enumerate().map(|(i, (path, page))| {
                let before = old.pages.iter().find(|(p, _)| p == path);
                let nodes = match before {
                    Some((_, before)) => unlike(&before.doc, &page.doc),
                    None => page.doc.args(page.doc.root()).collect(),
                };
                (i, nodes)
            });
            let nodes = nodes.filter(|n| !n.1.is_empty()).collect();
            Ok(Read { new: New::Sheets(Box::new(pages.design)), nodes })
        }
        _ => {
            let new = Arc::unwrap_or_clone(new.board);
            let nodes = vec![(0, unlike(&board.doc, &new.doc))];
            Ok(Read { new: New::Board(Box::new(new)), nodes })
        }
    }
}

impl App {
    /// Takes over what other programs wrote, as soon as nothing here is in the way.
    pub(crate) fn look_elsewhere(&mut self) {
        if self.doc.is_none() || self.is_at_start() {
            self.elsewhere = Elsewhere::default();
            return;
        }
        let known = [true, false].map(|on_page| self.half(on_page).map_or(Vec::new(), stamps_of));
        let watch_it = || {
            let shared = Arc::new(Mutex::new(Shared::default()));
            let (weak, wake) = (Arc::downgrade(&shared), self.wake.clone());
            // Without it the window is as it was before it could do this.
            let _ = std::thread::Builder::new().name("files".into()).spawn(move || watch(&weak, &wake));
            shared
        };
        let shared = self.elsewhere.watch.get_or_insert_with(watch_it).clone();
        let new = match shared.lock() {
            Ok(mut s) => {
                for (i, known) in known.iter().enumerate() {
                    if s.known[i] != *known {
                        s.known[i].clone_from(known);
                        s.new[i] = None;
                    }
                }
                s.new.clone()
            }
            Err(_) => return,
        };
        self.finish_reading();
        if self.elsewhere.reading.is_some() || self.is_loading() || self.is_loading_other() {
            return;
        }
        for (i, on_page) in [true, false].into_iter().enumerate() {
            let Some(stamps) = new[i].clone().filter(|s| self.elsewhere.left[i].as_ref() != Some(s)) else { continue };
            let Some(doc) = self.half(on_page) else { continue };
            let (path, board) = (doc.path.clone(), doc.board.clone());
            let design = doc.pages.as_ref().map(|p| p.design.clone());
            let (send, result) = channel();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                if send.send(read(&path, &board, design.as_ref())).is_ok() {
                    wake();
                }
            });
            self.elsewhere.reading = Some(Reading { on_page, stamps, result, read: None });
            return;
        }
    }

    /// Why what was written elsewhere has to wait here.
    fn is_in_the_way(&self) -> bool {
        self.has_hands_full() || self.works_on().is_some() || self.is_comparing() || self.aide.is_working() || self.saving.is_some()
    }

    fn finish_reading(&mut self) {
        let Some(mut reading) = self.elsewhere.reading.take() else { return };
        let i = usize::from(!reading.on_page);
        if reading.read.is_none() {
            match reading.result.try_recv() {
                Ok(Ok(read)) => reading.read = Some(read),
                Err(TryRecvError::Empty) => {
                    self.elsewhere.reading = Some(reading);
                    return;
                }
                // Half written, or no longer a design: what is shown stays, until it is written again.
                Ok(Err(why)) => {
                    self.elsewhere.left[i] = Some(reading.stamps);
                    return self.tell(format!("Another program wrote a file that cannot be read, so yours stays: {why}"), true);
                }
                Err(TryRecvError::Disconnected) => {
                    self.elsewhere.left[i] = Some(reading.stamps);
                    let words = format!("Another program wrote a file that could not be read, so yours stays: {}", crate::parts::FAULT);
                    return self.tell(words, true);
                }
            }
        }
        let Some(doc) = self.half(reading.on_page) else { return };
        // Saved here in the meantime, or written once more: the next look finds it.
        if !is_other(&stamps_of(doc), &reading.stamps) || now(&reading.stamps) != reading.stamps {
            return;
        }
        if self.is_in_the_way() {
            self.elsewhere.reading = Some(reading);
            return;
        }
        let is_unsaved = doc.is_unsaved();
        if is_unsaved && !std::mem::take(&mut self.elsewhere.wanted) {
            self.question = Some(Question::WrittenElsewhere);
            self.elsewhere.reading = Some(reading);
            return;
        }
        let (Some(read), on_page) = (reading.read.take(), reading.on_page) else { return };
        self.take_from_files(on_page, read);
    }

    /// The answer to [`Question::WrittenElsewhere`].
    pub(crate) fn wants_from_files(&mut self, is_wanted: bool) {
        if is_wanted {
            self.elsewhere.wanted = true;
        } else if let Some(reading) = self.elsewhere.reading.take() {
            self.elsewhere.left[usize::from(!reading.on_page)] = Some(reading.stamps);
        }
    }

    fn take_from_files(&mut self, on_page: bool, read: Read) {
        let is_shown = self.on_schematic() == on_page;
        let was_whole = self.shows_whole();
        let Some(doc) = self.half_mut(on_page) else { return };
        let words = ecad_link::said::about(&doc.own_files());
        let is_ours = words.is_some();
        let says = words.unwrap_or_else(|| "Changed by another program".to_owned());
        doc.take_files(read.new, &says);
        if on_page {
            self.behind = true;
        }
        if is_shown {
            self.copper_is_as_read();
            self.after_change();
            self.keep_whole(was_whole);
        } else {
            self.changed.all();
            self.unsettle();
            self.retitle();
        }
        self.list_outside(Outside { on_page, says, nodes: read.nodes, is_ours });
    }
}

impl Document {
    /// The files that it is made of.
    fn own_files(&self) -> Vec<PathBuf> {
        stamps_of(self).into_iter().map(|s| s.0).collect()
    }

    /// Goes on with what is in the files, as one change.
    fn take_files(&mut self, new: New, label: &str) {
        self.selection.clear();
        match new {
            New::Board(new) => {
                let old = Board::clone(&self.board);
                self.take_board(new.in_place_of(old, label));
                self.versions.stamp = Stamp::of(&self.path);
            }
            New::Sheets(new) => {
                let Some(old) = self.pages.as_ref().map(|p| p.design.clone()) else { return };
                self.take_design(new.in_place_of(old, label), &[]);
                self.versions.page_stamps = self.page_stamps();
                self.touched.clear();
            }
        }
        self.names_changed = false;
        self.versions.is_in_files();
    }
}
