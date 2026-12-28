//! Reads the pins and the package of a part out of its data sheet.

pub mod adi;
pub mod balls;
pub mod book;
pub mod copper;
pub mod ecad;
pub mod electrical;
pub mod ends;
pub mod facts;
pub mod family;
pub mod jeita;
pub mod labels;
pub mod legend;
pub mod linear;
pub mod make;
pub mod outline;
mod page;
pub mod part;
pub mod pinout;
pub mod pins;
pub mod sgmicro;
pub mod sold;
mod power;
pub mod st;
pub mod standard;
mod strokes;
pub mod table;
pub mod ti;
pub mod truth;

pub use strokes::words as drawn_words;
pub use page::{NotAPdf, Page, Rule, Stroke, Word, read};

#[cfg(test)]
mod tests;
