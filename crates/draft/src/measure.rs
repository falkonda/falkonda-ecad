//! Sizes that are drawn on a board: a line with arrows and what it measures. The program works out the
//! number, so that it is right again when the points are moved.

use ecad_board::{Board, Layer, PadKind, Units};
use ecad_edit::values::quoted;
use ecad_geom::{Arc, Geometry, Nm, Pt, Rect, format_mm, pt};

/// A size as it will be written on the board.
#[derive(Clone, PartialEq, Debug)]
pub enum Measure {
    /// From one point to the other, whatever way they lie. The line with the arrows is so far beside them,
    /// to the right of the way from the first to the second if above zero.
    Straight { a: Pt, b: Pt, beside: Nm },
    /// Only how far they are apart from left to right. The line is so far below the first one.
    Across { a: Pt, b: Pt, below: Nm },
    /// Only how far they are apart from top to bottom. The line is so far to the right of the first one.
    Down { a: Pt, b: Pt, right: Nm },
    /// Of a circle or an arc: its middle, a point on it, and where the number goes.
    Radius { middle: Pt, on: Pt, at: Pt },
    /// A cross in the middle of a circle, with arms as long.
    Middle { at: Pt, arm: Nm },
    /// Words with an arrow that points at something.
    Note { tip: Pt, at: Pt, words: String },
}

/// How sizes are written.
#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    pub layer: Layer,
    pub units: Units,
    /// Digits after the point. Zeroes at the end are left out.
    pub digits: usize,
    /// Of the letters.
    pub height: Nm,
}

impl Default for Look {
    fn default() -> Look {
        Look { layer: Layer::DWGS, units: Units::Mm, digits: 3, height: 1_000_000 }
    }
}

impl Look {
    /// On a layer that the board has, with letters that one can read when all of it is on a sheet of paper.
    pub fn for_board(board: &Board) -> Look {
        let (w, h) = board_edge(board).size();
        let tenth = 100_000;
        let height = i64::from(w.max(h)) / 100 / tenth * tenth;
        let is_there = |l: &Layer| board.layers.iter().any(|d| d.layer == *l);
        let usual = [Layer::DWGS, Layer::CMTS, Layer::F_FAB, Layer::F_SILK].into_iter().find(is_there);
        let layer = usual.unwrap_or(Layer::DWGS);
        Look { layer, height: height.clamp(1_000_000, 2_500_000) as Nm, ..Look::default() }
    }
}

fn xy(p: Pt) -> String {
    format!("{} {}", format_mm(p.x), format_mm(p.y))
}

fn long(p: Pt) -> f64 {
    f64::from(p.x).hypot(f64::from(p.y))
}

impl Measure {
    /// What one most likely wants to measure, with the line where the pointer is: above or below two points
    /// how far they are apart from left to right, beside them how far from top to bottom, and else the
    /// straight way.
    pub fn between(a: Pt, b: Pt, at: Pt) -> Option<Measure> {
        if a == b {
            return None;
        }
        let r = Rect::of([a, b]);
        let (is_level, is_upright) = (a.y == b.y, a.x == b.x);
        let (in_x, in_y) = (r.min.x <= at.x && at.x <= r.max.x, r.min.y <= at.y && at.y <= r.max.y);
        if is_level || !is_upright && in_x && !in_y {
            return Some(Measure::Across { a, b, below: at.y - a.y });
        }
        if is_upright || in_y && !in_x {
            return Some(Measure::Down { a, b, right: at.x - a.x });
        }
        let (along, to) = (b - a, at - a);
        let turn = f64::from(along.x) * f64::from(to.y) - f64::from(along.y) * f64::from(to.x);
        Some(Measure::Straight { a, b, beside: (turn / long(along)).round() as Nm })
    }

    /// How much it measures. `None` for what has no number.
    pub fn length(&self) -> Option<Nm> {
        Some(match *self {
            Measure::Straight { a, b, .. } => long(b - a).round() as Nm,
            Measure::Across { a, b, .. } => (b.x - a.x).abs(),
            Measure::Down { a, b, .. } => (b.y - a.y).abs(),
            Measure::Radius { middle, on, .. } => long(on - middle).round() as Nm,
            Measure::Middle { .. } | Measure::Note { .. } => return None,
        })
    }

    /// Whether it measures the same as another one, wherever the lines are.
    pub fn is_like(&self, other: &Measure) -> bool {
        let points = |m: &Measure| match *m {
            Measure::Straight { a, b, .. } => (0, a, b),
            Measure::Across { a, b, .. } => (1, pt(a.x, 0), pt(b.x, 0)),
            Measure::Down { a, b, .. } => (2, pt(0, a.y), pt(0, b.y)),
            Measure::Radius { middle, on, .. } => (3, middle, on),
            Measure::Middle { at, .. } => (4, at, at),
            Measure::Note { tip, at, .. } => (5, tip, at),
        };
        let ((k, a, b), (l, c, d)) = (points(self), points(other));
        k == l && ((a, b) == (c, d) || (a, b) == (d, c))
    }

    /// Writes it as in a board file.
    pub fn text(&self, look: &Look) -> String {
        let layer = quoted(&look.layer.name());
        // Lines as thick as the letters look best.
        let pen = format_mm((look.height * 3 / 20).max(1));
        let mm = |v: Nm| format_mm(v);
        let (kind, points, more, place) = match self {
            Measure::Straight { a, b, beside } => {
                ("aligned", [*a, *b], format!("(height {})", mm(*beside)), *a)
            }
            Measure::Across { a, b, below } => {
                ("orthogonal", [*a, *b], format!("(height {}) (orientation 0)", mm(*below)), *a)
            }
            Measure::Down { a, b, right } => {
                ("orthogonal", [*a, *b], format!("(height {}) (orientation 1)", mm(*right)), *a)
            }
            Measure::Radius { middle, on, at } => {
                // The line leaves the circle straight, and bends to the number then.
                let leader = (long(*at - *on) / 2.0).round() as Nm;
                ("radial", [*middle, *on], format!("(leader_length {})", mm(leader)), *at)
            }
            Measure::Middle { at, arm } => ("center", [*at, *at + pt(*arm, 0)], String::new(), *at),
            Measure::Note { tip, at, .. } => {
                // The line ends before the words, on their side.
                let toward = if at.x >= tip.x { -look.height } else { look.height };
                ("leader", [*tip, *at + pt(toward, 0)], String::new(), *at)
            }
        };
        let units = match look.units {
            Units::Inch => 0,
            Units::Mils => 1,
            _ => 2,
        };
        let (prefix, style, instead) = match self {
            Measure::Radius { .. } => ("R ", 1, String::new()),
            Measure::Note { words, .. } => ("", 0, format!(" (override_value {})", quoted(words))),
            _ => ("", 1, String::new()),
        };
        let format = format!(
            "(format (prefix {}) (suffix \"\") (units {units}) (units_format {style}) (precision {}){instead} \
             (suppress_zeroes yes))",
            quoted(prefix),
            look.digits.min(5)
        );
        let arrow = mm(look.height * 5 / 4);
        let how = match self {
            Measure::Middle { .. } => format!("(style (thickness {pen}) (arrow_length {arrow}) (text_position_mode 0) \
                 (extension_offset 0) (keep_text_aligned yes))"),
            Measure::Note { .. } => format!("(style (thickness {pen}) (arrow_length {arrow}) (text_position_mode 0) \
                 (arrow_direction outward) (text_frame 0) (extension_offset 0))"),
            Measure::Radius { .. } => format!("(style (thickness {pen}) (arrow_length {arrow}) (text_position_mode 0) \
                 (arrow_direction outward) (extension_offset 0.5) (keep_text_aligned yes))"),
            _ => format!("(style (thickness {pen}) (arrow_length {arrow}) (text_position_mode 0) \
                 (arrow_direction outward) (extension_height 0.58642) (extension_offset 0.5) (keep_text_aligned yes))"),
        };
        if matches!(self, Measure::Middle { .. }) {
            return format!("(dimension (type {kind}) (layer {layer}) (pts (xy {}) (xy {})) {how})", xy(points[0]), xy(points[1]));
        }
        let size = mm(look.height);
        let mirror = if look.layer.is_back() { " mirror" } else { "" };
        let justify = match self {
            Measure::Note { tip, at, .. } => {
                let side = if (at.x >= tip.x) != look.layer.is_back() { "left" } else { "right" };
                format!(" (justify {side}{mirror})")
            }
            _ if look.layer.is_back() => " (justify mirror)".to_owned(),
            _ => String::new(),
        };
        format!(
            "(dimension (type {kind}) (layer {layer}) (pts (xy {}) (xy {})) {more} {format} {how} \
             (gr_text {} (at {} 0) (layer {layer}) (effects (font (size {size} {size}) (thickness {pen})){justify})))",
            xy(points[0]),
            xy(points[1]),
            quoted(&self.says(look)),
            xy(place),
        )
    }

    /// What it says, as the number is written.
    pub fn says(&self, look: &Look) -> String {
        if let Measure::Note { words, .. } = self {
            return words.clone();
        }
        let Some(length) = self.length() else { return String::new() };
        let (value, unit) = match look.units {
            Units::Inch => (f64::from(length) / 25.4e6, "in"),
            Units::Mils => (f64::from(length) / 25.4e3, "mils"),
            _ => (f64::from(length) / 1e6, "mm"),
        };
        let mut value = format!("{value:.*}", look.digits.min(5));
        if value.contains('.') {
            value = value.trim_end_matches('0').trim_end_matches('.').to_owned();
        }
        let prefix = if matches!(self, Measure::Radius { .. }) { "R " } else { "" };
        format!("{prefix}{value} {unit}")
    }

    /// What one that is on the board measures.
    pub fn of(d: &ecad_board::Dimension) -> Option<Measure> {
        use ecad_board::DimensionKind::*;
        let (a, b) = (d.start, d.end);
        Some(match d.kind {
            Aligned { height } => Measure::Straight { a, b, beside: height },
            Orthogonal { height, vertical: false } => Measure::Across { a, b, below: height },
            Orthogonal { height, vertical: true } => Measure::Down { a, b, right: height },
            Radial { .. } => Measure::Radius { middle: a, on: b, at: d.text.position },
            Center => Measure::Middle { at: a, arm: long(b - a).round() as Nm },
            Leader { .. } => {
                Measure::Note { tip: a, at: d.text.position, words: d.format.instead.clone().unwrap_or_default() }
            }
        })
    }
}

/// Everything drawn on the edge of the board, also by parts such as plugs with a cut.
fn edge_lines(board: &Board) -> impl Iterator<Item = &ecad_board::Shape> {
    let of_parts = board.footprints.iter().flat_map(|f| &f.shapes);
    board.shapes.iter().chain(of_parts).filter(|s| s.layers.contains(Layer::EDGE))
}

/// How far the board goes, measured along the middle of its line, which is where it is cut.
pub fn board_edge(board: &Board) -> Rect {
    let around = |p: Pt, r: Nm| Rect { min: p - pt(r, r), max: p + pt(r, r) };
    edge_lines(board).fold(Rect::EMPTY, |all, s| {
        all.union(match &s.geometry {
            Geometry::Line(a, b) => Rect::of([*a, *b]),
            Geometry::Rect { a, b, angle, .. } => {
                let turned = |p: Pt| (p - *a).rotated(*angle) + *a;
                Rect::of([*a, *b, pt(a.x, b.y), pt(b.x, a.y)].map(turned))
            }
            Geometry::Circle { center, radius } => around(*center, *radius),
            Geometry::Arc(arc) => arc.bounds(),
            Geometry::Polygon(chain) => chain.bounds(),
            Geometry::Bezier(p) => Rect::of(*p),
            Geometry::Ellipse { center, major, minor, .. } => around(*center, *major.max(minor)),
        })
    })
}

/// The circle, arc or round hole whose line is nearest to a place and not further than `reach`. Gives its
/// middle and the point of the line that is next to the place.
pub fn circle_near(board: &Board, at: Pt, reach: f64) -> Option<(Pt, Pt)> {
    let shapes = board.shapes.iter().chain(board.footprints.iter().flat_map(|f| &f.shapes));
    let drawn = shapes.filter_map(|s| match &s.geometry {
        Geometry::Circle { center, radius } => Some((*center, *radius, None)),
        Geometry::Arc(arc) => arc.circle().map(|c| (c.center.round(), c.radius.round() as Nm, Some(*arc))),
        _ => None,
    });
    let holes = board.footprints.iter().flat_map(|f| &f.pads).filter_map(|p| {
        let d = p.drill.as_ref().filter(|d| d.size.x == d.size.y)?;
        Some((p.position, d.size.x / 2, None))
    });
    let near = drawn.chain(holes).filter_map(|(middle, radius, arc): (Pt, Nm, Option<Arc>)| {
        let out = at - middle;
        let far = long(out);
        let on = if far == 0.0 {
            middle + pt(radius, 0)
        } else {
            let k = f64::from(radius) / far;
            middle + pt((f64::from(out.x) * k).round() as Nm, (f64::from(out.y) * k).round() as Nm)
        };
        // Only the part of the circle that is drawn.
        let is_there = arc.is_none_or(|a| a.bounds().grown(1_000).contains(on));
        let off = (far - f64::from(radius)).abs();
        (is_there && off <= reach).then_some((off, middle, on))
    });
    near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, middle, on)| (middle, on))
}

/// The holes that a board is screwed down by.
fn screw_holes(board: &Board) -> Vec<Pt> {
    let mut all = Vec::new();
    for f in &board.footprints {
        let is_named = f.lib_id.contains("MountingHole") || f.lib_id.contains("Mounting_Hole");
        // Those of plugs and such have other pads beside them.
        let is_alone = f.pads.iter().all(|p| p.kind == PadKind::Mechanical) && f.pads.len() == 1;
        if !is_named && !is_alone {
            continue;
        }
        let holes = f.pads.iter().filter_map(|p| p.drill.as_ref().map(|d| (d.size.x.min(d.size.y), p.position)));
        // Large ones often have small vias around them.
        let largest = holes.max_by_key(|h| h.0).filter(|h| h.0 >= 1_500_000);
        all.extend(largest.map(|h| h.1));
    }
    all
}

/// The sizes that everybody asks for: how wide and how high the board is, and with `holes`
/// where its screws go, each from the lower left corner. Leaves out what the board says already.
pub fn board_sizes(board: &Board, holes: bool, look: &Look) -> Vec<Measure> {
    let edge = board_edge(board);
    if edge.is_empty() {
        return Vec::new();
    }
    let step = look.height * 3;
    let corner = pt(edge.min.x, edge.max.y);
    let mut all = Vec::new();
    let (mut below, mut left) = (step, step);
    if holes {
        let inside = |p: &Pt| edge.contains(*p);
        let holes: Vec<Pt> = screw_holes(board).into_iter().filter(inside).collect();
        // For each distance the hole that is nearest to the line, so that lines cross little.
        let mut xs: Vec<Pt> = holes.clone();
        xs.sort_by_key(|p| (p.x, -p.y));
        xs.dedup_by_key(|p| p.x);
        for p in xs.into_iter().filter(|p| p.x != edge.min.x && p.x != edge.max.x) {
            all.push(Measure::Across { a: corner, b: p, below });
            below += step;
        }
        let mut ys = holes;
        ys.sort_by_key(|p| (-p.y, p.x));
        ys.dedup_by_key(|p| p.y);
        for p in ys.into_iter().filter(|p| p.y != edge.min.y && p.y != edge.max.y) {
            all.push(Measure::Down { a: corner, b: p, right: -left });
            left += step;
        }
    }
    all.push(Measure::Across { a: corner, b: edge.max, below });
    all.push(Measure::Down { a: corner, b: edge.min, right: -left });
    let there: Vec<Measure> = board.dimensions.iter().filter_map(Measure::of).collect();
    all.retain(|m| !there.iter().any(|t| t.is_like(m)));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_says_what_is_measured() {
        let (a, b) = (pt(0, 0), pt(30, 40));
        assert_eq!(Measure::between(a, b, pt(10, -5)), Some(Measure::Across { a, b, below: -5 }));
        assert_eq!(Measure::between(a, b, pt(50, 20)), Some(Measure::Down { a, b, right: 50 }));
        assert_eq!(Measure::between(a, b, pt(40, 50)).unwrap().length(), Some(50));
        // Points beside each other have only one distance.
        let b = pt(30, 0);
        assert_eq!(Measure::between(a, b, pt(90, 7)), Some(Measure::Across { a, b, below: 7 }));
        assert_eq!(Measure::between(a, a, b), None);
    }

    #[test]
    fn numbers_are_short() {
        let m = Measure::Across { a: pt(0, 0), b: pt(25_400_000, 0), below: 1 };
        let says = |units| m.says(&Look { units, ..Look::default() });
        assert_eq!([says(Units::Mm), says(Units::Inch), says(Units::Mils)], ["25.4 mm", "1 in", "1000 mils"]);
    }
}
