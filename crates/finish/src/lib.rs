//! The way from a schematic to the files for the factory: [`build`] makes the board, [`doubts`]
//! says what is not finished yet, and [`files`] gives what a factory needs.

mod build;
mod create;
mod doubts;
mod factories;
mod facts;
mod files;
mod fine;
mod ground;
mod holes;
mod layers;
mod layouts;
mod making;
mod pools;
mod ready;
mod share;
mod sizes;
mod smaller;
mod spokes;
mod suits;
mod trim;

pub use build::{Built, How, Wish, build, build_with, complete};
pub use create::{create, home};
pub use doubts::{About, Doubt, count_open, doubts, left_out};
pub use factories::{FACTORIES, Factory, Film, Sort, Verdict};
pub use facts::{Facts, Warmth};
pub use files::{Output, archive, files, panel_files};
pub use ground::add_ground;
pub use layers::stacks;
pub use making::extra_for_back;
pub use layouts::{Aim, Allowed, Ask, Layout, aims, layouts};
pub use fine::{keep_sizes, sizes_beside};
pub use pools::{add_supply_areas, told_supply_areas};
pub use ready::{Ready, is_open, marked, ready, titled, with_open_edge};
pub use sizes::{ALL_NETS, Limit, NetClass, Size, Sizes, amps, too_large, why, why_limit};
pub use smaller::Swap;
pub use suits::{Point, Suits, suits};
pub use holes::widen_holes;
pub use trim::trim_print;

/// Gives a board that is saved under another name the settings and rules of the one it came from, unless it has
/// its own.
pub fn bring(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    for kind in ["kicad_pro", "kicad_dru"] {
        let (from, to) = (from.with_extension(kind), to.with_extension(kind));
        if from.is_file() && !to.exists() {
            std::fs::copy(from, to)?;
        }
    }
    Ok(())
}

/// Writes what a board tried on to the project and the rules next to `path`: the sizes of its tracks and vias,
/// classes for its fast signals, and gaps for the mains. To be called when the board itself is saved.
pub fn keep(board: &mut ecad_board::Board, path: &std::path::Path) -> std::io::Result<()> {
    let from = board.path.clone();
    bring(&from, path)?;
    // The last of these is done with what the board tried on.
    fine::keep_sizes(board, path)?;
    ecad_isolation::keep(board, path)?;
    ecad_classes::keep(board, path)
}
