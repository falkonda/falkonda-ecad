//! The pins of the RP2040 and of the boards with it, as symbols and footprints call them.

use crate::Leg;

/// Behind its 30 pins, the one that chooses the flash. While it is low at the start, the chip waits for a new
/// program over its cable.
const CHOICE: usize = 31;

/// By what a part is called, in capitals: `RP2040`, `RASPBERRYPI_PICO`, `PICO`. Not the Pico 2, which has another
/// chip, and not a plug of the kind PicoBlade.
pub fn is_pico(names: &str) -> bool {
    let of_word = |w: &str| {
        let is_board = || {
            let parts: Vec<&str> = w.split(|c: char| !c.is_ascii_alphanumeric()).collect();
            let is_maker = |p: &&str| p.starts_with("RASPBERRY") || *p == "RPI" || *p == "PI";
            let at = parts.iter().position(|p| *p == "PICO" || *p == "RASPBERRYPIPICO");
            at.is_some_and(|k| {
                let is_other = parts[k + 1..].iter().any(|p| p.starts_with('2'));
                !is_other && (parts[k] != "PICO" || parts.len() == 1 || parts[..k].iter().any(is_maker) || parts.get(k + 1).is_some_and(|p| matches!(*p, "W" | "H" | "WH")))
            })
        };
        w.contains("RP2040") || is_board()
    };
    names.split_whitespace().any(of_word)
}

/// By the name of a pin, in capitals: `GPIO4`, `GPIO26_ADC0`, `GP4`, `QSPI_SS`, `RUN`.
pub fn pin_of(name: &str) -> Option<Leg> {
    let words = || name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    let pin = |w: &str| {
        let number = w.strip_prefix("GPIO").or_else(|| w.strip_prefix("GP")).or_else(|| w.strip_prefix("IO"))?;
        number.parse().ok().filter(|n| *n < 30).map(Leg::Pin)
    };
    if let Some(leg) = words().find_map(pin) {
        return Some(leg);
    }
    if name.contains("QSPI_SS") || name.contains("QSPI_CS") || name.contains("~{SS}") || name.contains("BOOTSEL") {
        return Some(Leg::Pin(CHOICE));
    }
    words().find_map(|w| match w {
        "RUN" => Some(Leg::Reset),
        "XIN" | "XOUT" => Some(Leg::Quartz),
        "AVDD" => (name.contains("ADC")).then_some(Leg::Reference),
        _ => None,
    })
}

const R: i8 = -1;
const Q: i8 = -2;
const V: i8 = -3;
const N: i8 = -4;
/// The chip in its package with 56 pins and one below, from figure 2 of the data sheet.
const CHIP: [i8; 57] = [
    N, 0, 1, 2, 3, 4, 5, 6, 7, N, 8, 9, 10, 11, 12, 13, 14, 15, N, Q, Q, N, N, N, N, R, 16, 17, 18, 19, 20, 21, N,
    22, 23, 24, 25, 26, 27, 28, 29, N, V, N, N, N, N, N, N, N, N, N, N, N, N, 31, N,
];
/// The Raspberry Pi Pico with its 40 pins, from its data sheet. The three behind are for finding mistakes.
const BOARD: [i8; 43] = [
    0, 1, N, 2, 3, 4, 5, N, 6, 7, 8, 9, N, 10, 11, 12, 13, N, 14, 15, 16, 17, N, 18, 19, 20, 21, N, 22, R, 26, 27, N,
    28, V, N, N, N, N, N, N, N, N,
];

/// By the number of a pad and how many there are.
pub fn numbered(number: u32, count: usize) -> Option<Leg> {
    let table: &[i8] = match count {
        56 | 57 => &CHIP,
        40..=43 => &BOARD,
        _ => return None,
    };
    match *table.get(number.checked_sub(1)? as usize)? {
        R => Some(Leg::Reset),
        Q => Some(Leg::Quartz),
        V => Some(Leg::Reference),
        k => usize::try_from(k).ok().map(Leg::Pin),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_are_known_by_every_name() {
        for (name, pin) in [("GPIO4", 4), ("GPIO26_ADC0", 26), ("GPIO26/ADC0", 26), ("GP28", 28), ("QSPI_SS", 31), ("QSPI_~{SS}", 31)] {
            assert_eq!(pin_of(name), Some(Leg::Pin(pin)), "{name}");
        }
        assert_eq!(pin_of("RUN"), Some(Leg::Reset));
        assert_eq!(pin_of("XIN"), Some(Leg::Quartz));
        assert_eq!(pin_of("ADC_AVDD"), Some(Leg::Reference));
        for name in ["QSPI_SD0", "USB_DP", "GND", "SWCLK", "IOVDD", "DVDD"] {
            assert_eq!(pin_of(name), None, "{name}");
        }
    }

    #[test]
    fn boards_are_known_and_plugs_are_not() {
        for name in ["RP2040", "RASPBERRYPI_PICO", "RPI_PICO_W", "PICO", "RASPBERRY_PI_PICO", "RP2040-ZERO", "PICO-W"] {
            assert!(is_pico(name), "{name}");
        }
        for name in ["PICOBLADE", "MOLEX_PICOBLADE_53047", "RASPBERRYPI_PICO_2", "PICO_2", "RP2350A", "PICO-LOCK", "OMNETICS_PICO"] {
            assert!(!is_pico(name), "{name}");
        }
    }

    #[test]
    fn each_table_has_every_pin_once() {
        for (table, count) in [(&CHIP[..], 31), (&BOARD, 26)] {
            let mut pins: Vec<i8> = table.iter().copied().filter(|p| *p >= 0).collect();
            pins.sort_unstable();
            pins.dedup();
            assert_eq!(pins.len(), count);
            assert_eq!(table.iter().filter(|p| **p == R).count(), 1);
        }
    }
}
