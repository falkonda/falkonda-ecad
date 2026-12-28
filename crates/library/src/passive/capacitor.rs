//! Order numbers of ceramic capacitors, by the rule and the ranges in the data sheets of Yageo's CC series:
//! `CC0603KRX7R9BB104`. Class 1 (NP0) for small values, X7R where there is one, else X5R.

use super::Order;

const NP0: &str = "https://www.mouser.com/datasheet/2/447/UPY_GP_NP0_16V_to_50V_18-1730511.pdf";
const X7R: &str = "https://www.mouser.com/datasheet/2/447/yagos01719_1-2286749.pdf";
const X5R: &str = "https://www.farnell.com/datasheets/3990005.pdf";

/// Voltages that one can order, and their sign in the number.
const VOLTS: [(f64, char); 6] = [(6.3, '5'), (10.0, '6'), (16.0, '7'), (25.0, '8'), (50.0, '9'), (100.0, '0')];

/// What there is of a size: from, and up to where at each voltage, in picofarad. Then the values
/// beyond that, those that are missing below it, and from where on the tape is a blister.
struct Range {
    size: &'static str,
    from: f64,
    to: [f64; 6],
    more: &'static [(f64, f64)],
    not: &'static [(f64, f64)],
    /// At up to 25 V, at 50 V and at 100 V.
    blister: [f64; 3],
}

const NONE: f64 = 0.0;
const NEVER: f64 = f64::INFINITY;
const U: f64 = 1e6;

const X7R_RANGES: &[Range] = &[
    Range {
        size: "0201",
        from: 100.0,
        to: [1e4, 1e4, 1e4, 1e4, 1e3, NONE],
        more: &[(6.3, 2.2e4), (6.3, 3.3e4), (6.3, 4.7e4), (6.3, 1e5)],
        not: &[],
        blister: [NEVER; 3],
    },
    Range {
        size: "0402",
        from: 100.0,
        to: [2.2 * U, U, 2.2e5, 2.2e5, 1e5, 1e4],
        more: &[],
        not: &[(6.3, 1.5e5), (10.0, 1.5e5), (6.3, 3.3e5), (10.0, 3.3e5), (6.3, 6.8e5), (10.0, 6.8e5)],
        blister: [NEVER; 3],
    },
    Range {
        size: "0603",
        from: 100.0,
        to: [4.7 * U, 2.2 * U, 2.2 * U, U, U, 1e5],
        more: &[],
        not: &[(50.0, 3.3e5)],
        blister: [NEVER; 3],
    },
    Range {
        size: "0805",
        from: 100.0,
        to: [10.0 * U, 10.0 * U, 10.0 * U, 4.7 * U, 2.2 * U, U],
        more: &[],
        not: &[],
        blister: [3.3e5, 2.2e5, 3.3e4],
    },
    Range {
        size: "1206",
        from: 220.0,
        to: [22.0 * U, 22.0 * U, 22.0 * U, 10.0 * U, 4.7 * U, 2.2 * U],
        more: &[],
        not: &[],
        blister: [6.8e5, 4.7e5, 6.8e4],
    },
];

const X5R_RANGES: &[Range] = &[
    Range {
        size: "0201",
        from: 100.0,
        to: [1e5, 1e5, 1e5, 1e4, 1e3, NONE],
        more: &[(6.3, 2.2e5), (6.3, 4.7e5), (6.3, U), (6.3, 2.2 * U), (10.0, 2.2e5), (25.0, 1e5)],
        not: &[],
        blister: [NEVER; 3],
    },
    Range {
        size: "0402",
        from: 2.2e4,
        to: [10.0 * U, 4.7 * U, 4.7 * U, 2.2 * U, 4.7e5, NONE],
        more: &[],
        not: &[(16.0, 3.3e5), (25.0, 3.3e5), (50.0, 3.3e5), (16.0, 6.8e5), (25.0, 6.8e5)],
        blister: [NEVER; 3],
    },
    Range {
        size: "0603",
        from: 2.2e5,
        to: [22.0 * U, 22.0 * U, 10.0 * U, 10.0 * U, U, NONE],
        more: &[],
        not: &[],
        blister: [NEVER; 3],
    },
    Range {
        size: "0805",
        from: 4.7e5,
        to: [47.0 * U, 47.0 * U, 22.0 * U, 22.0 * U, 10.0 * U, NONE],
        more: &[],
        not: &[],
        // The low voltages come in two heights. This is the one that every voltage has.
        blister: [NONE; 3],
    },
    Range {
        size: "1206",
        from: U,
        to: [100.0 * U, 47.0 * U, 47.0 * U, 22.0 * U, 10.0 * U, NONE],
        more: &[],
        not: &[],
        blister: [NONE; 3],
    },
];

fn same(a: f64, b: f64) -> bool {
    (a / b - 1.0).abs() < 1e-3
}

/// Whether the leading digits are among these.
fn is_of(pico: f64, series: &[f64]) -> bool {
    let digits = pico / 10f64.powf((pico.log10() + 1e-9).floor());
    series.iter().any(|v| same(digits, *v))
}

const E6: &[f64] = &[1.0, 1.5, 2.2, 3.3, 4.7, 6.8];
const E12: &[f64] = &[1.0, 1.2, 1.5, 1.8, 2.2, 2.7, 3.3, 3.9, 4.7, 5.6, 6.8, 8.2];
/// Above a microfarad there are fewer.
const E3: &[f64] = &[1.0, 2.2, 4.7];

impl Range {
    /// Whether this size has the value at a voltage, and whether it comes in a blister.
    fn find(&self, pico: f64, volts: f64) -> Option<bool> {
        let at = VOLTS.iter().position(|v| v.0 == volts)?;
        let in_table = |all: &[(f64, f64)]| all.iter().any(|(v, p)| *v == volts && same(*p, pico));
        let is_usual = is_of(pico, if pico > U * 1.001 { E3 } else { E6 });
        let is_within = pico >= self.from * 0.999 && pico <= self.to[at] * 1.001;
        if !in_table(self.more) && (!is_usual || !is_within || in_table(self.not)) {
            return None;
        }
        let blister = self.blister[at.saturating_sub(3)];
        Some(pico >= blister * 0.999)
    }
}

/// The three signs for a value: `104`, `4R7`.
fn code(pico: f64) -> String {
    if pico < 9.99 {
        return format!("{pico:.1}").replace('.', "R");
    }
    let zeros = (pico.log10() + 1e-9).floor() as i32 - 1;
    format!("{:.0}{zeros}", pico / 10f64.powi(zeros))
}

/// The small and exact ones.
fn np0(size: &str, pico: f64, volts: Option<f64>) -> Option<(String, f64)> {
    let has = |most: f64| pico >= 0.999 && pico <= most * 1.001 && is_of(pico, E12);
    let is_there = match size {
        "0201" => has(100.0),
        "0402" => has(680.0) || same(pico, 1e3),
        "0603" => has(3.9e3) || same(pico, 1e4),
        "0805" => has(1e4),
        "1206" => has(2.2e4),
        _ => false,
    };
    // All of them are there with 50 V.
    if !is_there || volts.is_some_and(|v| v > 50.0) {
        return None;
    }
    let is_high = match size {
        "0805" => pico >= 2.19e3,
        "1206" => (8.19e3..1.01e4).contains(&pico),
        _ => false,
    };
    let (tolerance, tape) = (if pico < 9.99 { 'C' } else { 'J' }, if is_high { 'K' } else { 'R' });
    Some((format!("CC{size}{tolerance}{tape}NPO9BN{}", code(pico)), 50.0))
}

/// A capacitor of at least this voltage, and what it is made of if that was said. Without a
/// voltage it gets the highest up to 50 V. Gives the order, the material and the voltage.
pub(super) fn yageo(
    size: &str,
    farads: f64,
    volts: Option<f64>,
    material: Option<&str>,
    tolerance: Option<&str>,
) -> Option<(Order, &'static str, f64)> {
    let pico = farads * 1e12;
    if !(0.5..1e9).contains(&pico) {
        return None;
    }
    let order = |number, datasheet| Order { maker: "Yageo", number, datasheet };
    let is_exact = matches!(material, Some("C0G" | "COG" | "NP0" | "NPO"));
    if is_exact || (material.is_none() && pico < 1001.0) {
        // Narrower ones are made, but not in all values.
        if tolerance.is_none_or(|t| t == "5" || t == "10")
            && let Some((number, volts)) = np0(size, pico, volts)
        {
            return Some((order(number, NP0), "NP0", volts));
        }
        if is_exact {
            return None;
        }
    }
    let ratings: Vec<(f64, char)> = match volts {
        Some(least) => VOLTS.into_iter().filter(|v| v.0 >= least * 0.999).collect(),
        None => VOLTS[..5].iter().rev().copied().collect(),
    };
    for (name, ranges, datasheet) in [("X7R", X7R_RANGES, X7R), ("X5R", X5R_RANGES, X5R)] {
        // X7R is good for everything that X5R is asked for.
        if material.is_some_and(|m| m != name && !(m == "X5R" && name == "X7R")) {
            continue;
        }
        let Some(range) = ranges.iter().find(|r| r.size == size) else { continue };
        let found = ratings.iter().find_map(|v| Some((*v, range.find(pico, v.0)?)));
        let Some(((volts, sign), is_blister)) = found else { continue };
        let is_large = pico > 21.0 * U || (pico > 9.0 * U && matches!(size, "0402" | "0603"));
        let percent = match tolerance {
            None if is_large => 'M',
            None | Some("10") => 'K',
            Some("20") => 'M',
            _ => return None,
        };
        let tape = if is_blister { 'K' } else { 'R' };
        let number = format!("CC{size}{percent}{tape}{name}{sign}BB{}", code(pico));
        return Some((order(number, datasheet), name, volts));
    }
    None
}

/// `100nF`, `0.1u`, `4u7`, `22p` in farad. A number alone could be anything.
pub(super) fn farads(value: &str) -> Option<f64> {
    let value = value.strip_suffix(['F', 'f']).unwrap_or(value);
    let at = value.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    let mark = value[at..].chars().next()?;
    let factor = match mark {
        'p' | 'P' => 1e-12,
        'n' | 'N' => 1e-9,
        'u' | 'U' | 'µ' | 'μ' => 1e-6,
        'm' => 1e-3,
        _ => return None,
    };
    let (whole, rest) = (&value[..at], &value[at + mark.len_utf8()..]);
    if !rest.bytes().all(|b| b.is_ascii_digit()) || (!rest.is_empty() && whole.contains('.')) {
        return None;
    }
    let number = if rest.is_empty() { whole.to_owned() } else { format!("{whole}.{rest}") };
    number.parse::<f64>().ok().map(|n| n * factor).filter(|n| n.is_finite() && *n > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(value: &str, size: &str, volts: Option<f64>, material: Option<&str>) -> Option<String> {
        yageo(size, farads(value)?, volts, material, None).map(|o| o.0.number)
    }

    /// Numbers that shops really have, and what is not in the data sheets.
    #[test]
    fn numbers_follow_the_data_sheets() {
        for (value, size, volts, material, wanted) in [
            ("100nF", "0603", None, None, "CC0603KRX7R9BB104"),
            ("0.1uF", "0603", Some(16.0), Some("X7R"), "CC0603KRX7R7BB104"),
            ("4u7", "1206", None, None, "CC1206KKX7R9BB475"),
            ("0.1u", "0805", Some(100.0), None, "CC0805KKX7R0BB104"),
            ("1uF", "0402", Some(25.0), None, "CC0402KRX5R8BB105"),
            ("22uF", "0805", Some(6.3), None, "CC0805MKX5R5BB226"),
            ("22uF", "0805", Some(20.0), None, "CC0805MKX5R8BB226"),
            ("22p", "0402", None, None, "CC0402JRNPO9BN220"),
            ("4.7pF", "0603", None, Some("C0G"), "CC0603CRNPO9BN4R7"),
            ("1n", "0402", None, Some("X7R"), "CC0402KRX7R9BB102"),
            ("100n", "0402", None, None, "CC0402KRX7R9BB104"),
        ] {
            assert_eq!(number(value, size, volts, material).as_deref(), Some(wanted), "{value} {size}");
        }
        for (value, size, volts, material) in [
            ("10uF", "0402", Some(25.0), None),
            ("100nF", "0603", None, Some("C0G")),
            ("100nF", "0603", None, Some("Y5V")),
            ("120nF", "0603", None, None),
            ("6.8uF", "0805", None, None),
            ("330nF", "0402", Some(16.0), None),
            ("10uF", "0805", Some(100.0), None),
            ("22", "0603", None, None),
        ] {
            assert_eq!(number(value, size, volts, material), None, "{value} {size}");
        }
    }
}
