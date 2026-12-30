//! The sign in the bar that a new version of the app is ready, and what hangs from it. It says so once, and a person decides.
//! All there is to know about new versions is on their page, `newer.rs`.

use crate::app::{App, Command};
use crate::icons::Icon;
use crate::input::Key;
use crate::question::Next;
use crate::theme;
use crate::ui::{Area, Side, id, text};
use ecad_renew::{Step, Version, plain, points};

const WIDE: f32 = 360.0;
const LINE: f32 = 18.0;
/// So many points of what is new are told here. The page has all.
const FEW: usize = 4;

#[derive(Default)]
pub(crate) struct Ready {
    /// The version the sign stands for. It comes and goes only while nobody is busy at the bar.
    shown: Option<Version>,
    /// Somebody wants to do it later. Then only the icon stays, until the next start.
    later: Option<Version>,
    pub(crate) is_open: bool,
    /// Whether only the icon has room. Stays as it is while somebody points at the bar or the panel
    /// is open, or the sign would slip away from under the pointer.
    is_small: bool,
    is_held: bool,
    /// Where the sign stands.
    place: Area,
    /// A few points of what is new.
    news: Vec<String>,
}

impl App {
    pub(crate) fn follow_ready(&mut self, bar: Area) {
        self.ready.is_held = self.ready.is_open || self.ui.hovers(bar);
        let now = self.waiting();
        if now == self.ready.shown || self.ui.blocked || self.takes_text() || self.ui.hovers(bar) {
            return;
        }
        self.ready.shown = now;
        self.ready.news = match self.renewal.as_ref().map(|r| r.step()) {
            Some(Step::Ready(r)) => points(&plain(&r.notes)).into_iter().take(FEW).collect(),
            _ => Vec::new(),
        };
    }

    /// Whether the sign is in the bar, and whether it has its words or is only the icon.
    pub fn has_ready_sign(&self) -> Option<bool> {
        Some(self.ready.place.w).filter(|w| *w > 0.0).map(|w| w > 40.0)
    }

    /// What is under way, if a restart would end it.
    pub fn at_work(&self) -> Option<&'static str> {
        if self.is_making_whole() {
            Some("Your board is still being made. A restart ends that.")
        } else if self.auto.is_busy() || self.is_routing() {
            Some("The autorouter is still at work. A restart ends that.")
        } else if self.is_searching_layouts() {
            Some("Layouts are still being searched. A restart ends that.")
        } else {
            None
        }
    }

    /// Cuts the sign from the right end of `row`. It has words if what is left then `is_enough` for the rest.
    /// What stands at its right must never change by itself: the sign and what hangs from it would slip away from a click.
    pub(crate) fn ready_sign(&mut self, row: &mut Area, is_enough: impl Fn(&mut App, f32) -> bool) {
        self.ready.place = Area::default();
        let Some(version) = self.ready.shown else { return };
        let words = format!("New version {version}");
        let style = text(theme::BODY, theme::TEXT).medium();
        let full = 26.0 + self.ui.width(&words, style) + 10.0;
        if !self.ready.is_held {
            self.ready.is_small = !is_enough(self, row.w - full - 8.0);
        }
        let is_small = self.ready.later == Some(version) || self.ready.is_small || row.w < full + 8.0;
        let w = if is_small { 30.0 } else { full };
        let mut place = row.cut_right(w + 8.0);
        place.w = w;
        let place = place.inset(0.0, (place.h - theme::BUTTON) / 2.0);
        self.ready.place = place;
        let r = self.ui.sense(id("ready"), place);
        let lit = self.ui.glide(id("ready"), r.hovered as u8 as f32);
        let lit = if self.ready.is_open { 1.0 } else { lit };
        self.ui.frame(place, theme::SMALL_RADIUS, theme::PRESSED.fade(lit), theme::CONTROL);
        let mut inner = place;
        self.ui.icon(inner.cut_left(if is_small { w } else { 26.0 }), Icon::Newer, 16.0, theme::TEXT);
        if !is_small {
            self.ui.text(inner, Side::Left, &words, style);
        }
        if r.clicked {
            self.ready.is_open = true;
        } else if self.ui.hovers(place) {
            self.tip = Some((place, Command::Newer));
        }
    }

    /// The same on the start screen, below what one can begin with. Tells whether it is there.
    pub(crate) fn ready_button(&mut self, place: Area) -> bool {
        self.ready.place = Area::default();
        let Some(version) = self.ready.shown.filter(|v| self.ready.later != Some(*v)) else { return false };
        self.ready.place = place;
        if self.ui.side_button("ready", place, "") {
            self.ready.is_open = true;
        }
        let words = format!("New version {version}");
        let style = text(theme::BODY, theme::TEXT).medium();
        let w = 24.0 + self.ui.width(&words, style);
        let mut inner = Area { x: place.x + ((place.w - w) / 2.0).round(), w, ..place };
        self.ui.icon(inner.cut_left(18.0), Icon::Newer, 16.0, theme::TEXT);
        self.ui.text(inner, Side::Right, &words, style);
        true
    }

    /// The words of the hint below the sign, which has a command, but says more than its name.
    pub(crate) fn ready_words(&self, under: Area) -> Option<String> {
        let version = self.ready.shown.filter(|_| under == self.ready.place)?;
        Some(format!("{} {version} is ready", crate::NAME))
    }

    /// What hangs from the sign while it is open.
    pub(crate) fn show_ready(&mut self, window: Area) {
        let Some(version) = self.ready.shown.filter(|_| self.ready.is_open && self.ready.place.w > 0.0) else {
            self.ready.is_open = false;
            return;
        };
        self.ui.covered = true;
        let (mut close, mut go) = (false, false);
        for key in std::mem::take(&mut self.ui.input.keys) {
            close |= key == Key::Escape;
            go |= key == Key::Enter;
        }
        let body = text(theme::BODY, theme::TEXT);
        let quiet = text(theme::BODY, theme::QUIET);
        let w = WIDE.min(window.w - 12.0);
        let room = w - 32.0;
        let news: Vec<Vec<String>> = self.ready.news.clone().iter().map(|l| {
            let words = l.trim_start_matches('•').trim();
            self.ui.wrapped(words, room - 14.0, 3, body)
        }).collect();
        let lines: usize = news.iter().map(Vec::len).sum();
        let busy = self.at_work();
        let calm = match self.doc {
            Some(_) => "Your design opens again. You are asked first about what is not saved.",
            None => "Falkonda opens again in a moment.",
        };
        // As high for both, so that the buttons stay under the pointer when the work ends.
        let most = self.ui.wrapped(calm, room, 3, quiet).len();
        let fate = self.ui.wrapped(busy.unwrap_or(calm), room, 3, quiet);
        let most = most.max(fate.len());
        let list = if lines == 0 { 0.0 } else { lines as f32 * LINE + (news.len() - 1) as f32 * 4.0 + 10.0 };
        let h = 14.0 + 24.0 + 6.0 + list + 26.0 + 8.0 + most as f32 * LINE + 14.0 + 30.0 + 16.0;
        let under = self.ready.place;
        let x = (under.right() - w).min(window.w - 6.0 - w).max(6.0);
        let y = under.bottom() + 6.0;
        let area = Area::new(x, y, w, h.min(window.h - y - 6.0));
        let around = self.ui.sense(id("around the ready one"), window);
        close |= around.clicked && !self.ui.hovers(area);
        self.ui.panel(area);

        let mut rest = area.inset(16.0, 0.0);
        rest.cut_top(14.0);
        let title = text(theme::TITLE, theme::TEXT).semibold();
        self.ui.text(rest.cut_top(24.0), Side::Left, &format!("{} {version} is ready", crate::NAME), title);
        rest.cut_top(6.0);
        let mut foot = rest;
        foot.cut_bottom(16.0);
        let mut foot = foot.cut_bottom(30.0);
        for (i, point) in news.iter().enumerate() {
            rest.cut_top(if i > 0 { 4.0 } else { 0.0 });
            for (n, line) in point.iter().enumerate() {
                let mut own = rest.cut_top(LINE);
                let mark = own.cut_left(14.0);
                if n == 0 {
                    self.ui.text(mark, Side::Left, "•", quiet);
                }
                self.ui.text(own, Side::Left, line, body);
            }
        }
        if lines > 0 {
            rest.cut_top(10.0);
        }
        let label = if lines > 0 { "All that is new" } else { "What is new" };
        let wide = self.ui.width(label, body.medium());
        let place = Area { w: wide + 30.0, x: rest.x - 8.0, ..rest.cut_top(26.0) };
        let all = self.ui.button("all that is new", place, "", false);
        let mut inner = place.inset(8.0, 0.0);
        self.ui.text(inner.cut_left(wide + 2.0), Side::Left, label, body.medium());
        self.ui.icon(inner.cut_left(12.0), Icon::After, 11.0, theme::TEXT);
        rest.cut_top(8.0);
        let style = if busy.is_some() { text(theme::BODY, theme::WARNING) } else { quiet };
        for line in &fate {
            self.ui.text(rest.cut_top(LINE), Side::Left, line, style);
        }

        let label = "Restart and update";
        let wide = self.ui.width(label, body.semibold()) + 32.0;
        let restart = self.ui.main_button(label, foot.cut_right(wide)) || go;
        foot.cut_right(8.0);
        let later = self.ui.side_button("later", foot.cut_right(72.0), "Later");
        if later {
            self.ready.later = Some(version);
        }
        self.ready.is_open = !(close || later || all || restart);
        if restart {
            self.leave(Next::Renew { back: false });
        } else if all {
            self.run(Command::Newer);
        }
    }
}
