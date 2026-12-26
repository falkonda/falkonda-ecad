//! What a board has around it that isn't on it: the sun on its panel, a cell that fills and empties, how
//! warm it is at a sensor on a cable, the pressure in a pipe. All of it is there without any set-up and
//! can be turned while the board runs.

use super::Feel;
use super::build::Plan;
use crate::cell::USUAL;
use crate::element::{Does, End};
use ecad_roles::{Kind, NetKind, PadRef};
use ecad_sim::Live as Circuit;
use std::f64::consts::PI;
use std::fmt::Write;

/// The sun straight above on a clear day, which panels are measured in, in watts for each square metre.
const SUN: f64 = 1000.0;
/// What a panel gives if nothing tells, in watts.
const WATTS: f64 = 1.0;
/// Of a panel of silicon: its voltage without a load and its current when it is shorted, as parts of those
/// where it gives the most. The curve through these three points is that of a diode.
const OPEN: f64 = 1.2;
const SHORT: f64 = 1.08;
/// The capacitance of a panel, in farads for each ampere. It also keeps the circuit calm.
const PANEL: f64 = 1e-6;
/// Sunrise, and how long the day is, in hours.
const RISES: f64 = 6.0;
const DAY: f64 = 12.0;
/// The fastest that charge and sun go: an hour in a second.
const FASTEST: f64 = 3600.0;

/// Voltages of a cell at rest by its charge in percent: those of an INR18650-35M after two hours of rest
/// (https://www.electrokit.com/upload/quick/91/48/c84f_41033115-tests.pdf). There an empty one, which was at 2.5 V
/// under load, comes back to 3.08 V. The last piece below that is drawn as it falls.
const REST: [(f64, f64); 14] = [
    (0.0, 2.2),
    (1.0, 2.75),
    (2.5, 3.0),
    (4.0, 3.084),
    (10.0, 3.212),
    (20.0, 3.333),
    (30.0, 3.471),
    (40.0, 3.591),
    (50.0, 3.727),
    (60.0, 3.846),
    (70.0, 3.919),
    (80.0, 4.057),
    (90.0, 4.086),
    (100.0, 4.19),
];
/// How much a cell gets above its voltage for each percent that it is overfilled.
const OVER: f64 = 0.03;
/// What a cell holds if nothing tells, in ampere hours: one of the usual size, and a small one.
const HOLDS: [f64; 2] = [2.5, 1.0];
/// The charge that a cell comes with, in percent. Shops send them about half full.
const COMES: f64 = 50.0;
/// So often the voltage of a cell follows its charge, in seconds.
pub(super) const FOLLOWS: f64 = 0.02;
/// A mean needs this many seconds before it tells how long a cell lasts.
const TELLS: f64 = 5.0;

/// What a sensor with a voltage takes, in amperes, what its output resists, and how fast it is.
const SENSOR: (f64, f64, f64) = (5e-3, 100.0, 1e-3);
/// Celsius at 0 K, and where a resistor for warmth has its value.
const ZERO: f64 = -273.15;
const ROOM: f64 = 25.0;

/// The number in front of one of these units: 0.2 in `0.2MPa`.
pub(super) fn number(text: &str, units: &[(&str, f64)]) -> Option<f64> {
    let is_part = |c: char| c.is_ascii_digit() || c == '.';
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit()) {
        let from = &rest[start..];
        let end = from.find(|c| !is_part(c)).unwrap_or(from.len());
        let after = from[end..].trim_start_matches(' ');
        for (unit, times) in units {
            let is_whole = |r: &str| !r.starts_with(|c: char| c.is_ascii_alphanumeric());
            if let Some(more) = after.strip_prefix(unit)
                && is_whole(more)
                && let Ok(value) = from[..end].parse::<f64>()
            {
                return Some(value * times);
            }
        }
        rest = &from[end..];
    }
    None
}

/// The voltage of a cell at rest.
fn at_rest(charge: f64) -> f64 {
    let last = REST[REST.len() - 1];
    if charge >= last.0 {
        return last.1 + OVER * (charge - last.0);
    }
    let above = REST.iter().position(|p| p.0 > charge).unwrap_or(1).max(1);
    let ((a, low), (b, high)) = (REST[above - 1], REST[above]);
    low + (high - low) * (charge.max(0.0) - a) / (b - a)
}

/// The part of the sun that is there at an hour of the day.
fn daylight(hour: f64) -> f64 {
    (PI * (hour - RISES) / DAY).sin().max(0.0)
}

/// A panel, by its place among the elements.
#[derive(Clone, Copy, Debug)]
struct Panel {
    part: u32,
    /// A resistor that stands for the sun.
    sun: usize,
    /// What it was told last.
    told: f64,
}

/// A cell, or several in a row.
#[derive(Clone, Copy, Debug)]
struct Cell {
    part: u32,
    /// The source, and the resistor that its current goes through.
    source: usize,
    through: usize,
    count: f64,
    /// What it holds, in coulombs, and how much of it is there, in percent.
    holds: f64,
    charge: f64,
    /// What went out of it since anything was changed by hand, in coulombs.
    gone: f64,
    /// The current now, out of it, in amperes.
    amps: f64,
}

/// How a cell is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Store {
    pub part: u32,
    /// In percent.
    pub charge: f64,
    /// What goes out of it on average since anything was changed by hand, in amperes. Below zero it fills.
    pub amps: f64,
    /// How long that average was taken, in seconds.
    pub over: f64,
    /// How long it lasts, or until it is full, if this goes on, in hours.
    pub hours: Option<f64>,
}

/// All that is around the board and changes slowly.
#[derive(Clone, Debug)]
pub(super) struct Outside {
    panels: Vec<Panel>,
    cells: Vec<Cell>,
    /// The sun at noon, the hour, and how much faster time goes for charge and sun.
    noon: f64,
    hour: f64,
    speed: f64,
    /// When it was looked at last, and since when the mean is taken.
    last: f64,
    since: f64,
}

impl Default for Outside {
    fn default() -> Outside {
        let (panels, cells) = (Vec::new(), Vec::new());
        Outside { panels, cells, noon: SUN, hour: 12.0, speed: 1.0, last: 0.0, since: 0.0 }
    }
}

impl Outside {
    pub fn is_empty(&self) -> bool {
        self.panels.is_empty() && self.cells.is_empty()
    }

    /// From names of elements to their places in the circuit.
    pub fn place(&mut self, elements: &[usize]) {
        self.panels.iter_mut().for_each(|p| p.sun = elements[p.sun]);
        for cell in &mut self.cells {
            (cell.source, cell.through) = (elements[cell.source], elements[cell.through]);
        }
    }

    fn sun(&self) -> f64 {
        self.noon * daylight(self.hour)
    }

    /// The part and what can be set there. The clock hangs on the first one, as there is only one.
    pub fn feels(&self) -> Vec<(u32, Feel)> {
        let feel = |name, unit, least, most, value| Feel { name, unit, least, most, value };
        let mut out = Vec::new();
        for p in self.panels.iter().take(1) {
            out.push((p.part, feel("Sun at noon", "W/m²", 0.0, SUN, self.noon)));
            out.push((p.part, feel("Hour", "h", 0.0, 24.0, self.hour)));
        }
        out.extend(self.cells.iter().map(|c| (c.part, feel("Charge", "%", 0.0, 100.0, c.charge))));
        let first = self.panels.first().map(|p| p.part).or(self.cells.first().map(|c| c.part));
        out.extend(first.map(|part| (part, feel("Time runs", "times", 1.0, FASTEST, self.speed))));
        out
    }

    pub fn feel(&mut self, which: usize, value: f64, circuit: &mut Circuit) {
        let suns = 2 * self.panels.len().min(1);
        match which {
            0 if suns > 0 => self.noon = value.clamp(0.0, SUN),
            1 if suns > 0 => self.hour = value.clamp(0.0, 24.0),
            k => match self.cells.get_mut(k - suns) {
                Some(cell) => cell.charge = value.clamp(0.0, 100.0),
                None => self.speed = value.clamp(1.0, FASTEST),
            },
        }
        self.begin(circuit.time());
        self.tell(circuit);
    }

    /// The mean is taken from now on.
    pub fn begin(&mut self, now: f64) {
        self.since = now;
        self.cells.iter_mut().for_each(|c| c.gone = 0.0);
    }

    /// Follows a step of the circuit.
    pub fn follow(&mut self, circuit: &Circuit) {
        let now = circuit.time();
        let took = now - self.last;
        self.last = now;
        self.hour = (self.hour + took * self.speed / 3600.0).rem_euclid(24.0);
        for cell in &mut self.cells {
            // Into its first end is out of the cell.
            cell.amps = -circuit.amps(cell.through, 0);
            cell.gone += cell.amps * took;
            let part = 100.0 * cell.amps * took * self.speed / cell.holds;
            cell.charge = (cell.charge - part).max(0.0);
        }
    }

    /// Tells the circuit how all is now.
    pub fn tell(&mut self, circuit: &mut Circuit) {
        for cell in &self.cells {
            circuit.nudge(cell.source, cell.count * at_rest(cell.charge));
        }
        let sun = self.sun();
        for panel in &mut self.panels {
            if (panel.told - sun).abs() > 0.1 || panel.told != sun && sun == 0.0 {
                circuit.nudge(panel.sun, sun + 1.0);
                panel.told = sun;
            }
        }
    }

    pub fn stores(&self) -> Vec<Store> {
        let over = self.last - self.since;
        let of = |c: &Cell| {
            let amps = if over > 0.0 { c.gone / over } else { c.amps };
            let left = if amps > 0.0 { c.charge } else { 100.0 - c.charge };
            let hours = left / 100.0 * c.holds / amps.abs() / 3600.0;
            let is_known = over >= TELLS && amps.abs() > 1e-7 && left > 0.0;
            Store { part: c.part, charge: c.charge, amps, over, hours: is_known.then_some(hours) }
        };
        self.cells.iter().map(of).collect()
    }
}

/// Whether a panel for the sun is plugged in at a part.
fn is_panel(about: &str) -> bool {
    ["SOLAR", "PHOTOVOLTAIC", "PV PANEL", "PV_PANEL"].iter().any(|w| about.contains(w))
}

impl Plan<'_> {
    /// Finds what is around the board, and writes it.
    pub(super) fn surround(&mut self, parts: &[u32]) {
        for input in &self.bench.inputs {
            let (Some(part), Does::Source { ohms, .. }) =
                (input.part, self.bench.elements[input.element].does)
            else {
                continue;
            };
            if is_panel(&self.view.about(part)) {
                self.panel(part, input.element, input.volts, ohms);
            } else if input.cells > 0 {
                self.cell(part, input.element, input.volts, ohms);
            }
        }
        for &part in parts {
            if self.view.part_kind(part) == Kind::Connector && !self.outside.contains_key(&part) {
                let _ = self.warmth(part).or_else(|| self.pressure(part));
            }
        }
    }

    fn ends(&self, element: usize) -> [String; 2] {
        [0, 1].map(|k| self.node(self.bench.elements[element].ends[k]))
    }

    /// A panel gives a current that hangs on the sun, up to a voltage that hardly does.
    fn panel(&mut self, part: u32, i: usize, usual: f64, ohms: f64) {
        let text = self.view.footprint(part).value().to_uppercase();
        let volts = number(&text, &[("V", 1.0)]).filter(|v| *v > 0.3).unwrap_or(usual);
        let told = number(&text, &[("W", 1.0), ("MW", 1e-3)]);
        let amps = number(&text, &[("MA", 1e-3), ("A", 1.0)]);
        let amps = amps.unwrap_or(told.unwrap_or(WATTS) / volts);
        let (short, step) = (SHORT * amps, volts * (OPEN - 1.0) / (SHORT / (SHORT - 1.0)).ln());
        let start = short / (volts * OPEN / step).exp();
        let [plus, minus] = self.ends(i);
        let _ = writeln!(
            self.text,
            "Isun{i} 0 sun{i} 1\nRsun{i} sun{i} 0 {}\n\
             Bsun{i} {minus} x{i} I={short:e}*(v(sun{i})-1)/{SUN}-{start:e}*(exp(min(60,v(x{i},{minus})/{step:e}))-1)\n\
             Csun{i} x{i} {minus} {:e}\nR{i} {plus} x{i} {ohms:e}",
            SUN + 1.0,
            PANEL * short,
        );
        self.without.insert(i);
        let sun = self.elements.at(&format!("rsun{i}"));
        self.around.panels.push(Panel { part, sun, told: SUN });
        let guess = if told.is_none() { ", 1 W is a guess" } else { "" };
        let says = format!(
            "a panel of silicon with {} V and {} where it gives the most, {} V without a load{guess}",
            crate::three(volts),
            crate::amps(amps),
            crate::three(volts * OPEN)
        );
        self.outside.insert(part, says);
    }

    fn cell(&mut self, part: u32, i: usize, volts: f64, ohms: f64) {
        let about = self.view.about(part);
        let told = number(&about, &[("MAH", 1e-3), ("AH", 1.0)]);
        let is_usual = ["18650", "21700", "26650"].iter().any(|w| about.contains(w));
        let holds = told.unwrap_or(HOLDS[usize::from(!is_usual)]);
        let count = (volts / USUAL).round().max(1.0);
        let [plus, minus] = self.ends(i);
        let (ohms, henries) = self.bench.cable_of(i, ohms);
        let _ = writeln!(
            self.text,
            "V{i} x{i} {minus} {:e}\nL{i} x{i} y{i} {henries:e}\nRp{i} x{i} y{i} {:e}\nR{i} {plus} y{i} {ohms:e}",
            count * at_rest(COMES),
            henries * crate::time::COIL
        );
        self.without.insert(i);
        let source = self.elements.at(&format!("v{i}"));
        let through = self.elements.at(&format!("r{i}"));
        let holds = holds * 3600.0;
        let new = Cell { part, source, through, count, holds, charge: COMES, gone: 0.0, amps: 0.0 };
        self.around.cells.push(new);
        let guess = if told.is_none() { ", which is a guess" } else { "" };
        let says = format!(
            "a lithium cell that holds {} mAh{guess}, with a usual curve of its voltage and {ohms} Ω",
            (holds / 3.6).round()
        );
        self.outside.insert(part, says);
    }

    /// Something to be felt: a node that has one volt more than how far it is above the least.
    fn felt(&mut self, part: u32, feel: Feel) -> String {
        let _ = writeln!(self.text, "Iu{part} 0 u{part} 1\nRu{part} u{part} 0 {:e}", feel.value - feel.least + 1.0);
        let element = self.elements.at(&format!("ru{part}"));
        self.feels.push((part, feel, element));
        format!("(v(u{part})+{:e})", feel.least - 1.0)
    }

    /// A resistor that follows warmth, between two nodes. `ohms` at 25 °C, and how steep it is, in kelvin.
    pub(super) fn follows_warmth(&mut self, part: u32, [a, b]: [&str; 2], ohms: f64, steep: f64) {
        let feel = Feel { name: "Temperature", unit: "°C", least: -30.0, most: 90.0, value: ROOM };
        let warm = self.felt(part, feel);
        let _ = writeln!(
            self.text,
            "Bu{part} {a} {b} I=v({a},{b})/({ohms:e}*exp({steep:e}*(1/({warm}-({ZERO}))-{:e})))",
            1.0 / (ROOM - ZERO)
        );
    }

    /// An NTC at a cable.
    fn warmth(&mut self, part: u32) -> Option<()> {
        let v = self.view;
        let text = v.footprint(part).value().to_uppercase();
        let is_word = |w: &str| w == "NTC" || w == "THERMISTOR";
        if !text.split(|c: char| !c.is_ascii_alphanumeric()).any(is_word) {
            return None;
        }
        let nets = v.by_net(part, |_| true);
        let [a, b] = &nets[..] else { return None };
        let [a, b] = [a[0], b[0]].map(|r| self.node(End::Pad(r)));
        let told = number(&text, &[("K", 1e3), ("R", 1.0), ("Ω", 1.0)]);
        let steep = text.split(|c: char| !c.is_ascii_alphanumeric()).find_map(|w| {
            let steep = w.strip_prefix('B')?.parse::<f64>().ok()?;
            (2000.0..6000.0).contains(&steep).then_some(steep)
        });
        let (ohms, falls) = (told.unwrap_or(1e4), steep.unwrap_or(3950.0));
        self.follows_warmth(part, [&a, &b], ohms, falls);
        let guess = if told.is_none() || steep.is_none() { ", partly a guess" } else { "" };
        self.outside.insert(part, format!("{} kΩ at 25 °C, B {falls}{guess}", crate::three(ohms / 1e3)));
        Some(())
    }

    /// A sensor for pressure with three wires: a tenth of its supply is nothing, nine tenths are all of it.
    fn pressure(&mut self, part: u32) -> Option<()> {
        let v = self.view;
        let text = v.about(part);
        let units = [("MPA", 1e3), ("KPA", 1.0), ("BAR", 100.0), ("PSI", 6.894_76)];
        let most = number(&text, &units)?;
        let nets = v.by_net(part, |_| true);
        let ground = nets.iter().find(|n| v.kind(n[0]) == NetKind::Ground)?[0];
        let others: Vec<PadRef> = nets.iter().map(|n| n[0]).filter(|r| v.kind(*r) != NetKind::Ground).collect();
        let &[a, b] = &others[..] else { return None };
        let is_signal = |r: PadRef| {
            let name = format!("{} {}", v.pin(r), v.net_name(v.net(r)).to_uppercase());
            let name = name.rsplit('/').next().unwrap_or_default().to_owned();
            ["SIG", "AOUT", "ADC", "AIN", "VO"].iter().any(|w| name.contains(w))
        };
        let (supply, signal) = match (is_signal(a), is_signal(b)) {
            (false, true) => (a, b),
            (true, false) => (b, a),
            _ => return None,
        };
        let [supply, signal, low] = [supply, signal, ground].map(|r| self.node(End::Pad(r)));
        let feel = Feel { name: "Pressure", unit: "kPa", least: 0.0, most, value: 0.0 };
        let felt = self.felt(part, feel);
        let (amps, ohms, late) = SENSOR;
        let _ = writeln!(
            self.text,
            "Bu{part} 0 o{part} I=1e-3*max(0,v({supply},{low}))*(0.1+0.8*{felt}/{most:e})\n\
             Ro{part}u o{part} 0 1000\nCu{part} o{part} 0 {:e}\n\
             Bv{part} w{part} {low} V=v(o{part})\nRu{part}s w{part} {signal} {ohms:e}\n\
             Bi{part}u {supply} {low} I={amps:e}*tanh(max(0,v({supply},{low})))",
            late * 1e-3
        );
        let says = "a sensor with a tenth to nine tenths of its supply, at once and without a mistake of its own; 5 mA is a guess";
        self.outside.insert(part, says.to_owned());
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_found_before_their_units() {
        let volts = [("V", 1.0)];
        assert_eq!(number("SOLAR 5V 1W", &volts), Some(5.0));
        assert_eq!(number("SOLAR 5V 1W", &[("W", 1.0), ("MW", 1e-3)]), Some(1.0));
        assert_eq!(number("PANEL 6V 500MW", &[("W", 1.0), ("MW", 1e-3)]), Some(0.5));
        assert_eq!(number("0.2MPA SENSOR", &[("MPA", 1e3)]), Some(200.0));
        assert_eq!(number("18650 LI-ION 2500 MAH", &[("MAH", 1e-3)]), Some(2.5));
        assert_eq!(number("18650 LI-ION", &[("MAH", 1e-3), ("AH", 1.0)]), None);
        assert_eq!(number("5VDC", &volts), None);
    }

    #[test]
    fn a_cell_rises_with_its_charge() {
        assert_eq!(at_rest(50.0), 3.727);
        assert_eq!(at_rest(100.0), 4.19);
        assert_eq!(at_rest(-1.0), 2.2);
        let all: Vec<f64> = (0..=110).map(|c| at_rest(f64::from(c))).collect();
        assert!(all.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn the_sun_is_up_by_day() {
        assert_eq!(daylight(12.0), 1.0);
        assert!((daylight(9.0) - 0.7071).abs() < 1e-3);
        assert_eq!(daylight(3.0), 0.0);
        assert_eq!(daylight(22.0), 0.0);
    }
}
