//! The sun on a panel and the cells of a running board: how strong it shines and how late it is, how full a
//! cell is and how long it lasts. A small battery stands beside each cell on the board, a sun beside a panel.

use super::Live;
use super::list::{STEP, head};
use crate::app::App;
use crate::document::Document;
use crate::theme;
use crate::ui::{Area, Side, Ui, id, text};
use ecad_bench::{Feel, Store, amps, three};
use ecad_board::Layer;
use std::f32::consts::TAU;

/// The names of what the simulation lets one set there.
const SUN: &str = "Sun at noon";
const HOUR: &str = "Hour";
const CHARGE: &str = "Charge";
const TIME: &str = "Time runs";
/// What a click sets: the words, watts for each square metre at noon, the hour, and how fast time goes. The
/// night is that of the hour, so the sun of the day before stays.
const SKIES: [(&str, Option<f64>, f64, f64); 4] = [
    ("Night", None, 0.0, 1.0),
    ("Clouds", Some(150.0), 12.0, 1.0),
    ("Full sun", Some(1000.0), 12.0, 1.0),
    ("A whole day", Some(1000.0), 5.0, 3600.0),
];
/// A battery on the board and one in the list, in points.
const LARGE: [f32; 2] = [30.0, 14.0];
const SMALL: [f32; 2] = [22.0, 10.0];
const AWAY: f32 = 8.0;
/// The size of a sun, and its rays.
const DISC: f32 = 6.0;
const RAYS: usize = 8;
/// Below that a battery is nearly empty, in percent.
const LOW: f64 = 10.0;

/// Whether this is set in the parts of the list that are here.
pub(super) fn is_around(feel: &Feel) -> bool {
    [SUN, HOUR, CHARGE, TIME].contains(&feel.name)
}

/// `13:30`.
pub(super) fn clock(hours: f64) -> String {
    let minutes = (hours * 60.0).round() as u32 % 1440;
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

/// How fast time goes, for the sun and the charge.
pub(super) fn pace(times: f64) -> String {
    match times {
        t if t < 1.5 => "As in life".to_owned(),
        t if t < 59.5 => format!("1 s is {t:.0} s"),
        t if t < 3570.0 => format!("1 s is {:.0} min", t / 60.0),
        t => format!("1 s is {:.0} h", t / 3600.0),
    }
}

/// How long something goes on.
fn long(hours: f64) -> String {
    let of = |n: f64, one: &str| {
        let words = three(n);
        format!("{words} {one}{}", if words == "1" { "" } else { "s" })
    };
    match hours {
        h if h < 1.0 => of((h * 60.0).ceil(), "minute"),
        h if h < 48.0 => of((h * 10.0).round() / 10.0, "hour"),
        h if h < 24.0 * 90.0 => of((h / 24.0).round(), "day"),
        h if h < 24.0 * 700.0 => of((h / 24.0 / 30.4).round(), "month"),
        h => of((h / 24.0 / 36.5).round() / 10.0, "year"),
    }
}

/// What a cell does, in one or two sentences.
fn does(s: &Store) -> String {
    let current = amps(s.amps.abs());
    match (s.amps < 0.0, s.hours) {
        _ if s.over == 0.0 => String::new(),
        _ if s.amps.abs() < 1e-7 => "Nothing goes in or out.".to_owned(),
        (true, Some(h)) => format!("Fills with {current}. Full in {} if this goes on.", long(h)),
        (true, None) => format!("Fills with {current}."),
        (false, Some(h)) => format!("Gives {current} on average. Lasts {} like this.", long(h)),
        (false, None) => format!("Gives {current} on average."),
    }
}

/// Draws a battery that is filled up to a part, with a mark if it is being filled.
fn battery(ui: &mut Ui, [x, y]: [f32; 2], [w, h]: [f32; 2], s: &Store) {
    let part = (s.charge / 100.0).clamp(0.0, 1.0) as f32;
    ui.fill(Area::new(x + w, y + h * 0.3, h * 0.18, h * 0.4), 0.0, theme::CONTROL);
    ui.frame(Area::new(x, y, w, h), 2.0, theme::PANEL, theme::CONTROL);
    let color = if s.charge < LOW { theme::WARNING } else { theme::TEXT };
    let room = Area::new(x, y, w, h).inset(2.5, 2.5);
    ui.fill(Area { w: (room.w * part).max(1.0), ..room }, 0.5, color);
    if s.amps < 0.0 && s.charge < 99.5 {
        // An arrow into it.
        let (ax, ay, r) = (x - h * 0.55, y + h / 2.0, h * 0.28);
        ui.line([ax - r, ay - r], [ax, ay], 1.5, theme::TEXT);
        ui.line([ax - r, ay + r], [ax, ay], 1.5, theme::TEXT);
    }
}

/// Draws a sun as strong as it shines, from 0 to 1.
fn sun(ui: &mut Ui, [x, y]: [f32; 2], strong: f32) {
    let far = DISC * 2.1;
    ui.fill(Area::new(x - far, y - far, 2.0 * far, 2.0 * far), far, theme::PANEL);
    let color = if strong > 0.0 { theme::TEXT.fade(0.35 + 0.65 * strong) } else { theme::CONTROL };
    let disc = Area::new(x - DISC, y - DISC, 2.0 * DISC, 2.0 * DISC).inset(1.5, 1.5);
    if strong > 0.0 {
        ui.fill(disc, DISC, color);
        for k in 0..RAYS {
            let (sin, cos) = (k as f32 / RAYS as f32 * TAU).sin_cos();
            let at = |r: f32| [x + sin * r, y + cos * r];
            ui.line(at(DISC + 0.5), at(DISC + 1.0 + 4.0 * strong), 1.4, color);
        }
    } else {
        ui.frame(disc, DISC, theme::PANEL, color);
    }
}

/// How strong the sun shines now, as a part of the strongest.
fn strength(noon: f64, hour: f64) -> f32 {
    let high = ((hour - 6.0) / 12.0 * std::f64::consts::PI).sin().max(0.0);
    (noon / 1000.0 * high).sqrt() as f32
}

impl Live {
    fn felt_as(&self, name: &str) -> Option<(usize, u32, f64)> {
        let mut own = (0..).zip(&self.shown.feels);
        own.find(|(_, f)| f.1.name == name).map(|(i, f)| (i, f.0, f.1.value))
    }

    /// The sun, if there is a panel, and the cells.
    pub(super) fn around(&mut self, ui: &mut Ui, doc: &Document, at: Area, y: &mut f32) {
        let feels = self.shown.feels.clone();
        let value = |live: &Live, name: &str| live.felt_as(name).map(|f| f.2);
        let time = self.felt_as(TIME);
        let mut pace = |live: &mut Live, ui: &mut Ui, y: &mut f32| {
            if let Some((i, ..)) = time {
                live.around_row(ui, doc, at, y, &feels, i, "Time goes");
            }
        };
        if let (Some(noon), Some(hour)) = (value(self, SUN), value(self, HOUR)) {
            let mut row = Area::new(at.x, *y, at.w, 0.0).inset(14.0, 0.0);
            head(ui, at, y, "Sun on the panel");
            (row.y, row.h) = (*y - theme::ROW, theme::ROW);
            ui.text(row, Side::Right, &clock(hour), text(theme::SMALL, theme::TEXT));
            let times = time.map_or(1.0, |t| t.2);
            let is_night = strength(1000.0, hour) == 0.0;
            let lit = match (times > 1.5, is_night) {
                (true, _) => Some(3),
                (false, true) => Some(0),
                _ if noon < 400.0 => Some(1),
                _ if noon > 990.0 && (11.0..13.0).contains(&hour) => Some(2),
                _ => None,
            };
            let row = Area::new(at.x, *y, at.w, theme::BUTTON).inset(14.0, 0.0);
            *y += theme::BUTTON + 6.0;
            let words = SKIES.map(|s| s.0);
            let w = row.w / words.len() as f32;
            for (k, words) in words.iter().enumerate() {
                self.mark(ui, (*words).to_owned(), Area { x: row.x + w * k as f32, w, ..row });
            }
            if let Some(k) = super::list::choice(ui, row, "sky", &words, lit) {
                let (_, noon, hour, times) = SKIES[k];
                for (name, value) in [(SUN, noon), (HOUR, Some(hour)), (TIME, Some(times))] {
                    if let (Some((i, ..)), Some(value)) = (self.felt_as(name), value) {
                        self.feel(doc, i, value);
                    }
                }
            }
            for (name, words) in [(SUN, "Strength at noon"), (HOUR, "Time of day")] {
                if let Some((i, ..)) = self.felt_as(name) {
                    self.around_row(ui, doc, at, y, &feels, i, words);
                }
            }
            pace(self, ui, y);
        }
        let stores = self.shown.stores.clone();
        if stores.is_empty() {
            return;
        }
        head(ui, at, y, if stores.len() > 1 { "Batteries" } else { "Battery" });
        let mut charges = (0..).zip(&feels).filter(|(_, f)| f.1.name == CHARGE).map(|(i, _)| i);
        for s in &stores {
            let part = &doc.board.footprints[s.part as usize];
            let mut row = Area::new(at.x, *y, at.w, theme::ROW).inset(14.0, 0.0);
            *y += theme::ROW;
            let sign = row.cut_left(SMALL[0] + 24.0);
            battery(ui, [sign.x + 10.0, sign.y + (sign.h - SMALL[1]) / 2.0], SMALL, s);
            let (body, small) = (text(theme::BODY, theme::TEXT), text(theme::SMALL, theme::QUIET));
            let full = format!("{:.0} % full", s.charge);
            ui.text(row.cut_right(80.0), Side::Right, &full, body.semibold());
            let used = ui.text(row, Side::Left, part.reference(), body);
            row.cut_left(used + 8.0);
            ui.text(row, Side::Left, part.value(), small);
            let words = does(s);
            if !words.is_empty() {
                let place = Area::new(at.x + 14.0, *y, at.w - 28.0, 1e4);
                *y += ui.paragraph(place, &words, STEP, small);
            }
            if let Some(i) = charges.next() {
                self.around_row(ui, doc, at, y, &feels, i, "Charge");
            }
        }
        if self.felt_as(SUN).is_none() {
            pace(self, ui, y);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn around_row(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        at: Area,
        y: &mut f32,
        feels: &[(u32, Feel)],
        i: usize,
        words: &str,
    ) {
        let bar = Area::new(at.x + at.w / 2.0, *y, at.w / 2.0 - 14.0, theme::ROW);
        let part = doc.board.footprints[feels[i].0 as usize].reference();
        self.mark(ui, format!("feel {part}.{}", feels[i].1.name), bar);
        self.feel_row(ui, doc, at, y, feels, &[i], [words, ""]);
    }
}

impl App {
    /// Draws a battery beside each cell on the board and a sun beside the panel, and what they give.
    pub(super) fn draw_around(&mut self, doc: &Document, live: &Live, design: Area) {
        let side = |app: &App, part: u32| {
            let own = doc.board.footprints.get(part as usize);
            let is_seen = own.is_some_and(|f| (f.side == Layer::B_CU) == app.camera.flipped());
            is_seen.then(|| app.on_screen(doc.body(part)))
        };
        // Below the part, and seen also where the board fills the window.
        let below = |body: Area, w: f32, h: f32| {
            let (x, y) = (body.x + (body.w - w) / 2.0, body.bottom() + AWAY);
            let y = if y + h > design.bottom() { body.bottom() - h - AWAY } else { y };
            [x.min(design.right() - w).max(design.x), y]
        };
        for s in &live.shown.stores {
            let Some(body) = side(self, s.part) else { continue };
            let [x, y] = below(body, LARGE[0] + 70.0, LARGE[1]);
            self.ui.clipped(design, |ui| {
                super::tag(ui, [x + LARGE[0] + 6.0, y - 4.0], "", &format!("{:.0} %", s.charge));
                battery(ui, [x, y], LARGE, s);
            });
        }
        if let (Some((_, part, noon)), Some((_, _, hour))) = (live.felt_as(SUN), live.felt_as(HOUR)) {
            let Some(body) = side(self, part) else { return };
            let far = DISC * 2.1;
            let [x, y] = below(body, 2.0 * far + 50.0, 2.0 * far);
            self.ui.clipped(design, |ui| {
                super::tag(ui, [x + 2.0 * far + 4.0, y + 2.0], "", &clock(hour));
                sun(ui, [x + far, y + far], strength(noon, hour));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_a_cell_does() {
        let s = Store { part: 0, charge: 50.0, amps: 8e-4, over: 60.0, hours: Some(1562.0) };
        assert_eq!(does(&s), "Gives 800 µA on average. Lasts 65 days like this.");
        let fills = Store { amps: -0.12, hours: Some(10.42), ..s };
        assert_eq!(does(&fills), "Fills with 120 mA. Full in 10.4 hours if this goes on.");
        assert_eq!(does(&Store { hours: None, ..s }), "Gives 800 µA on average.");
    }

    #[test]
    fn says_the_time() {
        assert_eq!([13.5, 0.0, 23.999].map(clock), ["13:30", "0:00", "0:00"]);
        assert_eq!([1.0, 60.0, 3600.0].map(pace), ["As in life", "1 s is 1 min", "1 s is 1 h"]);
    }
}
