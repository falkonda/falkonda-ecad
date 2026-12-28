//! New versions of the app itself: the page about them, and restarting into one. The work is done by
//! `ecad-renew`.

use crate::app::{App, Request};
use crate::input::Key;
use crate::question::Next;
use crate::start;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, id, text};
use crate::window::Error;
use ecad_renew::{FALKONDA, Place, Release, Renewal, Step, Version, plain};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

/// Where one gets it by hand.
const DOWNLOADS: &str = "https://github.com/falkonda/falkonda-ecad/releases/latest";
const LINE: f32 = 19.0;

/// The page while it is open.
#[derive(Default)]
pub(crate) struct Newer {
    /// What was read from the disk, and for which step.
    known: Option<(Step, Known)>,
}

#[derive(Clone)]
struct Known {
    before: Option<Version>,
    news: Option<Release>,
    looked: Option<u64>,
    left: Option<Version>,
}

impl Known {
    fn of(renewal: &Renewal) -> Known {
        let place = &renewal.place;
        Known { before: place.before(), news: place.news(), looked: renewal.looked(), left: renewal.left() }
    }
}

/// All of it is here. What comes now, checking and unpacking, has no share that could be told.
fn is_here(share: f32) -> bool {
    share >= 0.995
}

fn on_its_way(share: f32) -> String {
    match is_here(share) {
        true => "All of it is here. Checking and unpacking it.".to_owned(),
        false => format!("{:.0} % is here.", (share * 100.0).floor()),
    }
}

/// Begins to look for new versions, if this is an installed Falkonda.
pub fn begin(alone: bool, wake: Arc<dyn Fn() + Send + Sync>) -> Option<Renewal> {
    Some(Renewal::new(FALKONDA, ecad_renew::installed()?, alone, wake))
}

/// To be called when the window is gone, by the process that watched over it. A new version that never
/// got as far as a window is taken back, and the one before opens with the same `args`. For any
/// program that renews itself.
pub fn settle(place: Option<&Place>, end: Result<(), Error>, args: &[OsString]) -> Result<(), Error> {
    let Some(place) = place.filter(|p| p.is_proving() && !start::is_watched()) else { return end };
    let Err(why) = end else {
        place.is_proven();
        return Ok(());
    };
    // Whatever it was, it is written down before the program that knows it is gone.
    start::keep(&why.to_string());
    match place.go_back(false) {
        Ok(_) => Ok(place.open(&args.iter().map(OsString::as_os_str).collect::<Vec<_>>())?),
        Err(_) => Err(why),
    }
}

/// How long ago something was, in the largest unit that still says something.
pub(crate) fn ago(seconds: u64) -> String {
    /// In minutes.
    const DAY: u64 = 24 * 60;
    let (n, unit) = match seconds / 60 {
        0 => return "just now".to_owned(),
        m if m < 60 => (m, "minute"),
        m if m < 48 * 60 => (m / 60, "hour"),
        m if m < 14 * DAY => (m / DAY, "day"),
        m if m < 60 * DAY => (m / DAY / 7, "week"),
        m if m < 730 * DAY => (m / DAY / 30, "month"),
        m => (m / DAY / 365, "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// What happens with a new version, for as long as there is none.
fn how() -> (String, Vec<String>) {
    let lines = [
        "• It is fetched while you work, and nothing changes until you restart.",
        "• Your designs and settings stay. You are asked about what is not saved.",
        "• This version is kept. If the new one does not open, this one comes back.",
    ];
    ("When there is a new one".to_owned(), lines.map(str::to_owned).to_vec())
}

/// What the main button of the page does.
#[derive(Clone, Copy, PartialEq)]
enum Main {
    Look,
    Fetch,
    Restart,
    Download,
}

impl App {
    pub fn is_newer_open(&self) -> bool {
        self.newer.is_some()
    }

    pub(crate) fn open_newer(&mut self) {
        self.palette = None;
        (self.about_open, self.prefs_open) = (false, false);
        self.newer = Some(Newer::default());
    }

    /// The version that waits for a restart.
    pub(crate) fn waiting(&self) -> Option<Version> {
        match self.renewal.as_ref()?.step() {
            Step::Ready(r) => Some(r.version),
            _ => None,
        }
    }

    /// What stands beside "New versions" on the start screen.
    pub(crate) fn newer_note(&self) -> String {
        let own = crate::whole().unwrap_or(env!("CARGO_PKG_VERSION"));
        match self.renewal.as_ref().map(Renewal::step) {
            Some(Step::Ready(r)) => format!("{} is ready", r.version),
            Some(Step::Found(r)) => format!("{} is out", r.version),
            Some(Step::Coming(_, share)) if is_here(share) => "Unpacking".to_owned(),
            Some(Step::Coming(_, share)) => format!("{:.0} %", (share * 100.0).floor()),
            _ => own.to_owned(),
        }
    }

    /// Goes to the version that is ready, or back to the one before. Everything is saved, or
    /// nobody wants it.
    pub(crate) fn restart(&mut self, back: bool) {
        let Some(renewal) = &self.renewal else { return };
        let file = self.doc.as_ref().and_then(|d| std::path::absolute(&d.path).ok());
        let done = match back {
            true => renewal.place.go_back(true),
            false => renewal.install(file.as_deref()),
        };
        match done {
            Ok(_) => self.requests.push(Request::Restart { file, back }),
            Err(e) => self.tell(e.to_string(), true),
        }
    }

    pub(crate) fn show_newer(&mut self, window: Area) {
        let Some(mut page) = self.newer.take() else { return };
        self.ui.covered = true;
        self.ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        let (mut close, mut go) = (false, false);
        for key in std::mem::take(&mut self.ui.input.keys) {
            close |= key == Key::Escape;
            go |= key == Key::Enter;
        }
        let (w, h) = (520.0f32.min(window.w - 24.0), 460.0f32.min(window.h - 16.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        let around = self.ui.sense(id("around the new versions"), window);
        close |= around.clicked && !self.ui.hovers(area);
        self.ui.panel(area);

        let step = self.renewal.as_ref().map(Renewal::step);
        if let (Some(renewal), Some(step)) = (&self.renewal, &step)
            && page.known.as_ref().is_none_or(|(s, _)| s != step)
        {
            page.known = Some((step.clone(), Known::of(renewal)));
        }
        let known = page.known.as_ref().map(|(_, k)| k.clone());
        let before = known.as_ref().and_then(|k| k.before);
        let looked = known.as_ref().and_then(|k| k.looked);
        let left = known.as_ref().and_then(|k| k.left);

        let title = text(theme::TITLE, theme::TEXT).semibold();
        let body = text(theme::BODY, theme::TEXT);
        let quiet = text(theme::BODY, theme::QUIET);
        let mut rest = area.inset(24.0, 18.0);
        self.ui.text(rest.cut_top(24.0), Side::Left, "New versions", title);
        rest.cut_top(6.0);
        let own = env!("CARGO_PKG_VERSION");
        let (says, more, main, new) = match &step {
            None => (
                format!("This is Falkonda {own}"),
                "It was not installed here, so it can't renew itself. The newest one is on its page."
                    .to_owned(),
                Some((Main::Download, "Open the page".to_owned())),
                None,
            ),
            Some(Step::Quiet) => (
                format!("This is Falkonda {own}"),
                match (left, looked) {
                    (Some(v), _) => format!("You are back from {v}, so that one only comes when you look for it."),
                    (_, Some(s)) => format!("Looked for a new one {}.", ago(s)),
                    _ => "Nobody has looked for a new one yet.".to_owned(),
                },
                Some((Main::Look, "Look now".to_owned())),
                None,
            ),
            Some(Step::Looking) => {
                (format!("This is Falkonda {own}"), "Looking for a new one…".to_owned(), None, None)
            }
            Some(Step::Newest) => (
                format!("Falkonda {own} is the newest version"),
                looked.map_or(String::new(), |s| format!("Looked {}.", ago(s))),
                Some((Main::Look, "Look again".to_owned())),
                None,
            ),
            Some(Step::Found(r)) => (
                format!("Falkonda {} is out", r.version),
                format!("You have {own}. The new one is {} MB.", (r.bytes / 1_000_000).max(1)),
                Some((Main::Fetch, "Get it".to_owned())),
                Some(r),
            ),
            Some(Step::Coming(r, share)) => (
                format!("Falkonda {} is on its way", r.version),
                format!("{} You can go on with your work.", on_its_way(*share)),
                None,
                Some(r),
            ),
            Some(Step::Ready(r)) => (
                format!("Falkonda {} is ready", r.version),
                format!("You have {own}. Restarting takes a moment, and your design opens again."),
                Some((Main::Restart, format!("Restart into {}", r.version))),
                Some(r),
            ),
            Some(Step::Failed { why, .. }) => (
                format!("This is Falkonda {own}"),
                if why.ends_with('?') { why.clone() } else { format!("{why}.") },
                Some((Main::Look, "Try again".to_owned())),
                None,
            ),
        };
        self.ui.text(rest.cut_top(22.0), Side::Left, &says, body.medium());
        let failed = matches!(step, Some(Step::Failed { .. }));
        let style = if failed { text(theme::BODY, theme::WARNING) } else { quiet };
        self.ui.paragraph(rest.cut_top(38.0), &more, LINE, style);
        // How long looking and unpacking take, nobody knows. A full line would say that it is finished.
        let line = match &step {
            Some(Step::Looking) => Some(None),
            Some(Step::Coming(_, share)) => Some(Some(*share).filter(|s| !is_here(*s))),
            _ => None,
        };
        if let Some(share) = line {
            let line = rest.cut_top(3.0);
            match share {
                Some(share) => self.ui.done_line(line, share),
                None => {
                    self.ui.moving_line(line, self.now);
                    self.ui.moving = true;
                }
            }
            rest.cut_top(9.0);
        }

        let mut foot = rest.cut_bottom(34.0);
        rest.cut_bottom(14.0);
        let mut set = None;
        if self.renewal.is_some() {
            let small = text(theme::SMALL, theme::QUIET);
            let why = "Every few hours it asks GitHub for the newest version, and tells nothing about you or \
                your designs. You decide when to restart.";
            let mut place = rest.cut_bottom(36.0);
            place.cut_left(24.0);
            self.ui.paragraph(place, why, 17.0, small);
            let on = self.prefs.renew;
            if self.ui.check("renew", rest.cut_bottom(28.0), "Get new versions automatically", on) {
                set = Some(!on);
            }
            rest.cut_bottom(10.0);
        }

        // What is new in the one that waits, or else in the one of now. Without that, what happens.
        let news = new.cloned().or_else(|| known.and_then(|k| k.news));
        let news = news.map(|n| (format!("What is new in {}", n.version), plain(&n.notes)));
        let news = news.filter(|(_, lines)| !lines.is_empty());
        let news = news.or_else(|| self.renewal.as_ref().map(|_| how()));
        if let Some((head, lines)) = news {
            self.ui.text(rest.cut_top(24.0), Side::Left, &head, quiet.medium());
            rest.cut_top(2.0);
            self.ui.scrolled("news", rest, |ui, at| {
                let mut below = Area { h: 1e5, ..at };
                for line in lines {
                    if line.is_empty() {
                        below.cut_top(8.0);
                        continue;
                    }
                    let used = ui.paragraph(Area { h: 200.0, ..below }, &line, LINE, body);
                    below.cut_top(used + 4.0);
                }
                below.y - at.y
            });
        }

        let bold = body.semibold();
        if let Some((what, label)) = main {
            let place = foot.cut_right(self.ui.width(&label, bold) + 32.0);
            foot.cut_right(8.0);
            if self.ui.main_button(&label, place) || go {
                match (what, &self.renewal) {
                    (Main::Look, Some(r)) => r.look(),
                    (Main::Fetch, Some(r)) => r.fetch(),
                    (Main::Restart, _) => {
                        close = true;
                        self.leave(Next::Renew { back: false });
                    }
                    _ => self.requests.push(Request::Show(PathBuf::from(DOWNLOADS))),
                }
            }
        }
        close |= self.ui.side_button("close the new versions", foot.cut_right(80.0), "Close");
        if let Some(before) = before {
            let label = format!("Go back to {before}");
            let place = foot.cut_left(self.ui.width(&label, bold) + 32.0);
            if self.ui.side_button("version before", place, &label) {
                close = true;
                self.leave(Next::Renew { back: true });
            }
        }
        if let Some(on) = set {
            let prefs = crate::prefs::Prefs { renew: on, ..self.prefs.clone() };
            self.set_prefs(prefs);
            self.requests.push(Request::Prefs);
        }
        if !close {
            self.newer = Some(page);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ago, on_its_way};

    #[test]
    fn the_unit_grows_with_the_time() {
        let days = |n: u64| ago(n * 24 * 3600);
        assert_eq!([ago(20), ago(60), ago(47 * 3600)], ["just now", "1 minute ago", "47 hours ago"]);
        assert_eq!([days(2), days(13), days(14)], ["2 days ago", "13 days ago", "2 weeks ago"]);
        assert_eq!([days(60), days(729), days(730)], ["2 months ago", "24 months ago", "2 years ago"]);
    }

    #[test]
    fn everything_is_never_told_before_the_end() {
        assert_eq!(on_its_way(0.0), "0 % is here.");
        assert_eq!(on_its_way(0.994), "99 % is here.");
        assert_eq!(on_its_way(1.0), "All of it is here. Checking and unpacking it.");
    }
}
