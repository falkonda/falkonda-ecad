//! How quiet a supply is: what a chip has of it at each frequency, and what a switching regulator
//! leaves on it.

use crate::plot::{self, GAP, LINE, Plot, seconds, volts};
use crate::power::row;
use crate::theme::{self, Color};
use crate::ui::{Area, Side, Ui, text};
use ecad_bench::{ABOVE, Cause, Change, During, Hum, Noise, Quiet, Ripple, amps, three};

/// How many turns of a regulator are drawn.
const TURNS: usize = 2;
/// Around a trace, as a part of its height.
const SPARE: f64 = 0.15;
/// A scale of ohms has at least so many powers of ten.
const LEAST: f64 = 1.0;
/// Ripple below this part of a supply is not worth a plot.
const FAINT: f64 = 1e-3;

fn ohms(ohms: f64) -> String {
    amps(ohms).replace('A', "Ω")
}

fn hertz(hertz: f64) -> String {
    match hertz {
        h if h >= 0.9995e9 => format!("{} GHz", three(h * 1e-9)),
        h if h >= 0.9995e6 => format!("{} MHz", three(h * 1e-6)),
        h => format!("{} kHz", three(h * 1e-3)),
    }
}

/// A power of ten below a plot, where every other one has room. Only the last one has the unit.
fn tick(power: f64, last: f64) -> String {
    let words = hertz(10f64.powf(power));
    if power + 2.0 > last + 1e-6 { words } else { words.replace("Hz", "").replace(' ', "") }
}

/// The supply that a net belongs to, or that a chip on that net lives from.
pub(crate) fn of(noise: &Noise, net: ecad_board::NetId) -> Option<&Hum> {
    let own = noise.supplies.iter().find(|s| s.net == net);
    own.or_else(|| noise.supplies.iter().find(|s| s.chips.iter().any(|c| c.net == net)))
}

/// How far a chip is from what it should have. More than 1 is too much.
fn share(c: &Quiet) -> f64 {
    c.worst.1 / c.wanted
}

/// The chip on a supply that is furthest from what it should have.
pub(crate) fn worst(hum: &Hum) -> Option<&Quiet> {
    hum.chips.iter().max_by(|a, b| share(a).total_cmp(&share(b)))
}

/// What a click on it asks for.
pub(crate) enum Asked {
    Part(u32),
    /// Other values for the capacitors that are there.
    Values(Vec<Change>),
}

/// The impedance over the frequency, both in powers of ten.
fn impedance(ui: &mut Ui, area: Area, y: &mut f32, noise: &Noise, chip: &Quiet, name: &str) {
    let trace: Vec<[f64; 2]> =
        noise.hertz.iter().zip(&chip.ohms).map(|(h, o)| [h.log10(), f64::from(o.max(1e-6)).log10()]).collect();
    let (Some(first), Some(last)) = (trace.first(), trace.last()) else { return };
    let along = [first[0], last[0]];
    let wanted = chip.wanted.max(1e-6).log10();
    let (mut low, mut high) = (wanted, wanted);
    trace.iter().for_each(|p| (low, high) = (low.min(p[1]), high.max(p[1])));
    let spare = SPARE * (high - low).max(LEAST) + 0.5 * (LEAST - (high - low)).max(0.0);
    let up = [low - spare, high + spare];
    let decades = |[from, to]: [f64; 2]| (from.ceil() as i32..=to.floor() as i32).map(f64::from);
    let place = chip.worst.0.max(noise.hertz[0]).log10();
    let worst = [place, plot::at(&trace, place)];
    let mut levels = vec![(worst[1], ohms(10f64.powf(worst[1])), Color::CLEAR)];
    levels.extend(decades(up).map(|d| (d, ohms(10f64.powf(d)), theme::PANEL_EDGE)));
    let words = format!("Supply at {name}");
    let plot = Plot {
        more: Vec::new(),
        band: Some([chip.first.log10(), ABOVE.log10()]),
        words: &words,
        along,
        up,
        ticks: decades(along).filter(|d| d % 2.0 == 0.0).map(|d| (d, tick(d, along[1]))).collect(),
        levels,
        limit: Some((
            format!("{} at most", ohms(chip.wanted)),
            wanted,
            if chip.is_over() { theme::ERROR } else { theme::CONTROL },
        )),
        dot: Some((worst, None)),
        trace,
    };
    plot.show(ui, area, y, |h, o| format!("{} at {}", ohms(10f64.powf(o)), hertz(10f64.powf(h))));
}

/// The voltage while a regulator switches.
fn ripple(ui: &mut Ui, area: Area, y: &mut f32, ripple: &Ripple, name: &str) {
    if ripple.wave.is_empty() {
        return;
    }
    let turn = 1.0 / ripple.hertz;
    let count = ripple.wave.len();
    let at = |i: usize| [i as f64 / count as f64 * turn, f64::from(ripple.wave[i % count])];
    let trace: Vec<[f64; 2]> = (0..=TURNS * count).map(at).collect();
    let (mut low, mut high) = (0.0, 0.0);
    trace.iter().for_each(|p| (low, high) = (p[1].min(low), p[1].max(high)));
    let along = [0.0, TURNS as f64 * turn];
    let spare = SPARE * (high - low).max(1e-6);
    let about = if ripple.is_guess { "about " } else { "" };
    let words = format!("{name} switches at {about}{}", hertz(ripple.hertz));
    // Two digits are enough beside a guess, and fit.
    let digit = 10f64.powf((high - low).max(1e-9).log10().floor() - 1.0);
    let level = |v: f64| (v, volts((v / digit).round() * digit), theme::PANEL_EDGE);
    let plot = Plot {
        more: Vec::new(),
        band: None,
        words: &words,
        trace,
        along,
        up: [low - spare, high + spare],
        ticks: plot::times(along, 0.0),
        levels: vec![level(high), level(low)],
        limit: None,
        dot: None,
    };
    plot.show(ui, area, y, |t, v| format!("{} at {}", volts(v), seconds(t)));
}

/// What is known of the impedance, and what to do about it.
fn told(
    ui: &mut Ui,
    area: Area,
    y: &mut f32,
    (noise, hum, chip): (&Noise, &Hum, &Quiet),
    name: &dyn Fn(u32) -> String,
) -> Option<Asked> {
    let (small, body) = (text(theme::SMALL, theme::QUIET), text(theme::SMALL, theme::TEXT));
    let mut says = |y: &mut f32, words: &str, style| {
        *y += ui.paragraph(Area { y: *y, h: 1e4, ..area }, words, LINE, style) + GAP;
    };
    let own = name(chip.part);
    let guess = if chip.is_guess { ", a guess," } else { "" };
    let steps = format!("steps of {}{guess}", amps(chip.step));
    let shake = volts(chip.volts());
    if !chip.is_over() {
        says(y, &format!("Good: {steps} shake the supply of {own} by {shake} at most."), small);
    } else {
        let ranges = chip.over(&noise.hertz);
        let place = match ranges[..] {
            [[from, to]] if to >= 0.99 * ABOVE => format!("above {}", hertz(from)),
            [[from, to]] if from < to => format!("from {} to {}", hertz(from), hertz(to)),
            _ => format!("at {}", hertz(chip.worst.0)),
        };
        says(y, &format!("Too high {place}: {steps} may shake the supply of {own} by {shake}."), body);
        let why = Cause::all_say(&chip.causes, name);
        if !why.is_empty() {
            says(y, &format!("It comes from {why}."), small);
        }
    }
    if let Some((other, by)) = chip.neighbour.filter(|n| n.1 > chip.volts()) {
        says(y, &format!("Steps of {} shake it more, by up to {}.", name(other), volts(by)), small);
    }
    if !hum.chips.iter().any(Quiet::is_over) {
        return None;
    }
    let Some(cure) = &hum.cure else {
        says(y, "No other capacitor helps here.", small);
        return None;
    };
    let mut asked = None;
    let wide = Area { x: area.x - 14.0, w: area.w + 28.0, ..area };
    for (i, change) in cure.changes.iter().enumerate() {
        let words = change.says(name);
        let mut letters = words.chars();
        let first = letters.next().into_iter().flat_map(char::to_uppercase);
        let words = format!("{}{}", first.collect::<String>(), letters.as_str());
        let lines = ui.wrapped(&words, area.w, 3, body);
        let (mut inner, clicked) = row(ui, wide, y, lines.len() as f32 * LINE + 6.0, ("cure", hum.net.0, i));
        inner.cut_top(3.0);
        for line in &lines {
            ui.text(inner.cut_top(LINE), Side::Left, line, body);
        }
        if clicked {
            asked = Some(Asked::Part(change.part()));
        }
    }
    let then = match cure.is_enough() {
        true => "Then all is well.".to_owned(),
        false => format!("Then it is {} times too high, not {}.", three(cure.after), three(cure.before)),
    };
    *y += 3.0;
    *y += ui.paragraph(Area { y: *y, h: 1e4, ..area }, &then, LINE, small) + GAP;
    let is_value = |c: &&Change| matches!(c, Change::Value { .. });
    let values: Vec<Change> = cure.changes.iter().filter(is_value).copied().collect();
    if !values.is_empty() {
        let label = match (values.len(), cure.changes.len()) {
            (1, _) => "Change this value".to_owned(),
            (own, all) if own == all => "Change these values".to_owned(),
            (own, _) => format!("Change these {own} values"),
        };
        let place = Area::new(area.x, *y, area.w, theme::BUTTON);
        *y += theme::BUTTON + GAP;
        if ui.side_button("change values", place, &label) {
            asked = Some(Asked::Values(values));
        }
    }
    asked
}

/// Draws what is known of a supply, or only one side of it. `wanted` is the part to be shown, if it
/// has to do with this supply. `name` gives the name of a part.
pub(crate) fn show(
    ui: &mut Ui,
    area: Area,
    y: &mut f32,
    (noise, hum): (&Noise, &Hum),
    only: Option<During>,
    wanted: Option<u32>,
    name: impl Fn(u32) -> String,
) -> Option<Asked> {
    let mut asked = None;
    let small = text(theme::SMALL, theme::QUIET);
    let says = |ui: &mut Ui, y: &mut f32, words: &str| {
        *y += ui.paragraph(Area { y: *y, h: 1e4, ..area }, words, LINE, small) + GAP;
    };
    let chip = hum.chips.iter().find(|c| Some(c.part) == wanted).or(worst(hum));
    if let Some(chip) = chip.filter(|_| only != Some(During::Switching)) {
        impedance(ui, area, y, noise, chip, &name(chip.part));
        asked = told(ui, area, y, (noise, hum, chip), &name);
        if hum.chips.len() > 1 && only.is_none() {
            says(ui, y, "Select another chip on the board to see its supply.");
        }
    }
    if only != Some(During::Steps) {
        let own = hum.ripples.iter().filter(|r| wanted == Some(r.part) || only.is_none());
        let loudest = own.max_by(|a, b| a.volts.total_cmp(&b.volts));
        match loudest {
            Some(r) if r.volts >= FAINT * hum.volts.abs() => {
                ripple(ui, area, y, r, &name(r.part));
            }
            Some(r) => {
                let words = format!("{} leaves less than 0.1 % of ripple.", name(r.part));
                says(ui, y, &words);
            }
            None => {}
        }
    }
    asked
}
