//! What is known about chips by their names: how much they take, and how regulators work.

use std::collections::HashMap;
use std::sync::LazyLock;

/// A family of chips.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Chip {
    pub kind: ChipKind,
    /// What it takes from its supply, in amperes: normally, and at most.
    pub amps: (f64, f64),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChipKind {
    /// Does what its program says.
    Program,
    Other,
    /// Watches a battery, and cuts it off with transistors.
    Protector,
    /// So many operational amplifiers.
    Amplifiers(u8),
    /// So many comparators whose outputs only pull down.
    Comparators(u8),
}

/// How a regulator works.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// Burns what is too much. The feedback pin is held against ground.
    Linear,
    /// The same, but the feedback pin is held against the output.
    Adjust,
    /// The same, and a set current through one resistor to ground says how much it makes. That current
    /// stands in place of the feedback voltage.
    Set,
    /// With a coil.
    Switching,
    /// Only passes its input on.
    Switch,
    /// Makes the same voltage below ground.
    Mirror,
    Charger,
    /// Sends a set current through lights.
    Lights,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Regulator {
    pub way: Way,
    /// The voltage that the feedback pin is held at.
    pub feedback: Option<f64>,
    /// The least voltage that a linear one needs over itself.
    pub drop: Option<f64>,
    /// What a linear one with a field transistor resists when it gets less than that, in ohms.
    pub ohms: Option<f64>,
}

type Table<T> = LazyLock<HashMap<&'static str, T>>;

/// The entries of a table, which are words on lines of their own.
fn entries(text: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    lines.map(|line| line.split_whitespace().collect())
}

static CHIPS: Table<Chip> = LazyLock::new(|| {
    let read = |words: Vec<&'static str>| {
        let [name, kind, normal, most] = words[..] else { return None };
        let count = |rest: &str| rest.parse().ok();
        let kind = match kind {
            "program" => ChipKind::Program,
            "chip" => ChipKind::Other,
            "protector" => ChipKind::Protector,
            _ => match (kind.strip_prefix("amp"), kind.strip_prefix("comp")) {
                (Some(n), _) => ChipKind::Amplifiers(count(n)?),
                (_, Some(n)) => ChipKind::Comparators(count(n)?),
                _ => return None,
            },
        };
        let milli = |text: &str| text.parse::<f64>().ok().map(|v| v / 1000.0);
        Some((name, Chip { kind, amps: (milli(normal)?, milli(most)?) }))
    };
    entries(include_str!("chips.txt")).filter_map(read).collect()
});

static REGULATORS: Table<Regulator> = LazyLock::new(|| {
    let read = |words: Vec<&'static str>| {
        let [name, way, feedback, drop] = words[..] else { return None };
        let way = match way {
            "linear" => Way::Linear,
            "adjust" => Way::Adjust,
            "set" => Way::Set,
            "switching" => Way::Switching,
            "switch" => Way::Switch,
            "mirror" => Way::Mirror,
            "charger" => Way::Charger,
            "lights" => Way::Lights,
            _ => return None,
        };
        // `0.31@0.6`: at this many amperes, and in proportion below.
        let (drop, ohms) = match drop.split_once('@') {
            Some((volts, amps)) => {
                (Some(0.02), Some(volts.parse::<f64>().ok()? / amps.parse::<f64>().ok()?))
            }
            None => (drop.parse().ok(), None),
        };
        Some((name, Regulator { way, feedback: feedback.parse().ok(), drop, ohms }))
    };
    entries(include_str!("regulators.txt")).filter_map(read).collect()
});

/// What a regulator is made for, and how fast it is.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Limits {
    /// The highest voltage at its input.
    pub volts: Option<f64>,
    /// How long it takes to come up, in seconds.
    pub start: Option<f64>,
    /// Up to this frequency it follows a change of its load, in hertz.
    pub speed: Option<f64>,
}

static LIMITS: Table<Limits> = LazyLock::new(|| {
    let read = |words: Vec<&'static str>| {
        let [name, volts, start, speed] = words[..] else { return None };
        let number = |text: &str, unit: f64| text.parse::<f64>().ok().map(|v| v * unit);
        let speed = number(speed, 1e3);
        Some((name, Limits { volts: number(volts, 1.0), start: number(start, 1e-3), speed }))
    };
    entries(include_str!("limits.txt")).filter_map(read).collect()
});

/// How a reference of voltage works.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Holds {
    /// From an input to an output.
    Series,
    /// Between K and A, as a diode.
    Shunt,
    /// The same, with what holds between REF and A.
    Adjust,
    /// The same, with what holds between K and FB.
    Upper,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Reference {
    pub way: Holds,
    /// The least that it needs over itself, or between K and A.
    pub drop: f64,
    pub volts: f64,
}

/// What is known of a reference of voltage, by its name. None also if that doesn't tell which of its
/// family it is.
pub fn reference(name: &str) -> Option<Reference> {
    let name = name.to_uppercase();
    let is_edge = |c: char| c.is_whitespace() || matches!(c, '_' | '/' | '(' | ')' | ',');
    let of = |word: &str| {
        let fits = entries(include_str!("references.txt")).filter_map(|line| {
            let [way, drop, start, ends @ ..] = &line[..] else { return None };
            let rest = word.strip_prefix(start)?;
            let place = |own: &&str| match own.split_once('=') {
                None => Some((0, 0, own.parse().ok()?)),
                Some((end, volts)) => Some((rest.find(end)?, end.len(), volts.parse().ok()?)),
            };
            // What comes first counts, and of several there the longest.
            let volts = ends.iter().filter_map(place).min_by_key(|p| (p.0, 99 - p.1))?.2;
            let way = match *way {
                "series" => Holds::Series,
                "shunt" => Holds::Shunt,
                "adjust" => Holds::Adjust,
                _ => Holds::Upper,
            };
            Some((start.len(), Reference { way, drop: drop.parse().ok()?, volts }))
        });
        fits.max_by_key(|f| f.0).map(|f| f.1)
    };
    name.split(is_edge).filter(|w| w.len() > 4).find_map(of)
}

/// One between two wires, as a diode.
pub fn shunt(name: &str) -> Option<Reference> {
    reference(name).filter(|r| r.way != Holds::Series)
}

static SWITCHING: Table<f64> = LazyLock::new(|| {
    let read =
        |words: Vec<&'static str>| Some((words[0], words.get(1)?.parse::<f64>().ok()? * 1e3));
    entries(include_str!("switching.txt")).filter_map(read).collect()
});

/// How often a regulator with a coil switches, in hertz.
pub fn switches(name: &str) -> Option<f64> {
    find(&SWITCHING, name)
}

/// The families that beads against noise are sold under.
const BEADS: [&str; 10] =
    ["BLM", "MPZ", "MMZ", "BKP", "BKH", "PBY", "GZ1608", "GZ2012", "742792", "CBG"];

/// The ohms of a bead at 100 MHz by its name, as `BLM18PG121SN1D` or `MPZ1608S221A`. None if it
/// isn't the name of one.
pub fn bead(name: &str) -> Option<f64> {
    let at = BEADS.iter().find_map(|b| name.find(b).map(|i| i + b.len()))?;
    let word = name[at..].split([' ', '@']).next()?;
    let groups = word.split(|c: char| !c.is_ascii_digit());
    // Two digits and a number of zeros. Some families have no such code.
    let code = |g: &str| {
        let c: u32 = g.parse().ok().filter(|_| g.len() == 3)?;
        Some(f64::from(c / 10) * 10_f64.powi((c % 10) as i32)).filter(|o| (5.0..5000.0).contains(o))
    };
    Some(groups.filter_map(code).next().unwrap_or(300.0))
}

/// Radio modules: a chip with its capacitors on a small board of their own.
const MODULES: [&str; 12] = [
    "WROOM", "WROVER", "-MINI-1", "-MINI-2", "ESP-12", "ESP-07", "RN2483", "RFM95", "MDBT",
    "BL54L", "BL65", "BC95",
];

pub fn is_module(name: &str) -> bool {
    MODULES.iter().any(|m| name.contains(m))
}

/// The entry with the longest name that a word of the text starts with. Names of makers in front of
/// the type, as in `SN74LVC1G14`, are looked behind as well.
fn find<T: Copy>(table: &HashMap<&'static str, T>, text: &str) -> Option<T> {
    let text = text.to_uppercase();
    let words = text.split(|c: char| c.is_whitespace() || matches!(c, '_' | '/' | '(' | ')' | ','));
    let longest = |word: &str| {
        let ends = (2..=word.len()).rev().filter(|&end| word.is_char_boundary(end));
        ends.filter_map(|end| table.get(&word[..end])).next().copied()
    };
    words.into_iter().find_map(|word| {
        let bare = ["SN", "MM", "CY", "NC"].iter().find_map(|maker| word.strip_prefix(maker));
        longest(word).or_else(|| longest(bare?))
    })
}

pub fn chip(name: &str) -> Option<Chip> {
    find(&CHIPS, name)
}

pub fn regulator(name: &str) -> Option<Regulator> {
    let series = || {
        let own = reference(name).filter(|r| r.way == Holds::Series)?;
        Some(Regulator { way: Way::Linear, feedback: None, drop: Some(own.drop), ohms: None })
    };
    find(&REGULATORS, name).or_else(series)
}

pub fn limits(name: &str) -> Limits {
    find(&LIMITS, name).unwrap_or_default()
}

/// The voltage that the name of a fixed regulator ends with: `AMS1117-3.3`, `7805`, `TLV1117LV33`,
/// `XC6206P332`.
pub fn fixed_volts(name: &str) -> Option<f64> {
    let name = name.to_uppercase();
    if let Some(own) = reference(&name) {
        return Some(own.volts);
    }
    ecad_roles::supply::volts_of_name(&name)
}

/// What a field transistor of Infineon resists that has it in its name, in ohms: `IPT017N10NM5` has 1.7 mΩ
/// for 100 V. In `IPB120N04S4-02`, a family for cars, the first number is a current.
pub fn field_ohms(names: &str) -> Option<f64> {
    names.split(|c: char| !c.is_ascii_alphanumeric()).find_map(|word| {
        let rest = ["BSC", "BSZ", "IPT", "IPB", "IPP", "IPA", "IPI", "IPD", "IPF"].iter().find_map(|s| word.strip_prefix(s))?;
        let (tenths, after) = rest.split_at_checked(3)?;
        let after = after.strip_prefix(['N', 'P'])?;
        let is_volts = after.len() >= 2 && after.bytes().take(2).all(|b| b.is_ascii_digit());
        let is_car = after.as_bytes().get(2) == Some(&b'S') && after.as_bytes().get(3).is_some_and(u8::is_ascii_digit);
        let ohms = tenths.parse::<u32>().ok()? as f64 * 1e-4;
        (is_volts && !is_car && ohms > 0.0).then_some(ohms)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_chips() {
        assert_eq!(chip("ESP32-S3-WROOM-1").unwrap().amps, (0.09, 0.5));
        assert_eq!(chip("ESP32-S3-WROOM-1").unwrap().kind, ChipKind::Program);
        assert_eq!(bead("IND0603_MURATA_BLM18PG121SN1D"), Some(120.0));
        assert_eq!(bead("PBY201209T-601Y-N L0805"), Some(600.0));
        assert_eq!(bead("IND0805_WURTH_742792040"), Some(300.0));
        assert_eq!(bead("SRP5030HMT2R2M"), None);
        assert!(is_module("ESP32-C6-MINI-1") && !is_module("ESP32-C6"));
        assert_eq!(chip("TL072CD").unwrap().kind, ChipKind::Amplifiers(2));
        assert_eq!(chip("SN74LVC1G14DBVR").unwrap().amps.0, 0.0001);
        assert_eq!(chip("MaxLinear_XR22417-48").unwrap().amps.0, 0.07);
        assert_eq!(chip("ACME123"), None);
    }

    #[test]
    fn knows_regulators() {
        assert_eq!(regulator("AMS1117-3.3").unwrap().way, Way::Adjust);
        assert_eq!(regulator("7805").unwrap().drop, Some(2.0));
        assert_eq!(regulator("RT9080-33GJ5").unwrap().ohms, Some(0.31 / 0.6));
        assert_eq!(regulator("AP22653W6").unwrap().way, Way::Switch);
        assert_eq!(regulator("TPS54331DR").unwrap().feedback, Some(0.8));
        assert_eq!(regulator("STM32F103"), None);
    }

    #[test]
    fn all_simulated_chips_take_their_current() {
        let lost = ecad_chips::names().filter(|n| chip(&n.replace('#', "4")).is_none());
        assert_eq!(lost.collect::<Vec<_>>(), [""; 0]);
    }

    #[test]
    fn tables_are_read_whole() {
        let lines = |text: &str| text.lines().filter(|l| !l.starts_with('#')).count();
        assert_eq!(CHIPS.len(), lines(include_str!("chips.txt")));
        assert_eq!(REGULATORS.len(), lines(include_str!("regulators.txt")));
    }

    #[test]
    fn reads_fixed_voltages() {
        for (name, volts) in [
            ("AMS1117-3.3", 3.3),
            ("AMS1117-5.0", 5.0),
            ("AP2112K-1.8", 1.8),
            ("7805", 5.0),
            ("78L05", 5.0),
            ("LM7912CT", -12.0),
            ("L7812CV", 12.0),
            ("TLV1117LV33", 3.3),
            ("ME6211C33M5G", 3.3),
            ("RT9013-33GB", 3.3),
            ("XC6206P332MR", 3.3),
            ("LP2985-3V3", 3.3),
            ("R-78E5.0-0.5", 5.0),
            ("REF5030AID", 3.0),
            ("REF3020AIDBZ", 2.048),
            ("ADR4540ARZ", 4.096),
            ("LT1461ACS8-5", 5.0),
            ("LT1790BIS6-4.096", 4.096),
            ("MCP1501T-33E/CHY", 3.3),
            ("MAX6070AAUT21+T", 2.048),
            ("LM4040DBZ-2.5", 2.5),
            ("LM4040DIM3-10", 10.0),
            ("TL431", 2.495),
        ] {
            assert_eq!(fixed_volts(name), Some(volts), "{name}");
        }
        for name in [
            "LM317",
            "TPS54331",
            "AMS1117",
            "LM2596S-ADJ",
            "AP3441SHE-7B",
            "LT1373",
            "TPS62902RPJR",
        ] {
            assert_eq!(fixed_volts(name), None, "{name}");
        }
    }

    /// The numbers in the names are those of the data sheets, at 10 V.
    #[test]
    fn reads_what_transistors_resist() {
        for (name, ohms) in [("IPT017N10NM5LF2", 1.7e-3), ("BSC010N04LS", 1.0e-3), ("BSC160N10NS3", 16e-3), ("BSZ180P03NS3", 18e-3)] {
            assert!((field_ohms(name).unwrap() / ohms - 1.0).abs() < 1e-9, "{name}");
        }
        for name in ["IPB120N04S4-02", "IPD50N04S4-10", "IRF540N", "BSC", "BSS138"] {
            assert_eq!(field_ohms(name), None, "{name}");
        }
    }
}
