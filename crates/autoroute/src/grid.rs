//! The grid that tracks are searched on, and maps that say which nets can be where.
//!
//! There is one map for each width and class of tracks, and one for each kind of via. A cell says
//! for the middle of a track or via at a point of the grid which net can be there because of
//! things that do not move, and how many nets have tracks or vias in the way.
//!
//! Points next to obstacles are shifted by up to half a step to where a track just fits, so gaps
//! that are only as wide as a track are found although they are not on the grid. In front of pads
//! that are as close to each other as tracks may be, they are shifted to the lines through the pads,
//! so that tracks can leave all of them side by side.

use crate::areas::{Inside, Nearby};
use crate::cuts::Cuts;
use crate::shadow::{Is, Shadow, Shadows};
use crate::solid::{Part, point_to_side};
use crate::task::{Gap, SLACK, Task, Thing, ViaSize};
use ecad_geom::{Nm, Rect, Vec2};
use ecad_shape::Tree;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// The lower bits of a cell: the net that can be there, or one of these.
pub const FREE: u32 = 0;
pub const BLOCKED: u32 = 0xffff;
/// Above that, one bit for each step to a neighbour that something is in the way of: right, down
/// right, down, and down left.
pub const STEP_BITS: u32 = 16;
/// And above, how many other nets are in the way.
pub const USE_BITS: u32 = 20;
pub const ONE_USE: u32 = 1 << USE_BITS;
/// Half as wide as this, a track says that there may be none on a layer: impedance profiles of KiCad give
/// 50 mm for layers with planes.
const WIDEST: f64 = 5e6;

/// The steps to the neighbours, going round clockwise. The first four have a bit in the cell that
/// they start at, and the others in the cell that they end at.
pub const STEPS: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];

/// Points along each side of the squares that searches look at first.
pub const SQUARE: usize = 4;
/// Shifts are kept in this many nanometres.
const SHIFT_UNIT: f64 = 4.0;
/// How much closer than allowed a step may lead past a corner, at most.
const MOST_CUT: f64 = 10_000.0;
/// How far points move at most to where a track fits, in steps.
const TRACK_SHIFT: f64 = 0.55;
const VIA_SHIFT: f64 = 0.72;
/// Rows that are worked on together.
const BAND: usize = 64;

#[derive(Clone, Debug)]
pub struct Grid {
    pub step: f64,
    pub corner: Vec2,
    pub columns: usize,
    pub rows: usize,
    pub layers: usize,
    /// Points on one layer.
    pub sheet: usize,
    pub square_columns: usize,
    pub square_rows: usize,
}

/// Where tracks of one width and class can be.
#[derive(Clone, Debug)]
pub struct TrackMap {
    pub class: usize,
    /// Half of their width on each layer.
    pub half: Vec<f64>,
    /// The least clearance, for the copper of planes. Tracks have none.
    pub floor: Option<f64>,
    /// For each layer, its sheet of [`Maps::sheets`]: all have one for tracks, and those with the planes for these.
    /// The others are [`NO_SHEET`].
    pub on: Vec<u16>,
}

pub const NO_SHEET: u16 = u16::MAX;

/// Where tracks can be on one layer. All maps for which that is the same share it: classes mostly differ on a few layers
/// only, and what is as thin as the board allows is so for all.
#[derive(Clone, Debug)]
pub struct TrackSheet {
    pub layer: usize,
    /// One of the classes that it is for.
    class: usize,
    half: f64,
    floor: Option<f64>,
    /// For each square, the least number of nets in the way at points for all nets, or
    /// [`SHUT`](Rough::SHUT). Planes have none.
    pub rough: Vec<Rough>,
}

impl TrackSheet {
    /// Whether there may be tracks at all.
    fn is_used(&self) -> bool {
        self.half < WIDEST
    }
}

/// Where vias of one kind can be.
#[derive(Clone, Debug)]
pub struct ViaMap {
    pub class: usize,
    pub size: ViaSize,
    /// A bit for each layer that it joins.
    pub layers: u32,
    /// Whether it does not go through the whole board.
    pub is_short: bool,
    /// As for tracks.
    pub rough: Vec<Rough>,
    pub shift: Vec<[i16; 2]>,
}

/// Cells next to each other in one row of a map.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Span {
    /// Counts the sheets of tracks, and then the maps of vias.
    pub map: u16,
    pub row: u16,
    pub from: u16,
    pub to: u16,
}

#[derive(Clone, Debug)]
pub struct Maps {
    pub grid: Grid,
    /// How far each point is from its regular place, layer by layer.
    pub shift: Vec<[i16; 2]>,
    /// The class and half of the widths that this is for.
    usual: Option<(usize, Vec<f64>)>,
    /// Those of most pins, the first ones have the most.
    often: Vec<(usize, Vec<f64>)>,
    pub tracks: Vec<TrackMap>,
    pub sheets: Vec<TrackSheet>,
    pub vias: Vec<ViaMap>,
    /// For each layer, and then for each map of vias, the points in areas where other distances hold.
    inside: Vec<Vec<Inside>>,
    /// The cells of all sheets of tracks and then of all maps of vias. In one piece, the system gets it back right away.
    cells: Vec<u32>,
    /// For each net, the maps of its full and its least width.
    pub of_net: Vec<(u16, u16)>,
    /// How much worse a thin track is, for each net.
    pub narrow: Vec<f32>,
    /// For each plane, the map that says where its copper is.
    pub plane_maps: Vec<u16>,
    /// For each class, the maps of its usual and its small via, and of those that do not go through the board,
    /// in the order of [`Task::shorts`].
    pub via_of: Vec<Vec<u16>>,
    /// For each net, the squares with points that only it can use: the sheet of tracks, or the map of vias after
    /// them, and the square, counting through the layers.
    pub squares_of: Vec<Vec<(u16, u32)>>,
    /// How much each block of points was fought over, layer by layer, then the same for vias.
    pub history: Vec<f32>,
    pub history_columns: usize,
    history_sheet: usize,
    /// A bit for each point where a via would stand in a small pad. Empty where none may.
    in_pads: Vec<u64>,
    /// What lines near slots are in the way of. That takes long to find, and searches come back to the
    /// same lines again and again.
    near_slots: NearSlots,
    /// What is not as it was when [`Prices`](crate::price::Prices) looked last. Until then `rough` is
    /// not up to date.
    pub changed: Changed,
}

/// The spans for a map, a line, and how far it reaches along the surface and through the air.
type NearSlots = Arc<Mutex<HashMap<(usize, [u64; 6]), Arc<[Span]>>>>;

/// Squares where the maps or the history are not as they were.
#[derive(Clone, Debug, Default)]
pub struct Changed {
    /// All of them.
    pub all: bool,
    /// Each once, counting through the sheets of tracks, and then the maps of vias.
    pub squares: Vec<u32>,
    /// A bit for each of them.
    noted: Vec<u64>,
    /// The places in the history.
    pub history: Vec<u32>,
}

/// More nets in the way of a square are not told apart.
const MOST_COUNTED: u32 = 250;

/// How much is in the way in a square: each a number of other nets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rough {
    /// At the point where the fewest are, or [`SHUT`](Rough::SHUT).
    pub least: u8,
    /// Summed over the steps through the square from side to side, and down.
    pub across: u8,
    pub down: u8,
}

impl Rough {
    /// No point of the square can be used.
    pub const SHUT: Rough = Rough { least: 255, across: 255, down: 255 };
    /// Stands for the same as for all nets.
    pub const SAME: Rough = Rough { least: 254, ..Rough::SHUT };
}
/// The outlines of planes have corners instead of arcs, which takes a bit off their copper.
const PLANE_ROUNDING: f64 = 20_000.0;
/// Points along each side of a block with a common history.
const HISTORY_BLOCK: usize = 2;

impl Grid {
    pub fn is_same(&self, o: &Grid) -> bool {
        (self.columns, self.rows, self.layers, self.corner, self.step) == (o.columns, o.rows, o.layers, o.corner, o.step)
    }

    pub fn point(&self, i: usize) -> Vec2 {
        let (x, y) = (i % self.columns, i / self.columns);
        self.corner + Vec2::new(x as f64 * self.step, y as f64 * self.step)
    }

    /// How many squares there are on a layer.
    pub fn squares(&self) -> usize {
        self.square_columns * self.square_rows
    }

    /// The points of a square, counting through the layers as squares do.
    #[inline]
    pub fn in_square(&self, i: usize, mut f: impl FnMut(usize)) {
        let (line, x) = (i / self.square_columns, i % self.square_columns * SQUARE);
        let (layer, y) = (line / self.square_rows, line % self.square_rows * SQUARE);
        for y in y..(y + SQUARE).min(self.rows) {
            let row = (layer * self.rows + y) * self.columns;
            (row + x..row + (x + SQUARE).min(self.columns)).for_each(&mut f);
        }
    }

    /// Sums a square up. `others` says how many nets are in the way at a point, if it can be used.
    pub fn rough(&self, i: usize, others: impl Fn(usize) -> Option<u32>) -> Rough {
        const NONE: u32 = u32::MAX;
        let (mut columns, mut rows) = ([NONE; SQUARE], [NONE; SQUARE]);
        let left = i % self.square_columns * SQUARE;
        let mut row = 0;
        self.in_square(i, |cell| {
            let x = cell % self.columns - left;
            if let Some(n) = others(cell) {
                columns[x] = columns[x].min(n);
                rows[row] = rows[row].min(n);
            }
            if cell % self.columns + 1 == ((left + SQUARE).min(self.columns)) {
                row += 1;
            }
        });
        let least = columns.into_iter().min().unwrap_or(NONE);
        if least == NONE {
            return Rough::SHUT;
        }
        let sum = |all: [u32; SQUARE]| all.into_iter().filter(|&n| n != NONE).sum::<u32>().min(MOST_COUNTED) as u8;
        Rough { least: least.min(MOST_COUNTED) as u8, across: sum(columns), down: sum(rows) }
    }

    /// The point of a layer that is closest to a place.
    pub fn nearest(&self, p: Vec2) -> usize {
        let [x, y, ..] = self.around(&Rect::of([p.round()]), -0.5 * self.step);
        y * self.columns + x
    }

    /// The columns and rows near a box, as far as they are on the grid.
    pub fn around(&self, b: &Rect, by: f64) -> [usize; 4] {
        let place = |v: f64, corner: f64, up: usize, count: usize| {
            ((v - corner) / self.step + up as f64).floor().clamp(up.min(1) as f64, count as f64) as usize
        };
        [
            place(b.min.x as f64 - by, self.corner.x, 0, self.columns - 1),
            place(b.min.y as f64 - by, self.corner.y, 0, self.rows - 1),
            place(b.max.x as f64 + by, self.corner.x, 2, self.columns),
            place(b.max.y as f64 + by, self.corner.y, 2, self.rows),
        ]
    }
}

fn shifted(p: Vec2, shift: [i16; 2]) -> Vec2 {
    p + Vec2::new(shift[0] as f64 * SHIFT_UNIT, shift[1] as f64 * SHIFT_UNIT)
}

/// Something with the distances that the middle of a track or via has to keep from it.
struct Wall<'a> {
    thing: &'a crate::task::Thing,
    /// For each map.
    reach: Vec<f64>,
    /// The same with a slot between them.
    air: Vec<f64>,
}

impl Maps {
    /// With an `old` one, its points stay where they were as far as there still is room.
    pub fn new(task: &Task, step: f64, old: Option<&Maps>) -> Maps {
        let size = task.bounds.size();
        let columns = (size.0 as f64 / step) as usize + 1;
        let rows = (size.1 as f64 / step) as usize + 1;
        let rest = |size: i64, count: usize| (size as f64 - (count - 1) as f64 * step) / 2.0;
        let corner = task.bounds.min.vec() + Vec2::new(rest(size.0, columns), rest(size.1, rows));
        let layers = task.layers.len();
        let grid = Grid {
            step,
            corner,
            columns,
            rows,
            layers,
            sheet: columns * rows,
            square_columns: columns.div_ceil(SQUARE),
            square_rows: rows.div_ceil(SQUARE),
        };

        let mut tracks: Vec<TrackMap> = Vec::new();
        // The layers that each has cells for, and how many pins.
        let mut on_layers: Vec<u32> = Vec::new();
        let mut uses: Vec<usize> = Vec::new();
        let mut map_of = |class: usize, width: &[f64], floor: Option<f64>, on: u32, pins: usize| {
            let half: Vec<f64> = width.iter().map(|w| w / 2.0).collect();
            let known = tracks.iter().position(|t| (t.class, &t.half, t.floor) == (class, &half, floor));
            let i = known.unwrap_or_else(|| {
                tracks.push(TrackMap { class, half, floor, on: vec![NO_SHEET; layers] });
                on_layers.push(0);
                uses.push(0);
                tracks.len() - 1
            });
            on_layers[i] |= on;
            uses[i] += pins;
            i as u16
        };
        let every = (1 << layers) - 1;
        // The lines of pairs have no pins while there is a net for both.
        let lines: HashSet<u32> = task.nets.iter().filter_map(|n| n.of_pair).flat_map(|p| task.pairs[p].nets).collect();
        let of_net = task.nets.iter().enumerate().map(|(i, n)| {
            if n.pins.len() < 2 && !lines.contains(&(i as u32)) { (0, 0) } else { (map_of(n.class, &n.width, None, every, 0), map_of(n.class, &n.neck, None, every, n.pins.len())) }
        });
        let of_net = of_net.collect();
        let planes = task.planes.iter().map(|p| map_of(task.nets[p.net as usize].class, &vec![p.min_width + PLANE_ROUNDING; layers], Some(p.clearance), p.layers, 0));
        let plane_maps = planes.collect();
        let sheets = share_sheets(task, &mut tracks, &on_layers);
        let mut vias: Vec<ViaMap> = Vec::new();
        let mut via_map_of = |class: usize, size: ViaSize, layers: u32| {
            let known = vias.iter().position(|v| (v.size, v.layers) == (size, layers) && task.is_alike(v.class, class) && task.has_same_gaps(v.class, class));
            known.unwrap_or_else(|| {
                vias.push(ViaMap { class, size, layers, is_short: layers != every, rough: Vec::new(), shift: Vec::new() });
                vias.len() - 1
            }) as u16
        };
        let via_of = task.classes.iter().enumerate().map(|(i, c)| {
            let through = [c.via, c.small_via.unwrap_or(c.via)].map(|size| via_map_of(i, size, every));
            through.into_iter().chain(task.shorts.iter().zip(&c.shorts).map(|(s, &size)| via_map_of(i, size, s.layers))).collect()
        });
        let via_of = via_of.collect();
        let most = (0..tracks.len()).max_by_key(|&i| uses[i]).map(|i| (tracks[i].class, tracks[i].half.clone()));
        // Those of most pins.
        const FEW: usize = 4;
        let mut often: Vec<usize> = (0..tracks.len()).filter(|&i| uses[i] > 0 && tracks[i].floor.is_none()).collect();
        often.sort_by_key(|&i| std::cmp::Reverse(uses[i]));
        let often = often.into_iter().take(FEW).map(|i| (tracks[i].class, tracks[i].half.clone())).collect();
        let old = old.filter(|o| o.grid.is_same(&grid));
        // The class of a pair is only there while pairs are planned.
        let usual = old.and_then(|o| o.usual.clone()).filter(|u| u.0 < task.classes.len()).or(most);

        let history_columns = columns.div_ceil(HISTORY_BLOCK);
        let history_sheet = history_columns * rows.div_ceil(HISTORY_BLOCK);
        let mut maps = Maps {
            history: vec![0.0; history_sheet * (layers + 1)],
            history_columns,
            history_sheet,
            in_pads: vec![0; if task.plan.vias_in_pads { grid.sheet.div_ceil(64) } else { 0 }],
            changed: Changed { all: true, ..Changed::default() },
            shift: vec![[0; 2]; grid.sheet * layers],
            usual,
            often,
            grid,
            tracks,
            sheets,
            vias,
            inside: Vec::new(),
            cells: Vec::new(),
            of_net,
            narrow: task.nets.iter().map(|n| n.narrow).collect(),
            plane_maps,
            via_of,
            squares_of: Vec::new(),
            near_slots: NearSlots::default(),
        };
        maps.find_shifts(task, old);
        let grid = &maps.grid;
        let of_layers = (0..layers).map(|l| Inside::all(task, grid, 1 << l, |i| maps.place(l, i)));
        maps.inside = of_layers.chain((0..maps.vias.len()).map(|v| Inside::all(task, grid, maps.vias[v].layers, |i| maps.via_place(v, i)))).collect();
        maps.find_walls(task);
        maps.find_squares();
        maps
    }

    fn find_squares(&mut self) {
        let grid = &self.grid;
        let look = |cells: &[u32]| -> (Vec<Rough>, Vec<(u32, u32)>) {
            let all = (0..grid.squares()).into_par_iter().map(|i| {
                let mut nets = Vec::new();
                grid.in_square(i, |cell| match cells[cell] & BLOCKED {
                    FREE | BLOCKED => {}
                    net if nets.contains(&(net, i as u32)) => {}
                    net => nets.push((net, i as u32)),
                });
                (grid.rough(i, |cell| (cells[cell] & BLOCKED == FREE).then_some(cells[cell] >> USE_BITS)), nets)
            });
            let (rough, nets): (Vec<Rough>, Vec<_>) = all.unzip();
            (rough, nets.into_iter().flatten().collect())
        };
        let mut of = vec![Vec::new(); self.of_net.len()];
        for (k, sheet) in self.sheets.iter_mut().enumerate().filter(|s| s.1.floor.is_none()) {
            let (rough, nets) = look(&self.cells[k * grid.sheet..][..grid.sheet]);
            sheet.rough = rough;
            let before = (sheet.layer * grid.squares()) as u32;
            nets.into_iter().for_each(|(net, i)| of[net as usize].push((k as u16, before + i)));
        }
        for (k, map) in self.vias.iter_mut().enumerate() {
            let (rough, nets) = look(&self.cells[(self.sheets.len() + k) * grid.sheet..][..grid.sheet]);
            map.rough = rough;
            nets.into_iter().for_each(|(net, i)| of[net as usize].push(((self.sheets.len() + k) as u16, i)));
        }
        self.squares_of = of;
    }

    /// The cells of a map of tracks on one of its layers.
    #[inline]
    pub fn on(&self, map: usize, layer: usize) -> &[u32] {
        self.numbered(self.number_of(map, layer))
    }

    /// The cells of a map of vias.
    #[inline]
    pub fn of_via(&self, map: usize) -> &[u32] {
        self.numbered(self.number_of_via(map))
    }

    /// Those with a number as in spans.
    #[inline]
    pub fn numbered(&self, number: usize) -> &[u32] {
        &self.cells[number * self.grid.sheet..][..self.grid.sheet]
    }

    /// One of them for a node, which counts through the layers.
    #[inline]
    pub fn cell(&self, map: usize, node: usize) -> u32 {
        self.on(map, node / self.grid.sheet)[node % self.grid.sheet]
    }

    /// What is in the way of tracks of a map in a square, which counts through the layers.
    #[inline]
    pub fn rough_of(&self, map: usize, i: usize) -> Rough {
        let count = self.grid.squares();
        self.sheets[self.tracks[map].on[i / count] as usize].rough[i % count]
    }

    /// The number of a map of tracks on a layer in spans.
    pub fn number_of(&self, map: usize, layer: usize) -> usize {
        self.tracks[map].on[layer] as usize
    }

    /// The same for a map of vias.
    pub fn number_of_via(&self, map: usize) -> usize {
        self.sheets.len() + map
    }

    /// Where a point of a layer really is.
    pub fn place(&self, layer: usize, i: usize) -> Vec2 {
        shifted(self.grid.point(i), self.shift[layer * self.grid.sheet + i])
    }

    pub fn via_place(&self, map: usize, i: usize) -> Vec2 {
        shifted(self.grid.point(i), self.vias[map].shift[i])
    }

    pub fn history_at(&self, layer: usize, x: usize, y: usize) -> usize {
        layer * self.history_sheet + y / HISTORY_BLOCK * self.history_columns + x / HISTORY_BLOCK
    }

    /// The square around a place in the history, counting through the layers.
    pub fn square_of_history(&self, i: usize) -> usize {
        const EACH: usize = SQUARE / HISTORY_BLOCK;
        let (layer, i) = (i / self.history_sheet, i % self.history_sheet);
        (layer * self.grid.square_rows + i / self.history_columns / EACH) * self.grid.square_columns + i % self.history_columns / EACH
    }

    /// Makes a place more expensive.
    pub fn learn(&mut self, i: usize, by: f32) {
        self.history[i] += by;
        self.changed.history.push(i as u32);
    }

    /// Whether a via at a point would stand in a small pad.
    pub fn is_in_pad(&self, at: usize) -> bool {
        self.in_pads.get(at / 64).is_some_and(|b| b >> (at % 64) & 1 == 1)
    }

    /// Replaces the whole history.
    pub fn set_history(&mut self, new: &[f32]) {
        self.history.copy_from_slice(new);
        self.changed.all = true;
    }

    /// The least history in a square of a layer, or of vias.
    #[inline]
    pub fn least_history(&self, layer: usize, i: usize) -> f32 {
        let (x, y) = (i % self.grid.square_columns * SQUARE, i / self.grid.square_columns * SQUARE);
        let mut least = f32::INFINITY;
        for y in (y..(y + SQUARE).min(self.grid.rows)).step_by(HISTORY_BLOCK) {
            for x in (x..(x + SQUARE).min(self.grid.columns)).step_by(HISTORY_BLOCK) {
                least = least.min(self.history[self.history_at(layer, x, y)]);
            }
        }
        least
    }

    fn find_shifts(&mut self, task: &Task, old: Option<&Maps>) {
        let grid = &self.grid;
        let shadows = &Shadows::new(grid);
        if let Some((class, half)) = &self.usual {
            let all = (0..grid.layers).flat_map(|layer| {
                let (class, half) = (*class, half[layer]);
                let all = self.tracks.iter().filter(|t| t.floor.is_none()).map(|t| (t.class, t.half[layer]));
                let thinnest = all.min_by(|a, b| a.1.total_cmp(&b.1));
                let walls = |(class, half): (usize, f64)| {
                    let walls = walls_of(task).chain(&task.ahead).filter(move |t| t.stops(half) && t.layers >> layer & 1 == 1);
                    let walls = walls.map(|t| (t, task.gap(t, class))).map(|(t, gap)| (t, gap.track + half, gap.air + half));
                    walls.filter(|w| w.1 > 0.0).collect::<Vec<_>>()
                };
                let wishes = lanes(task, grid, layer);
                let old = old.map(|o| &o.shift[layer * grid.sheet..][..grid.sheet]);
                // Some pins are so close to each other that only thinner tracks fit in front of them. What fits for wider ones stays.
                let often = self.often.iter().map(|(class, half)| (*class, half[layer]));
                let mut thinner: Vec<(usize, f64)> = often.chain(thinnest).filter(|t| t.1 < half).collect();
                thinner.sort_by(|a, b| b.1.total_cmp(&a.1));
                thinner.dedup_by_key(|t| t.1);
                let Some(last) = thinner.pop() else { return find_shifts(shadows, walls((class, half)), TRACK_SHIFT, old, &wishes) };
                let mut all = find_shifts(shadows, walls((class, half)), TRACK_SHIFT, old, &HashMap::new());
                for t in thinner {
                    all = find_shifts(shadows, walls(t), TRACK_SHIFT, Some(&all), &HashMap::new());
                }
                find_shifts(shadows, walls(last), TRACK_SHIFT, Some(&all), &wishes)
            });
            self.shift = all.collect();
        }
        for via in &mut self.vias {
            let walls = walls_of(task).filter(|t| t.layers & via.layers != 0 && t.stops_via(&task.classes[via.class], via.size.width));
            let walls = walls.map(|t| (t, task.via_reach(t, via.class, via.size), task.via_air(t, via.class, via.size)));
            let before = old.and_then(|o| o.vias.iter().find(|v| (v.class, v.size, v.layers) == (via.class, via.size, via.layers)));
            let wishes = middles_of_pads(task, grid, via);
            via.shift = find_shifts(shadows, walls.collect(), VIA_SHIFT, before.map(|v| &v.shift[..]), &wishes);
        }
    }

    fn find_walls(&mut self, task: &Task) {
        let grid = &self.grid;
        let shadows = Shadows::new(grid);
        let inside: Vec<bool> = (0..grid.sheet).into_par_iter().map(|i| task.area.contains(grid.point(i))).collect();
        let start: Vec<u32> = inside.iter().map(|&i| if i { FREE } else { BLOCKED }).collect();
        self.cells = vec![0; (self.sheets.len() + self.vias.len()) * grid.sheet];
        let mut all: Vec<&mut [u32]> = self.cells.chunks_exact_mut(grid.sheet).collect();
        let is_used: Vec<bool> = self.sheets.iter().map(|s| s.is_used()).chain(self.vias.iter().map(|_| true)).collect();
        all.par_iter_mut().zip(is_used).for_each(|(cells, is_used)| if is_used { cells.copy_from_slice(&start) } else { cells.fill(BLOCKED) });
        let of_vias = all.split_off(self.sheets.len());
        for layer in 0..grid.layers {
            let things = walls_of(task).filter(|t| t.stops_tracks && t.layers >> layer & 1 == 1);
            let reach = |t: &Thing| {
                let reach = |s: &TrackSheet| match s.floor {
                    _ if !t.stops(s.half) => f64::NEG_INFINITY,
                    Some(_) if t.is_area => 0.0,
                    Some(floor) => task.gap(t, s.class).track.max(floor) + s.half - SLACK,
                    None => task.gap(t, s.class).track + s.half - SLACK,
                };
                self.sheets.iter().filter(|s| s.layer == layer && s.is_used()).map(reach).collect()
            };
            let air = |t: &Thing| {
                let of = |s: &TrackSheet| s.half + task.gap(t, s.class).air.max(s.floor.unwrap_or(0.0));
                self.sheets.iter().filter(|s| s.layer == layer && s.is_used()).map(of).collect()
            };
            let walls: Vec<Wall> = things.map(|thing| Wall { thing, reach: reach(thing), air: air(thing) }).collect();
            let sheet = layer * grid.sheet..(layer + 1) * grid.sheet;
            let shift = &self.shift[sheet];
            let cells = self.sheets.iter().zip(&mut all).filter(|(s, _)| s.layer == layer && s.is_used()).map(|(_, cells)| &mut cells[..]);
            draw_walls(&shadows, shift, &walls, cells.collect(), true);
        }
        for (via, cells) in self.vias.iter().zip(of_vias) {
            let things = walls_of(task).filter(|t| t.layers & via.layers != 0 && t.stops_via(&task.classes[via.class], via.size.width));
            let reach = |t| vec![task.via_reach(t, via.class, via.size) - SLACK];
            let air = |t| vec![task.via_air(t, via.class, via.size)];
            let walls: Vec<Wall> = things.map(|thing| Wall { thing, reach: reach(thing), air: air(thing) }).collect();
            draw_walls(&shadows, &via.shift, &walls, vec![&mut *cells], false);
            // Holes keep a distance even on the same net.
            for h in &task.holes {
                let reach = h.radius + via.size.drill / 2.0 + h.gap.max(task.hole_gap) - SLACK;
                let [x0, y0, x1, y1] = grid.around(&Rect::of([h.a.round(), h.b.round()]), reach + grid.step);
                for i in (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x)) {
                    if point_to_side(shifted(grid.point(i), via.shift[i]), h.a, h.b) < reach {
                        cells[i] |= BLOCKED;
                    }
                }
            }
            if let Some(places) = task.plan.shorts.places.as_ref().filter(|_| via.is_short) {
                for i in 0..grid.sheet {
                    let at = shifted(grid.point(i), via.shift[i]).round();
                    if !places.iter().any(|r| r.contains(at)) {
                        cells[i] |= BLOCKED;
                    }
                }
            }
            // Solder would flow from small pads into vias.
            for pin in task.pins.iter().filter(|p| p.is_pad) {
                let bounds = pin.copper.iter().map(|c| c.1.bounds).fold(Rect::EMPTY, Rect::union);
                let [x0, y0, x1, y1] = grid.around(&bounds, via.size.width / 2.0 + grid.step);
                for i in (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x)) {
                    let at = shifted(grid.point(i), via.shift[i]);
                    if pin.misses(at, via.size, via.is_short.then_some(via.layers)) > 0.0 {
                        cells[i] |= BLOCKED;
                    } else if !via.is_short && pin.has_inside(at, via.size) {
                        self.in_pads[i / 64] |= 1 << (i % 64);
                    }
                }
            }
        }
    }

    /// Marks what is within reach of a line, which depends on the areas that they are in. `classes` are its own and that of the map, or
    /// the other way round if it is `turned`, and `layers` those that both are on.
    #[allow(clippy::too_many_arguments)]
    fn cover_near(&self, task: &Task, map: usize, inside: &[Inside], shift: &[[i16; 2]], line: [Vec2; 2], layers: u32, classes: [usize; 2], turned: bool, reach: &dyn Fn(Gap) -> [f64; 2], out: &mut Vec<Span>) {
        if !inside.is_empty() && let Some(near) = Nearby::new(task, &self.grid, inside, line, layers, classes, turned, &|gap| reach(gap)[0]) {
            let mut wide = Vec::new();
            self.grid.cover(map as u16, shift, line[0], line[1], near.most, &mut wide);
            let distance = |x: usize, y: usize| {
                let i = y * self.grid.columns + x;
                point_to_side(shifted(self.grid.point(i), shift[i]), line[0], line[1])
            };
            return near.keep(&wide, distance, out);
        }
        let [reach, air] = reach(task.usual_gap(classes[0], classes[1], layers));
        self.cover(task, map, shift, line, reach, air, out);
    }

    /// Marks what is within `reach` of a line, or only within `air` where a slot is between them.
    #[allow(clippy::too_many_arguments)]
    fn cover(&self, task: &Task, map: usize, shift: &[[i16; 2]], line: [Vec2; 2], reach: f64, air: f64, out: &mut Vec<Span>) {
        let cuts = task.cuts.as_ref().filter(|c| air < reach && c.are_between(line, reach));
        let Some(cuts) = cuts else { return self.grid.cover(map as u16, shift, line[0], line[1], reach, out) };
        let key = (map, [line[0].x, line[0].y, line[1].x, line[1].y, reach, air].map(f64::to_bits));
        let known = self.near_slots.lock().unwrap().get(&key).cloned();
        let spans = known.unwrap_or_else(|| {
            let (mut spans, mut wide) = (Vec::new(), Vec::new());
            self.grid.cover(map as u16, shift, line[0], line[1], air, &mut spans);
            self.grid.cover(map as u16, shift, line[0], line[1], reach, &mut wide);
            self.grid.keep_near(cuts, shift, line, reach, &wide, &mut spans);
            Maps::settle(&mut spans);
            let spans: Arc<[Span]> = spans.into();
            self.near_slots.lock().unwrap().insert(key, spans.clone());
            spans
        });
        out.extend_from_slice(&spans);
    }

    /// Everything that a track is in the way of.
    #[allow(clippy::too_many_arguments)]
    pub fn cover_line(&self, task: &Task, class: usize, half: f64, layer: usize, a: Vec2, b: Vec2, out: &mut Vec<Span>) {
        let is_near = |s: &TrackSheet| s.is_used() && (s.layer == layer || s.floor.is_none() && task.is_apart(class, s.class));
        for (k, s) in self.sheets.iter().enumerate().filter(|s| is_near(s.1)) {
            let shift = &self.shift[s.layer * self.grid.sheet..];
            // Fills have rules of their own.
            let inside = if s.floor.is_none() { &self.inside[s.layer][..] } else { &[] };
            let reach = |g: Gap| [g.track, g.air].map(|gap| half + s.half + gap.max(s.floor.unwrap_or(0.0)) - SLACK);
            self.cover_near(task, k, inside, shift, [a, b], if s.layer == layer { 1 << layer } else { 0 }, [class, s.class], false, &reach, out);
        }
        for (k, v) in self.vias.iter().enumerate().filter(|(_, v)| v.layers >> layer & 1 == 1 || task.is_apart(class, v.class)) {
            let hole = v.size.drill / 2.0 + task.hole_to_copper;
            let reach = |g: Gap| [g.via, g.air].map(|gap| half + (v.size.width / 2.0 + gap).max(hole) - SLACK);
            self.cover_near(task, self.number_of_via(k), &self.inside[self.grid.layers + k], &v.shift, [a, b], v.layers & 1 << layer, [v.class, class], true, &reach, out);
        }
    }

    /// Everything that a via is in the way of.
    pub fn cover_via(&self, task: &Task, map: usize, class: usize, at: Vec2, out: &mut Vec<Span>) {
        let ViaMap { size, layers, .. } = self.vias[map];
        let is_near = |s: &TrackSheet| s.is_used() && (layers >> s.layer & 1 == 1 || s.floor.is_none() && task.is_apart(class, s.class));
        for (k, s) in self.sheets.iter().enumerate().filter(|s| is_near(s.1)) {
            let far = |gap: f64| (size.width / 2.0 + gap.max(s.floor.unwrap_or(0.0))).max(size.drill / 2.0 + task.hole_to_copper);
            let reach = |g: Gap| [g.via, g.air].map(|g| s.half + far(g) - SLACK);
            let inside = if s.floor.is_none() { &self.inside[s.layer][..] } else { &[] };
            self.cover_near(task, k, inside, &self.shift[s.layer * self.grid.sheet..], [at; 2], layers & 1 << s.layer, [class, s.class], false, &reach, out);
        }
        for (k, v) in self.vias.iter().enumerate().filter(|(_, v)| v.layers & layers != 0 || task.is_apart(class, v.class)) {
            let far = |gap: f64| ((size.width + v.size.width) / 2.0 + gap).max((size.drill + v.size.drill) / 2.0 + task.hole_gap) - SLACK;
            let reach = |g: Gap| [far(g.vias), far(g.air)];
            self.cover_near(task, self.number_of_via(k), &self.inside[self.grid.layers + k], &v.shift, [at; 2], layers & v.layers, [class, v.class], false, &reach, out);
        }
    }

    /// Joins spans that overlap, so that a net counts once in each cell.
    pub fn settle(spans: &mut Vec<Span>) {
        // It mostly consists of parts that are in order.
        spans.sort();
        let mut kept = 0;
        for i in 0..spans.len() {
            let s = spans[i];
            if kept > 0 {
                let last = &mut spans[kept - 1];
                if (last.map, last.row) == (s.map, s.row) && s.from <= last.to {
                    last.to = last.to.max(s.to);
                    continue;
                }
            }
            spans[kept] = s;
            kept += 1;
        }
        spans.truncate(kept);
    }

    /// Counts a net's copper as in the way, or no longer.
    pub fn count(&mut self, spans: &[Span], add: bool) {
        let one = if add { ONE_USE } else { ONE_USE.wrapping_neg() };
        for s in spans {
            self.cells_of(s).iter_mut().for_each(|c| *c = c.wrapping_add(one));
        }
        self.look_again(spans);
    }

    /// Closes points for all nets. Gives who had them.
    pub fn block(&mut self, spans: &[Span]) -> Vec<u32> {
        let mut before = Vec::new();
        for s in spans {
            let cells = self.cells_of(s);
            before.extend(cells.iter().map(|c| *c & BLOCKED));
            cells.iter_mut().for_each(|c| *c |= BLOCKED);
        }
        self.look_again(spans);
        before
    }

    /// Opens points again that [`Maps::block`] closed.
    pub fn unblock(&mut self, spans: &[Span], before: &[u32]) {
        let mut before = before.iter();
        // The last ones first, as some are there twice.
        let owners: Vec<Vec<u32>> = spans.iter().map(|s| before.by_ref().take((s.to - s.from) as usize).copied().collect()).collect();
        for (s, owners) in spans.iter().zip(&owners).rev() {
            self.cells_of(s).iter_mut().zip(owners).for_each(|(c, was)| *c = *c & !BLOCKED | was);
        }
        self.look_again(spans);
    }

    fn cells_of(&mut self, s: &Span) -> &mut [u32] {
        let row = s.map as usize * self.grid.sheet + s.row as usize * self.grid.columns;
        &mut self.cells[row + s.from as usize..row + s.to as usize]
    }

    /// Notes the squares in which something is not as it was.
    fn look_again(&mut self, spans: &[Span]) {
        let grid = &self.grid;
        let sheet = grid.squares();
        let maps = self.sheets.len() + self.vias.len();
        let Changed { squares, noted, .. } = &mut self.changed;
        noted.resize((maps * sheet).div_ceil(64), 0);
        for s in spans {
            // Planes have none.
            if self.sheets.get(s.map as usize).is_some_and(|s| s.floor.is_some()) {
                continue;
            }
            let row = s.map as usize * sheet + s.row as usize / SQUARE * grid.square_columns;
            for i in row + s.from as usize / SQUARE..=row + (s.to as usize - 1) / SQUARE {
                let bit = 1 << (i % 64);
                if noted[i / 64] & bit == 0 {
                    noted[i / 64] |= bit;
                    squares.push(i as u32);
                }
            }
        }
    }

    /// Finds out what is in the squares that were noted, and hands out what has changed.
    pub fn refresh(&mut self) -> Changed {
        let grid = &self.grid;
        let count = self.sheets.len();
        let look = |&i: &u32| {
            let (map, i) = (i as usize / grid.squares(), i as usize % grid.squares());
            let cells = self.numbered(map);
            (map, i, grid.rough(i, |cell| (cells[cell] & BLOCKED == FREE).then_some(cells[cell] >> USE_BITS)))
        };
        let new: Vec<(usize, usize, Rough)> = self.changed.squares.par_iter().with_min_len(1000).map(look).collect();
        for (map, i, rough) in new {
            match map.checked_sub(count) {
                None => self.sheets[map].rough[i] = rough,
                Some(via) => self.vias[via].rough[i] = rough,
            }
        }
        let next = Changed { noted: std::mem::take(&mut self.changed.noted), ..Changed::default() };
        let changed = std::mem::replace(&mut self.changed, next);
        changed.squares.iter().for_each(|&i| self.changed.noted[i as usize / 64] = 0);
        changed
    }
}

impl Grid {
    /// Of these spans, the cells that are nearer to a line than `reach` along the surface.
    fn keep_near(&self, cuts: &Cuts, shift: &[[i16; 2]], line: [Vec2; 2], reach: f64, wide: &[Span], out: &mut Vec<Span>) {
        let around = cuts.around_line(line, reach + self.step);
        let is_near = |p: Vec2, need: f64| cuts.is_near_line(p, line, &around, need);
        let shadow = Shadow::new(self, cuts, &Rect::of(line.map(|p| p.round())), reach, is_near);
        for s in wide {
            let row = s.row as usize;
            let mut start: Option<usize> = None;
            for x in s.from as usize..s.to as usize {
                let i = row * self.columns + x;
                let is_in = match shadow.at(x, row) {
                    Is::Near => true,
                    Is::Behind => false,
                    Is::Unsure => is_near(shifted(self.point(i), shift[i]), reach),
                };
                if is_in {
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

    /// The points closer than `reach` to a line, row by row.
    fn cover(&self, map: u16, shift: &[[i16; 2]], a: Vec2, b: Vec2, reach: f64, out: &mut Vec<Span>) {
        let (a, b) = if a.y <= b.y { (a, b) } else { (b, a) };
        let (near, far) = (reach - 0.75 * self.step, reach + 0.75 * self.step);
        let row = |y: f64| ((y - self.corner.y) / self.step).clamp(0.0, self.rows as f64 - 1.0);
        let (first, last) = (row(a.y - far).ceil() as usize, row(b.y + far).floor() as usize);
        for r in first..=last {
            let y = self.corner.y + r as f64 * self.step;
            let Some((from, to)) = across(a, b, far, y) else { continue };
            let column = |x: f64| (x - self.corner.x) / self.step;
            let from = column(from).ceil().max(0.0) as usize;
            let to = (column(to).floor() + 1.0).clamp(0.0, self.columns as f64) as usize;
            let (sure_from, sure_to) = match across(a, b, near, y) {
                Some((f, t)) => (column(f).ceil().max(0.0) as usize, (column(t).floor() + 1.0).max(0.0) as usize),
                None => (usize::MAX, 0),
            };
            let mut start = None;
            let mut x = from;
            while x < to {
                let is_in = if (sure_from..sure_to).contains(&x) {
                    start = start.or(Some(x));
                    x = sure_to.min(to);
                    continue;
                } else {
                    let i = r * self.columns + x;
                    let p = shifted(Vec2::new(self.corner.x + x as f64 * self.step, y), shift[i]);
                    point_to_side(p, a, b) < reach
                };
                if is_in {
                    start = start.or(Some(x));
                } else if let Some(s) = start.take() {
                    out.push(Span { map, row: r as u16, from: s as u16, to: x as u16 });
                }
                x += 1;
            }
            if let Some(s) = start {
                out.push(Span { map, row: r as u16, from: s as u16, to: to as u16 });
            }
        }
    }
}

/// Where a level line meets the points within `reach` of the line from `a` to `b`, which is not
/// above `a`.
fn across(a: Vec2, b: Vec2, reach: f64, y: f64) -> Option<(f64, f64)> {
    if reach <= 0.0 {
        return None;
    }
    let mut out: Option<(f64, f64)> = None;
    let mut add = |from: f64, to: f64| out = Some(out.map_or((from, to), |o| (o.0.min(from), o.1.max(to))));
    for end in [a, b] {
        let half = reach * reach - (y - end.y).powi(2);
        if half >= 0.0 {
            add(end.x - half.sqrt(), end.x + half.sqrt());
        }
    }
    let d = b - a;
    let long = d.length();
    if long > 0.0 {
        let side = Vec2::new(-d.y, d.x).scaled(reach / long);
        let corners = [a + side, b + side, b - side, a - side];
        for i in 0..4 {
            let (p, q) = (corners[i], corners[(i + 1) % 4]);
            if (p.y <= y) != (q.y <= y) {
                let x = p.x + (q.x - p.x) * (y - p.y) / (q.y - p.y);
                add(x, x);
            }
        }
    }
    out
}

/// Gives each map a sheet for each of its layers, the same to all that are the same there.
fn share_sheets(task: &Task, tracks: &mut [TrackMap], on_layers: &[u32]) -> Vec<TrackSheet> {
    let count = task.classes.len();
    let same: Vec<usize> = (0..count).map(|c| (0..c).find(|&o| task.has_same_gaps(o, c)).unwrap_or(c)).collect();
    let mut sheets: Vec<TrackSheet> = Vec::new();
    for (t, on_layers) in tracks.iter_mut().zip(on_layers) {
        for layer in (0..t.on.len()).filter(|l| on_layers >> l & 1 == 1) {
            // Where there may be no tracks, nothing else matters.
            let (class, half) = if t.half[layer] < WIDEST { (same[t.class], t.half[layer]) } else { (0, f64::INFINITY) };
            let known = sheets.iter().position(|s| (s.layer, s.class, s.half, s.floor) == (layer, class, half, t.floor));
            t.on[layer] = known.unwrap_or_else(|| {
                sheets.push(TrackSheet { layer, class, half, floor: t.floor, rough: Vec::new() });
                sheets.len() - 1
            }) as u16;
        }
    }
    sheets
}

/// What tracks and vias have to stay away from.
fn walls_of(task: &Task) -> impl Iterator<Item = &Thing> {
    task.things.iter().chain(&task.kept)
}

/// Places for some points that are better than their own if there is room for a net, and whether it is known that there is.
type Wishes = HashMap<usize, (u32, Vec2, bool)>;

/// Where points should be so that tracks can leave pads side by side that are hardly further apart
/// than tracks have to be: on the lines through these pads, for a bit in front of them.
fn lanes(task: &Task, grid: &Grid, layer: usize) -> Wishes {
    /// How far the lines go on after the pads, in nanometres. Then there is room to go apart.
    const LONG: f64 = 1_500_000.0;
    let mut out: HashMap<usize, (f64, u32, Vec2)> = HashMap::new();
    for e in task.exits.iter().filter(|e| e.layers >> layer & 1 == 1) {
        let (a, b) = (e.from, e.beyond(LONG));
        let limit = TRACK_SHIFT * grid.step;
        let [x0, y0, x1, y1] = grid.around(&Rect::of([a.round(), b.round()]), limit);
        for i in (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x)) {
            let p = grid.point(i);
            let q = crate::solid::closest(p, a, b);
            let far = (q - p).length();
            if far <= limit && out.get(&i).is_none_or(|o| far < o.0) {
                out.insert(i, (far, e.net, q));
            }
        }
    }
    // The points are the same for all nets, but in front of a pad only its own net matters, with its own width and gaps.
    let things: Vec<&Thing> = walls_of(task).filter(|t| t.stops_tracks && t.layers >> layer & 1 == 1).collect();
    let tree = Tree::new(&things.iter().map(|t| t.solid.bounds).collect::<Vec<Rect>>());
    let widest: Vec<f64> = (0..task.classes.len()).map(|c| things.iter().map(|t| task.gap(t, c).track).fold(0.0, f64::max)).collect();
    let has_room = |net: u32, q: Vec2| {
        let of = &task.nets[net as usize];
        let half = of.neck[layer] / 2.0;
        let mut has_room = true;
        tree.visit(&Rect::of([q.round()]).grown((half + widest[of.class]) as Nm + 1), |k| {
            let t = things[k];
            if t.net != net && t.stops(half) {
                let need = half + task.gap(t, of.class).track - SLACK / 4.0;
                has_room = t.solid.distance(q, need) >= need;
            }
            has_room
        });
        has_room
    };
    out.into_par_iter().map(|(i, (_, net, q))| (i, (net, q, has_room(net, q)))).collect()
}

/// Vias have to be in the middle of pads that are hardly wider than their holes.
fn middles_of_pads(task: &Task, grid: &Grid, via: &ViaMap) -> Wishes {
    let mut out: HashMap<usize, (f64, u32, Vec2)> = HashMap::new();
    for pin in task.pins.iter().filter(|p| (p.takes_vias || via.is_short && p.is_pad) && task.is_alike(task.nets[p.net as usize].class, via.class)) {
        let Some(middle) = pin.middle else { continue };
        let limit = VIA_SHIFT * grid.step;
        for (layers, solid) in &pin.copper {
            let [x0, y0, x1, y1] = grid.around(&solid.bounds, limit);
            for i in (y0..y1).flat_map(|y| (x0..x1).map(move |x| y * grid.columns + x)) {
                let p = grid.point(i);
                let q = middle.closest(p);
                let far = (q - p).length();
                let is_inside = if via.is_short { layers & via.layers != 0 && solid.distance(q, 1.0) == 0.0 } else { pin.has_inside(q, via.size) };
                if far <= limit && is_inside && out.get(&i).is_none_or(|o| far < o.0) {
                    out.insert(i, (far, pin.net, q));
                }
            }
        }
    }
    out.into_iter().map(|(i, (_, net, q))| (i, (net, q, false))).collect()
}

fn find_shifts(shadows: &Shadows<'_>, walls: Vec<(&crate::task::Thing, f64, f64)>, limit: f64, old: Option<&[[i16; 2]]>, wishes: &Wishes) -> Vec<[i16; 2]> {
    let grid = shadows.grid;
    let boxes: Vec<Rect> = walls.iter().map(|w| w.0.solid.bounds).collect();
    let widest = walls.iter().map(|w| w.1).fold(0.0, f64::max);
    let mut near = vec![false; grid.sheet];
    for (b, w) in boxes.iter().zip(&walls) {
        let [x0, y0, x1, y1] = grid.around(b, w.1);
        (y0..y1).for_each(|y| near[y * grid.columns + x0..y * grid.columns + x1].fill(true));
    }
    wishes.keys().for_each(|&i| near[i] = true);
    let tree = Tree::new(&boxes);
    let limit = limit * grid.step;
    let behind: Vec<_> = walls.par_iter().map(|&(t, reach, air)| shadows.of(t, reach + limit, air + limit)).collect();
    let find = |i: usize| -> [i16; 2] {
        let before = old.map(|o| o[i]).filter(|&s| s != [0; 2]);
        if !near[i] && before.is_none() {
            return [0; 2];
        }
        let p = grid.point(i);
        let mut close: Vec<(&crate::task::Thing, f64, f64)> = Vec::new();
        tree.visit(&Rect::of([p.round()]).grown((widest + limit) as Nm + 1), |w| {
            let (thing, reach, air) = walls[w];
            let d = thing.solid.distance(p, reach + limit);
            let is_hidden = || d >= air + limit && behind[w].as_ref().is_some_and(|s| s.hides(thing, [i % grid.columns, i / grid.columns], p, reach + limit));
            if d < reach + limit && !is_hidden() {
                close.push((thing, reach, reach - d));
            }
            true
        });
        let shift = |q: Vec2| {
            let by = (q - p).scaled(1.0 / SHIFT_UNIT);
            [by.x.round() as i16, by.y.round() as i16]
        };
        if let Some(&(net, q, is_sure)) = wishes.get(&i) {
            let mut others = close.iter().filter(|c| c.0.net != net);
            if is_sure || others.all(|c| c.0.solid.distance(q, c.1) >= c.1 - SLACK / 4.0) {
                return shift(q);
            }
        }
        if let Some(before) = before {
            // At most one net has been in the way there. Thinner tracks may find a place where none is.
            let q = shifted(p, before);
            let mut others = close.iter().filter(|c| c.0.solid.distance(q, c.1) < c.1 - SLACK / 2.0).map(|c| c.0.net);
            let first = others.next();
            if first.is_none_or(|f| f != 0 && others.all(|n| n == f)) {
                return first.and_then(|_| squeeze(p, &close, u32::MAX, limit)).map_or(before, shift);
            }
        }
        if close.iter().all(|c| c.2 <= 0.0) {
            return [0; 2];
        }
        // Where every net can be, or else where at least one can.
        if let Some(q) = squeeze(p, &close, u32::MAX, limit) {
            return shift(q);
        }
        close.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut tried = Vec::new();
        for net in close.iter().filter(|c| c.2 > 0.0).map(|c| c.0.net) {
            if net != 0 && !tried.contains(&net) {
                if let Some(q) = squeeze(p, &close, net, limit) {
                    return shift(q);
                }
                tried.push(net);
            }
        }
        [0; 2]
    };
    (0..grid.sheet).into_par_iter().with_min_len(BAND * 8).map(find).collect()
}

/// Looks for a place near `p` that is far enough from everything but the things of one net.
fn squeeze(p: Vec2, close: &[(&crate::task::Thing, f64, f64)], but: u32, limit: f64) -> Option<Vec2> {
    let mut q = p;
    for _ in 0..12 {
        let others = close.iter().filter(|c| c.0.net != but || c.0.net == 0);
        let missing = others.map(|c| (c, c.1 - c.0.solid.distance(q, c.1)));
        let (worst, missing) = missing.max_by(|a, b| a.1.total_cmp(&b.1))?;
        if missing <= SLACK / 4.0 {
            return Some(q);
        }
        if missing > 2.0 * limit {
            return None;
        }
        let (way, _) = worst.0.solid.away(q, worst.1);
        if way == Vec2::default() {
            return None;
        }
        q = q + way.scaled(missing + 10.0);
        if (q - p).length() > limit {
            return None;
        }
    }
    None
}

/// Marks where things are in the way. `maps` are the cells of one layer for each reach of the walls.
fn draw_walls(shadows: &Shadows<'_>, shift: &[[i16; 2]], walls: &[Wall<'_>], maps: Vec<&mut [u32]>, with_steps: bool) {
    let grid = shadows.grid;
    let boxes: Vec<Rect> = walls.iter().map(|w| w.thing.solid.bounds).collect();
    let tree = Tree::new(&boxes);
    let behind = |w: &Wall<'_>| -> Vec<_> { w.reach.iter().zip(&w.air).map(|(&reach, &air)| shadows.of(w.thing, reach, air)).collect() };
    let behind: Vec<Vec<_>> = walls.par_iter().map(behind).collect();
    let widest = walls.iter().flat_map(|w| &w.reach).copied().fold(0.0, f64::max) + 2.0 * grid.step;
    let mut bands: Vec<Vec<&mut [u32]>> = (0..grid.rows.div_ceil(BAND)).map(|_| Vec::new()).collect();
    for map in maps {
        for (band, cells) in map.chunks_mut(BAND * grid.columns).enumerate() {
            bands[band].push(cells);
        }
    }
    bands.into_par_iter().enumerate().for_each(|(band, mut maps)| {
        let first = band * BAND;
        let end = (first + BAND).min(grid.rows);
        let from = grid.point(first * grid.columns).round();
        let to = grid.point(end * grid.columns - 1).round();
        for w in tree.find(&Rect::of([from, to]).grown(widest as Nm)) {
            let wall = &walls[w];
            let solid = &*wall.thing.solid;
            let far = wall.reach.iter().copied().fold(0.0, f64::max);
            let [x0, y0, x1, y1] = grid.around(&solid.bounds, far + 2.0 * grid.step);
            // Most of the box around a slanted track is far from it.
            let slanted = match solid.parts[..] {
                [Part::Bar { a, b, radius }] if a.x != b.x && a.y != b.y => Some((if a.y <= b.y { (a, b) } else { (b, a) }, radius)),
                _ => None,
            };
            for y in y0.max(first)..y1.min(end) {
                let (mut x0, mut x1) = (x0, x1);
                if let Some(((a, b), radius)) = slanted {
                    let Some((from, to)) = across(a, b, radius + far + 2.0 * grid.step, grid.point(y * grid.columns).y) else { continue };
                    let column = |x: f64| ((x - grid.corner.x) / grid.step).max(0.0) as usize;
                    (x0, x1) = (x0.max(column(from)), x1.min(column(to) + 1));
                }
                for x in x0..x1 {
                    let i = y * grid.columns + x;
                    let p = shifted(grid.point(i), shift[i]);
                    let d = solid.distance(p, far + 2.0 * grid.step);
                    if d >= far + grid.step {
                        continue;
                    }
                    for (k, (cells, &reach)) in maps.iter_mut().zip(&wall.reach).enumerate() {
                        let is_hidden = |s: &Arc<Shadow>| d >= wall.air[k] - SLACK && s.hides(wall.thing, [x, y], p, reach);
                        if d < reach + grid.step && behind[w][k].as_ref().is_some_and(is_hidden) {
                            continue;
                        }
                        let cell = &mut cells[i - first * grid.columns];
                        if d < reach {
                            let old = *cell & BLOCKED;
                            let net = if wall.thing.net == 0 { BLOCKED } else { wall.thing.net };
                            let new = if old == FREE || old == net { net } else { BLOCKED };
                            *cell = *cell & !BLOCKED | new;
                        } else if with_steps && d < reach + grid.step {
                            // A step between two points at the same distance to a corner cuts it a
                            // bit. The exact tracks go around it.
                            let cut = (grid.step * grid.step / (4.0 * reach)).min(MOST_CUT);
                            for (bit, (dx, dy)) in STEPS[..4].iter().enumerate() {
                                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                                if nx < 0 || nx as usize >= grid.columns || ny as usize >= grid.rows {
                                    continue;
                                }
                                let n = ny as usize * grid.columns + nx as usize;
                                let q = shifted(grid.point(n), shift[n]);
                                if solid.distance(q, reach) >= reach && solid.distance_to_line(p, q, reach) < reach - cut {
                                    *cell |= 1 << (STEP_BITS + bit as u32);
                                }
                            }
                        }
                    }
                }
            }
        }
    });
}
