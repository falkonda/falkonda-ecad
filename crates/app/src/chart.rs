//! A large plot with several traces, for measuring in: a scale of tens where it helps, a pointer that reads
//! all of them, and the wheel to look closer.

use crate::plot::{step, thinned};
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, text};
use ecad_simulate::Unit;

/// The room for values at the left, for the words above and the numbers below.
const BESIDE: f32 = 58.0;
const ABOVE: f32 = 18.0;
const BELOW: f32 = 18.0;
/// Between two lines across, at least.
const APART: f32 = 64.0;
const ROWS: f32 = 26.0;
/// How much closer one step of the wheel goes.
const CLOSER: f64 = 1.25;

/// One line, with its colour.
pub(crate) struct Trace<'a> {
    pub color: Color,
    pub width: f32,
    pub x: &'a [f64],
    pub y: Vec<f64>,
    /// How far it goes in other cases, at the same places.
    pub band: &'a [(f64, f64)],
    /// Words at its right end.
    pub end: Option<String>,
}

/// Where along the axis one looks. Times are as they are, frequencies as powers of ten.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Along {
    pub is_tens: bool,
    pub unit: Unit,
    pub whole: [f64; 2],
    pub seen: [f64; 2],
}

impl Along {
    pub fn of(x: &[f64], unit: Unit, is_tens: bool) -> Along {
        let place = |v: f64| if is_tens { v.max(1e-30).log10() } else { v };
        let (a, b) = (x.first().copied().unwrap_or(0.0), x.last().copied().unwrap_or(1.0));
        let (a, b) = (place(a.min(b)), place(a.max(b)));
        let whole = [a, if b > a { b } else { a + 1.0 }];
        Along { is_tens, unit, whole, seen: whole }
    }

    fn place(&self, v: f64) -> f64 {
        if self.is_tens { v.max(1e-30).log10() } else { v }
    }

    fn value(&self, p: f64) -> f64 {
        if self.is_tens { 10f64.powf(p) } else { p }
    }

    /// Goes closer to a place, or further away. The place stays under the pointer.
    fn zoom(&mut self, at: f64, by: f64) {
        let span = self.whole[1] - self.whole[0];
        let [a, b] = self.seen;
        let new = ((b - a) * by).clamp(span * 1e-6, span);
        let part = (at - a) / (b - a);
        let from = (at - part * new).clamp(self.whole[0], self.whole[1] - new);
        self.seen = [from, from + new];
    }

    fn pan(&mut self, by: f64) {
        let [a, b] = self.seen;
        let by = by.clamp(self.whole[0] - a, self.whole[1] - b);
        self.seen = [a + by, b + by];
    }

    /// Lines across with their names.
    fn ticks(&self, w: f32) -> Vec<(f64, String)> {
        let [a, b] = self.seen;
        let most = f64::from((w / APART).max(2.0));
        if self.is_tens && b - a > 0.8 {
            let each = ((b - a) / most).ceil().max(1.0) as i32;
            let all = (a.ceil() as i32..=b.floor() as i32).filter(|p| p.rem_euclid(each) == 0);
            return all.map(|p| (f64::from(p), self.unit.write(10f64.powi(p)))).collect();
        }
        let (from, to) = (self.value(a), self.value(b));
        numbers(from, to, most, self.unit).into_iter().map(|(v, words)| (self.place(v), words)).collect()
    }
}

/// Easy numbers between two values, with their unit.
fn numbers(from: f64, to: f64, most: f64, unit: Unit) -> Vec<(f64, String)> {
    let each = step(to - from, most);
    let first = (from / each - 1e-6).ceil() as i64;
    let last = (to / each + 1e-6).floor() as i64;
    let far = from.abs().max(to.abs());
    // All in the unit of the largest, so that they can be compared.
    (first..=last.min(first + 60)).map(|i| i as f64 * each).map(|v| (v, shown(v, far, each, unit))).collect()
}

/// A number with so many digits as the step between two of them needs, in the prefix of the largest one.
fn shown(v: f64, far: f64, each: f64, unit: Unit) -> String {
    let symbol = unit.symbol();
    let plain = matches!(unit, Unit::Decibel | Unit::Degree | Unit::Celsius) || symbol.is_empty();
    let power = if plain || far <= 0.0 { 0 } else { ((far.log10() + 1e-9) / 3.0).floor() as i32 };
    let power = power.clamp(-6, 4);
    let k = 10f64.powi(-3 * power);
    let digits = (-(each * k).log10() - 1e-9).ceil().clamp(0.0, 9.0) as usize;
    let letter = ["a", "f", "p", "n", "µ", "m", "", "k", "M", "G", "T"][(power + 6) as usize];
    let v = v * k;
    let v = if v.abs() < 1e-12 { 0.0 } else { v };
    let gap = if symbol.is_empty() && letter.is_empty() || symbol == "°" { "" } else { " " };
    format!("{v:.digits$}{gap}{letter}{symbol}")
}

/// The part of a list of places that is seen, with one more on each side.
fn seen(x: &[f64], [from, to]: [f64; 2]) -> std::ops::Range<usize> {
    if x.len() > 1 && x[x.len() - 1] < x[0] {
        return 0..x.len();
    }
    let a = x.partition_point(|v| *v < from).saturating_sub(1);
    a..(x.partition_point(|v| *v <= to) + 1).min(x.len())
}

/// Draws it. Gives the value of the axis under the pointer. `here` is where the pointer reads another plot
/// that has the same axis.
pub(crate) fn chart(
    ui: &mut Ui,
    area: Area,
    words: &str,
    unit: Unit,
    along: &mut Along,
    traces: &[Trace],
    here: Option<f64>,
) -> Option<f64> {
    let mut rest = area;
    let (small, faint) = (text(theme::SMALL, theme::QUIET), text(theme::SMALL, theme::FAINT));
    let top = rest.cut_top(ABOVE);
    rest.cut_bottom(BELOW);
    let beside = rest.cut_left(BESIDE);
    let screen = rest;
    ui.text(Area { x: screen.x, w: screen.w, ..top }, Side::Left, words, small);
    ui.fill(screen, theme::SMALL_RADIUS, theme::GROUND);
    let is_over = ui.hovers(screen);
    let k = f64::from(screen.w);
    if let (true, Some([x, _])) = (is_over, ui.input.pointer) {
        let [a, b] = along.seen;
        let at = a + (b - a) * f64::from(x - screen.x) / k;
        if ui.input.scroll != 0.0 {
            let by = f64::from(ui.input.scroll);
            match ui.input.mods.shift {
                true => along.pan(-(b - a) * by / k),
                false => along.zoom(at, CLOSER.powf(-by / 40.0)),
            }
            ui.input.scroll = 0.0;
        }
    }
    let [from, to] = along.seen;
    let across = |p: f64| screen.x + screen.w * ((p - from) / (to - from)) as f32;
    let ends = [along.value(from), along.value(to)];

    // How high it goes in what is seen.
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for t in traces {
        let part = seen(t.x, ends);
        let bands = t.band.get(part.clone()).unwrap_or_default().iter().flat_map(|b| [b.0, b.1]);
        for v in t.y[part].iter().copied().chain(bands).filter(|v| v.is_finite()) {
            (low, high) = (low.min(v), high.max(v));
        }
    }
    if low > high {
        (low, high) = (0.0, 1.0);
    }
    if unit == Unit::Decibel {
        // Far below everything is only noise of the numbers.
        low = low.max(high - 160.0);
    }
    let least = if unit == Unit::Decibel { 1.0 } else { (1e-6 * high.abs().max(low.abs())).max(1e-12) };
    if high - low < least {
        // What stands still is a line in the middle, and not a picture of rounding.
        let far = (0.1 * high.abs()).max(least);
        (low, high) = (low - far, high + far);
    }
    let spare = 0.06 * (high - low);
    let (low, high) = (low - spare, high + spare);
    let down = |v: f64| screen.bottom() - screen.h * ((v - low) / (high - low)) as f32;

    for (p, words) in along.ticks(screen.w) {
        let x = across(p);
        ui.fill(Area::new(x - 0.5, screen.y, 1.0, screen.h), 0.0, theme::PANEL_EDGE.fade(0.6));
        let w = ui.width(&words, faint) + 1.0;
        let x = (x - w / 2.0).clamp(screen.x, (screen.right() - w).max(screen.x));
        ui.text(Area::new(x, screen.bottom() + 2.0, w, BELOW - 2.0), Side::Center, &words, faint);
    }
    for (v, words) in numbers(low, high, f64::from((screen.h / ROWS).max(1.5)), unit) {
        let y = down(v);
        let is_zero = v == 0.0;
        ui.fill(Area::new(screen.x, y - 0.5, screen.w, 1.0), 0.0, theme::PANEL_EDGE.fade(if is_zero { 1.0 } else { 0.6 }));
        ui.text(Area::new(beside.x, y - 8.0, BESIDE - 6.0, 16.0), Side::Right, &words, faint);
    }

    ui.clipped(screen, |ui| {
        for t in traces.iter().filter(|t| !t.band.is_empty()) {
            // One bar for each point of the screen.
            let part = seen(t.x, ends);
            let mut column: Option<(i32, f32, f32)> = None;
            let shade = t.color.fade(0.28);
            let draw = |ui: &mut Ui, (x, a, b): (i32, f32, f32)| {
                ui.fill(Area::new(screen.x + x as f32, a - 0.5, 1.0, b - a + 1.0), 0.0, shade);
            };
            let mut before: Option<(f32, f32, f32)> = None;
            for i in part {
                let (x, a, b) = (across(along.place(t.x[i])) - screen.x, down(t.band[i].1), down(t.band[i].0));
                // Between two points that are far apart the band goes on.
                if let Some((x0, a0, b0)) = before
                    && x - x0 > 1.0
                {
                    let first = (x0.floor() as i32 + 1).max(0);
                    for c in first..(x.floor() as i32).min(screen.w as i32 + 1) {
                        let part = (c as f32 - x0) / (x - x0);
                        draw(ui, (c, a0 + (a - a0) * part, b0 + (b - b0) * part));
                    }
                }
                before = Some((x, a, b));
                let c = x.floor() as i32;
                column = match column {
                    Some((at, low, high)) if at == c => Some((c, low.min(a), high.max(b))),
                    old => {
                        old.into_iter().for_each(|o| draw(ui, o));
                        Some((c, a, b))
                    }
                };
            }
            column.into_iter().for_each(|o| draw(ui, o));
        }
        for t in traces {
            let part = seen(t.x, ends);
            let line = thinned(part.map(|i| [across(along.place(t.x[i])), down(t.y[i].clamp(-1e30, 1e30))]));
            for pair in line.windows(2) {
                ui.line(pair[0], pair[1], t.width, t.color);
            }
        }
        let mut taken: Vec<f32> = Vec::new();
        for (t, words) in traces.iter().filter_map(|t| Some((t, t.end.as_ref()?))) {
            let part = seen(t.x, ends);
            let Some(v) = t.y.get(part.end.saturating_sub(1)) else { continue };
            let y = down(*v).clamp(screen.y + 8.0, screen.bottom() - 8.0);
            if taken.iter().any(|o| (o - y).abs() < 13.0) {
                continue;
            }
            taken.push(y);
            let style = text(theme::SMALL, t.color.on(theme::GROUND));
            let w = ui.width(words, style) + 6.0;
            let place = Area::new(screen.right() - w - 4.0, y - 8.0, w, 16.0);
            ui.fill(place, theme::SMALL_RADIUS, theme::GROUND.fade(0.8));
            ui.text(place, Side::Center, words, style);
        }
    });

    let own = ui.input.pointer.filter(|_| is_over).map(|[x, _]| from + (to - from) * f64::from(x - screen.x) / k);
    if let Some(p) = own.or(here.map(|v| along.place(v))).filter(|p| (from..=to).contains(p)) {
        let x = across(p);
        ui.fill(Area::new(x - 0.5, screen.y, 1.0, screen.h), 0.0, theme::CONTROL);
        for t in traces.iter().filter(|t| t.end.is_none()) {
            let Some(v) = at(t.x, &t.y, along.value(p), along.is_tens) else { continue };
            let y = down(v);
            for (r, color) in [(5.0, theme::GROUND), (3.25, t.color)] {
                ui.fill(Area::new(x - r, y - r, 2.0 * r, 2.0 * r), r, color);
            }
        }
    }
    own.map(|p| along.value(p))
}

/// The value at a place between two points.
pub(crate) fn at(x: &[f64], y: &[f64], p: f64, is_tens: bool) -> Option<f64> {
    let is_down = x.len() > 1 && x[x.len() - 1] < x[0];
    let next = x.partition_point(|v| if is_down { *v > p } else { *v < p });
    match (next.checked_sub(1), y.get(next)) {
        (Some(a), Some(b)) => {
            let part = match is_tens && x[a] > 0.0 {
                true => (p / x[a]).ln() / (x[next] / x[a]).ln(),
                false => (p - x[a]) / (x[next] - x[a]),
            };
            Some(y[a] + (b - y[a]) * part)
        }
        (Some(a), None) => y.get(a).copied(),
        (None, b) => b.copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_on_a_scale_have_one_prefix() {
        let words = |a, b, unit| numbers(a, b, 4.5, unit).into_iter().map(|n| n.1).collect::<Vec<_>>();
        assert_eq!(words(0.0, 0.85, Unit::VOLT), ["0 mV", "200 mV", "400 mV", "600 mV", "800 mV"]);
        assert_eq!(words(-1.5, 1.5, Unit::VOLT), ["-1 V", "0 V", "1 V"]);
        assert_eq!(words(-41.0, 1.0, Unit::Decibel), ["-40 dB", "-30 dB", "-20 dB", "-10 dB", "0 dB"]);
        assert_eq!(words(4.95, 5.05, Unit::VOLT)[0], "4.95 V");
    }

    #[test]
    fn tens_are_named_and_zoom_keeps_its_place() {
        let mut along = Along::of(&[1.0, 1e6], Unit::HERTZ, true);
        assert_eq!(along.ticks(900.0).len(), 7);
        along.zoom(3.0, 0.5);
        assert_eq!(along.seen, [1.5, 4.5]);
        along.pan(100.0);
        assert_eq!(along.seen, [3.0, 6.0]);
        along.zoom(3.0, 100.0);
        assert_eq!(along.seen, along.whole);
    }

    #[test]
    fn values_between_points_are_read() {
        assert_eq!(at(&[0.0, 1.0], &[0.0, 2.0], 0.5, false), Some(1.0));
        assert_eq!(at(&[1.0, 100.0], &[0.0, 2.0], 10.0, true), Some(1.0));
        // A sweep can go down.
        assert_eq!(at(&[2.0, 1.0, 0.0], &[4.0, 2.0, 0.0], 1.5, false), Some(3.0));
        assert_eq!(at(&[], &[], 1.0, false), None);
    }
}
