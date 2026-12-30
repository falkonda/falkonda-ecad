//! Which plugs there are: what goes into what, what a cable for them is made of, and how much one of their pins
//! carries. The numbers are the usual ones for the thickest wire that fits. They are there to find a cable that is
//! clearly too thin, and don't replace the maker's data sheet. The names of the housings are those one orders.

use crate::member::Part;

/// Which half of a pair a plug is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Half {
    Pins,
    Holes,
    /// It takes a cable, or nothing tells.
    Either,
}

/// Plugs that belong together.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Family {
    /// What people call it.
    pub name: &'static str,
    /// How much one pin carries, in amperes.
    pub amps: f64,
    /// The copper of the wires that fit, in square millimetres.
    pub wires: [f64; 2],
    /// The housing at the end of a cable and the contact in it, with `#` for the number of pins and `##` for two digits.
    pub cable: Option<(&'static str, &'static str)>,
    /// It goes in one way only.
    pub is_keyed: bool,
    /// The two halves sit in each other, board to board.
    pub stacks: bool,
}

const fn wired(name: &'static str, amps: f64, wires: [f64; 2], housing: &'static str, contact: &'static str) -> Family {
    Family { name, amps, wires, cable: Some((housing, contact)), is_keyed: true, stacks: false }
}

/// Words in the name of a footprint or symbol, in capitals, and what they mean. The first that fits counts.
const FAMILIES: [(&[&str], Family); 15] = [
    (&["JST_PH", "B-PH-"], wired("JST PH", 2.0, [0.05, 0.22], "PHR-#", "SPH-002T-P0.5S")),
    (&["JST_XH", "B-XH-"], wired("JST XH", 3.0, [0.05, 0.35], "XHP-#", "SXH-001T-P0.6")),
    (&["JST_SH", "B-SRSS"], wired("JST SH", 1.0, [0.03, 0.08], "SHR-##V-S-B", "SSH-003T-P0.2-H")),
    (&["JST_GH", "B-GHS"], wired("JST GH", 1.0, [0.05, 0.14], "GHR-##V-S", "SSHL-002T-P0.2")),
    (&["JST_ZH", "B-ZR"], wired("JST ZH", 1.0, [0.05, 0.14], "ZHR-#", "SZH-002T-P0.5")),
    (&["JST_VH", "P-VH"], wired("JST VH", 7.0, [0.33, 0.83], "VHR-#N", "SVH-21T-P1.1")),
    (&["PICOBLADE"], wired("Molex PicoBlade", 1.0, [0.03, 0.14], "51021-##00", "50079-8000")),
    (&["MICRO-FIT", "MICROFIT"], Family { cable: None, ..wired("Molex Micro-Fit", 5.0, [0.05, 0.5], "", "") }),
    (&["MINI-FIT", "MINIFIT"], Family { cable: None, ..wired("Molex Mini-Fit", 9.0, [0.2, 1.3], "", "") }),
    (&["IDC-HEADER", "IDC_HEADER"], Family { cable: None, ..wired("ribbon cable 2.54 mm", 1.0, [0.08, 0.09], "", "") }),
    (&["TERMINALBLOCK", "TERMINAL_BLOCK", "SCREW_TERMINAL"], Family { cable: None, is_keyed: false, ..wired("screw terminal", 8.0, [0.14, 1.5], "", "") }),
    (&["PINHEADER", "PIN_HEADER", "PINSOCKET", "PIN_SOCKET", "SOCKET_STRIP", "HDR-TH", "HDR-SMD"], Family {
        name: "pin header",
        amps: 2.0,
        wires: [0.05, 0.35],
        cable: None,
        is_keyed: false,
        stacks: true,
    }),
    (&["HIROSE_DF40", "HIROSE_DF12", "HIROSE_BM", "SAMTEC_", "MOLEX_SLIMSTACK", "AXK5F", "AXK6F", "PANASONIC_AXE", "FX18", "FX10"], Family {
        name: "board-to-board plug",
        amps: 0.3,
        wires: [0.0, 0.0],
        cable: None,
        is_keyed: true,
        stacks: true,
    }),
    (&["FFC", "FPC"], Family { cable: None, ..wired("flat flexible cable", 0.4, [0.02, 0.05], "", "") }),
    (&["USB_", "USB-", "USB4"], Family { cable: None, ..wired("USB", 3.0, [0.03, 0.35], "", "") }),
];

fn names(part: &Part) -> [String; 2] {
    [part.footprint.to_uppercase(), part.symbol.to_uppercase()]
}

pub fn family(part: &Part) -> Option<Family> {
    let names = names(part);
    let fits = |words: &[&str]| names.iter().any(|n| words.iter().any(|w| n.contains(w)));
    FAMILIES.iter().find(|(words, _)| fits(words)).map(|f| f.1)
}

/// Millimetres between two pins, by the name of the footprint.
pub fn pitch(part: &Part) -> Option<f64> {
    let name = part.footprint.to_uppercase();
    name.match_indices("_P").find_map(|(at, _)| {
        let digits: String = name[at + 2..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        name[at + 2 + digits.len()..].starts_with("MM").then(|| digits.parse().ok()).flatten()
    })
}

pub fn half(part: &Part) -> Half {
    let [footprint, symbol] = names(part);
    let is = |words: &[&str]| words.iter().any(|w| footprint.contains(w) || symbol.contains(w));
    if is(&["PINHEADER", "PIN_HEADER", "_PIN", "_MALE", "DF40C-", "AXK6F", "_PLUG"]) && !footprint.contains("SOCKET") {
        // `DF40C-100DS` is the half with holes, `DF40C-100DP` the one with pins.
        return if footprint.contains("DS-") { Half::Holes } else { Half::Pins };
    }
    // EasyEDA: `HDR-TH_4P-P2.54-V-F`.
    if footprint.contains("HDR-") && footprint.ends_with("-M") {
        return Half::Pins;
    }
    if is(&["SOCKET", "_FEMALE", "RECEPTACLE"]) || footprint.contains("HDR-") && footprint.ends_with("-F") {
        return Half::Holes;
    }
    Half::Either
}

impl Family {
    /// What to order for one end of a cable with so many pins: housing and contact.
    pub fn parts(&self, pins: usize) -> Option<[String; 2]> {
        let (housing, contact) = self.cable?;
        let housing = housing.replace("##", &format!("{pins:02}")).replace('#', &pins.to_string());
        Some([housing, contact.to_owned()])
    }
}

/// Copper in square millimetres, the usual name of such a wire in America, and how much it carries in a bundle inside
/// a case, in amperes, on the safe side.
pub const WIRES: [(f64, &str, f64); 9] = [
    (0.08, "AWG 28", 0.8),
    (0.14, "AWG 26", 1.3),
    (0.22, "AWG 24", 2.1),
    (0.34, "AWG 22", 3.5),
    (0.5, "AWG 20", 5.0),
    (0.75, "AWG 18", 7.5),
    (1.0, "AWG 17", 10.0),
    (1.5, "AWG 16", 14.0),
    (2.5, "AWG 14", 20.0),
];

/// Ohms of a metre of copper with one square millimetre, warm as it gets inside a case (50 °C).
const COPPER: f64 = 0.0196;

/// The ohms of one wire.
pub fn ohms(length_mm: f64, mm2: f64) -> f64 {
    COPPER * length_mm / 1000.0 / mm2
}

/// How much a wire carries, by the next thinner one of the list.
pub fn carries(mm2: f64) -> f64 {
    let below = WIRES.iter().rev().find(|w| w.0 <= mm2 * 1.01);
    below.map_or(WIRES[0].2 * mm2 / WIRES[0].0, |w| w.2)
}

/// `0.22 mm² (AWG 24)`.
pub fn wire_name(mm2: f64) -> String {
    let near = WIRES.iter().find(|w| (w.0 - mm2).abs() < 0.08 * w.0);
    match near {
        Some(w) => format!("{mm2} mm² ({})", w.1),
        None => format!("{mm2} mm²"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::member::Sort;

    fn part(footprint: &str, symbol: &str) -> Part {
        Part {
            reference: "J1".into(),
            value: String::new(),
            footprint: footprint.into(),
            symbol: symbol.into(),
            sort: Sort::Plug,
            pins: Vec::new(),
            stands: None,
        }
    }

    #[test]
    fn knows_plugs() {
        let ph = part("Connector_JST:JST_PH_B4B-PH-K_1x04_P2.00mm_Vertical", "Connector_Generic:Conn_01x04");
        assert_eq!(family(&ph).unwrap().parts(4).unwrap()[0], "PHR-4");
        assert_eq!(pitch(&ph), Some(2.0));
        let sh = part("Connector_JST:JST_SH_SM04B-SRSS-TB_1x04-1MP_P1.00mm_Horizontal", "");
        assert_eq!(family(&sh).unwrap().parts(4).unwrap()[0], "SHR-04V-S-B");
        let header = part("Connector_PinHeader_2.54mm:PinHeader_2x05_P2.54mm_Vertical", "Connector_Generic:Conn_02x05_Odd_Even");
        let socket = part("Connector_PinSocket_2.54mm:PinSocket_2x05_P2.54mm_Vertical", "Connector_Generic:Conn_02x05_Odd_Even");
        assert_eq!((half(&header), half(&socket), half(&ph)), (Half::Pins, Half::Holes, Half::Either));
        assert_eq!(half(&part("a:DF40C-100DS-0.4V", "")), Half::Holes);
        assert_eq!(half(&part("a:DF40C-100DP-0.4V", "")), Half::Pins);
        assert!(family(&part("Own:thing", "")).is_none());
        assert_eq!(wire_name(0.22), "0.22 mm² (AWG 24)");
        assert!((carries(0.25) - 2.1).abs() < 1e-9);
    }
}
