//! Which names of parts are printed on the board: a choice for all of them, and one for each part.

use crate::app::{App, Command};
use crate::document::Document;
use crate::input::Key;
use crate::keep::{Said, put_field};
use crate::settings::Setting;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, text};
use ecad_arrange::names::{self, Told, Which, print_names};
use ecad_board::{Board, EditError, Footprint};
use ecad_sexpr::NodeId;
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

const LABEL: &str = "Choose the printed names";

/// The row in the panel of a part.
pub(crate) const ROW: &str = "Printed name";
pub(crate) const CHOICES: [&str; 3] = [AUTOMATIC, "always", "never"];
const AUTOMATIC: &str = "automatic";

/// The choice that stands for the field of a part.
pub(crate) fn choice_of(field: Option<&str>) -> &'static str {
    match field.and_then(names::read) {
        Some(true) => "always",
        Some(false) => "never",
        None => AUTOMATIC,
    }
}

/// The same for people, with what became of it.
pub(crate) fn words(f: &Footprint) -> String {
    let choice = choice_of(f.field(names::FIELD));
    match (choice, names::is_named(f)) {
        (AUTOMATIC, true) => "automatic: printed",
        (AUTOMATIC, false) => "automatic: left out",
        _ => choice,
    }
    .to_owned()
}

/// What a choice for the whole board means.
fn meaning(which: Which) -> &'static str {
    match which {
        Which::Auto => "All names, but where small resistors and capacitors stand too close together, theirs are left out.",
        Which::All => "Every name that has room beside its part.",
        Which::Larger => "Plugs, switches and chips, but no small resistors, capacitors or coils.",
        Which::None => "Only names that you set to “always”. Marks such as pin 1 stay.",
    }
}

type Outcome = Result<(Board, Told), EditError>;

/// The page to choose the names of the whole board.
pub struct Printing {
    which: Which,
    /// The board with these names. It is looked for as soon as somebody chooses.
    from: Option<Receiver<Outcome>>,
    found: Option<Outcome>,
    version: usize,
}

impl Printing {
    fn look(&mut self) {
        match self.from.as_ref().map(|f| f.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => {}
            Some(Ok(found)) => (self.found, self.from) = (Some(found), None),
            Some(Err(TryRecvError::Disconnected)) => {
                (self.found, self.from) = (Some(Err(EditError::Stopped)), None);
            }
        }
    }

    fn says(&self) -> (String, bool) {
        let told = match &self.found {
            None => return ("Looking for places…".to_owned(), false),
            Some(Err(e)) => return (format!("This did not work: {e}"), true),
            Some(Ok((_, told))) => told,
        };
        let mut out = format!("{} printed", told.printed);
        if !told.left_out.is_empty() {
            out += &format!(", {} left out", told.left_out.len());
        }
        if !told.no_room.is_empty() {
            out += &format!(", {} without a free place", told.no_room.len());
        }
        (out, false)
    }
}

/// Whether two versions of a board have the same names at the same places.
fn is_same(a: &Board, b: &Board) -> bool {
    let all = |b: &Board| {
        let texts = b.footprints.iter().flat_map(|f| &f.texts);
        texts.map(|t| (t.node, t.visible, t.layer, t.position, t.size, t.angle.0.to_bits())).collect::<Vec<_>>()
    };
    all(a) == all(b)
}

impl App {
    /// Says for the selected parts whether their names are printed. Gives `false` if that cannot be done.
    pub fn set_printed(&mut self, new: &str) -> bool {
        if self.refuses() {
            return false;
        }
        let new = if new == AUTOMATIC { "" } else { new };
        if self.on_schematic() {
            return self.set_directly(&Setting::Field(names::FIELD.to_owned()), new);
        }
        let all: Vec<(NodeId, String)> = self.picked().into_iter().map(|n| (n, new.to_owned())).collect();
        let nodes: HashSet<NodeId> = all.iter().map(|a| a.0).collect();
        let Some(doc) = self.doc.as_mut().filter(|_| !nodes.is_empty()) else { return false };
        let which = names::wanted(&doc.board);
        let mut told = Told::default();
        let done = doc.change(LABEL, |e| {
            all.iter().try_for_each(|(node, to)| put_field(e, *node, names::FIELD, to))?;
            told = print_names(e, &nodes, which, &|_| true)?;
            Ok(None)
        });
        if let Err(e) = done {
            self.tell(format!("{LABEL} did not work: {e}"), true);
            return false;
        }
        self.tell_schematic(LABEL, &Said::Field(names::FIELD), &all);
        self.after_change();
        self.say_no_room(&told, new == "always");
        true
    }

    fn say_no_room(&mut self, told: &Told, is_printed: bool) {
        let Some(doc) = &self.doc else { return };
        let all = doc.board.footprints.iter().filter(|f| told.no_room.contains(&f.node));
        let all: Vec<&str> = all.map(|f| f.reference()).collect();
        let name = match *all {
            [] => return,
            [one] => format!("the name {one}"),
            _ => format!("{} of these names", all.len()),
        };
        let then = if is_printed { "Drag it to a better one" } else { "Choose “always” to print it anyway" };
        self.tell(format!("There is no free place for {name}. {then}"), true);
    }

    /// Asks which names the board gets.
    pub(crate) fn choose_names(&mut self) {
        if self.refuses() {
            return;
        }
        self.settle();
        self.palette = None;
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else {
            return self.tell("This is for the board. Tab goes there".to_owned(), false);
        };
        let which = names::wanted(&doc.board);
        self.printed = Some(self.try_names(which, doc));
    }

    fn try_names(&self, which: Which, doc: &Document) -> Printing {
        let (send, from) = channel();
        let (board, wake) = (doc.board.clone(), self.wake.clone());
        std::thread::spawn(move || {
            let mut new = Board::clone(&board);
            drop(board);
            let all = new.footprints.iter().map(|f| f.node).collect();
            let told = new.edit(LABEL, |e| print_names(e, &all, which, &|_| true));
            if send.send(told.map(|t| (new, t))).is_ok() {
                wake();
            }
        });
        Printing { which, from: Some(from), found: None, version: doc.versions.now() }
    }

    /// Whether places for the names are still being looked for.
    pub fn is_choosing_names(&self) -> bool {
        self.printed.as_ref().is_some_and(|p| p.from.is_some())
    }

    /// Puts the names on the board that were chosen, and keeps the choice in the project.
    fn take_names(&mut self, page: Printing) {
        let Some(Ok((new, told))) = page.found else { return };
        let Some(doc) = &mut self.doc else { return };
        // The project keeps it only beside a board that is on the disk as it is here.
        let kept = match doc.board.beside.settings.is_none() && doc.board.path.exists() {
            true => names::want(&doc.board.path, page.which),
            false => Ok(()),
        };
        let is_new = !is_same(&doc.board, &new);
        if is_new {
            doc.take_moved(new, LABEL);
        }
        self.after_change();
        match kept {
            Err(e) => self.tell(format!("The project could not keep this choice: {e}"), true),
            Ok(()) if is_new => self.tell(format!("{} names are printed. Ctrl Z takes it back", told.printed), false),
            Ok(()) => self.tell("The names are like that already".to_owned(), false),
        }
    }

    pub(crate) fn show_printed(&mut self, window: Area) {
        let Some(mut page) = self.printed.take() else { return };
        // Something else may have changed the board meanwhile, such as an AI.
        let Some(doc) = self.doc.as_ref().filter(|d| !d.is_schematic()) else { return };
        if doc.versions.now() != page.version {
            page = self.try_names(page.which, doc);
        }
        page.look();
        self.ui.covered = true;
        self.ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        let (mut go, mut close) = (false, false);
        let mods = self.ui.input.mods;
        for key in std::mem::take(&mut self.ui.input.keys) {
            match key {
                Key::Enter if self.ui.focus().is_some() => self.ui.press_focus(),
                Key::Enter => go = true,
                Key::Escape => close = true,
                Key::Tab => self.ui.focus_next(mods.shift),
                _ => {}
            }
        }
        let w = 520.0f32.min(window.w - 24.0);
        let h = 40.0 + 22.0 + 14.0 + 32.0 + 12.0 + 36.0 + 8.0 + 20.0 + 14.0 + 36.0 + 18.0 + 34.0;
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        self.ui.panel(area);
        let mut rest = area.inset(24.0, 20.0);
        let (body, quiet) = (text(theme::BODY, theme::TEXT), text(theme::BODY, theme::QUIET));
        let head = text(theme::TITLE, theme::TEXT).semibold();
        self.ui.text(rest.cut_top(22.0), Side::Left, Command::Names.name(), head);
        rest.cut_top(14.0);
        let choices = [
            ("Automatic".to_owned(), Which::Auto),
            ("All".to_owned(), Which::All),
            ("No small parts".to_owned(), Which::Larger),
            ("None".to_owned(), Which::None),
        ];
        let new = self.one_of("printed names", rest.cut_top(32.0), &choices, page.which);
        rest.cut_top(12.0);
        self.ui.paragraph(rest.cut_top(36.0), meaning(page.which), 18.0, body);
        rest.cut_top(8.0);
        let (says, is_wrong) = page.says();
        let color = if is_wrong { theme::ERROR } else { theme::TEXT };
        self.ui.text(rest.cut_top(20.0), Side::Left, &says, text(theme::BODY, color).semibold());
        let line = rest.cut_top(14.0);
        if page.from.is_some() {
            self.ui.moving_line(Area { y: line.y + 4.0, h: 2.0, ..line }, self.now);
        }
        let more = "The drawing for assembly has all names in any case. For one part alone, select it and choose under “Printed name”.";
        self.ui.paragraph(rest.cut_top(36.0), more, 18.0, quiet);
        rest.cut_top(18.0);
        let mut row = rest.cut_top(34.0);
        let is_ready = matches!(page.found, Some(Ok(_)));
        if is_ready {
            go |= self.ui.main_button("Print these", row.cut_right(120.0));
            row.cut_right(8.0);
        }
        close |= self.ui.side_button("Cancel printed names", row.cut_right(90.0), "Cancel");
        if let Some(which) = new.filter(|n| *n != page.which)
            && let Some(doc) = &self.doc
        {
            page = self.try_names(which, doc);
        } else if go && is_ready {
            return self.take_names(page);
        }
        if !close {
            self.printed = Some(page);
        }
    }
}
