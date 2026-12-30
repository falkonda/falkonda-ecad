//! `ecad simulate --step`, `--spread` and `--worst`: the same analysis with other values.

use ecad_simulate::{Case, Drive, Matter, Record, Runs, Study, Vary, numbers};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// How many cases a spread has if nobody says.
const COUNT: usize = 200;

/// What to change, from the command line.
#[derive(Default)]
pub struct Changes<'a> {
    /// `R1=1k,2k`
    pub step: Option<&'a str>,
    pub spread: Option<usize>,
    pub worst: bool,
    /// `R1=0.1%`, or `R=5%` for all of a kind.
    pub tolerances: Vec<&'a str>,
    pub input: Option<&'a str>,
    /// `/in=0.1,1k`
    pub signal: Option<&'a str>,
    /// `/VIN=12`
    pub supplies: Vec<&'a str>,
}

impl<'a> Changes<'a> {
    /// Takes an option if it is one of these.
    pub fn read(&mut self, options: &mut &[&'a str]) -> Result<bool, String> {
        *options = match *options {
            ["--step", what, rest @ ..] => {
                self.step = Some(what);
                rest
            }
            ["--spread", rest @ ..] => {
                let count = rest.first().and_then(|n| n.parse().ok());
                self.spread = Some(count.unwrap_or(COUNT).clamp(10, 10_000));
                &rest[usize::from(count.is_some())..]
            }
            ["--worst", rest @ ..] => {
                self.worst = true;
                rest
            }
            ["--tolerance", what, rest @ ..] => {
                self.tolerances.push(what);
                rest
            }
            ["--input", what, rest @ ..] => {
                self.input = Some(what);
                rest
            }
            ["--signal", what, rest @ ..] => {
                self.signal = Some(what);
                rest
            }
            ["--supply", what, rest @ ..] => {
                self.supplies.push(what);
                rest
            }
            _ => return Ok(false),
        };
        Ok(true)
    }

    pub fn is_empty(&self) -> bool {
        self.step.is_none() && self.spread.is_none() && !self.worst
    }

    /// The nets that get a steady voltage.
    pub fn supplies(&self) -> Result<Vec<(&'a str, f64)>, String> {
        let read = |text: &&'a str| {
            let wrong = || format!("expected a net and volts: --supply /VIN=12, not {text}");
            let (net, volts) = text.split_once('=').ok_or_else(wrong)?;
            match Case::values(volts)?[..] {
                [volts] => Ok((net, volts)),
                _ => Err(wrong()),
            }
        };
        self.supplies.iter().map(read).collect()
    }

    /// The sine that is put in at a net.
    pub fn drive(&self) -> Result<Option<Drive>, String> {
        let Some(signal) = self.signal else { return Ok(None) };
        let wrong = || format!("expected a net, volts and hertz: --signal /in=0.1,1k, not {signal}");
        let (net, rest) = signal.split_once('=').ok_or_else(wrong)?;
        let [volts, hertz] = Case::values(rest)?[..] else { return Err(wrong()) };
        Ok(Some(Drive { net: net.to_owned(), volts, hertz }))
    }

    /// The source that a small signal comes in by. If the schematic doesn't say, it is the most likely one.
    pub fn input(&self, study: &Study, command: &str) -> Result<Option<Case>, String> {
        if !command.to_lowercase().starts_with(".ac") {
            return Ok(None);
        }
        if self.signal.is_some() && self.input.is_none() {
            return Ok(None);
        }
        let (all, is_set) = study.inputs()?;
        match (self.input, all.first()) {
            (Some(name), _) => study.driven_by(name).map(Some),
            (None, Some(first)) if !is_set => {
                eprintln!("no source says that it is for small signals, so 1 V comes in at {first} (--input for another)");
                study.driven_by(first).map(Some)
            }
            _ => Ok(None),
        }
    }

    fn parts(&self, study: &Study, told: &HashMap<String, f64>) -> Result<Vec<Vary>, String> {
        let mut parts = study.parts(told)?;
        for text in &self.tolerances {
            let (name, off) = text.split_once('=').ok_or(format!("expected R1=5% or R=5%, not {text}"))?;
            let off: f64 = off.trim_end_matches('%').parse().map_err(|_| format!("{off} is no tolerance"))?;
            let is_kind = !name.contains(|c: char| c.is_ascii_digit());
            let is_it = |p: &&mut Vary| match is_kind {
                true => p.name.trim_end_matches(|c: char| c.is_ascii_digit()).eq_ignore_ascii_case(name),
                false => p.name.eq_ignore_ascii_case(name),
            };
            let mut found = 0;
            parts.iter_mut().filter(is_it).for_each(|p| {
                p.tolerance = off / 100.0;
                found += 1;
            });
            if found == 0 {
                return Err(format!("no part {name} has a value that can vary"));
            }
        }
        Ok(parts)
    }

    /// Runs the cases and tells what comes of them.
    pub fn work(
        &self,
        study: &Study,
        command: &str,
        signals: &[String],
        input: Option<&Case>,
        told: &HashMap<String, f64>,
    ) -> Result<bool, String> {
        let parts = self.parts(study, told)?;
        let is_whole = AtomicBool::new(true);
        let run = |cases: Vec<Case>| -> Result<Runs, String> {
            let runs = study.run_cases(command, signals, input, cases, &|_| true)?;
            if let Some(why) = &runs.reason {
                eprintln!("warning: {} cases have no result: {why}", runs.failed);
                is_whole.store(false, Ordering::Relaxed);
            }
            Ok(runs)
        };
        if let Some(step) = self.step {
            let (name, values) = step.split_once('=').ok_or("expected a part and its values: --step R1=1k,2k,5k")?;
            let runs = run(Case::steps(&parts, name, &Case::values(values)?)?)?;
            for signal in signals.iter().filter(|s| runs.base.curve(s).is_some_and(|c| !numbers(&runs.base, c).is_empty())) {
                println!("{signal}");
                let row = |words: &str, r: &Record| {
                    let all = r.curve(signal).map(|c| numbers(r, c)).unwrap_or_default();
                    let cell = |n: &ecad_simulate::Number| format!("{} {}", n.words, n.unit.write(n.value));
                    println!("  {words:<14}{}", all.iter().map(cell).collect::<Vec<_>>().join("   "));
                };
                row("as drawn", &runs.base);
                runs.cases.iter().for_each(|(case, r)| row(&case.words, r));
            }
        }
        let count = match (self.spread, self.worst) {
            (None, false) => return Ok(is_whole.into_inner()),
            (count, _) => count.unwrap_or(COUNT),
        };
        let runs = run(Case::spread(&parts, count))?;
        println!("{} cases with each part somewhere within its tolerance", runs.cases.len());
        for signal in signals {
            for range in runs.ranges(&parts, signal).into_iter().filter(|r| !r.matters.is_empty()) {
                let from = range.matters.iter().take(3).map(|m: &Matter| format!("{} {:.0} %", m.name, 100.0 * m.share));
                let from: Vec<String> = from.collect();
                let from = if from.is_empty() { String::new() } else { format!("   from {}", from.join(", ")) };
                println!("  {signal} {}: {}   {}{from}", range.words, range.unit.write(range.usual), range.write());
                if self.worst && !range.matters.is_empty() {
                    let worst = run(Case::worst(&parts, &range.matters).to_vec())?;
                    let worst = worst.ranges(&[], signal).into_iter().find(|w| w.words == range.words);
                    worst.iter().for_each(|w| println!("      at worst {}", w.write()));
                }
            }
        }
        Ok(is_whole.into_inner())
    }
}
