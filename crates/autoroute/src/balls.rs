//! Chips with many balls below, where each ball goes down by itself.
//!
//! Saving vias is wrong there: a track that goes between the balls to a via further away shuts the way of all
//! balls that it passes, so in the end most of them fight for the top layer. And what goes down below the chip
//! has to come up again elsewhere, so vias are cheap for the whole net, not only below the chip.

use crate::task::Task;
use ecad_board::{Board, PadKind};
use ecad_geom::Rect;

/// What a via costs such nets, in millimetres of track.
pub(crate) const PRICE: f64 = 0.4;

/// Marks the nets of chips with so many balls so close together that not all of them get out on one layer.
pub(crate) fn mark(board: &Board, task: &mut Task) {
    /// All balls of smaller ones are close to the rim. Memory chips have 78 or 96.
    const LEAST: usize = 64;
    /// Balls that are further apart let several tracks through.
    const PITCH: f64 = 1.3e6;
    /// How many places of the grid have balls, at least. Chips with pins along their rim have far fewer.
    const FULL: f64 = 0.5;
    if task.layers.len() < 4 {
        return;
    }
    for f in &board.footprints {
        let pads: Vec<_> = f.pads.iter().filter(|p| p.kind == PadKind::Smd && task.layers.iter().any(|&l| p.layers.contains(l))).collect();
        if pads.len() < LEAST {
            continue;
        }
        let at: Vec<_> = pads.iter().map(|p| p.position.vec()).collect();
        let nearest = |i: usize| (0..at.len()).filter(|&k| k != i).map(|k| (at[k] - at[i]).length()).fold(f64::INFINITY, f64::min);
        let mut pitches: Vec<f64> = (0..at.len()).map(nearest).collect();
        pitches.sort_by(f64::total_cmp);
        let pitch = pitches[pitches.len() / 2];
        let (width, height) = Rect::of(at.iter().map(|b| b.round())).size();
        let places = (width as f64 / pitch + 1.0) * (height as f64 / pitch + 1.0);
        if pitch < PITCH && pads.len() as f64 > FULL * places {
            pads.iter().for_each(|p| task.nets[p.net.0 as usize].goes_down = p.net.0 != 0);
        }
    }
}
