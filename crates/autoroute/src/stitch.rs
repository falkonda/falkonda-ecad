//! Vias between the ground areas of all layers. Currents find a short way back through them, no
//! area is left as an antenna, and they lead heat out of chips.

use ecad_fill::filled;
use crate::solid::{Outline, Solid, point_to_side};
use crate::task::{Pin, Task, ViaSize};
use crate::tidy::elbows;
use crate::wishes::Plan;
use crate::world::{Piece, World};
use crate::{Copper, NewVia, Outcome, ends};
use ecad_board::{Board, Layer, NetId};
use ecad_compute::Watch;
use ecad_connect::Gap;
use ecad_geom::{Rect, Vec2};
use ecad_poly::{Polygon, PolySet};
use ecad_rules::Rules;
use ecad_shape::Places;
use std::collections::HashMap;
use std::sync::Arc;

/// At most so far each place of a ground area is from the next via, in nanometres, and with very fast
/// signals.
const APART: f64 = 10_000_000.0;
const CLOSE: f64 = 5_000_000.0;

/// How far they are apart so that ground areas are short next to the waves of the fastest signal, whose
/// edges take so many picoseconds: a twentieth of its wavelength in the board.
fn apart(edge: f64) -> f64 {
    /// In nanometres in a picosecond.
    const SPEED: f64 = 150_000.0;
    const KNEE: f64 = 0.35;
    (SPEED * edge / KNEE / 20.0).clamp(CLOSE, APART)
}

/// A fast signal that changes the layer has a ground via this close.
const BESIDE: f64 = 1_500_000.0;
/// From one via to the next in them, at least.
const PITCH: f64 = 1_200_000.0;
/// So many side by side are enough in the largest pads, as their own copper spreads the heat to all of them.
const ACROSS: i32 = 5;

/// The filled areas of a net, by layer.
struct Areas {
    net: u32,
    fills: Vec<Outline>,
    /// Each of them by itself.
    pieces: Vec<Vec<Outline>>,
}

impl Areas {
    /// The layers where a circle is within them.
    fn layers(&self, at: Vec2, radius: f64) -> u32 {
        let is_in = |o: &Outline| o.contains(at) && (radius == 0.0 || o.distance_to_sides(at, radius) >= radius);
        self.fills.iter().enumerate().fold(0, |all, (l, o)| all | (is_in(o) as u32) << l)
    }

    fn are_several(&self, at: Vec2, radius: f64) -> bool {
        self.layers(at, radius).count_ones() > 1
    }

    /// Whether an area joins a pad with a place already.
    fn reach(&self, layer: usize, pad: &Solid, at: Vec2) -> bool {
        let touches = |o: &Outline| o.sides().iter().any(|s| pad.distance_to_line(s.0, s.1, 1.0) == 0.0);
        self.pieces[layer].iter().any(|o| o.contains(at) && touches(o))
    }

    /// Whether a via there joins any two of them, or one with a pad.
    fn are_joined(&self, task: &Task, at: Vec2) -> bool {
        let pins = task.nets[self.net as usize].pins.iter().map(|&p| &task.pins[p as usize]).filter(|p| p.is_pad);
        let pads = pins.flat_map(|p| &p.copper).filter(|c| c.1.distance(at, 1.0) == 0.0).fold(0, |all, c| all | c.0);
        let own = self.layers(at, 0.0);
        own != 0 && (own | pads).count_ones() > 1
    }
}

/// The areas of all nets.
fn areas(board: &Board, task: &Task) -> Vec<Areas> {
    let mut nets: Vec<u32> = task.planes.iter().map(|p| p.net).filter(|&n| !task.nets[n as usize].pins.is_empty()).collect();
    nets.sort_unstable();
    nets.dedup();
    let of = |net: u32| {
        let on = |&layer| {
            let fills = board.zones.iter().filter(|z| z.net.0 == net && z.keepout.is_none()).flat_map(|z| &z.fills).filter(|f| f.layer == layer);
            let polygons = fills.map(|f| Polygon { outline: ecad_shape::item::ring_of(&f.outline), holes: Vec::new() });
            PolySet { polygons: polygons.collect() }
        };
        let sets: Vec<PolySet> = task.layers.iter().map(on).collect();
        let pieces = |set: &PolySet| set.polygons.iter().map(|p| Outline::new(&PolySet { polygons: vec![p.clone()] })).collect();
        Areas { net, fills: sets.iter().map(Outline::new).collect(), pieces: sets.iter().map(pieces).collect() }
    };
    nets.into_iter().map(of).collect()
}

/// Where each net goes through the board, by its squares.
#[derive(Default)]
struct Through(HashMap<(u32, i32, i32), Vec<Vec2>>);

impl Through {
    fn square(at: f64) -> i32 {
        (at / APART).floor() as i32
    }

    fn add(&mut self, net: u32, at: Vec2) {
        self.0.entry((net, Through::square(at.x), Through::square(at.y))).or_default().push(at);
    }

    /// Where it does so closer than `far` to a place.
    fn near(&self, net: u32, at: Vec2, far: f64) -> impl Iterator<Item = Vec2> {
        let of = move |v: f64| Through::square(v - far)..=Through::square(v + far);
        let squares = of(at.x).flat_map(move |x| of(at.y).map(move |y| (net, x, y)));
        squares.filter_map(|s| self.0.get(&s)).flatten().copied().filter(move |t| (*t - at).length() < far)
    }

    fn is_near(&self, net: u32, at: Vec2, far: f64) -> bool {
        self.near(net, at, far).next().is_some()
    }
}

struct Search<'a> {
    task: &'a Task,
    world: World<'a>,
    through: Through,
    found: Vec<Found>,
}

/// A new via.
struct Found {
    net: u32,
    at: Vec2,
    size: ViaSize,
    /// From the pad that it is for, if no area joins them.
    track: Vec<Piece>,
}

impl Search<'_> {
    fn piece(&self, net: u32, at: Vec2, size: ViaSize) -> Piece {
        let every = (1u32 << self.task.layers.len()) - 1;
        Piece { net, layers: every, a: at, b: at, half: size.width / 2.0, drill: size.drill }
    }

    fn has_room(&self, net: u32, at: Vec2, size: ViaSize) -> bool {
        self.task.area.contains(at) && !self.task.nets[net as usize].no_vias && self.world.fits(&self.piece(net, at, size))
    }

    /// Takes a place if there is room.
    fn take(&mut self, net: u32, at: Vec2, size: ViaSize) -> bool {
        if !self.has_room(net, at, size) {
            return false;
        }
        self.world.add(self.piece(net, at, size));
        self.through.add(net, at);
        self.found.push(Found { net, at, size, track: Vec::new() });
        true
    }

    /// Gives fast signals a way back where they change the layer.
    fn beside_signals(&mut self, board: &Board, areas: &Areas) {
        const STEP: f64 = 100_000.0;
        const TURNS: usize = 16;
        let size = self.task.class(areas.net as usize).via;
        let vias = board.vias.iter().filter(|v| self.task.nets[v.net.0 as usize].edge.is_some());
        for from in vias.map(|v| v.position.vec()).collect::<Vec<_>>() {
            if self.through.is_near(areas.net, from, BESIDE) {
                continue;
            }
            let rings = (4..=(BESIDE / STEP) as usize).flat_map(|r| (0..TURNS).map(move |t| (r, t)));
            let places = rings.map(|(r, t)| {
                let turn = std::f64::consts::TAU * t as f64 / TURNS as f64;
                (from + Vec2::new(turn.cos(), turn.sin()).scaled(r as f64 * STEP)).round().vec()
            });
            for at in places {
                if areas.are_several(at, size.width / 2.0) && self.take(areas.net, at, size) {
                    break;
                }
            }
        }
    }

    /// Gives each pad on one side a way to an area on another layer that is as short as can be. A plane is
    /// of no use to a chip or its capacitors if their current has to look for a way there first.
    ///
    /// With `is_early`, before anything is routed, only pads that one via is not enough for get their first one.
    /// Between it and everything else there stays room for a track.
    fn serve(&mut self, areas: &Areas, is_early: bool) {
        /// So far from the edge of a pad, in which steps and directions it looks.
        const FAR: f64 = 3_000_000.0;
        const STEP: f64 = 100_000.0;
        const TURNS: usize = 24;
        /// One that is so close to the edge will do for several pads.
        const NEAR: f64 = 1_500_000.0;
        let net = areas.net;
        let own = &self.task.nets[net as usize];
        let size = self.task.class(net as usize).via;
        let pins = own.pins.iter().map(|&p| &self.task.pins[p as usize]).filter(|p| p.is_pad && p.layers().count_ones() == 1 && (!is_early || p.ways_down > 1));
        // Each gets one first, then those that need more get another one.
        let most = if is_early { 1 } else { pins.clone().map(|p| p.ways_down).max().unwrap_or(0) };
        let spare = if is_early { own.neck.iter().copied().fold(0.0, f64::max) + self.task.between[own.class][own.class].track } else { 0.0 };
        let wide = ViaSize { width: size.width + 2.0 * spare, ..size };
        for (count, pin) in (1..=most).flat_map(|k| pins.clone().filter(move |p| p.ways_down >= k).map(move |p| (k, p))) {
            let Some((layers, solid)) = pin.copper.first() else { continue };
            let layer = layers.trailing_zeros() as usize;
            let bounds = solid.bounds;
            let reach = bounds.size().0.max(bounds.size().1) as f64 / 2.0;
            let half = own.width[layer].min(pin.width).max(own.neck[layer]) / 2.0;
            let track = |a: Vec2, b: Vec2| Piece { net, layers: *layers, a, b, half, drill: 0.0 };
            let ways = |world: &World, to: Vec2| {
                let corners = elbows(pin.center, to).map(|c| c.round().vec());
                corners.into_iter().find(|&c| [(pin.center, c), (c, to)].iter().all(|&(a, b)| a == b || world.fits(&track(a, b))))
            };
            let known = self.through.near(net, pin.center, reach + NEAR).filter(|&t| solid.distance(t, NEAR) < NEAR && ways(&self.world, t).is_some()).take(count).count();
            if known >= count || own.barred & layers != 0 {
                continue;
            }
            let rings = (0..((reach + FAR) / STEP) as usize).flat_map(|r| (0..TURNS).map(move |t| (r, t)));
            let places = rings.map(|(r, t)| {
                let turn = std::f64::consts::TAU * t as f64 / TURNS as f64;
                (pin.center + Vec2::new(turn.cos(), turn.sin()).scaled(r as f64 * STEP)).round().vec()
            });
            let place = |at: Vec2, size: ViaSize, wide: ViaSize| {
                let away = solid.distance(at, FAR);
                let is_good = away >= size.width / 2.0 && away < FAR && areas.layers(at, size.width / 2.0) & !layers != 0;
                (is_good && self.has_room(net, at, wide)).then(|| ways(&self.world, at)).flatten().map(|corner| (at, corner, size))
            };
            // Rather a tight place close by than one far away.
            const CLOSE: f64 = 1_000_000.0;
            let found = places.clone().filter(|&at| !is_early || solid.distance(at, FAR) < CLOSE).find_map(|at| place(at, size, wide));
            let found = found.or_else(|| places.clone().filter(|&at| is_early && solid.distance(at, FAR) < CLOSE).find_map(|at| place(at, size, size)));
            // Such as between the two rows of a small chip.
            let small = self.task.class(net as usize).small_via.filter(|_| pin.ways_down > 1 && self.task.class(net as usize).small_in.is_empty());
            let found = found.or_else(|| small.and_then(|s| places.filter(|&at| solid.distance(at, FAR) < CLOSE).find_map(|at| place(at, s, s))));
            if let Some((at, corner, size)) = found
                && self.take(net, at, size)
                && !areas.reach(layer, solid, at)
            {
                let sides = [(pin.center, corner), (corner, at)].into_iter().filter(|w| w.0 != w.1);
                let pieces: Vec<Piece> = sides.map(|(a, b)| track(a, b)).collect();
                pieces.iter().for_each(|p| _ = self.world.add(*p));
                self.found.last_mut().unwrap().track = pieces;
            }
        }
    }

    /// Gives a pad between two pairs a via straight in front of it or behind it, so close that both still can leave.
    fn lead_out(&mut self, areas: &Areas, pad: &Between) {
        const FAR: f64 = 1_000_000.0;
        const STEP: f64 = 50_000.0;
        let (net, pin) = (areas.net, &self.task.pins[pad.pin as usize]);
        let own = &self.task.nets[net as usize];
        let (layers, solid) = &pin.copper[0];
        let layer = layers.trailing_zeros() as usize;
        if own.barred & layers != 0 {
            return;
        }
        let half = own.width[layer].min(pin.width).max(own.neck[layer]) / 2.0;
        let track = |to: Vec2| Piece { net, layers: *layers, a: pin.center, b: to, half, drill: 0.0 };
        let class = self.task.class(net as usize);
        let bounds = solid.bounds.size();
        let steps = ((bounds.0.max(bounds.1) as f64 + FAR) / STEP) as usize;
        let places = (0..=steps).flat_map(|k| [1.0, -1.0].map(|s| (pin.center + pad.way.scaled(s * k as f64 * STEP)).round().vec()));
        // A plug at the edge of a board has pads on both sides, and those behind it need the same way out.
        let of_class = |p: &Pin| &self.task.classes[self.task.nets[p.net as usize].class];
        let is_behind = |p: &&Pin| p.is_pad && p.net != net && p.layers().count_ones() == 1 && p.layers() != *layers && (p.center - pin.center).length() < 3.0 * FAR;
        let behind: Vec<(Vec2, f64)> = self.task.pins.iter().filter(is_behind).map(|p| (p.center, of_class(p).thinnest[p.layers().trailing_zeros() as usize] / 2.0 + self.task.between[own.class][self.task.nets[p.net as usize].class].via)).collect();
        let is_good = |at: Vec2, size: ViaSize| {
            let away = solid.distance(at, 2.0 * FAR);
            let leaves_room = pad.beside.iter().chain(&behind).all(|&(p, room)| (at - p).cross(pad.way).abs() >= size.width / 2.0 + room);
            away >= size.width / 2.0 && away < FAR && leaves_room && areas.layers(at, size.width / 2.0) & !layers != 0 && self.has_room(net, at, size) && self.world.fits(&track(at))
        };
        let sizes = [Some(class.via), class.small_via.filter(|_| class.small_in.is_empty())];
        let found = sizes.into_iter().flatten().find_map(|size| places.clone().find(|&at| is_good(at, size)).map(|at| (at, size)));
        if let Some((at, size)) = found
            && !self.through.near(net, pin.center, bounds.0.max(bounds.1) as f64 / 2.0 + FAR).any(|t| self.world.fits(&track(t)))
            && self.take(net, at, size)
            && !areas.reach(layer, solid, at)
        {
            self.world.add(track(at));
            self.found.last_mut().unwrap().track = vec![track(at)];
        }
    }

    /// Puts some into the large pads of chips, if an area on another layer can take their heat.
    fn cool(&mut self, areas: &Areas) {
        /// More solder than this would run into larger holes.
        const DRILL: f64 = 300_000.0;
        let class = self.task.class(areas.net as usize);
        let size = Some(class.via).filter(|v| v.drill <= DRILL).or(class.small_via).unwrap_or(class.via);
        for &p in &self.task.nets[areas.net as usize].pins {
            let pin = &self.task.pins[p as usize];
            let Some((layers, solid)) = pin.copper.first().filter(|c| pin.is_pad && c.0.count_ones() == 1) else { continue };
            let Some(middle) = pin.middle.filter(|_| pin.is_hot()) else { continue };
            let (width, height) = middle.size();
            let count = |long: f64| ((long - size.width) / PITCH).floor().clamp(0.0, ACROSS as f64 - 1.0) as i32;
            let pitch = |long: f64, count: i32| if count + 1 < ACROSS { PITCH } else { (long - size.width) / count as f64 };
            let (columns, rows) = (count(width), count(height));
            let (across, down) = (pitch(width, columns), pitch(height, rows));
            let grid = (0..=rows).flat_map(|y| (0..=columns).map(move |x| (x, y)));
            let grid = grid.map(|(x, y)| Vec2::new((x as f64 - columns as f64 / 2.0) * across, (y as f64 - rows as f64 / 2.0) * down));
            // Where something on another layer is in the way, there may be room beside it.
            const FINE: f64 = 100_000.0;
            let half = |long: f64| ((long - size.width) / 2.0 / FINE).max(0.0) as i32;
            let (w, h) = (half(width), half(height));
            let between = (-h..=h).flat_map(|y| (-w..=w).map(move |x| Vec2::new(x as f64, y as f64).scaled(FINE)));
            let mut left = (columns + 1) * (rows + 1);
            for off in grid.chain(between) {
                let at = (middle.center + off.rotated(middle.turn)).round().vec();
                let is_inside = solid.depth(at) >= size.width / 2.0 && areas.layers(at, 0.0) & !layers != 0;
                if left > 0 && is_inside && !self.through.is_near(areas.net, at, 0.8 * PITCH) && self.take(areas.net, at, size) {
                    left -= 1;
                }
            }
        }
    }

    /// Spreads some over an area.
    fn spread(&mut self, bounds: Rect, areas: &Areas, apart: f64) {
        /// First in even rows, then where these found no room.
        const FINE: usize = 10;
        let size = self.task.class(areas.net as usize).via;
        for step in [apart, apart / FINE as f64] {
            let (width, height) = bounds.size();
            let count = |long: i64| (long as f64 / step) as usize;
            let rest = |long: i64| (long as f64 - count(long) as f64 * step) / 2.0;
            let first = bounds.min.vec() + Vec2::new(rest(width), rest(height));
            for y in 0..=count(height) {
                for x in 0..=count(width) {
                    let at = (first + Vec2::new(x as f64, y as f64).scaled(step)).round().vec();
                    if !self.through.is_near(areas.net, at, 0.99 * apart) && areas.are_several(at, size.width / 2.0) {
                        self.take(areas.net, at, size);
                    }
                }
            }
        }
    }
}

/// A narrow pad with a pad of a fast pair on both sides, as plugs for fast signals have them.
struct Between {
    pin: u32,
    /// Along it.
    way: Vec2,
    /// The middles of those pads, and how far something else has to stay away from there for a line.
    beside: [(Vec2, f64); 2],
}

fn between_pairs(task: &Task) -> Vec<Between> {
    /// From the middle of a pad to that of the next.
    const PITCH: f64 = 1_000_000.0;
    /// As much longer than wide they are at least. Those of chips with many balls are not.
    const LONG: f64 = 1.3;
    let is_small = |p: &&Pin| p.is_pad && p.layers().count_ones() == 1;
    let of_net = |n: u32| task.nets[n as usize].pins.iter().map(|&p| &task.pins[p as usize]).filter(is_small);
    let mut lines: Vec<(u32, Vec2, f64)> = Vec::new();
    for pair in task.pairs.iter().filter(|p| p.is_fast) {
        let far = |p: &Pin| {
            let layer = p.layers().trailing_zeros() as usize;
            pair.width[layer].min(p.width) / 2.0 + pair.clearance[layer]
        };
        lines.extend(pair.nets.iter().flat_map(|&n| of_net(n)).map(|p| (p.layers(), p.center, far(p))));
    }
    lines.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
    let mut nets: Vec<u32> = task.planes.iter().map(|p| p.net).collect();
    nets.sort_unstable();
    nets.dedup();
    let mut out = Vec::new();
    for i in nets.into_iter().flat_map(|n| &task.nets[n as usize].pins).copied() {
        let pin = &task.pins[i as usize];
        let Some(middle) = pin.middle.filter(|m| is_small(&pin) && m.half.x.max(m.half.y) >= (LONG - 1.0) * pin.width / 2.0 && m.half.x.min(m.half.y) < 1.0) else { continue };
        let along = if middle.half.x > middle.half.y { Vec2::new(1.0, 0.0) } else { Vec2::new(0.0, 1.0) };
        let way = along.rotated(middle.turn);
        let first = lines.partition_point(|l| l.1.x < pin.center.x - PITCH);
        let near = lines[first..].iter().take_while(|l| l.1.x <= pin.center.x + PITCH).filter(|l| l.0 == pin.layers());
        // In the same row, on either side.
        let near = near.filter(|l| (l.1 - pin.center).length() <= PITCH && (l.1 - pin.center).dot(way).abs() < pin.width / 2.0);
        let (left, right): (Vec<_>, Vec<_>) = near.map(|l| (l.1, l.2)).partition(|l| (l.0 - pin.center).cross(way) > 0.0);
        let closest = |of: Vec<(Vec2, f64)>| of.into_iter().min_by(|a, b| (a.0 - pin.center).length().total_cmp(&(b.0 - pin.center).length()));
        if let (Some(a), Some(b)) = (closest(left), closest(right)) {
            out.push(Between { pin: i, way, beside: [a, b] });
        }
    }
    out
}

fn copper_of(found: &[Found], task: &Task) -> Copper {
    let mut copper = Copper::default();
    for f in found {
        f.track.iter().for_each(|p| copper.add(p, task));
        copper.vias.push(NewVia { at: f.at.round(), width: f.size.width as i32, drill: f.size.drill as i32, net: NetId(f.net), in_pad: None, short: None });
    }
    copper
}

/// The first via of each pad that needs several, as close as it goes, before tracks take its place: grounds of
/// switching regulators, of their capacitors and of surge protectors.
///
/// Also of pads between fast pairs, next to which nothing may have room any more once these have their lines.
pub fn first_ways_down(board: &Board, task: &Task, rules: &Rules) -> Copper {
    let is_wanted = !task.plan.no_ground_vias && !task.plan.is_for_parts() && !task.planes.is_empty();
    let shut_in = if is_wanted { between_pairs(task) } else { Vec::new() };
    if !is_wanted || shut_in.is_empty() && !task.pins.iter().any(|p| p.ways_down > 1) {
        return Copper::default();
    }
    let mut through = Through::default();
    board.vias.iter().for_each(|v| through.add(v.net.0, v.position.vec()));
    let mut search = Search { task, world: World::new(task), through, found: Vec::new() };
    let areas = areas(&filled(board, rules).0, task);
    areas.iter().for_each(|a| search.serve(a, true));
    for a in &areas {
        shut_in.iter().filter(|b| task.pins[b.pin as usize].net == a.net).for_each(|b| search.lead_out(a, b));
    }
    copper_of(&search.found, task)
}

/// Adds them to what was routed on a board. Those that were there before come first, also if there is
/// no time for more. Connections that were made stay so.
///
/// Then nothing is moved any more, so that loose ends can go.
pub fn add_ground_vias(board: &Board, rules: &Rules, plan: &Arc<Plan>, watch: &Watch, out: &mut Outcome) {
    let areas = stitched(board, rules, plan, watch, out);
    if watch.is_stopped() || out.copper == Copper::default() {
        return;
    }
    let (task, areas) = areas.unwrap_or_else(|| (Task::planned(board, rules, &Places::new(board), plan.clone()), Vec::new()));
    let is_plane = |net: NetId, layer: Layer, at: Vec2| match areas.iter().find(|a| a.net == net.0) {
        Some(a) => task.layers.iter().position(|l| *l == layer).is_some_and(|l| a.fills[l].contains(at)),
        // Nobody has looked where it has copper.
        None => board.zones.iter().any(|z| z.net == net && z.keepout.is_none() && z.layers.contains(layer)),
    };
    let around = ends::Around { board: Some(board), is_plane: &is_plane, open: &out.open };
    let count = out.copper.tracks.len();
    ends::trim(&task, &mut out.copper, count, &around);
}

/// Adds the vias, and gives the areas as they are filled then.
fn stitched(board: &Board, rules: &Rules, plan: &Arc<Plan>, watch: &Watch, out: &mut Outcome) -> Option<(Task, Vec<Areas>)> {
    let adds_more = !plan.no_ground_vias && !watch.is_stopped();
    if !adds_more && plan.vias.is_empty() {
        return None;
    }
    let mut routed = board.clone();
    out.copper.add_to(&mut routed).ok()?;
    let task = Task::planned(&routed, rules, &Places::new(&routed), plan.clone());
    if task.planes.is_empty() {
        return None;
    }
    let (poured, gaps) = filled(&routed, rules);
    let all = areas(&poured, &task);
    let mut through = Through::default();
    routed.vias.iter().for_each(|v| through.add(v.net.0, v.position.vec()));
    let pads = routed.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.drill.is_some());
    pads.for_each(|p| through.add(p.net.0, p.position.vec()));
    let mut search = Search { task: &task, world: World::new(&task), through, found: Vec::new() };
    for &(net, at, size) in &plan.vias {
        if all.iter().any(|a| a.net == net) && !search.through.is_near(net, at, size.width) {
            search.take(net, at, size);
        }
    }
    if adds_more {
        all.iter().for_each(|a| search.cool(a));
        all.iter().for_each(|a| search.serve(a, false));
        let fastest = task.nets.iter().filter_map(|n| n.edge).fold(f64::INFINITY, f64::min);
        for ground in all.iter().filter(|a| task.nets[a.net as usize].is_ground) {
            search.beside_signals(&routed, ground);
            search.spread(task.bounds, ground, apart(fastest));
        }
    }
    let mut found: Vec<Found> = search.found;
    let copper = |found: &[Found]| copper_of(found, &task);
    let look = |found: &[Found]| {
        let mut with = routed.clone();
        copper(found).add_to(&mut with).ok().map(|()| filled(&with, rules))
    };
    let is_known = |g: &Gap| gaps.iter().any(|o| o.net == g.net && o.ends.map(|e| e.at) == g.ends.map(|e| e.at));
    let is_near = |f: &Found, now: &[Gap], far: f64| {
        now.iter().filter(|g| !is_known(g)).any(|g| point_to_side(f.at, g.ends[0].at.vec(), g.ends[1].at.vec()) < far)
    };
    const NEAR: f64 = 2_000_000.0;
    // They cut the planes of other nets a bit, which must not take a connection.
    let mut poured = None;
    for round in 0.. {
        const ROUNDS: usize = 5;
        if found.is_empty() {
            return Some((task, all));
        }
        let (board, now) = look(&found)?;
        if now.len() <= gaps.len() {
            poured = Some(board);
            break;
        }
        let far = NEAR * (1 + round) as f64;
        if round < ROUNDS { found.retain(|f| !is_near(f, &now, far)) } else { found.clear() }
    }
    // Those that join nothing go again, unless a small piece of copper hangs on one of them by its edge only.
    let all = poured.map_or(Vec::new(), |b| areas(&b, &task));
    let is_of_use = |f: &Found| all.iter().any(|a| a.net == f.net && (a.are_joined(&task, f.at) || !f.track.is_empty() && a.layers(f.at, 0.0) != 0));
    let (mut found, mut others): (Vec<Found>, Vec<Found>) = found.into_iter().partition(is_of_use);
    for far in [NEAR, f64::INFINITY] {
        let now = if others.is_empty() { Vec::new() } else { look(&found).map_or(Vec::new(), |l| l.1) };
        if now.len() <= gaps.len() {
            break;
        }
        let (back, rest) = others.into_iter().partition(|f| is_near(f, &now, far));
        found.extend::<Vec<Found>>(back);
        others = rest;
    }
    out.ground_vias += found.len();
    let new = copper(&found);
    out.copper.tracks.extend(new.tracks);
    out.copper.vias.extend(new.vias);
    Some((task, all))
}
