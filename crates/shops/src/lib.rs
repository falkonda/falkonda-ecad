//! What the parts of a design cost, who has them, and what to buy where.
//!
//! All of it works without a network. Prices come from two sides: files that a person took from a shop
//! ([`table`]), and shops that a person has an account at ([`ask`], feature `net`). There is no account
//! of the program, and only shops are asked whose rules allow a program like this one.

pub mod accounts;
pub mod ask;
pub mod drawer;
pub mod farnell;
pub mod memory;
pub mod need;
pub mod offer;
pub mod order;
pub mod plan;
pub mod table;
pub mod tme;

pub use accounts::Accounts;
pub use drawer::Drawer;
pub use memory::Memory;
pub use need::{Need, needs_of_board, needs_of_design};
pub use offer::{Buy, Offer, Shop, State, Step};
pub use plan::{Choice, Picks, Plan, Way, plan};

use std::path::PathBuf;

/// Where all of this is kept on the computer of the user, beside their own parts.
pub fn folder() -> Option<PathBuf> {
    ecad_library::own_folder().map(|f| f.join("shops"))
}

/// A number as shops and makers write it, for comparing: without signs, in capitals.
pub fn plain(number: &str) -> String {
    number.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).collect()
}
