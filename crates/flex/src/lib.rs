//! Boards that bend: flexible all over, or rigid with flexible areas between.
//!
//! All that is said about it is in rule areas of the board file, by their names, so KiCad opens such a board,
//! keeps what it says and keeps to it:
//!
//! * `Flex 1` lies on the copper layers that end where the board becomes flexible. The others go on through it.
//! * `Bend 1: 90° up, radius 2 mm` is the strip that is curved when the board is folded.
//! * `Stiffener 1: FR4 0.4 mm` is a plate glued on the side that its layer tells.
//! * `Flex 1 edge: no vias` and `Flex 1 edge: no copper` lie around where rigid becomes flexible. [`settle`]
//!   makes them.
//!
//! A board whose insulation is all film is flexible all over and needs no such area.
//!
//! [`Flex::of`] reads it, [`Fold`] folds it, [`check`] says what would break or can't be made, and the rest
//! changes it.

mod change;
mod check;
mod flex;
mod fold;
mod limits;
mod motion;
mod names;
mod sheets;
mod stacks;

pub use change::{Plan, across, add_area, add_bend, add_stiffener, is_unsettled, make_whole, remove, set_area, set_bend, set_stiffener, settle, stiffen, usual_layers};
pub use check::{Fault, Kind, Repair, Severity, check, repair};
pub use flex::{Area, Bend, Edge, Flex, Stiffener};
pub use fold::{Fold, Home, Piece, Strip};
pub use limits::{Limits, limits};
pub use motion::Motion;
pub use names::{Free, MOST_ANGLE, Material, Way, explain, heading, is_area, is_edge};
pub use sheets::{Layup, Sheet};
pub use stacks::{FILMS, Film, STIFF, thinnest};
