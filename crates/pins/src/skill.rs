//! What the pins of processors can be. Only families that were looked up in their datasheets are here, as a
//! wrong pin costs a board.

use ecad_helper::join::{Role, mux, roles};
use ecad_helper::view::Chip;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Family {
    Stm32,
    Rp,
    Esp32,
    Nrf52,
    Atmega328,
}

impl Family {
    pub fn of(chip: &Chip) -> Option<Family> {
        let name = chip.name.as_str();
        let small = ["ATMEGA48", "ATMEGA88", "ATMEGA168", "ATMEGA328"];
        Some(match name {
            _ if name.starts_with("STM32") => Family::Stm32,
            _ if name.starts_with("RP2040") || name.starts_with("RP235") => Family::Rp,
            // Of the newer ones, only these were looked up.
            _ if ["ESP32-H", "ESP32-P", "ESP32-C2", "ESP32-C5", "ESP32-C61"].iter().any(|n| name.starts_with(n)) => {
                return None;
            }
            _ if name.starts_with("ESP32") => Family::Esp32,
            _ if name.starts_with("NRF52832") || name.starts_with("NRF52840") => Family::Nrf52,
            _ if small.iter().any(|s| name.starts_with(s)) => Family::Atmega328,
            _ => return None,
        })
    }
}

/// What one pin can be.
#[derive(Clone, Default, Debug)]
pub struct Skill {
    /// A program can switch it, and it has no job when the chip starts.
    pub free: bool,
    /// It can also be switched quickly without harm.
    pub quick: bool,
    /// Any slow interface can be led to it.
    pub any: bool,
    /// It can make pulses by itself, for a lamp that is dimmed or a motor.
    pub pulses: bool,
    /// The converter that can measure its voltage.
    pub analog: Option<String>,
    pub roles: Vec<Role>,
    /// The functions as the symbol lists them, such as `TIM3_CH1`.
    pub functions: Vec<String>,
}

/// The number behind `GPIO`, `IO` or the like.
pub fn number(pin: &str) -> Option<u32> {
    pin.split(['/', ' ']).find_map(|t| t.strip_prefix("GPIO").or(t.strip_prefix("IO"))?.parse().ok())
}

/// Port and number of `PB6` or `P0.13`.
pub fn port(pin: &str) -> Option<(char, u32)> {
    pin.split(['/', ' ', '-']).find_map(|t| {
        let mut rest = t.strip_prefix('P')?.chars();
        let port = rest.next()?;
        let number = rest.as_str();
        Some((port, number.strip_prefix('.').unwrap_or(number).parse().ok()?))
    })
}

pub fn skill(family: Family, chip: &str, pin: &str, functions: &[String]) -> Skill {
    let pin = pin.to_uppercase();
    let can = mux::can(chip, &pin);
    let mut out = Skill { free: can.free, quick: can.free, any: can.any, roles: can.roles, ..Skill::default() };
    out.pulses = can.free;
    match family {
        Family::Stm32 => {
            let all = || functions.iter().map(String::as_str).chain([pin.as_str()]);
            // How the chip starts and is programmed, and what its crystals need.
            let own = ["SWDIO", "SWCLK", "JTMS", "JTCK", "JTDI", "JTDO", "JTRST", "BOOT", "RCC_OSC", "NRST"];
            // Next to the slow crystal are pins that can hardly switch anything.
            let is_weak = port(&pin).is_some_and(|p| p.0 == 'C' && (13..=15).contains(&p.1));
            out.free = port(&pin).is_some() && !is_weak && !all().any(|f| own.iter().any(|o| f.contains(o)));
            out.quick = out.free;
            out.functions = functions.to_vec();
            out.pulses = functions.iter().any(|f| {
                f.starts_with("TIM") && f.contains("_CH") && f.ends_with(|c: char| c.is_ascii_digit())
            });
            for f in functions {
                out.roles.extend(roles(f));
                if let Some((unit, rest)) = f.split_once("_IN")
                    && unit.starts_with("ADC")
                    && rest.starts_with(|c: char| c.is_ascii_digit())
                {
                    out.analog.get_or_insert(unit.to_owned());
                }
            }
        }
        Family::Rp => {
            let is_analog = number(&pin).is_some_and(|n| (26..=29).contains(&n));
            out.analog = is_analog.then(|| "ADC".to_owned());
        }
        Family::Esp32 => {
            let analog = |n: u32| match () {
                () if chip.starts_with("ESP32-S3") || chip.starts_with("ESP32-S2") => {
                    matches!(n, 1 | 2 | 4..=10)
                }
                () if chip.starts_with("ESP32-C3") => matches!(n, 0 | 1 | 3 | 4),
                () if chip.starts_with("ESP32-C6") => matches!(n, 0..=3 | 6),
                // The second converter does not work together with the radio.
                () if chip.starts_with("ESP32-W") || chip.starts_with("ESP32-D") || chip == "ESP32" => {
                    (32..=39).contains(&n)
                }
                () => false,
            };
            out.analog = number(&pin).is_some_and(analog).then(|| "ADC1".to_owned());
        }
        Family::Nrf52 => {
            out.analog = pin.contains("AIN").then(|| "SAADC".to_owned());
            // Next to the antenna, fast signals would disturb the radio.
            let is_slow = match port(&pin) {
                Some(('0', n)) if chip.starts_with("NRF52840") => matches!(n, 2 | 3 | 9 | 10 | 28..=31),
                Some(('1', n)) => matches!(n, 1..=7 | 10..=15),
                Some((_, n)) => matches!(n, 9 | 10 | 22..=31),
                None => true,
            };
            out.quick &= !is_slow;
            out.any &= !is_slow;
            // Those of the antenna for NFC, until the program says otherwise.
            out.free &= !matches!(port(&pin), Some(('0', 9 | 10)));
        }
        Family::Atmega328 => {
            let own = ["XTAL", "RESET"];
            let is_serial = matches!(port(&pin), Some(('D', 0 | 1)));
            out.free = port(&pin).is_some() && !is_serial && !own.iter().any(|o| pin.contains(o));
            out.quick = out.free;
            out.pulses = matches!(port(&pin), Some(('D', 3 | 5 | 6) | ('B', 1..=3)));
            let is_analog = matches!(port(&pin), Some(('C', 0..=5)));
            out.analog = is_analog.then(|| "ADC".to_owned());
        }
    }
    out
}
