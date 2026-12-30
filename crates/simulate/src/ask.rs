//! What somebody wants to know about a circuit, in a few choices, and the whole answer to it. All that is
//! not said is chosen so that it fits the circuit.

use crate::circuit::{Circuit, Drive};
use crate::run::{Curve, Record, Study};
use crate::sources::Sources;
use crate::sum::Range;
use crate::unit::Unit;
use crate::vary::{Case, Runs, Vary, told};
use crate::workbook::{Tab, Workbook};
use ecad_schematic::{Design, Nets};
use ecad_sim::Samples;
use ecad_spice::Analysis;
use std::collections::HashSet;

/// The time that is shown where nothing says how fast the circuit is.
const LONG: f64 = 10e-3;
/// So many times the slowest source starts anew, and so many times the fastest one at most.
const TURNS: f64 = 5.0;
const MOST_TURNS: f64 = 2000.0;
const HERTZ: [f64; 2] = [10.0, 1e6];
/// Points of a sweep, and of each factor of ten in frequency.
const SWEEP: f64 = 200.0;
const DECADE: usize = 50;
/// Cases with parts somewhere within their tolerance.
const SPREAD: usize = 200;
/// Signals that are kept so that they can be shown at once.
const KEPT: usize = 200;
/// Values that are kept at most of all cases, as each takes eight bytes.
const ROOM: usize = 12_000_000;
/// Signals that are shown if nobody chose any.
const FIRST: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum View {
    /// The voltages and currents once all has settled.
    Rest,
    Time,
    /// How much of a signal gets through at each frequency.
    Frequencies,
    /// With one value changed little by little.
    Sweep,
}

/// What else is tried.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Also {
    #[default]
    Nothing,
    /// Other values of a part, `R1` and `1k 2k`.
    Values(String, String),
    /// All parts somewhere within their tolerance.
    Spread,
}

/// What is asked for. What is `None` is chosen by itself.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Ask {
    pub view: Option<View>,
    /// In seconds.
    pub long: Option<f64>,
    pub hertz: Option<[f64; 2]>,
    /// The source that the small signal comes in by.
    pub input: Option<String>,
    /// A source, a resistor or `temp`, and from where to where it goes.
    pub sweep: Option<String>,
    pub ends: Option<[f64; 2]>,
    pub also: Also,
    pub drive: Option<Drive>,
    /// Nets that get a steady voltage from outside.
    pub supplies: Vec<(String, f64)>,
    /// Such as `V(/out)`, in the order they are shown in.
    pub signals: Option<Vec<String>>,
}

/// The answer, and what was chosen for it.
#[derive(Clone, Debug)]
pub struct Found {
    pub view: View,
    pub command: String,
    pub long: f64,
    pub hertz: [f64; 2],
    pub input: Option<String>,
    pub inputs: Vec<String>,
    pub sweep: Option<String>,
    pub ends: [f64; 2],
    pub signals: Vec<String>,
    /// All signals there are.
    pub all: Vec<String>,
    /// Those that were asked for in this run, with the ones that one may look at next.
    pub has: Vec<String>,
    pub parts: Vec<Vary>,
    /// What is not in the circuit, and why.
    pub left_out: Vec<String>,
    /// Parts without a model of their own that got a usual one, such as `D1: a common silicon diode`.
    pub usual: Vec<String>,
    /// Supplies that got their voltage by their name.
    pub fed: Vec<(String, f64)>,
    /// Some nets had no path to ground, so that each got one of 1 TΩ.
    pub is_loose: bool,
    pub runs: Runs,
    /// Everything once it has settled.
    pub rest: Record,
    /// From the least to the most of each signal that is shown, along the axis.
    pub bands: Vec<Vec<(f64, f64)>>,
    pub ranges: Vec<Vec<Range>>,
    /// Why there is no result.
    pub trouble: Option<String>,
}

impl Curve {
    /// Whether it does anything along its axis.
    fn lives(&self) -> bool {
        match &self.samples {
            Samples::Real(v) => {
                let (low, high) = v.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
                high - low > 1e-4 * high.abs().max(low.abs())
            }
            Samples::Complex(v) => v.iter().any(|v| v.magnitude() > 1e-9),
        }
    }
}

fn view_of(command: &str) -> Option<View> {
    let first = command.split_whitespace().next()?.to_lowercase();
    Some(match first.as_str() {
        ".tran" => View::Time,
        ".ac" => View::Frequencies,
        ".dc" => View::Sweep,
        ".op" => View::Rest,
        _ => return None,
    })
}

/// Signals that a person looks at first: nets with a name of their own.
fn first(all: &[String], fed: &[(String, f64)]) -> Vec<String> {
    let is_supply = |s: &str| fed.iter().any(|(net, _)| s == format!("V({net})"));
    let volts = || all.iter().filter(|s| s.starts_with("V(") && !is_supply(s));
    let named: Vec<String> = volts().filter(|s| !s.contains("Net-_")).take(FIRST).cloned().collect();
    if named.is_empty() { volts().take(2).cloned().collect() } else { named }
}

impl Found {
    /// Finds the answer. `volts` tells the voltage of a supply from its name. `wanted` are more signals that
    /// are looked at. `progress` hears how much is done, and says whether to go on.
    pub fn of(
        design: &Design,
        nets: &Nets,
        ask: &Ask,
        wanted: &[String],
        volts: impl Fn(&str) -> Option<f64>,
        progress: &(dyn Fn(f64) -> bool + Sync),
    ) -> Result<Found, String> {
        let sources = Sources::of(design);
        let mut circuit = Circuit::with_usual(design, nets, &sources);
        let left_out = circuit.problems.iter().filter(|p| p.is_left_out).map(|p| p.text.clone()).collect();
        let stand_ins = circuit.usual.iter().map(|(i, says)| format!("{}: {says}", design.parts[*i].reference)).collect();
        if circuit.items.is_empty() {
            return Err("no part on these pages can be simulated".to_owned());
        }
        ask.supplies.iter().for_each(|(net, volts)| circuit.supply(net, *volts));
        let fed = circuit.feed(nets, volts);
        if let Some(drive) = &ask.drive {
            circuit.drive(drive);
        }
        let is_loose = circuit.ground_loose(&sources);
        let mut tabs: Vec<Tab> = Workbook::of(design).unwrap_or_default().tabs;
        let own = Study::new(&circuit, &sources, None)?;
        tabs.extend(own.commands.iter().map(|c| Tab { command: c.clone(), ..Tab::default() }));
        let pace = own.pace()?;
        let (parts, (inputs, is_set)) = (own.parts(&told(design))?, own.inputs()?);

        let usual = || match pace {
            _ if ask.drive.is_some() => View::Time,
            Some(_) => View::Time,
            None => View::Rest,
        };
        let view = ask.view.or_else(|| tabs.iter().find_map(|t| view_of(&t.command))).unwrap_or_else(usual);
        let tab = tabs.iter().find(|t| view_of(&t.command) == Some(view));
        // A supply that the pages have no source for has no name to be swept by.
        let sweeps = |p: &&Vary| matches!(p.unit, Unit::VOLT | Unit::AMPERE | Unit::OHM);
        let mut found = Found {
            view,
            command: String::new(),
            long: LONG,
            hertz: ask.hertz.unwrap_or(HERTZ),
            input: ask.input.clone(),
            inputs,
            sweep: ask.sweep.clone(),
            ends: ask.ends.unwrap_or_default(),
            signals: ask.signals.clone().unwrap_or_default(),
            all: Vec::new(),
            has: Vec::new(),
            parts,
            left_out,
            usual: stand_ins,
            fed,
            is_loose,
            runs: Runs::default(),
            rest: Record::default(),
            bands: Vec::new(),
            ranges: Vec::new(),
            trouble: None,
        };
        let is_own = match view {
            View::Rest => true,
            View::Time => ask.long.is_none(),
            View::Frequencies => ask.hertz.is_none(),
            View::Sweep => ask.sweep.is_none() && ask.ends.is_none(),
        };
        let told_command = tab.filter(|_| is_own).map(|t| t.command.clone());
        found.command = match (told_command, view) {
            (Some(command), _) => {
                match own.analysis(command.lines().next().unwrap_or_default())? {
                    Analysis::Transient { stop, .. } => found.long = stop,
                    Analysis::SmallSignal { start, stop, .. } => found.hertz = [start, stop],
                    Analysis::Sweep(all) => {
                        let Some(s) = all.first() else { return Err("the sweep has no values".to_owned()) };
                        let part = found.parts.iter().find(|p| p.element.eq_ignore_ascii_case(&s.name));
                        found.sweep = Some(part.map_or(s.name.clone(), |p| p.name.clone()));
                        found.ends = [s.start, s.stop];
                    }
                    Analysis::OperatingPoint => {}
                }
                command
            }
            (None, View::Rest) => ".op".to_owned(),
            (None, View::Time) => {
                let usual = pace.map_or(LONG, |(short, long)| (TURNS * long).min(MOST_TURNS * short));
                found.long = ask.long.unwrap_or(usual);
                let shortest = pace.map_or(f64::INFINITY, |p| p.0);
                let step = (found.long / 1000.0).min((shortest / 40.0).max(found.long / 50_000.0));
                format!(".tran {step:e} {:e} 0 {step:e}", found.long)
            }
            (None, View::Frequencies) => {
                let [a, b] = found.hertz;
                format!(".ac dec {DECADE} {a:e} {b:e}")
            }
            (None, View::Sweep) => {
                let usual = found.parts.iter().filter(sweeps).min_by_key(|p| p.unit == Unit::OHM).map(|p| p.name.clone());
                let name = ask.sweep.clone().or(usual).ok_or("nothing here has a value that can be swept")?;
                let is_heat = name.eq_ignore_ascii_case("temp");
                let part = found.parts.iter().find(|p| p.name.eq_ignore_ascii_case(&name));
                let (element, usual) = match part {
                    _ if is_heat => ("temp".to_owned(), [-40.0, 85.0]),
                    Some(p) if !sweeps(&p) => return Err(format!("{name} can't be swept. Sources, resistors and temp can")),
                    // A resistor of nothing is a short.
                    Some(p) if p.unit == Unit::OHM => (p.element.clone(), [0.1 * p.value, 2.0 * p.value]),
                    Some(p) => (p.element.clone(), [0.0, 2.0 * p.value]),
                    None => return Err(format!("{name} has no value that can be swept")),
                };
                found.sweep = Some(if is_heat { "temp".to_owned() } else { name });
                found.ends = ask.ends.unwrap_or(usual);
                let [a, b] = found.ends;
                if a == b {
                    return Err("the sweep ends where it starts".to_owned());
                }
                format!(".dc {element} {a:e} {b:e} {:e}", (b - a) / SWEEP)
            }
        };
        let study = Study::new(&circuit, &sources, Some(&found.command))?;
        let command = study.commands.first().cloned().ok_or("no analysis is given")?;
        found.all = study.signals(&command)?;
        let mut is_chosen = false;
        if ask.signals.is_none() {
            let told = tab.map(|t| t.signals.clone()).filter(|s| !s.is_empty());
            is_chosen = told.is_none() && view != View::Rest;
            found.signals = told.unwrap_or_else(|| first(&found.all, &found.fed));
        }

        // The state at rest first, as it says what is wrong with the circuit.
        let all = study.signals(".op")?;
        match study.run(".op", &all, &mut |_| progress(0.0)) {
            Ok(rest) => found.rest = rest,
            Err(why) if view == View::Rest => {
                found.trouble = Some(why);
                return Ok(found);
            }
            Err(_) => {}
        }
        let mut has = HashSet::new();
        let most = if view == View::Rest { usize::MAX } else { KEPT };
        let queue = found.signals.iter().chain(wanted).chain(&found.all);
        found.has = queue.filter(|s| has.insert((*s).clone())).take(most.max(found.signals.len() + wanted.len())).cloned().collect();

        let with = match (view, &ask.input, &ask.drive) {
            (View::Frequencies, Some(name), _) => Some(study.driven_by(name)?),
            (View::Frequencies, None, None) if !is_set => {
                let first = found.inputs.first().ok_or("nothing drives this circuit. Put a signal in at a net")?;
                found.input = Some(first.clone());
                Some(study.driven_by(first)?)
            }
            (View::Frequencies, None, None) => {
                found.input = found.inputs.first().cloned();
                None
            }
            _ => None,
        };
        let is_plain = ask.also == Also::Nothing;
        let share = if is_plain { 1.0 } else { 0.1 };
        let base = study.run_with(with.as_ref(), &command, &found.has, &mut |part| progress(share * part));
        found.runs.base = match base {
            Ok(base) => base,
            Err(why) => {
                found.trouble = Some(why);
                return Ok(found);
            }
        };
        found.trouble.clone_from(&found.runs.base.stopped);
        if is_chosen {
            // A supply that stands still says nothing.
            let base = &found.runs.base;
            let lives = |s: &String| base.curve(s).is_some_and(|c| c.lives());
            if found.signals.iter().any(lives) {
                found.signals.retain(lives);
            }
        }
        let points = found.runs.base.axis.len().max(1);
        let cases = match &ask.also {
            Also::Nothing => Vec::new(),
            Also::Values(part, values) => Case::steps(&found.parts, part, &Case::values(values)?)?,
            Also::Spread => {
                let seen = (found.signals.len() + wanted.len()).max(1);
                Case::spread(&found.parts, (ROOM / (points * seen)).clamp(20, SPREAD))
            }
        };
        if !cases.is_empty() && found.trouble.is_none() {
            let fits = (ROOM / (points * cases.len())).max(found.signals.len() + wanted.len());
            found.has.truncate(fits);
            let on = |part: f64| progress(share + (1.0 - share) * part);
            let base = std::mem::take(&mut found.runs.base);
            match study.run_cases(&command, &found.has, with.as_ref(), cases, &on) {
                Ok(runs) => found.runs = Runs { base, ..runs },
                Err(why) => (found.runs.base, found.trouble) = (base, Some(why)),
            }
        }
        if ask.also == Also::Spread {
            found.bands = found.signals.iter().map(|s| found.runs.band(s)).collect();
            found.ranges = found.signals.iter().map(|s| found.runs.ranges(&found.parts, s)).collect();
        }
        Ok(found)
    }

    /// Whether no net has any voltage, as nothing feeds the circuit.
    pub fn is_dead(&self) -> bool {
        let is_still = |c: &Curve| match &c.samples {
            Samples::Real(v) => v.iter().all(|v| v.abs() < 1e-9),
            Samples::Complex(_) => false,
        };
        let mut volts = self.rest.curves.iter().filter(|c| c.name.starts_with("V(")).peekable();
        volts.peek().is_some() && volts.all(is_still)
    }

    pub fn curve(&self, signal: &str) -> Option<&Curve> {
        self.runs.base.curve(signal)
    }

    /// The value of a signal once all has settled.
    pub fn at_rest(&self, signal: &str) -> Option<(f64, Unit)> {
        let curve = self.rest.curve(signal)?;
        match &curve.samples {
            Samples::Real(v) => Some((*v.first()?, curve.unit)),
            Samples::Complex(_) => None,
        }
    }
}
