//! A board with its parts as bodies.

use crate::vector::{NOWHERE, Room, both, moved};
use ecad_board::{Board, Footprint, Layer};
use ecad_compute::Compute;
use ecad_library::Places;
use ecad_product::Product;
use ecad_space::{Finder, Shelf, Space};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Body {
    pub board: Arc<Board>,
    pub space: Space,
    /// Holds the models of this board only.
    pub shelf: Shelf,
    /// Around each part in the coordinates of its footprint: zero on the face of the board, up away from it.
    rooms: Vec<Option<Room>>,
}

impl Body {
    /// Reads the models, too, which can take seconds the first time. `folder` keeps them for the next.
    pub fn new(board: Arc<Board>, folder: Option<PathBuf>, compute: &Compute) -> Body {
        let own = board.path.parent().unwrap_or(Path::new("."));
        let space = Space::new(&board, &mut Finder::new(Places::of_user(own)));
        let mut shelf = Shelf::new(folder, compute.clone(), || {});
        shelf.fetch(&board, &space);
        shelf.finish();
        let mut out = Body { rooms: vec![None; board.footprints.len()], board, space, shelf };
        for p in &out.space.parts {
            let Some(back) = p.room.place.back() else { continue };
            let bounds = p.source.as_ref().and_then(|s| out.shelf.get(s)).flatten().and_then(|s| s.bounds());
            let room = match bounds {
                Some(b) => moved(&back.after(&p.place), b),
                None => [p.room.min, p.room.max],
            };
            let own = &mut out.rooms[p.footprint as usize];
            *own = Some(both(own.unwrap_or(NOWHERE), room));
        }
        out
    }

    pub fn half(&self) -> f32 {
        self.space.body.thickness / 2.0
    }

    pub fn footprint(&self, reference: &str) -> Option<usize> {
        self.board.footprints.iter().position(|f| f.reference() == reference)
    }

    pub fn is_behind(f: &Footprint) -> bool {
        f.side == Layer::B_CU
    }

    /// Around a part, in the coordinates of its footprint. `None` for what is no body.
    pub fn room(&self, footprint: usize) -> Option<Room> {
        *self.rooms.get(footprint)?
    }

    /// Whether nothing says how tall it is.
    pub fn is_guess(&self, footprint: usize) -> bool {
        self.space.parts.iter().any(|p| p.footprint as usize == footprint && (p.is_guess || p.source.is_none()))
    }

    /// Around the board and all its parts, in its own coordinates.
    pub fn bounds(&self) -> Room {
        let ([a, b], half) = (self.space.body.bounds, self.half());
        let mut out = [[a[0], a[1], -half], [b[0], b[1], half]];
        for p in &self.space.parts {
            if let Some(room) = self.room(p.footprint as usize) {
                out = both(out, moved(&p.room.place, room));
            }
        }
        out
    }
}

/// The boards of a product that lies at `file`, those that several of its boards share only once. An error for one
/// that is no board yet.
pub fn bodies(product: &Product, file: &Path, folder: Option<PathBuf>, compute: &Compute) -> Vec<Result<Arc<Body>, String>> {
    let mut known: Vec<(&str, Result<Arc<Body>, String>)> = Vec::new();
    for used in &product.boards {
        if known.iter().any(|k| k.0 == used.project) {
            continue;
        }
        let path = Product::project_of(file, used).with_extension("kicad_pcb");
        let body = if path.is_file() {
            let board = Board::open(&path).map_err(|e| format!("{}: {e}", path.display()));
            board.map(|b| Arc::new(Body::new(Arc::new(b), folder.clone(), compute)))
        } else {
            Err(format!("{} has no board yet", used.name))
        };
        known.push((&used.project, body));
    }
    let found = |p: &str| known.iter().find(|k| k.0 == p).map_or(Err(String::new()), |k| k.1.clone());
    product.boards.iter().map(|b| found(&b.project)).collect()
}
