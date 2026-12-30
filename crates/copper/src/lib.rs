//! How currents spread over the copper of a board, and what they lose on the way.

mod loops;
pub mod mesh;
mod net;
mod plates;
mod reduce;
pub mod solve;

pub use loops::{Grounds, Loops};
pub use plates::Plate;
pub use net::{Flow, Hole, Net, Picture, Sheet};
