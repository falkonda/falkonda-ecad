//! All parts of the schematic as a table. One types in it as in a spreadsheet, and every sheet follows.

use crate::app::{App, Request};
use crate::input::{Button, Key};
use crate::line::Line;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, id, text};
use ecad_table::{Change, FITTED, Table, apply, check, fits, groups, read_csv, short, split, table, without_number, write_csv};
use std::path::{Path, PathBuf};

const NAMES: f32 = 132.0;
const GAP: f32 = 8.0;
const LIST: &str = "table of parts";

/// Where something is typed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    Cell,
    Filter,
    /// The name of a new column.
    Column,
}

/// A line as it is seen: the names of its parts, and its cells.
pub type Seen<'a> = (&'a [String], &'a [Option<String>]);

/// The page.
pub(crate) struct Parts {
    together: bool,
    /// Lines stay where they are while one changes them.
    groups: Vec<Vec<String>>,
    table: Table,
    /// The state of the schematic that the table shows.
    version: usize,
    /// Columns that nobody has filled in yet.
    own: Vec<String>,
    filter: Line,
    sort: Option<(usize, bool)>,
    /// The lines that are shown, in order.
    shown: Vec<usize>,
    /// The cell that was clicked, and how far others are chosen with it. A line and a column.
    at: [usize; 2],
    to: [usize; 2],
    drags: bool,
    /// The first column that is seen.
    first: usize,
    typing: Option<(Place, Line)>,
    /// Where that is on the screen.
    room: Area,
    /// How many changes were made here, and can be taken back.
    steps: usize,
    without: usize,
    words: String,
    is_bad: bool,
}

enum Pressed {
    Close,
    Together,
    New,
    Save,
    Open,
}

impl Parts {
    pub fn line(&mut self) -> Option<&mut Line> {
        self.typing.as_mut().map(|t| if t.0 == Place::Filter { &mut self.filter } else { &mut t.1 })
    }

    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    fn is_at(&self, place: Place) -> bool {
        self.typing.as_ref().is_some_and(|t| t.0 == place)
    }

    fn columns(&self) -> usize {
        self.table.columns.len()
    }

    fn cell(&self, line: usize, column: usize) -> Option<&str> {
        self.table.rows[self.shown[line]].cells[column].as_deref()
    }

    /// Which lines are shown, and in which order.
    fn arrange(&mut self) {
        let wanted = self.filter.text().to_lowercase();
        let words: Vec<&str> = wanted.split_whitespace().collect();
        let fits = |row: &ecad_table::Row| {
            let has = |w: &&str| {
                let of = row.names.iter().map(String::as_str).chain(row.cells.iter().flatten().map(String::as_str));
                of.into_iter().any(|t| t.to_lowercase().contains(*w))
            };
            words.iter().all(has)
        };
        let rows = &self.table.rows;
        self.shown = (0..rows.len()).filter(|&i| fits(&rows[i])).collect();
        if let Some((column, down)) = self.sort {
            let text = |i: usize| match column {
                0 => rows[i].names[0].as_str(),
                c => rows[i].cells.get(c - 1).and_then(|c| c.as_deref()).unwrap_or_default(),
            };
            self.shown.sort_by(|&a, &b| ecad_schematic::natural_order(text(a), text(b)));
            if down {
                self.shown.reverse();
            }
        }
        self.stay_inside();
    }

    fn stay_inside(&mut self) {
        let last = [self.shown.len().saturating_sub(1), self.columns().saturating_sub(1)];
        for at in [&mut self.at, &mut self.to] {
            *at = [at[0].min(last[0]), at[1].min(last[1])];
        }
        self.first = self.first.min(last[1]);
    }

    /// The chosen lines and columns.
    fn block(&self) -> [std::ops::RangeInclusive<usize>; 2] {
        [0, 1].map(|i| self.at[i].min(self.to[i])..=self.at[i].max(self.to[i]))
    }

    fn go(&mut self, by: [isize; 2], keep: bool) {
        let from = if keep { self.to } else { self.at };
        self.to = [0, 1].map(|i| from[i].saturating_add_signed(by[i]));
        if !keep {
            self.at = self.to;
        }
        self.stay_inside();
        self.first = self.first.min(self.to[1]);
    }

    /// Texts for the chosen cells. Several go where they were copied from, seen from the first one.
    fn put(&self, texts: &[Vec<String>]) -> Vec<Change> {
        let [lines, columns] = self.block();
        let mut out = Vec::new();
        let mut one = |line: usize, column: usize, text: &str| {
            let (Some(&row), Some(name)) = (self.shown.get(line), self.table.columns.get(column)) else { return };
            let names = self.table.rows[row].names.clone();
            out.push(Change { names, column: name.clone(), text: text.trim().to_owned() });
        };
        match texts {
            [only] if only.len() == 1 => {
                lines.for_each(|l| columns.clone().for_each(|c| one(l, c, &only[0])));
            }
            _ => {
                for (l, row) in texts.iter().enumerate() {
                    row.iter().enumerate().for_each(|(c, t)| one(lines.start() + l, columns.start() + c, t));
                }
            }
        }
        out
    }

    fn copied(&self) -> String {
        let [lines, columns] = self.block();
        let quoted = |t: &str| {
            if t.contains(['\t', '\n', '"']) { format!("\"{}\"", t.replace('"', "\"\"")) } else { t.to_owned() }
        };
        let row = |l| columns.clone().map(|c| quoted(self.cell(l, c).unwrap_or_default())).collect::<Vec<_>>().join("\t");
        lines.map(row).collect::<Vec<_>>().join("\n")
    }

    fn begin(&mut self, typed: Option<&str>) {
        let now = self.cell(self.at[0], self.at[1]).unwrap_or_default().to_owned();
        let mut line = Line::new(typed.map_or(now, str::to_owned));
        line.put(usize::MAX, false);
        self.typing = Some((Place::Cell, line));
    }

    fn is_fitted(&self, column: usize) -> bool {
        self.table.columns.get(column).is_some_and(|c| c == FITTED)
    }

    /// Whether all chosen cells of this kind say yes, and so turn to no.
    fn turned(&self) -> Vec<Change> {
        let on = self.cell(self.at[0], self.at[1]) == Some("yes");
        self.put(&[vec![if on { "no" } else { "yes" }.to_owned()]])
    }

    fn tell(&mut self, words: String, is_bad: bool) {
        (self.words, self.is_bad) = (words, is_bad);
    }

    fn width(&self, column: usize) -> f32 {
        let name = &self.table.columns[column];
        if name == FITTED {
            return 76.0;
        }
        let long = |t: &str| shown(name, t).chars().count();
        let cells = self.table.rows.iter().filter_map(|r| r.cells[column].as_deref()).map(long);
        (cells.max().unwrap_or(0).max(name.chars().count()) as f32 * 7.2 + 26.0).clamp(84.0, 230.0)
    }
}

/// A footprint without its library, which is seen when one types there.
fn shown<'a>(column: &str, text: &'a str) -> &'a str {
    let text = if column == "Footprint" { text.rsplit(':').next().unwrap_or(text) } else { text };
    text.lines().next().unwrap_or_default()
}

fn count(n: usize) -> String {
    if n == 1 { "1 part".to_owned() } else { format!("{n} parts") }
}

impl App {
    pub(crate) fn open_table(&mut self) {
        self.settle();
        self.cancel_move();
        if !self.halves().any(|d| d.pages.is_some()) {
            return self.tell("The table is for a schematic. This board has none".to_owned(), true);
        }
        if !self.on_schematic() {
            self.switch();
        }
        (self.palette, self.chooser) = (None, None);
        self.table = Some(Parts {
            together: true,
            groups: Vec::new(),
            table: Table { columns: Vec::new(), rows: Vec::new() },
            version: usize::MAX,
            own: Vec::new(),
            filter: Line::default(),
            sort: None,
            shown: Vec::new(),
            at: [0, 0],
            to: [0, 0],
            drags: false,
            first: 0,
            typing: None,
            room: Area::default(),
            steps: 0,
            without: 0,
            words: String::new(),
            is_bad: false,
        });
        self.read_table();
    }

    /// The table as it is seen: the names of the parts and their texts, line by line.
    pub fn part_table(&self) -> Option<Vec<Seen<'_>>> {
        let t = self.table.as_ref()?;
        Some(t.shown.iter().map(|&i| &t.table.rows[i]).map(|r| (r.names.as_slice(), r.cells.as_slice())).collect())
    }

    fn read_table(&mut self) {
        let Some(mut t) = self.table.take() else { return };
        let Some(doc) = self.doc.as_ref().filter(|d| d.pages.is_some()) else { return };
        let now = doc.versions.now();
        if now != t.version
            && let Some(pages) = &doc.pages
        {
            let design = &pages.design;
            // Lines only change their place when there are other parts than before.
            let sorted = |g: &[Vec<String>]| {
                let mut all: Vec<String> = g.iter().flatten().cloned().collect();
                all.sort();
                all
            };
            let new = groups(design, t.together);
            if sorted(&new) != sorted(&t.groups) {
                t.groups = new;
            }
            t.without = without_number(design);
            t.table = table(design, &t.groups);
            t.own.retain(|c| !t.table.columns.contains(c));
            for name in &t.own {
                t.table.columns.push(name.clone());
                t.table.rows.iter_mut().for_each(|r| r.cells.push(Some(String::new())));
            }
            t.version = now;
            t.arrange();
        }
        self.table = Some(t);
    }

    /// Makes these changes on all sheets.
    fn change_in_table(&mut self, changes: &[Change], from: &str) {
        let Some(mut t) = self.table.take() else { return };
        let words = self.changed_in_table(&mut t, changes, from);
        match words {
            Ok(words) => t.tell(words, false),
            Err(why) => t.tell(why, true),
        }
        self.table = Some(t);
        self.read_table();
    }

    fn changed_in_table(&mut self, t: &mut Parts, changes: &[Change], from: &str) -> Result<String, String> {
        if self.looks_only() {
            return Err("This design is only open to look at".to_owned());
        }
        changes.iter().try_for_each(|c| fits(&c.column, &c.text))?;
        let doc = self.doc.as_mut().ok_or("The schematic was closed meanwhile")?;
        let pages = doc.pages.as_ref().ok_or("The schematic was closed meanwhile")?;
        let checked = check(&pages.design, changes);
        if !checked.clash.is_empty() {
            let names = short(&checked.clash);
            return Err(format!("Nothing was changed. {names}: asked for two different texts, or the same part on a sheet that is used several times"));
        }
        let unknown = match checked.unknown.as_slice() {
            [] => String::new(),
            all => format!(". Not in this schematic: {}", short(all)),
        };
        if checked.changes.is_empty() {
            return Ok(if from.is_empty() { String::new() } else { format!("{from} says what is here already{unknown}") });
        }
        let mut names: Vec<&String> = checked.changes.iter().flat_map(|c| &c.names).collect();
        names.sort();
        names.dedup();
        let mut words = format!("Changed {}{unknown}. Ctrl Z takes it back", count(names.len()));
        let mut design = pages.design.clone();
        let changed = apply(&mut design, &checked.changes).map_err(|e| format!("This did not work: {e}"))?;
        doc.take_design(design, &changed);
        t.steps += 1;
        self.behind = true;
        self.after_change();
        if let Some(new) = checked.changes.iter().find(|c| c.column == "Footprint" && !c.text.is_empty() && !c.text.contains(':')) {
            words = format!("{words}. “{}” has no library in front, as in Resistor_SMD:R_0402_1005Metric", new.text);
        }
        Ok(words)
    }

    /// Writes the table for a spreadsheet.
    pub(crate) fn save_table(&mut self, mut file: PathBuf) {
        let Some(t) = &mut self.table else { return };
        if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
            file.as_mut_os_string().push(".csv");
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match std::fs::write(&file, write_csv(&t.table)) {
            Ok(()) => t.tell(format!("{name} is written. Change it in a spreadsheet, then open it here"), false),
            Err(e) => t.tell(format!("{name} could not be written: {e}"), true),
        }
    }

    /// Takes over a table from a spreadsheet, if the table is open.
    pub(crate) fn take_table(&mut self, file: &Path) -> bool {
        if self.table.is_none() {
            return false;
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let words = std::fs::read(file).map_err(|e| e.to_string());
        match words.and_then(|b| read_csv(&String::from_utf8_lossy(&b))) {
            Ok(changes) => self.change_in_table(&changes, &name),
            Err(why) => {
                if let Some(t) = &mut self.table {
                    t.tell(format!("{name} cannot be used: {why}"), true);
                }
            }
        }
        true
    }

    /// Takes over what is typed.
    fn settle_table(&mut self) {
        let Some(t) = &mut self.table else { return };
        let Some((place, line)) = t.typing.take() else { return };
        let words = line.text().trim().to_owned();
        match place {
            Place::Filter => {}
            Place::Cell => {
                let is_same = t.at == t.to && t.cell(t.at[0], t.at[1]) == Some(words.as_str());
                let changes = if is_same { Vec::new() } else { t.put(&[vec![words]]) };
                if !changes.is_empty() {
                    self.change_in_table(&changes, "");
                }
            }
            Place::Column if words.is_empty() => {}
            Place::Column if t.table.columns.contains(&words) || words == "Reference" || words == "Parts" => {
                t.tell(format!("There is a column {words} already"), true);
            }
            Place::Column => {
                t.own.push(words.clone());
                t.version = usize::MAX;
                self.read_table();
                if let Some(t) = &mut self.table {
                    let last = t.columns() - 1;
                    (t.at, t.to) = ([0, last], [0, last]);
                    t.tell(format!("{words} is kept once a part has something there"), false);
                }
            }
        }
    }

    fn hear_table(&mut self) -> bool {
        let mods = self.ui.input.mods;
        let typed = std::mem::take(&mut self.ui.input.text);
        let mut moved = false;
        let can_change = !self.looks_only();
        for key in std::mem::take(&mut self.ui.input.keys) {
            let Some(t) = &mut self.table else { return false };
            let step: Option<[isize; 2]> = match key {
                Key::Up => Some([-1, 0]),
                Key::Down => Some([1, 0]),
                Key::Left => Some([0, -1]),
                Key::Right => Some([0, 1]),
                _ => None,
            };
            if let Some((place, _)) = t.typing {
                match key {
                    Key::Escape => {
                        t.typing = None;
                        if place == Place::Filter {
                            t.filter = Line::default();
                            t.arrange();
                        }
                    }
                    Key::Enter | Key::Tab => {
                        self.settle_table();
                        if let Some(t) = self.table.as_mut().filter(|_| place == Place::Cell) {
                            let by = if key == Key::Tab { [0, if mods.shift { -1 } else { 1 }] } else { [1, 0] };
                            t.go(by, false);
                            moved = true;
                        }
                    }
                    key => {
                        if let Some(line) = t.line() {
                            line.key(key, mods);
                        }
                        if place == Place::Filter {
                            t.arrange();
                        }
                    }
                }
                continue;
            }
            match key {
                Key::Escape => {
                    self.table = None;
                    return false;
                }
                _ if step.is_some() => {
                    t.go(step.unwrap_or_default(), mods.shift);
                    moved = true;
                }
                Key::Tab => {
                    t.go([0, if mods.shift { -1 } else { 1 }], false);
                    moved = true;
                }
                Key::Letter('f') if mods.command => {
                    let words = t.filter.text().to_owned();
                    t.filter = Line::new(words);
                    t.typing = Some((Place::Filter, Line::default()));
                }
                Key::Letter('a') if mods.command => {
                    t.at = [0, t.at[1]];
                    t.to = [t.shown.len().saturating_sub(1), t.at[1]];
                }
                Key::Letter('z') if mods.command && !mods.shift => {
                    if t.steps > 0 {
                        t.steps -= 1;
                        self.undo_or_redo(true);
                        self.read_table();
                        if let Some(t) = &mut self.table {
                            t.tell("The last change is taken back".to_owned(), false);
                        }
                    }
                }
                Key::Letter('c') if mods.command && !t.shown.is_empty() => {
                    let words = t.copied();
                    self.requests.push(Request::Copy(words));
                }
                Key::Letter('v') if mods.command && can_change => self.requests.push(Request::Paste),
                _ if t.shown.is_empty() || !can_change => {}
                Key::Enter | Key::Space if t.is_fitted(t.at[1]) => {
                    let changes = t.turned();
                    self.change_in_table(&changes, "");
                }
                Key::Enter => t.begin(None),
                Key::Delete | Key::Backspace => {
                    let changes = t.put(&[vec![String::new()]]);
                    self.change_in_table(&changes, "");
                }
                _ => {}
            }
        }
        if !typed.is_empty()
            && let Some(t) = &mut self.table
        {
            let fitted = t.is_fitted(t.at[1]);
            match t.typing.as_ref().map(|t| t.0) {
                Some(place) => {
                    if let Some(line) = t.line() {
                        line.insert(&typed);
                    }
                    if place == Place::Filter {
                        t.arrange();
                    }
                }
                // Space was a key already.
                None if t.shown.is_empty() || !can_change || typed.trim().is_empty() || fitted => {}
                None => t.begin(Some(&typed)),
            }
        }
        moved
    }

    /// Puts what comes from the clipboard into the cells.
    pub(crate) fn paste_in_table(&mut self, words: &str) -> bool {
        let Some(t) = self.table.as_ref().filter(|t| t.typing.is_none()) else { return false };
        let texts = split(words, '\t');
        if !t.shown.is_empty() && !texts.is_empty() {
            let changes = t.put(&texts);
            self.change_in_table(&changes, "The clipboard");
        }
        true
    }

    pub(crate) fn show_table(&mut self, window: Area) {
        if self.table.is_none() {
            return;
        }
        self.read_table();
        let moved = self.hear_table();
        // A click elsewhere is an answer, too.
        if self.ui.input.pressed.is_some()
            && self.table.as_ref().is_some_and(|t| t.typing.is_some())
            && !self.table.as_ref().is_some_and(|t| self.ui.hovers(t.room))
        {
            self.settle_table();
        }
        let Some(mut t) = self.table.take() else { return };
        let can_change = !self.looks_only();
        let ui = &mut self.ui;
        ui.covered = true;
        ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        let (w, h) = (1180.0f32.min(window.w - 24.0), 760.0f32.min(window.h - 16.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        ui.panel(area);
        let mut rest = area.inset(24.0, 18.0);
        let body = text(theme::BODY, theme::TEXT);
        let quiet = text(theme::BODY, theme::QUIET);
        let small = text(theme::SMALL, theme::QUIET);
        let mut pressed = None;

        ui.text(rest.cut_top(22.0), Side::Left, "All parts", text(theme::TITLE, theme::TEXT).semibold());
        rest.cut_top(8.0);
        let mut row = rest.cut_top(theme::BUTTON);
        let field = row.cut_left(240.0f32.min(row.w * 0.4));
        let mut starts = None;
        let filters = t.is_at(Place::Filter);
        if a_field(ui, "table filter", field, &mut t.filter, filters, "Filter, such as 0402 100n") {
            starts = Some(Place::Filter);
        }
        if filters {
            t.room = field;
        }
        row.cut_left(16.0);
        if can_change {
            let place = row.cut_right(130.0);
            if let Some((Place::Column, line)) = &mut t.typing {
                a_field(ui, "table column", place, line, true, "Its name");
                t.room = place;
            } else if ui.side_button("new column", place, "New column…") {
                pressed = Some(Pressed::New);
            }
            row.cut_right(12.0);
        }
        if ui.check("together", row, "One line for all that are alike", t.together) {
            pressed = Some(Pressed::Together);
        }
        rest.cut_top(10.0);
        let mut foot = rest.cut_bottom(34.0);
        rest.cut_bottom(8.0);
        let mut news = rest.cut_bottom(18.0);
        rest.cut_bottom(6.0);

        // As many columns as there is room for, and always the one that is chosen.
        let mut heads = rest.cut_top(26.0);
        ui.fill(heads, 0.0, theme::HEAD);
        let room = rest.w - NAMES - 6.0;
        let widths: Vec<f32> = (0..t.columns()).map(|c| t.width(c)).collect();
        let last = |first: usize| {
            let mut sum = 0.0;
            let fit = widths[first..].iter().take_while(|w| {
                sum += **w;
                sum <= room
            });
            first + fit.count().max(1)
        };
        while moved && t.to[1] >= last(t.first) && t.first < t.to[1] {
            t.first += 1;
        }
        let seen = t.first..last(t.first).min(t.columns());
        let has_more = seen.end < t.columns();
        if t.first > 0 || has_more {
            let mut steps = heads.cut_right(56.0);
            if ui.button("columns right", steps.cut_right(28.0), "›", false) && has_more {
                t.first += 1;
            }
            if ui.button("columns left", steps, "‹", false) {
                t.first = t.first.saturating_sub(1);
            }
        }
        let names = std::iter::once((0, "Parts", NAMES)).chain(seen.clone().map(|c| (c + 1, t.table.columns[c].as_str(), widths[c])));
        let mut sorts = None;
        for (i, name, w) in names {
            let cell = heads.cut_left(w.min(heads.w));
            let r = ui.sense(id(("table head", i)), cell);
            if r.hovered {
                ui.fill(cell, 0.0, theme::HOVER);
            }
            let arrow = match t.sort {
                Some((c, down)) if c == i => if down { " ↓" } else { " ↑" },
                _ => "",
            };
            ui.text(cell.inset(GAP, 0.0), Side::Left, &format!("{name}{arrow}"), quiet);
            if r.clicked {
                sorts = Some(i);
            }
        }
        if let Some(i) = sorts {
            t.sort = match t.sort {
                Some((c, false)) if c == i => Some((i, true)),
                Some((c, true)) if c == i => None,
                _ => Some((i, false)),
            };
            t.arrange();
        }

        if t.shown.is_empty() {
            let words = if t.table.rows.is_empty() { "This schematic has no numbered parts yet" } else { "No part has these words" };
            ui.text(rest.cut_top(40.0), Side::Left, words, quiet);
        }
        let tall = theme::ROW + 2.0;
        if moved {
            let top = t.to[0] as f32 * tall;
            ui.reveal(LIST, rest.h, top, top + tall);
        }
        t.drags &= ui.input.released.is_none();
        let mut turns = false;
        ui.scrolled(LIST, rest, |ui, at| {
            let block = t.block();
            for l in 0..t.shown.len() {
                let mut row = Area::new(at.x, at.y + l as f32 * tall, at.w, tall);
                if row.bottom() < rest.y || row.y > rest.bottom() {
                    continue;
                }
                ui.fill(Area { y: row.bottom() - 1.0, h: 1.0, ..row }, 0.0, theme::PANEL_EDGE);
                let names = &t.table.rows[t.shown[l]].names;
                let head = row.cut_left(NAMES).inset(GAP, 0.0);
                let label = short(names);
                let label = if ui.width(&label, body) > head.w && names.len() > 1 {
                    format!("{} and {} more", names[0], names.len() - 1)
                } else {
                    label
                };
                ui.text(head, Side::Left, &label, body.medium());
                for c in seen.clone() {
                    let cell = row.cut_left(widths[c].min(row.w));
                    let is_in = block[0].contains(&l) && block[1].contains(&c);
                    let r = ui.sense(id(("table cell", l, c)), cell);
                    let over = ui.hovers(cell) && ui.hovers(rest);
                    if is_in {
                        ui.fill(cell, 0.0, theme::PRESSED);
                    } else if r.hovered {
                        ui.fill(cell, 0.0, theme::HOVER);
                    }
                    if over && ui.input.pressed == Some(Button::Left) {
                        if !ui.input.mods.shift {
                            // The second click on a cell types in it.
                            if t.at == [l, c] && t.to == [l, c] && can_change && t.typing.is_none() && !t.is_fitted(c) {
                                t.begin(None);
                            }
                            t.at = [l, c];
                        }
                        t.to = [l, c];
                        t.drags = true;
                    } else if over && t.drags && t.typing.is_none() {
                        t.to = [l, c];
                    }
                    let inner = cell.inset(GAP, 0.0);
                    if t.at == [l, c] && t.is_at(Place::Cell) {
                        if let Some((_, line)) = &mut t.typing {
                            ui.frame(cell, theme::SMALL_RADIUS, theme::FIELD, ui.light);
                            ui.typed(id("table typed"), inner, line, 20.0, body);
                            t.room = cell;
                        }
                        continue;
                    }
                    if t.at == [l, c] {
                        ui.frame(cell, theme::SMALL_RADIUS, theme::PRESSED, ui.light.fade(0.8));
                    }
                    match t.cell(l, c) {
                        None => ui.text(inner, Side::Left, "different", text(theme::BODY, theme::FAINT)),
                        Some(words) if t.is_fitted(c) => {
                            let tick = Area { w: 20.0, ..inner };
                            if ui.check(&format!("fitted {l}"), tick, "", words == "yes") && can_change {
                                (t.at, t.to) = ([l, c], [l, c]);
                                turns = true;
                            }
                            0.0
                        }
                        Some(words) => ui.text(inner, Side::Left, shown(&t.table.columns[c], words), body),
                    };
                }
            }
            t.shown.len() as f32 * tall
        });

        let words = match (t.words.is_empty(), t.without) {
            (false, _) => t.words.clone(),
            (true, 0) if can_change => "Click a cell and type. Drag to choose several, which change together".to_owned(),
            (true, 0) => String::new(),
            (true, n) => format!("{} without a number: number them first to see them here", count(n)),
        };
        let color = if t.is_bad { theme::WARNING } else { theme::QUIET };
        let counted = count(t.shown.iter().map(|&i| t.table.rows[i].names.len()).sum());
        ui.text(news.cut_right(90.0), Side::Right, &counted, small);
        ui.text(news, Side::Left, &words, text(theme::SMALL, color));
        if ui.main_button("Done", foot.cut_right(80.0)) {
            pressed = Some(Pressed::Close);
        }
        foot.cut_right(GAP);
        if ui.side_button("save table", foot.cut_right(130.0), "Save as CSV…") {
            pressed = Some(Pressed::Save);
        }
        foot.cut_right(GAP);
        if can_change && ui.side_button("open table", foot.cut_right(120.0), "Open a CSV…") {
            pressed = Some(Pressed::Open);
        }
        if let Some(place) = starts {
            t.typing = Some((place, Line::default()));
        }
        let changes = if turns { t.turned() } else { Vec::new() };
        match pressed {
            Some(Pressed::Close) => return,
            Some(Pressed::Together) => {
                t.together = !t.together;
                t.groups.clear();
                t.version = usize::MAX;
            }
            Some(Pressed::New) => t.typing = Some((Place::Column, Line::default())),
            Some(Pressed::Save) => {
                let name = self.says_what_to_buy().and_then(|d| d.path.file_stem());
                let name = name.unwrap_or_default().to_string_lossy().into_owned();
                self.requests.push(Request::NameTable(name));
            }
            Some(Pressed::Open) => self.requests.push(Request::ChooseTable),
            None => {}
        }
        self.table = Some(t);
        if !changes.is_empty() {
            self.change_in_table(&changes, "");
        }
    }
}

/// A field to type in, or what stands there. Gives whether one wants to type.
fn a_field(ui: &mut Ui, name: &str, area: Area, line: &mut Line, is_open: bool, hint: &str) -> bool {
    let r = ui.sense(id(name), area);
    ui.frame(area, theme::SMALL_RADIUS, theme::FIELD, if is_open { ui.light } else { theme::CONTROL });
    let inner = area.inset(8.0, 0.0);
    let style = text(theme::BODY, theme::TEXT);
    if line.text().is_empty() {
        ui.text(inner, Side::Left, hint, text(theme::BODY, theme::FAINT));
    }
    if is_open {
        ui.typed(id((name, "typed")), inner, line, 20.0, style);
    } else {
        ui.text(inner, Side::Left, line.text(), style);
    }
    r.clicked && !is_open
}
