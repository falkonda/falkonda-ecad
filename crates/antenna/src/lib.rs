//! Antennas made of the copper of a board: where they are, and what a network analyzer would see of them.

mod array;
mod band;
mod coil;
mod find;
mod model;
mod patch;

pub use array::{Array, Beam, Beams, arrays};
pub use band::{Band, NFC};
pub use coil::{Coil, coils};
pub use find::{Antenna, Feed, Found, find};
pub use ecad_fields::Far;
pub use model::{Case, Model, Options, Seen};
