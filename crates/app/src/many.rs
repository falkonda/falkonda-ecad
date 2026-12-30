//! Several boards on one sheet: chooses how they lie and what holds them, shows it, says why, and writes the files.

use crate::app::{App, Request};
use crate::input::Key;
use crate::mini::Mini;
use crate::parts::{FAULT, answered};
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, text};
use ecad_board::Board;
use ecad_panel::{Cut, Panel, Wish, panel};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};

/// The folder for the files, next to the board. It is not that of the single board, so that nobody sends both.
const FOLDER: &str = "fabrication-panel";
/// So many strokes show the parts of dozens of boards.
const STROKES: usize = 60_000;
const ROW: f32 = 30.0;
const STEP: f32 = 18.0;
/// The column with the choices.
const CHOICES: f32 = 340.0;

/// A sheet that was worked out, and its drawing.
struct Found {
    panel: Panel,
    mini: Option<Mini>,
    /// What does not look finished about the board itself.
    open: Vec<String>,
}

type Answer = Result<Box<Found>, String>;

/// The page.
pub struct Many {
    wish: Wish,
    /// The board it is about. A changed one has to be laid out again.
    of: Weak<Board>,
    found: Option<Answer>,
    looking: Option<Receiver<Answer>>,
    writing: Option<Receiver<Result<(), String>>>,
    folder: PathBuf,
    written: bool,
}

impl App {
    pub(crate) fn open_many(&mut self) {
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else { return };
        let folder = doc.path.parent().map_or(PathBuf::new(), |p| p.join(FOLDER));
        self.palette = None;
        self.many = Some(Many {
            wish: Wish::default(),
            of: Weak::new(),
            found: None,
            looking: None,
            writing: None,
            folder,
            written: false,
        });
    }

    /// The sheet that the page shows, or why there is none.
    pub fn sheet_of_many(&self) -> Option<Result<&Panel, &str>> {
        let many = self.many.as_ref().filter(|m| m.looking.is_none())?;
        many.found.as_ref().map(|f| f.as_ref().map(|f| &f.panel).map_err(String::as_str))
    }

    /// Whether its files are on the disk.
    pub fn has_written_many(&self) -> bool {
        self.many.as_ref().is_some_and(|m| m.written)
    }

    /// Lays the boards out in the background, once the copper is as it will be.
    fn lay_many(&self, many: &mut Many) {
        let Some(doc) = self.doc.as_ref().filter(|d| !d.filling.is_busy()) else { return };
        let (send, looking) = channel();
        let (wake, board, wish, old) = (self.wake.clone(), doc.board.clone(), many.wish, doc.filling.is_old());
        many.of = Arc::downgrade(&board);
        self.compute.pool.spawn(move || {
            let lay = || {
                let mut settled = (*board).clone();
                ecad_connect::settle_nets(&mut settled);
                let (panel, open) = rayon::join(|| panel(&settled, &wish), || ecad_finish::doubts(&board, old));
                let panel = panel?;
                let mini = Mini::detailed(&panel.board, STROKES);
                Ok(Box::new(Found { panel, mini, open: open.into_iter().map(|d| d.text).collect() }))
            };
            let found = lay();
            if send.send(found).is_ok() {
                wake();
            }
        });
        many.looking = Some(looking);
    }

    fn write_many(&self, many: &mut Many) {
        let (Some(doc), Some(Ok(found))) = (&self.doc, &many.found) else { return };
        let name = doc.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let (board, panel, folder) = (doc.board.clone(), found.panel.clone(), many.folder.clone());
        let (send, writing) = channel();
        let wake = self.wake.clone();
        self.compute.pool.spawn(move || {
            let write = || {
                std::fs::create_dir_all(&folder)?;
                let files = ecad_finish::panel_files(&board, &panel, &name);
                files.iter().try_for_each(|f| std::fs::write(folder.join(&f.name), &f.bytes))
            };
            if send.send(write().map_err(|e: std::io::Error| crate::unread::unwritten(&e))).is_ok() {
                wake();
            }
        });
        many.writing = Some(writing);
    }

    pub(crate) fn show_many(&mut self, window: Area) {
        let Some(mut many) = self.many.take() else { return };
        let is_now = self.doc.as_ref().is_some_and(|d| Weak::ptr_eq(&many.of, &Arc::downgrade(&d.board)));
        if many.looking.is_none() && (many.found.is_none() || !is_now) {
            self.lay_many(&mut many);
        }
        match many.looking.as_ref().map(Receiver::try_recv) {
            Some(Ok(found)) => (many.found, many.looking) = (Some(found), None),
            Some(Err(TryRecvError::Disconnected)) => {
                return self.tell("The panel could not be made".to_owned(), true);
            }
            _ => {}
        }
        if let Some(done) = many.writing.as_ref().and_then(answered) {
            many.writing = None;
            let done = done.unwrap_or_else(|| Err(FAULT.to_owned()));
            if let Err(e) = done {
                return self.tell(format!("The files could not be written: {e}"), true);
            }
            many.written = true;
        }
        self.ui.covered = true;
        self.ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        let (mut go, mut close) = (false, false);
        for key in std::mem::take(&mut self.ui.input.keys) {
            match key {
                Key::Enter => go = true,
                Key::Escape => close = true,
                _ => {}
            }
        }
        let (w, h) = (980.0f32.min(window.w - 24.0), 620.0f32.min(window.h - 16.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        self.ui.panel(area);
        let mut rest = area.inset(24.0, 18.0);
        let head = text(theme::TITLE, theme::TEXT).semibold();
        let quiet = text(theme::BODY, theme::QUIET);
        self.ui.text(rest.cut_top(22.0), Side::Left, "Several boards on one sheet", head);
        let words = "The factory makes them together. You break them apart, or the factory does";
        self.ui.text(rest.cut_top(22.0), Side::Left, words, quiet);
        rest.cut_top(12.0);
        let mut foot = rest.cut_bottom(34.0);
        rest.cut_bottom(14.0);

        let mut side = rest.cut_right(CHOICES.min(rest.w * 0.55));
        rest.cut_right(24.0);
        self.ui.frame(rest, theme::SMALL_RADIUS, theme::GROUND, theme::PANEL_EDGE);
        let found = many.found.as_ref().and_then(|f| f.as_ref().ok());
        if let Some(found) = found {
            draw(&mut self.ui, rest.inset(16.0, 16.0), found);
        } else if many.found.is_none() {
            self.ui.text(rest, Side::Center, "Laying out the boards…", quiet);
        }

        let wish = choices(&mut self.ui, &mut side, many.wish, found.map(|f| &f.panel));
        side.cut_top(8.0);
        let mut says: Vec<(String, bool)> = Vec::new();
        match &many.found {
            Some(Ok(found)) => {
                if let Some(first) = found.open.first() {
                    let more = match found.open.len() {
                        1 => String::new(),
                        n => format!(", and {} more", n - 1),
                    };
                    says.push((format!("The board itself is not finished: {first}{more}"), true));
                }
                // Its size stands below the drawing already.
                let is_careful = |s: &String| s.starts_with("Careful");
                says.extend(found.panel.says.iter().skip(1).map(|s| (s.clone(), is_careful(s))));
            }
            Some(Err(why)) => says.push((why.clone(), true)),
            None => {}
        }
        self.ui.scrolled("many says", side, |ui, mut inside| {
            let top = inside.y;
            for (words, is_warning) in &says {
                let lines = ui.wrapped(words, inside.w - 18.0 - 10.0, 8, text(theme::BODY, theme::TEXT));
                let mut row = inside.cut_top(lines.len() as f32 * STEP + 8.0);
                let dot = row.cut_left(18.0);
                let color = if *is_warning { theme::WARNING } else { theme::CONTROL };
                ui.fill(Area::new(dot.x + 1.0, dot.y + 6.0, 6.0, 6.0), 3.0, color);
                for line in lines {
                    ui.text(row.cut_top(STEP), Side::Left, &line, text(theme::BODY, theme::TEXT));
                }
            }
            inside.y - top
        });

        if many.written {
            close |= self.ui.main_button("Done", foot.cut_right(90.0)) || go;
            foot.cut_right(8.0);
            if self.ui.side_button("Show the folder", foot.cut_right(120.0), "Show the folder") {
                self.requests.push(Request::Show(many.folder.clone()));
            }
        } else {
            if found.is_some() && many.looking.is_none() && many.writing.is_none() {
                let is_open = found.is_some_and(|f| !f.open.is_empty());
                let label = if is_open { "Make them anyway" } else { "Make the files" };
                go = self.ui.main_button(label, foot.cut_right(160.0)) || go && !is_open;
                foot.cut_right(8.0);
                if go {
                    self.write_many(&mut many);
                }
            }
            close |= self.ui.side_button("Cancel", foot.cut_right(90.0), "Cancel");
        }
        let words = match (many.writing.is_some(), many.written) {
            (true, _) => "Writing the files…".to_owned(),
            (_, true) => format!("They are in the folder “{FOLDER}” next to the board"),
            _ => format!("They go to the folder “{FOLDER}” next to the board"),
        };
        self.ui.text(foot, Side::Left, &words, text(theme::SMALL, theme::QUIET));

        if wish != many.wish {
            (many.wish, many.written, many.writing) = (wish, false, None);
            // What was being laid out is of no use any more.
            many.looking = None;
            self.lay_many(&mut many);
        }
        if !close {
            self.many = Some(many);
        }
    }
}

/// The sheet with its grooves.
fn draw(ui: &mut Ui, mut area: Area, found: &Found) {
    let plan = &found.panel.plan;
    let size = plan.size();
    let words = found.panel.says.first().map_or("", String::as_str);
    ui.text(area.cut_bottom(20.0), Side::Center, words, text(theme::SMALL, theme::QUIET));
    area.cut_bottom(6.0);
    let Some(mini) = &found.mini else { return };
    mini.draw(ui, area);
    // The drawing lies in the middle and fills one way.
    let [w, h] = [size.x, size.y].map(|v| v as f32);
    let k = (area.w / w).min(area.h / h);
    let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
    let middle = [plan.bounds.min.x as f32 + w / 2.0, plan.bounds.min.y as f32 + h / 2.0];
    let at = |p: ecad_geom::Pt| [x + (p.x as f32 - middle[0]) * k, y + (p.y as f32 - middle[1]) * k];
    for [a, b] in &plan.scores {
        ui.line(at(*a), at(*b), 1.5, theme::TEXT);
    }
}

/// What a person can choose, and what was chosen for them where they left it open.
fn choices(ui: &mut Ui, side: &mut Area, wish: Wish, now: Option<&Panel>) -> Wish {
    let mut new = wish;
    let body = text(theme::BODY, theme::TEXT);
    let quiet = text(theme::BODY, theme::QUIET);
    let plan = now.map(|n| &n.plan);
    for (name, is_down) in [("Beside each other", false), ("Below each other", true)] {
        let mut row = side.cut_top(ROW);
        let here = plan.map(|p| if is_down { p.down } else { p.across });
        let asked = if is_down { wish.down } else { wish.across };
        let count = asked.or(here).unwrap_or(1);
        let mut set = |n: usize| {
            // The other one stays as it is seen, or it would jump while one counts.
            let other = plan.map(|p| if is_down { p.across } else { p.down });
            let (a, b) = if is_down { (&mut new.down, &mut new.across) } else { (&mut new.across, &mut new.down) };
            (*a, *b) = (Some(n), b.or(other));
        };
        if ui.side_button(&format!("more {name}"), row.cut_right(ROW).inset(2.0, 2.0), "+") {
            set(count + 1);
        }
        let place = row.cut_right(44.0);
        ui.text(place, Side::Center, &count.to_string(), body.semibold());
        if ui.side_button(&format!("fewer {name}"), row.cut_right(ROW).inset(2.0, 2.0), "−") && count > 1 {
            set(count - 1);
        }
        ui.text(row, Side::Left, name, body);
    }
    side.cut_top(6.0);
    ui.text(side.cut_top(22.0), Side::Left, "What holds them", quiet);
    let cuts = [("Best".to_owned(), None), ("Grooves".to_owned(), Some(Cut::Score)), ("Bridges".to_owned(), Some(Cut::Tabs))];
    if let Some(cut) = ui.one_of("cut", side.cut_top(32.0), &cuts, wish.cut) {
        new.cut = cut;
    }
    side.cut_top(8.0);
    let rails = wish.rails.unwrap_or(true);
    if ui.check("rails", side.cut_top(24.0), "Strips for the machine that puts parts on", rails) {
        new.rails = Some(!rails);
    }
    let is_own = wish != Wish::default();
    let place = side.cut_top(28.0);
    if is_own && ui.side_button("best many", Area { w: 160.0, h: 26.0, ..place }, "Choose the best again") {
        new = Wish::default();
    }
    new
}

