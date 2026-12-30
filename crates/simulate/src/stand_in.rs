//! Usual models for parts that nobody gave one, so that a circuit can be tried out without any setup. KiCad
//! leaves such parts out. Who asks for these is told which parts got one.

use crate::fields::{DEVICE, LIBRARY, NAME, PARAMS, PINS, SUBTYPE, UNITS};
use ecad_roles::amps::{self, Amplifier};
use ecad_roles::names::{N_FIELD, NPN, P_FIELD, PNP, ZENER, has, is_schottky, light, zener_volts};
use ecad_roles::supply::volts_of_name;
use ecad_roles::value;
use ecad_schematic::{Design, LibPin, PinKind};

/// A model for a part, and what it is in words.
pub(crate) struct StandIn {
    pub fields: Vec<(&'static str, String)>,
    pub says: String,
}

/// The libraries that are made here have names that start with this.
pub(crate) const MADE: &str = "falkonda/";

/// How a common silicon diode, a Schottky diode and a Zener diode conduct. The simulation of boards has the same.
const SILICON: &str = "is=4n n=1.8 rs=0.05";
const SCHOTTKY: &str = "is=1u n=1.05 rs=0.05";
const BIPOLAR: &str = "is=1e-14 bf=200 vaf=100 rb=10 rc=0.2";

/// What the name and the description of a part say, in capitals.
struct About {
    /// The symbol and the value.
    name: String,
    /// The description too.
    all: String,
    value: String,
    reference: String,
}

impl About {
    /// Whether one of these is a word of the text, not only a part of one.
    fn is_called(&self, words: &[&str]) -> bool {
        self.all.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| words.contains(&w))
    }

    /// Whether the first of two is meant. What the symbol says goes before its description.
    fn is_first(&self, a: &[&str], b: &[&str], lists: [&[&str]; 2]) -> Option<bool> {
        let of = |text: &str, a: &[&str], b: &[&str]| match (has(text, a), has(text, b)) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        };
        of(&self.name, a, b).or_else(|| of(&self.all, a, b)).or_else(|| {
            // The lists have starts of names, and one that says more goes first.
            match (has(&self.name, lists[0]), has(&self.name, lists[1])) {
                (true, _) => Some(true),
                (_, true) => Some(false),
                _ => None,
            }
        })
    }
}

fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-')).collect::<String>().to_uppercase()
}

fn number_of(pins: &[&LibPin], names: &[&str]) -> Option<String> {
    pins.iter().find(|p| names.contains(&&*plain(&p.name))).map(|p| p.number.clone())
}

fn told(pins: &[(&str, &str)]) -> String {
    let all: Vec<String> = pins.iter().map(|(name, number)| format!("{number}={name}")).collect();
    all.join(" ")
}

/// A model for a part, if it is of a kind that has a usual one.
pub(crate) fn of(design: &Design, part: usize) -> Option<StandIn> {
    let part = &design.parts[part];
    let symbol = design.symbol(part);
    let lib = design.page(part.sheet).lib(symbol)?;
    let name = format!("{} {}", symbol.lib_id, part.value).to_uppercase();
    let about = About {
        all: format!("{name} {} {}", lib.description, lib.keywords).to_uppercase(),
        value: part.value.to_uppercase(),
        reference: part.reference.to_uppercase(),
        name,
    };
    let own: Vec<&LibPin> = design.pins(part).map(|p| p.pin).filter(|p| p.kind != PinKind::NoConnect).collect();
    let is_whole = lib.units <= 1;
    let whole = || {
        diode(&about, &own)
            .or_else(|| transistor(&about, &own))
            .or_else(|| regulator(&about, &own))
            .or_else(|| two_pins(&about, &own))
            .or_else(|| potentiometer(&about, &own))
    };
    amplifier(&about, &own, is_whole).or_else(|| is_whole.then(whole)?)
}

fn device(device: &str, subtype: &str, pins: String, params: String, says: String) -> StandIn {
    let mut fields = vec![(DEVICE, device.to_owned()), (PINS, pins), (PARAMS, params)];
    if !subtype.is_empty() {
        fields.push((SUBTYPE, subtype.to_owned()));
    }
    StandIn { fields, says }
}

fn diode(about: &About, pins: &[&LibPin]) -> Option<StandIn> {
    let [_, _] = pins else { return None };
    let anode = number_of(pins, &["A", "ANODE", "+"])?;
    let cathode = number_of(pins, &["K", "C", "CATHODE", "KATHODE", "-"])?;
    let is_light = about.is_called(&["LED", "LEDS", "EMITTING"]) || about.name.contains(":LED");
    let is_diode = is_light || about.reference.starts_with('D') || has(&about.all, &["DIODE", "SCHOTTKY", "ZENER"]);
    // One that only guards against surges conducts nothing in normal use.
    if !is_diode || about.is_called(&["TVS", "SURGE", "ESD"]) {
        return None;
    }
    let (params, says) = if is_light {
        let (volts, _) = light(&format!("{} {}", about.name, about.all));
        // Two times the voltage of heat, and 5 ohms.
        let start = 0.01 / ((volts - 0.05) / 0.0517).exp();
        (format!("is={start:e} n=2 rs=5"), format!("a common LED of {volts} V"))
    } else if has(&about.name, &ZENER) || about.all.contains("ZENER") {
        let volts = zener_volts(&about.value).or_else(|| zener_volts(&about.all))?;
        (format!("is=4n n=1.8 rs=1 bv={volts} ibv=5m"), format!("a common diode that holds {volts} V"))
    } else if is_schottky(&about.name) || about.all.contains("SCHOTTKY") {
        (SCHOTTKY.to_owned(), "a common Schottky diode".to_owned())
    } else {
        (SILICON.to_owned(), "a common silicon diode".to_owned())
    };
    Some(device("D", "", told(&[("A", &anode), ("K", &cathode)]), params, says))
}

fn transistor(about: &About, pins: &[&LibPin]) -> Option<StandIn> {
    let of = |names: &[&str]| number_of(pins, names);
    if let (Some(b), Some(c), Some(e)) = (of(&["B", "BASE"]), of(&["C", "COLLECTOR"]), of(&["E", "EMITTER"])) {
        if has(&about.all, &["DIGITAL TRANSISTOR", "DARLINGTON", "PREBIASED", "PRE-BIASED"]) {
            return None;
        }
        let is_pnp = about.is_first(&["PNP"], &["NPN"], [&PNP, &NPN])?;
        let kind = if is_pnp { "PNP" } else { "NPN" };
        let pins = told(&[("C", &c), ("B", &b), ("E", &e)]);
        return Some(device(kind, "GUMMELPOON", pins, BIPOLAR.to_owned(), format!("a common {kind} transistor")));
    }
    let (g, d, s) = (of(&["G", "GATE"])?, of(&["D", "DRAIN"])?, of(&["S", "SOURCE"])?);
    // These conduct while nothing is at their gate.
    if has(&about.all, &["JFET", "DEPLETION", "GAN"]) {
        return None;
    }
    let (p, n) = (["P-CH", "PMOS", "P-MOS", "P CH"], ["N-CH", "NMOS", "N-MOS", "N CH"]);
    let is_p = about.is_first(&p, &n, [&P_FIELD, &N_FIELD])?;
    let (starts, ohms) = match () {
        () if has(&about.name, &["2N700", "BSS138", "BS170", "BSS84", "BSS123"]) => (1.6, 2.0),
        () if has(&about.all, &["IRF", "TO-220", "TO-247", "IRLZ", "STP"]) => (3.0, 0.03),
        () => (1.2, 0.04),
    };
    let (kind, sign, letter) = if is_p { ("PMOS", "-", "P") } else { ("NMOS", "", "N") };
    let params = format!("vto={sign}{starts} kp={} rd={} is=1p", 2.0 / ohms, ohms / 2.0);
    let pins = told(&[("D", &d), ("G", &g), ("S", &s)]);
    Some(device(kind, "VDMOS", pins, params, format!("a common {letter}-channel transistor")))
}

fn made(name: &str, pins: String, says: String) -> StandIn {
    let fields = vec![(LIBRARY, format!("{MADE}{name}")), (NAME, name.replace([' ', '/', '.', '-'], "_")), (PINS, pins)];
    StandIn { fields, says }
}

/// Operational amplifiers and comparators, whose units each have one. The supply can be a unit of its own.
fn amplifier(about: &About, pins: &[&LibPin], is_whole: bool) -> Option<StandIn> {
    let known = amps::AMPLIFIERS.iter().filter(|a| about.name.contains(a.0)).max_by_key(|a| a.0.len());
    let is_comparator = about.all.contains("COMPARATOR");
    let is_amplifier = has(&about.all, &["OPERATIONAL", "OPAMP", "OP AMP", "OP-AMP"]) || known.is_some();
    if !is_comparator && !is_amplifier {
        return None;
    }
    let of = |names: &[&str]| number_of(pins, names);
    let high = of(&["V+", "VCC", "VDD", "VS+", "+VS", "VCC+", "VDD+", "VS"]);
    let low = of(&["V-", "VEE", "VSS", "GND", "VS-", "-VS", "VCC-", "VSS-"]);
    let output = pins.iter().find(|p| matches!(p.kind, PinKind::Output | PinKind::OpenCollector));
    let plus = of(&["+", "IN+", "+IN", "INP", "VIN+", "+INPUT"]);
    let minus = of(&["-", "IN-", "-IN", "INN", "INM", "VIN-", "-INPUT"]);
    let ends = [("plus", plus), ("minus", minus), ("out", output.map(|p| p.number.clone())), ("high", high), ("low", low)];
    let there: Vec<(&str, &str)> = ends.iter().filter_map(|(n, p)| Some((*n, p.as_deref()?))).collect();
    if is_whole && there.len() < 5 || there.is_empty() {
        return None;
    }
    let is_open = output.is_some_and(|p| p.kind == PinKind::OpenCollector) || about.all.contains("OPEN COLLECTOR");
    let pins = told(&there);
    let mut out = match (is_comparator, known) {
        (true, _) if is_open || has(&about.name, &["LM393", "LM339", "LM311", "LM2903", "LM2901"]) => {
            made("comparator/open", pins, "a common comparator with an open output".to_owned())
        }
        (true, _) => made("comparator/driven", pins, "a common comparator".to_owned()),
        (_, Some((name, own))) => {
            let says = format!("an operational amplifier of {} MHz, as the data sheet of {name} says", own.speed / 1e6);
            made(&format!("amplifier/{name}"), pins, says)
        }
        _ => made("amplifier/usual", pins, "a common operational amplifier of 1 MHz".to_owned()),
    };
    if !is_whole {
        out.fields.push((UNITS, "mode=repeat shared=high,low".to_owned()));
    }
    Some(out)
}

/// Those with three ends that make a fixed voltage above ground.
fn regulator(about: &About, pins: &[&LibPin]) -> Option<StandIn> {
    if has(&about.all, &["SWITCHING", "NEGATIVE", "BUCK", "BOOST", "ADJUSTABLE", "REFERENCE"]) {
        return None;
    }
    let of = |names: &[&str]| number_of(pins, names);
    let input = of(&["VI", "VIN", "IN", "INPUT"])?;
    let output = of(&["VO", "VOUT", "OUT", "OUTPUT"])?;
    let ground = of(&["GND", "VSS"])?;
    let names = ["VI", "VIN", "IN", "INPUT", "VO", "VOUT", "OUT", "OUTPUT", "GND", "VSS", "TAB", "NC"];
    // What else there is, such as a pin that turns it on, would matter.
    if pins.iter().any(|p| !names.contains(&&*plain(&p.name))) {
        return None;
    }
    let volts = volts_of_name(&about.value).or_else(|| volts_of_name(&about.name)).filter(|v| *v > 0.0)?;
    let loses = match () {
        () if about.all.contains("1117") => 1.1,
        () if has(&about.all, &["LOW DROP", "LOW-DROP", "LDO"]) => 0.3,
        () => 2.0,
    };
    let says = format!("a common regulator that makes {volts} V and needs {loses} V more");
    Some(made(&format!("regulator/{volts}/{loses}"), told(&[("in", &input), ("out", &output), ("gnd", &ground)]), says))
}

/// Parts that pass current from one pin to the other, but have letters that SPICE knows nothing of.
fn two_pins(about: &About, pins: &[&LibPin]) -> Option<StandIn> {
    let [a, b] = pins else { return None };
    let resistor = |ohms: f64, says: String| {
        device("R", "", told(&[("+", &a.number), ("-", &b.number)]), format!("r={ohms}"), says)
    };
    if about.is_called(&["FUSE", "POLYFUSE"]) {
        return Some(resistor(0.05, "a fuse that is whole, of 50 mΩ".to_owned()));
    }
    if has(&about.all, &["FERRITE BEAD", "FERRITEBEAD"]) {
        return Some(resistor(0.1, "a ferrite bead of 0.1 Ω, without what it does to noise".to_owned()));
    }
    if about.is_called(&["THERMISTOR", "NTC", "PTC"]) {
        let ohms = value::number(&about.value).filter(|v| *v > 0.0)?;
        return Some(resistor(ohms, format!("a resistor of {ohms} Ω, as it is at 25 °C")));
    }
    None
}

fn potentiometer(about: &About, pins: &[&LibPin]) -> Option<StandIn> {
    let [_, _, _] = pins else { return None };
    if !about.is_called(&["POT", "POTENTIOMETER", "TRIMMER", "TRIMPOT"]) && !about.reference.starts_with("RV") {
        return None;
    }
    let ohms = value::number(&about.value).filter(|v| *v > 0.0)?;
    let wiper = pins.iter().find(|p| matches!(&*plain(&p.name), "W" | "WIPER")).or(pins.iter().find(|p| p.number == "2"))?;
    let mut ends = pins.iter().filter(|p| p.number != wiper.number);
    let (a, b) = (ends.next()?, ends.next()?);
    let pins = told(&[("a", &a.number), ("wiper", &wiper.number), ("b", &b.number)]);
    Some(made(&format!("potentiometer/{ohms}"), pins, format!("{} set to the middle", about.value)))
}

/// A library that is made here, by its name behind [`MADE`].
pub(crate) fn library(name: &str) -> Option<String> {
    let words: Vec<&str> = name.split('/').collect();
    let called = name.replace([' ', '/', '.', '-'], "_");
    let (pins, body) = match words[..] {
        ["amplifier", kind] => {
            let known = amps::AMPLIFIERS.iter().find(|a| a.0 == kind).map(|a| a.1);
            let own: Amplifier = known.unwrap_or(amps::USUAL);
            let mut body = String::new();
            own.write("", ["plus", "minus", "out", "high", "low"], &mut body);
            ("plus minus out high low", body)
        }
        ["comparator", "open"] => {
            ("plus minus out high low", "B1 out low I=v(out,low)/40*(1-tanh(1e4*v(plus,minus)))\n".to_owned())
        }
        ["comparator", "driven"] => {
            let body = "B1 x 0 V=v(low)+v(high,low)*(0.5+0.5*tanh(1e4*v(plus,minus)))\nR1 x out 50\n";
            ("plus minus out high low", body.to_owned())
        }
        ["regulator", volts, loses] => {
            // It takes at its input what it gives, and 5 mA for itself.
            let body = format!(
                "B1 x gnd V=max(0,min({volts},v(in,gnd)-{loses}))\nV1 x y 0\nR1 y out 0.05\n\
                 B2 in gnd I=max(0,i(V1))+5m*tanh(v(in,gnd))\n"
            );
            ("in out gnd", body)
        }
        ["potentiometer", ohms] => {
            let half = ohms.parse::<f64>().ok()? / 2.0;
            ("a wiper b", format!("R1 a wiper {half}\nR2 wiper b {half}\n"))
        }
        _ => return None,
    };
    Some(format!(".subckt {called} {pins}\n{body}.ends\n"))
}
