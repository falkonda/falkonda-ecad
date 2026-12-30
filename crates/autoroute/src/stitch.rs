//! Vias between the ground areas of all layers. Currents find a short way back through them, no
//! area is left as an antenna, and they lead heat out of chips.

use crate::real::filled;
use crate::solid::{Outline, Solid, point_to_side};
use crate::task::{Task, ViaSize};
use crate::tidy::elbows;
use crate::wishes::Plan;
use crate::world::{Piece, World};
use crate::{Copper, NewVia, Outcome};
use ecad_board::{Board, NetId};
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
pub fn first_ways_down(board: &Board, task: &Task, rules: &Rules) -> Copper {
    if task.plan.no_ground_vias || task.plan.is_for_parts() || !task.pins.iter().any(|p| p.ways_down > 1) || task.planes.is_empty() {
        return Copper::default();
    }
    let mut through = Through::default();
    board.vias.iter().for_each(|v| through.add(v.net.0, v.position.vec()));
    let mut search = Search { task, world: World::new(task), through, found: Vec::new() };
    areas(&filled(board, rules).0, task).iter().for_each(|a| search.serve(a, true));
    copper_of(&search.found, task)
}

/// Adds them to what was routed on a board. Those that were there before come first, also if there is
/// no time for more. Connections that were made stay so.
pub fn add_ground_vias(board: &Board, rules: &Rules, plan: &Arc<Plan>, watch: &Watch, out: &mut Outcome) {
    let adds_more = !plan.no_ground_vias && !watch.is_stopped();
    if !adds_more && plan.vias.is_empty() {
        return;
    }
    let mut routed = board.clone();
    if out.copper.add_to(&mut routed).is_err() {
        return;
    }
    let task = Task::planned(&routed, rules, &Places::new(&routed), plan.clone());
    if task.planes.is_empty() {
        return;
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
    // They cut the planes of other nets a bit, which must not take a connection.
    for round in 0.. {
        const ROUNDS: usize = 5;
        const NEAR: f64 = 2_000_000.0;
        let mut with = routed.clone();
        if found.is_empty() || copper(&found).add_to(&mut with).is_err() {
            return;
        }
        let (poured, now) = filled(&with, rules);
        if now.len() <= gaps.len() {
            let all = areas(&poured, &task);
            found.retain(|f| all.iter().any(|a| a.net == f.net && (a.are_joined(&task, f.at) || !f.track.is_empty() && a.layers(f.at, 0.0) != 0)));
            break;
        }
        let is_known = |g: &Gap| gaps.iter().any(|o| o.net == g.net && o.ends.map(|e| e.at) == g.ends.map(|e| e.at));
        let new: Vec<[Vec2; 2]> = now.iter().filter(|g| !is_known(g)).map(|g| g.ends.map(|e| e.at.vec())).collect();
        let is_near = |f: &Found| new.iter().any(|g| point_to_side(f.at, g[0], g[1]) < NEAR * (1 + round) as f64);
        if round < ROUNDS { found.retain(|f| !is_near(f)) } else { found.clear() }
    }
    out.ground_vias += found.len();
    let new = copper(&found);
    out.copper.tracks.extend(new.tracks);
    out.copper.vias.extend(new.vias);
}
