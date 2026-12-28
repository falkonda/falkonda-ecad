//! Puts several copies of a board on one sheet, so that a factory makes them together and one breaks them apart.
//! The sheet is a board of its own, so everything that can be done with a board works with it too.
//!
//! The numbers are from what JLCPCB and PCBWay write about panels, read on 2026-12-28. Where each one is from
//! stands in `docs/notes/panels.md`.

mod copies;
mod piece;
mod plan;

pub use copies::{for_the_mill, settings};
pub use plan::{Plan, Tab};

use ecad_board::Board;
use ecad_geom::{MM, Nm};

/// How the boards come apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cut {
    /// Straight grooves from edge to edge, along which the sheet breaks.
    Score,
    /// Gaps are milled between the boards, and small bridges with rows of holes hold them.
    Tabs,
}

/// What a person wants. Everything that is left open is chosen.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Wish {
    /// How many boards beside each other, and how many below each other.
    pub across: Option<usize>,
    pub down: Option<usize>,
    pub cut: Option<Cut>,
    /// Strips along the edges that a machine can hold, with marks and holes for it.
    pub rails: Option<bool>,
}

/// Several boards on one sheet.
#[derive(Clone, Debug)]
pub struct Panel {
    pub board: Board,
    pub plan: Plan,
    /// Why it is as it is, and what to know when one orders it. Whole sentences.
    pub says: Vec<String>,
}

/// More copies than this are refused, as nobody could look through them.
pub const MOST: usize = 400;

pub(crate) fn mm(v: Nm) -> f64 {
    f64::from(v) / f64::from(MM)
}

/// A size for people.
pub(crate) fn short(v: Nm) -> f64 {
    (mm(v) * 100.0).round() / 100.0
}

/// Lays out copies of a board. Says in words why it can't.
pub fn panel(board: &Board, wish: &Wish) -> Result<Panel, String> {
    let piece = piece::Piece::of(board)?;
    let (plan, says) = plan::plan(&piece, wish)?;
    let board = copies::lay(board, &piece, &plan).map_err(|e| format!("The copies could not be made: {e}"))?;
    Ok(Panel { board, plan, says })
}
