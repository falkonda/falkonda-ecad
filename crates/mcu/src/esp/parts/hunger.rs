//! What an ESP32-C6 takes from its supply, by its data sheet (version 1.6, section 5.6), at 3.3 V and 25 °C.

use super::{HZ, Parts, base, sleep::Sleep};
use crate::meter::{Meter, Need};

/// The processor at its clock, with the clocks of all parts off: 27 mA at 160 MHz and 19 mA at 80 MHz, and
/// 17 and 14 mA while it waits.
const BASE: f64 = 11e-3;
const WORKS: f64 = 0.1e-9;
const WAITS: f64 = 0.0375e-9;
/// What the clocks of all parts add.
const PARTS: f64 = 11e-3;
/// The radio with a processor that waits at 160 MHz: listening, and sending at full power as 802.11b and in
/// the newer ways.
const WITH: f64 = 17e-3;
const HEARS: f64 = 78e-3 - WITH;
const SENDS_OLD: f64 = 354e-3 - WITH;
const SENDS: f64 = 300e-3 - WITH;
/// Light sleep with the clocks off, and with nearly all of it without power. Deep sleep with its clock.
const LIGHT: f64 = 180e-6;
const LIGHTER: f64 = 35e-6;
const DEEP: f64 = 7e-6;

/// The registers of the clocks with a bit for a part, and which bits. Those of the paths of the clock and
/// of the memories are always on and in the figures of the processor.
const SWITCHES: [(u32, u32); 36] = [
    (0x00, 1),
    (0x04, 1 << 22),
    (0x0C, 1),
    (0x10, 1 << 22),
    (0x20, 1),
    (0x24, 1 << 22),
    (0x28, 1),
    (0x2C, 1),
    (0x30, 1 << 22),
    (0x34, 1),
    (0x38, 1 << 22),
    (0x3C, 1),
    (0x40, 1 << 22),
    (0x44, 1 << 22),
    (0x48, 1),
    (0x4C, 1 << 22),
    (0x50, 1 << 22),
    (0x5C, 1),
    (0x64, 1),
    (0x6C, 1),
    (0x80, 0b101),
    (0x88, 1 << 22),
    (0x8C, 1),
    (0x94, 1),
    (0x98, 1),
    (0x9C, 1),
    (0xA4, 1),
    (0xB0, 1),
    (0xB4, 0b11101),
    (0xBC, 1),
    (0xC0, 1),
    (0xC8, 1),
    (0xCC, 1),
    (0xD0, 1),
    (0xD8, 1),
    (0xE4, 1),
];

/// The clocks of the radio, and the one that only its part that isn't digital needs. The converter for
/// voltages uses some of the others.
const RADIO_CLOCKS: u32 = 0x600A_9814;
const FRONT: u32 = 1 << 14;
/// The library puts bits here when it switches the radio off between two notices of the router, and takes
/// them away when it switches it on.
const RADIO_OFF: u32 = 0x600A_0910;
const IS_OFF: u32 = 0xA00;

/// Counts the current.
#[derive(Clone, Copy, Default, Debug)]
pub struct Hunger {
    pub meter: Meter,
    /// Ticks in which the processor only waited.
    pub waited: u64,
    /// Something may have changed it.
    pub is_new: bool,
}

impl Parts {
    /// Whether a place has to do with the current.
    pub(super) fn feeds(at: u32) -> bool {
        at == RADIO_CLOCKS || at == RADIO_OFF
    }

    /// The current that it takes now, in amperes.
    pub fn need(&self) -> Need {
        match self.rest.sleep {
            Sleep::Deep => return Need::flat(DEEP),
            // Bit 31 takes the power from all but the smallest part.
            Sleep::Light if self.get(base::POWER + 0x68) >> 31 != 0 => return Need::flat(LIGHTER),
            Sleep::Light => return Need::flat(LIGHT),
            Sleep::Awake | Sleep::Soon => {}
        }
        let hz = HZ as f64 / f64::from(self.step);
        let on = SWITCHES.iter().filter(|(k, bits)| self.get(base::CLOCKS + k) & bits == *bits).count();
        let parts = PARTS * on as f64 / SWITCHES.len() as f64;
        let is_on = self.get(RADIO_CLOCKS) & FRONT != 0 && self.get(RADIO_OFF) & IS_OFF == 0;
        let radio = match self.sends_now() {
            Some(rate) if rate <= 11.0 && rate != 6.0 && rate != 9.0 => SENDS_OLD,
            Some(_) => SENDS,
            None if is_on => HEARS,
            None => 0.0,
        };
        let rest = BASE + parts + radio;
        Need { works: rest + WORKS * hz, waits: rest + WAITS * hz }
    }
}
