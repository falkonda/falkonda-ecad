//! Finished layouts that belong to a page of the schematic: the board of the same name beside it, or the one that was
//! kept with the block that the page came from. A page that is taken into another project finds its layout by that.

use crate::shelf::Shelf;
use ecad_board::{Board, EditError, Layer};
use ecad_library::Libraries;
use ecad_repeat::{Fresh, Kept, Wish, lay_new};
use ecad_schematic::{Design, Page};
use ecad_sexpr::NodeId;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// The way that the parts of a sheet have on the board, `/uuid/uuid`. Empty for the first page.
pub(crate) fn way(design: &Design, sheet: usize) -> &str {
    let path = design.sheets[sheet].path.as_str();
    path.get(1..).and_then(|p| p.find('/')).map_or("", |at| &path[at + 1..])
}

/// Where the layout of a page is, if there is one.
fn file_of(path: &Path, page: &Page, shelf: Option<&Shelf>) -> Option<PathBuf> {
    let beside = path.with_extension("kicad_pcb");
    beside.is_file().then_some(beside).or_else(|| shelf?.layout_of(&page.uuid))
}

/// The layouts that are kept with the pages of a design, ready for its board.
#[derive(Default)]
pub struct Layouts {
    kept: Vec<Kept>,
}

impl Layouts {
    /// Those that this board may take over. `shelf` is where blocks are kept.
    pub fn of(design: &Design, board: &Path, shelf: Option<&Shelf>) -> Layouts {
        let mut pages: BTreeMap<usize, Vec<(String, String)>> = BTreeMap::new();
        for (i, s) in design.sheets.iter().enumerate() {
            let way = way(design, i);
            if !way.is_empty() {
                pages.entry(s.page).or_default().push((way.to_owned(), s.own_name.clone()));
            }
        }
        let kept = pages.into_iter().filter_map(|(page, sheets)| {
            let (path, page) = &design.pages[page];
            let file = file_of(path, page, shelf).filter(|f| f != board)?;
            let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            Some(Kept { name, board: Board::open(&file).ok()?, sheets })
        });
        Layouts { kept: kept.collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// How many copper layers a board needs at least so that none of their tracks is left out.
    pub fn layers(&self) -> usize {
        let needs = |k: &Kept| {
            let is_inner = |l: Layer| l.is_copper() && l != Layer::F_CU && l != Layer::B_CU;
            let all = k.board.layers.iter().filter(|l| l.layer.is_copper()).count();
            if k.board.tracks.iter().any(|t| is_inner(t.layer)) { all } else { 0 }
        };
        self.kept.iter().map(needs).max().unwrap_or(0)
    }

    /// Lets their footprints stand in for those that no library has.
    pub fn lend(&self, libraries: &mut Libraries) {
        for k in &self.kept {
            ecad_update::lend(libraries, &k.board);
        }
    }

    /// Lays out what an update brought to the board, as a part of that change. A sheet whose parts are all new lies
    /// like the same sheet elsewhere on the board if that is finished, and else like the layout that is kept with its
    /// page.
    pub fn lay_out(&self, board: &mut Board, new: &HashSet<NodeId>, wish: Wish) -> Result<Vec<Fresh>, EditError> {
        lay_new(board, new, &self.kept, wish, "Update from schematic")
    }
}
