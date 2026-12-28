//! Vias that need not go through the whole board, for boards where those that do leave no room.

use crate::task::{Short, ViaSize};
use ecad_board::{Board, ViaKind};
use ecad_rules::Rules;
use ecad_signal::{Known, Stack};

/// The least that most factories make with a laser, if the rules say nothing.
const LASER: ViaSize = ViaSize { width: 250_000.0, drill: 100_000.0 };

/// The laser vias that a board can have: from each outside to the next layer. None on boards with two layers, and none
/// where the insulation is hard or too deep for a laser.
pub fn laser(board: &Board, rules: &Rules) -> Vec<Short> {
    /// So much deeper than wide a hole can still be plated well.
    const DEEP: f64 = 1.0;
    /// The widest hole, and what the pad has around it.
    const WIDEST: f64 = 150_000.0;
    const RING: f64 = 75_000.0;
    let stack = Stack::of(board);
    let count = stack.copper.len();
    if count < 4 {
        return Vec::new();
    }
    let setup = &rules.settings.setup;
    let least = |own: i32, or: f64| if own > 0 { own as f64 } else { or };
    let one = |i: usize| {
        let between = &stack.between[i];
        let deep = between.height() * 1e6 / DEEP;
        let is_soft = between.flows || stack.known == Known::Assumed;
        // Whole hundredths of a millimetre.
        let drill = least(setup.microvia_drill, LASER.drill).max((deep / 1e4).ceil() * 1e4);
        let width = least(setup.microvia_diameter, LASER.width).max(drill + 2.0 * RING);
        (is_soft && drill <= WIDEST).then_some(Short { layers: 0b11 << i, size: ViaSize { width, drill }, kind: ViaKind::Micro })
    };
    [0, count - 2].into_iter().filter_map(one).collect()
}
