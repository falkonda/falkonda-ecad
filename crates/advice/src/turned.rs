//! Chips that stand the wrong way round.
//!
//! A chip in the middle of a signal's way has its inputs on one side and its outputs on the other.
//! Turned round, all of its lines have to go about it. Nothing is wrong on paper then, so no other
//! check says a word.

use crate::shift::Shift;
use crate::text::number;
use crate::{Advisor, mm};
use ecad_board::Board;
use ecad_geom::{Angle, MM, Pt, Rect, pt};
use ecad_guide::{Basis, Fix, Level, Mark, Tip};
use ecad_roles::{NetKind, PadRef};

/// With fewer lines there is no way through a chip.
const LINES: usize = 4;
/// Turning has to save this much, in millimetres and as a part of what it can save at most: the width
/// of the chip for each of its lines. How long the lines are says nothing, as far ones are as wrong.
const SAVES: (f64, f64) = (12.0, 0.4);
/// Sides that differ less make a part fit into its own place when it is turned by a quarter.
const SQUARE: f64 = 0.1;

/// Another way for a chip to stand.
struct Turn {
    by: f64,
    about: Pt,
    saves: f64,
    /// From its pads to those that they go to, as it is now.
    lines: Vec<(Pt, Pt)>,
}

impl Advisor {
    pub(crate) fn turned_chips(&self, board: &Board) -> Vec<Tip> {
        let parts = 0..self.roles.parts.len() as u32;
        let chips = parts.filter(|&i| self.roles.parts[i as usize].kind.is_chip());
        let mut all: Vec<(u32, Turn)> =
            chips.filter_map(|i| Some((i, self.better_turn(board, i)?))).collect();
        all.sort_by(|a, b| b.1.saves.total_cmp(&a.1.saves));
        all.into_iter().map(|(i, turn)| self.turn_tip(board, i, turn)).collect()
    }

    fn better_turn(&self, board: &Board, chip: u32) -> Option<Turn> {
        let own = &self.roles.parts[chip as usize];
        let at = |r: PadRef| board.footprints[r.part as usize].pads[r.pad as usize].position;
        let places: Vec<Pt> = (0..own.pads.len() as u32).map(|pad| at(PadRef { part: chip, pad })).collect();
        if !places.iter().all(|p| self.room.is_inside(*p)) || !self.is_free(board, chip) {
            return None;
        }
        // The places that each line goes to, with the pads of the chip that are on it. Supplies are
        // everywhere once they are poured.
        let mut lines: Vec<(Vec<usize>, Vec<Pt>)> = Vec::new();
        let mut nets: Vec<_> = own.pads.iter().map(|p| p.net).collect();
        nets.sort_unstable();
        nets.dedup();
        for net in nets.into_iter().filter(|n| self.roles.kind(*n) == NetKind::Signal) {
            let others = self.roles.nets[net.0 as usize].pads.iter().filter(|r| r.part != chip);
            let others: Vec<Pt> = others.map(|r| at(*r)).filter(|p| self.room.is_inside(*p)).collect();
            if !others.is_empty() {
                let pads = (0..own.pads.len()).filter(|&i| own.pads[i].net == net);
                lines.push((pads.collect(), others));
            }
        }
        if lines.len() < LINES {
            return None;
        }
        let around = Rect::of(places.iter().copied());
        let about = pt((around.min.x + around.max.x) / 2, (around.min.y + around.max.y) / 2);
        let turned = |i: usize, by: f64| (places[i] - about).rotated(Angle(by)) + about;
        let nearest = |(pads, others): &(Vec<usize>, Vec<Pt>), by: f64| {
            let all = pads.iter().map(|&i| turned(i, by));
            let all = all.flat_map(|a| others.iter().map(move |b| (a, *b)));
            all.min_by(|a, b| mm(a.0, a.1).total_cmp(&mm(b.0, b.1))).expect("both have pads")
        };
        let length = |by: f64| lines.iter().map(|l| nearest(l, by)).map(|(a, b)| mm(a, b)).sum::<f64>();
        let (w, h) = ((around.max.x - around.min.x) as f64, (around.max.y - around.min.y) as f64);
        let quarters: &[f64] = if (w - h).abs() < SQUARE * w.max(h) { &[180.0, 90.0, 270.0] } else { &[180.0] };
        let now = length(0.0);
        let best = quarters.iter().map(|&by| (by, now - length(by)));
        let (by, saves) = best.max_by(|a, b| a.1.total_cmp(&b.1))?;
        let most = w.max(h) / f64::from(MM) * lines.len() as f64;
        let is_worth_it = saves > SAVES.0 && saves > SAVES.1 * most;
        is_worth_it.then(|| Turn { by, about, saves, lines: lines.iter().map(|l| nearest(l, 0.0)).collect() })
    }

    fn turn_tip(&self, board: &Board, chip: u32, turn: Turn) -> Tip {
        let name = &self.roles.parts[chip as usize].reference;
        let way = if turn.by == 180.0 { "round" } else { "by a quarter" };
        let says = format!(
            "Its lines have to go around it. Turned {way}, they would be about {} mm shorter in all.",
            number(turn.saves, 0)
        );
        let part = &board.footprints[chip as usize];
        let shift = Shift::turned(part, turn.about, Angle(turn.by));
        let marks = turn.lines.iter().map(|&(a, b)| Mark::line(vec![a, b])).collect();
        Tip::new("turned-chip", Level::Advice, format!("{name} stands the wrong way round"))
            .says(says)
            .basis(Basis::Calculated)
            .about([part.node])
            .marks(marks)
            .fix(Fix::board(&format!("Turn {name} {way}"), move |e| shift.apply(e)))
    }
}
