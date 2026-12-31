//! What a board needs before its parts get their places.

use crate::fine::fit_chips;
use crate::ground::add_ground;
use crate::layers::{told, with_planes};
use ecad_board::{Board, EditError, Footprint, Layer};
use ecad_classes::{Plan, Scope, plan};
use ecad_geom::{MM, Pt, Rect};
use ecad_repeat::wholes;
use ecad_roles::{Drawn, Roles};
use ecad_rules::Rules;
use ecad_schematic::Design;
use ecad_sexpr::NodeId;
use ecad_shape::Places;
use ecad_shape::closed::board_area;
use ecad_stackup::{offer, with_layers};
use std::collections::HashSet;

/// A board that is ready for placing: with all its layers, and with ground if it has an outline.
pub struct Ready {
    pub board: Board,
    pub roles: Roles,
    /// How many copper layers it got and why, if that was open.
    pub layers: Option<String>,
    /// What its fast signals get. The board goes by it, but no file is written yet.
    pub signals: Plan,
    /// What was done for chips with close pins, and to pins that are too close for the mains or an isolation.
    pub rooms: Vec<String>,
    /// Nobody drew tracks on it.
    is_bare: bool,
    /// Whether that and nobody drew any areas of copper, so all of them are ours.
    pub gets_ground: bool,
}

/// Prepares a board. If `is_new`, all parts get a new place, so that the layers are open too unless
/// somebody drew an outline and said how the board is made. `wish` is the number of copper layers that a person wants, whatever we
/// think of it.
pub fn ready(
    mut board: Board,
    drawn: &Drawn,
    is_new: bool,
    wish: Option<usize>,
) -> Result<Ready, EditError> {
    let mut roles = Roles::with_hints(&board, drawn);
    let mut layers = None;
    let is_simple = board.layers.iter().filter(|l| l.layer.is_copper()).count() == 2;
    if is_new && is_simple && (wish.is_some() || !has_outline(&board) || !has_stack(&board)) {
        let offer = offer(&board, &roles);
        let taken = wish.map_or_else(|| offer.best().clone(), |n| offer.with(n));
        layers = Some(told(&offer, &taken));
        // A board of two layers may have come with what the person wants it to be made of.
        if taken.layers() > 2 || !has_stack(&board) {
            board = with_layers(&board, &taken);
            roles = Roles::with_hints(&board, drawn);
        }
    }
    let is_bare = is_bare(&board);
    let signals = if is_bare { plan(&board, Scope::Open) } else { Plan::default() };
    if !signals.is_empty() {
        signals.try_on(&mut board);
    }
    let sizes = if is_bare { fit_chips(&mut board, &roles) } else { None };
    let circuits = ecad_isolation::circuits(&board, &Roles::of(&board));
    let rooms = if is_bare { ecad_isolation::make_room(&mut board, &circuits)? } else { Vec::new() };
    if !rooms.is_empty() {
        roles = Roles::with_hints(&board, drawn);
    }
    let rooms = sizes.into_iter().chain(rooms.into_iter().map(|r| r.text)).collect();
    let gaps = ecad_isolation::gaps(&board, &circuits);
    if !gaps.is_empty() {
        gaps.try_on(&mut board);
    }
    let gets_ground = is_bare && board.zones.iter().all(|z| z.keepout.is_some());
    let mut ready = Ready { board, roles, layers, signals, rooms, is_bare, gets_ground };
    // If there is an outline already, the parts are placed for the planes that there will be.
    let mut board = ready.board.clone();
    ready.add_ground(&mut board)?;
    ready.board = board;
    Ok(ready)
}

impl Ready {
    /// Adds the ground to this board once its parts have their places, and with them its outline.
    pub fn add_ground(&self, board: &mut Board) -> Result<(), EditError> {
        if self.is_bare {
            add_ground(board, &self.roles)?;
            let rules = Rules::load(board, &Places::new(board));
            ecad_intent::join_strong_pads(board, &rules)?;
            ecad_isolation::free_areas(board)?;
        }
        Ok(())
    }
}

/// The board with its planes marked, if nobody began with the copper yet.
pub fn marked(board: Board) -> Board {
    let is_area = |z: &ecad_board::Zone| z.keepout.is_none();
    let has_copper = !is_bare(&board) || board.zones.iter().any(is_area);
    if has_copper { board } else { with_planes(&board).unwrap_or(board) }
}

/// The board with the title, date and revision of the schematic, if it has none of its own: what is printed on it and
/// its files for the factory say these.
pub fn titled(board: Board, design: &Design) -> Board {
    let filled = |all: &[(String, String)]| all.iter().any(|(_, v)| !v.trim().is_empty());
    let root = design.sheets.first().and_then(|s| design.pages.get(s.page)).map(|p| &p.1);
    let Some(page) = root.filter(|p| filled(&p.title_block) && !filled(&board.title_block)) else { return board };
    let mut doc = board.doc.clone();
    let root = doc.root();
    doc.remove_where(root, |doc, n| doc.head(n) == Some("title_block"));
    let from = page.doc.find(page.doc.root(), "title_block");
    let (Some(from), Some(before)) = (from, doc.find(root, "paper").or_else(|| doc.find(root, "general"))) else { return board };
    let block = doc.import(&page.doc, from);
    doc.insert_after(before, block);
    Board::open_as(&board.path, doc.write(Default::default())).unwrap_or(board)
}

/// Whether nobody has begun with a board: there are no tracks, and either no outline or no part that
/// was put into it. Circuits that came with their tracks and wait for a place count as parts.
pub fn is_open(board: &Board) -> bool {
    is_bare(board) && (!has_outline(board) || placed(board).is_empty())
}

/// Whether there are no tracks, but for those of finished circuits that wait for a place.
fn is_bare(board: &Board) -> bool {
    let copper = || board.tracks.iter().map(|t| t.node).chain(board.vias.iter().map(|v| v.node));
    copper().next().is_none() || {
        let waiting: HashSet<NodeId> = wholes(board, &Roles::of(board)).into_iter().flat_map(|w| w.others).collect();
        copper().all(|n| waiting.contains(&n))
    }
}

/// The board without its edge and without copper, to see how small it could be, and whether the edge was
/// a circle. Nothing if no edge was drawn, or if people have reasons for it that we can see: cutouts, an
/// edge that is locked or belongs to a part, or parts that are locked.
pub fn with_open_edge(board: &Board) -> Option<(Board, bool)> {
    let edge: Vec<&ecad_board::Shape> = board.shapes.iter().filter(|s| s.layers.contains(Layer::EDGE)).collect();
    let closed = board_area(board, 50_000);
    let is_given = edge.iter().any(|s| s.locked) || board.footprints.iter().any(|f| {
        f.locked || f.shapes.iter().any(|s| s.layers.contains(Layer::EDGE))
    });
    if edge.is_empty() || is_given || !closed.is_good || closed.area.rings().count() != 1 {
        return None;
    }
    let is_round = matches!(edge[..], [s] if matches!(s.geometry, ecad_board::Geometry::Circle { .. }));
    let tracks = board.tracks.iter().map(|t| t.node).chain(board.vias.iter().map(|v| v.node));
    let areas = board.zones.iter().filter(|z| z.keepout.is_none()).map(|z| z.node);
    let gone: Vec<NodeId> = edge.iter().map(|s| s.node).chain(tracks).chain(areas).collect();
    let mut open = board.clone();
    open.edit("Leave the edge open", |e| e.delete(&gone)).ok()?;
    Some((open, is_round))
}

/// The parts of a board that somebody put there: they are on it, locked, or have tracks. Without an
/// outline nobody can tell, so then it is all of them.
pub(crate) fn placed(board: &Board) -> HashSet<NodeId> {
    let all = board.footprints.iter();
    let closed = board_area(board, 50_000);
    if !has_outline(board) || !closed.is_good {
        return all.map(|f| f.node).collect();
    }
    let is_bare = board.tracks.is_empty() && board.vias.is_empty();
    if is_bare && ecad_update::wait(board) {
        return all.filter(|f| f.locked).map(|f| f.node).collect();
    }
    // Finished circuits beside the board have tracks, but no place.
    let waiting = if is_bare { Vec::new() } else { wholes(board, &Roles::of(board)) };
    let waiting: HashSet<NodeId> = waiting.iter().flat_map(|w| &w.parts).map(|&p| board.footprints[p].node).collect();
    let ends = board.tracks.iter().flat_map(|t| [t.start, t.end]).chain(board.vias.iter().map(|v| v.position));
    let ends: Vec<Pt> = ends.collect();
    let is_placed = |f: &&Footprint| {
        let pads = Rect::of(f.pads.iter().map(|p| p.position)).grown(MM / 10);
        f.pads.is_empty() || f.locked || f.pads.iter().any(|p| closed.area.contains(p.position)) || ends.iter().any(|p| pads.contains(*p))
    };
    all.filter(is_placed).map(|f| f.node).filter(|n| !waiting.contains(n)).collect()
}

fn has_outline(board: &Board) -> bool {
    board.shapes.iter().any(|s| s.layers.contains(Layer::EDGE))
}

fn has_stack(board: &Board) -> bool {
    ecad_board::has_chosen_stack(&board.doc)
}
