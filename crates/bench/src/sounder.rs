//! Loudspeakers and buzzers: what they are, by what people call them.

use crate::element::Does;
use crate::stand::has;
use crate::view::{View, is_called};
use ecad_board::NetId;
use ecad_roles::{Kind, PadRef};

/// How a part makes sound.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    /// Plays all that comes.
    Loudspeaker { ohms: f64 },
    /// Needs a tone, and is loudest at one frequency.
    Buzzer { hertz: f64, volts: f64 },
    /// Has a tone of its own once it has its voltage.
    Beeper { hertz: f64, volts: f64 },
    /// One of the last two, but its name doesn't say which.
    Either { hertz: f64, volts: f64 },
}

pub(crate) struct Sounder {
    pub sort: Sort,
    /// Its plus comes first.
    pub ends: [PadRef; 2],
    /// What it is for the circuit.
    pub does: Does,
    pub says: String,
}

/// Without a voltage in its name.
const VOLTS: f64 = 5.0;
/// What one with a tone of its own takes, in amperes.
const TAKES: f64 = 0.03;
/// The coil of a buzzer, in ohms, and the plates of one with a crystal, in farads.
const COIL: f64 = 42.0;
const PLATES: f64 = 15e-9;

/// The first number before one of these units.
fn before(text: &str, units: &[&str]) -> Option<f64> {
    let bytes = text.as_bytes();
    for (at, _) in text.char_indices() {
        let Some(unit) = units.iter().find(|u| text[at..].starts_with(**u)) else { continue };
        let is_end = text[at + unit.len()..].chars().next().is_none_or(|c| !c.is_ascii_alphanumeric());
        let head = text[..at].trim_end();
        let is_digit = |b: &u8| b.is_ascii_digit() || *b == b'.';
        let from = head.len() - bytes[..head.len()].iter().rev().take_while(|b| is_digit(b)).count();
        if let (true, Ok(value)) = (is_end, head[from..].parse()) {
            return Some(value);
        }
    }
    None
}

/// What a name says of it.
fn sort_of(about: &str, is_loudspeaker: bool) -> (Sort, Does, String) {
    let khz = before(about, &["KHZ"]).map(|k| k * 1e3).or_else(|| before(about, &["HZ"]));
    let is_crystal = has(about, &["PIEZO", "CRYSTAL", "PKM", "PS12", "CPT-", "CPE-", "CPI-", "ULTRASOUND"]);
    let plates = Does::Capacitor { farads: PLATES };
    if is_loudspeaker && !is_crystal {
        let own = before(about, &["OHMS", "OHM", "Ω", "Ω", "R"]).filter(|o| (2.0..=600.0).contains(o));
        let usual = if has(about, &["EARPHONE", "HEADPHONE"]) { 32.0 } else { 8.0 };
        let ohms = own.unwrap_or(usual);
        let says = match own {
            Some(_) => String::new(),
            None => format!("taken as one of {ohms} Ω, its value can say another, such as 4 Ω"),
        };
        return (Sort::Loudspeaker { ohms }, Does::Resistor { ohms }, says);
    }
    // TMB12A05: 5 V.
    let coded = ["TMB12A", "TMB12D", "TMB09A"].iter().find_map(|n| {
        let at = about.find(n)? + n.len();
        about.get(at..at + 2)?.parse().ok()
    });
    let volts = coded.or_else(|| before(about, &["VDC", "V"])).filter(|v| (1.0..=48.0).contains(v));
    let own = volts.unwrap_or(VOLTS);
    let is_active = coded.is_some()
        || has(about, &["ACTIVE", "INDICATOR", "CMI-", "CPI-", "CEP-", "SFM-", "OSCILLATOR"])
            && !has(about, &["PASSIVE", "INACTIVE"]);
    let is_passive = is_crystal && !is_active
        || has(about, &["PASSIVE", "TRANSDUCER", "MLT-", "CEM-", "CMT-", "KLJ-", "CSS-", "AT-"]);
    if is_active {
        let hertz = khz.unwrap_or(2300.0);
        let says = match volts {
            Some(_) => String::new(),
            None => format!("taken as one for {own} V"),
        };
        return (Sort::Beeper { hertz, volts: own }, Does::Resistor { ohms: own / TAKES }, says);
    }
    if is_passive {
        let hertz = khz.unwrap_or(if is_crystal { 4000.0 } else { 2700.0 });
        let coil = before(about, &["OHMS", "OHM", "Ω", "Ω"]).unwrap_or(COIL);
        let does = if is_crystal { plates } else { Does::Resistor { ohms: coil } };
        return (Sort::Buzzer { hertz, volts: own }, does, "loudest at a usual frequency".to_owned());
    }
    let says = "whether it has a tone of its own isn't known, so it takes both, a tone or only its voltage. \
                Its value can say it: Active buzzer 5V or Passive buzzer";
    let hertz = khz.unwrap_or(2300.0);
    (Sort::Either { hertz, volts: own }, Does::Resistor { ohms: own / TAKES }, says.to_owned())
}

pub(crate) fn of(view: &View, part: u32) -> Option<Sounder> {
    let own = view.part(part);
    if !matches!(own.kind, Kind::Chip | Kind::Connector | Kind::Crystal | Kind::Battery) {
        return None;
    }
    let reference = own.reference.to_uppercase();
    let letters = reference.trim_end_matches(|c: char| !c.is_ascii_alphabetic());
    let library = view.footprint(part).lib_id.to_uppercase();
    let about = format!("{} {library}", view.about(part)).to_uppercase();
    let is_buzzer = matches!(letters, "BZ" | "BZR" | "BUZ" | "BUZZER") || has(&about, &["BUZZER", "BEEPER"]);
    let words = ["SPEAKER", "EARPHONE", "HEADPHONE"];
    let is_loudspeaker = matches!(letters, "LS" | "SPK" | "SPKR") || has(&about, &words);
    if !is_buzzer && !is_loudspeaker {
        return None;
    }
    let nets = view.by_net(part, |r| view.net(r) != NetId::NONE);
    let [a, b] = &nets[..] else { return None };
    let (a, b) = (a[0], b[0]);
    let is_minus = |r: PadRef| is_called(&view.pin(r), &["-", "N", "MINUS", "NEG", "GND"]);
    let is_first = |r: PadRef| view.roles.pad(r).number == "1";
    // Without names the first pin is the plus.
    let has_names = is_minus(a) || is_minus(b);
    let is_turned = if has_names { is_minus(a) } else { is_first(b) };
    let (sort, does, says) = sort_of(&about, is_loudspeaker && !is_buzzer);
    Some(Sounder { sort, ends: if is_turned { [b, a] } else { [a, b] }, does, says })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_them_by_their_names() {
        let of = |about: &str, is_loudspeaker| sort_of(about, is_loudspeaker).0;
        assert_eq!(of("8Ω 1W SPEAKER", true), Sort::Loudspeaker { ohms: 8.0 });
        assert_eq!(of("SPEAKER 4 OHM", true), Sort::Loudspeaker { ohms: 4.0 });
        assert_eq!(of("SPEAKER 4R 3W", true), Sort::Loudspeaker { ohms: 4.0 });
        assert_eq!(of("SPEAKER", true), Sort::Loudspeaker { ohms: 8.0 });
        assert_eq!(of("TMB12A05", false), Sort::Beeper { hertz: 2300.0, volts: 5.0 });
        assert_eq!(of("ACTIVE BUZZER 12V", false), Sort::Beeper { hertz: 2300.0, volts: 12.0 });
        assert_eq!(of("PASSIVE BUZZER 2.7KHZ", false), Sort::Buzzer { hertz: 2700.0, volts: 5.0 });
        assert!(matches!(of("PS1240P02BT", false), Sort::Buzzer { hertz: 4000.0, .. }));
        assert!(matches!(of("BUZZER", false), Sort::Either { .. }));
    }
}
