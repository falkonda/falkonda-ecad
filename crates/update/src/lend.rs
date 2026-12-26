//! Footprints of a board for which no library is there, such as when a project came without them.

use ecad_board::Board;
use ecad_library::{Footprint, Libraries};
use std::path::PathBuf;

/// The footprint that a board has under this name, as a library would have it.
pub(crate) fn lent(board: &Board, id: &str) -> Option<Footprint> {
    let mut same = board.footprints.iter().filter(|f| f.lib_id == id);
    let doc = same.find_map(|f| board.as_library(f.node).ok())?;
    let nameless = || PathBuf::from("board.kicad_pcb");
    let path = if board.path.as_os_str().is_empty() { nameless() } else { board.path.clone() };
    Some(Footprint { id: id.to_owned(), path, doc })
}

/// Lets the footprints of a board stand in for those that no library has. Gives their names.
pub fn lend(libraries: &mut Libraries, board: &Board) -> Vec<String> {
    let mut ids: Vec<&str> = board.footprints.iter().map(|f| f.lib_id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    ids.retain(|id| id.contains(':') && libraries.footprint(id).is_err());
    let found: Vec<Footprint> = ids.into_iter().filter_map(|id| lent(board, id)).collect();
    let names = found.iter().map(|f| f.id.clone()).collect();
    libraries.spare.extend(found.into_iter().map(|f| (f.id.clone(), f)));
    names
}
