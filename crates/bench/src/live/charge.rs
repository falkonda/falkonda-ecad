//! Chips that fill a lithium cell, and those that cut it off before it breaks.
//!
//! Chargers work as the TP4056 and what was made after the LTC4054: little current into an empty cell, then
//! a steady one, then a steady voltage, and off when a tenth of the current is left. The figures are those
//! of the BL4056 (https://dtsheet.com/doc/1358867/bl4056), a TP4056 by another name.

use super::build::{Plan, Power};
use super::ports::{Acts, Chip, Drive, Input, Scale, Sense};
use crate::element::{Does, End};
use crate::known::{self, ChipKind};
use crate::view::is_called;
use ecad_roles::PadRef;
use std::fmt::Write;

/// The voltage that it fills a cell to, and how far that falls when the current rises to its most, in volts.
const FULL: f64 = 4.2;
const SAGS: f64 = 0.01;
/// It begins again when the cell is so far below.
const AGAIN: f64 = 0.18;
/// Below this voltage a cell gets only a tenth of the current.
const EMPTY: f64 = 2.9;
const TENTH: f64 = 0.1;
/// Its supply: when it wakes and sleeps, and how far above the cell it has to be for that.
const WAKES: [f64; 2] = [3.7, 3.5];
const ABOVE: [f64; 2] = [0.14, 0.08];
/// What its transistor resists when it is wide open.
const OPEN: f64 = 0.65;
/// The parts of its supply between which the pin for warmth lets it work. Joined to ground, it isn't asked.
const COLD: [f64; 2] = [0.80, 0.79];
const HOT: [f64; 2] = [0.46, 0.45];
const UNASKED: [f64; 2] = [0.03, 0.02];
/// How long it takes to believe something, in seconds.
const BELIEVES: f64 = 1.8e-3;
/// What its lights' pins resist: 0.3 V at 5 mA.
const LIGHT: f64 = 60.0;
/// The part of its current that comes out at the pin for the resistor, for 1 V there: 1200 V / R is the current.
const PIN: f64 = 1200.0;

/// Protection of one cell, with figures of the DW01A
/// (https://uelectronics.com/wp-content/uploads/2021/05/Datasheet-DW01A.pdf): too full and good again, too
/// empty and good again, in volts of the cell.
const OVER: [f64; 2] = [4.28, 4.08];
const UNDER: [f64; 2] = [2.4, 3.0];
/// Too much current and a short circuit, in volts at its transistors.
const MUCH: f64 = 0.16;
const SHORT: f64 = 1.0;
/// How long each has to last, in seconds.
const LATE: [f64; 4] = [80e-3, 40e-3, 10e-3, 300e-6];
/// How soon it lets go again.
const SOON: f64 = 1e-3;

/// What a charger does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Stage {
    /// Its supply, its cell or the warmth isn't right.
    #[default]
    Off,
    Fills,
    Full,
}

/// The inputs of a charger, by their places.
const SUPPLY: usize = 0;
const HEAD: usize = 1;
const IS_COLD: usize = 2;
const IS_WARM_ENOUGH: usize = 3;
const IS_ASKED: usize = 4;
const IS_HIGH: usize = 5;
const FLOWS: usize = 6;
const IS_ON: usize = 7;

impl Stage {
    /// What it does next: whether its current flows, and its two lights.
    pub fn react(&mut self, now: &[bool]) -> Vec<Drive> {
        let is_warm = !now[IS_ASKED] || !now[IS_COLD] && now[IS_WARM_ENOUGH];
        let is_ready = now[SUPPLY] && now[HEAD] && is_warm && now[IS_ON];
        *self = match self {
            _ if !is_ready => Stage::Off,
            Stage::Full if now[IS_HIGH] => Stage::Full,
            Stage::Fills if now[IS_HIGH] && !now[FLOWS] => Stage::Full,
            _ => Stage::Fills,
        };
        let lit = |is_lit: bool| if is_lit { Drive::Low } else { Drive::Off };
        vec![Drive::of(*self == Stage::Fills), lit(*self == Stage::Fills), lit(*self == Stage::Full)]
    }
}

/// What a protection has seen that isn't over yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Guard {
    is_over: bool,
    is_under: bool,
    is_much: bool,
    is_short: bool,
}

impl Guard {
    /// The inputs: above the voltage where a cell is too full, below that where it is good again, above that
    /// where it is too empty, too much current, a short circuit. The outputs: the transistor that lets the cell
    /// give, and the one that lets it take.
    pub fn react(&mut self, now: &[bool]) -> Vec<Drive> {
        let &[is_full, is_alive, is_much, is_short] = now else { return Vec::new() };
        self.is_under = !is_alive;
        self.is_over = is_full;
        // While it is too full, the current goes through the diode of a transistor and tells nothing.
        self.is_much = is_much && !is_full;
        self.is_short = is_short && !is_full;
        let gives = !(self.is_under || self.is_much || self.is_short);
        vec![Drive::of(gives), Drive::of(!self.is_over)]
    }

    pub fn delay_to(&self, k: usize, drive: Drive) -> f64 {
        let [over, under, much, short] = LATE;
        match (drive, k) {
            (Drive::Low, 1) => over,
            (Drive::Low, _) if self.is_short => short,
            (Drive::Low, _) if self.is_much => much,
            (Drive::Low, _) => under,
            _ => SOON,
        }
    }
}

impl Plan<'_> {
    pub(super) fn chargers(&mut self, parts: &[u32]) {
        for (i, e) in self.bench.elements.iter().enumerate() {
            let Does::Charger { amps } = e.does else { continue };
            self.without.insert(i);
            let ends = [0, 1, 2].map(|k| self.node(e.ends[k]));
            self.charger(e.part, &ends, amps);
        }
        for &part in parts {
            if self.view.known(part).is_some_and(|k| k.kind == ChipKind::Protector) {
                let _ = self.guard(part);
            }
        }
    }

    /// The pad with one of these names.
    fn named(&self, part: u32, names: &[&str]) -> Option<PadRef> {
        self.view.by_number(part).into_iter().find(|r| is_called(&self.view.pin(*r), names))
    }

    fn sees(&mut self, node: &str, ground: &str, scale: Scale, [up, down]: [f64; 2]) -> Input {
        let (node, ground) = (self.nodes.at(node), self.nodes.at(ground));
        Input::Senses(Sense { node, ground, scale, up, down, is_high: false })
    }

    fn charger(&mut self, part: u32, [high, cell, low]: &[String; 3], amps: f64) {
        let own = |s: &str| format!("{s}g{part}");
        let [one, runs, over, share] = ["one", "runs", "over", "share"].map(own);
        // Weak sun: its supply falls until it is only just above the cell, and the current is what comes. The
        // real one goes on and off all the time then, which comes to the same.
        let _ = writeln!(
            self.text,
            "V{one} {one} 0 1\nR{runs} {runs} 0 1e6\nB{over} {over} 0 V=v({high},{cell})\n\
             B{part}g {high} m{part}g I=max(0,v({runs}))*max(0,min(\
             {amps:e}*({TENTH}+{}*(0.5+0.5*tanh(50*(v({cell},{low})-{EMPTY})))),\
             min({amps:e}*(v({high},{cell})-{})/{},v({high},{cell})/{OPEN})))*min(1,max(0,({FULL}-v({cell},{low}))/{SAGS}))\n\
             V{part}g m{part}g {cell} 0\nB{share} {share} 0 V=i(V{part}g)/{amps:e}\n\
             Bo{part}g {high} {low} I=150u*tanh(max(0,v({high},{low})))",
            1.0 - TENTH,
            ABOVE[1],
            ABOVE[0] - ABOVE[1],
        );
        if let Some(pin) = self.named(part, &["PROG", "ISET", "IPROG"]) {
            let pin = self.node(End::Pad(pin));
            let _ = writeln!(self.text, "Bp{part}g 0 {pin} I=i(V{part}g)/{PIN}");
        }
        let supply = Scale::Of(self.nodes.at(high));
        let mut inputs = vec![
            self.sees(high, low, Scale::Volts, WAKES),
            self.sees(&over, "0", Scale::Volts, ABOVE),
        ];
        match self.named(part, &["TEMP", "NTC", "TS"]) {
            Some(pad) => {
                let pin = self.node(End::Pad(pad));
                self.resistor(&format!("R{part}gt"), &pin, low, 1e9);
                for steps in [COLD, HOT, UNASKED] {
                    let input = self.sees(&pin, low, supply, steps);
                    inputs.push(input);
                }
            }
            None => inputs.extend([false, true, false].map(Input::Always)),
        }
        inputs.push(self.sees(cell, low, Scale::Volts, [FULL - AGAIN + 0.02, FULL - AGAIN]));
        inputs.push(self.sees(&share, "0", Scale::Volts, [TENTH + 0.02, TENTH]));
        inputs.push(match self.named(part, &["CE"]) {
            Some(pad) => {
                let pin = self.node(End::Pad(pad));
                self.sees(&pin, low, Scale::Volts, [1.2, 0.6])
            }
            None => Input::Always(true),
        });
        let mut outputs = vec![Some(self.output(&runs, Some((&one, 1.0, 0)), Some(("0", 1.0, 0)), Drive::Low))];
        for names in [&["CHRG", "CHG", "STAT"][..], &["STDBY", "DONE", "FULL"]] {
            let pin = self.named(part, names).map(|r| self.node(End::Pad(r)));
            outputs.push(pin.map(|p| self.output(&p, None, Some((low, LIGHT, 0)), Drive::Off)));
        }
        let acts = Acts::Charger(Stage::Off);
        self.chips.push(Chip { power: None, inputs, outputs, acts, delay: BELIEVES, wait: None });
        self.works.push(part);
        let says = "fills in three steps and stops, by usual figures of its kind; it doesn't get slower when it is \
                    hot, and in weak sun it takes evenly what comes";
        self.outside.insert(part, says.to_owned());
    }

    /// Two comparators at the cell and two at what its transistors lose.
    fn guard(&mut self, part: u32) -> Option<()> {
        let v = self.view;
        let has_names = self.named(part, &["VCC", "VDD"]).is_some();
        // Those in a package with six legs without names are all alike.
        let pick = |names: &[&str], number: u32| match has_names {
            true => self.named(part, names),
            false => self.pad(part, number).filter(|_| v.by_number(part).len() == 6),
        };
        let gives = pick(&["OD", "DO", "DOUT"], 1)?;
        let looks = pick(&["CS", "VM", "V-"], 2)?;
        let takes = pick(&["OC", "CO", "COUT"], 3)?;
        let supply = pick(&["VCC", "VDD"], 5)?;
        let ground = pick(&["GND", "VSS"], 6)?;
        let [gives, looks, takes, high, low] =
            [gives, looks, takes, supply, ground].map(|r| self.node(End::Pad(r)));
        // Instead of what held its transistors on.
        let own = self.bench.elements.iter().enumerate();
        let own = own.filter(|(_, e)| e.part == part && matches!(e.does, Does::Resistor { .. }));
        self.without.extend(own.map(|e| e.0));
        let _ = writeln!(self.text, "R{part}gc {looks} {low} 1e8");
        let mut inputs = Vec::new();
        for (node, steps) in [
            (&high, OVER),
            (&high, [UNDER[1], UNDER[0]]),
            (&looks, [MUCH, 0.9 * MUCH]),
            (&looks, [SHORT, 0.9 * SHORT]),
        ] {
            let input = self.sees(node, &low, Scale::Volts, steps);
            inputs.push(input);
        }
        // Below that it does nothing at all, and its transistors stay off.
        let power = self.wakes(&Power { high: high.clone(), low: low.clone() }, 1.0);
        let mut side = |node: &str| {
            Some(self.output(node, Some((&high, 1e3, 0)), Some((&low, 1e3, 0)), Drive::High))
        };
        let outputs = vec![side(&gives), side(&takes)];
        let acts = Acts::Guard(Guard::default());
        self.chips.push(Chip { power, inputs, outputs, acts, delay: SOON, wait: None });
        self.works.push(part);
        let is_own = known::chip(&v.names(part)).is_some() && v.names(part).contains("DW01");
        let of = if is_own { "" } else { ", all by the figures of a DW01A" };
        let says = format!("cuts the cell off when it is too full, too empty or shorted{of}; too much current from the charger is missing");
        self.outside.insert(part, says);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Drive::{High, Low, Off};

    const READY: [bool; 8] = [true, true, false, true, true, false, false, true];

    fn with(changes: &[(usize, bool)]) -> [bool; 8] {
        let mut out = READY;
        changes.iter().for_each(|&(k, b)| out[k] = b);
        out
    }

    #[test]
    fn a_charger_fills_stops_and_begins_again() {
        let mut stage = Stage::Off;
        assert_eq!(stage.react(&READY), [High, Low, Off]);
        // The current is small at first, which doesn't mean that the cell is full.
        assert_eq!(stage.react(&with(&[(FLOWS, true)])), [High, Low, Off]);
        assert_eq!(stage.react(&with(&[(FLOWS, true), (IS_HIGH, true)])), [High, Low, Off]);
        assert_eq!(stage.react(&with(&[(IS_HIGH, true)])), [Low, Off, Low]);
        assert_eq!(stage.react(&with(&[(IS_HIGH, true)])), [Low, Off, Low]);
        assert_eq!(stage.react(&READY), [High, Low, Off]);
    }

    #[test]
    fn a_charger_waits_for_good_weather() {
        for bad in [(SUPPLY, false), (HEAD, false), (IS_COLD, true), (IS_WARM_ENOUGH, false), (IS_ON, false)] {
            assert_eq!(Stage::Fills.react(&with(&[bad])), [Low, Off, Off]);
        }
        // With the pin for warmth at ground nobody asks how warm it is.
        assert_eq!(Stage::Off.react(&with(&[(IS_WARM_ENOUGH, false), (IS_ASKED, false)])), [High, Low, Off]);
    }

    #[test]
    fn a_guard_cuts_off_each_way() {
        let mut guard = Guard::default();
        assert_eq!(guard.react(&[false, true, false, false]), [High, High]);
        assert_eq!(guard.react(&[true, true, false, false]), [High, Low]);
        assert_eq!(guard.react(&[true, true, true, false]), [High, Low]);
        assert_eq!(guard.react(&[false, false, false, false]), [Low, High]);
        assert_eq!(guard.delay_to(0, Low), LATE[1]);
        assert_eq!(guard.react(&[false, true, true, false]), [Low, High]);
        assert_eq!(guard.delay_to(0, Low), LATE[2]);
        assert_eq!(guard.react(&[false, true, true, true]), [Low, High]);
        assert_eq!(guard.delay_to(0, Low), LATE[3]);
    }
}
