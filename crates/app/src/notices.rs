//! The notices of everybody whose work is in the program, as a list to read. They come from
//! `NOTICES.txt`, which `cargo run -p xtask -- notices` makes.

use crate::app::App;
use crate::input::Key;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, id, text};

pub const NOTICES: &str = include_str!("../../../NOTICES.txt");

const STEP: f32 = 17.0;
/// Small letters in a line. Lines are only counted, because measuring them all takes too long.
const LETTERS: f32 = 112.0;

struct Row {
    text: String,
    is_head: bool,
}

/// The lines of the page while it is open.
pub struct Notices(Vec<Row>);

impl Default for Notices {
    fn default() -> Notices {
        let mut rows = Vec::new();
        let is_rule = |line: &str| line.len() > 20 && line.chars().all(|c| c == '=');
        let mut lines = NOTICES.lines().peekable();
        while let Some(line) = lines.next() {
            // A heading stands between two rules.
            if is_rule(line) {
                let Some(head) = lines.next() else { break };
                if lines.peek().is_some_and(|l| is_rule(l)) {
                    lines.next();
                }
                rows.push(Row { text: head.to_owned(), is_head: true });
            } else {
                rows.extend(broken(line).into_iter().map(|text| Row { text, is_head: false }));
            }
        }
        Notices(rows)
    }
}

/// A line in pieces that fit, each as far in as the first.
fn broken(line: &str) -> Vec<String> {
    let line = line.replace('\t', "    ");
    let start = &line[..line.len() - line.trim_start().len()];
    let width = |text: &str| -> f32 {
        let of = |c: char| match c {
            c if !c.is_ascii() => 1.9,
            c if c.is_uppercase() || matches!(c, '-' | '*' | '@') => 1.35,
            _ => 1.0,
        };
        text.chars().map(of).sum()
    };
    if width(&line) <= LETTERS {
        return vec![line];
    }
    let mut out = vec![start.to_owned()];
    let mut used = width(start);
    for word in line.split_whitespace() {
        let more = width(word) + 1.0;
        if used + more > LETTERS && used > width(start) {
            out.push(start.to_owned());
            used = width(start);
        }
        if let Some(last) = out.last_mut() {
            if last.len() > start.len() {
                last.push(' ');
            }
            last.push_str(word);
        }
        used += more;
    }
    out
}

impl App {
    pub fn are_notices_open(&self) -> bool {
        self.notices.is_some()
    }

    pub(crate) fn show_notices(&mut self, window: Area) {
        let Some(notices) = self.notices.take() else { return };
        self.ui.covered = true;
        self.ui.fill(window, 0.0, Color::hex(0).fade(0.45));
        let (w, h) = (760.0f32.min(window.w - 24.0), 720.0f32.min(window.h - 16.0));
        let area = Area::new((window.w - w) / 2.0, ((window.h - h) * 0.4).max(8.0), w, h);
        let mut close = false;
        let page = (h - 130.0).max(STEP);
        for key in std::mem::take(&mut self.ui.input.keys) {
            let by = match key {
                Key::Escape | Key::Enter => {
                    close = true;
                    0.0
                }
                Key::Up => -3.0 * STEP,
                Key::Down => 3.0 * STEP,
                Key::PageUp => -page,
                Key::PageDown | Key::Space => page,
                Key::Home => f32::NEG_INFINITY,
                Key::End => f32::INFINITY,
                _ => 0.0,
            };
            self.ui.scroll_by("notices", by);
        }
        let around = self.ui.sense(id("around the notices"), window);
        close |= around.clicked && !self.ui.hovers(area);
        self.ui.panel(area);
        let mut rest = area.inset(24.0, 20.0);
        let mut foot = rest.cut_bottom(34.0);
        rest.cut_bottom(12.0);
        let title = text(theme::LARGE, theme::TEXT).semibold();
        self.ui.text(rest.cut_top(28.0), Side::Left, "Notices of others", title);
        rest.cut_top(8.0);
        self.ui.scrolled("notices", rest, |ui, at| {
            let first = ((rest.y - at.y) / STEP).max(0.0) as usize;
            let seen = (rest.h / STEP) as usize + 2;
            for (i, row) in notices.0.iter().enumerate().skip(first).take(seen) {
                let style = text(theme::SMALL, theme::QUIET);
                let head = text(theme::BODY, theme::TEXT).semibold();
                let y = at.y + (i as f32 + 0.5) * STEP;
                ui.plain(at.x, y, &row.text, if row.is_head { head } else { style });
            }
            notices.0.len() as f32 * STEP
        });
        close |= self.ui.main_button("Back", foot.cut_right(90.0));
        if !close {
            self.notices = Some(notices);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_lines_are_broken_and_nothing_is_lost() {
        let rows = Notices::default().0;
        assert!(rows.iter().any(|r| r.is_head && r.text == "KiCad"));
        assert!(rows.iter().all(|r| r.is_head || r.text.chars().count() < 300));
        let words = |text: &str| text.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let shown: Vec<String> = rows.iter().flat_map(|r| words(&r.text)).collect();
        let is_rule = |w: &String| w.len() > 20 && w.chars().all(|c| c == '=');
        let all: Vec<String> = words(NOTICES).into_iter().filter(|w| !is_rule(w)).collect();
        assert_eq!(shown.len(), all.len());
        assert!(shown == all);
    }
}
