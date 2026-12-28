//! Better pins for the processor: shows which nets could start nearer to where they go, changes the schematic and
//! the board, and writes the pins down for the program.

use crate::app::{App, Command, Request};
use crate::input::Key;
use crate::mini::Mini;
use crate::project::LoadingHalf;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, text};
use ecad_geom::{Pt, Rect};
use ecad_pins::{Plan, ROUTED, Reach, Wish, code, plan, processors};
use ecad_schematic::Nets;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// The folder for the program, next to the board.
const FOLDER: &str = "program-pins";
const STROKES: usize = 30_000;
const STEP: f32 = 18.0;
/// The column with the list.
const LIST: f32 = 430.0;

struct Found {
    /// All processors that are known, and the one it is about.
    all: Vec<String>,
    plan: Plan,
    mini: Option<Mini>,
}

type Answer = Result<Box<Found>, String>;

/// The page.
pub struct Pins {
    chip: Option<String>,
    wish: Wish,
    found: Option<Answer>,
    looking: Option<Receiver<Answer>>,
    /// Whether the drawing shows how it would be.
    then: bool,
    /// Whether pins were changed here.
    changed: bool,
    written: Option<PathBuf>,
}

/// What was clicked in the list.
enum Press {
    /// This pin may move, or stays.
    Move(String, bool),
    RoutedToo,
}

impl App {
    pub(crate) fn open_pins(&mut self) {
        if let Some(LoadingHalf { then, .. }) = &mut self.loading_other {
            *then = Some(Command::Pins);
            return;
        }
        let has = |pages: bool| self.halves().any(|d| d.is_schematic() == pages);
        if !has(true) || !has(false) {
            return self.tell("This needs the board and its schematic side by side".to_owned(), false);
        }
        if self.halves().any(|d| !d.is_schematic() && ecad_update::wait(&d.board)) {
            let words = "Place the parts first. Where they are decides which pins are best";
            return self.tell(words.to_owned(), false);
        }
        self.palette = None;
        let mut pins = Pins {
            chip: None,
            wish: Wish::default(),
            found: None,
            looking: None,
            then: true,
            changed: false,
            written: None,
        };
        self.look_for_pins(&mut pins);
        self.pins = Some(pins);
    }

    /// What the page shows, or why it can't.
    pub fn better_pins(&self) -> Option<Result<&Plan, &str>> {
        let pins = self.pins.as_ref().filter(|p| p.looking.is_none())?;
        pins.found.as_ref().map(|f| f.as_ref().map(|f| &f.plan).map_err(String::as_str))
    }

    fn look_for_pins(&self, pins: &mut Pins) {
        let design = self.halves().find_map(|d| d.pages.as_ref()).map(|p| p.design.clone());
        let board = self.halves().find(|d| !d.is_schematic()).map(|d| d.board.clone());
        let (Some(design), Some(board)) = (design, board) else { return };
        let (send, looking) = channel();
        let (wake, wish, chip) = (self.wake.clone(), pins.wish.clone(), pins.chip.clone());
        self.compute.pool.spawn(move || {
            let look = || {
                let all = processors(&design, &Nets::new(&design));
                let known = "It knows STM32, RP2040, RP2350, ESP32, nRF52 and ATmega328";
                let chip = chip.or(all.first().cloned());
                let chip = chip.ok_or(format!("There is no processor here whose pins the app knows. {known}"))?;
                let plan = plan(&design, &board, &chip, &wish).map_err(|e| e.replacen("there is", "There is", 1))?;
                let mini = Mini::detailed(&board, STROKES);
                Ok(Box::new(Found { all, plan, mini }))
            };
            if send.send(look()).is_ok() {
                wake();
            }
        });
        pins.looking = Some(looking);
    }

    /// Changes the schematic, and the board after it.
    fn change_pins(&mut self, plan: &Plan) -> Result<(), String> {
        let gone = self.halves().find(|d| !d.is_schematic()).map_or(Vec::new(), |d| plan.old_tracks(&d.board));
        let docs = || "The project was closed meanwhile".to_owned();
        let old = self.halves().find_map(|d| d.pages.as_ref()).ok_or_else(docs)?;
        let mut design = old.design.clone();
        plan.apply(&mut design).map_err(|e| format!("The schematic was not changed: {e}"))?;
        let pages: Vec<usize> = (0..design.pages.len()).collect();
        let (board, schematic) = self.board_and_schematic().ok_or_else(docs)?;
        schematic.take_design(design, &pages);
        if !gone.is_empty() {
            let done = board.change("Remove tracks to old pins", |e| e.delete(&gone).map(|()| None));
            done.map_err(|e| format!("The old tracks could not be removed: {e}"))?;
        }
        self.behind = true;
        self.after_change();
        self.review_update();
        // Whoever changes pins was asked already. What else differs can wait for the next update.
        if let Some(review) = &mut self.review {
            review.only_nets();
            self.update_board();
        }
        Ok(())
    }

    fn write_pins(&self, plan: &Plan) -> Result<PathBuf, String> {
        let board = self.halves().find(|d| !d.is_schematic());
        let folder = board.and_then(|d| d.path.parent()).map_or(PathBuf::new(), |p| p.join(FOLDER));
        let write = || {
            std::fs::create_dir_all(&folder)?;
            code(plan).iter().try_for_each(|f| std::fs::write(folder.join(f.name), &f.text))
        };
        write().map_err(|e: std::io::Error| crate::unread::unwritten(&e))?;
        Ok(folder)
    }

    pub(crate) fn show_pins(&mut self, window: Area) {
        let Some(mut pins) = self.pins.take() else { return };
        match pins.looking.as_ref().map(Receiver::try_recv) {
            Some(Ok(found)) => (pins.found, pins.looking) = (Some(found), None),
            Some(Err(TryRecvError::Disconnected)) => {
                return self.tell("The pins could not be compared".to_owned(), true);
            }
            _ => {}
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
        let (w, h) = (1040.0f32.min(window.w - 24.0), 640.0f32.min(window.h - 16.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        self.ui.panel(area);
        let mut rest = area.inset(24.0, 18.0);
        let head = text(theme::TITLE, theme::TEXT).semibold();
        let quiet = text(theme::BODY, theme::QUIET);
        self.ui.text(rest.cut_top(22.0), Side::Left, "Better pins for the processor", head);
        let words = "Most jobs can be done by many pins. From the right ones, tracks are short and don't cross";
        self.ui.text(rest.cut_top(22.0), Side::Left, words, quiet);
        rest.cut_top(12.0);
        let mut foot = rest.cut_bottom(34.0);
        rest.cut_bottom(14.0);
        let mut side = rest.cut_right(LIST.min(rest.w * 0.6));
        rest.cut_right(24.0);
        self.ui.frame(rest, theme::SMALL_RADIUS, theme::GROUND, theme::PANEL_EDGE);

        let is_busy = pins.looking.is_some();
        let mut again = false;
        match &pins.found {
            Some(Ok(found)) => {
                let mut place = rest.inset(12.0, 12.0);
                if !found.plan.moves.is_empty() {
                    let ways = [("Now".to_owned(), false), ("With better pins".to_owned(), true)];
                    let mut row = place.cut_top(32.0);
                    if let Some(then) = self.ui.one_of("when", row.cut_left(260.0), &ways, pins.then) {
                        pins.then = then;
                    }
                    place.cut_top(8.0);
                }
                draw(&mut self.ui, place, found, pins.then);
                if found.all.len() > 1 {
                    let chips: Vec<_> = found.all.iter().take(4).map(|c| (c.clone(), c.clone())).collect();
                    let now = found.plan.processor.reference.clone();
                    if let Some(chip) = choose(&mut self.ui, side.cut_top(32.0), &chips, &now) {
                        (pins.chip, pins.wish, again) = (Some(chip), Wish::default(), true);
                    }
                    side.cut_top(8.0);
                }
                for line in sums(&found.plan) {
                    self.ui.text(side.cut_top(20.0), Side::Left, &line, text(theme::BODY, theme::TEXT));
                }
                side.cut_top(8.0);
                if let Some(press) = list(&mut self.ui, side, &found.plan, &pins.wish) {
                    let wish = &mut pins.wish;
                    match press {
                        Press::Move(pin, true) => {
                            if !wish.keep.remove(&pin) {
                                wish.free.insert(pin);
                            }
                        }
                        Press::Move(pin, false) => {
                            if !wish.free.remove(&pin) {
                                wish.keep.insert(pin);
                            }
                        }
                        Press::RoutedToo => wish.routed_too = !wish.routed_too,
                    }
                    again = true;
                }
            }
            Some(Err(why)) => {
                self.ui.paragraph(side, why, STEP, text(theme::BODY, theme::TEXT));
            }
            None => {
                self.ui.text(rest, Side::Center, "Looking for better pins…", quiet);
            }
        }

        let ready = pins.found.take_if(|_| !is_busy && !again);
        if let Some(Ok(found)) = &ready {
            let count = found.plan.moves.len();
            if count > 0 {
                let label = if count == 1 { "Change this pin".to_owned() } else { format!("Change these {count} pins") };
                if self.ui.main_button(&label, foot.cut_right(180.0)) || go {
                    match self.change_pins(&found.plan) {
                        Ok(()) => {
                            // From here on they are what they are.
                            (pins.changed, again) = (true, true);
                            pins.wish = Wish { free: pins.wish.free, ..Wish::default() };
                        }
                        Err(e) => return self.tell(e, true),
                    }
                }
            } else if let Some(folder) = &pins.written {
                close |= self.ui.main_button("Done", foot.cut_right(90.0)) || go;
                foot.cut_right(8.0);
                if self.ui.side_button("Show the folder", foot.cut_right(120.0), "Show the folder") {
                    self.requests.push(Request::Show(folder.clone()));
                }
            } else if self.ui.main_button("Write them for the program", foot.cut_right(220.0)) || go {
                match self.write_pins(&found.plan) {
                    Ok(folder) => pins.written = Some(folder),
                    Err(e) => return self.tell(format!("The pins could not be written: {e}"), true),
                }
            }
            foot.cut_right(8.0);
            let words = match (&pins.written, count) {
                (Some(_), 0) => format!("pins.h and pins.py are in the folder “{FOLDER}” next to the board"),
                (_, 0) if pins.changed => "Changed in the schematic and on the board. The program has to know them too".to_owned(),
                (_, 0) => String::new(),
                _ => "Changes the schematic and the board. Undo takes it back, in each of them".to_owned(),
            };
            if pins.written.is_none() {
                let label = if pins.changed || count == 0 { "Close" } else { "Cancel" };
                close |= self.ui.side_button("Cancel", foot.cut_right(90.0), label);
                foot.cut_right(12.0);
            }
            self.ui.text(foot, Side::Left, &words, text(theme::SMALL, theme::QUIET));
        } else {
            close |= self.ui.side_button("Cancel", foot.cut_right(90.0), "Cancel");
        }
        if ready.is_some() {
            pins.found = ready;
        }
        if again {
            self.look_for_pins(&mut pins);
        }
        if !close {
            self.pins = Some(pins);
        }
    }
}

fn choose(ui: &mut Ui, area: Area, chips: &[(String, String)], now: &str) -> Option<String> {
    let all: Vec<(String, usize)> = chips.iter().enumerate().map(|(i, c)| (c.0.clone(), i)).collect();
    let on = chips.iter().position(|c| c.1 == now).unwrap_or(usize::MAX);
    ui.one_of("processor", area, &all, on).map(|i| chips[i].1.clone())
}

/// What it brings, in two lines.
fn sums(plan: &Plan) -> Vec<String> {
    let own = &plan.processor;
    let say = |r: Reach| {
        let crossings = if r.crossings == 1 { "1 crossing".to_owned() } else { format!("{} crossings", r.crossings) };
        format!("{:.0} mm and {crossings}", r.length as f64 / 1e6)
    };
    match plan.moves.len() {
        0 if plan.stays.iter().any(|s| s.why == ROUTED) => vec![
            format!("{} ({}): nothing to gain", own.reference, own.name),
            "as nets that have tracks stay where they are".to_owned(),
        ],
        0 => vec![format!("{} ({}) is on good pins: nothing to gain", own.reference, own.name)],
        _ => vec![
            format!("{} ({}), in straight lines:", own.reference, own.name),
            format!("{} instead of {}", say(plan.after), say(plan.before)),
        ],
    }
}

/// What moves, what may, and what stays.
fn list(ui: &mut Ui, area: Area, plan: &Plan, wish: &Wish) -> Option<Press> {
    let mut press = None;
    let body = text(theme::BODY, theme::TEXT);
    let small = text(theme::SMALL, theme::QUIET);
    ui.scrolled("pins", area, |ui, mut inside| {
        let top = inside.y;
        inside.w -= 10.0;
        let head = |ui: &mut Ui, inside: &mut Area, words: &str| {
            if inside.y > top {
                inside.cut_top(10.0);
            }
            ui.text(inside.cut_top(22.0), Side::Left, words, text(theme::SMALL, theme::QUIET).semibold());
        };
        if !plan.moves.is_empty() {
            head(ui, &mut inside, "THESE MOVE");
        }
        for m in &plan.moves {
            let label = format!("{}: {} instead of {}", m.net, m.to.1, m.from.1);
            if ui.check(&format!("move {}", m.from.0), inside.cut_top(22.0), &label, true) {
                press = Some(Press::Move(m.from.0.clone(), false));
            }
            let mut row = inside.cut_top(18.0);
            row.cut_left(26.0);
            ui.text(row, Side::Left, &m.what, small);
        }
        let (sure, open): (Vec<_>, Vec<_>) = plan.stays.iter().partition(|s| s.sure);
        if !open.is_empty() {
            head(ui, &mut inside, "THESE STAY, UNLESS YOU SAY ANY PIN WILL DO");
        }
        for s in open {
            let label = format!("{} on {}", s.net, s.pin.1);
            if ui.check(&format!("stay {}", s.pin.0), inside.cut_top(22.0), &label, false) {
                press = Some(Press::Move(s.pin.0.clone(), true));
            }
            let mut row = inside.cut_top(18.0);
            row.cut_left(26.0);
            ui.text(row, Side::Left, &s.why, small);
        }
        let has_tracks = wish.routed_too || sure.iter().any(|s| s.why == ROUTED);
        if has_tracks {
            inside.cut_top(10.0);
            let label = "Also nets with tracks, which are then laid again";
            if ui.check("routed too", inside.cut_top(24.0), label, wish.routed_too) {
                press = Some(Press::RoutedToo);
            }
        }
        if !sure.is_empty() {
            head(ui, &mut inside, "THESE STAY");
        }
        for s in sure {
            ui.text(inside.cut_top(20.0), Side::Left, &format!("{} on {}", s.net, s.pin.1), body);
            for line in ui.wrapped(&s.why, inside.w, 3, small) {
                ui.text(inside.cut_top(16.0), Side::Left, &line, small);
            }
            inside.cut_top(4.0);
        }
        inside.y - top
    });
    press
}

/// The board around the processor, with a straight line for each net.
fn draw(ui: &mut Ui, area: Area, found: &Found, then: bool) {
    let mut seen = Rect::EMPTY;
    for l in &found.plan.lines {
        l.now.iter().chain(&l.then).for_each(|p| seen.add(*p));
    }
    if seen.is_empty() {
        return;
    }
    let seen = seen.grown(3_000_000);
    let (w, h) = seen.size();
    // Pixels per nanometre, and what is in the middle.
    let k = (f64::from(area.w) / w as f64).min(f64::from(area.h) / h as f64);
    let mid = [seen.min.x as f64 + w as f64 / 2.0, seen.min.y as f64 + h as f64 / 2.0];
    let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
    let at = |p: Pt| [x + ((f64::from(p.x) - mid[0]) * k) as f32, y + ((f64::from(p.y) - mid[1]) * k) as f32];
    ui.clipped(area, |ui| {
        if let Some(mini) = &found.mini {
            let size = (mini.long * k) as f32;
            let [a, b] = [0, 1].map(|i| ((mini.middle[i] - mid[i]) * k) as f32);
            mini.draw(ui, Area::new(x + a - size / 2.0, y + b - size / 2.0, size, size));
        }
        for moved in [false, true] {
            for l in found.plan.lines.iter().filter(|l| l.is_moved == moved) {
                let [a, b] = if then { l.then } else { l.now };
                let (wide, color) = if moved { (2.0, theme::TEXT) } else { (1.0, theme::CONTROL) };
                ui.line(at(a), at(b), wide, color);
            }
        }
    });
}
