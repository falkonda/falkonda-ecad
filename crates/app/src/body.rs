//! The board itself, as it lies below everything that is on it.

use ecad_board::Board;
use ecad_scene::{Ink, Scene, Surface, build_areas};

pub(crate) const BODY: Surface = Surface::Ink(Ink::BodyFill, None);
/// How far a straight line may be off from a curve of the edge.
const OFF: i32 = 5_000;

/// Nothing while the edge isn't closed, as there is no inside then.
pub(crate) fn scene(board: &Board) -> Option<Scene> {
    let closed = ecad_shape::closed::board_area(board, OFF);
    if closed.area.is_empty() || !closed.is_good {
        return None;
    }
    let areas = closed.area.polygons.iter().map(|p| {
        let mut points = p.outline.clone();
        let mut holes = Vec::new();
        for hole in &p.holes {
            holes.push(points.len() as u32);
            points.extend(hole.iter().copied());
        }
        (points, holes)
    });
    Some(build_areas(BODY, areas))
}
