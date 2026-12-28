//! Changes parts by hand: the pins and shapes of symbols, the pads and shapes of footprints. The
//! file stays the source: what is not understood here is kept as it is.

mod footprint;
mod history;
mod symbol;

pub use footprint::{FootMark, FootPad, FootShape, FootprintDraft, PadChange, PadKind};
pub use history::Draft;
pub use symbol::{Mark, NewShape, PinChange, SymbolDraft, SymbolPin, Text, Words};

use std::fmt;

/// Why something can't be done, in words for the person who tried.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Wrong(pub String);

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Wrong {}

pub(crate) fn wrong<T>(why: impl Into<String>) -> Result<T, Wrong> {
    Err(Wrong(why.into()))
}

/// Something about a part that is wrong, or worth a look.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mistake {
    pub text: String,
    /// What it is about, to show it.
    pub at: Vec<ecad_sexpr::NodeId>,
    /// The part can't work like this. Others are only to look at.
    pub is_bad: bool,
}
