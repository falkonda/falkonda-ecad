//! Begins a new board from the plugs of another one. [`begin`] makes the project, puts the plugs that go into those on
//! its schematic with the same nets, and lays them on its board where they meet, so that nobody counts pins or measures.

mod board;
mod page;
mod plug;

pub use plug::{Mate, mate};

use board::Laid;
use ecad_board::Board;
use ecad_library::Libraries;
use ecad_product::{End, Link, Member, Part, Product};
use std::path::{Path, PathBuf};

/// How large the new board gets where plugs sit in each other.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Size {
    /// Like the other board if the plugs reach over most of it, or else around them.
    #[default]
    Fitting,
    /// The outline and the screw holes of the other board.
    Same,
    Around,
}

/// The board that a new one goes to.
#[derive(Clone, Copy)]
pub struct From<'a> {
    /// What the product calls it.
    pub board: &'a str,
    pub member: &'a Member,
    /// The board as it is now, if it is ahead of its file.
    pub other: Option<&'a Board>,
}

/// What was made.
#[derive(Clone, PartialEq, Debug)]
pub struct Begun {
    pub project: PathBuf,
    /// What the product calls it.
    pub name: String,
    /// In whole sentences without a full stop.
    pub notes: Vec<String>,
    /// What somebody has to look at.
    pub doubts: Vec<String>,
}

/// A plug of the other board, and what goes into it.
struct Pair<'a> {
    part: &'a Part,
    mate: Mate,
    /// What the new board calls it.
    reference: String,
}

/// Makes a project called `name` beside the product at `file`, with plugs for `plugs` of `board`, and joins them.
/// `member` is that board, and `other` too if it is ahead of its file.
pub fn begin(product: &mut Product, file: &Path, from: From, plugs: &[&str], name: &str, size: Size) -> Result<Begun, String> {
    let From { board, member, other } = from;
    let used = product.board(board).ok_or(format!("there is no board {board}"))?;
    let project = Product::project_of(file, used);
    let folder = file.parent().unwrap_or(Path::new("")).to_owned();
    if name.trim().is_empty() || name.contains(['/', '\\', ':']) {
        return Err("the new board needs a name without / and :".to_owned());
    }
    let mut parts: Vec<&Part> = Vec::new();
    for plug in plugs {
        let part = member.part(plug).map(|i| &member.parts[i]).ok_or(format!("there is no {plug} on {board}"))?;
        if product.link_of(&End::new(board, *plug)).is_some() {
            return Err(format!("{board}.{plug} is joined already"));
        }
        if !parts.iter().any(|p| p.reference == part.reference) {
            parts.push(part);
        }
    }
    if parts.is_empty() {
        return Err("say which plug the new board goes to".to_owned());
    }
    // Parts of the other project are found too, as the plug may be a part of its own.
    let libraries = Libraries::for_project(project.parent().unwrap_or(&folder));
    let mut pairs = Vec::new();
    for part in parts {
        pairs.push(Pair { part, mate: mate(part, &libraries)?, reference: String::new() });
    }
    // Everything is worked out before the first file is written.
    let page = page::draw(member, board, &mut pairs, &libraries)?;
    let schematic = ecad_finish::create(&folder.join(name.trim()))?;
    let write = |path: &Path, text: String| std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()));
    write(&schematic, page.text)?;
    let path = schematic.with_extension("kicad_pcb");
    let old = project.with_extension("kicad_pcb");
    let read = (other.is_none() && old.is_file()).then(|| Board::open(&old).map_err(|e| e.to_string())).transpose()?;
    let old = other.or(read.as_ref());
    let Laid { board: new, mut notes, mut doubts, edge_gap } = board::lay(&schematic, &path, old, board, &pairs, size, &libraries)?;
    write(&path, new.doc.write(Default::default()))?;
    if let Some(gap) = edge_gap {
        let set = |json: &mut serde_json::Value| json["board"]["design_settings"]["rules"]["min_copper_edge_clearance"] = gap.into();
        ecad_project::change_file(&path, set).map_err(|e| e.to_string())?;
        notes.push(format!("The plugs come within {gap} mm of its edge as on {board}, so that is what its rules allow"));
    }
    notes.extend(page.notes);
    doubts.extend(pairs.iter().filter_map(|p| p.mate.doubt.clone()));
    let project = schematic.with_extension("kicad_pro");
    let name = product.add(file, &project, Some(name.trim()));
    for p in pairs {
        product.join(Link::new(End::new(board, &p.part.reference), End::new(&name, &p.reference), p.mate.by));
    }
    Ok(Begun { project, name, notes, doubts })
}
