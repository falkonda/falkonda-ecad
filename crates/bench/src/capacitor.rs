//! What a capacitor on a board really has: less than its value under voltage, and some resistance.

use crate::view::View;

/// How a capacitor is made.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Make {
    /// Layers of ceramic. At the voltage `half` it has half of its value left.
    Ceramic {
        half: f64,
    },
    /// Ceramic of a kind that voltage does nothing to, or film.
    Steady,
    /// A can with a wet inside.
    Aluminium,
    Tantalum,
    /// Either of the last two, with a plastic that conducts well.
    Polymer,
}

/// Ceramic capacitors by their size in inches, and the room inside in cubic millimetres.
const SIZES: [(&str, f64); 9] = [
    ("0201", 0.054),
    ("0402", 0.25),
    ("0603", 1.02),
    ("0805", 3.1),
    ("1206", 8.2),
    ("1210", 20.0),
    ("1812", 36.0),
    ("2220", 71.0),
    ("01005", 0.016),
];
/// Volts that leave half of the value of 1 µF in a cubic millimetre. The more has to go into the same
/// room, the thinner the layers are: they have to be thinner by the root of what is asked for.
const HALF: f64 = 12.0;
/// This part of its value stays at any voltage.
const STAYS: f64 = 0.05;
/// Below this value there is room enough, or they are of a steady kind.
const SMALL: f64 = 0.9e-7;

/// How a capacitor is made, by its footprint and its description.
pub(crate) fn make(view: &View, part: u32, farads: f64) -> Make {
    let lib = view.footprint(part).lib_id.to_uppercase();
    let name = lib.rsplit(':').next().unwrap_or("");
    let about = view.about(part);
    let is = |words: &[&str]| words.iter().any(|w| about.contains(w));
    if is(&["POLYMER", "OS-CON", "OSCON", "POSCAP", "SP-CAP"]) {
        return Make::Polymer;
    }
    if is(&["TANTAL", "EIA-3216", "EIA-3528", "EIA-6032", "EIA-7343"]) {
        return Make::Tantalum;
    }
    let is_can = ["CP_", "CP-", "C_ELEC", "CPOL", "ELKO", "PANASONIC_", "RADIAL_D"];
    if is_can.iter().any(|w| name.contains(w)) || is(&["ELECTROLYT", "ALUMINUM", "ALUMINIUM"]) {
        return Make::Aluminium;
    }
    if farads < SMALL || is(&["C0G", "COG", "NP0", "NPO", "FILM"]) || name.contains("DISC") {
        return Make::Steady;
    }
    let room = size(name).and_then(room).unwrap_or(3.1);
    ceramic(room, farads)
}

fn ceramic(room: f64, farads: f64) -> Make {
    Make::Ceramic { half: HALF * (room / (farads * 1e6)).sqrt() }
}

fn room(size: &str) -> Option<f64> {
    SIZES.iter().find(|s| s.0 == size).map(|s| s.1)
}

/// The size in inches in the name of a footprint, such as `C_0603_1608Metric`, which has it first.
fn size(name: &str) -> Option<&'static str> {
    let found = SIZES.iter().filter_map(|&(size, _)| Some((name.find(size)?, size)));
    found.min_by_key(|f| f.0).map(|f| f.1)
}

/// The largest values that are sold everywhere for each size, for up to 6 V, in farads.
const MOST: [(&str, f64); 7] = [
    ("0201", 1e-6),
    ("0402", 4.7e-6),
    ("0603", 1e-5),
    ("0805", 2.2e-5),
    ("1206", 4.7e-5),
    ("1210", 1e-4),
    ("1812", 1e-4),
];

/// A ceramic capacitor that can be bought.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Sold {
    pub size: &'static str,
    pub farads: f64,
    pub make: Make,
}

/// Capacitors of a size for a voltage, from the smallest value on.
pub(crate) fn sold(size: &'static str, volts: f64) -> Vec<Sold> {
    let (Some(room), Some(most)) = (room(size), MOST.iter().find(|m| m.0 == size)) else {
        return Vec::new();
    };
    // For twice the voltage, half as much fits in.
    let most = 1.01 * most.1 * (6.3 / (1.25 * volts.abs()).max(6.3));
    let all = [0.1, 0.22, 0.47, 1.0, 2.2, 4.7, 10.0, 22.0, 47.0, 100.0].map(|micro| micro * 1e-6);
    let fits = all.into_iter().filter(|f| *f <= most);
    fits.map(|farads| {
        let make = if farads < SMALL { Make::Steady } else { ceramic(room, farads) };
        Sold { size, farads, make }
    })
    .collect()
}

/// What capacitors with a plastic that conducts are called in place of a size.
pub(crate) const POLYMER: &str = "polymer";

/// A large one of these for a voltage.
pub(crate) fn polymer(volts: f64) -> Option<Sold> {
    let farads = match volts.abs() {
        v if v < 5.5 => 2.2e-4,
        v if v < 13.0 => 1e-4,
        v if v < 20.0 => 4.7e-5,
        _ => return None,
    };
    Some(Sold { size: POLYMER, farads, make: Make::Polymer })
}

/// The size of a capacitor, if it is a ceramic one that others can be put in place of.
pub(crate) fn size_of(view: &View, part: u32) -> Option<&'static str> {
    let lib = view.footprint(part).lib_id.to_uppercase();
    size(lib.rsplit(':').next().unwrap_or(""))
}

/// The resistance and the coil that the drawing tells of a capacitor, in ohms and henries, in its
/// fields `ESR` and `ESL`.
pub(crate) fn told(view: &View, part: u32) -> (Option<f64>, Option<f64>) {
    let field = |names: [&str; 2]| {
        let f = view.footprint(part);
        let text = names.into_iter().find_map(|n| f.field(n))?;
        let text = text.trim().trim_end_matches(['H', 'h', 'Ω', 'R']).trim_end_matches("ohm");
        ecad_roles::value::number(text.trim()).filter(|v| (0.0..1e3).contains(v))
    };
    (field(["ESR", "Esr"]), field(["ESL", "Esl"]))
}

impl Make {
    /// What is left of the value at a voltage.
    pub fn left(self, volts: f64) -> f64 {
        match self {
            Make::Ceramic { half } => STAYS + (1.0 - STAYS) / (1.0 + (volts / half).powi(2)),
            _ => 1.0,
        }
    }

    /// How it is written for the simulator, with `at` as the voltage across it.
    pub fn write(self, farads: f64, at: &str) -> String {
        match self {
            // The sum of what is left at all voltages up to this one is its charge.
            Make::Ceramic { half } => {
                let falls = (1.0 - STAYS) * half;
                format!("Q={{{farads:e}*({STAYS}*{at}+{falls:e}*atan({at}/{half:e}))}}")
            }
            _ => format!("{farads:e}"),
        }
    }

    /// Its resistance at the speed of a regulator, in ohms.
    pub fn ohms(self, farads: f64) -> f64 {
        let micro = farads * 1e6;
        match self {
            Make::Ceramic { .. } | Make::Steady => (0.008 / micro.sqrt()).clamp(0.003, 0.1),
            Make::Aluminium => (0.44 * (47.0 / micro).powf(0.7)).clamp(0.02, 10.0),
            Make::Tantalum => (0.3 * (22.0 / micro).powf(0.7)).clamp(0.05, 5.0),
            Make::Polymer => 0.025,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 µF at 5 V in four sizes, against a table of measured ones
    /// (<https://resources.altium.com/p/breaking-down-mlcc-surprises>).
    #[test]
    fn loses_under_voltage_as_measured() {
        for (size, low, high) in
            [("0402", 1.0, 2.0), ("0603", 2.0, 4.2), ("0805", 4.0, 7.0), ("1206", 7.0, 9.0)]
        {
            let room = SIZES.iter().find(|s| s.0 == size).unwrap().1;
            let left = 10.0 * Make::Ceramic { half: HALF * (room / 10.0).sqrt() }.left(5.0);
            assert!((low..=high).contains(&left), "{size}: {left}");
        }
    }
}
