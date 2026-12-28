//! What parts are made for: the voltage, the current and the heat that they bear. From the value and the
//! fields of the part, the number of its maker, what the built-in library says of a part with this name, or
//! else what is usual for its size.

use crate::known;
use crate::view::View;
use ecad_library::pack::{Packed, built_in};
use ecad_roles::Kind;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Who says it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum By {
    /// The drawing: the value or a field of the part, or the number of its maker.
    Drawing,
    /// The library that is part of the program, for a part with this name.
    Library,
    /// Common for its family or its size. Not checked against its data sheet.
    Usual,
}

/// What a transistor or diode is made for.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Made {
    /// Between drain and source, collector and emitter, or backwards through a diode.
    pub volts: Option<f64>,
    /// With its heat led away well.
    pub amps: Option<f64>,
    pub watts: Option<f64>,
    /// What it resists when it is on.
    pub ohms: Option<f64>,
    /// Whether it is one with a P channel, or a PNP.
    pub is_p: Option<bool>,
}

/// Numbers with their units, and the word behind each: `30V Vds`, `-3.7A Id`, `0.029 ohms Rds(on)`.
fn amounts(text: &str) -> Vec<(f64, &str, &str)> {
    let words: Vec<&str> =
        text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';')).filter(|w| !w.is_empty()).collect();
    let mut out = Vec::new();
    for (i, word) in words.iter().enumerate() {
        // `600mV@1A` is another matter.
        if word.contains('@') {
            continue;
        }
        let bare = word.trim_start_matches(['-', '+', '±', '~', '−']);
        let digits = bare.bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
        let Ok(number) = bare[..digits].parse::<f64>() else { continue };
        let own = &bare[digits..];
        let (unit, next) = match own.is_empty() {
            true => (words.get(i + 1).copied().unwrap_or(""), i + 2),
            false => (own, i + 1),
        };
        out.push((number, unit, words.get(next).copied().unwrap_or("")));
    }
    out
}

/// Reads what a description says, such as `30V Vds, 5.7A Id, N-Channel MOSFET, SOT-23`.
pub(crate) fn told(text: &str) -> Made {
    let mut out = Made::default();
    for (number, unit, next) in amounts(text) {
        if number == 0.0 {
            continue;
        }
        let next = next.to_ascii_uppercase();
        let is_other = ["VF", "VGS", "VBR", "VC", "IFSM", "QG", "TYP"].iter().any(|w| next.starts_with(w) && !next.starts_with("VCE"));
        let (slot, scale) = match unit {
            "V" if !is_other => (&mut out.volts, 1.0),
            "Vds" | "Vce" | "Vrrm" => (&mut out.volts, 1.0),
            "Vr" => (&mut out.volts, 1.0),
            "kV" => (&mut out.volts, 1e3),
            "A" if !is_other => (&mut out.amps, 1.0),
            "mA" if !is_other => (&mut out.amps, 1e-3),
            "W" => (&mut out.watts, 1.0),
            "mW" => (&mut out.watts, 1e-3),
            "mOhm" | "mΩ" | "mohm" | "mOhms" => (&mut out.ohms, 1e-3),
            "Ohm" | "Ω" | "ohm" | "ohms" | "Ohms" => (&mut out.ohms, 1.0),
            _ => continue,
        };
        // What comes first counts.
        slot.get_or_insert(number * scale);
    }
    // What a JFET lets through without a voltage at its gate is no limit.
    out.amps = out.amps.filter(|a| *a > 0.02);
    let upper = text.to_uppercase();
    let has = |words: &[&str]| words.iter().any(|w| upper.contains(w));
    let (p, n) = (
        has(&["P-CHANNEL", "P-MOS", "P CHANNEL", "PNP"]),
        has(&["N-CHANNEL", "N-MOS", "N CHANNEL", "NPN"]),
    );
    out.is_p = (p != n).then_some(p);
    out
}

/// The transistors and diodes of the library by their names in capitals, without the `x` at their end.
fn semis() -> &'static HashMap<String, &'static Packed> {
    static ALL: OnceLock<HashMap<String, &'static Packed>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut out = HashMap::new();
        let is_one = |name: &str| name.starts_with("Transistor_") || name.starts_with("Diode");
        for library in built_in().symbols.iter().filter(|l| is_one(&l.name)) {
            for part in &library.parts {
                out.entry(part.name.trim_end_matches('x').to_uppercase()).or_insert(part);
            }
        }
        out
    })
}

/// What the library says of the part that a word of the names begins with. What follows may only be about
/// its package or reel: `IRF5401` is no `IRF540`.
fn described(names: &str) -> Option<&'static str> {
    let is_edge = |c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',' | '/' | '_');
    names.split(is_edge).filter(|w| w.len() >= 4 && w.bytes().any(|b| b.is_ascii_digit())).find_map(|word| {
        let least = 4.max(word.len() / 2);
        (least..=word.len()).rev().filter(|&end| word.is_char_boundary(end)).find_map(|end| {
            let goes_on = word[end..].starts_with(|c: char| c.is_ascii_digit())
                && word[..end].ends_with(|c: char| c.is_ascii_digit());
            let part = semis().get(&word[..end]).filter(|_| !goes_on)?;
            Some(part.info.description.as_str())
        })
    })
}

/// The highest voltage between gate and source, where it is less than the 20 V that most bear. From
/// memory of their data sheets.
const GATES: [(&str, f64); 34] = [
    ("AO3400", 12.0), ("AO3401", 12.0), ("AO3402", 12.0), ("AO3415", 8.0), ("AO3416", 8.0), ("AO3413", 8.0),
    ("AO3414", 8.0), ("AO3423", 12.0), ("AO3420", 10.0), ("IRLML6402", 12.0), ("IRLML6401", 8.0),
    ("IRLML2502", 12.0), ("IRLML6344", 12.0), ("IRLML6244", 12.0), ("IRLML6246", 12.0), ("IRLML2244", 12.0),
    ("IRLML2246", 12.0), ("SI2301", 8.0), ("SI2302", 8.0), ("SI2305", 8.0), ("SI2312", 8.0), ("SI2323", 8.0),
    ("DMG2305", 8.0), ("DMG2302", 8.0), ("DMG3415", 8.0), ("DMG3414", 8.0), ("FDN340", 8.0), ("FDN338", 8.0),
    ("FDN337", 8.0), ("FDN306", 8.0), ("NTR4101", 8.0), ("DMG1012", 6.0), ("DMG1013", 6.0), ("BSS806", 8.0),
];
/// Nearly no gate bears more, in volts.
const GATE: f64 = 20.0;

/// The most that a contact of a connector carries, in amperes, by what its name has in it. The first that
/// fits counts. Of the usual wire, from memory of the makers' lists.
const CONTACTS: [(&str, f64); 26] = [
    ("XT90", 90.0), ("XT60", 60.0), ("XT30", 30.0), ("JST_VH", 10.0), ("JST_XH", 3.0), ("JST_EH", 3.0),
    ("JST_PH", 2.0), ("JST_PA", 3.0), ("JST_ZH", 1.0), ("JST_GH", 1.0), ("JST_SH", 1.0), ("JST_SUR", 0.5),
    ("MINI-FIT_JR", 9.0), ("MICRO-FIT_3.0", 5.0), ("PICOBLADE", 1.0), ("KK-254", 4.0), ("USB_MICRO-B", 1.8),
    ("USB_MICRO", 1.8), ("USB_MINI", 1.0), ("USB_B", 1.5), ("USB_A", 1.5), ("BARRELJACK", 5.0),
    ("P2.54MM", 3.0), ("P2.00MM", 2.0), ("P1.27MM", 1.0), ("P1.00MM", 1.0),
];

/// The voltage that resistors of a size are made for: the most that may stay across them.
const RESISTORS: [(&str, f64); 9] = [
    ("0201", 25.0), ("0402", 50.0), ("0603", 75.0), ("0805", 150.0), ("1206", 200.0), ("1210", 200.0),
    ("2010", 200.0), ("2512", 200.0), ("01005", 15.0),
];

/// Codes for voltages that most makers of capacitors use: `1E` is 25 V.
const CODES: [(&str, f64); 14] = [
    ("0E", 2.5), ("0G", 4.0), ("0J", 6.3), ("1A", 10.0), ("1C", 16.0), ("1D", 20.0), ("1E", 25.0), ("YA", 35.0),
    ("1V", 35.0), ("1H", 50.0), ("1J", 63.0), ("2A", 100.0), ("2E", 250.0), ("2J", 630.0),
];

/// The voltage in an order number of a capacitor: Murata, Samsung, Yageo, Kemet and TDK.
fn coded(word: &str) -> Option<f64> {
    let at = |from: usize, to: usize| word.get(from..to);
    let by = |code: &str| CODES.iter().find(|c| c.0 == code).map(|c| c.1);
    let of = |list: &[(&str, f64)], code: &str| list.iter().find(|c| c.0 == code).map(|c| c.1);
    if ["GRM", "GCM", "GCJ", "GRT", "GRJ"].iter().any(|s| word.starts_with(s)) && word.len() >= 12 {
        return by(at(8, 10)?);
    }
    // `CL10A106KP8NNNC`: size, kind, value, tolerance, voltage.
    if word.starts_with("CL") && word.len() >= 11 && at(5, 8)?.bytes().all(|b| b.is_ascii_digit()) {
        const SAMSUNG: [(&str, f64); 11] = [
            ("S", 2.5), ("R", 4.0), ("Q", 6.3), ("P", 10.0), ("O", 16.0), ("A", 25.0), ("L", 35.0), ("B", 50.0),
            ("C", 100.0), ("D", 200.0), ("E", 250.0),
        ];
        return of(&SAMSUNG, at(9, 10)?);
    }
    // `CC0603KRX7R9BB104`.
    if word.starts_with("CC") && word.len() >= 14 && at(2, 6)?.bytes().all(|b| b.is_ascii_digit()) {
        const YAGEO: [(&str, f64); 9] = [
            ("4", 4.0), ("5", 6.3), ("6", 10.0), ("7", 16.0), ("8", 25.0), ("G", 35.0), ("9", 50.0), ("0", 100.0),
            ("A", 200.0),
        ];
        return of(&YAGEO, at(11, 12)?);
    }
    // `C0603C104K5RACTU`.
    if word.starts_with('C') && at(1, 5)?.bytes().all(|b| b.is_ascii_digit()) {
        if at(5, 6)? == "C" && word.len() >= 11 {
            const KEMET: [(&str, f64); 9] = [
                ("7", 4.0), ("9", 6.3), ("8", 10.0), ("4", 16.0), ("3", 25.0), ("6", 35.0), ("5", 50.0),
                ("1", 100.0), ("2", 200.0),
            ];
            return of(&KEMET, at(10, 11)?);
        }
        // `C1608X5R1E106K`.
        if at(5, 6)?.bytes().all(|b| b.is_ascii_uppercase()) {
            return by(at(8, 10)?);
        }
    }
    None
}

/// The first amount with this unit in what the drawing says of a part.
fn drawn(view: &View, part: u32, fields: &[&str], unit: char) -> Option<f64> {
    let f = view.footprint(part);
    let read = |text: &str| {
        let plain = text.replace(['/', '_', '|', '(', ')'], " ");
        let by_unit = |(number, own, _): (f64, &str, &str)| {
            let rest = own.strip_prefix('m').unwrap_or(own);
            // `6V3`, and never `10u` of `10uA`.
            let is_it = own.starts_with(unit) && own[1..].bytes().all(|b| b.is_ascii_digit());
            let after = is_it.then(|| own[1..].to_owned()).filter(|a| !a.is_empty());
            let part = after.map_or(0.0, |a| format!("0.{a}").parse().unwrap_or(0.0));
            match (is_it, rest.len() == 1 && rest.starts_with(unit)) {
                (true, _) => Some(number + part),
                (_, true) => Some(number * 1e-3),
                _ => None,
            }
        };
        amounts(&plain).into_iter().find_map(by_unit).filter(|v| *v > 0.0)
    };
    let own = |name: &&str| {
        let is_it = |t: &&ecad_board::Text| t.field.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(name));
        let text = &f.texts.iter().find(is_it)?.text;
        read(text).or_else(|| text.trim().parse().ok().filter(|v| *v > 0.0))
    };
    fields.iter().find_map(own).or_else(|| read(f.value()))
}

impl View<'_> {
    /// What a capacitor is made for, in volts.
    pub fn capacitor_volts(&self, part: u32) -> Option<(f64, By)> {
        const FIELDS: [&str; 8] = [
            "Voltage", "Voltage Rating", "Rated Voltage", "Voltage - Rated", "Voltage Rated", "VoltageRating", "Volt",
            "Max Voltage",
        ];
        let by_number = || self.names(part).split([' ', '_', ',']).find_map(coded);
        let by_words = || {
            let about = self.about(part);
            let rest = about.strip_prefix(&self.names(part)).unwrap_or("").to_owned();
            amounts(&rest).into_iter().find(|a| a.1 == "V" || a.1 == "VDC").map(|a| a.0)
        };
        let volts = drawn(self, part, &FIELDS, 'V').or_else(by_number).or_else(by_words)?;
        Some((volts, By::Drawing))
    }

    /// What a transistor or diode is made for.
    pub fn made(&self, part: u32) -> Option<(Made, By)> {
        // A copy of the library's part carries its description along, and may be about another one.
        let own = described(&self.names(part)).map(told);
        own.filter(|m| *m != Made::default()).map(|m| (m, By::Library))
    }

    /// The highest voltage between the gate and the source of a transistor, and whether that is known of it.
    pub fn gate_volts(&self, part: u32) -> (f64, bool) {
        let names = self.names(part);
        let own = GATES.iter().find(|g| names.split([' ', '_']).any(|w| w.starts_with(g.0)));
        own.map_or((GATE, false), |g| (g.1, true))
    }

    /// The most that one contact carries, in amperes.
    pub fn contact_amps(&self, part: u32) -> Option<(f64, By)> {
        if self.part_kind(part) != Kind::Connector {
            return None;
        }
        let name = self.footprint(part).lib_id.to_uppercase().replace("BARREL_JACK", "BARRELJACK");
        CONTACTS.iter().find(|c| name.contains(c.0)).map(|c| (c.1, By::Usual))
    }

    /// The highest voltage across a resistor of this size.
    pub fn resistor_volts(&self, part: u32) -> Option<f64> {
        let name = self.footprint(part).lib_id.rsplit(':').next().unwrap_or("").to_uppercase();
        if !name.contains("METRIC") && !name.starts_with("R_") && !name.starts_with("R0") && !name.starts_with("R1") {
            return None;
        }
        // The size in inches comes first in `R_0603_1608Metric`.
        let own = RESISTORS.iter().filter_map(|&(size, volts)| Some((name.find(size)?, volts)));
        own.min_by_key(|f| f.0).map(|f| f.1)
    }

    /// The most that goes through a coil, in amperes.
    pub fn coil_amps(&self, part: u32) -> Option<(f64, By)> {
        const FIELDS: [&str; 6] =
            ["Current", "Current Rating", "Rated Current", "Saturation Current", "Isat", "Current - Saturation (Isat)"];
        drawn(self, part, &FIELDS, 'A').map(|a| (a, By::Drawing))
    }

    /// The highest supply of a chip.
    pub fn supply_volts(&self, part: u32) -> Option<f64> {
        self.limits(part).volts.or_else(|| known::limits(&self.names(part)).volts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str) -> (Option<f64>, Option<f64>, Option<f64>) {
        let m = told(text);
        (m.volts, m.amps, m.ohms)
    }

    #[test]
    fn reads_descriptions() {
        let some = |v, a, r| (Some(v), Some(a), r);
        assert_eq!(of("30V Vds, 5.7A Id, N-Channel MOSFET, SOT-23"), some(30.0, 5.7, None));
        assert_eq!(of("-3.7A Id, -20V Vds, 65mOhm Rds, P-Channel HEXFET Power MOSFET, SOT-23"), some(20.0, 3.7, Some(0.065)));
        assert_eq!(of("Silicon carbide Power MOSFET 650 V, 55 mΩ typ., 40 A, ST_PowerFLAT_HV-5"), some(650.0, 40.0, Some(0.055)));
        assert_eq!(of("40V 600mV@1A 1A SOD-323 Schottky Barrier Diodes, SOD-323"), some(40.0, 1.0, None));
        assert_eq!(of("75V 0.15A Fast Switching Diode, SOD-123"), some(75.0, 0.15, None));
        assert_eq!(told("300mW Zener Diode, SOD-323").watts, Some(0.3));
        assert_eq!(told("P-Channel MOSFET").is_p, Some(true));
        assert_eq!(told("Dual NPN/PNP Transistors").is_p, None);
    }

    /// Nearly all transistors with their numbers in the library are read, and none is absurd.
    #[test]
    fn reads_the_library() {
        let (mut all, mut read) = (0, 0);
        for library in built_in().symbols.iter().filter(|l| ["Transistor_FET", "Transistor_BJT"].contains(&&*l.name)) {
            for part in library.parts.iter().filter(|p| p.info.description.bytes().any(|b| b.is_ascii_digit())) {
                let m = told(&part.info.description);
                if part.name.starts_with('Q') || part.info.description.contains("Digital") {
                    continue;
                }
                all += 1;
                read += usize::from(m.volts.is_some() && m.amps.is_some());
                assert!(m.volts.is_none_or(|v| (5.0..=4500.0).contains(&v)), "{}: {m:?}", part.name);
                assert!(m.amps.is_none_or(|a| (0.01..=1000.0).contains(&a)), "{}: {m:?}", part.name);
                assert!(m.ohms.is_none_or(|r| (0.0002..=50.0).contains(&r)), "{}: {m:?}", part.name);
            }
        }
        assert!(read * 100 >= all * 90, "{read} of {all}");
    }

    #[test]
    fn finds_parts_by_their_order_numbers() {
        let volts = |names: &str| told(described(names).unwrap_or("")).volts;
        assert_eq!(volts("2N7002-7-F SOT-23"), Some(60.0));
        assert_eq!(volts("BC847B"), Some(45.0));
        assert_eq!(volts("SS34 D_SMA"), Some(40.0));
        assert_eq!(volts("AO3400A"), Some(30.0));
        assert_eq!(volts("IRF5405"), None);
        assert_eq!(volts("Q_NMOS_GSD SOT-23"), None);
    }

    #[test]
    fn reads_order_numbers_of_capacitors() {
        for (number, volts) in [
            ("GRM188R61E106MA73D", 25.0),
            ("GRM21BR71H105KA12L", 50.0),
            ("CL10A106KP8NNNC", 10.0),
            ("CL21A226MAQNNNE", 25.0),
            ("CL05B104KO5NNNC", 16.0),
            ("CC0603KRX7R9BB104", 50.0),
            ("C0603C104K5RACTU", 50.0),
            ("C1608X5R1E106M080AC", 25.0),
        ] {
            assert_eq!(coded(number), Some(volts), "{number}");
        }
        assert_eq!(coded("C_0603_1608METRIC"), None);
    }
}
