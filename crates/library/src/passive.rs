//! Resistors, capacitors and inductors by what people type: `10k 0603 1%`, `100nF 0402 16V X7R`.
//! They get their footprint and, where a maker's order numbers follow a rule, that too.

mod capacitor;

/// A part that a value and a few words describe.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Passive {
    /// What references start with: `R`, `C` or `L`.
    pub kind: &'static str,
    /// As it was typed.
    pub value: String,
    /// `Library:Name`.
    pub footprint: Option<String>,
    /// Fields for the symbol, such as `Tolerance`.
    pub fields: Vec<(&'static str, String)>,
    pub order: Option<Order>,
    /// What the ordered part is where nobody said it: `X7R, 50 V`.
    pub is_like: Option<String>,
    /// What to know before using it.
    pub note: Option<String>,
}

/// A part of a maker. The number follows the rule in the datasheet, which does not say that
/// anyone has the part in stock.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Order {
    pub maker: &'static str,
    pub number: String,
    pub datasheet: &'static str,
}

/// Sizes in hundredths of an inch and tenths of a millimetre, and what has a footprint for them.
const SIZES: &[(&str, &str, &str)] = &[
    ("0201", "0603", "RCL"),
    ("0402", "1005", "RCL"),
    ("0603", "1608", "RCL"),
    ("0805", "2012", "RCL"),
    ("1206", "3216", "RCL"),
    ("1210", "3225", "RCL"),
    ("1218", "3246", "R"),
    ("1808", "4520", "C"),
    ("1812", "4532", "RCL"),
    ("2010", "5025", "RL"),
    ("2220", "5750", "C"),
    ("2512", "6332", "RL"),
];

impl Passive {
    /// Finds the size, the tolerance and the rest among words, for a part of this kind and value.
    /// Also gives the words that say something else.
    pub fn read<'w>(kind: &str, value: &str, words: &[&'w str]) -> Option<(Passive, Vec<&'w str>)> {
        let kind = ["R", "C", "L"].into_iter().find(|k| *k == kind)?;
        let mut part = Passive { kind, value: value.to_owned(), ..Passive::default() };
        let (mut size, mut tolerance) = (None, None);
        let mut others = Vec::new();
        for &word in words {
            let upper = word.to_uppercase();
            let known = SIZES.iter().find(|(s, _, of)| *s == word && of.contains(kind));
            let percent = word.trim_start_matches(['±', '+', '-', '/']);
            let percent = percent.strip_suffix('%').filter(|n| n.parse::<f64>().is_ok());
            if let Some(s) = known.filter(|_| size.is_none()) {
                size = Some(*s);
            } else if let Some(n) = percent {
                tolerance = Some(n);
                part.fields.push(("Tolerance", format!("{n}%")));
            } else if kind == "C" && DIELECTRICS.contains(&&*upper) {
                part.fields.push(("Dielectric", upper));
            } else if kind == "C" && is_amount(&upper, "V") {
                part.fields.push(("Voltage", upper));
            } else if kind == "R" && is_amount(&upper, "W") {
                part.fields.push(("Power", upper));
            } else if kind == "L" && is_amount(&upper, "A") {
                part.fields.push(("Current", word.to_owned()));
            } else {
                others.push(word);
            }
        }
        if let Some((inch, metric, _)) = size {
            let library = match kind {
                "R" => "Resistor_SMD",
                "C" => "Capacitor_SMD",
                _ => "Inductor_SMD",
            };
            part.footprint = Some(format!("{library}:{kind}_{inch}_{metric}Metric"));
        }
        if kind == "R"
            && let Some(ohms) = ohms(value)
        {
            let is_common = tolerance.is_none_or(|t| t == "1" || t == "5");
            let is_five = tolerance == Some("5");
            if ohms > 0.0 && is_common && !is_in_series(ohms, is_five) {
                let series = if is_five { "5 %" } else { "1 %" };
                let near = written(nearest(ohms, is_five));
                part.note = Some(format!("Not a usual value at {series}. The nearest is {near}"));
            } else if let Some((inch, ..)) = size
                && !part.fields.iter().any(|(f, _)| *f == "Power")
            {
                part.order = yageo(inch, ohms, tolerance);
            }
        }
        if kind == "C"
            && let Some((inch, ..)) = size
            && let Some(farads) = capacitor::farads(value)
        {
            let of = |name: &str| part.fields.iter().find(|f| f.0 == name).map(|f| f.1.clone());
            let (volts, material) = (of("Voltage"), of("Dielectric"));
            let volts = volts.map(|v| v.trim_end_matches('V').parse().unwrap_or(f64::INFINITY));
            let found = capacitor::yageo(inch, farads, volts, material.as_deref(), tolerance);
            part.order = found.map(|(order, name, volts)| {
                part.is_like = Some(format!("{name}, {volts} V"));
                order
            });
        }
        Some((part, others))
    }

    /// The same for a part of a design: `C5`, `100nF 16V` and `C_0402_1005Metric`. Words that say
    /// something unknown, such as `tantalum`, leave it without an order number.
    pub fn of_design(reference: &str, value: &str, package: &str) -> Option<Passive> {
        let kind = reference.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?');
        let mut words = value.split([' ', '/', ',', ';']).filter(|w| !w.is_empty());
        let value = words.next()?;
        let mut words: Vec<&str> = words.collect();
        let digits: Vec<&str> = package.split(|c: char| !c.is_ascii_digit()).collect();
        let has = |s: &str| digits.contains(&s);
        let is_small = |s: &&(&str, &str, &str)| s.2.contains(kind);
        // `0603` alone means inches, as almost everywhere.
        let size = SIZES.iter().filter(is_small);
        let size = size.clone().find(|s| has(s.0)).or(size.clone().find(|s| has(s.1)))?;
        // Arrays, tantalum and wired parts have such digits, too.
        let is_odd = ["ARRAY", "TANTAL", "ELEC", "THT", "MELF", "CP_", "NETWORK"];
        if is_odd.iter().any(|w| package.to_uppercase().contains(w)) {
            return None;
        }
        if !words.iter().any(|w| SIZES.iter().any(|s| s.0 == *w)) {
            words.push(size.0);
        }
        let (part, others) = Passive::read(kind, value, &words)?;
        (others.is_empty() && part.order.is_some()).then_some(part)
    }

    /// Everything but the value, in the order in which people say it.
    pub fn summary(&self) -> String {
        let size = self.footprint.as_ref().and_then(|f| f.split('_').rev().nth(1));
        let fields = self.fields.iter().map(|(_, v)| v.as_str());
        size.into_iter().chain(fields).collect::<Vec<_>>().join(" ")
    }
}

const DIELECTRICS: &[&str] =
    &["X5R", "X6S", "X7R", "X7S", "X7T", "X8R", "Y5V", "Z5U", "C0G", "COG", "NP0", "NPO", "U2J"];

/// `16V`, `6.3V`, `1/4W`, `100mW`.
fn is_amount(word: &str, unit: &str) -> bool {
    let Some(n) = word.strip_suffix(unit) else { return false };
    let n = n.strip_suffix(['M', 'K']).unwrap_or(n);
    let is_number = |t: &str| t.parse::<f64>().is_ok_and(f64::is_finite);
    n.split_once('/').map_or(is_number(n), |(a, b)| is_number(a) && is_number(b))
}

/// `4k7`, `4.7k`, `0R`, `10kΩ` and `4R7` as a number.
pub fn ohms(value: &str) -> Option<f64> {
    let value = value.trim_end_matches(['Ω', 'Ω']);
    let lower = value.to_lowercase();
    let value = if lower.ends_with("ohm") { &value[..value.len() - 3] } else { value };
    let at = value.find(|c: char| c.is_ascii_alphabetic());
    let (whole, factor, rest) = match at {
        None => (value, 1.0, ""),
        Some(at) => {
            let factor = match &value[at..=at] {
                "R" | "r" => 1.0,
                "k" | "K" => 1e3,
                "M" => 1e6,
                "m" => 1e-3,
                _ => return None,
            };
            (&value[..at], factor, &value[at + 1..])
        }
    };
    if !rest.bytes().all(|b| b.is_ascii_digit()) || (!rest.is_empty() && whole.contains('.')) {
        return None;
    }
    let number = if rest.is_empty() { whole.to_owned() } else { format!("{whole}.{rest}") };
    number.parse::<f64>().ok().map(|n| n * factor).filter(|n| n.is_finite() && *n >= 0.0)
}

const E24: [u32; 24] = [
    10, 11, 12, 13, 15, 16, 18, 20, 22, 24, 27, 30, 33, 36, 39, 43, 47, 51, 56, 62, 68, 75, 82, 91,
];

/// The usual values from 100 to 999.
fn series(is_five: bool) -> Vec<u32> {
    let mut all: Vec<u32> = E24.iter().map(|v| v * 10).collect();
    if !is_five {
        // The rule for E96 has no exceptions, unlike that for E24.
        all.extend((0..96).map(|i| (100.0 * 10f64.powf(f64::from(i) / 96.0)).round() as u32));
    }
    all.sort_unstable();
    all.dedup();
    all
}

/// The three leading digits, and what to multiply them by.
fn split(ohms: f64) -> (f64, f64) {
    let factor = 10f64.powi((ohms.log10() + 1e-9).floor() as i32 - 2);
    (ohms / factor, factor)
}

fn is_in_series(ohms: f64, is_five: bool) -> bool {
    let (digits, _) = split(ohms);
    series(is_five).iter().any(|v| (f64::from(*v) - digits).abs() < 1e-6)
}

fn nearest(ohms: f64, is_five: bool) -> f64 {
    let (digits, factor) = split(ohms);
    let mut all = series(is_five);
    all.push(1000);
    let ratio = |v: &u32| (f64::from(*v) / digits).ln().abs();
    let best = all.into_iter().min_by(|a, b| ratio(a).total_cmp(&ratio(b))).unwrap_or(100);
    f64::from(best) * factor
}

/// A number with its unit and at most four digits: `4.99`, `k`.
fn scaled(ohms: f64) -> (String, &'static str) {
    let (n, unit) = match ohms {
        o if o >= 1e6 => (o / 1e6, "M"),
        o if o >= 1e3 => (o / 1e3, "k"),
        o => (o, "R"),
    };
    (format!("{}", (n * 1e4).round() / 1e4), unit)
}

fn written(ohms: f64) -> String {
    let (n, unit) = scaled(ohms);
    if unit == "R" { format!("{n} Ω") } else { format!("{n}{unit}") }
}

/// The RC_L series, by the rule and the ranges in its datasheet: `RC0603FR-074K7L`.
fn yageo(size: &str, ohms: f64, tolerance: Option<&str>) -> Option<Order> {
    let has_size = ["0201", "0402", "0603", "0805", "1206", "1210"].contains(&size);
    let has_value = ohms == 0.0 || (1.0..=1e7).contains(&ohms);
    if !has_size || !has_value {
        return None;
    }
    // Jumpers are ordered as if they had 5 %.
    let letter = match tolerance {
        _ if ohms == 0.0 => "J",
        None | Some("1") => "F",
        Some("5") => "J",
        _ => return None,
    };
    let (n, unit) = scaled(ohms);
    let unit = unit.to_uppercase();
    // The letter stands for the point.
    let value = if n.contains('.') { n.replace('.', &unit) } else { format!("{n}{unit}") };
    Some(Order {
        maker: "Yageo",
        number: format!("RC{size}{letter}R-07{value}L"),
        datasheet: "https://www.mouser.com/datasheet/2/447/PYu_RC_Group_51_RoHS_L_11-1984063.pdf",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(kind: &str, value: &str, words: &str) -> Passive {
        let words: Vec<&str> = words.split_whitespace().collect();
        let (part, others) = Passive::read(kind, value, &words).unwrap();
        assert!(others.is_empty(), "{others:?}");
        part
    }

    #[test]
    fn order_numbers_follow_the_rule() {
        for (value, words, number) in [
            ("10k", "0603 1%", "RC0603FR-0710KL"),
            ("10R", "0603", "RC0603FR-0710RL"),
            ("10.7k", "0603", "RC0603FR-0710K7L"),
            ("4k7", "0805 5%", "RC0805JR-074K7L"),
            ("100k", "0402 5%", "RC0402JR-07100KL"),
            ("97.6R", "0402", "RC0402FR-0797R6L"),
            ("9.76k", "1206", "RC1206FR-079K76L"),
            ("1M", "0603", "RC0603FR-071ML"),
            ("0R", "0603", "RC0603JR-070RL"),
        ] {
            let part = read("R", value, words);
            assert_eq!(part.order.map(|o| o.number).as_deref(), Some(number), "{value}");
        }
    }

    #[test]
    fn nothing_is_made_up() {
        assert!(read("R", "10k", "").order.is_none());
        assert!(read("R", "10k", "2512").order.is_none());
        assert!(read("R", "10k", "0603 0.1%").order.is_none());
        assert!(read("R", "10k", "0603 1/4W").order.is_none());
        assert!(read("R", "22M", "0603").order.is_none());
        let odd = read("R", "5k", "0603");
        assert_eq!(odd.order, None);
        assert_eq!(odd.note.as_deref(), Some("Not a usual value at 1 %. The nearest is 4.99k"));
        let five = read("R", "4.99k", "0603 5%");
        assert_eq!(five.note.as_deref(), Some("Not a usual value at 5 %. The nearest is 5.1k"));
        assert!(read("C", "120nF", "0402").order.is_none());
        assert!(read("C", "100nF", "").order.is_none());
    }

    #[test]
    fn parts_of_a_design_get_numbers() {
        let of = |r: &str, v: &str, p: &str| Passive::of_design(r, v, p).and_then(|p| p.order).map(|o| o.number);
        assert_eq!(of("R3", "4.7K 1%", "R_0402_1005Metric").as_deref(), Some("RC0402FR-074K7L"));
        assert_eq!(of("C14", "0.1uF 100V", "2012_C").as_deref(), Some("CC0805KKX7R0BB104"));
        assert_eq!(of("C2", "100nF/16V", "C_0603_1608Metric").as_deref(), Some("CC0603KRX7R7BB104"));
        assert_eq!(of("C3", "10uF tantalum", "C_1206_3216Metric"), None);
        assert_eq!(of("C3", "10uF", "CP_EIA-3216-18_Kemet-A"), None);
        assert_eq!(of("RN1", "10k", "R_Array_Convex_4x0603"), None);
        assert_eq!(of("R1", "NTC", "R_0603_1608Metric"), None);
        assert_eq!(of("R1", "10k", "R_Axial_DIN0207_L6.3mm"), None);
    }

    #[test]
    fn capacitors_have_voltage_and_dielectric() {
        let part = read("C", "100nF", "0402 16V x7r 10%");
        assert_eq!(part.footprint.as_deref(), Some("Capacitor_SMD:C_0402_1005Metric"));
        assert_eq!(part.summary(), "0402 16V X7R 10%");
        let (_, others) = Passive::read("C", "10uF", &["tantalum", "0805"]).unwrap();
        assert_eq!(others, ["tantalum"]);
    }

    #[test]
    fn values_are_read() {
        for (text, value) in [
            ("4k7", 4700.0),
            ("0R", 0.0),
            ("2.2M", 2.2e6),
            ("4R7", 4.7),
            ("10kΩ", 1e4),
            ("47ohm", 47.0),
        ] {
            assert!((ohms(text).unwrap() - value).abs() < 1e-6, "{text}");
        }
        assert_eq!(ohms("4.7k7"), None);
        assert_eq!(series(false).len(), 114, "shared values are there once");
    }
}
