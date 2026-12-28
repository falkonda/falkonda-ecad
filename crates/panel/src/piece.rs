//! What a panel has to know about the board that is copied: its shape, and what lies near its edge.

use ecad_board::{Board, Layer};
use ecad_geom::{MM, Nm, Pt, Rect, pt};
use ecad_poly::{Fit, PolySet, Segment, edges};
use ecad_shape::closed::board_area;
use ecad_shape::polygon::{Curves, outline};

/// How far curves of the edge may be off.
const EXACT: Nm = 2_000;
/// The same for copper, which only has to keep away.
const CURVES: Curves = Curves { max_error: 10_000, fit: Fit::Outside };
/// Copper further from the edge than this is in nobody's way.
const NEAR: Nm = 2 * MM;

/// The sides of a board.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Top, Side::Bottom];

    /// Whether one goes along it from top to bottom.
    pub fn is_upright(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

pub(crate) struct Piece {
    pub area: PolySet,
    pub bounds: Rect,
    /// How far parts stand out over each side, in the order of [`Side::ALL`].
    pub over: [Nm; 4],
    pub thickness: Nm,
    /// Copper and holes near the edge.
    copper: Vec<(Rect, PolySet)>,
    parts: Vec<Rect>,
}

impl Piece {
    pub fn of(board: &Board) -> Result<Piece, String> {
        let closed = board_area(board, EXACT);
        if closed.area.is_empty() || !closed.is_good {
            return Err("The board has no closed outline yet, so nobody can say where one copy ends".to_owned());
        }
        let area = closed.area;
        let bounds = area.bounds();
        let inner = Rect { min: bounds.min + pt(NEAR, NEAR), max: bounds.max - pt(NEAR, NEAR) };
        // Boards that are not rectangles have an edge further in, so there all of it counts.
        let is_box = is_box(&area, bounds);
        let mut copper = Vec::new();
        let mut add = |set: PolySet| {
            let b = set.bounds();
            if !set.is_empty() && !(is_box && inner.contains(b.min) && inner.contains(b.max)) {
                copper.push((b, set));
            }
        };
        for t in &board.tracks {
            add(match t.arc() {
                Some(arc) => CURVES.arc(&arc, t.width),
                None => CURVES.track(t.start, t.end, t.width),
            });
        }
        for v in &board.vias {
            add(CURVES.circle(v.position, v.size_on(v.top).max(v.size_on(v.bottom)) / 2));
        }
        for z in &board.zones {
            z.fills.iter().for_each(|f| add(outline(std::slice::from_ref(&f.outline))));
        }
        let shapes = board.shapes.iter().chain(board.footprints.iter().flat_map(|f| &f.shapes));
        for s in shapes.filter(|s| s.layers.iter().any(Layer::is_copper)) {
            add(CURVES.drawing(&s.geometry, s.width, s.fill != ecad_board::Fill::None, 0));
        }
        let mut parts = Vec::new();
        for f in &board.footprints {
            let mut body = Rect::EMPTY;
            for p in &f.pads {
                for layer in p.layers.iter().filter(|l| l.is_copper()) {
                    let pad = CURVES.pad(p, p.stack.on(layer), 0);
                    body = body.union(pad.bounds());
                    add(pad);
                }
                if let Some(d) = p.drill.as_ref() {
                    add(CURVES.circle(p.position, d.size.x.max(d.size.y) / 2));
                }
            }
            for s in f.shapes.iter().filter(|s| [Layer::F_FAB, Layer::B_FAB].iter().any(|&l| s.layers.contains(l))) {
                body = body.union(CURVES.drawing(&s.geometry, 0, false, 0).bounds()).union(points(&s.geometry));
            }
            if !body.is_empty() {
                parts.push(body);
            }
        }
        let all = parts.iter().fold(bounds, |a, b| a.union(*b));
        let over = [bounds.min.x - all.min.x, all.max.x - bounds.max.x, bounds.min.y - all.min.y, all.max.y - bounds.max.y];
        Ok(Piece { area, bounds, over, thickness: board.thickness, copper, parts })
    }

    pub fn size(&self) -> Pt {
        self.bounds.max - self.bounds.min
    }

    /// Whether it is a rectangle, with nothing but holes inside of it.
    pub fn is_box(&self) -> bool {
        is_box(&self.area, self.bounds)
    }

    pub fn length(&self, side: Side) -> Nm {
        if side.is_upright() { self.size().y } else { self.size().x }
    }

    /// The ends of a side of the box around it.
    fn line(&self, side: Side) -> (Pt, Pt) {
        let Rect { min, max } = self.bounds;
        match side {
            Side::Left => (min, pt(min.x, max.y)),
            Side::Right => (pt(max.x, min.y), max),
            Side::Top => (min, pt(max.x, min.y)),
            Side::Bottom => (pt(min.x, max.y), max),
        }
    }

    /// How near copper comes to a whole side.
    pub fn copper_to(&self, side: Side) -> Nm {
        let (a, b) = self.line(side);
        self.copper_near(a, b, NEAR)
    }

    /// How near copper comes to a line, up to `most`.
    fn copper_near(&self, a: Pt, b: Pt, most: Nm) -> Nm {
        let room = Rect::of([a, b]).grown(most);
        let line = Segment { a, b };
        let far = self.copper.iter().filter(|c| c.0.touches(&room)).map(|c| c.1.distance_sq(&line)).min();
        far.map_or(most, |d| ((d as f64).sqrt() as Nm).min(most))
    }

    /// How far in the edge begins at a place along a side, counted from the box around the board.
    fn depth(&self, side: Side, along: Nm) -> Option<Nm> {
        let mut least: Option<Nm> = None;
        for ring in self.area.polygons.iter().map(|p| &p.outline) {
            for e in edges(ring) {
                let (a, b) = if side.is_upright() { (flip(e.a), flip(e.b)) } else { (e.a, e.b) };
                let at = self.bounds.min + pt(along, along);
                let at = if side.is_upright() { at.y } else { at.x };
                if a.x == b.x || at < a.x.min(b.x) || at > a.x.max(b.x) {
                    continue;
                }
                let part = f64::from(at - a.x) / f64::from(b.x - a.x);
                let y = a.y + (f64::from(b.y - a.y) * part).round() as Nm;
                let deep = match side {
                    Side::Left => y - self.bounds.min.x,
                    Side::Right => self.bounds.max.x - y,
                    Side::Top => y - self.bounds.min.y,
                    Side::Bottom => self.bounds.max.y - y,
                };
                least = Some(least.map_or(deep, |l| l.min(deep)));
            }
        }
        least
    }

    /// Whether a bridge can hold the board there: the edge is straight, and no copper or part is near. Gives how
    /// far in the edge is. `into` is how deep the holes reach into the board.
    pub fn holds(&self, side: Side, along: Nm, width: Nm, into: Nm, deepest: Nm) -> Option<Nm> {
        let samples = [-4, -2, 0, 2, 4].map(|n| self.depth(side, along + width / 8 * n));
        let [Some(a), Some(b), Some(c), Some(d), Some(e)] = samples else { return None };
        let (least, most) = ([a, b, c, d, e].into_iter().min()?, [a, b, c, d, e].into_iter().max()?);
        if most - least > MM * 3 / 10 || most > deepest {
            return None;
        }
        let place = |x: Nm, deep: Nm| {
            let Rect { min, max } = self.bounds;
            match side {
                Side::Left => pt(min.x + deep, min.y + x),
                Side::Right => pt(max.x - deep, min.y + x),
                Side::Top => pt(min.x + x, min.y + deep),
                Side::Bottom => pt(min.x + x, max.y - deep),
            }
        };
        let (from, to) = (along - width / 2, along + width / 2);
        if self.copper_near(place(from, c), place(to, c), NEAR) < into + FROM_HOLE {
            return None;
        }
        // Boards bend where they break, and parts there crack.
        let strip = Rect::of([place(from, -20 * MM), place(to, c + MM)]);
        (!self.parts.iter().any(|p| p.touches(&strip))).then_some(c)
    }
}

/// Between a hole of a bridge and copper.
const FROM_HOLE: Nm = MM / 4;

fn flip(p: Pt) -> Pt {
    pt(p.y, p.x)
}

fn is_box(area: &PolySet, b: Rect) -> bool {
    let (w, h) = b.size();
    let whole: f64 = area.polygons.iter().map(|p| ecad_poly::ring_area(&p.outline).abs()).sum();
    // Less than a hundredth of a square millimetre is a matter of rounding.
    (w as f64 * h as f64 - whole).abs() < 1e10
}

/// Lines without width have no area.
fn points(g: &ecad_board::Geometry) -> Rect {
    match g {
        ecad_board::Geometry::Line(a, b) => Rect::of([*a, *b]),
        ecad_board::Geometry::Rect { a, b, .. } => Rect::of([*a, *b]),
        _ => Rect::EMPTY,
    }
}
