//! A board as a body in space: its edge, its holes, its colours, and where the models of its
//! parts stand. Nothing here knows how it will be drawn.
//!
//! Lengths are millimetres. x goes right, y goes up on the front, and z towards who looks at the
//! front. The middle of the board is at zero.

mod body;
mod find;
mod folded;
mod heights;
mod look;
mod made;
mod parts;
mod place;
mod shelf;
mod stack;
mod touch;
pub mod vector;

pub use body::{Body, Face, Hole, Mesh};
pub use find::Finder;
pub use folded::{Folded, How, Plate, Stand};
pub use heights::{Height, heights};
pub use look::{Look, usual_masks};
pub use parts::{Part, Room, Source};
pub use place::Place;
pub use shelf::Shelf;
pub use stack::Stack;
pub use touch::{LITTLE, Thing, Touch, Which, clash, touching};

use ecad_board::{Board, Layer};
use ecad_geom::Pt;

#[derive(Clone, Debug)]
pub struct Space {
    /// The point of the board that lies at zero.
    pub origin: Pt,
    pub stack: Stack,
    pub body: Body,
    pub look: Look,
    /// What is seen of the front and of the back: copper, openings in the mask, print and paste.
    pub layers: [[Option<Layer>; 4]; 2],
    /// It is only a part of the board, see [`Folded`].
    pub is_plate: bool,
    pub parts: Vec<Part>,
    /// What the board calls the models that were not found.
    pub missing: Vec<String>,
}

/// The body that is made for a part without a model, for this thickness of the board. `None` if the
/// footprint stands for no part, such as a hole.
pub fn made_body(board: &Board, footprint: usize, thickness: f32) -> Option<ecad_solid::Solid> {
    Some(made::Plan::new(board.footprints.get(footprint)?, thickness)?.solid())
}

impl Space {
    pub fn new(board: &Board, finder: &mut Finder) -> Space {
        let outline = body::Outline::new(board);
        let origin = outline.middle();
        let stack = Stack::new(board);
        let body = Body::new(board, &outline, origin, &stack);
        let (parts, missing) = parts::parts(board, origin, stack.thickness, finder);
        let layers = [
            [Layer::F_CU, Layer::F_MASK, Layer::F_SILK, Layer::F_PASTE].map(Some),
            [Layer::B_CU, Layer::B_MASK, Layer::B_SILK, Layer::B_PASTE].map(Some),
        ];
        Space { origin, stack, body, look: Look::new(board), layers, is_plate: false, parts, missing }
    }

    /// Where a point of the board lies, seen from the front.
    pub fn at(&self, p: Pt) -> [f32; 2] {
        flat(p, self.origin)
    }
}

fn flat(p: Pt, origin: Pt) -> [f32; 2] {
    let mm = |v: i64| (v as f64 * 1e-6) as f32;
    [mm(p.x as i64 - origin.x as i64), mm(origin.y as i64 - p.y as i64)]
}
