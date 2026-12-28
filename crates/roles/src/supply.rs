//! Which supply a regulator makes, and which one a chip can run from. Names say the first; the second is from
//! data sheets of the makers, for the families that are used most. What is not known here is `None`, and
//! nobody may guess it.

use ecad_schematic::{Design, Nets, Node, PinKind, Power};
use ecad_sexpr::markup::level;
use std::collections::BTreeSet;

/// What a chip may be supplied with, in volts.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Range {
    pub least: f64,
    pub most: f64,
    /// Said behind the numbers, such as ` with its 16 MHz crystal`.
    pub when: &'static str,
}

impl Range {
    pub fn fits(&self, volts: f64) -> bool {
        (self.least..=self.most).contains(&volts)
    }

    /// `3 to 3.6 V`.
    pub fn words(&self) -> String {
        format!("{} to {} V{}", self.least, self.most, self.when)
    }
}

/// The output of a regulator with a fixed voltage.
#[derive(Clone, PartialEq, Debug)]
pub struct Rail {
    /// A place in `Design::parts`.
    pub part: usize,
    pub reference: String,
    /// The number of its pin.
    pub pin: String,
    pub volts: f64,
}

impl Rail {
    /// What people call such a supply: `+3V3`, `+5V`.
    pub fn name(&self) -> String {
        let whole = self.volts.trunc();
        match ((self.volts - whole) * 100.0).round() as i32 {
            0 => format!("+{whole}V"),
            part if part % 10 == 0 => format!("+{whole}V{}", part / 10),
            part => format!("+{whole}V{part:02}"),
        }
    }
}

/// Where a chip can get a supply from.
#[derive(Clone, PartialEq, Debug)]
pub enum Source {
    /// From this one, and others that fit too.
    From(Rail, Vec<Rail>),
    /// There are regulators, but none makes what it needs.
    Unfit(Range, Vec<Rail>),
    /// Nobody here knows what the chip needs.
    Unknown(Vec<Rail>),
    /// There is no regulator, or it is not a pin for the usual supply of a chip.
    None,
}

impl Source {
    /// Why a chip does not run from the regulators that are there, without a full stop. Nothing if it can, or if
    /// there is none.
    pub fn why_not(&self, reference: &str) -> Option<String> {
        let list = |all: &[Rail]| {
            let each: Vec<String> = all.iter().map(|r| format!("{} makes {} V", r.reference, r.volts)).collect();
            each.join(" and ")
        };
        match self {
            Source::Unfit(range, all) => Some(format!("{reference} needs {}, but {}", range.words(), list(all))),
            Source::Unknown(all) => {
                Some(format!("{}. The datasheet of {reference} says whether it can run from that", list(all)))
            }
            Source::From(..) | Source::None => None,
        }
    }
}

/// The voltage that the name of a fixed regulator ends with: `AMS1117-3.3`, `7805`, `TLV1117LV33`,
/// `XC6206P332`.
pub fn volts_of_name(name: &str) -> Option<f64> {
    let name = name.to_uppercase();
    let digits = |c: char| c.is_ascii_digit();
    let word = name.split(|c: char| c.is_whitespace() || c == '_').find(|w| w.contains(digits))?;
    // `7805`, `LM78L05ACZ`, `L7912CV`.
    for (series, sign) in [("78", 1.0), ("79", -1.0)] {
        let Some(at) = word.find(series).filter(|&at| at <= 3) else { continue };
        let rest = word[at + 2..].trim_start_matches(|c: char| c.is_ascii_alphabetic());
        // `R-78E5.0-0.5`.
        let number: String = rest.chars().take_while(|c| digits(*c) || *c == '.').collect();
        if number.contains('.') {
            return number.parse::<f64>().ok().map(|v| v * sign);
        }
        let volts: String = rest.chars().take(2).collect();
        let is_known =
            matches!(&*volts, "05" | "06" | "08" | "09" | "10" | "12" | "15" | "18" | "24");
        if is_known && !word[..at].contains(digits) {
            return volts.parse::<f64>().ok().map(|v| v * sign);
        }
    }
    // `-3.3`, `-5.0V`, `-3V3`.
    for part in name.split(['-', '_', ' ']).skip(1) {
        let part = part.trim_end_matches('V').replace('V', ".");
        let number: String = part.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        if number.contains('.')
            && let Ok(volts) = number.parse::<f64>()
            && (0.5..=30.0).contains(&volts)
        {
            return Some(volts);
        }
    }
    // `LM2596S-5` and `LM2576T-12` have whole volts, where `TLV1117-12` means 1.2.
    if word.starts_with("LM2")
        && let Some(volts @ ("5" | "8" | "9" | "10" | "12" | "15")) = word.split('-').nth(1)
    {
        return volts.parse().ok();
    }
    // `XC6206P332` counts like the marking of a resistor.
    if let Some(code) = word.strip_prefix("XC6206P").and_then(|rest| rest.get(..2)) {
        return code.parse::<f64>().ok().map(|v| v / 10.0);
    }
    // `MCP1700-3302E` has tenths of a volt first.
    if word.starts_with("MCP1")
        && let Some(code) = word.split('-').nth(1).and_then(|rest| rest.get(..3))
        && code.chars().all(digits)
    {
        return code[..2].parse::<f64>().ok().map(|v| v / 10.0);
    }
    // `LV33`, `C33`, `-33GB`: the last two digits that stand alone behind the number of the type.
    // Only voltages that are usual, as other digits mean anything.
    let runs: Vec<&str> =
        word.split(|c: char| !c.is_ascii_digit()).filter(|run| !run.is_empty()).collect();
    match runs.iter().skip(1).rfind(|run| run.len() == 2).copied()? {
        "12" => Some(1.2),
        "15" => Some(1.5),
        "18" => Some(1.8),
        "25" => Some(2.5),
        "28" => Some(2.8),
        "30" => Some(3.0),
        "33" => Some(3.3),
        "50" => Some(5.0),
        _ => None,
    }
}

/// Starts of names, and the least and most volts at the main supply pins. The narrower range where a family
/// has several. Only what was read in a data sheet of the maker belongs here. The first that fits counts.
const TAKES: [(&str, f64, f64, &str); 39] = [
    // Modules and processors with radio.
    ("ESP32", 3.0, 3.6, ""),
    ("ESP8266", 3.0, 3.6, ""),
    ("ESP-", 3.0, 3.6, ""),
    ("NRF24L01", 1.9, 3.6, ""),
    ("RP2040", 3.14, 3.46, ""),
    // Up to 10 MHz at 2.7 V and 20 MHz at 4.5 V, evenly between them, and the usual crystal has 16 MHz.
    ("ATMEGA48", 3.8, 5.5, " with a 16 MHz crystal"),
    ("ATMEGA88", 3.8, 5.5, " with a 16 MHz crystal"),
    ("ATMEGA168", 3.8, 5.5, " with a 16 MHz crystal"),
    ("ATMEGA328", 3.8, 5.5, " with a 16 MHz crystal"),
    ("ATMEGA32U4", 4.5, 5.5, " with a 16 MHz crystal"),
    ("ATMEGA2560", 4.5, 5.5, " with a 16 MHz crystal"),
    ("ATTINY25", 2.7, 5.5, ""),
    ("ATTINY45", 2.7, 5.5, ""),
    ("ATTINY85", 2.7, 5.5, ""),
    ("ATSAMD21", 1.62, 3.63, ""),
    // Memories.
    ("24LC", 2.5, 5.5, ""),
    ("24AA", 1.8, 5.5, ""),
    ("AT24C", 2.7, 5.5, ""),
    // Sensors and clocks.
    ("BME280", 1.71, 3.6, ""),
    ("BMP280", 1.71, 3.6, ""),
    ("DS1307", 4.5, 5.5, ""),
    ("DS18B20", 3.0, 5.5, ""),
    // Between chips and cables.
    ("MAX485", 4.75, 5.25, ""),
    ("MAX3232", 3.0, 5.5, ""),
    ("MAX232", 4.5, 5.5, ""),
    ("MCP2551", 4.5, 5.5, ""),
    ("MCP2515", 2.7, 5.5, ""),
    ("SN65HVD230", 3.0, 3.6, ""),
    ("MCP23017", 1.8, 5.5, ""),
    ("MCP23S17", 1.8, 5.5, ""),
    ("MCP3008", 2.7, 5.5, ""),
    ("PCF8574", 2.5, 6.0, ""),
    // Timers and amplifiers.
    ("NE555", 4.5, 16.0, ""),
    ("LM555", 4.5, 16.0, ""),
    ("TLC555", 2.0, 15.0, ""),
    ("LM358", 3.0, 26.0, ""),
    ("LM324", 3.0, 26.0, ""),
    ("LM393", 2.0, 30.0, ""),
    ("MCP6002", 1.8, 6.0, ""),
];

/// The families of STM32 whose supply is 2 to 3.6 V. Those with an 8 at the end of their number, such as the
/// STM32F078, have a core that wants 1.8 V from outside.
fn stm32(name: &str) -> Option<Range> {
    let rest = name.strip_prefix("STM32")?;
    let family = rest.get(..2)?;
    let is_usual = ["F0", "F1", "F2", "F3", "F4", "F7", "G0", "G4", "H7", "L0", "L1", "L4"].contains(&family);
    let is_low = matches!(family, "F0" | "F3") && rest.as_bytes().get(3) == Some(&b'8');
    (is_usual && !is_low).then_some(Range { least: if family == "F0" { 2.4 } else { 2.0 }, most: 3.6, when: "" })
}

/// Logic with numbers from 74, by its family: `74HC595`, `SN74LVC1G08`.
fn logic(name: &str) -> Option<Range> {
    let rest = ["SN74", "CD74", "MC74", "74"].iter().find_map(|s| name.strip_prefix(s))?;
    let end = rest.find(|c: char| c.is_ascii_digit())?;
    let is_small = rest.get(end + 1..end + 2) == Some("G");
    let (least, most) = match &rest[..end] {
        "HC" => (2.0, 6.0),
        "HCT" | "AHCT" | "ACT" => (4.5, 5.5),
        "AHC" => (2.0, 5.5),
        "LS" => (4.75, 5.25),
        "LVC" if is_small => (1.65, 5.5),
        "LVC" => (1.65, 3.6),
        _ => return None,
    };
    Some(Range { least, most, when: "" })
}

/// Flash chips of Winbond, whose letter behind the number says the voltage: V is 3 V, W is 1.8 V.
fn flash(name: &str) -> Option<Range> {
    let rest = name.strip_prefix("W25Q")?.trim_start_matches(|c: char| c.is_ascii_digit());
    (rest.as_bytes().get(1) == Some(&b'V')).then_some(Range { least: 3.0, most: 3.6, when: "" })
}

/// What a chip with this name runs from, at its main supply pins.
pub fn takes(name: &str) -> Option<Range> {
    let name = name.to_uppercase();
    let listed = || {
        let (_, least, most, when) = *TAKES.iter().find(|t| name.starts_with(t.0))?;
        Some(Range { least, most, when })
    };
    stm32(&name).or_else(|| logic(&name)).or_else(|| flash(&name)).or_else(listed)
}

/// Whether a pin with this name is for the usual supply of a chip. What takes a battery, a motor or the input
/// of a converter has another name.
fn is_main(pin: &str) -> bool {
    const MAIN: [&str; 15] = [
        "VCC", "VDD", "AVCC", "AVDD", "VDDA", "DVCC", "DVDD", "IOVDD", "VDDIO", "VDD_IO", "VCCIO", "VLOGIC", "3V3",
        "VDD33", "V+",
    ];
    // `V_{DD}` is called the same.
    MAIN.contains(&&*level(pin).to_uppercase())
}

/// Regulators that make a voltage below ground, though their names don't say so.
const BELOW: [&str; 8] = ["ADP718", "LT1964", "LT3015", "LT3090", "LT3091", "TPS723", "TPS7A30", "TPS7A33"];

/// The regulators of a design whose voltage is known. What is not fitted counts too, as it is only a variant.
pub fn rails(design: &Design) -> Vec<Rail> {
    regulators(design).filter_map(|(part, pin, volts)| Some((part, pin, volts?))).map(|(part, pin, volts)| {
        Rail { part, reference: design.parts[part].reference.clone(), pin, volts }
    }).collect()
}

/// Each regulator with the pin that gives, and the voltage if it is known.
fn regulators(design: &Design) -> impl Iterator<Item = (usize, String, Option<f64>)> + '_ {
    design.parts.iter().enumerate().filter_map(|(i, p)| {
        let symbol = design.symbol(p);
        let (library, name) = symbol.lib_id.split_once(':')?;
        let is_part = design.page(p.sheet).lib(symbol).is_some_and(|l| l.power == Power::No);
        let is_below = BELOW.iter().any(|b| name.to_uppercase().starts_with(b));
        if !library.starts_with("Regulator_") || !is_part || is_below {
            return None;
        }
        let pin = design.pins(p).find(|q| q.kind == PinKind::PowerOut)?.pin.number.clone();
        // The value says more, as people change only that.
        let volts = volts_of_name(&p.value).or_else(|| volts_of_name(name));
        volts.is_none_or(|v| v > 0.0).then_some((i, pin, volts))
    })
}

/// What a linear regulator runs from, if another one is there to feed it: enough above what it makes, and
/// little enough that it stays cool. Small ones break above 6 V.
fn before(volts: f64) -> Range {
    Range { least: volts + 1.3, most: (volts + 3.3).min(6.0), when: "" }
}

/// Where a supply pin of a part can get its power from. Of several regulators that fit, the one that most
/// chips run from, as signals between them need the same voltage, and else the lowest: somebody put it there
/// for a chip.
pub fn source(design: &Design, nets: &Nets, part: usize, pin: &str) -> Source {
    let Some(own) = design.parts.get(part) else { return Source::None };
    let (library, name) = design.symbol(own).lib_id.split_once(':').unwrap_or(("", &own.value));
    let mut all = rails(design);
    let chained = library.starts_with("Regulator_");
    let range = if chained {
        let is_input = matches!(&*level(pin).to_uppercase(), "VI" | "VIN" | "IN");
        let made = all.iter().find(|r| r.reference == own.reference).map(|r| r.volts);
        let Some(made) = made.filter(|_| is_input && library == "Regulator_Linear") else { return Source::None };
        all.retain(|r| r.reference != own.reference);
        before(made)
    } else {
        if !is_main(pin) || all.is_empty() {
            return Source::None;
        }
        let Some(range) = takes(name).or_else(|| takes(&own.value)) else { return Source::Unknown(all) };
        range
    };
    let mut fit: Vec<Rail> = all.iter().filter(|r| range.fits(r.volts)).cloned().collect();
    if fit.is_empty() {
        // What a regulator runs from comes from outside then.
        return if chained { Source::None } else { Source::Unfit(range, all) };
    }
    fit.sort_by(|a, b| {
        let count = |r: &Rail| chips_on(design, nets, r, &own.reference);
        count(b).cmp(&count(a)).then(a.volts.total_cmp(&b.volts))
    });
    let first = fit.remove(0);
    Source::From(first, fit)
}

/// How many other chips a regulator feeds. Regulators behind it don't count.
fn chips_on(design: &Design, nets: &Nets, rail: &Rail, but: &str) -> usize {
    let is_out = |n: &Node| n.reference == rail.reference && n.pin == rail.pin;
    let Some(net) = nets.all.iter().find(|n| n.nodes.iter().any(is_out)) else { return 0 };
    let is_regulator = |n: &Node| {
        let part = design.parts.iter().find(|p| p.reference == n.reference);
        part.is_some_and(|p| design.symbol(p).lib_id.starts_with("Regulator_"))
    };
    let takes = net.nodes.iter().filter(|n| n.kind == PinKind::PowerIn && n.reference != but && !is_regulator(n));
    takes.map(|n| n.reference.as_str()).collect::<BTreeSet<_>>().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_the_voltage() {
        let all = [
            ("AMS1117-3.3", Some(3.3)),
            ("LM7805_TO220", Some(5.0)),
            ("LM2596S-5", Some(5.0)),
            ("LM2596T-12", Some(12.0)),
            ("TLV1117-12", Some(1.2)),
            ("MCP1700-3302E_SOT23", Some(3.3)),
            ("MCP1700x-330xxTT", Some(3.3)),
            ("LM2596S-ADJ", None),
            ("LM317_TO-220", None),
        ];
        for (name, volts) in all {
            assert_eq!(volts_of_name(name), volts, "{name}");
        }
    }

    #[test]
    fn chips_take_what_their_makers_say() {
        let fits = |name: &str, volts| takes(name).map(|r| r.fits(volts));
        for name in ["ESP32-C3-WROOM-02", "STM32F103C8Tx", "RP2040", "ATtiny85-20S", "W25Q32JVSS", "BME280", "74HC595"] {
            assert_eq!(fits(name, 3.3), Some(true), "{name}");
        }
        for name in ["ESP32-WROOM-32E", "STM32F103C8Tx", "RP2040", "BME280", "W25Q32JVSS", "74LVC245"] {
            assert_eq!(fits(name, 5.0), Some(false), "{name}");
        }
        for name in ["ATmega328P-A", "MAX485E", "74HCT245", "NE555D", "MCP2551-I-SN"] {
            assert_eq!((fits(name, 3.3), fits(name, 5.0)), (Some(false), Some(true)), "{name}");
        }
        for name in ["STM32F078CBTx", "W25Q32JWSS", "CHIP9000", "ULN2803A", "74XYZ1"] {
            assert_eq!(takes(name), None, "{name}");
        }
        assert_eq!(takes("STM32F1").unwrap().words(), "2 to 3.6 V");
    }

    #[test]
    fn rails_have_the_names_that_people_use() {
        let name = |volts| Rail { part: 0, reference: String::new(), pin: String::new(), volts }.name();
        let names = [3.3, 5.0, 12.0, 1.8, 0.95].map(name);
        assert_eq!(names, ["+3V3", "+5V", "+12V", "+1V8", "+0V95"]);
    }
}
