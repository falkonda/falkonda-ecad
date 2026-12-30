//! Several boards that are one product: which plug goes into which, over which cable, and whether what meets there
//! belongs together. Each board stays a project of its own; a small file beside them says how they are joined.
//!
//! [`Product`] is that file, [`Member`] what has to be known of a board, [`Whole`] all of them joined, [`judge`]
//! what is wrong between them, [`suggest`] which plugs seem to belong together, [`cables`] what to order and build.

pub mod cables;
pub mod family;
mod file;
mod judge;
mod make;
pub mod meet;
mod member;
mod names;
mod suggest;
mod whole;
pub mod wires;

pub use file::{By, Cable, ENDING, End, Link, Product, Spot, USUAL_LENGTH, Used, is_product, nearby, place_for, product_of};
pub use judge::{Finding, Fix, Level, Place, judge};
pub use names::at_other_end;
pub use make::{Folder, make};
pub use member::{Member, Net, Pad, Part, Pin, Sort, Stands, is_contact};
pub use suggest::{Suggestion, how, join_sure, partners, suggest};
pub use whole::{At, Seen, Whole, Wire};

use std::path::Path;
use std::sync::Arc;

/// Reads all boards of a product that lies at `file`, those that several of its boards share only once.
pub fn members(product: &Product, file: &Path) -> Vec<Result<Arc<Member>, String>> {
    use rayon::prelude::*;
    let mut projects: Vec<&str> = product.boards.iter().map(|b| &*b.project).collect();
    projects.sort_unstable();
    projects.dedup();
    let read: Vec<Result<Arc<Member>, String>> = projects
        .par_iter()
        .map(|p| {
            let used = product.boards.iter().find(|b| b.project == **p).ok_or("no such board")?;
            Member::open(&Product::project_of(file, used)).map(Arc::new)
        })
        .collect();
    let place = |b: &Used| projects.binary_search(&&*b.project).unwrap_or(0);
    product.boards.iter().map(|b| read[place(b)].clone()).collect()
}
