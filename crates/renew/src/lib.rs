//! New versions of an installed program.
//!
//! GitHub is asked for the newest release. Its download is fetched in the background, compared with
//! the checksum that GitHub gives, and lies ready until a person wants to restart. Then the version of
//! now is kept, and the new one installs itself, as it would after a double click. A new version that
//! never opens its window is taken back.
//!
//! All of it lies beside the installed program: `next` is what was fetched, `before` the version that
//! was there, and `renewal` a few lines that are remembered.

mod falkonda;
mod memory;
mod place;
mod release;
mod renewal;
pub mod signed;
mod version;

pub use falkonda::{FALKONDA, data_folder, installed};
pub use memory::Memory;
pub use place::{Place, Then, Way};
pub use release::{GITHUB, Release, Source, newest, plain, points};
pub use renewal::{Renewal, Step, renew};
pub use version::Version;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;
