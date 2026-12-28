//! What can stand in for a part, on the page with the parts to buy.

use crate::theme;
use crate::ui::{Area, Side, Ui, text};
use ecad_instead::{Note, Original, Shelf, StandIn, Unknown};
use ecad_library::{Libraries, Symbol};
use ecad_schematic::Design;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const LINE: f32 = 18.0;
/// More than that nobody reads.
const MOST: usize = 40;

/// What is looked for.
#[derive(Clone, PartialEq, Debug)]
pub struct Wanted {
    pub reference: String,
    pub value: String,
    pub package: String,
}

struct Found {
    all: Vec<StandIn>,
    /// What only the data sheets tell.
    compare: &'static str,
}

type News = (Arc<Shelf>, Wanted, Result<Found, String>);

/// The list while the page is open.
#[derive(Default)]
pub struct Stands {
    pub is_open: bool,
    shelf: Option<Arc<Shelf>>,
    of: Option<Wanted>,
    found: Option<Result<Found, String>>,
    news: Option<Receiver<News>>,
}

pub enum Go {
    Take(StandIn),
    Sheet(String),
}

/// In the design if there is one, or else by its name.
fn look(shelf: &Shelf, design: Option<&Design>, of: &Wanted) -> Result<Found, Unknown> {
    let original: Original = match design {
        Some(design) => shelf.original_of(design, &of.reference)?,
        None => shelf.original(&of.value)?.in_package(&of.package),
    };
    let mut all = shelf.find(&original)?;
    all.truncate(MOST);
    Ok(Found { all, compare: original.to_compare() })
}

/// As a person reads it who sees nothing but this.
fn says(why: Unknown) -> String {
    match why {
        Unknown::Plain => "Any part with the same value and size will do, if it bears the voltage and power.",
        Unknown::Missing => "The libraries don’t know this part, so nothing can be compared.",
        Unknown::NoWords => "No library says what this part does, so nothing can be compared.",
        Unknown::NoFigure => "No library says its voltage or size, so nothing can be compared.",
        Unknown::NoPackage => "Give this part a footprint first. Only parts of the same size fit.",
    }
    .to_owned()
}

impl Stands {
    /// Starts to look, if this was not looked for yet.
    pub fn want(
        &mut self,
        of: Wanted,
        design: Option<&Design>,
        libraries: impl FnOnce() -> Libraries + Send + 'static,
        run: impl FnOnce(Box<dyn FnOnce() + Send>),
        wake: impl Fn() + Send + 'static,
    ) {
        if self.of.as_ref() == Some(&of) || self.news.is_some() {
            return;
        }
        let (send, news) = channel();
        (self.news, self.found, self.of) = (Some(news), None, Some(of.clone()));
        let (design, shelf) = (design.cloned(), self.shelf.clone());
        run(Box::new(move || {
            let shelf = shelf.unwrap_or_else(|| Arc::new(Shelf::new(libraries())));
            let found = look(&shelf, design.as_ref(), &of).map_err(says);
            if send.send((shelf, of, found)).is_ok() {
                wake();
            }
        }));
    }

    pub fn hear(&mut self) {
        let Some(news) = &self.news else { return };
        match news.try_recv() {
            Ok((shelf, of, found)) => {
                (self.shelf, self.of, self.found, self.news) = (Some(shelf), Some(of), Some(found), None);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.news = None;
                self.found = Some(Err("The search stopped. Try it with another part.".to_owned()));
            }
        }
    }

    pub fn is_looking(&self) -> bool {
        self.news.is_some()
    }

    /// The symbol of a stand-in.
    pub fn symbol(&self, new: &StandIn) -> Result<Symbol, String> {
        let shelf = self.shelf.as_ref().ok_or("the libraries are not read yet")?;
        shelf.symbol(&new.id).map_err(|e| e.to_string())
    }

    /// The names that are listed, with whether nothing speaks against them.
    pub fn names(&self) -> Vec<(String, bool)> {
        let all = self.found.iter().flatten().flat_map(|f| &f.all);
        all.map(|s| (s.name.clone(), s.is_good())).collect()
    }

    pub fn show(&self, ui: &mut Ui, mut area: Area, of: &Wanted, can_change: bool) -> Option<Go> {
        let body = text(theme::BODY, theme::TEXT);
        let quiet = text(theme::SMALL, theme::QUIET);
        let found = match &self.found {
            Some(found) if self.of.as_ref() == Some(of) => found,
            _ => {
                ui.text(area.cut_top(LINE), Side::Left, "Looking through the libraries…", quiet);
                return None;
            }
        };
        let found = match found {
            Err(why) => {
                ui.paragraph(area, why, LINE, quiet);
                return None;
            }
            Ok(found) if found.all.is_empty() => {
                let words = "The libraries have no other part with the same pins, size and function.";
                ui.paragraph(area, words, LINE, quiet);
                return None;
            }
            Ok(found) => found,
        };
        let words = format!("Compare in the data sheets: {}.", found.compare);
        let h = ui.paragraph(area, &words, LINE, quiet);
        area.cut_top(h + 4.0);
        let mut go = None;
        ui.scrolled("stand-ins", area, |ui, at| {
            let mut rest = Area { h: 1e6, w: at.w - 8.0, ..at };
            for (i, new) in found.all.iter().enumerate() {
                let notes = 16.0 * new.notes.len() as f32;
                let mut row = rest.cut_top(theme::ROW + 4.0 + notes);
                for note in new.notes.iter().rev() {
                    let color = if matches!(note, Note::Less(_)) { theme::WARNING } else { theme::QUIET };
                    let low = row.cut_bottom(16.0);
                    ui.text(low.inset(16.0, 0.0), Side::Left, note.text(), text(theme::SMALL, color));
                }
                let mut row = row.inset(6.0, 1.0);
                if can_change && ui.button(&format!("take part {i}"), row.cut_right(48.0), "Take", false) {
                    go = Some(Go::Take(new.clone()));
                }
                if new.datasheet.starts_with("http")
                    && ui.button(&format!("sheet of part {i}"), row.cut_right(84.0), "Data sheet", false)
                {
                    go = Some(Go::Sheet(new.datasheet.clone()));
                }
                row.cut_right(8.0);
                let used = ui.text(row, Side::Left, &new.name, body.medium());
                row.cut_left(used + 10.0);
                if row.w > 40.0 {
                    ui.text(row, Side::Left, &new.description, quiet);
                }
            }
            rest.y - at.y
        });
        go
    }
}
