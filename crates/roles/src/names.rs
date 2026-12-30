//! What the name or the description of a diode or a transistor says about it. All texts are in capitals.

pub fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

/// The voltage in a value: `5V1`, `BZX84C12`, `3.3V`.
pub fn zener_volts(text: &str) -> Option<f64> {
    /// The usual series, from 1N4728 on.
    const SERIES: [f64; 37] = [
        3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.2, 6.8, 7.5, 8.2, 9.1, 10.0, 11.0, 12.0, 13.0, 15.0,
        16.0, 18.0, 20.0, 22.0, 24.0, 27.0, 30.0, 33.0, 36.0, 39.0, 43.0, 47.0, 51.0, 56.0, 62.0,
        68.0, 75.0, 82.0, 91.0, 100.0,
    ];
    /// From 1N5221 on, also as MMSZ5221.
    const OTHER: [f64; 32] = [
        2.4, 2.5, 2.7, 2.8, 3.0, 3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.0, 6.2, 6.8, 7.5, 8.2, 8.7,
        9.1, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 19.0, 20.0, 22.0, 24.0,
    ];
    let coded = |start: &str, first: usize, list: &[f64]| {
        let at = text.find(start)? + start.len() - 2;
        let code: usize = text.get(at..at + 4)?.parse().ok()?;
        list.get(code.checked_sub(first)?).copied()
    };
    let by_code = coded("1N47", 4728, &SERIES)
        .or_else(|| coded("1N52", 5221, &OTHER))
        .or_else(|| coded("MMSZ52", 5221, &OTHER));
    // `BZT52B15`, `BZX84-C5V1`, `MMSZ15T1G`, `MM3Z4V7`.
    let by_name = || {
        let mut words = text.split_whitespace();
        words.find_map(|word| {
            let rest = match word.strip_prefix("BZ") {
                Some(rest) => rest.get(1..)?.split_once(['B', 'C'])?.1,
                None => ["MMSZ", "MM3Z", "MM5Z"].iter().find_map(|p| word.strip_prefix(p))?,
            };
            let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
            let whole = digits(rest);
            if !(1..=2).contains(&whole) {
                return None;
            }
            let part = rest[whole..].strip_prefix('V').map_or("", |part| &part[..digits(part)]);
            format!("{}.{part}", &rest[..whole]).trim_end_matches('.').parse::<f64>().ok()
        })
    };
    by_code
        .or_else(by_name)
        .or_else(|| {
            // `5V1`, `C5V1`, `12V`, `B12`.
            let bytes: Vec<char> = text.chars().collect();
            let digits =
                |from: usize| bytes[from..].iter().take_while(|c| c.is_ascii_digit()).count();
            (0..bytes.len()).filter(|&i| i == 0 || !bytes[i - 1].is_ascii_digit()).find_map(|i| {
                let whole = digits(i);
                let end = i + whole;
                if whole == 0 || whole > 3 || !matches!(bytes.get(end), Some('V' | '.')) {
                    return None;
                }
                let part = digits(end + 1);
                let text: String = bytes[i..end]
                    .iter()
                    .chain(['.'].iter())
                    .chain(bytes[end + 1..end + 1 + part].iter())
                    .collect();
                text.trim_end_matches('.').parse::<f64>().ok()
            })
        })
        .filter(|v| (1.8..=200.0).contains(v))
}

const SCHOTTKY: [&str; 17] = [
    "SCHOTTKY", "BAT", "MBR", "PMEG", "1N58", "STPS", "NSR", "SS1", "SS2", "SS3", "SS5", "SK3",
    "SK5", "RB5", "B58", "DB2", "SB1",
];
pub const ZENER: [&str; 11] =
    ["ZENER", "BZX", "BZT", "BZV", "MMSZ", "1N47", "1N52", "MM3Z", "MM5Z", "UDZ", "TZM"];

pub fn is_schottky(text: &str) -> bool {
    // `B540C`, `B0520W`.
    let is_b = text.split_whitespace().any(|w| {
        w.strip_prefix('B')
            .is_some_and(|r| r.chars().take(3).filter(char::is_ascii_digit).count() == 3)
    });
    is_b || has(text, &SCHOTTKY)
}

/// Whether a text tells how warm a white is, as `3000K`.
fn has_warmth(text: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric()).filter_map(|w| w.strip_suffix('K')).any(|w| {
        let digits = w.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        digits.len() == 4 && digits.parse().is_ok_and(|n: u32| (1800..=7500).contains(&n))
    })
}

/// The voltage at 10 mA of a light of this colour, and whether the colour is known.
pub fn light(text: &str) -> (f64, bool) {
    let by = |words: &[&str]| {
        text.split(|c: char| !c.is_ascii_alphabetic()).any(|w| words.contains(&w))
            || words.iter().any(|w| w.len() > 3 && text.contains(w))
    };
    if by(&["INFRARED", "IR"]) {
        (1.3, true)
    } else if by(&["BLUE", "WHITE", "BLU", "WHT", "CW", "WW", "NW"]) || has_warmth(text) {
        (3.0, true)
    } else if by(&["GREEN", "GRN"]) {
        (2.4, true)
    } else if by(&["YELLOW", "ORANGE", "AMBER", "YEL"]) {
        (2.0, true)
    } else {
        (1.9, by(&["RED"]))
    }
}

pub const P_FIELD: [&str; 27] = [
    "P-CH", "P CH", "PMOS", "P-MOS", "PCH", "AO3401", "AO3407", "AO3413", "AO3415", "AO3423",
    "SI2301", "SI2305", "SI2307", "SI2323", "SI4435", "DMG2305", "DMP", "IRLML64", "IRLML93",
    "IRLML52", "BSS84", "FDN340", "FDN338", "IRF9", "IRF49", "IRF53", "TP0610",
];

pub const PNP: [&str; 29] = [
    "PNP", "BC556", "BC557", "BC558", "BC559", "BC807", "BC856", "BC857", "BC858", "BC859",
    "BC860", "BC327", "BC328", "BC307", "2N3906", "2N2907", "3906", "2907", "S8550", "MPSA92",
    "A92", "TIP32", "TIP42", "BD136", "BD138", "BD140", "S9012", "S9015", "2SA",
];

pub const N_FIELD: [&str; 22] = [
    "MOSFET", "NMOS", "N-MOS", "N-CH", "N CH", "NCH", "AO34", "AOD", "SI23", "2N700", "BSS138",
    "BSS123", "BS170", "DMN", "DMG", "IRLML", "IRLZ", "IRF", "FDN", "NTR", "CJ2302", "SQJ",
];

pub const NPN: [&str; 24] = [
    "NPN", "MMBT", "BC54", "BC81", "BC84", "BC33", "2N39", "2N22", "S8050", "SS8050", "S9013",
    "S9014", "TIP31", "TIP41", "BD13", "2SC", "MPSA42", "MPSA43", "MPSA18",
    "BC10", "BC18", "BC23", "2N3055", "2N5551",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_zeners() {
        for (text, want) in [
            ("BZX84-C5V1", 5.1),
            ("1N4733A", 5.1),
            ("MMSZ5246BS-7-F", 16.0),
            ("1N5231", 5.1),
            ("ZENER 12V", 12.0),
            ("BZT52C3V3", 3.3),
            ("ZENER 3.6V", 3.6),
            ("BZT52B15SV-T", 15.0),
            ("BZX84C12", 12.0),
            ("MMSZ15T1G SOD-123 2.4V TO 56V", 15.0),
            ("MM3Z4V7", 4.7),
        ] {
            assert_eq!(zener_volts(text), Some(want), "{text}");
        }
    }

    #[test]
    fn tells_diodes_apart() {
        assert!(is_schottky("B5817W_C7420328") && is_schottky("SS34") && is_schottky("BAT54C"));
        assert!(!is_schottky("1N4148") && !is_schottky("BAS16J_135"));
    }

    #[test]
    fn knows_colours() {
        for (text, volts, is_known) in [
            ("CW5000K", 3.0, true),
            ("LED 2700K", 3.0, true),
            ("GREEN", 2.4, true),
            ("LED_0603_1608METRIC", 1.9, false),
            ("RED", 1.9, true),
        ] {
            assert_eq!(light(text), (volts, is_known), "{text}");
        }
    }
}
