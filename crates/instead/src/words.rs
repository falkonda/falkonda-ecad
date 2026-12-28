//! What a description of a part says: its function, and its figures.

/// What a part does, by the words for it. Two parts must agree on all of them. A word stands alone:
/// a space on each side.
const JOBS: &[(&str, &[&str])] = &[
    ("N channel", &[" n channel ", " nmos ", " nmosfet "]),
    ("P channel", &[" p channel ", " pmos ", " pmosfet "]),
    ("MOSFET", &[" mosfet ", " nmos ", " pmos ", " hexfet "]),
    ("JFET", &[" jfet "]),
    ("depletion", &[" depletion "]),
    ("IGBT", &[" igbt "]),
    ("GaN", &[" gan "]),
    ("NPN", &[" npn "]),
    ("PNP", &[" pnp "]),
    ("Darlington", &[" darlington "]),
    ("resistors inside", &[" brt ", " prebiased ", " pre biased ", " digital transistor", " resistor transistor", " bias resistor"]),
    ("Zener", &[" zener "]),
    ("Schottky", &[" schottky "]),
    ("protection", &[" tvs ", " transient voltage ", " esd "]),
    ("both ways", &[" bidirectional "]),
    ("LED", &[" led ", " leds "]),
    ("bridge", &[" bridge "]),
    ("rectifier", &[" rectifier "]),
    ("switching diode", &[" switching diode ", " signal diode "]),
    ("varicap", &[" varicap ", " varactor "]),
    ("thyristor", &[" triac ", " scr ", " thyristor ", " diac "]),
    ("operational amplifier", &[" opamp ", " op amp ", " opamps ", " op amps ", " operational amplifier ", " operational amplifiers "]),
    ("comparator", &[" comparator ", " comparators "]),
    ("instrumentation", &[" instrumentation "]),
    ("current sensing", &[" current sense ", " current sensor ", " current shunt ", " current monitor "]),
    ("audio", &[" audio "]),
    ("linear regulator", &[" ldo ", " linear regulator ", " linear voltage regulator ", " low dropout ", " dropout "]),
    ("step down", &[" buck ", " step down "]),
    ("step up", &[" boost ", " step up "]),
    ("charge pump", &[" charge pump ", " switched capacitor "]),
    ("isolated", &[" isolated ", " isolator ", " isolation "]),
    ("adjustable", &[" adjustable ", " adj ", " shunt regulator "]),
    ("negative", &[" negative "]),
    ("reference", &[" voltage reference ", " voltage references "]),
    ("shunt", &[" shunt "]),
    ("CAN", &[" can "]),
    ("LIN", &[" lin "]),
    ("RS-485", &[" rs 485 ", " rs485 "]),
    ("RS-232", &[" rs 232 ", " rs232 "]),
    ("USB", &[" usb "]),
    ("Ethernet", &[" ethernet "]),
    ("flash", &[" flash "]),
    ("EEPROM", &[" eeprom "]),
    ("FRAM", &[" fram "]),
    ("SRAM", &[" sram "]),
    ("SPI", &[" spi "]),
    ("I2C", &[" i2c ", " i²c "]),
    ("gate driver", &[" gate driver ", " gate drivers ", " mosfet driver ", " igbt driver "]),
    ("high side", &[" high side "]),
    ("low side", &[" low side "]),
    ("optocoupler", &[" optocoupler ", " optocouplers ", " phototransistor "]),
    ("ADC", &[" adc ", " analog to digital "]),
    ("DAC", &[" dac ", " digital to analog "]),
    ("multiplexer", &[" multiplexer ", " mux ", " demultiplexer "]),
    ("switch", &[" switch ", " switches ", " load switch "]),
    ("temperature", &[" temperature sensor ", " thermometer "]),
    ("humidity", &[" humidity "]),
    ("pressure", &[" pressure "]),
    ("motion", &[" accelerometer ", " gyroscope ", " gyro ", " imu "]),
    ("magnetic field", &[" hall ", " magnetometer "]),
    ("clock", &[" rtc ", " real time clock "]),
    ("oscillator", &[" oscillator ", " crystal "]),
    ("timer", &[" timer ", " timers ", " 555 "]),
    ("watchdog", &[" watchdog "]),
    ("supervisor", &[" supervisor ", " reset ", " voltage detector "]),
    ("push pull", &[" push pull "]),
    ("open drain", &[" open drain "]),
    ("active low", &[" active low "]),
    ("active high", &[" active high "]),
    ("charger", &[" charger "]),
    ("motor", &[" motor ", " stepper "]),
    ("filter", &[" filter "]),
    ("processor", &[" mcu ", " microcontroller ", " microcontrollers ", " arm ", " avr "]),
];

/// Words alone, in small letters, with a space at both ends.
pub fn plain(text: &str) -> String {
    let mut out = String::from(" ");
    for c in text.chars().flat_map(char::to_lowercase) {
        match c.is_alphanumeric() || c == '²' {
            true => out.push(c),
            false if !out.ends_with(' ') => out.push(' '),
            false => {}
        }
    }
    if !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

/// The jobs that these words name.
pub fn jobs(text: &str) -> Vec<&'static str> {
    let text = plain(text);
    let named = JOBS.iter().filter(|(_, words)| words.iter().any(|w| text.contains(w)));
    named.map(|(job, _)| *job).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit {
    Volt,
    Amp,
    Watt,
    Hertz,
    Ohm,
    /// How much a memory holds, in bits.
    Bits,
    /// Bits in a second.
    Speed,
}

impl Unit {
    pub fn sign(self) -> &'static str {
        match self {
            Unit::Volt => "V",
            Unit::Amp => "A",
            Unit::Watt => "W",
            Unit::Hertz => "Hz",
            Unit::Ohm => "Ω",
            Unit::Bits => "bit",
            Unit::Speed => "bit/s",
        }
    }
}

/// `0.115A Id`, `2.7-3.6V`.
#[derive(Clone, PartialEq, Debug)]
pub struct Figure {
    pub unit: Unit,
    pub least: Option<f64>,
    pub most: f64,
    /// Words beside it: `id`, `vds`, `output`. In small letters.
    pub of: String,
}

/// The longest first, as `MHz` ends like `Hz`.
const UNITS: &[(&str, Unit, f64)] = &[
    ("Mbit/s", Unit::Speed, 1e6),
    ("kbit/s", Unit::Speed, 1e3),
    ("Mbps", Unit::Speed, 1e6),
    ("kbps", Unit::Speed, 1e3),
    ("Gbps", Unit::Speed, 1e9),
    ("Gbit", Unit::Bits, 1_073_741_824.0),
    ("Mbit", Unit::Bits, 1_048_576.0),
    ("Kbit", Unit::Bits, 1024.0),
    ("kbit", Unit::Bits, 1024.0),
    ("MiB", Unit::Bits, 8_388_608.0),
    ("MB", Unit::Bits, 8_388_608.0),
    ("KiB", Unit::Bits, 8192.0),
    ("KB", Unit::Bits, 8192.0),
    ("kB", Unit::Bits, 8192.0),
    ("Gb", Unit::Bits, 1_073_741_824.0),
    ("Mb", Unit::Bits, 1_048_576.0),
    ("Kb", Unit::Bits, 1024.0),
    ("Bits", Unit::Bits, 1.0),
    ("GHz", Unit::Hertz, 1e9),
    ("MHz", Unit::Hertz, 1e6),
    ("kHz", Unit::Hertz, 1e3),
    ("mOhm", Unit::Ohm, 1e-3),
    ("mohm", Unit::Ohm, 1e-3),
    ("mΩ", Unit::Ohm, 1e-3),
    ("Ohm", Unit::Ohm, 1.0),
    ("ohm", Unit::Ohm, 1.0),
    ("Ω", Unit::Ohm, 1.0),
    ("kV", Unit::Volt, 1e3),
    ("mV", Unit::Volt, 1e-3),
    ("V", Unit::Volt, 1.0),
    ("µA", Unit::Amp, 1e-6),
    ("uA", Unit::Amp, 1e-6),
    ("mA", Unit::Amp, 1e-3),
    ("A", Unit::Amp, 1.0),
    ("mW", Unit::Watt, 1e-3),
    ("kW", Unit::Watt, 1e3),
    ("W", Unit::Watt, 1.0),
];

/// All figures with a unit in a description.
pub fn figures(text: &str) -> Vec<Figure> {
    let chars: Vec<char> = text.chars().collect();
    let is_number = |i: usize| chars.get(i).is_some_and(|c| c.is_ascii_digit() || *c == '.');
    let mut all = Vec::new();
    let (mut i, mut before) = (0, None::<(f64, usize)>);
    while i < chars.len() {
        // `SOIC8`, `74HC4` and `2N7002` are names.
        let is_name = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '.');
        if !chars[i].is_ascii_digit() || is_name {
            i += 1;
            continue;
        }
        let from = i;
        while is_number(i) {
            i += 1;
        }
        let number: String = chars[from..i].iter().collect();
        let Ok(number) = number.trim_end_matches('.').parse::<f64>() else { continue };
        let mut at = i;
        while chars.get(at) == Some(&' ') {
            at += 1;
        }
        let rest: String = chars[at..].iter().take(8).collect();
        let is_end = |sign: &str| !rest[sign.len()..].starts_with(|c: char| c.is_alphanumeric());
        let unit = UNITS.iter().find(|(sign, ..)| rest.starts_with(sign) && is_end(sign));
        // The first of `2.7-3.6V`, `4.5V to 6.5V` or `-50 ... +150`.
        let earlier = before.take().filter(|(_, end)| {
            let gap: String = chars[*end..from].iter().collect();
            matches!(gap.trim().trim_end_matches('+'), "-" | "–" | "to" | "..." | "~" | "V to" | "V-" | "V -")
        });
        let Some((sign, unit, factor)) = unit else {
            before = Some((number, i));
            continue;
        };
        let end = at + sign.chars().count();
        let after: String = chars[end..].iter().take_while(|c| !matches!(c, ',' | ';' | '(')).collect();
        let lead: String = chars[..from].iter().rev().take_while(|c| !matches!(c, ',' | ';')).collect();
        let lead: String = lead.chars().rev().collect();
        let few = |text: &str, last: bool| {
            let words: Vec<String> = plain(text).split_whitespace().map(str::to_owned).collect();
            let skip = if last { words.len().saturating_sub(2) } else { 0 };
            words.into_iter().skip(skip).take(3).collect::<Vec<_>>().join(" ")
        };
        let of = format!(" {} | {} ", few(&lead, true), few(&after, false));
        let least = earlier.map(|e| e.0 * factor);
        if let Some(least) = least
            && all.last().is_some_and(|f: &Figure| f.unit == *unit && f.most == least && f.least.is_none())
        {
            all.pop();
        }
        all.push(Figure { unit: *unit, least, most: number * factor, of });
        (i, before) = (end, Some((number, end - usize::from(*sign == "V"))));
    }
    all
}

/// A number as people write it: `115 mA`.
pub fn written(value: f64, unit: Unit) -> String {
    let steps: &[(f64, &str)] = match unit {
        Unit::Bits => &[(1_073_741_824.0, "G"), (1_048_576.0, "M"), (1024.0, "K"), (1.0, "")],
        _ => &[(1e9, "G"), (1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n"), (1e-12, "p")],
    };
    let step = steps.iter().find(|s| value.abs() >= s.0 * 0.9999).or(steps.last()).copied().unwrap_or((1.0, ""));
    let n = value / step.0;
    let digits = (2 - n.abs().max(1e-9).log10().floor() as i32).clamp(0, 3) as usize;
    let text = format!("{n:.digits$}");
    let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
    format!("{text} {}{}", step.1, unit.sign())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_are_read() {
        let of = |text: &str| -> Vec<String> {
            let one = |f: &Figure| {
                let least = f.least.map_or(String::new(), |l| format!("{} to ", written(l, f.unit)));
                format!("{least}{}", written(f.most, f.unit))
            };
            figures(text).iter().map(one).collect()
        };
        assert_eq!(of("0.115A Id, 60V Vds, N-Channel MOSFET, SOT-23"), ["115 mA", "60 V"]);
        assert_eq!(of("-3.7A Id, -20V Vds, 65mOhm Rds"), ["3.7 A", "20 V", "65 mΩ"]);
        assert_eq!(of("32Mbit / 4MiB Serial Flash Memory, 2.7-3.6V, SOIC-8"), ["32 Mbit", "32 Mbit", "2.7 V to 3.6 V"]);
        assert_eq!(of("600mA, 3.8V-6V input voltage range, 3.3V fixed"), ["600 mA", "3.8 V to 6 V", "3.3 V"]);
        assert_eq!(of("4.5V to 6.5V VDD, 5 kHz"), ["4.5 V to 6.5 V", "5 kHz"]);
        assert!(figures("0.115A Id, 60V Vds")[0].of.contains(" id "));
        assert!(figures("SOT-23-5, 74HC595, 8-bit").is_empty());
    }

    #[test]
    fn functions_are_told_apart() {
        assert_eq!(jobs("N-Channel MOSFET"), ["N channel", "MOSFET"]);
        assert_eq!(jobs("linear regulator ldo fixed positive"), ["linear regulator"]);
        assert!(jobs("You can scan").contains(&"CAN"), "a word is a word");
        assert!(jobs("scanner").is_empty());
    }
}
