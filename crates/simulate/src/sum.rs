//! The numbers that say most about a curve: how high it gets, and up to which frequency it goes.

use crate::run::{Curve, Record};
use crate::unit::Unit;
use crate::vary::{Matter, Runs, Vary, level};
use ecad_sim::Samples;

/// One such number.
#[derive(Clone, PartialEq, Debug)]
pub struct Number {
    /// `most`, `up to`
    pub words: &'static str,
    pub value: f64,
    pub unit: Unit,
}

/// How a number spreads over many cases.
#[derive(Clone, PartialEq, Debug)]
pub struct Range {
    pub words: &'static str,
    pub unit: Unit,
    /// As drawn.
    pub usual: f64,
    pub least: f64,
    pub most: f64,
    /// The parts that it comes from.
    pub matters: Vec<Matter>,
}

/// The numbers of a curve. For one point its value, over time least, most, average and end, and for
/// frequencies the highest gain, where that is, and where it is 3 dB less on both sides.
pub fn numbers(record: &Record, curve: &Curve) -> Vec<Number> {
    let axis = &record.axis;
    let of = |words, value, unit| Number { words, value, unit };
    match &curve.samples {
        Samples::Real(v) if v.is_empty() => Vec::new(),
        Samples::Real(v) if axis.len() < 2 => vec![of("at rest", v[0], curve.unit)],
        Samples::Real(v) => {
            let least = v.iter().copied().fold(f64::INFINITY, f64::min);
            let most = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            // Next to large values, what is left of small ones is no signal.
            let noise = 1e-9 * least.abs().max(most.abs());
            let plain = |v: f64| if v.abs() < noise { 0.0 } else { v };
            let mut out = vec![of("least", plain(least), curve.unit), of("most", plain(most), curve.unit)];
            if record.unit == Unit::SECOND {
                let steps = axis.windows(2).zip(v.windows(2));
                let area: f64 = steps.map(|(x, y)| 0.5 * (x[1] - x[0]) * (y[0] + y[1])).sum();
                let average = area / (axis[axis.len() - 1] - axis[0]);
                out.push(of("average", plain(average), curve.unit));
                out.push(of("at the end", plain(v[v.len() - 1]), curve.unit));
            }
            out
        }
        Samples::Complex(v) => {
            let sizes: Vec<f64> = v.iter().map(|v| v.magnitude()).collect();
            let top = (0..sizes.len()).rev().max_by(|&a, &b| sizes[a].total_cmp(&sizes[b]));
            let Some(top) = top.filter(|&top| sizes[top] > 0.0) else { return Vec::new() };
            let mut out = vec![of("highest", level(&curve.samples, top), Unit::Decibel), of("at", axis[top], record.unit)];
            let limit = sizes[top] / std::f64::consts::SQRT_2;
            // Between two points, frequencies and sizes are both taken as logarithms.
            let cut = |a: usize, b: usize| {
                let part = (limit / sizes[a]).ln() / (sizes[b] / sizes[a]).ln();
                axis[a] * (axis[b] / axis[a]).powf(part)
            };
            if let Some(low) = (0..top).rev().find(|&i| sizes[i] < limit) {
                out.push(of("from", cut(low, low + 1), record.unit));
            }
            if let Some(high) = (top..sizes.len()).find(|&i| sizes[i] < limit) {
                out.push(of("up to", cut(high - 1, high), record.unit));
            }
            out
        }
    }
}

impl Runs {
    /// How the numbers of a signal spread.
    pub fn ranges(&self, parts: &[Vary], signal: &str) -> Vec<Range> {
        let Some(curve) = self.base.curve(signal) else { return Vec::new() };
        let of = |n: Number| {
            let get = |r: &Record| {
                let all = numbers(r, r.curve(signal)?);
                all.into_iter().find(|o| o.words == n.words).map(|o| o.value)
            };
            self.range(n.words, n.unit, parts, n.value, get)
        };
        // Where it is highest jumps about on a flat curve.
        numbers(&self.base, curve).into_iter().filter(|n| n.words != "at").map(of).collect()
    }

    /// The same for any number of a run.
    pub fn range(
        &self,
        words: &'static str,
        unit: Unit,
        parts: &[Vary],
        usual: f64,
        get: impl Fn(&Record) -> Option<f64>,
    ) -> Range {
        let all: Vec<Option<f64>> = self.cases.iter().map(|(_, r)| get(r).filter(|v| v.is_finite())).collect();
        let (least, most) = all.iter().flatten().fold((usual, usual), |(a, b), v| (a.min(*v), b.max(*v)));
        // What is left of rounding is no spread.
        let little = if unit == Unit::Decibel { 0.005 } else { 1e-6 * least.abs().max(most.abs()) };
        if most - least <= little {
            return Range { words, unit, usual, least: usual, most: usual, matters: Vec::new() };
        }
        Range { words, unit, usual, least, most, matters: self.matters_of(parts, &all) }
    }
}

impl Range {
    /// `4.1 to 4.4 V`
    pub fn write(&self) -> String {
        let [a, b] = [self.least, self.most].map(|v| self.unit.write(v));
        if a == b { a } else { format!("{a} to {b}") }
    }
}
