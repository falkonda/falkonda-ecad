//! Sizes that go along when what they measure is moved. A file only says where a size begins and ends, not at
//! what. So before a change this looks what lies there, and afterwards where that has gone.

use crate::measure::board_edge;
use ecad_board::{Board, Dimension, DimensionKind, EditError, Layer, TextPlace};
use ecad_edit::values::{set_point, set_value};
use ecad_geom::{Geometry, Nm, Pt, Rect, format_mm, pt};
use ecad_scene::DimensionDrawing;
use ecad_sexpr::NodeId;

/// So far off a point still counts as the same one: files of old programs are rounded.
const SAME: Nm = 1_000;

/// What the end of a size lies on, by ids, as a changed board may be another file.
#[derive(Clone, PartialEq, Debug)]
enum On {
    /// The middle of a pad or hole: the part, and which of its pads.
    Pad(String, usize),
    /// A corner of the box around the board: right and bottom are `true`.
    Corner(bool, bool),
    /// A point of something drawn on the board.
    Drawn(String, usize),
    Via(String),
    /// The same for what a part has drawn.
    OfPart(String, usize, usize),
    /// Where a part is held.
    Part(String),
}

/// One size, as it was.
#[derive(Clone, Debug)]
struct Held {
    id: String,
    start: Pt,
    end: Pt,
    /// What the ends lie on, and where that was.
    on: [Option<(On, Pt)>; 2],
    /// How large the circle was that it measures.
    radius: Option<Nm>,
}

/// What the sizes of a board lie on. Made before a change.
#[derive(Clone, Debug, Default)]
pub struct Follow(Vec<Held>);

/// The points of a drawing that one measures from, always in the same order.
fn points(g: &Geometry) -> Vec<Pt> {
    match g {
        Geometry::Line(a, b) => vec![*a, *b],
        Geometry::Rect { a, b, angle, .. } => {
            let turned = |p: Pt| (p - *a).rotated(*angle) + *a;
            [*a, pt(b.x, a.y), *b, pt(a.x, b.y)].map(turned).to_vec()
        }
        Geometry::Circle { center, .. } | Geometry::Ellipse { center, .. } => vec![*center],
        Geometry::Arc(arc) => {
            let mut all = vec![arc.start, arc.end];
            all.extend(arc.circle().map(|c| c.center.round()));
            all
        }
        Geometry::Polygon(chain) => chain.points().to_vec(),
        Geometry::Bezier(p) => vec![p[0], p[3]],
    }
}

fn is_same(a: Pt, b: Pt) -> bool {
    (i64::from(a.x) - i64::from(b.x)).abs() <= i64::from(SAME) && (i64::from(a.y) - i64::from(b.y)).abs() <= i64::from(SAME)
}

fn id(board: &Board, node: NodeId) -> Option<String> {
    board.id_of(node).filter(|id| !id.is_empty()).map(str::to_owned)
}

fn corner(edge: Rect, right: bool, bottom: bool) -> Pt {
    pt(if right { edge.max.x } else { edge.min.x }, if bottom { edge.max.y } else { edge.min.y })
}

/// The radius of a circle or round hole.
fn radius(board: &Board, on: &On) -> Option<Nm> {
    let of = |g: &Geometry| match g {
        Geometry::Circle { radius, .. } => Some(*radius),
        Geometry::Arc(arc) => arc.circle().map(|c| c.radius.round() as Nm),
        _ => None,
    };
    let part = |name: &String| board.footprints.iter().find(|f| board.id_of(f.node) == Some(name));
    match on {
        On::Pad(f, i) => Some(part(f)?.pads.get(*i)?.drill.as_ref()?.size.x / 2),
        On::Drawn(s, _) => of(&board.shapes.iter().find(|x| board.id_of(x.node) == Some(s))?.geometry),
        On::OfPart(f, i, _) => of(&part(f)?.shapes.get(*i)?.geometry),
        _ => None,
    }
}

/// What lies at a place, what one most likely means first.
fn what_is_at(board: &Board, edge: Rect, at: Pt) -> Option<(On, Pt)> {
    let parts = || board.footprints.iter().filter_map(|f| Some((id(board, f.node)?, f)));
    let first = |all: Vec<Pt>| all.into_iter().enumerate().find(|(_, p)| is_same(*p, at));
    for (name, f) in parts() {
        if let Some((i, p)) = first(f.pads.iter().map(|p| p.position).collect()) {
            return Some((On::Pad(name, i), p));
        }
    }
    if !edge.is_empty() {
        for (right, bottom) in [(false, false), (true, false), (false, true), (true, true)] {
            let p = corner(edge, right, bottom);
            if is_same(p, at) {
                return Some((On::Corner(right, bottom), p));
            }
        }
    }
    for s in &board.shapes {
        if let Some((i, p)) = first(points(&s.geometry)) {
            return Some((On::Drawn(id(board, s.node)?, i), p));
        }
    }
    if let Some(v) = board.vias.iter().find(|v| is_same(v.position, at)) {
        return Some((On::Via(id(board, v.node)?), v.position));
    }
    for (name, f) in parts() {
        for (s, shape) in f.shapes.iter().enumerate() {
            if let Some((i, p)) = first(points(&shape.geometry)) {
                return Some((On::OfPart(name, s, i), p));
            }
        }
        if is_same(f.transform.translate, at) {
            return Some((On::Part(name), f.transform.translate));
        }
    }
    None
}

/// Where something is now. `None` if it is gone.
fn place_of(board: &Board, edge: Rect, on: &On) -> Option<Pt> {
    let part = |name: &String| board.footprints.iter().find(|f| board.id_of(f.node) == Some(name));
    match on {
        On::Pad(f, i) => part(f)?.pads.get(*i).map(|p| p.position),
        On::Corner(right, bottom) => (!edge.is_empty()).then(|| corner(edge, *right, *bottom)),
        On::Drawn(s, i) => {
            let shape = board.shapes.iter().find(|x| board.id_of(x.node) == Some(s))?;
            points(&shape.geometry).get(*i).copied()
        }
        On::Via(v) => board.vias.iter().find(|x| board.id_of(x.node) == Some(v)).map(|v| v.position),
        On::OfPart(f, s, i) => points(&part(f)?.shapes.get(*s)?.geometry).get(*i).copied(),
        On::Part(f) => part(f).map(|f| f.transform.translate),
    }
}

impl Follow {
    /// To be made before a change. Costs next to nothing on a board without sizes.
    pub fn new(board: &Board) -> Follow {
        if board.dimensions.is_empty() {
            return Follow::default();
        }
        let edge = board_edge(board);
        let held = |d: &Dimension| {
            // The other end of these is not at anything: it is where the words are, or on the circle.
            let is_single = matches!(d.kind, DimensionKind::Leader { .. } | DimensionKind::Radial { .. } | DimensionKind::Center);
            let start = what_is_at(board, edge, d.start);
            let end = if is_single { None } else { what_is_at(board, edge, d.end) };
            let far = (d.end - d.start).vec().length().round() as Nm;
            let radius = start.as_ref().and_then(|(on, _)| radius(board, on));
            let radius = radius.filter(|r| matches!(d.kind, DimensionKind::Radial { .. }) && (r - far).abs() <= SAME);
            let is_held = start.is_some() || end.is_some();
            is_held.then_some(Held { id: id(board, d.node)?, start: d.start, end: d.end, on: [start, end], radius })
        };
        Follow(board.dimensions.iter().filter_map(held).collect())
    }

    /// Takes the sizes along after the change, as a part of it that is undone with it. Those that the change
    /// moved itself stay as they are now. Gives how many went along.
    pub fn go(&self, board: &mut Board, label: &str) -> Result<usize, EditError> {
        if self.0.is_empty() {
            return Ok(0);
        }
        let edge = board_edge(board);
        let mut moved: Vec<(Dimension, [Pt; 2])> = Vec::new();
        for held in &self.0 {
            let now = board.dimensions.iter().find(|d| board.id_of(d.node) == Some(&held.id));
            let Some(d) = now.filter(|d| (d.start, d.end) == (held.start, held.end)) else { continue };
            let by = [0, 1].map(|i| {
                let (on, was) = held.on[i].as_ref()?;
                place_of(board, edge, on).map(|now| now - *was)
            });
            let ratio = held.radius.and_then(|was| {
                let (on, _) = held.on[0].as_ref()?;
                let now = radius(board, on).filter(|now| *now > 0)?;
                Some(f64::from(now) / f64::from(was))
            });
            let new = gone_along(d, by, ratio.unwrap_or(1.0));
            if (new.start, new.end) != (d.start, d.end) {
                moved.push((new, [d.start, d.end]));
            }
        }
        // Two ends at one place would be nothing to see.
        moved.retain(|(d, _)| d.start != d.end);
        if moved.is_empty() {
            return Ok(0);
        }
        board.edit_along(label, |e| moved.iter().try_for_each(|(d, _)| write(e, d)))?;
        Ok(moved.len())
    }
}

/// The sizes that go along while something is dragged, before the board is changed.
#[derive(Clone, Debug, Default)]
pub struct Dragged(Vec<(Dimension, [bool; 2])>);

impl Dragged {
    /// Those that measure one of these things, and are not moved themselves.
    pub fn new(board: &Board, moved: &[NodeId]) -> Dragged {
        let ids: Vec<&str> = moved.iter().filter_map(|n| board.id_of(*n)).collect();
        let mut edge = board.shapes.iter().filter(|s| s.layers.contains(Layer::EDGE)).peekable();
        let is_whole = edge.peek().is_some() && edge.all(|s| moved.contains(&s.node));
        let goes = |on: &Option<(On, Pt)>| match on {
            Some((On::Pad(id, _) | On::Drawn(id, _) | On::Via(id) | On::OfPart(id, ..) | On::Part(id), _)) => {
                ids.contains(&id.as_str())
            }
            Some((On::Corner(..), _)) => is_whole,
            None => false,
        };
        let of = |held: &Held| {
            let ends = [goes(&held.on[0]), goes(&held.on[1])];
            let d = board.dimensions.iter().find(|d| board.id_of(d.node) == Some(&held.id))?;
            (ends != [false; 2] && !moved.contains(&d.node)).then(|| (d.clone(), ends))
        };
        Dragged(Follow::new(board).0.iter().filter_map(of).collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn nodes(&self) -> impl Iterator<Item = NodeId> {
        self.0.iter().map(|(d, _)| d.node)
    }

    /// How they look with the things somewhere else. `way` says where a point of them is then.
    pub fn at(&self, way: impl Fn(Pt) -> Pt) -> Vec<Dimension> {
        let by = |goes: bool, p: Pt| goes.then(|| way(p) - p);
        self.0.iter().map(|(d, [a, b])| gone_along(d, [by(*a, d.start), by(*b, d.end)], 1.0)).collect()
    }
}

/// A size whose ends have moved.
fn gone_along(d: &Dimension, [first, second]: [Option<Pt>; 2], ratio: f64) -> Dimension {
    let none = pt(0, 0);
    let mut new = d.clone();
    let a = first.unwrap_or(none);
    match &mut new.kind {
        // The arrow still points at it. The words stay where there is room for them.
        DimensionKind::Leader { .. } => new.start = d.start + a,
        DimensionKind::Radial { .. } | DimensionKind::Center => {
            new.start = d.start + a;
            let arm = (d.end - d.start).vec().scaled(ratio).round();
            new.end = new.start + arm;
            new.text.position = d.text.position + (new.end - d.end);
        }
        kind => {
            let b = second.unwrap_or(none);
            (new.start, new.end) = (d.start + a, d.end + b);
            if let DimensionKind::Orthogonal { height, vertical } = kind {
                // The line goes with the end that is nearer to it, such as with the edge of the board that it
                // stands beside, and not with a part in the middle.
                let across = |p: Pt| if *vertical { p.x } else { p.y };
                let line = across(d.start) + *height;
                let is_of_end = (line - across(d.end)).abs() < height.abs();
                let by = if is_of_end { across(b) } else { across(a) };
                *height = line + by - across(new.start);
            }
            if d.text_place == TextPlace::Manual {
                new.text.position = d.text.position + pt((a.x + b.x) / 2, (a.y + b.y) / 2);
            }
        }
    }
    new
}

fn write(e: &mut ecad_board::Edit, d: &Dimension) -> Result<(), EditError> {
    // Others read the words and their place from the file, though KiCad works them out again.
    let drawn = DimensionDrawing::new(d, str::to_owned).text;
    let has_text = d.text.node != d.node;
    e.change(d.node, |doc| {
        let ends: Vec<NodeId> = doc.find(d.node, "pts").map(|p| doc.find_all(p, "xy").collect()).unwrap_or_default();
        for (node, p) in ends.into_iter().zip([d.start, d.end]) {
            set_point(doc, node, p);
        }
        if let DimensionKind::Aligned { height } | DimensionKind::Orthogonal { height, .. } = d.kind {
            set_value(doc, d.node, "height", &format_mm(height))?;
        }
        if has_text {
            if let Some(at) = doc.find(d.text.node, "at") {
                set_point(doc, at, drawn.position);
            }
            if let Some(words) = doc.arg(d.text.node, 0) {
                doc.set_str(words, &drawn.text);
            }
        }
        Ok(())
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Look, Measure, board_sizes};
    use ecad_geom::Angle;

    fn mm(x: i32, y: i32) -> Pt {
        pt(x * 1_000_000, y * 1_000_000)
    }

    const BOARD: &str = r#"(kicad_pcb (version 20260710) (generator "test")
      (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (17 "Dwgs.User" user) (25 "Edge.Cuts" user))
      (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "e"))
      (gr_circle (center 40 20) (end 45 20) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "c"))
      (footprint "R" (layer "F.Cu") (uuid "r") (at 10 10)
        (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (uuid "r1"))
        (pad "2" smd rect (at 5 0) (size 1 1) (layers "F.Cu") (uuid "r2"))))"#;

    fn with(all: &[Measure]) -> Board {
        let mut board = Board::parse(BOARD).unwrap();
        board
            .edit("Write", |e| all.iter().try_for_each(|m| e.add(&m.text(&Look::default())).map(drop)))
            .unwrap();
        board
    }

    fn sizes(board: &Board) -> Vec<Measure> {
        board.dimensions.iter().filter_map(Measure::of).collect()
    }

    /// Changes something with its sizes in one step.
    fn change(board: &mut Board, f: impl FnOnce(&mut ecad_board::Edit) -> Result<(), EditError>) -> usize {
        let follow = Follow::new(board);
        board.edit("Move", f).unwrap();
        follow.go(board, "Move").unwrap()
    }

    #[test]
    fn a_size_goes_with_the_part_and_its_line_stays_at_the_edge() {
        // From the edge to a pad, with the line below the board.
        let mut b = with(&[Measure::Across { a: mm(0, 40), b: mm(10, 10), below: 5_000_000 }]);
        let was = b.doc.write(Default::default());
        let part = b.footprints[0].node;
        assert_eq!(change(&mut b, |e| e.translate(&[part], mm(3, -4))), 1);
        assert_eq!(sizes(&b), [Measure::Across { a: mm(0, 40), b: mm(13, 6), below: 5_000_000 }]);
        assert!(b.doc.write(Default::default()).contains("\"13 mm\""), "{}", b.doc.write(Default::default()));
        b.undo();
        assert_eq!(b.doc.write(Default::default()), was, "one step for both");
        // The other way round.
        let mut b = with(&[Measure::Across { a: mm(10, 10), b: mm(0, 40), below: 35_000_000 }]);
        let part = b.footprints[0].node;
        change(&mut b, |e| e.translate(&[part], mm(3, -4)));
        assert_eq!(sizes(&b), [Measure::Across { a: mm(13, 6), b: mm(0, 40), below: 39_000_000 }]);
    }

    #[test]
    fn a_part_takes_its_own_sizes_with_it_also_when_it_is_turned() {
        let mut b = with(&[Measure::Straight { a: mm(10, 10), b: mm(15, 10), beside: -2_000_000 }]);
        let part = b.footprints[0].node;
        change(&mut b, |e| e.rotate(&[part], mm(10, 10), Angle(90.0)));
        assert_eq!(sizes(&b), [Measure::Straight { a: mm(10, 10), b: mm(10, 5), beside: -2_000_000 }]);
    }

    #[test]
    fn a_drag_shows_what_comes_out() {
        let mut b = with(&[
            Measure::Across { a: mm(0, 40), b: mm(10, 10), below: 5_000_000 },
            Measure::Straight { a: mm(0, 0), b: mm(60, 0), beside: 3_000_000 },
        ]);
        let part = b.footprints[0].node;
        let dragged = Dragged::new(&b, &[part]);
        assert_eq!(dragged.nodes().collect::<Vec<_>>(), [b.dimensions[0].node]);
        let shown = dragged.at(|p| p + mm(3, -4));
        change(&mut b, |e| e.translate(&[part], mm(3, -4)));
        assert_eq!(Measure::of(&shown[0]), Measure::of(&b.dimensions[0]));
    }

    #[test]
    fn the_sizes_of_a_board_grow_with_it() {
        let mut b = Board::parse(BOARD).unwrap();
        let all = board_sizes(&b, false, &Look::default());
        b = with(&all);
        let edge = b.shapes[0].node;
        // Another outline, as a drawing of its own.
        let new = r#"(gr_rect (start 0 0) (end 80 50) (stroke (width 0.1) (type solid)) (fill no) (layer "Edge.Cuts") (uuid "new"))"#;
        assert_eq!(change(&mut b, |e| e.delete(&[edge]).and_then(|()| e.add(new)).map(drop)), 2);
        assert_eq!(sizes(&b), board_sizes(&Board::parse(BOARD.replace("end 60 40", "end 80 50")).unwrap(), false, &Look::default()));
    }

    #[test]
    fn a_radius_and_a_note_go_along() {
        let note = Measure::Note { tip: mm(15, 10), at: mm(30, 5), words: "Hot".into() };
        let mut b = with(&[Measure::Radius { middle: mm(40, 20), on: mm(40, 15), at: mm(42, 8) }, note]);
        let (circle, part) = (b.shapes[1].node, b.footprints[0].node);
        change(&mut b, |e| {
            e.translate(&[part], mm(0, 2))?;
            e.change(circle, |doc| set_value(doc, circle, "end", "42 20"))?
        });
        assert_eq!(sizes(&b)[0], Measure::Radius { middle: mm(40, 20), on: mm(40, 18), at: mm(42, 11) });
        assert_eq!(sizes(&b)[1], Measure::Note { tip: mm(15, 12), at: mm(30, 5), words: "Hot".into() });
    }

    #[test]
    fn a_size_that_is_moved_itself_stays_there() {
        let mut b = with(&[Measure::Straight { a: mm(10, 10), b: mm(15, 10), beside: -2_000_000 }]);
        let (size, part) = (b.dimensions[0].node, b.footprints[0].node);
        assert_eq!(change(&mut b, |e| e.translate(&[size, part], mm(1, 1))), 0);
        assert_eq!(sizes(&b), [Measure::Straight { a: mm(11, 11), b: mm(16, 11), beside: -2_000_000 }]);
        // What is deleted takes nothing with it.
        assert_eq!(change(&mut b, |e| e.delete(&[part])), 0);
        assert_eq!(b.dimensions.len(), 1);
    }
}
