//! The whole board in one file for a factory, instead of many: copper, masks, holes, layers, nets
//! and parts. The shapes are those of the Gerber files, so both say the same.
//!
//! Written from the published schema of IPC-2581 C and the published specification of ODB++Design 8.1.

mod design;
mod ipc2581;
mod odb;
mod xml;

pub use ipc2581::ipc2581;
pub use odb::{odb, odb_files};
