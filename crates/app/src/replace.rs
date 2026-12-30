//! Finds words on all sheets and on the board, shows what each would become, and replaces those that are ticked.

use crate::app::App;
use crate::document::{Document, Goal, Target};
use crate::input::{Button, Key};
use crate::line::Line;
use crate::settings::Setting;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, id, text};
use ecad_replace::{Hit, Kind, NAME, Spot, Trouble, Wish, board_texts, change_design, in_board, in_design, lost_rules};
use ecad_scene::Source;
use std::collections::HashSet;

const FIELD: f32 = 32.0;
/// More are found, but not listed.
const LISTED: usize = 500;

/// What the search went by, to know when it has to look again.
#[derive(PartialEq, Clone)]
struct Seen {
    wish: Wish,
    versions: Vec<usize>,
}

/// The page.
pub(crate) struct Replace {
    what: Line,
    with: Line,
    /// The second field is the one that is typed in.
    on_with: bool,
    case: bool,
    whole: bool,
    off: HashSet<Kind>,
    /// What somebody took out or put in, against what is usual.
    turned: HashSet<Spot>,
    seen: Option<Seen>,
    hits: Vec<Hit>,
    /// What was done, until something else is typed.
    done: Option<String>,
}

impl Replace {
    pub fn line(&mut self) -> &mut Line {
        if self.on_with { &mut self.with } else { &mut self.what }
    }

    fn wish(&self) -> Wish {
        let (what, with) = (self.what.text().to_owned(), self.with.text().to_owned());
        Wish { what, with, case: self.case, whole: self.whole }
    }

    /// What makes trouble is only replaced if somebody ticks it.
    fn is_on(&self, h: &Hit) -> bool {
        h.trouble.is_none_or(Trouble::is_allowed) && (h.trouble.is_some() == self.turned.contains(&h.spot))
    }

    fn shown(&self) -> impl Iterator<Item = &Hit> {
        self.hits.iter().filter(|h| !self.off.contains(&h.kind))
    }

    fn chosen(&self) -> Vec<Hit> {
        self.shown().filter(|h| self.is_on(h)).cloned().collect()
    }
}

/// How a kind is called in the window.
fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Net => "Nets",
        Kind::Value => "Values",
        Kind::Name => "Names of parts",
        Kind::Field => "Footprints and fields",
        Kind::Text => "Texts",
    }
}

fn times(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

impl Document {
    /// What the selected thing says, which is probably what one wants to replace.
    fn word_of_selection(&self) -> Option<String> {
        let [one] = *self.selection.as_slice() else { return None };
        let unit = crate::facts::Unit::Millimetre;
        let words = match one {
            Target::Net(n) => self.net_shown(n).rsplit('/').next().unwrap_or_default().to_owned(),
            _ => {
                let label = self.setting(one, &Setting::Words, unit);
                if label.is_empty() { self.setting(one, &Setting::Value, unit) } else { label }
            }
        };
        (!words.contains('\n')).then_some(words)
    }
}

impl App {
    pub(crate) fn open_replace(&mut self) {
        self.settle();
        self.cancel_move();
        self.palette = None;
        let word = self.doc.as_ref().and_then(Document::word_of_selection).unwrap_or_default();
        self.replace = Some(Replace {
            on_with: !word.is_empty(),
            what: Line::new(word),
            with: Line::default(),
            case: false,
            whole: false,
            off: HashSet::new(),
            turned: HashSet::new(),
            seen: None,
            hits: Vec::new(),
            done: None,
        });
    }

    /// What was found, and how much of it is ticked.
    pub fn found_to_replace(&self) -> Option<(&[Hit], usize)> {
        self.replace.as_ref().map(|r| (r.hits.as_slice(), r.chosen().len()))
    }

    fn find_again(&self, r: &mut Replace) {
        let now = Seen { wish: r.wish(), versions: self.halves().map(|d| d.versions.now()).collect() };
        if r.seen.as_ref() == Some(&now) {
            return;
        }
        if r.seen.as_ref().is_some_and(|s| s.wish.what != now.wish.what) {
            r.turned.clear();
        }
        if r.seen.as_ref().is_some_and(|s| s.wish != now.wish) {
            r.done = None;
        }
        r.hits.clear();
        let pages = self.halves().find_map(|d| d.pages.as_ref());
        if let Some(pages) = pages {
            r.hits.extend(in_design(&pages.design, &now.wish));
        }
        if let Some(board) = self.halves().find(|d| !d.is_schematic()) {
            r.hits.extend(in_board(&board.board, &now.wish, pages.is_none()));
        }
        r.seen = Some(now);
    }

    /// Replaces what is ticked, in both halves of the project.
    fn replace_all(&mut self, hits: &[Hit]) -> Result<String, String> {
        let on_board = board_texts(hits);
        let on_pages: Vec<&Hit> = hits.iter().filter(|h| !matches!(h.spot, Spot::Board(_))).collect();
        let (parts, nets) = (on_pages.iter().filter(|h| h.kind != Kind::Text).count(), on_pages.iter().any(|h| h.kind == Kind::Net));
        let mut lost = Vec::new();
        let count = on_pages.len() + on_board.len();
        if !on_pages.is_empty() {
            let old = self.halves().find_map(|d| d.pages.as_ref()).map(|p| p.design.clone());
            let old = old.ok_or("The schematic was closed meanwhile")?;
            let mut design = old.clone();
            change_design(&mut design, on_pages.iter().copied()).map_err(|e| format!("This did not work: {e}"))?;
            if nets {
                lost = lost_rules(&old, &design);
            }
            let text = |d: &ecad_schematic::Design, i: usize| d.pages[i].1.doc.write(Default::default()).to_string();
            let changed: Vec<usize> = (0..design.pages.len()).filter(|&i| text(&old, i) != text(&design, i)).collect();
            let half = match &mut self.doc {
                Some(d) if d.is_schematic() => Some(d),
                _ => self.other.as_mut().map(|o| &mut o.doc),
            };
            half.ok_or("The schematic was closed meanwhile")?.take_design(design, &changed);
            self.behind |= parts > 0;
        }
        if !on_board.is_empty() {
            let half = match &mut self.doc {
                Some(d) if !d.is_schematic() => Some(d),
                _ => self.other.as_mut().map(|o| &mut o.doc),
            };
            let half = half.ok_or("The board was closed meanwhile")?;
            let done = half.change(NAME, |e| on_board.iter().try_for_each(|(n, t)| e.set_text(*n, t)).map(|()| None));
            done.map_err(|e| format!("This did not work: {e}"))?;
        }
        self.after_change();
        let mut words = format!("Replaced in {}. Ctrl Z takes it back", times(count, "place", "places"));
        if !on_pages.is_empty() && !on_board.is_empty() {
            words += ", in the schematic and on the board each";
        }
        if let Some((net, class)) = lost.first() {
            let more = if lost.len() > 1 { format!(" and {} more", lost.len() - 1) } else { String::new() };
            words = format!("{words}. The net class {class} still goes by the old name {net}{more}: change it in the rules of the board");
        }
        Ok(words)
    }

    /// Goes to where something was found.
    fn go_to_hit(&mut self, h: &Hit) {
        let goal = |app: &App| match h.spot {
            Spot::Board(node) => {
                let doc = app.halves().find(|d| !d.is_schematic())?;
                let items = 0..doc.scene.items.len() as u32;
                let at = items.map(Target::Item).find(|t| doc.node(*t) == node);
                at.map(|t| (false, Goal::Here(t)))
            }
            Spot::Page { node, .. } => Some((true, Goal::There(h.sheet?, Source::Node(node)))),
            Spot::Part(p) => {
                let pages = app.halves().find_map(|d| d.pages.as_ref())?;
                Some((true, pages.part_goal(pages.design.parts.get(p)?)))
            }
        };
        let Some((on_pages, goal)) = goal(self) else { return };
        if on_pages != self.on_schematic() {
            self.switch();
        }
        self.go_to(goal);
    }

    pub(crate) fn show_replace(&mut self, window: Area) {
        let Some(mut r) = self.replace.take() else { return };
        self.ui.covered = true;
        self.ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        let (mut go, mut close) = (false, false);
        let typed = std::mem::take(&mut self.ui.input.text);
        if !typed.is_empty() {
            r.line().insert(&typed.replace(['\n', '\r'], " "));
        }
        let mods = self.ui.input.mods;
        for key in std::mem::take(&mut self.ui.input.keys) {
            match key {
                Key::Enter => go = true,
                Key::Escape => close = true,
                Key::Tab => r.on_with = !r.on_with,
                key => {
                    r.line().key(key, mods);
                }
            }
        }
        self.find_again(&mut r);

        let (w, h) = (780.0f32.min(window.w - 24.0), 600.0f32.min(window.h - 16.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        self.ui.panel(area);
        let mut rest = area.inset(24.0, 18.0);
        let quiet = text(theme::BODY, theme::QUIET);
        let small = text(theme::SMALL, theme::QUIET);
        self.ui.text(rest.cut_top(22.0), Side::Left, "Find and replace", text(theme::TITLE, theme::TEXT).semibold());
        rest.cut_top(10.0);
        let mut row = rest.cut_top(FIELD);
        let half = (row.w - 12.0) / 2.0;
        let fields = [("Find", row.cut_left(half), false), ("Replace with", row.cut_right(half), true)];
        for (hint, place, with) in fields {
            let active = r.on_with == with;
            let edge = if active { self.ui.light.fade(0.8) } else { theme::CONTROL };
            self.ui.frame(place, theme::SMALL_RADIUS, theme::FIELD, edge);
            let inner = place.inset(10.0, 0.0);
            let sensed = self.ui.sense(id(("replace field", with)), place);
            if self.ui.input.pressed == Some(Button::Left) && self.ui.hovers(place) || sensed.clicked {
                r.on_with = with;
            }
            let line = if with { &mut r.with } else { &mut r.what };
            let style = text(theme::BODY, theme::TEXT);
            if line.text().is_empty() {
                self.ui.text(inner, Side::Left, hint, text(theme::BODY, theme::FAINT));
            }
            if active {
                self.ui.typed(id(("replace words", with)), inner, line, FIELD, style);
            } else {
                self.ui.text(inner, Side::Left, line.text(), style);
            }
        }
        rest.cut_top(8.0);
        let mut row = rest.cut_top(24.0);
        if self.ui.check("case", row.cut_left(220.0f32.min(row.w / 2.0)), "Capital letters count", r.case) {
            r.case = !r.case;
        }
        if self.ui.check("whole", row, "Only if nothing stands beside it", r.whole) {
            r.whole = !r.whole;
        }
        // One tick for each kind of which something was found.
        let kinds: Vec<(Kind, usize)> = Kind::ALL
            .into_iter()
            .map(|k| (k, r.hits.iter().filter(|h| h.kind == k).count()))
            .filter(|k| k.1 > 0)
            .collect();
        if kinds.len() > 1 {
            rest.cut_top(4.0);
            let mut row = rest.cut_top(24.0);
            for (kind, count) in &kinds {
                let label = format!("{} ({count})", name(*kind));
                let w = self.ui.width(&label, quiet) + 26.0 + 18.0;
                if w > row.w {
                    row = rest.cut_top(24.0);
                }
                if self.ui.check(name(*kind), row.cut_left(w), &label, !r.off.contains(kind)) && !r.off.remove(kind) {
                    r.off.insert(*kind);
                }
            }
        }
        rest.cut_top(10.0);
        let mut foot = rest.cut_bottom(34.0);
        rest.cut_bottom(12.0);

        let shown: Vec<Hit> = r.shown().take(LISTED).cloned().collect();
        let more = r.shown().count() - shown.len();
        let mut goes = None;
        if shown.is_empty() {
            let words = match (&r.done, r.what.text().is_empty()) {
                (Some(done), _) => done.clone(),
                (None, true) => "Type what you look for. All sheets and the board are searched".to_owned(),
                (None, false) if r.hits.is_empty() && r.what.text() == r.with.text() => "Both words are the same".to_owned(),
                (None, false) => format!("“{}” is nowhere on the sheets or the board", r.what.text()),
            };
            self.ui.paragraph(rest, &words, 18.0, quiet);
        } else {
            let sheets = self.halves().find_map(|d| d.pages.as_ref());
            let of = |h: &Hit| {
                let place = match (h.sheet, sheets) {
                    (Some(s), Some(p)) if p.design.sheets.len() > 1 => p.sheet_name(s).to_owned(),
                    (None, _) => "board".to_owned(),
                    _ => String::new(),
                };
                if place.is_empty() { h.of.clone() } else { format!("{}, {place}", h.of) }
            };
            let of: Vec<String> = shown.iter().map(of).collect();
            let is_finding = r.with.text().is_empty() && !r.on_with;
            let mut turned = None;
            self.ui.scrolled("replace", rest, |ui, at| {
                let mut y = at.y;
                for (i, h) in shown.iter().enumerate() {
                    let tall = if h.trouble.is_some() && !is_finding { 42.0 } else { 26.0 };
                    let mut row = Area::new(at.x, y, at.w - 10.0, tall);
                    y += tall;
                    if row.bottom() < rest.y || row.y > rest.bottom() {
                        continue;
                    }
                    let mut line = row.cut_top(26.0);
                    let can = h.trouble.is_none_or(Trouble::is_allowed);
                    let tick = line.cut_left(26.0);
                    if can && ui.check(&format!("hit {i}"), tick, "", r.is_on(h)) {
                        turned = Some(h.spot);
                    }
                    let show = line.cut_right(56.0);
                    if ui.button(&format!("show {i}"), show.inset(0.0, 2.0), "Show", false) {
                        goes = Some(h.clone());
                    }
                    line.cut_right(10.0);
                    let side = line.cut_right((line.w * 0.36).min(240.0));
                    ui.text(side, Side::Right, &of[i], small);
                    line.cut_right(10.0);
                    let words = |s: &str| s.replace('\n', " ");
                    if is_finding {
                        ui.text(line, Side::Left, &words(&h.before), text(theme::BODY, theme::TEXT));
                    } else {
                        let before = words(&h.before);
                        let w = ui.width(&before, quiet).min(line.w * 0.45);
                        ui.text(line.cut_left(w + 2.0), Side::Left, &before, quiet);
                        ui.text(line.cut_left(28.0), Side::Center, "→", quiet);
                        ui.text(line, Side::Left, &words(&h.after), text(theme::BODY, theme::TEXT));
                    }
                    if let Some(t) = h.trouble.filter(|_| !is_finding) {
                        row.cut_left(26.0);
                        let words = format!("Not ticked, as {}", t.words());
                        let words = if can { words } else { format!("Stays, as {}", t.words()) };
                        ui.text(row, Side::Left, &words, text(theme::SMALL, theme::WARNING));
                    }
                }
                if more > 0 {
                    let row = Area::new(at.x, y, at.w, 26.0);
                    ui.text(row, Side::Left, &format!("and {more} more"), small);
                    y += 26.0;
                }
                y - at.y
            });
            if let Some(spot) = turned
                && !r.turned.remove(&spot)
            {
                r.turned.insert(spot);
            }
        }

        let chosen = r.chosen();
        let looks_only = self.looks_only();
        let takes_out = r.with.text().is_empty();
        if !chosen.is_empty() && !looks_only && (!takes_out || r.on_with) {
            // With nothing to put in, Enter is not enough.
            let label = format!("{} {}", if takes_out { "Take out" } else { "Replace" }, chosen.len());
            if self.ui.main_button(&label, foot.cut_right(130.0)) || (go && !takes_out) {
                match self.replace_all(&chosen) {
                    Ok(words) => {
                        r.done = Some(words);
                        r.turned.clear();
                        let done = r.done.clone();
                        self.find_again(&mut r);
                        r.done = done;
                    }
                    Err(why) => {
                        self.tell(why, true);
                    }
                }
            }
            foot.cut_right(8.0);
        }
        let label = if r.done.is_some() { "Close" } else { "Cancel" };
        close |= self.ui.side_button("Cancel", foot.cut_right(90.0), label);
        foot.cut_right(12.0);
        let words = match &r.done {
            Some(done) if !shown.is_empty() => done.clone(),
            None if !shown.is_empty() && r.with.text().is_empty() && !r.on_with => {
                format!("Found in {}", times(shown.len() + more, "place", "places"))
            }
            _ => String::new(),
        };
        let lines = self.ui.wrapped(&words, foot.w, 2, small);
        let mut place = Area { y: foot.y + (foot.h - 16.0 * lines.len() as f32) / 2.0, ..foot };
        for line in lines {
            self.ui.text(place.cut_top(16.0), Side::Left, &line, small);
        }
        if let Some(h) = goes {
            return self.go_to_hit(&h);
        }
        if !close {
            self.replace = Some(r);
        }
    }
}
