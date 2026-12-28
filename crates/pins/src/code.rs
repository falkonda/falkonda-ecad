//! The pins as a file for the program, with the names from the schematic.

use crate::Plan;
use crate::skill::{Family, number, port};
use crate::uses::Job;
use std::collections::BTreeSet;
use std::fmt::Write;

/// A file that a program can take its pins from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Code {
    pub name: &'static str,
    pub text: String,
}

/// `LED_RED` of `LED red`, which every language takes as a name.
fn plain(net: &str) -> String {
    let words = net.replace("~{", "N_").replace('}', "").replace('+', "_P").to_uppercase();
    let mut out: String = words.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    if out.ends_with('_') && net.ends_with('-') {
        out.push('N');
    }
    while out.contains("__") {
        out = out.replace("__", "_");
    }
    let out = out.trim_matches('_').to_owned();
    if out.starts_with(|c: char| c.is_ascii_digit()) { format!("NET_{out}") } else { out }
}

/// `pins.h` for C and Arduino, and `pins.py` for chips that run MicroPython.
pub fn code(plan: &Plan) -> Vec<Code> {
    let own = &plan.processor;
    let mut names = BTreeSet::new();
    let mut c = String::new();
    let mut py = String::new();
    for (from, to, new) in plan.places() {
        let net = plan.net_of(from);
        let pin = own.pins[to].name.to_uppercase();
        let base = plain(&net);
        if base.is_empty() {
            continue;
        }
        let more = (2..).map(|k| format!("{base}_{k}"));
        let Some(name) = std::iter::once(base.clone()).chain(more).find(|n| !names.contains(n)) else { continue };
        names.insert(name.clone());
        let which = match &own.pins[from].job {
            Job::Line { which: Some(w), .. } => Some(new.unwrap_or(w).clone()),
            Job::Function(f) => Some(f.clone()),
            _ => None,
        };
        let mut note = format!("pin {}, {}", own.pins[to].number, own.pins[to].name);
        if let Some(which) = which {
            let _ = write!(note, ", {which}");
        }
        if from != to {
            let _ = write!(note, ", was {}", own.pins[from].name);
        }
        match own.family {
            Family::Stm32 => {
                let Some((bank, n)) = port(&pin) else { continue };
                let _ = writeln!(c, "#define {name}_Pin GPIO_PIN_{n} /* {note} */");
                let _ = writeln!(c, "#define {name}_GPIO_Port GPIO{bank}");
                let _ = writeln!(py, "{name} = \"{bank}{n}\"  # {note}");
            }
            Family::Atmega328 => {
                // As Arduino counts them.
                let Some(n) = port(&pin).and_then(|p| match p {
                    ('D', n @ 0..=7) => Some(n.to_string()),
                    ('B', n @ 0..=5) => Some((n + 8).to_string()),
                    ('C', n @ 0..=5) => Some(format!("A{n}")),
                    _ => None,
                }) else {
                    continue;
                };
                let _ = writeln!(c, "#define PIN_{name} {n} /* {note} */");
            }
            Family::Nrf52 => {
                let Some((bank, n)) = port(&pin) else { continue };
                let n = n + 32 * bank.to_digit(10).unwrap_or(0);
                let _ = writeln!(c, "#define PIN_{name} {n} /* {note} */");
                let _ = writeln!(py, "{name} = {n}  # {note}");
            }
            Family::Rp | Family::Esp32 => {
                let Some(n) = number(&pin) else { continue };
                let _ = writeln!(c, "#define PIN_{name} {n} /* {note} */");
                let _ = writeln!(py, "{name} = {n}  # {note}");
            }
        }
    }
    let about = format!("Pins of {} ({}), from the schematic", own.reference, own.name);
    let mut out = vec![Code { name: "pins.h", text: format!("/* {about} */\n#pragma once\n\n{c}") }];
    if !py.is_empty() {
        out.push(Code { name: "pins.py", text: format!("# {about}\n\n{py}") });
    }
    out
}
