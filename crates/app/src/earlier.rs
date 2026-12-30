//! The versions of a design from before each save, and the page to go back to one of them.

use crate::app::App;
use crate::change::Versions;
use crate::document::Document;
use crate::input::Key;
use crate::lay::count;
use crate::mini::Mini;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, id, text};
use ecad_board::Board;
use ecad_earlier::{Store, Version};
use ecad_schematic::{Design, Page};
use ecad_sexpr::Style;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::SystemTime;

const ROW: f32 = 92.0;
const LABEL: &str = "Go back to an earlier version";
/// Changes that leave little of the board as it was.
const LARGE: [&str; 2] = ["Place parts", LABEL];

/// The page with the versions.
pub(crate) struct Earlier {
    rows: Vec<Row>,
    /// Versions are read one after the other on another thread, as they can be large.
    read: Receiver<(usize, Seen)>,
}

struct Row {
    version: Version,
    seen: Option<Seen>,
}

/// What there is to know a version by.
struct Seen {
    mini: Option<Mini>,
    facts: String,
}

/// The state of a design in the texts of its files.
enum State {
    Board(Board),
    Pages(Design, Vec<PathBuf>),
}

impl State {
    fn read(path: &Path, version: &Version) -> Result<State, String> {
        let files = version.read().map_err(|e| e.to_string())?;
        if path.extension().is_none_or(|e| e != "kicad_sch") {
            let (_, text) = files.into_iter().next().ok_or("nothing was kept")?;
            return Board::open_as(path, text).map(State::Board).map_err(|e| e.to_string());
        }
        let (mut known, mut names) = (Vec::new(), Vec::new());
        for (path, text) in files {
            known.push((path.clone(), Page::parse(text).map_err(|e| e.to_string())?));
            names.push(path);
        }
        // Names were made whole when they were kept, and pages are looked up by their names.
        let path = dunce::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        let design = Design::load_with(&path, known).map_err(|e| e.to_string())?;
        Ok(State::Pages(design, names))
    }

    fn seen(&self) -> Seen {
        match self {
            State::Board(board) => {
                let [w, h] = crate::lay::size_of(board);
                let parts = count(board.footprints.len(), "part", "parts");
                let tracks = count(board.tracks.len(), "track", "tracks");
                let size = if w * h > 0.0 { format!("{w:.0} × {h:.0} mm, ") } else { String::new() };
                Seen { mini: Mini::of_board(board), facts: format!("{size}{parts}, {tracks}") }
            }
            State::Pages(design, _) => {
                let parts = count(design.real_parts().len(), "part", "parts");
                let sheets = count(design.sheets.len(), "sheet", "sheets");
                Seen { mini: Mini::of_design(design), facts: format!("{parts} on {sheets}") }
            }
        }
    }
}

impl Document {
    /// The files that make it up.
    fn files(&self) -> Vec<PathBuf> {
        let Some(pages) = &self.pages else { return vec![self.path.clone()] };
        let design = &pages.design;
        let used = design.pages.iter().enumerate().filter(|(i, _)| design.is_used(*i));
        used.map(|(_, (path, _))| path.clone()).collect()
    }

    /// The names of the changes since it was saved, the first one first.
    fn changes_since(&self) -> Vec<String> {
        let Some(n) = self.versions.since_saved().filter(|_| !self.is_schematic()) else {
            return Vec::new();
        };
        let mut all: Vec<String> =
            self.board.labels().into_iter().take(n).map(str::to_owned).collect();
        all.reverse();
        all
    }
}

impl App {
    /// Keeps what is in the files that are about to be saved over. Gives the words to say once
    /// they are saved.
    pub(crate) fn keep_earlier(&self) -> std::io::Result<String> {
        let mut is_large = false;
        if let Some(store) = &self.store {
            for (i, doc) in self.halves().enumerate() {
                if i == 0 || doc.is_unsaved() {
                    let then = doc.changes_since();
                    store.keep(&doc.path, &doc.files(), &then)?;
                    is_large |= doc.path.is_file() && then.iter().any(|t| LARGE.contains(&t.as_str()));
                }
            }
        }
        Ok(match is_large {
            true => "Saved. The board from before is under More, Go back to an earlier version".into(),
            false => "Saved".into(),
        })
    }

    /// How many versions are listed, once all of them were read.
    pub fn earlier_versions(&self) -> Option<usize> {
        let page = self.earlier.as_ref()?;
        page.rows.iter().all(|r| r.seen.is_some()).then_some(page.rows.len())
    }

    pub(crate) fn open_earlier(&mut self) {
        let Some(doc) = &self.doc else { return };
        self.palette = None;
        let mut all = self.store.as_ref().map_or(Vec::new(), |s| s.versions(&doc.path));
        // Saved again without a change: that is what one has already.
        if !doc.is_unsaved() && all.first().is_some_and(Version::is_now) {
            all.remove(0);
        }
        let (send, read) = channel();
        let (path, wake, versions) = (doc.path.clone(), self.wake.clone(), all.clone());
        std::thread::spawn(move || {
            for (i, v) in versions.iter().enumerate() {
                let seen = State::read(&path, v).map(|s| s.seen());
                let seen = seen.unwrap_or_else(|_| Seen {
                    mini: None,
                    facts: "This one cannot be read".to_owned(),
                });
                // Nobody waits for it once the page is closed.
                if send.send((i, seen)).is_err() {
                    return;
                }
                wake();
            }
        });
        let rows = all.into_iter().map(|version| Row { version, seen: None }).collect();
        self.earlier = Some(Earlier { rows, read });
    }

    pub(crate) fn show_earlier(&mut self, window: Area) {
        let Some(page) = &mut self.earlier else { return };
        let is_over = loop {
            match page.read.try_recv() {
                Ok((i, seen)) => page.rows[i].seen = Some(seen),
                Err(e) => break e == TryRecvError::Disconnected,
            }
        };
        for row in page.rows.iter_mut().filter(|r| is_over && r.seen.is_none()) {
            row.seen = Some(Seen { mini: None, facts: "This one cannot be read".to_owned() });
        }
        self.ui.covered = true;
        self.ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        let mut close = std::mem::take(&mut self.ui.input.keys)
            .into_iter()
            .any(|k| matches!(k, Key::Escape | Key::Enter));
        let list = page.rows.len().min(5) as f32 * ROW;
        let (w, h) = (600.0f32.min(window.w - 24.0), (list + 152.0).min(window.h - 16.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        let around = self.ui.sense(id("around the earlier versions"), window);
        close |= around.clicked && !self.ui.hovers(area);
        self.ui.panel(area);
        let mut rest = area.inset(0.0, 20.0);
        let mut head = rest.cut_top(66.0).inset(24.0, 0.0);
        let title = text(theme::TITLE, theme::TEXT).semibold();
        let quiet = text(theme::BODY, theme::QUIET);
        self.ui.text(head.cut_top(26.0), Side::Left, "Earlier versions", title);
        let words = match page.rows.is_empty() {
            true => "None yet. Each time you save, what was there before is kept here.",
            false => "Kept each time you saved. Click one to go back. What you have now is not lost.",
        };
        self.ui.text(head.cut_top(22.0), Side::Left, words, quiet);
        let mut foot = rest.cut_bottom(34.0).inset(24.0, 0.0);
        rest.cut_bottom(12.0);
        let mut pick = None;
        self.ui.scrolled("earlier versions", rest, |ui, at| {
            for (i, row) in page.rows.iter().enumerate() {
                let place = Area::new(at.x, at.y + i as f32 * ROW, at.w, ROW);
                if place.bottom() < rest.y || place.y > rest.bottom() {
                    continue;
                }
                let r = ui.sense(id(("earlier version", i)), place);
                if r.hovered {
                    ui.fill(place, 0.0, theme::HOVER);
                }
                if r.clicked {
                    pick = Some(i);
                }
                let mut inner = place.inset(24.0, 8.0);
                let picture = inner.cut_left(116.0);
                inner.cut_left(16.0);
                inner.cut_top(6.0);
                let name = text(theme::BODY, theme::TEXT).medium();
                ui.text(inner.cut_top(20.0), Side::Left, &row.version.age(), name);
                if let Some(seen) = &row.seen {
                    if let Some(mini) = &seen.mini {
                        mini.draw(ui, picture.inset(1.0, 1.0));
                    }
                    ui.text(inner.cut_top(20.0), Side::Left, &seen.facts, quiet);
                }
                ui.text(inner.cut_top(20.0), Side::Left, &row.version.then(), quiet);
            }
            page.rows.len() as f32 * ROW
        });
        close |= self.ui.main_button("Close", foot.cut_right(90.0));
        if let Some(i) = pick {
            self.go_back_to(i);
        } else if close {
            self.earlier = None;
        }
    }

    /// Goes back to one of the versions that are listed. The files stay as they are until somebody
    /// saves.
    pub fn go_back_to(&mut self, i: usize) {
        let Some(mut page) = self.earlier.take() else { return };
        if i >= page.rows.len() || self.refuses() {
            return;
        }
        let version = page.rows.swap_remove(i).version;
        self.cancel_move();
        self.drop_tool();
        let Some(doc) = &mut self.doc else { return };
        let age = version.age().to_lowercase();
        let done = State::read(&doc.path, &version).and_then(|state| match state {
            State::Board(board) => {
                let old = Board::clone(&doc.board);
                doc.take_board(board.in_place_of(old, LABEL));
                Ok(format!("The board as it was {age}. Undo brings back yours"))
            }
            State::Pages(design, names) => {
                doc.take_pages(design, &names, self.store.as_ref(), LABEL)?;
                Ok(format!("The schematic as it was {age}. Yours is in the same list"))
            }
        });
        match done {
            Ok(words) => {
                self.layouts = Default::default();
                self.behind = true;
                self.after_change();
                self.run(crate::app::Command::Fit);
                self.tell(words, false);
            }
            Err(e) => self.tell(format!("This version cannot be opened: {e}"), true),
        }
    }
}

impl Document {
    /// Goes on with another state of all pages, of which these are to be written. Pages cannot be undone all at
    /// once, so the state of now becomes a version.
    pub(crate) fn take_pages(&mut self, design: Design, names: &[PathBuf], store: Option<&Store>, label: &str) -> Result<(), String> {
        if let Some(store) = store {
            let kept = store.keep_as(&self.path, &self.texts(), SystemTime::now(), &[label.to_owned()]);
            kept.map_err(|e| format!("what you have now could not be kept: {e}"))?;
        }
        let mut new = Document::schematic(self.path.clone(), design);
        new.versions = Versions::unsaved();
        new.versions.page_stamps = new.page_stamps();
        let pages = new.pages.iter().flat_map(|p| &p.design.pages).enumerate();
        new.touched = pages.filter(|(_, p)| names.contains(&p.0)).map(|p| p.0).collect();
        *self = new;
        Ok(())
    }

    /// What its files would say now.
    pub(crate) fn texts(&self) -> Vec<ecad_earlier::Content> {
        let Some(pages) = &self.pages else {
            return vec![(self.path.clone(), self.board.doc.write(Style::Normal).into_bytes())];
        };
        let design = &pages.design;
        let used = design.pages.iter().enumerate().filter(|(i, _)| design.is_used(*i));
        let text = |p: &Page| p.doc.write(Style::Normal).into_bytes();
        used.map(|(_, (path, page))| (path.clone(), text(page))).collect()
    }
}
