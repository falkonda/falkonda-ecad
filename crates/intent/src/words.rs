//! Takes the names of nets and pins apart.

use ecad_sexpr::markup::{level, unescape};

/// The words of a name, in capitals. `HDMI1_D0_N` has `HDMI1`, `HDMI`, `D0`, `D` and `N`.
#[derive(Clone, Default, Debug)]
pub struct Words {
    all: Vec<String>,
    /// The name as it is, but in capitals and without marks such as `~{}`.
    pub whole: String,
}

impl Words {
    /// Of a net. The sheets it is on are left out, and names that KiCad made up say nothing.
    pub fn of_net(name: &str) -> Words {
        let name = unescape(name);
        if ["Net-(", "unconnected-(", "/Net-("].iter().any(|p| name.starts_with(p)) {
            return Words::default();
        }
        // A slash can be part of a name, such as `SDI/out0`, but that is escaped in the file.
        Words::of(name.rsplit('/').next().unwrap_or(""))
    }

    pub fn of(name: &str) -> Words {
        let whole: String = level(name).replace(['{', '}', '~', '\\', '^'], "").to_uppercase();
        let mut all: Vec<String> = Vec::new();
        let mut add = |w: &str| {
            if !w.is_empty() && !all.iter().any(|a| a == w) {
                all.push(w.to_owned());
            }
        };
        for word in whole.split(|c: char| !c.is_ascii_alphanumeric()) {
            add(word);
            for part in word.split(|c: char| c.is_ascii_digit()) {
                add(part);
            }
        }
        Words { all, whole }
    }

    /// The same name without some of its words.
    pub fn without(&self, is_out: impl Fn(&str) -> bool) -> Words {
        let left = self.whole.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !is_out(w));
        Words::of(&left.collect::<Vec<_>>().join("_"))
    }

    pub fn is_empty(&self) -> bool {
        self.whole.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.all.iter().map(String::as_str)
    }

    pub fn any(&self, words: &[&str]) -> bool {
        self.iter().any(|w| words.contains(&w))
    }

    /// Whether a word stands anywhere in the name, also inside another. For words that are long
    /// enough to mean only one thing.
    pub fn mentions(&self, words: &[&str]) -> bool {
        words.iter().any(|w| self.whole.contains(w))
    }

    /// `DDR4`, `LPDDR` and the like, but not `ADDR`.
    pub fn is_ddr(&self) -> bool {
        self.iter().any(|w| w.starts_with("DDR") || w.contains("PDDR") || w.contains("SDDR"))
    }

    /// A clock, but not a signal about one, such as `CLKREQ` or `CLK_EN`.
    pub fn is_clock(&self) -> bool {
        const WORDS: [&str; 12] = [
            "CK", "CKP", "CKN", "TXC", "RXC", "CLOCK", "MCK", "CLKP", "CLKN", "CLKIN", "CLKOUT",
            "CLKREF",
        ];
        const ABOUT: [&str; 9] = ["EN", "OE", "REQ", "SEL", "DIR", "DET", "RST", "RSTN", "LOL"];
        !self.any(&ABOUT)
            && self.iter().any(|w| WORDS.contains(&w) || w.ends_with("CLK") || w == "CLKS")
    }
}

/// Whether a net is a clock by its name, also one of a slow bus.
pub fn is_clock(name: &str) -> bool {
    let words = Words::of_net(name);
    words.is_clock() || words.any(&["SCK", "BCK", "SCKL"])
}

/// The name without what tells the two lines of a pair apart, the partner's name, and whether it
/// is the positive line. Knows more spellings than KiCad does.
pub fn pair_name(name: &str) -> Option<(String, String, bool)> {
    let end = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_' || c == '}').len();
    let (head, tail) = name.split_at(end);
    let swap = |from: &str, to: &str, positive: bool| {
        let base = head.strip_suffix(from)?;
        Some((base.to_owned(), format!("{base}{to}{tail}"), positive))
    };
    // `USB_DP` and `USB_DM`, but not `DP` of a display's decimal point: the partner has to exist.
    let known = [
        ("DP", "DM", true),
        ("DM", "DP", false),
        ("CANH", "CANL", true),
        ("CANL", "CANH", false),
        ("CAN_H", "CAN_L", true),
        ("CAN_L", "CAN_H", false),
        ("_P", "_M", true),
        ("_M", "_P", false),
    ];
    known.iter().find_map(|(from, to, positive)| swap(from, to, *positive))
}

/// Whether the first of the two lines of a pair is the positive one, whatever they are called.
pub fn is_first_positive(a: &str, b: &str) -> bool {
    let score = |name: &str| {
        let name = name.to_uppercase();
        let words = name.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '-'));
        words.map(|w| match w.trim_end_matches(|c: char| c.is_ascii_digit()) {
            "P" | "DP" | "POS" | "+" => 1,
            "M" | "N" | "DM" | "DN" | "NEG" | "MINUS" | "-" => -1,
            w if w.ends_with('+') => 1,
            w if w.ends_with('-') => -1,
            _ => 0,
        }).sum::<i32>()
    };
    // Nobody knows, but both lines have to see it the same way.
    (score(a), b) > (score(b), a)
}

/// The voltage that a supply's name tells: `+3V3`, `1.8V`, `P0V85`, `-12V`, `VCC_5V0`. That of USB for
/// `VBUS`, though motors have such a supply too: see [`says_volts`].
pub fn volts(name: &str) -> Option<f64> {
    says_volts(name).or_else(|| {
        let name = unescape(&level(name)).to_uppercase();
        let name = name.rsplit('/').next()?;
        (name.contains("VBUS") || name == "+5F").then_some(5.0)
    })
}

/// The same, only if there is a number in the name.
pub fn says_volts(name: &str) -> Option<f64> {
    let name = unescape(&level(name));
    let name = name.rsplit('/').next()?.to_uppercase();
    let mut words = name
        .split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '+' | '-' | '.' | ',' | '#'));
    words.find_map(voltage)
}

fn voltage(word: &str) -> Option<f64> {
    let (word, sign) = match word.strip_prefix('-') {
        Some(w) => (w, -1.0),
        None => (word, if word.starts_with('M') { -1.0 } else { 1.0 }),
    };
    let word = word.trim_start_matches(['+', 'P', 'M', 'V']);
    let word = word.replace(',', ".");
    let (whole, rest) = word.split_once('V')?;
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let is_number =
        |s: &str| s.starts_with(|c: char| c.is_ascii_digit()) && s.parse::<f64>().is_ok();
    if !is_number(whole) {
        return None;
    }
    let after = &rest[..rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len()];
    let value = if digits(after) && digits(whole) {
        format!("{whole}.{after}").parse().ok()?
    } else {
        whole.parse::<f64>().ok()?
    };
    (value <= 1000.0).then_some(value * sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_names_apart() {
        let w = Words::of_net("/CM5/HDMI1_D0_N");
        assert_eq!(w.iter().collect::<Vec<_>>(), ["HDMI1", "HDMI", "D0", "D", "N"]);
        assert!(Words::of_net("Net-(U1-DP)").is_empty());
        for clock in ["SD_CLK", "RP_proj_clk", "/I2S.BCLK", "REFCLK+", "DDR4-PS.CK_P", "CLK16"] {
            assert!(Words::of_net(clock).is_clock(), "{clock}");
        }
        for other in ["~{CLKREQ}", "CLK_EN", "nCLKREQ", "CLKMOD0", "SCL", "BLOCK"] {
            assert!(!Words::of_net(other).is_clock(), "{other}");
        }
    }

    #[test]
    fn finds_partners() {
        let other = |n: &str| pair_name(n).map(|p| p.1);
        assert_eq!(other("USB_DP").as_deref(), Some("USB_DM"));
        assert_eq!(other("USB_DM2").as_deref(), Some("USB_DP2"));
        assert_eq!(other("/x/CAN_H").as_deref(), Some("/x/CAN_L"));
        assert_eq!(other("WLAN_TX_M").as_deref(), Some("WLAN_TX_P"));
        assert_eq!(other("LED"), None);
    }

    #[test]
    fn tells_which_line_is_positive() {
        for (a, b) in [("CSI0_A1_LN1_P", "CSI0_B1_LN1_M"), ("CLK_P_TP", "CLK_M_TP"), ("VFB_S4", "VFB_NEG_S4"), ("D+_R", "D-_R"), ("W", "X")] {
            assert!(is_first_positive(a, b) && !is_first_positive(b, a), "{a} {b}");
        }
    }

    #[test]
    fn reads_voltages() {
        for (name, v) in [
            ("+3V3", 3.3),
            ("+1.8V", 1.8),
            ("P0V85", 0.85),
            ("-12V", -12.0),
            ("/x/VCC_5V0", 5.0),
            ("3V3_M2", 3.3),
            ("USB_VBUS", 5.0),
            ("M12V_VME", -12.0),
            ("+3,3V_OUT", 3.3),
            ("P12V", 12.0),
            ("+5VBAT", 5.0),
            ("MGT_1V2", 1.2),
        ] {
            assert_eq!(volts(name), Some(v), "{name}");
        }
        for name in ["VCC", "+BATT", "GND", "VOUT1", "V3", "2VREG_X"] {
            let v = volts(name);
            assert!(v.is_none() || name == "2VREG_X", "{name}: {v:?}");
        }
    }
}
