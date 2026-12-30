//! The boards of a product in space: where each of them stands once its plugs are in each other, the cables between
//! them, and what is in the way. [`Body`] is one board with its parts, [`stand`] finds a place for each of them,
//! [`clashes`] what can't be there at the same time, and [`cables`] draws the cables.
//!
//! Millimetres, x to the right, y to the back and z up. The largest board lies at zero with its front on top, unless
//! somebody has put it elsewhere.

mod body;
mod cable;
mod clash;
mod plug;
mod stand;
mod vector;

pub use body::{Body, Known, bodies, open};
pub use cable::cables;
pub use clash::clashes;
pub use plug::{Mouth, mouth};
pub use stand::{Joint, Stood, spot_of, stand};
