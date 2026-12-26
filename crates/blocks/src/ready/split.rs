//! The two resistors that set an output.

use super::draw::{At, Drawing};
use super::values::text;

pub const RESISTOR: &str = "Resistor_SMD:R_0603_1608Metric";
pub const SMALL: &str = "Capacitor_SMD:C_0603_1608Metric";

/// Two resistors of one percent, and the lowest, usual and highest voltage between them.
#[derive(Clone, Copy, Debug)]
pub struct Split {
    pub upper: f64,
    pub lower: f64,
    pub feedback: (f64, f64, f64),
}

impl Split {
    pub fn usual(&self) -> f64 {
        self.feedback.1 * (1.0 + self.upper / self.lower)
    }

    /// The lowest and the highest output.
    pub fn bounds(&self) -> (f64, f64) {
        let (lowest, _, highest) = self.feedback;
        (
            lowest * (1.0 + self.upper * 0.99 / (self.lower * 1.01)),
            highest * (1.0 + self.upper * 1.01 / (self.lower * 0.99)),
        )
    }

    /// Hangs below `(x, y)`, which is on the output. The middle is on `(x, y + 9)`.
    pub fn draw(&self, d: &mut Drawing, (x, y): At, why_lower: String) {
        d.part(
            "Device:R",
            (x, y + 3),
            format!("{} 1%", text(self.upper, "")),
            RESISTOR,
            "Upper divider resistor",
            format!(
                "{:.3} V, as the chip holds the middle at {} V",
                self.usual(),
                self.feedback.1
            ),
        );
        d.wire(&[(x, y + 6), (x, y + 10)]);
        let value = format!("{} 1%", text(self.lower, ""));
        let role = "Lower divider resistor";
        d.grounded("Device:R", (x, y + 10), value, RESISTOR, role, why_lower);
    }

    /// A capacitor beside the upper resistor of a divider at `to`.
    pub fn forward(d: &mut Drawing, (x, y): At, to: i32, farads: f64) {
        d.wire(&[(x, y + 6), (x, y + 9), (to, y + 9)]);
        d.part(
            "Device:C",
            (x, y + 3),
            format!("{} 50V C0G", text(farads, "F")),
            SMALL,
            "Feed-forward capacitor",
            "answers faster when the load changes, the value of the datasheet".into(),
        );
    }
}
