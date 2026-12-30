//! Changes parts by hand: the pins and shapes of symbols, the pads and shapes of footprints. Also writes what
//! one draws on a board to explain or protect it: sizes and keep-out areas. The
//! file stays the source: what is not understood here is kept as it is.

mod follow;
mod footprint;
mod area;
mod ground;
mod measure;
mod history;
mod picture;
mod symbol;

pub use footprint::{
    Drawn, DrawnPad, FootprintDraft, Join, Mounting, NewDrawing, Order, PadChange, ROOM, SHAPES, later, usual_pen,
};
pub use area::KeepOut;
pub use follow::{Dragged, Follow};
pub use ground::{is_ground, likely_net};
pub use measure::{Look, Measure, board_edge, board_sizes, circle_near};
pub use history::Draft;
pub use picture::Picture;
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
