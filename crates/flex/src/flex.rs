//! What a board says about its flexible parts.

use crate::limits::{Limits, limits};
use crate::names::{Free, Material, Meaning, Way, read, write};
use crate::sheets::{Layup, Sheet, is_all_film, sheets};
use ecad_board::{Board, Layer, LayerSet, Zone};
use ecad_geom::{Nm, Pt, Rect, Vec2};
use ecad_poly::{PolySet, Ring};
use ecad_sexpr::NodeId;

/// Straight pieces stay this close to curves.
pub(crate) const ERROR: Nm = 5_000;

/// An area where only some of the copper layers go on.
#[derive(Clone, Debug)]
pub struct Area {
    /// The rule area, or `None` for a board that is flexible all over.
    pub node: Option<NodeId>,
    pub number: u32,
    /// As it is drawn, which may be more than the board has there.
    pub drawn: PolySet,
    /// The part of the board that is in it.
    pub area: PolySet,
    /// The copper layers that go on, from the front to the back.
    pub kept: Vec<Layer>,
    /// `None` if the board does not have such layers.
    pub layup: Option<Layup>,
}

impl Area {
    pub fn name(&self) -> String {
        if self.node.is_none() { "The board".to_owned() } else { write(self.number, &Meaning::Area) }
    }

    /// How sharp it may be bent. `None` if nobody knows how thick it is.
    pub fn limits(&self, moves: bool) -> Option<Limits> {
        Some(limits(self.kept.len(), self.layup.as_ref()?.thickness, moves))
    }
}

/// A strip that is curved when the board is folded.
#[derive(Clone, Debug)]
pub struct Bend {
    pub node: NodeId,
    pub number: u32,
    pub way: Way,
    /// The line in the middle of the strip, from one side of the flexible part to the other.
    pub line: [Pt; 2],
    pub drawn: Ring,
    /// In which of [`Flex::areas`] it is. `None` if in none.
    pub area: Option<usize>,
    /// What the radius comes to if the board does not say it.
    pub radius: Nm,
    /// How much of the board it takes, across the line.
    pub width: Nm,
}

impl Bend {
    pub fn name(&self) -> String {
        format!("Bend {}", self.number)
    }

    /// Along the line and across it, each of length 1. Across points to the right of the line, as the board lies
    /// in its file.
    pub(crate) fn ways(&self) -> [Vec2; 2] {
        let along = self.line[1].vec() - self.line[0].vec();
        let along = along.scaled(1.0 / along.length().max(1.0));
        [along, Vec2::new(-along.y, along.x)]
    }

    /// The strip for the width that it needs.
    pub(crate) fn strip(&self) -> Ring {
        strip(self.line, self.width)
    }
}

/// The corners of a strip around a line. The first two are at its start.
pub(crate) fn strip([a, b]: [Pt; 2], width: Nm) -> Ring {
    let along = b.vec() - a.vec();
    let half = Vec2::new(-along.y, along.x).scaled(f64::from(width) / 2.0 / along.length().max(1.0));
    [a.vec() - half, a.vec() + half, b.vec() + half, b.vec() - half].map(Vec2::round).to_vec()
}

/// How much of the board a bend takes: the length of what is in the middle of the sheet.
pub(crate) fn width(angle: f64, radius: Nm, thickness: Nm) -> Nm {
    let exact = angle.abs().to_radians() * (f64::from(radius) + f64::from(thickness) / 2.0);
    // An even number, so that the line in the middle stays where it is however often this is written.
    ecad_geom::round(exact / 1_000.0) * 1_000
}

/// A plate that keeps a flexible part from bending.
#[derive(Clone, Debug)]
pub struct Stiffener {
    pub node: NodeId,
    pub number: u32,
    /// `F.Cu` or `B.Cu`.
    pub side: Layer,
    pub material: Material,
    pub thickness: Nm,
    pub drawn: PolySet,
    pub area: PolySet,
}

impl Stiffener {
    pub fn name(&self) -> String {
        format!("Stiffener {}", self.number)
    }
}

/// A rule area that [`crate::settle`] made.
#[derive(Clone, Debug)]
pub struct Edge {
    pub node: NodeId,
    pub number: u32,
    pub free: Free,
    pub layers: LayerSet,
    pub drawn: PolySet,
}

/// Everything that a board says about its flexible parts.
#[derive(Clone, Debug, Default)]
pub struct Flex {
    /// All of its insulation is film.
    pub is_whole: bool,
    /// By their numbers, as all below.
    pub areas: Vec<Area>,
    pub bends: Vec<Bend>,
    pub stiffeners: Vec<Stiffener>,
    pub edges: Vec<Edge>,
    /// The whole board without its cut-outs.
    pub board: PolySet,
    pub sheets: Vec<Sheet>,
    pub thickness: Nm,
}

fn ring(z: &Zone) -> Option<Ring> {
    let mut ring = z.outline.first()?.flat(f64::from(ERROR));
    ring.dedup();
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    (ring.len() > 2).then_some(ring)
}

/// The line through the middle of a strip. Of the two there are, the right one ends beside the board, and otherwise the
/// one goes with whose width comes nearest to `wanted`.
fn middle(ring: &Ring, wanted: Nm, board: &PolySet) -> [Pt; 2] {
    let half = |a: Pt, b: Pt| (a.vec() + b.vec()).scaled(0.5).round();
    let box_of = |r: Rect| [r.min, Pt { x: r.min.x, y: r.max.y }, r.max, Pt { x: r.max.x, y: r.min.y }];
    let [p, q, r, s] = <[Pt; 4]>::try_from(&ring[..]).unwrap_or_else(|_| box_of(Rect::of(ring.iter().copied())));
    let lines = [[half(p, q), half(r, s)], [half(q, r), half(s, p)]];
    let off = |a: Pt, b: Pt| (a.distance(b) - f64::from(wanted)).abs();
    let is_first = off(p, q) <= off(q, r);
    // A little further out than the ends, as those may be right on the edge.
    let ends_beside = |[a, b]: [Pt; 2]| {
        let way = b.vec() - a.vec();
        let way = way.scaled(10_000.0 / way.length().max(1.0));
        !board.contains((a.vec() - way).round()) && !board.contains((b.vec() + way).round())
    };
    match lines.map(ends_beside) {
        [true, false] => lines[0],
        [false, true] => lines[1],
        _ => lines[usize::from(!is_first)],
    }
}

pub(crate) fn cut(a: &PolySet, b: &PolySet) -> PolySet {
    let mut out = a.clone();
    out.intersect(b);
    out
}

pub(crate) fn less(a: &PolySet, b: &PolySet) -> PolySet {
    let mut out = a.clone();
    out.subtract(b);
    out
}

/// In square millimetres.
pub(crate) fn size(a: &PolySet) -> f64 {
    a.area().abs() * 1e-12
}

/// Less than this, in square millimetres, comes from rounding.
pub(crate) const NOTHING: f64 = 1e-3;

/// The copper layers of a board from the front to the back.
pub(crate) fn copper(board: &Board) -> Vec<Layer> {
    let mut out: Vec<Layer> = board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).collect();
    out.sort_by_key(|l| l.copper_depth());
    out
}

impl Flex {
    pub fn of(board: &Board) -> Flex {
        let known = |z: &Zone| Some((read(&z.name).filter(|_| z.keepout.is_some())?, ring(z)?));
        let zones: Vec<_> = board.zones.iter().filter_map(|z| Some((z, known(z)?))).collect();
        let sheets = sheets(board);
        let is_whole = is_all_film(&sheets);
        if zones.is_empty() && !is_whole {
            return Flex { sheets, thickness: board.thickness, ..Flex::default() };
        }
        let outline = ecad_shape::closed::board_area(board, ERROR);
        let mut out = Flex { is_whole, board: outline.area, sheets, thickness: board.thickness, ..Flex::default() };
        let copper = copper(board);
        let layup = |kept: &[Layer]| Layup::new(&out.sheets, board.thickness, kept);
        for (z, ((number, meaning), ring)) in &zones {
            if *meaning != Meaning::Area {
                continue;
            }
            // Where nothing is forbidden, the layers are those that go on. This way a board can also have
            // flexible areas with all of its layers.
            let ends = z.keepout.is_some_and(|k| k.tracks || k.copper);
            let kept: Vec<Layer> = copper.iter().copied().filter(|l| z.layers.contains(*l) != ends).collect();
            let drawn = PolySet::from(ring.clone());
            let area = cut(&drawn, &out.board);
            out.areas.push(Area { node: Some(z.node), number: *number, drawn, area, layup: layup(&kept), kept });
        }
        if out.areas.is_empty() && is_whole {
            let area = out.board.clone();
            out.areas.push(Area { node: None, number: 0, drawn: area.clone(), area, layup: layup(&copper), kept: copper });
        }
        for (z, ((number, meaning), ring)) in zones {
            let (node, drawn) = (z.node, PolySet::from(ring.clone()));
            match meaning {
                Meaning::Area => {}
                Meaning::Bend(way) => out.bends.push(out.bend(node, number, way, ring)),
                Meaning::Stiffener(material, thickness) => {
                    let side = if z.layers.contains(Layer::B_CU) { Layer::B_CU } else { Layer::F_CU };
                    let area = cut(&drawn, &out.board);
                    out.stiffeners.push(Stiffener { node, number, side, material, thickness, drawn, area });
                }
                Meaning::Edge(free) => out.edges.push(Edge { node, number, free, layers: z.layers, drawn }),
            }
        }
        out.areas.sort_by_key(|a| a.number);
        out.bends.sort_by_key(|b| b.number);
        // The bends were matched before the areas had their order.
        for i in 0..out.bends.len() {
            out.bends[i].area = out.area_of(&out.bends[i].drawn);
        }
        out.stiffeners.sort_by_key(|s| s.number);
        out.edges.sort_by_key(|e| (e.number, e.free as u8));
        out
    }

    /// The area with the most of a strip in it.
    pub(crate) fn area_of(&self, strip: &Ring) -> Option<usize> {
        let strip = PolySet::from(strip.clone());
        let inside = |a: &Area| size(&cut(&a.area, &strip));
        let all = self.areas.iter().map(inside).enumerate();
        all.max_by(|a, b| a.1.total_cmp(&b.1)).filter(|a| a.1 > NOTHING).map(|a| a.0)
    }

    fn bend(&self, node: NodeId, number: u32, way: Way, drawn: Ring) -> Bend {
        let area = self.area_of(&drawn);
        let (radius, width) = self.sizes(area, &way);
        Bend { node, number, way, line: middle(&drawn, width, &self.board), drawn, area, radius, width }
    }

    /// The radius of a bend in an area, and how much of the board it takes.
    pub(crate) fn sizes(&self, area: Option<usize>, way: &Way) -> (Nm, Nm) {
        let area = area.map(|a| &self.areas[a]);
        let good = area.and_then(|a| a.limits(way.moves)).map(|l| l.round());
        let radius = way.radius.or(good).unwrap_or(1_000_000);
        let thickness = area.and_then(|a| a.layup.as_ref()).map_or(0, |l| l.thickness);
        (radius, width(way.angle, radius, thickness))
    }

    /// Whether the board has nothing to do with bending.
    pub fn is_none(&self) -> bool {
        self.areas.is_empty() && self.bends.is_empty() && self.stiffeners.is_empty() && self.edges.is_empty()
    }

    /// All that is flexible.
    pub fn soft(&self) -> PolySet {
        let mut out = PolySet::new();
        self.areas.iter().for_each(|a| out.append(a.area.clone()));
        out.simplify();
        out
    }

    /// All that is not.
    pub fn rigid(&self) -> PolySet {
        less(&self.board, &self.soft())
    }

    /// The first number that nothing of a kind has.
    pub(crate) fn free_number(used: impl Iterator<Item = u32>) -> u32 {
        used.max().map_or(1, |n| n.saturating_add(1))
    }
}
