//! Chips with many balls below, where each ball goes down by itself.
//!
//! Saving vias is wrong there: a track that goes between the balls to a via further away shuts the way of all
//! balls that it passes, so in the end most of them fight for the top layer. And what goes down below the chip
//! has to come up again elsewhere, so vias are cheap for the whole net, not only below the chip.

use crate::task::{LEAST_GAP, Task};
use ecad_board::{Board, PadKind};
use ecad_geom::Rect;

/// What a via costs such nets, in millimetres of track.
pub(crate) const PRICE: f64 = 0.4;

/// Which nets start below a chip with so many balls that each should have a via of its own.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Down {
    #[default]
    Never,
    /// Only if vias may end inside the board. Others have no room between its balls, but only in the few places without some, so
    /// each via that is not needed is in the way.
    Short,
    Always,
}

impl Down {
    pub(crate) fn is_on(self, has_short_vias: bool) -> bool {
        self == Down::Always || self == Down::Short && has_short_vias
    }
}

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
            let ball = pads.iter().map(|p| p.stack.on(task.layers[0]).size).map(|s| s.x.min(s.y) as f64 / 2.0).fold(f64::INFINITY, f64::min);
            for p in pads.iter().filter(|p| p.net.0 != 0) {
                let class = task.nets[p.net.0 as usize].class;
                let via = task.classes[class].small_via.unwrap_or(task.classes[class].via);
                let gap = task.gap_at([class; 2], 1, p.position.vec()).via.max(LEAST_GAP);
                let has_room = pitch * std::f64::consts::FRAC_1_SQRT_2 >= via.width / 2.0 + gap + ball;
                let net = &mut task.nets[p.net.0 as usize];
                net.goes_down = net.goes_down.max(if has_room { Down::Always } else { Down::Short });
            }
        }
    }
}
