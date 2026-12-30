//! A chip on an I²C bus, for the tests of the processors.

/// A chip at two lines that everybody only pulls low. It has 256 registers, each with twice its number.
#[derive(Default)]
pub struct Sensor {
    lines: [bool; 2],
    bits: u32,
    count: u8,
    register: Option<u8>,
    is_asked: bool,
    talks: bool,
    pub pulls: bool,
}

impl Sensor {
    /// With both lines high.
    pub fn new() -> Sensor {
        Sensor { lines: [true; 2], ..Sensor::default() }
    }

    /// The levels change. Gives whether it pulls the data line low.
    pub fn see(&mut self, clock: bool, line: bool) -> bool {
        let [was_clock, was_line] = std::mem::replace(&mut self.lines, [clock, line]);
        if was_clock && clock && was_line != line {
            // The line falls at a start, and rises at the end.
            (self.count, self.bits, self.pulls, self.talks) = (0, 0, false, false);
            self.is_asked = !line;
        } else if !was_clock && clock && self.is_asked {
            self.bits = self.bits << 1 | u32::from(line);
            self.count += 1;
        } else if was_clock && !clock && self.is_asked {
            let value = self.register.unwrap_or(0).wrapping_mul(2);
            match self.count {
                8 if !self.talks => {
                    let byte = self.bits as u8;
                    self.pulls = true;
                    if self.register.is_none() || byte >> 1 == 0x5C {
                        self.is_asked = byte >> 1 == 0x5C || byte == 0x0F;
                        self.pulls = self.is_asked;
                    }
                    if byte == 0x0F {
                        self.register = Some(byte);
                    }
                    if byte == 0x5C << 1 | 1 {
                        self.talks = true;
                    }
                }
                8 => self.pulls = false,
                9.. => {
                    let refused = self.bits & 1 != 0;
                    (self.count, self.bits) = (0, 0);
                    self.pulls = self.talks && !refused && value >> 7 == 0;
                    self.is_asked &= !refused;
                }
                k if self.talks => self.pulls = value >> (7 - k) & 1 == 0,
                _ => {}
            }
        }
        self.pulls
    }
}
