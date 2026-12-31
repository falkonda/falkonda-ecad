//! Areas where rules ask for other distances between tracks and vias than elsewhere: mostly less, under chips with many balls and
//! around narrow plugs. A rule for an area holds for all that reaches into it, so most of them are used if both sides do.

use crate::grid::{Grid, Span};
use crate::solid::{Outline, Part, Solid};
use crate::task::{Gap, Task};
use crate::world::Piece;
use ecad_geom::{Pt, Rect, Vec2};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Area {
    /// A bit for each layer that it is on.
    pub layers: u32,
    pub solid: Arc<Solid>,
    /// By the numbers of two classes, where both have something in it.
    pub both: Vec<Vec<Gap>>,
    /// Where only the first of them has.
    pub one: Vec<Vec<Gap>>,
    /// A bit for each of the other areas that it is all inside of. Their rules are part of its own.
    pub within: u64,
    /// Answers most questions about places without a look at its sides.
    pub tiles: Arc<Tiles>,
}

/// Squares over the bounds of an area.
#[derive(Clone, Debug)]
pub struct Tiles {
    corner: Vec2,
    step: f64,
    columns: usize,
    all: Vec<Tile>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Tile {
    Outside,
    /// A side goes through it.
    Side,
    Inside,
}

impl Tiles {
    /// Along the longer side, and how long the sides of one are at least.
    const MOST: f64 = 256.0;
    const LEAST: f64 = 100_000.0;

    pub fn new(solid: &Solid) -> Tiles {
        let b = &solid.bounds;
        let (wide, high) = (b.max.x as f64 - b.min.x as f64, b.max.y as f64 - b.min.y as f64);
        let step = (wide.max(high) / Tiles::MOST).max(Tiles::LEAST);
        let (columns, rows) = ((wide.max(0.0) / step) as usize + 1, (high.max(0.0) / step) as usize + 1);
        let mut out = Tiles { corner: b.min.vec(), step, columns, all: vec![Tile::Outside; columns * rows] };
        for part in &solid.parts {
            let mut own = vec![Tile::Outside; out.all.len()];
            match part {
                Part::Bar { .. } => own.fill(Tile::Side),
                Part::Filled(outline) => {
                    for &(a, b) in outline.sides() {
                        out.mark(&mut own, a, b);
                    }
                    for (row, tiles) in own.chunks_mut(columns).enumerate() {
                        let mut last = None;
                        for (column, tile) in tiles.iter_mut().enumerate() {
                            if *tile == Tile::Side {
                                last = None;
                                continue;
                            }
                            let middle = out.corner + Vec2::new(column as f64 + 0.5, row as f64 + 0.5).scaled(step);
                            if *last.get_or_insert_with(|| outline.contains(middle)) {
                                *tile = Tile::Inside;
                            }
                        }
                    }
                }
            }
            out.all.iter_mut().zip(own).for_each(|(a, b)| *a = (*a).max(b));
        }
        out
    }

    fn rows(&self) -> usize {
        self.all.len() / self.columns
    }

    fn column(&self, x: f64) -> usize {
        ((x - self.corner.x) / self.step).clamp(0.0, self.columns as f64 - 1.0) as usize
    }

    fn row(&self, y: f64) -> usize {
        ((y - self.corner.y) / self.step).clamp(0.0, self.rows() as f64 - 1.0) as usize
    }

    /// Marks where a side goes through.
    fn mark(&self, tiles: &mut [Tile], a: Vec2, b: Vec2) {
        /// It is taken as so much thicker, in nanometres.
        const MORE: f64 = 2.0;
        let (a, b) = if a.y <= b.y { (a, b) } else { (b, a) };
        for row in self.row(a.y - MORE)..=self.row(b.y + MORE) {
            let low = self.corner.y + row as f64 * self.step - MORE;
            let at = |y: f64| if b.y > a.y { a.x + (b.x - a.x) * ((y - a.y) / (b.y - a.y)).clamp(0.0, 1.0) } else { a.x };
            let (from, to) = if b.y - a.y > MORE { (at(low), at(low + self.step + 2.0 * MORE)) } else { (a.x, b.x) };
            let columns = self.column(from.min(to) - MORE)..=self.column(from.max(to) + MORE);
            tiles[row * self.columns..][columns].fill(Tile::Side);
        }
    }

    fn at(&self, p: Vec2) -> Tile {
        self.all[self.row(p.y) * self.columns + self.column(p.x)]
    }

    /// The best that is said about any place in a box.
    fn around(&self, a: Vec2, b: Vec2) -> Tile {
        let rows = self.row(a.y.min(b.y))..=self.row(a.y.max(b.y));
        let (from, to) = (self.column(a.x.min(b.x)), self.column(a.x.max(b.x)));
        rows.flat_map(|r| &self.all[r * self.columns + from..=r * self.columns + to]).copied().max().unwrap_or(Tile::Outside)
    }
}

/// No more than there are bits.
pub const MOST_AREAS: usize = 64;

impl Area {
    fn has(&self, p: Vec2) -> bool {
        let b = &self.solid.bounds;
        let is_near = p.x >= b.min.x as f64 && p.x <= b.max.x as f64 && p.y >= b.min.y as f64 && p.y <= b.max.y as f64;
        is_near && match self.tiles.at(p) {
            Tile::Outside => false,
            Tile::Side => self.solid.distance(p, 1.0) <= 0.0,
            Tile::Inside => true,
        }
    }

    /// Whether the middle of a line is in it somewhere.
    fn has_some_of(&self, a: Vec2, b: Vec2) -> bool {
        if !self.solid.bounds.touches(&Rect::of([a.round(), b.round()])) || self.tiles.around(a, b) == Tile::Outside {
            return false;
        }
        self.has(a) || self.has(b) || self.solid.distance_to_line(a, b, 1.0) <= 0.0
    }

    fn all(&self) -> impl Iterator<Item = &Gap> {
        self.both.iter().chain(&self.one).flatten()
    }
}

/// A point inside a polygon that is in as few of the others as possible, and which it is in.
pub fn lonely_place(own: &Outline, others: &[&Solid]) -> Option<(Pt, Vec<usize>)> {
    const EACH: i32 = 12;
    let bounds = Part::Filled(own.clone()).bounds();
    let at = |k: i32, min: i32, max: i32| min + ((max as i64 - min as i64) * (2 * k as i64 + 1) / (2 * EACH as i64)) as i32;
    let grid = (0..EACH * EACH).map(|k| Pt { x: at(k % EACH, bounds.min.x, bounds.max.x), y: at(k / EACH, bounds.min.y, bounds.max.y) });
    let is_in = |s: &Solid, p: Pt| s.bounds.contains(p) && s.distance(p.vec(), 1.0) <= 0.0;
    let all = own.any_inside().into_iter().chain(grid).filter(|p| own.contains(p.vec()));
    let of = |p: Pt| (0..others.len()).filter(|&i| is_in(others[i], p)).collect::<Vec<usize>>();
    all.map(|p| (p, of(p))).min_by_key(|p| p.1.len())
}

impl Task {
    /// The areas that something reaches into.
    pub fn areas_of(&self, p: &Piece) -> u64 {
        let is_in = |a: &Area| a.layers & p.layers != 0 && a.has_some_of(p.a, p.b);
        self.areas.iter().enumerate().filter(|a| is_in(a.1)).fold(0, |m, (i, _)| m | 1 << i)
    }

    /// How far two pieces of different nets have to stay away from each other.
    pub fn gap_of(&self, p: &Piece, o: &Piece) -> Gap {
        let class = |p: &Piece| self.nets[p.net as usize].class;
        if self.areas.is_empty() {
            return self.usual_gap(class(p), class(o), p.layers & o.layers);
        }
        self.gap_in([class(p), class(o)], p.layers & o.layers, [self.areas_of(p), self.areas_of(o)])
    }

    /// The same for two classes on some layers, where one is in some areas and the other one, too.
    pub fn gap_in(&self, [a, b]: [usize; 2], layers: u32, [of_a, of_b]: [u64; 2]) -> Gap {
        let usual = self.usual_gap(a, b, layers);
        if (of_a | of_b) == 0 {
            return usual;
        }
        let mut out: Option<Gap> = None;
        let mut covered = 0;
        let mut add = |gap: Gap| out = Some(out.map_or(gap, |o: Gap| o.at_least(gap)));
        // The smallest ones come first.
        for (i, area) in self.areas.iter().enumerate().filter(|(i, a)| (of_a | of_b) >> i & 1 == 1 && a.layers & layers != 0) {
            let (in_a, in_b) = (of_a >> i & 1 == 1, of_b >> i & 1 == 1);
            if covered >> i & 1 == 1 {
                continue;
            }
            let on_all = layers & !area.layers == 0;
            add(match (in_a, in_b) {
                (true, true) => area.both[a][b],
                (true, false) => area.one[a][b],
                _ => area.one[b][a],
            });
            if on_all {
                // Those around it have had their say, unless both are in them and only one in here.
                let both = of_a & of_b;
                covered |= if in_a && in_b { area.within } else { area.within & !both };
            } else {
                add(usual);
            }
        }
        out.unwrap_or(usual)
    }

    /// How far two classes have to stay away from each other at a place.
    pub fn gap_at(&self, classes: [usize; 2], layers: u32, at: Vec2) -> Gap {
        let here = self.areas.iter().enumerate().filter(|(_, a)| a.layers & layers != 0 && a.has(at)).fold(0, |m, (i, _)| m | 1 << i);
        self.gap_in(classes, layers, [here; 2])
    }

    /// The least and the most that two classes have to stay away from each other anywhere: tracks, a via from a track, and vias.
    pub fn gaps_anywhere(&self, [a, b]: [usize; 2]) -> [(f64, f64); 3] {
        let of = |t: &[Vec<Gap>]| [t[a][b], t[b][a]];
        let all: Vec<Gap> = of(&self.between).into_iter().chain(self.by_layers.iter().flat_map(|g| of(&g.1))).chain(self.areas.iter().flat_map(|z| of(&z.both).into_iter().chain(of(&z.one)))).collect();
        [|g: &Gap| g.track, |g: &Gap| g.via, |g: &Gap| g.vias].map(|f: fn(&Gap) -> f64| {
            all.iter().map(f).fold((f64::INFINITY, f64::NEG_INFINITY), |(least, most), g| (least.min(g), most.max(g)))
        })
    }

    /// All gaps between classes that there are anywhere.
    pub fn all_between(&self) -> impl Iterator<Item = &Gap> {
        self.between.iter().chain(self.by_layers.iter().flat_map(|g| &g.1)).flatten().chain(self.areas.iter().flat_map(Area::all))
    }
}

/// The points of a map that are in an area.
#[derive(Clone, Debug)]
pub struct Inside {
    pub area: usize,
    /// The first column and row, and those after the last ones.
    pub around: [usize; 4],
    bits: Vec<u64>,
}

impl Inside {
    /// Those of a map with some layers.
    pub fn all(task: &Task, grid: &Grid, layers: u32, place: impl Fn(usize) -> Vec2) -> Vec<Inside> {
        let of = |(area, a): (usize, &Area)| {
            let around = grid.around(&a.solid.bounds, grid.step);
            let [x0, y0, x1, y1] = around;
            let mut bits = vec![0; ((x1 - x0) * (y1 - y0)).div_ceil(64)];
            let cells = (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x)).enumerate();
            cells.filter(|&(_, i)| a.has(place(i))).for_each(|(k, _)| bits[k / 64] |= 1 << (k % 64));
            Inside { area, around, bits }
        };
        task.areas.iter().enumerate().filter(|a| a.1.layers & layers != 0).map(of).collect()
    }

    #[inline]
    pub fn has(&self, x: usize, y: usize) -> bool {
        let [x0, y0, x1, y1] = self.around;
        if x < x0 || x >= x1 || y < y0 || y >= y1 {
            return false;
        }
        let k = (y - y0) * (x1 - x0) + x - x0;
        self.bits[k / 64] >> (k % 64) & 1 == 1
    }

    fn is_near(&self, [x0, y0, x1, y1]: [usize; 4]) -> bool {
        self.around[0] < x1 && self.around[2] > x0 && self.around[1] < y1 && self.around[3] > y0
    }
}

/// What a line is in the way of where some areas are near.
pub struct Nearby<'a> {
    /// The areas near it, the smallest first, and how far it reaches at points in them.
    inside: Vec<(&'a Inside, f64)>,
    /// How far it reaches at all others.
    usual: f64,
    /// The most of both.
    pub most: f64,
}

impl<'a> Nearby<'a> {
    /// `classes` are that of the line and that of the map, or the other way round if it is `turned`, and `reach` is how far it reaches
    /// with some gap. None if no area makes a difference.
    #[allow(clippy::too_many_arguments)]
    pub fn new(task: &Task, grid: &Grid, inside: &'a [Inside], line: [Vec2; 2], layers: u32, classes: [usize; 2], turned: bool, reach: &dyn Fn(Gap) -> f64) -> Option<Nearby<'a>> {
        let with = |of_line: u64, of_point: u64| reach(task.gap_in(classes, layers, if turned { [of_point, of_line] } else { [of_line, of_point] }));
        let usual = with(0, 0);
        let bounds = Rect::of(line.map(|p| p.round()));
        let most = |i: &Inside| {
            let a = &task.areas[i.area];
            reach(a.both[classes[0]][classes[1]]).max(reach(a.one[classes[0]][classes[1]])).max(reach(a.one[classes[1]][classes[0]])).max(usual)
        };
        let near: Vec<&Inside> = inside.iter().filter(|i| task.areas[i.area].layers & layers != 0 && i.is_near(grid.around(&bounds, most(i) + grid.step))).collect();
        if near.is_empty() {
            return None;
        }
        let of_line = near.iter().filter(|i| task.areas[i.area].has_some_of(line[0], line[1])).fold(0, |m, i| m | 1u64 << i.area);
        // Where only one side is in an area, it only counts if it asks for more: the line may still be cut into pieces.
        let usual_here = with(of_line, 0).max(usual);
        let all: Vec<(&Inside, f64)> = near.into_iter().map(|i| {
            let bit = 1u64 << i.area;
            let here = with(of_line, bit | task.areas[i.area].within);
            (i, if of_line & bit != 0 { here } else { here.max(usual) })
        }).collect();
        let most = all.iter().map(|a| a.1).fold(usual_here, f64::max);
        let is_same = usual_here == usual && all.iter().all(|a| a.1 == usual);
        (!is_same).then_some(Nearby { inside: all, usual: usual_here, most })
    }

    /// Keeps the points of spans that are close enough. `distance` is that of a point in a column and row.
    pub fn keep(&self, spans: &[Span], distance: impl Fn(usize, usize) -> f64, out: &mut Vec<Span>) {
        for s in spans {
            let y = s.row as usize;
            let mut start: Option<usize> = None;
            for x in s.from as usize..s.to as usize {
                let reach = self.inside.iter().find(|i| i.0.has(x, y)).map_or(self.usual, |i| i.1);
                if reach >= self.most || distance(x, y) < reach {
                    start = start.or(Some(x));
                } else if let Some(from) = start.take() {
                    out.push(Span { from: from as u16, to: x as u16, ..*s });
                }
            }
            if let Some(from) = start {
                out.push(Span { from: from as u16, ..*s });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_geom::pt;
    use ecad_poly::PolySet;

    #[test]
    fn tiles_say_what_the_sides_say() {
        // A star with a hole, and a square of its own beside it.
        let star = (0..14).map(|k| {
            let (turn, far) = (k as f64 * std::f64::consts::PI / 7.0, if k % 2 == 0 { 3_100_000.0 } else { 1_300_000.0 });
            Vec2::new(4_000_123.0 + far * turn.cos(), -2_000_321.0 + far * turn.sin()).round()
        });
        let square = |x: i32, y: i32, size: i32| vec![pt(x, y), pt(x + size, y), pt(x + size, y + size), pt(x, y + size)];
        let mut set = PolySet::from(star.collect::<Vec<Pt>>());
        set.polygons[0].holes.push(square(3_700_000, -2_400_000, 700_000));
        let parts = [set, square(8_000_000, -5_000_000, 900_001).into()].map(|s| Part::Filled(Outline::new(&s)));
        let solid = Arc::new(Solid::new(parts.into()));
        let area = Area { layers: 1, tiles: Arc::new(Tiles::new(&solid)), solid, both: Vec::new(), one: Vec::new(), within: 0 };
        assert!(area.tiles.all.contains(&Tile::Inside) && area.tiles.all.contains(&Tile::Outside));
        let place = |k: u64| {
            let of = |k: u64, wide: u64| (k.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 20) % wide;
            Vec2::new(of(k, 9_500_000) as f64, of(k + 1_000_003, 7_500_000) as f64 - 5_800_000.0)
        };
        for k in 0..20_000 {
            let (a, b) = (place(k), place(k) + (place(k + 77) - place(k)).scaled(1.0 / (1 + k % 40) as f64));
            assert_eq!(area.has(a), area.solid.distance(a, 1.0) <= 0.0, "{a:?}");
            assert_eq!(area.has_some_of(a, b), area.solid.distance_to_line(a, b, 1.0) <= 0.0, "{a:?} {b:?}");
        }
    }
}
