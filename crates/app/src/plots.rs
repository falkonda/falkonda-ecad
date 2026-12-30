//! What the circuit of a schematic does, in plots below its pages: at rest, over time, at each frequency and
//! with one value swept. It follows each change of the schematic. What is asked and what is found is in
//! `ecad_simulate::Found`, the panel in `plots_view.rs`.

use crate::app::{App, Command};
use crate::chart::Along;
use crate::document::{Document, Target};
use crate::line::Line;
use crate::theme::{self, Over};
use crate::ui::{Area, Side, text};
use ecad_board::NetId;
use ecad_geom::Rect;
use ecad_schematic::{Item, Nets};
use ecad_simulate::{Also, Ask, Case, Drive, Found, Unit, Vary, View, node_name, value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Weak};

/// Of the room below the bars, and the least that the panel and the pages have each.
const SHARE: f32 = 0.48;
const LEAST: f32 = 150.0;
/// Around the circuit, in nanometres.
const AROUND: i32 = 5_000_000;
/// Currents of a part with many pins that are shown while it is selected.
const PINS: usize = 3;

/// A field that can be typed in.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Spot {
    Long,
    LowHertz,
    HighHertz,
    Input,
    Sweep,
    From,
    To,
    Part,
    Values,
    DriveVolts,
    DriveHertz,
    /// One of the nets that get a voltage from outside.
    Supply(usize),
}

struct Running {
    stop: Arc<AtomicBool>,
    /// Of a thousand.
    done: Arc<AtomicU32>,
    result: Receiver<Result<Found, String>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct Plots {
    pub open: bool,
    /// In points, if somebody dragged it.
    pub(crate) height: Option<f32>,
    pub(crate) ask: Ask,
    /// The values of a part, kept while something else is looked at.
    pub(crate) part: String,
    pub(crate) values: String,
    pub(crate) found: Option<Found>,
    pub(crate) trouble: Option<String>,
    /// What the last answer is for, or the one that is on its way.
    nets: Weak<Nets>,
    /// The nets by what SPICE calls them.
    names: HashMap<String, String>,
    asked: Option<Ask>,
    running: Option<Running>,
    pub(crate) typing: Option<(Spot, Line)>,
    pub(crate) along: Option<Along>,
    /// Where on the axis the pointer is.
    pub(crate) here: Option<f64>,
    /// Signals of what is selected on the page.
    pub(crate) picked: Vec<String>,
    /// The selected part, if it has a value that can be another one.
    pub(crate) picked_part: Option<String>,
    pub(crate) picked_net: Option<String>,
}

impl Plots {
    /// Whether the answer for the schematic that is shown is still to come.
    pub fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    pub fn found(&self) -> Option<&Found> {
        self.found.as_ref()
    }

    pub fn trouble(&self) -> Option<&str> {
        let own = self.found.as_ref().and_then(|f| f.trouble.as_deref());
        self.trouble.as_deref().or(own)
    }

    /// What is asked for. The next frame begins to look for the answer.
    pub fn ask(&mut self) -> &mut Ask {
        &mut self.ask
    }

    pub(crate) fn plainly(&self, signal: &str) -> String {
        plainly(signal, &self.names)
    }

    pub(crate) fn is_typing(&self) -> bool {
        self.open && self.typing.is_some()
    }

    pub(crate) fn done(&self) -> Option<f32> {
        self.running.as_ref().map(|r| r.done.load(Ordering::Relaxed) as f32 / 1000.0)
    }

    pub(crate) fn view(&self) -> View {
        self.ask.view.or(self.found.as_ref().map(|f| f.view)).unwrap_or(View::Rest)
    }

    /// The signals that stay, whatever is selected.
    pub(crate) fn shown(&self) -> &[String] {
        let found = || self.found.as_ref().map(|f| &*f.signals).unwrap_or_default();
        self.ask.signals.as_deref().unwrap_or_else(found)
    }

    pub(crate) fn keep(&mut self, signal: &str, on: bool) {
        let mut all = self.shown().to_vec();
        all.retain(|s| s != signal);
        if on {
            all.push(signal.to_owned());
        }
        self.ask.signals = Some(all);
    }

    /// Those that are only looked at because their wire or part is selected.
    pub(crate) fn looked_at(&self) -> impl Iterator<Item = &String> {
        let is_volt = self.picked.first().is_some_and(|s| s.starts_with("V("));
        let currents = move |s: &&String| is_volt || s.starts_with("I(");
        self.picked.iter().filter(currents).take(PINS).filter(|s| !self.shown().contains(s))
    }

    pub(crate) fn tries_values(&self) -> bool {
        matches!(self.ask.also, Also::Values(..))
    }

    /// Asks for the other values, if they can be read.
    pub(crate) fn try_values(&mut self) {
        self.ask.also = Also::Values(self.part.trim().to_owned(), self.values.clone());
    }

    /// Values around the one that a part has.
    pub(crate) fn try_part(&mut self, part: &Vary) {
        self.part.clone_from(&part.name);
        self.values = [0.5, 1.0, 2.0].map(|k| ecad_simulate::short(k * part.value)).join(" ");
        self.try_values();
    }

    /// What a field says, as one would type it.
    pub(crate) fn written(&self, spot: Spot) -> String {
        let Some(f) = &self.found else { return String::new() };
        let unit = |name: &Option<String>| match name.as_deref() {
            Some("temp") => Unit::Celsius,
            Some(n) => f.parts.iter().find(|p| p.name.eq_ignore_ascii_case(n)).map_or(Unit::NONE, |p| p.unit),
            None => Unit::NONE,
        };
        let drive = self.ask.drive.as_ref();
        match spot {
            Spot::Long => Unit::SECOND.write(self.ask.long.unwrap_or(f.long)),
            Spot::LowHertz => Unit::HERTZ.write(self.ask.hertz.unwrap_or(f.hertz)[0]),
            Spot::HighHertz => Unit::HERTZ.write(self.ask.hertz.unwrap_or(f.hertz)[1]),
            Spot::Input => self.ask.input.clone().or(f.input.clone()).unwrap_or_default(),
            Spot::Sweep => self.ask.sweep.clone().or(f.sweep.clone()).unwrap_or_default(),
            Spot::From => unit(&f.sweep).write(self.ask.ends.unwrap_or(f.ends)[0]),
            Spot::To => unit(&f.sweep).write(self.ask.ends.unwrap_or(f.ends)[1]),
            Spot::Part => self.part.clone(),
            Spot::Values => self.values.clone(),
            Spot::DriveVolts => drive.map(|d| Unit::VOLT.write(d.volts)).unwrap_or_default(),
            Spot::Supply(i) => self.ask.supplies.get(i).map(|s| Unit::VOLT.write(s.1)).unwrap_or_default(),
            Spot::DriveHertz => drive.map(|d| Unit::HERTZ.write(d.hertz)).unwrap_or_default(),
        }
        .replace(" u", " µ")
    }

    /// Takes what was typed.
    pub(crate) fn settle(&mut self) {
        let Some((spot, line)) = self.typing.take() else { return };
        let words = line.text().trim().to_owned();
        if words == self.written(spot) {
            return;
        }
        let number = read(&words);
        let above = number.filter(|v| *v > 0.0);
        let hertz = self.ask.hertz.or(self.found.as_ref().map(|f| f.hertz)).unwrap_or([10.0, 1e6]);
        let ends = self.ask.ends.or(self.found.as_ref().map(|f| f.ends)).unwrap_or([0.0, 1.0]);
        let name = Some(words.clone()).filter(|w| !w.is_empty());
        let both = |a: f64, b: f64| if a < b { [a, b] } else { [b, a] };
        // An empty field goes back to what fits by itself.
        match spot {
            Spot::Long => self.ask.long = above,
            Spot::LowHertz => self.ask.hertz = above.map(|v| both(v, hertz[1])),
            Spot::HighHertz => self.ask.hertz = above.map(|v| both(hertz[0], v)),
            Spot::Input => self.ask.input = name,
            Spot::Sweep => (self.ask.sweep, self.ask.ends) = (name, None),
            Spot::From => self.ask.ends = number.map(|v| [v, ends[1]]),
            Spot::To => self.ask.ends = number.map(|v| [ends[0], v]),
            Spot::Part | Spot::Values => {
                match spot {
                    Spot::Part => self.part = words,
                    _ => self.values = words,
                }
                let part = self.found.as_ref().and_then(|f| f.parts.iter().find(|p| p.name.eq_ignore_ascii_case(&self.part)));
                match part.cloned() {
                    Some(part) if spot == Spot::Part => self.try_part(&part),
                    _ => self.try_values(),
                }
            }
            Spot::DriveVolts => {
                if let (Some(d), Some(v)) = (&mut self.ask.drive, above) {
                    d.volts = v;
                }
            }
            Spot::Supply(i) => match (self.ask.supplies.get_mut(i), number) {
                (Some(s), Some(v)) => s.1 = v,
                (Some(_), None) if words.is_empty() => _ = self.ask.supplies.remove(i),
                _ => {}
            },
            Spot::DriveHertz => {
                if let (Some(d), Some(v)) = (&mut self.ask.drive, above) {
                    d.hertz = v;
                    self.ask.long = None;
                }
            }
        }
        // One that is not on the scale any more says nothing.
        if spot == Spot::Values && Case::values(&self.values).is_err() {
            self.trouble = Case::values(&self.values).err();
        }
    }

    fn take(&mut self, answer: Result<Found, String>) {
        match answer {
            Ok(found) => {
                let axis = &found.runs.base.axis;
                // Two sweeps in one go through the axis many times.
                let run = axis.len() / found.runs.base.outer.len().max(1);
                let new = Along::of(&axis[..run], found.runs.base.unit, found.view == View::Frequencies);
                let is_other = |a: &Along| (a.whole, a.unit, a.is_tens) != (new.whole, new.unit, new.is_tens);
                // Where one looks stays while values change.
                if self.along.as_ref().is_none_or(is_other) {
                    self.along = Some(new);
                }
                (self.found, self.trouble) = (Some(found), None);
            }
            Err(why) => self.trouble = Some(why),
        }
    }
}

/// Reads `10 kHz`, `4µ7`, `1 MHz`.
fn read(words: &str) -> Option<f64> {
    let bare: String = words.replace(',', ".").chars().filter(|c| !c.is_whitespace()).collect();
    let ends = ["Hz", "hz", "Ohm", "ohm", "°C", "V", "A", "s", "Ω", "F", "H"];
    let bare = ends.iter().find_map(|e| bare.strip_suffix(e)).unwrap_or(&bare);
    value(bare).filter(|v| v.is_finite())
}

/// A signal as people read it: `out`, `Current in R1`. `names` has the nets by what SPICE calls them.
fn plainly(signal: &str, names: &HashMap<String, String>) -> String {
    let inside = |head: &str| signal.strip_prefix(head).and_then(|s| s.strip_suffix(')'));
    if let Some(net) = inside("V(") {
        return crate::facts::connected(names.get(net).map_or(net, |n| n)).into_owned();
    }
    if let Some(part) = inside("I(") {
        return match part.split_once(':') {
            Some((part, pin)) => format!("Current in {part}, pin {pin}"),
            None => format!("Current in {part}"),
        };
    }
    match inside("P(") {
        Some(part) => format!("Power of {part}"),
        None => signal.to_owned(),
    }
}

impl App {
    pub(crate) fn plots_or_not(&mut self) {
        let was_whole = self.sees_all();
        self.plots.open = !self.plots.open;
        if self.plots.open {
            self.scripts.hide();
        } else {
            self.plots.running = None;
            (self.plots.typing, self.plots.asked) = (None, None);
        }
        if was_whole && self.shows_plots() {
            self.see_circuit();
        } else if was_whole && !self.sees_all() {
            self.run(Command::Fit);
        }
    }

    /// Shows the parts and wires of the page, without the empty paper around them, as there is less room now.
    fn see_circuit(&mut self) {
        let Some(doc) = &self.doc else { return };
        let Some(pages) = &doc.pages else { return };
        let mut area = Rect::EMPTY;
        (0..pages.part_count() as u32).for_each(|p| area = area.union(doc.body(p)));
        for line in &pages.page().lines {
            area.add(line.from);
            area.add(line.to);
        }
        if !area.is_empty() {
            self.camera.fly(area.grown(AROUND), self.insets(), f64::MAX);
        }
    }

    pub(crate) fn shows_plots(&self) -> bool {
        self.plots.open && !self.is_at_start() && self.on_schematic()
    }

    /// Lets go of another schematic.
    pub(crate) fn forget_plots(&mut self) {
        let old = std::mem::take(&mut self.plots);
        self.plots = Plots { open: old.open, height: old.height, ..Plots::default() };
    }

    /// How high the panel is, of the room that it shares with the pages.
    pub(crate) fn height_of_plots(&self, room: f32) -> f32 {
        let own = self.plots.height.unwrap_or(room * SHARE);
        own.clamp(LEAST.min(room), (room - LEAST).max(LEAST).min(room)).round()
    }

    pub(crate) fn time_to_plot(&self) -> Option<f64> {
        (self.shows_plots() && self.plots.running.is_some()).then_some(0.15)
    }

    /// Follows the schematic and what is asked, and simulates in the background.
    pub(crate) fn look_at_plots(&mut self) {
        if !self.shows_plots() {
            return;
        }
        self.look_at_selected();
        let answer = self.plots.running.as_ref().map(|r| r.result.try_recv());
        match answer {
            Some(Err(TryRecvError::Disconnected)) => {
                self.plots.running = None;
                self.plots.take(Err("the simulation stopped because of a fault in this program".to_owned()));
            }
            Some(Ok(answer)) => {
                self.plots.running = None;
                self.plots.take(answer);
            }
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        let Some(pages) = self.doc.as_ref().and_then(|d| d.pages.as_ref()) else { return };
        let of = &self.plots;
        let is_same = std::ptr::eq(of.nets.as_ptr(), Arc::as_ptr(&pages.nets)) && of.asked.as_ref() == Some(&of.ask);
        // A signal that was not kept has to be looked for again.
        let lacks = |s: &String| of.found.as_ref().is_some_and(|f| f.all.contains(s) && !f.has.contains(s));
        let is_there = of.running.is_some() || !of.looked_at().any(lacks);
        if (is_same && is_there) || self.moving.is_some() || self.drawing.is_some() {
            return;
        }
        let (design, nets, ask) = (pages.design.clone(), pages.nets.clone(), of.ask.clone());
        let wanted: Vec<String> = of.looked_at().cloned().collect();
        let (send, result) = channel();
        let (stop, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)));
        let wake = self.wake.clone();
        self.plots.nets = Arc::downgrade(&nets);
        self.plots.names = nets.all.iter().map(|n| (node_name(&n.name), n.name.clone())).collect();
        self.plots.asked = Some(ask.clone());
        // The one before stops as it is let go.
        self.plots.running = Some(Running { stop: stop.clone(), done: done.clone(), result });
        self.compute.pool.spawn(move || {
            let progress = |part: f64| {
                done.store((1000.0 * part) as u32, Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            };
            let found = Found::of(&design, &nets, &ask, &wanted, ecad_intent::volts, &progress);
            if send.send(found).is_ok() {
                wake();
            }
        });
    }

    /// What is selected on the page, as signals.
    fn look_at_selected(&mut self) {
        let Some(doc) = &self.doc else { return };
        let Some(pages) = &doc.pages else { return };
        let (mut picked, mut part_name, mut net_name) = (Vec::new(), None, None);
        let all = self.plots.found.as_ref().map(|f| &*f.all).unwrap_or_default();
        for target in &doc.selection {
            let reference = match *target {
                Target::Part(p) => reference_of(doc, p),
                Target::Item(i) => pages.part_of(doc.item(i).source).and_then(|p| reference_of(doc, p)),
                Target::Net(_) => None,
            };
            if let Some(name) = reference {
                let is_own = |s: &&String| {
                    let inside = s.get(2..s.len() - 1).unwrap_or_default();
                    !s.starts_with("V(") && inside.split(':').next() == Some(&name)
                };
                picked.extend(all.iter().filter(is_own).cloned());
                part_name = Some(name);
                continue;
            }
            let net = doc.net_of(*target);
            if net != NetId::NONE {
                let node = node_name(doc.net_name(net));
                let signal = format!("V({node})");
                picked.extend(all.iter().find(|s| s.eq_ignore_ascii_case(&signal)).cloned());
                net_name = Some(doc.net_name(net).to_owned());
            }
        }
        picked.dedup();
        (self.plots.picked, self.plots.picked_part, self.plots.picked_net) = (picked, part_name, net_name);
    }

    /// Writes the voltage of each net on the page: at rest, or where the pointer is in a plot.
    pub(crate) fn mark_volts(&mut self) {
        if !self.shows_plots() {
            return;
        }
        let Some(found) = &self.plots.found else { return };
        let Some(doc) = &self.doc else { return };
        let Some(pages) = &doc.pages else { return };
        let here = self.plots.here.filter(|_| found.runs.base.outer.len() < 2);
        let mut words: HashMap<String, String> = HashMap::new();
        let record = if here.is_some() { &found.runs.base } else { &found.rest };
        for c in record.curves.iter().filter(|c| c.name.starts_with("V(")) {
            let value = match here {
                Some(x) => c.at(&record.axis, x).map(|v| (v, if found.view == View::Frequencies { Unit::Decibel } else { c.unit })),
                None => found.at_rest(&c.name),
            };
            // Nothing at all comes through there.
            if let Some((v, unit)) = value.filter(|(v, unit)| *unit != Unit::Decibel || *v > -200.0) {
                words.insert(c.name[2..c.name.len() - 1].to_lowercase(), rounded(v, unit));
            }
        }
        let (page, k) = (pages.page(), self.ui.scale);
        let mut spots: Vec<(f32, [f32; 2], String)> = Vec::new();
        for net in &pages.nets.all {
            let Some(said) = words.get(&node_name(&net.name).to_lowercase()) else { continue };
            let mut best: Option<(f32, [f32; 2])> = None;
            for (_, item) in net.items.iter().filter(|(sheet, _)| *sheet == pages.sheet) {
                let Item::Line(i) = item else { continue };
                let Some(line) = page.lines.get(*i as usize).filter(|l| !l.is_bus) else { continue };
                let [a, b] = [line.from, line.to]
                    .map(|p| self.camera.to_screen([f64::from(p.x), f64::from(p.y)]).map(|v| v as f32 / k));
                let long = (a[0] - b[0]).hypot(a[1] - b[1]);
                // Words lie along a wire, so one from left to right has more room.
                let worth = if (a[1] - b[1]).abs() < 1.0 { long } else { 0.5 * long };
                if best.is_none_or(|b| b.0 < worth) {
                    best = Some((worth, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]));
                }
            }
            if let Some((worth, at)) = best.filter(|b| b.0 >= 22.0) {
                spots.push((worth, at, said.clone()));
            }
        }
        spots.sort_by(|a, b| b.0.total_cmp(&a.0));
        theme::over(Some(Over::Page));
        let mut taken: Vec<Area> = Vec::new();
        for (_, [x, y], said) in spots {
            let style = text(theme::SMALL, theme::TEXT).medium();
            let w = self.ui.width(&said, style) + 8.0;
            let area = Area::new(x - w / 2.0, y - 8.0, w, 16.0);
            let has_room = taken.iter().all(|t| {
                let o = t.overlap(area);
                o.w <= 0.0 || o.h <= 0.0
            });
            if has_room {
                self.ui.frame(area, theme::SMALL_RADIUS, theme::GROUND, theme::CONTROL);
                self.ui.text(area, Side::Center, &said, style);
                taken.push(area);
            }
        }
    }

    /// Puts a sine into a net, with a size and speed that fit most small circuits.
    pub(crate) fn drive_net(&mut self, net: &str) {
        self.plots.ask.drive = Some(Drive { net: net.to_owned(), volts: 0.1, hertz: 1000.0 });
        self.plots.ask.long = None;
        if self.plots.view() == View::Rest {
            self.plots.ask.view = Some(View::Time);
        }
    }

    /// Selects what a signal is about.
    pub(crate) fn select_signal(&mut self, signal: &str) {
        let Some(doc) = &self.doc else { return };
        let Some(pages) = &doc.pages else { return };
        let inside = signal.get(2..signal.len() - 1).unwrap_or_default();
        // It may be on another sheet.
        let sheets: Vec<usize> = if signal.starts_with("V(") {
            let net = pages.nets.all.iter().find(|n| node_name(&n.name).eq_ignore_ascii_case(inside));
            net.into_iter().flat_map(|n| n.items.iter().map(|i| i.0)).collect()
        } else {
            let is_it = |i: &usize| Some(&*pages.design.parts[*i].reference) == inside.split(':').next();
            let part = (0..pages.design.parts.len()).find(is_it);
            part.and_then(|p| pages.design.sheets.iter().position(|s| s.parts.contains(&p))).into_iter().collect()
        };
        if let Some(other) = sheets.first().filter(|_| !sheets.contains(&pages.sheet)) {
            self.show_sheet(*other);
        }
        let Some(doc) = &self.doc else { return };
        let Some(pages) = &doc.pages else { return };
        let target = if signal.starts_with("V(") {
            let is_it = |n: &ecad_schematic::Net| node_name(&n.name).eq_ignore_ascii_case(inside);
            pages.nets.all.iter().position(is_it).map(|i| Target::Net(NetId(i as u32 + 1)))
        } else {
            let name = inside.split(':').next();
            (0..pages.part_count() as u32).find(|p| reference_of(doc, *p).as_deref() == name).map(Target::Part)
        };
        if let Some(target) = target {
            self.select(vec![target]);
        }
    }
}

/// The name of an ordinary part. Power symbols and labels stand for their net.
fn reference_of(doc: &Document, part: u32) -> Option<String> {
    let pages = doc.pages.as_ref()?;
    let crate::pages::Owner::Symbol(symbol) = pages.owner(part) else { return None };
    let is_power = pages.page().lib(&pages.page().symbols[symbol as usize]).is_some_and(|l| l.power != ecad_schematic::Power::No);
    (!is_power).then(|| pages.part(symbol).reference.clone())
}

/// Three digits are enough on a page.
pub(crate) fn rounded(v: f64, unit: Unit) -> String {
    let v = if v == 0.0 || !v.is_finite() { v } else {
        let k = 10f64.powi(2 - v.abs().log10().floor() as i32);
        (v * k).round() / k
    };
    // Less than a microvolt comes from the way of counting.
    let v = if v.abs() < 1e-6 && unit == Unit::VOLT { 0.0 } else { v };
    unit.write(v).replace(" u", " µ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_as_people_write_them() {
        for (words, wanted) in [("10 kHz", 1e4), ("1 MHz", 1e6), ("5 ms", 5e-3), ("4µ7", 4.7e-6), ("0,1 V", 0.1), ("-40 °C", -40.0)] {
            let read = read(words).unwrap();
            assert!((read / wanted - 1.0).abs() < 1e-9, "{words}: {read}");
        }
        assert_eq!(read("fast"), None);
    }

    #[test]
    fn signals_are_named_for_people() {
        let names = HashMap::from([("Net-_Q1-B_".to_owned(), "Net-(Q1-B)".to_owned())]);
        let plainly = |s: &str| plainly(s, &names);
        assert_eq!(plainly("V(/out)"), "out");
        assert_eq!(plainly("V(Net-_Q1-B_)"), "Q1 pin B");
        assert_eq!(plainly("I(R1)"), "Current in R1");
        assert_eq!(plainly("I(Q1:C)"), "Current in Q1, pin C");
        assert_eq!(plainly("P(R1)"), "Power of R1");
        assert_eq!(rounded(2.49999, Unit::VOLT), "2.5 V");
        assert_eq!(rounded(3e-15, Unit::VOLT), "0 V");
    }
}
