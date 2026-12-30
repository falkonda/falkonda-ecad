//! How sharp a board may be bent, and what has to stay away from where. The sources of all numbers are in
//! `docs/notes/rigid-flex.md`.

use ecad_geom::{MM, Nm};

/// Holes stay so far from where rigid becomes flexible.
pub const FROM_EDGE_HOLES: Nm = 1_270_000;
/// The same for copper on the layers that end there.
pub const FROM_EDGE_COPPER: Nm = 640_000;
/// Holes stay so far from a bend.
pub const FROM_BEND: Nm = 1_500_000;
/// Stiffeners stay so far from a bend.
pub(crate) const STIFFENER_FROM_BEND: Nm = 500_000;

/// The smallest radius on the inside of a bend.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limits {
    /// Below it factories don't take it or it breaks.
    pub least: Nm,
    /// From here on it lasts.
    pub good: Nm,
    /// A board with so many layers should not move at all.
    pub is_too_stiff: bool,
}

/// For so many copper layers in a flexible part of this thickness.
pub fn limits(layers: usize, thickness: Nm, moves: bool) -> Limits {
    let (least, good) = match (moves, layers) {
        (false, 0..=2) => (6, 10),
        (false, _) => (12, 20),
        (true, 0..=1) => (10, 100),
        (true, 2) => (10, 150),
        (true, _) => (20, 150),
    };
    Limits { least: least * thickness, good: good * thickness, is_too_stiff: moves && layers > 2 }
}

impl Limits {
    /// The good radius as a person would write it, never smaller.
    pub fn round(&self) -> Nm {
        let step = match self.good {
            ..MM => MM / 10,
            MM..10_000_000 => MM / 2,
            _ => MM,
        };
        (self.good + step - 1) / step * step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thicker_board_needs_more_room() {
        let two = limits(2, 141_000, false);
        assert_eq!((two.least, two.good, two.round()), (846_000, 1_410_000, 1_500_000));
        assert_eq!(limits(1, 70_000, false).round(), 700_000);
        let four = limits(4, 300_000, false);
        assert!(four.good > 2 * two.good && !four.is_too_stiff);
        assert_eq!(limits(2, 141_000, true).round(), 22_000_000);
        assert!(limits(4, 300_000, true).is_too_stiff);
    }
}
