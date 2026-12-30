//! The same analysis many times: with other values of a part, with all parts somewhere within their
//! tolerance, and with each at the end that is worst.

use crate::circuit::Circuit;
use crate::run::{Curve, Record, Study};
use crate::unit::Unit;
use crate::value::{number, short};
use ecad_schematic::Design;
use ecad_sim::{Change, Samples, Simulation};
use ecad_spice::{Kind, Shape};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Usual tolerances: resistors are nearly all sold with 1 %, small capacitors with 10 %.
const RESISTOR: f64 = 0.01;
const CAPACITOR: f64 = 0.1;
const INDUCTOR: f64 = 0.2;
/// A part counts from this share of the spread on.
const LITTLE: f64 = 0.005;

/// A part with a value that can be another one.
#[derive(Clone, PartialEq, Debug)]
pub struct Vary {
    /// As on the schematic, `R1`.
    pub name: String,
    pub value: f64,
    pub unit: Unit,
    /// How far it may be off, as a part of the value.
    pub tolerance: f64,
    /// What it is called in an analysis, `.dc R1 1k 2k 10`.
    pub element: String,
    /// Its place among the elements.
    place: usize,
}

/// One run that differs from the plain one.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Case {
    /// `R1 = 2k`
    pub words: String,
    changes: Vec<Change>,
    /// How far each part is off, from -1 to 1 for its whole tolerance.
    off: Vec<f64>,
}

/// An analysis in many cases.
#[derive(Clone, Debug, Default)]
pub struct Runs {
    /// All as drawn.
    pub base: Record,
    pub cases: Vec<(Case, Record)>,
    /// Cases without a result, with the reason of the first.
    pub failed: usize,
    pub reason: Option<String>,
}

/// How much a part has to do with the spread of a signal.
#[derive(Clone, PartialEq, Debug)]
pub struct Matter {
    pub name: String,
    /// Of all of the spread.
    pub share: f64,
    /// What the signal does if the part goes to the upper end of its tolerance.
    pub by: f64,
}

/// The usual tolerance of what a name in a netlist starts with.
fn usual(kind: &Kind) -> f64 {
    match kind {
        Kind::Resistor => RESISTOR,
        Kind::Capacitor => CAPACITOR,
        Kind::Inductor => INDUCTOR,
        _ => 0.0,
    }
}

/// The tolerances that the parts of a schematic have in a field `Tolerance`, or in their value: `10k 1%`.
pub fn told(design: &Design) -> HashMap<String, f64> {
    let percent = |text: &str| {
        let split = |c: char| c.is_whitespace() || matches!(c, '_' | '/' | ',' | '(' | ')');
        let plain = |w: &str| w.trim_start_matches(['±', '+', '-']).strip_suffix('%').and_then(|n| n.parse::<f64>().ok());
        text.split(split).find_map(plain)
    };
    let of = |p: &ecad_schematic::Part| {
        let fields = &design.symbol(p).fields;
        let field = fields.iter().find(|f| f.name.eq_ignore_ascii_case("Tolerance")).map(|f| f.value.trim());
        let field = field.and_then(|t| percent(t).or_else(|| t.trim_start_matches('±').parse().ok()));
        let found = field.or_else(|| percent(&p.value)).filter(|t| (0.0..=90.0).contains(t))?;
        Some((p.reference.to_uppercase(), found / 100.0))
    };
    design.parts.iter().filter_map(of).collect()
}

/// A value as people write it: `2.5k`, `2k5`, `4µ7`.
pub fn value(text: &str) -> Option<f64> {
    let text = text.replace(['µ', 'μ'], "u");
    let middle = text.find(|c: char| "RkKMmunp".contains(c)).filter(|i| text[i + 1..].starts_with(|c: char| c.is_ascii_digit()));
    match middle {
        Some(i) => {
            let end = if text[i..].starts_with('R') { "" } else { &text[i..=i] };
            number(&format!("{}.{}{end}", &text[..i], &text[i + 1..]))
        }
        None => number(&text),
    }
}

/// The name on the schematic of an element. Those inside of models have none.
fn name_of(circuit: &Circuit, element: &str) -> Option<String> {
    if element.contains(['.', '#']) || element.starts_with("vfalkonda_") {
        return None;
    }
    match circuit.items.iter().find(|i| i.name.eq_ignore_ascii_case(element)) {
        Some(item) => Some(item.reference.clone()),
        None => Some(element.to_uppercase()),
    }
}

impl Study<'_> {
    /// The parts that can have another value, in the order of their names. `told` has tolerances that are
    /// known, by names in capitals.
    pub fn parts(&self, told: &HashMap<String, f64>) -> Result<Vec<Vary>, String> {
        let simulation = self.simulation()?;
        let of = |(place, e): (usize, &ecad_spice::Element)| {
            let (value, unit) = match &e.kind {
                Kind::Resistor => (e.settings.get("r")?, Unit::OHM),
                Kind::Capacitor => (e.settings.get("c")?, Unit::FARAD),
                Kind::Inductor => (e.settings.get("l")?, Unit::HENRY),
                Kind::VoltageSource(s) if s.wave.is_none() => (s.dc?, Unit::VOLT),
                Kind::CurrentSource(s) if s.wave.is_none() => (s.dc?, Unit::AMPERE),
                _ => return None,
            };
            let name = name_of(self.circuit(), &e.name)?;
            let tolerance = told.get(&name.to_uppercase()).copied().unwrap_or(usual(&e.kind));
            (value != 0.0).then_some(Vary { name, value, unit, tolerance, element: e.name.clone(), place })
        };
        let mut all: Vec<Vary> = simulation.circuit().elements.iter().enumerate().filter_map(of).collect();
        all.sort_by(|a, b| ecad_schematic::natural_order(&a.name, &b.name));
        Ok(all)
    }

    /// The sources that a signal can come in by, and whether one of them is meant to be for small signals.
    pub fn inputs(&self) -> Result<(Vec<String>, bool), String> {
        let simulation = self.simulation()?;
        let (mut names, mut is_set) = (Vec::new(), false);
        for e in &simulation.circuit().elements {
            if let Kind::VoltageSource(s) | Kind::CurrentSource(s) = &e.kind
                && let Some(name) = name_of(self.circuit(), &e.name)
            {
                let is_meant = s.ac.is_some_and(|(size, _)| size != 0.0);
                is_set |= is_meant;
                // One that does something over time is more likely the signal than a supply.
                names.push((if is_meant { 0 } else if s.wave.is_some() { 1 } else { 2 }, name));
            }
        }
        names.sort_by_key(|n| n.0);
        Ok((names.into_iter().map(|n| n.1).collect(), is_set))
    }

    /// The shortest and the longest time after which a source begins anew, if any does.
    pub fn pace(&self) -> Result<Option<(f64, f64)>, String> {
        let simulation = self.simulation()?;
        let turn = |e: &ecad_spice::Element| {
            let (Kind::VoltageSource(s) | Kind::CurrentSource(s)) = &e.kind else { return None };
            let wave = s.wave.as_ref()?;
            let arg = |i: usize| wave.args.get(i).copied().filter(|v| *v > 0.0);
            match wave.shape {
                Shape::Sine => arg(2).map(|hertz| 1.0 / hertz),
                Shape::Pulse => arg(6),
                Shape::Points => wave.args.iter().rev().nth(1).copied().filter(|t| *t > 0.0),
                _ => None,
            }
        };
        let all = simulation.circuit().elements.iter().filter_map(turn);
        Ok(all.fold(None, |found, t| match found {
            None => Some((t, t)),
            Some((a, b)) => Some((f64::min(a, t), f64::max(b, t))),
        }))
    }

    /// A signal of one volt or ampere comes in by this source and by no other. For frequencies.
    pub fn driven_by(&self, source: &str) -> Result<Case, String> {
        let simulation = self.simulation()?;
        let mut case = Case { words: format!("in at {source}"), ..Case::default() };
        let mut is_there = false;
        for (place, e) in simulation.circuit().elements.iter().enumerate() {
            if matches!(e.kind, Kind::VoltageSource(_) | Kind::CurrentSource(_)) {
                let is_it = name_of(self.circuit(), &e.name).is_some_and(|n| n.eq_ignore_ascii_case(source));
                is_there |= is_it;
                case.changes.push(Change::Small(place, f64::from(u8::from(is_it))));
            }
        }
        if is_there { Ok(case) } else { Err(format!("there is no source {source}")) }
    }

    /// Runs an analysis in all of these cases, on all cores of the pool that this is called in. `with` holds in
    /// each of them. `progress` hears how many are done, and says whether to go on.
    pub fn run_cases(
        &self,
        command: &str,
        signals: &[String],
        with: Option<&Case>,
        cases: Vec<Case>,
        progress: &(dyn Fn(f64) -> bool + Sync),
    ) -> Result<Runs, String> {
        let plain = self.simulation()?;
        let plain = match with {
            Some(case) => plain.changed(&case.changes).map_err(|e| e.to_string())?,
            None => plain,
        };
        let count = (cases.len() + 1) as f64;
        let base = self.run_as(&plain, command, signals, &mut |part| progress(part / count))?;
        let done = AtomicUsize::new(1);
        let run = |case: Case| {
            let go_on = || progress(done.load(Ordering::Relaxed) as f64 / count);
            let other: Result<Simulation, String> = plain.changed(&case.changes).map_err(|e| e.to_string());
            let found = other.and_then(|s| self.run_as(&s, command, signals, &mut |_| go_on()));
            done.fetch_add(1, Ordering::Relaxed);
            (case, found)
        };
        let all: Vec<_> = cases.into_par_iter().map(run).collect();
        let mut runs = Runs { base, ..Runs::default() };
        for (case, found) in all {
            match found {
                Ok(record) if record.stopped.is_none() => runs.cases.push((case, record)),
                Ok(Record { stopped: Some(why), .. }) | Err(why) => {
                    runs.failed += 1;
                    runs.reason.get_or_insert(why);
                }
                Ok(_) => {}
            }
        }
        if !progress(1.0) {
            return Err("stopped".to_owned());
        }
        Ok(runs)
    }
}

impl Case {
    pub(crate) fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Cases with other values of one part, or `temp`, in degrees Celsius.
    pub fn steps(parts: &[Vary], name: &str, values: &[f64]) -> Result<Vec<Case>, String> {
        if name.eq_ignore_ascii_case("temp") {
            let of = |v: &f64| Case { words: format!("{v} °C"), changes: vec![Change::Celsius(*v)], off: Vec::new() };
            return Ok(values.iter().map(of).collect());
        }
        let part = parts.iter().find(|p| p.name.eq_ignore_ascii_case(name));
        let part = part.ok_or_else(|| format!("{name} has no value that can be changed"))?;
        let of = |v: &f64| Case {
            words: format!("{} = {}", part.name, short(*v)),
            changes: vec![Change::Value(part.place, *v)],
            off: Vec::new(),
        };
        Ok(values.iter().map(of).collect())
    }

    /// Reads values as `1k,2k,5k`, or from the first to the last with so many steps: `1k..10k*5`. Those that go
    /// over more than a factor of ten are spread evenly on a scale of tens.
    pub fn values(text: &str) -> Result<Vec<f64>, String> {
        let read = |t: &str| value(t.trim()).ok_or_else(|| format!("`{}` is no value", t.trim()));
        if let Some((from, rest)) = text.split_once("..") {
            let (to, count) = rest.split_once('*').unwrap_or((rest, "5"));
            let (a, b) = (read(from)?, read(to)?);
            let count: usize = count.trim().parse().ok().filter(|n| (2..=200).contains(n)).ok_or("say 2 to 200 steps")?;
            let is_wide = a > 0.0 && b > 0.0 && (b / a).max(a / b) > 10.0;
            let part = |i: usize| i as f64 / (count - 1) as f64;
            return Ok((0..count).map(|i| if is_wide { a * (b / a).powf(part(i)) } else { a + (b - a) * part(i) }).collect());
        }
        let all = text.split([',', ';', ' ']).filter(|t| !t.trim().is_empty()).map(read).collect::<Result<Vec<_>, _>>()?;
        if all.is_empty() { Err("say some values, such as 1k,2k,5k".to_owned()) } else { Ok(all) }
    }

    /// Cases in which each part is anywhere within its tolerance. They are the same each time.
    pub fn spread(parts: &[Vary], count: usize) -> Vec<Case> {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            2.0 * ((state >> 11) as f64 / (1u64 << 53) as f64) - 1.0
        };
        let of = |i: usize| {
            let off: Vec<f64> = parts.iter().map(|_| next()).collect();
            Case::off(parts, format!("case {}", i + 1), off)
        };
        (0..count).map(of).collect()
    }

    fn off(parts: &[Vary], words: String, off: Vec<f64>) -> Case {
        let changed = parts.iter().zip(&off).filter(|(p, _)| p.tolerance > 0.0);
        let changes = changed.map(|(p, off)| Change::Value(p.place, p.value * (1.0 + p.tolerance * off))).collect();
        Case { words, changes, off }
    }

    /// The two cases in which each part is at the end of its tolerance that makes the signal least, and most.
    pub fn worst(parts: &[Vary], matters: &[Matter]) -> [Case; 2] {
        [("least", -1.0), ("most", 1.0)].map(|(words, way)| {
            let of = |p: &Vary| matters.iter().find(|m| m.name == p.name).map_or(0.0, |m| way * m.by.signum());
            Case::off(parts, words.to_owned(), parts.iter().map(of).collect())
        })
    }
}

/// What a signal says at one place of its axis: the size in decibels for small signals.
pub fn level(samples: &Samples, i: usize) -> f64 {
    match samples {
        Samples::Real(v) => v[i],
        Samples::Complex(v) => 20.0 * v[i].magnitude().max(1e-15).log10(),
    }
}

impl Curve {
    /// The value at a place between two points. Small signals are in decibels.
    pub fn at(&self, axis: &[f64], x: f64) -> Option<f64> {
        let count = axis.len();
        let is_down = count > 1 && axis[count - 1] < axis[0];
        let next = axis.partition_point(|a| if is_down { *a > x } else { *a < x });
        let get = |i: usize| level(&self.samples, i);
        match (next.checked_sub(1), next < count) {
            (_, false) => count.checked_sub(1).map(get),
            (None, true) => Some(get(0)),
            (Some(a), true) => {
                let part = match self.samples {
                    Samples::Complex(_) if axis[a] > 0.0 => (x / axis[a]).ln() / (axis[next] / axis[a]).ln(),
                    _ => (x - axis[a]) / (axis[next] - axis[a]),
                };
                Some(get(a) + (get(next) - get(a)) * if part.is_finite() { part } else { 0.0 })
            }
        }
    }
}

impl Runs {
    /// The least and the most of a signal at each point of the plain run. Nothing for two sweeps.
    pub fn band(&self, signal: &str) -> Vec<(f64, f64)> {
        let Some(base) = self.base.curve(signal).filter(|_| self.base.outer.len() < 2) else { return Vec::new() };
        let curves: Vec<(&Curve, &[f64])> =
            self.cases.iter().filter_map(|(_, r)| Some((r.curve(signal)?, &*r.axis))).collect();
        let of = |(i, x): (usize, &f64)| {
            let own = level(&base.samples, i);
            let all = curves.iter().filter_map(|(c, axis)| c.at(axis, *x)).filter(|v| v.is_finite());
            all.fold((own, own), |(low, high), v| (low.min(v), high.max(v)))
        };
        self.base.axis.par_iter().enumerate().map(of).collect()
    }

    /// Which parts the spread of a signal comes from at a place, the most important first.
    pub fn matters(&self, parts: &[Vary], signal: &str, x: f64) -> Vec<Matter> {
        let values: Vec<Option<f64>> = self.cases.iter().map(|(_, r)| r.curve(signal)?.at(&r.axis, x)).collect();
        self.matters_of(parts, &values)
    }

    /// The same for some number that each case has.
    pub(crate) fn matters_of(&self, parts: &[Vary], values: &[Option<f64>]) -> Vec<Matter> {
        let row = |((case, _), v): (&(Case, Record), &Option<f64>)| Some((case.off.clone(), v.filter(|v| v.is_finite())?));
        let rows = self.cases.iter().zip(values).filter_map(row).filter(|r| r.0.len() == parts.len());
        let rows: Vec<(Vec<f64>, f64)> = rows.collect();
        let used: Vec<usize> = (0..parts.len()).filter(|i| parts[*i].tolerance > 0.0).collect();
        if rows.len() < 8 || used.is_empty() {
            return Vec::new();
        }
        let n = rows.len() as f64;
        let mean = rows.iter().map(|r| r.1).sum::<f64>() / n;
        let slopes = match rows.len() > 2 * used.len() {
            true => fit(&rows, &used, mean),
            // Too few cases to tell them apart well: each by itself.
            false => used.iter().map(|&i| {
                let (up, down) = rows.iter().fold((0.0, 0.0), |(u, d), (off, v)| (u + off[i] * (v - mean), d + off[i] * off[i]));
                up / down
            }).collect(),
        };
        let all: f64 = slopes.iter().map(|s| s * s).sum();
        if all <= 0.0 || !all.is_finite() {
            return Vec::new();
        }
        let of = |(&i, by): (&usize, &f64)| Matter { name: parts[i].name.clone(), share: by * by / all, by: *by };
        let mut out: Vec<Matter> = used.iter().zip(&slopes).map(of).filter(|m| m.share >= LITTLE).collect();
        out.sort_by(|a, b| b.share.total_cmp(&a.share));
        out
    }
}

/// The straight lines through many points that fit best: how much each part adds.
fn fit(rows: &[(Vec<f64>, f64)], used: &[usize], mean: f64) -> Vec<f64> {
    // One more for what is there without any of them.
    let n = used.len() + 1;
    let get = |off: &[f64], k: usize| if k + 1 == n { 1.0 } else { off[used[k]] };
    let mut m = vec![vec![0.0; n + 1]; n];
    for (off, v) in rows {
        for a in 0..n {
            for b in 0..n {
                m[a][b] += get(off, a) * get(off, b);
            }
            m[a][n] += get(off, a) * (v - mean);
        }
    }
    for a in 0..n {
        let best = (a..n).max_by(|i, j| m[*i][a].abs().total_cmp(&m[*j][a].abs())).unwrap_or(a);
        m.swap(a, best);
        let pivot = m[a].clone();
        if pivot[a] == 0.0 {
            continue;
        }
        for (i, row) in m.iter_mut().enumerate().filter(|(i, _)| *i != a) {
            let _ = i;
            let by = row[a] / pivot[a];
            row.iter_mut().zip(&pivot).for_each(|(v, p)| *v -= by * p);
        }
    }
    (0..n - 1).map(|a| if m[a][a] == 0.0 { 0.0 } else { m[a][n] / m[a][a] }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sources;
    use std::path::Path;

    const FILTER: &str = "a filter\nV1 in 0 5\nR1 in out 1k\nR2 out 0 1k\nC1 out 0 100n\n";

    fn with<R>(text: &str, f: impl FnOnce(&Study) -> R) -> R {
        let circuit = Circuit::of_netlist(text);
        let sources = Sources::beside(Path::new(""));
        f(&Study::new(&circuit, &sources, Some(".op")).unwrap())
    }

    #[test]
    fn values_are_read() {
        assert_eq!(Case::values("1k, 2k5").unwrap(), [1e3, 2.5e3]);
        let all = Case::values("1k..100k*3").unwrap();
        assert!((all[1] - 10e3).abs() < 1e-6 && all.len() == 3);
        assert_eq!(Case::values("1..3*3").unwrap(), [1.0, 2.0, 3.0]);
        assert!(Case::values("x").is_err() && Case::values("").is_err());
    }

    #[test]
    fn a_part_gets_other_values() {
        with(FILTER, |study| {
            let parts = study.parts(&HashMap::from([("R1".to_owned(), 0.05)])).unwrap();
            let names: Vec<_> = parts.iter().map(|p| (p.name.as_str(), p.tolerance)).collect();
            assert_eq!(names, [("C1", 0.1), ("R1", 0.05), ("R2", 0.01), ("V1", 0.0)]);
            let steps = Case::steps(&parts, "r2", &[1e3, 4e3]).unwrap();
            let runs = study.run_cases(".op", &["V(out)".to_owned()], None, steps, &|_| true).unwrap();
            let end = |r: &Record| level(&r.curves[0].samples, 0);
            assert!((end(&runs.base) - 2.5).abs() < 1e-6);
            assert!((end(&runs.cases[1].1) - 4.0).abs() < 1e-6);
            assert_eq!(runs.cases[1].0.words, "R2 = 4k");
            assert!(Case::steps(&parts, "R9", &[1.0]).is_err());
        });
    }

    #[test]
    fn the_spread_names_the_part_that_matters() {
        with(FILTER, |study| {
            // The 10 % of the capacitor do nothing at rest, and R1 is worse than R2.
            let parts = study.parts(&HashMap::from([("R1".to_owned(), 0.03)])).unwrap();
            let runs = study.run_cases(".op", &["V(out)".to_owned()], None, Case::spread(&parts, 100), &|_| true).unwrap();
            let matters = runs.matters(&parts, "V(out)", 0.0);
            assert_eq!(matters[0].name, "R1");
            assert!((matters[0].share - 0.9).abs() < 0.02, "{matters:?}");
            assert_eq!(matters.len(), 2);
            // 2.5 V times half of what R1 is off, downwards.
            assert!((matters[0].by + 0.0375).abs() < 0.001);
            let (low, high) = runs.band("V(out)")[0];
            let worst = study.run_cases(".op", &["V(out)".to_owned()], None, Case::worst(&parts, &matters).to_vec(), &|_| true).unwrap();
            let [least, most] = [0, 1].map(|i| level(&worst.cases[i].1.curves[0].samples, 0));
            assert!(least < low && low < 2.5 && 2.5 < high && high < most, "{least} {low} {high} {most}");
            assert!((least - 5.0 * 0.99 / (0.99 + 1.03)).abs() < 1e-6);
        });
    }

    #[test]
    fn a_signal_comes_in_by_the_source_that_is_named() {
        with(FILTER, |study| {
            assert_eq!(study.inputs().unwrap(), (vec!["V1".to_owned()], false));
            let case = study.driven_by("v1").unwrap();
            let runs = study.run_cases(".ac dec 10 1 1meg", &["V(out)".to_owned()], Some(&case), Vec::new(), &|_| true).unwrap();
            let curve = &runs.base.curves[0];
            assert!((level(&curve.samples, 0) + 6.02).abs() < 0.01);
            // 3 dB less where the filter ends: 1 / (2 pi 500 Ohm 100 nF).
            let cut = 1.0 / (std::f64::consts::TAU * 500.0 * 100e-9);
            assert!((curve.at(&runs.base.axis, cut).unwrap() + 9.03).abs() < 0.05);
            assert!(study.driven_by("V9").is_err());
        });
    }

    #[test]
    fn cold_and_hot_are_steps_too() {
        with("d\nV1 a 0 5\nR1 a b 1k\nD1 b 0 dd\n.model dd d\n", |study| {
            let steps = Case::steps(&[], "temp", &[-40.0, 85.0]).unwrap();
            let runs = study.run_cases(".op", &["V(b)".to_owned()], None, steps, &|_| true).unwrap();
            let end = |i: usize| level(&runs.cases[i].1.curves[0].samples, 0);
            assert!(end(0) > end(1) + 0.1, "{} {}", end(0), end(1));
        });
    }
}
