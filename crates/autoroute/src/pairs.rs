//! Differential pairs that are routed as one wide track.
//!
//! For each two places where both nets of a pair have pads next to each other, there is an extra net
//! with a track as wide as both lines and the gap between them. It starts at a gate: a place in front
//! of the pads that both lines can reach. Once all ways are found, [`split`](crate::split) makes two
//! lines of each.

use crate::grid::STEPS;
use crate::solid::{Part, Solid, side_to_side};
use crate::task::{Net, Pin, SLACK, Task, ViaSize};
use crate::world::{Piece, World};
use ecad_board::{Board, Layer, NetId, Track};
use ecad_geom::{Angle, Nm, Rect, Vec2};
use ecad_intent::{Bus, Intent};
use ecad_rules::{Checker, Item, Kind, Size, Source};
use ecad_signal::{Lines, Place, Stack};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::Arc;

/// Points lie on whole nanometres, so two slanted lines can be that much closer together than they were planned. KiCad
/// forgives that for clearances, but not for the gap of a pair.
const ROUNDED: Nm = 2;
/// What corners need more than the lines and the gap between them.
const CORNER: f64 = 1.0824;
/// Pads further apart than this do not belong together.
const FARTHEST: f64 = 6_000_000.0;
/// See [`Task::join_pairs`].
const MUCH_WIDER: f64 = 1.1;
/// Places where the lines still have to be led to are not worth looking at so close to one where they
/// are, in nanometres.
const NEAR: f64 = 1_000_000.0;
/// As much longer counts a pair that starts side by side farther off, where its lines can leave the pads
/// together: two lines that look for their own ways take more room, and shut others in more often.
const APART: f64 = 7e6;
/// Pairs that are shorter gain nothing.
pub const SHORTEST: f64 = 2_000_000.0;
/// The same for the part of it where both lines are side by side.
const LEAST_COUPLED: f64 = 300_000.0;

/// What it costs more in length if the lines do not come to a gate together.
const OPEN: f64 = 3_000_000.0;

/// How long the straight ends in front of gates are, in pitches. They leave room for a corner there.
pub const STRAIGHT: f64 = 0.75;

/// Two nets that carry one signal, the positive one first, and the sizes for each layer.
#[derive(Clone, PartialEq, Debug)]
pub struct Pair {
    pub nets: [u32; 2],
    pub width: Vec<f64>,
    pub gap: Vec<f64>,
    /// How far apart its tracks have to be at least on each layer.
    pub clearance: Vec<f64>,
    /// How far apart they should be at least where they lie side by side. Close to pads and vias there is not always room for it.
    pub closest: Vec<f64>,
    /// The same between a track and a pad of the other line.
    pub pad_clearance: f64,
    /// Whether its impedance and equal lengths matter. Other pairs should only lie together.
    pub is_fast: bool,
    /// The width and gap to take on each layer where the lines above find no room.
    pub narrow: Vec<(f64, f64)>,
    /// Whether its lines find their ways alone, because there is none where both have room.
    pub is_apart: bool,
    /// A bit for each area where rules want its lines further apart than they are elsewhere, and how far. They only part there,
    /// on the way to their pads.
    pub wide_in: u64,
    pub wide: f64,
}

impl Pair {
    /// Takes thinner lines, if there are any.
    pub fn slim(&mut self) -> bool {
        let old = self.clone();
        (self.width, self.gap) = self.narrow.iter().copied().unzip();
        *self != old
    }

    /// From the middle of one line to that of the other.
    pub fn pitch(&self, layer: usize) -> f64 {
        self.width[layer] + self.gap[layer]
    }
}

/// A place where the two lines are side by side, coming from two pads.
#[derive(Clone, Debug)]
pub struct Gate {
    pub layer: usize,
    pub at: Vec2,
    /// Away from the pads.
    pub way: Vec2,
    /// From the middle of one line to that of the other, towards the positive one.
    pub across: Vec2,
    /// From the pads to a bit before this place, see [`STRAIGHT`].
    pub fans: [Vec<Vec2>; 2],
    /// The parts of them that are not on their pads. Another track of the pair may start there.
    pub outside: [Vec<Vec2>; 2],
    pub half: f64,
    /// Half of the width of both lines side by side.
    pub both: f64,
    /// The middles of the pads.
    pub pads: [Vec2; 2],
    /// What the ways from the pads cost if they are not known yet, see [`Gate::is_open`].
    pub rest: f64,
}

impl Gate {
    /// What is needed in front of the place itself: pieces with half of their widths.
    pub fn pieces(&self) -> impl Iterator<Item = (Vec2, Vec2, f64)> {
        let ends = self.fans.each_ref().map(|f| f[f.len() - 1]);
        let start = (ends[0] + ends[1]).scaled(0.5);
        let fans = self.outside.iter().flat_map(|f| f.windows(2)).map(|p| (p[0], p[1], self.half));
        fans.chain([(start, self.at, self.both)])
    }

    /// Whether two gates cannot be used at the same time. `gap` has to be between their lines. Lines
    /// of the same pair may touch where they are the same net.
    fn is_rival(&self, other: &Gate, is_same_pair: bool, gap: f64) -> bool {
        let lines = |g: &Gate| -> Vec<(Option<usize>, Vec2, Vec2, f64)> {
            let fans = g.outside.iter().enumerate().flat_map(|(k, f)| f.windows(2).map(move |p| (Some(k), p[0], p[1])));
            let mut out: Vec<_> = fans.map(|(k, a, b)| (k, a, b, g.half)).collect();
            let ends = g.fans.each_ref().map(|f| f[f.len() - 1]);
            out.push((None, (ends[0] + ends[1]).scaled(0.5), g.at, g.both));
            out
        };
        let others = lines(other);
        self.layer == other.layer && lines(self).iter().any(|a| {
            others.iter().any(|b| {
                let is_same = is_same_pair && a.0.is_some() && a.0 == b.0;
                !is_same && side_to_side(a.1, a.2, b.1, b.2) < a.3 + b.3 + gap - SLACK
            })
        })
    }

    /// Whether the lines only start side by side here. Each finds its own way from its pad to there later,
    /// like other tracks do, maybe through a via.
    pub fn is_open(&self) -> bool {
        self.rest > 0.0
    }

    /// How far it is from the pads, and more where that differs between the lines.
    pub fn cost(&self) -> f64 {
        if self.is_open() {
            return self.rest;
        }
        let long = self.fans.each_ref().map(|f| f.windows(2).map(|w| (w[1] - w[0]).length()).sum::<f64>());
        (long[0] + long[1]) / 2.0 + (long[0] - long[1]).abs()
    }

    /// On which side the positive line is, seen from the pads.
    pub fn side(&self) -> bool {
        self.way.cross(self.across) > 0.0
    }
}

/// Two places of a pair that an extra net connects.
#[derive(Clone, Debug)]
pub struct Link {
    pub pair: usize,
    pub net: u32,
}

/// The two lines of a crystal only load each other if they lie together, so they are no pair here.
pub fn is_of_crystal(intent: &Intent, (p, n): (NetId, NetId)) -> bool {
    [p, n].iter().any(|i| intent.nets[i.0 as usize].bus == Bus::Crystal)
}

/// Finds the pairs of a board, and how wide and how far apart their lines should be.
pub fn find(board: &Board, intent: &Intent, checker: &Checker<'_>, layers: &[Layer], stack: Stack, plane_layers: u32) -> Vec<Pair> {
    let lines = Lines::of(stack);
    let mut known: HashMap<(Place, u64, Nm), Option<Nm>> = HashMap::new();
    let mut out = Vec::new();
    for (p, n) in intent.pairs() {
        let class = checker.rules.net_class(p);
        let net = &intent.nets[p.0 as usize];
        if is_of_crystal(intent, (p, n)) {
            continue;
        }
        let is_fast = net.ohms.is_some() || net.bus.is_fast();
        // What KiCad gives to all classes is not anyone's choice.
        let is_chosen = (class.get(Size::PairWidth), class.get(Size::PairGap)) != (Some(200_000), Some(250_000));
        let mut pair = Pair { nets: [p.0, n.0], width: Vec::new(), gap: Vec::new(), clearance: Vec::new(), closest: Vec::new(), pad_clearance: 0.0, is_fast, narrow: Vec::new(), is_apart: false, wide_in: 0, wide: 0.0 };
        let pads: Vec<Item<'_>> = Item::all(board).filter(|i| matches!(i, Item::Pad(..)) && (i.net() == Some(p) || i.net() == Some(n))).collect();
        for (l, &layer) in layers.iter().enumerate() {
            let track = |net: NetId| Track {
                node: board.doc.root(), start: Default::default(), end: Default::default(), mid: None,
                width: class.get(Size::PairWidth).unwrap_or(200_000), layer, net, locked: false, mask_opening: false, mask_margin: None,
            };
            let (a, b) = (track(p), track(n));
            let width = checker.eval(Kind::TrackWidth, Item::Track(&a), None, Some(layer));
            // Whoever wrote a rule for it has worked it out for the layers of the board.
            let is_ruled = width.as_ref().is_some_and(|w| w.opt_rule.is_some_and(|r| r.source == Source::Custom));
            let width = width.map(|l| l.range);
            let gap = checker.eval(Kind::PairGap, Item::Track(&a), Some(Item::Track(&b)), Some(layer)).map(|l| l.range);
            let clearance = checker.eval(Kind::Clearance, Item::Track(&a), Some(Item::Track(&b)), Some(layer)).map_or(0, |l| l.min());
            let least = width.as_ref().and_then(|w| w.min).unwrap_or(100_000).max(75_000);
            let most = width.as_ref().and_then(|w| w.max).unwrap_or(Nm::MAX);
            let own_gap = class.get(Size::PairGap).unwrap_or(clearance);
            let wish = gap.as_ref().and_then(|g| g.opt).unwrap_or(own_gap);
            let limit = |g: Nm| g.max(gap.as_ref().and_then(|g| g.min).map_or(0, |min| min + ROUNDED)).min(gap.as_ref().and_then(|g| g.max).unwrap_or(Nm::MAX)).max(clearance);
            let gap = limit(wish);
            let ruled = width.as_ref().and_then(|w| w.opt);
            let own = class.get(Size::PairWidth);
            let mut best = (ruled.or(own).unwrap_or(200_000), gap);
            if let Some(ohms) = intent.nets[p.0 as usize].ohms.as_ref().map(|o| o.ohms.ohms).filter(|_| !is_ruled) {
                let place = place_of(layers, l, plane_layers, clearance);
                // Lines far wider than the gap between them hardly couple.
                let good = |gap: Nm, known: &mut HashMap<_, _>| {
                    let width = known.entry((place, ohms.to_bits(), gap)).or_insert_with(|| lines.pair_width_for(&place, ohms, gap, least..=1_000_000));
                    width.filter(|&w| w <= 4 * gap.max(200_000)).map(|w| (w, gap))
                };
                if let Some(found) = good(gap, &mut known).or_else(|| good(limit(clearance), &mut known)) {
                    best = found;
                }
            }
            if !is_fast && !is_chosen && !is_ruled {
                best = (class.get(Size::TrackWidth).unwrap_or(best.0).min(best.0), limit(clearance));
            }
            pair.width.push(best.0.clamp(least, most) as f64);
            pair.gap.push(best.1 as f64);
            let usual = own.into_iter().chain(class.get(Size::TrackWidth)).min().unwrap_or(best.0);
            let slim = usual.min(best.0).clamp(least, most);
            pair.narrow.push((slim as f64, limit(own_gap.min(best.1)) as f64));
            pair.clearance.push(clearance as f64);
            pair.closest.push(limit(clearance).min(gap) as f64);
            for &item in &pads {
                let other = if item.net() == Some(p) { &b } else { &a };
                let gap = checker.eval(Kind::Clearance, Item::Track(other), Some(item), Some(layer)).map_or(0, |l| l.min());
                pair.pad_clearance = pair.pad_clearance.max(gap as f64);
            }
        }
        out.push(pair);
    }
    out
}

/// The planes around a layer, or its neighbours where there are none.
fn place_of(layers: &[Layer], l: usize, plane_layers: u32, clearance: Nm) -> Place {
    let is_plane = |l: &usize| plane_layers >> l & 1 == 1;
    let mut front = (0..l).rev().find(is_plane);
    let mut back = (l + 1..layers.len()).find(is_plane);
    if front.is_none() && back.is_none() {
        front = l.checked_sub(1);
        back = (l + 1 < layers.len()).then_some(l + 1);
    }
    let beside = (layers.len() == 2).then_some(clearance);
    Place { layer: layers[l], front: front.map(|l| layers[l]), back: back.map(|l| layers[l]), beside }
}

/// A pad of each net, next to each other.
struct Station {
    pins: [u32; 2],
    middle: Vec2,
    gates: Vec<Gate>,
}

impl Station {
    /// How many links can start here.
    fn exits(&self) -> usize {
        let mut ways: Vec<(usize, ecad_geom::Pt)> = self.gates.iter().map(|g| (g.layer, g.way.scaled(100.0).round())).collect();
        ways.sort_unstable();
        ways.dedup();
        ways.len().min(2 * self.layers())
    }

    fn layers(&self) -> usize {
        self.gates.iter().fold(0u32, |l, g| l | 1 << g.layer).count_ones() as usize
    }
}

impl Task {
    /// Adds nets for the pairs, and takes the nets of the pairs themselves out.
    pub fn join_pairs(&mut self) -> Vec<Link> {
        let mut links = Vec::new();
        let mut classes: HashMap<(usize, Vec<u64>, [u64; 2]), usize> = HashMap::new();
        let mut plans: Vec<(usize, u32, Vec<Station>)> = Vec::new();
        for (i, pair) in self.pairs.clone().iter().enumerate() {
            let stations = if pair.is_apart { Vec::new() } else { self.stations(pair) };
            if stations.len() < 2 {
                continue;
            }
            let base = self.nets[pair.nets[0] as usize].class;
            // Layers where the lines would have to be much wider than on the outer ones are left out.
            let fat_on = |l: usize| CORNER * pair.pitch(l) + pair.width[l];
            let last = self.layers.len() - 1;
            let is_wished = |l: usize| self.nets[pair.nets[0] as usize].dear.get(l).is_some_and(|d| *d <= 1.0);
            let limit = MUCH_WIDER * fat_on(0).min(fat_on(last));
            let good: Vec<usize> = (0..=last).filter(|&l| l == 0 || l == last || fat_on(l) <= limit || is_wished(l)).collect();
            let own = &self.nets[pair.nets[0] as usize];
            let (dear, alone, goes_down, no_vias) = (own.dear.clone(), own.alone, own.goes_down, own.no_vias);
            let barred = (0..=last).filter(|l| !good.contains(l)).fold(own.barred, |b, l| b | 1 << l);
            let fat: Vec<f64> = (0..=last).map(|l| if good.contains(&l) { fat_on(l) } else { fat_on(0) }).collect();
            let pitch = good.iter().map(|&l| pair.pitch(l)).fold(0.0, f64::max);
            let class = *classes.entry((base, fat.iter().map(|f| f.to_bits()).collect(), [pitch.to_bits(), pair.wide_in])).or_insert_with(|| self.add_class(base, &fat, pitch));
            let net = self.nets.len() as u32;
            self.nets.push(Net { class, width: fat.clone(), neck: fat, narrow: 1.5, barred, dear, alone, goes_down, no_vias, of_pair: Some(i), ..Default::default() });
            plans.push((i, net, stations));
        }
        let mut kept_out: Vec<(usize, u64)> = classes.iter().map(|((.., [_, areas]), &class)| (class, *areas)).filter(|c| c.1 != 0).collect();
        kept_out.sort_unstable();
        for (class, areas) in kept_out {
            self.keep_out(class, areas);
        }
        let world = World::new(self);
        for (i, net, stations) in &mut plans {
            for s in stations.iter_mut() {
                s.gates = self.gates(&world, &self.pairs[*i], *net, s.pins);
            }
            stations.retain(|s| !s.gates.is_empty());
        }
        for (pair, first, stations) in plans {
            // A tree of the shortest links.
            let far = |a: usize, b: usize| (stations[a].middle - stations[b].middle).length();
            let mut left: Vec<usize> = (1..stations.len()).collect();
            let mut done = vec![0];
            let mut tree: Vec<(f64, usize, usize)> = Vec::new();
            while !left.is_empty() && !stations.is_empty() {
                let nearest = |b: usize| done.iter().map(|&a| (far(a, b), a)).min_by(|x, y| x.partial_cmp(y).unwrap()).unwrap();
                let k = (0..left.len()).min_by(|&x, &y| nearest(left[x]).0.total_cmp(&nearest(left[y]).0)).unwrap();
                let (long, a) = nearest(left[k]);
                let b = left.swap_remove(k);
                let is_joined = (0..2).any(|k| self.pins[stations[a].pins[k] as usize].group == self.pins[stations[b].pins[k] as usize].group);
                // Where the lines come together right where they part again, there is nothing to couple.
                let nearest = |g: &Gate| stations[b].gates.iter().map(|h| (g.at - h.at).length()).fold(f64::INFINITY, f64::min);
                let coupled = stations[a].gates.iter().map(nearest).fold(f64::INFINITY, f64::min);
                if long >= SHORTEST && coupled >= LEAST_COUPLED && !is_joined {
                    tree.push((long, a, b));
                }
                done.push(b);
            }
            // Each side of the pads has room for one. The longest links matter most.
            tree.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
            let mut free: Vec<usize> = stations.iter().map(|s| s.exits()).collect();
            tree.retain(|&(_, a, b)| {
                let has_room = free[a] > 0 && free[b] > 0;
                if has_room {
                    free[a] -= 1;
                    free[b] -= 1;
                }
                has_room
            });
            for (i, (_, a, b)) in tree.into_iter().enumerate() {
                let net = if i == 0 { first } else {
                    self.nets.push(Net { pins: Vec::new(), ..self.nets[first as usize].clone() });
                    self.nets.len() as u32 - 1
                };
                let pins = [gate_pin(net, &stations[a]), gate_pin(net, &stations[b])];
                self.nets[net as usize].pins = vec![self.pins.len() as u32, self.pins.len() as u32 + 1];
                self.pins.extend(pins);
                links.push(Link { pair, net });
            }
        }
        for l in &links {
            for n in self.pairs[l.pair].nets {
                self.nets[n as usize].pins.clear();
            }
        }
        links
    }

    fn add_class(&mut self, base: usize, fat: &[f64], pitch: f64) -> usize {
        let mut class = self.classes[base].clone();
        let gap = self.between[base][base].vias;
        // Both vias in a circle, whichever way they lie.
        let both = |v: ViaSize| {
            let apart = via_pitch(v, gap, self.hole_gap, pitch);
            ViaSize { width: v.width + apart, drill: v.drill + apart }
        };
        (class.via, class.small_via) = (both(class.via), class.small_via.map(both));
        (class.width, class.thinnest) = (fat.to_vec(), fat.to_vec());
        class.name += " pair";
        self.classes.push(class);
        for rows in std::iter::once(&mut self.between).chain(self.by_layers.iter_mut().map(|g| &mut g.1)).chain(self.areas.iter_mut().flat_map(|a| [&mut a.both, &mut a.one])) {
            rows.iter_mut().for_each(|row| row.push(row[base]));
            rows.push(rows[base].clone());
        }
        self.gaps.iter_mut().for_each(|row| row.push(row[base]));
        self.classes.len() - 1
    }

    /// The pads of both nets that lie next to each other.
    fn stations(&self, pair: &Pair) -> Vec<Station> {
        let pads = |net: u32| -> Vec<u32> {
            let pins = self.nets[net as usize].pins.iter().copied();
            pins.filter(|&p| self.pins[p as usize].is_pad).collect()
        };
        let [ps, ns] = pair.nets.map(pads);
        let far = |a: u32, b: u32| (self.pins[a as usize].center - self.pins[b as usize].center).length();
        let mut all: Vec<(f64, u32, u32)> = ps.iter().flat_map(|&p| ns.iter().map(move |&n| (p, n))).map(|(p, n)| (far(p, n), p, n)).collect();
        all.retain(|&(d, ..)| d < FARTHEST);
        let are_apart = |a: &(f64, u32, u32)| self.pins[a.1 as usize].layers() & self.pins[a.2 as usize].layers() == 0;
        all.sort_by(|a, b| are_apart(a).cmp(&are_apart(b)).then(a.0.total_cmp(&b.0)).then((a.1, a.2).cmp(&(b.1, b.2))));
        let mut out: Vec<Station> = Vec::new();
        for (_, p, n) in all {
            if out.iter().all(|s| s.pins[0] != p && s.pins[1] != n) {
                let middle = (self.pins[p as usize].center + self.pins[n as usize].center).scaled(0.5);
                out.push(Station { pins: [p, n], middle, gates: Vec::new() });
            }
        }
        out
    }

    /// Places around two pads where a pair can start.
    fn gates(&self, world: &World<'_>, pair: &Pair, net: u32, pins: [u32; 2]) -> Vec<Gate> {
        let [p, n] = pins.map(|i| &self.pins[i as usize]);
        let apart = p.center - n.center;
        let long = apart.length();
        if long == 0.0 {
            return Vec::new();
        }
        let unit = apart.scaled(1.0 / long);
        let aside = Vec2::new(-unit.y, unit.x);
        let mut out = Vec::new();
        for layer in (0..self.layers.len()).filter(|&l| (p.layers() & n.layers()) >> l & 1 == 1) {
            let look = GateLook { task: self, world, pair, net, pins: [p, n], layer };
            out.extend([aside, aside.scaled(-1.0)].into_iter().filter_map(|way| look.beside(way)));
            for way in [unit, unit.scaled(-1.0)] {
                out.extend([aside, aside.scaled(-1.0)].into_iter().filter_map(|side| look.behind(way, side)));
            }
        }
        let own = &self.nets[net as usize];
        let middle = (p.center + n.center).scaled(0.5);
        let ways = [0, 1].map(|k| Ways::from([p, n][k], middle, self, world, pair.nets[k]));
        let mut open: Vec<Gate> = Vec::new();
        for layer in (0..self.layers.len()).filter(|&l| own.barred >> l & 1 == 0) {
            let is_on_pads = (p.layers() & n.layers()) >> layer & 1 == 1;
            let look = GateLook { task: self, world, pair, net, pins: [p, n], layer };
            let directions = || (0..8).map(|turn| Vec2::new(1.0, 0.0).rotated(Angle(45.0 * turn as f64)));
            let is_new = |out: &[Gate], g: &Gate, far: f64| out.iter().all(|o| o.layer != layer || (o.at - g.at).length() > far);
            for g in directions().filter(|_| is_on_pads).flat_map(|way| look.bent(way)) {
                if is_new(&out, &g, 1_000.0) {
                    out.push(g);
                }
            }
            // Where both lines get to a place side by side, nobody has to look for their ways there.
            let exact = out.clone();
            let is_near = |g: &Gate| exact.iter().any(|o| o.layer == layer && o.way.dot(g.way) > 0.9 && (o.at - g.at).length() < NEAR);
            for g in directions().flat_map(|way| look.open(way, &ways)) {
                if is_new(&out, &g, 1_000.0) && !is_near(&g) {
                    open.push(g);
                }
            }
        }
        let more = if out.is_empty() { 0.0 } else { APART };
        out.extend(open.into_iter().map(|g| Gate { rest: g.rest + more, ..g }));
        out
    }
}

/// A gate by the numbers of its pin and in there.
pub type GateId = (u32, u32);

/// For each gate, the nets and gates that cannot be used at the same time.
pub fn rivals(task: &Task) -> HashMap<GateId, Vec<(u32, GateId)>> {
    let mut all: Vec<(u32, GateId, &Gate, Rect)> = Vec::new();
    for (i, p) in task.pins.iter().enumerate() {
        for (k, g) in p.gates.iter().enumerate() {
            let points = g.outside.iter().flatten().chain([&g.at]).map(|p| p.round());
            all.push((p.net, (i as u32, k as u32), g, Rect::of(points).grown(g.both as Nm)));
        }
    }
    let mut out: HashMap<GateId, Vec<(u32, GateId)>> = HashMap::new();
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            if a.0 == b.0 || a.2.layer != b.2.layer {
                continue;
            }
            let gap = task.gap_at([a, b].map(|x| task.nets[x.0 as usize].class), 1 << a.2.layer, a.2.at).track;
            let is_same_pair = task.nets[a.0 as usize].of_pair == task.nets[b.0 as usize].of_pair;
            if a.3.grown(gap as Nm).touches(&b.3) && a.2.is_rival(b.2, is_same_pair, gap) {
                out.entry(a.1).or_default().push((b.0, b.1));
                out.entry(b.1).or_default().push((a.0, a.1));
            }
        }
    }
    out
}

/// How far it is from a pad to the places around it for a line of a pair, on all layers, past everything
/// that cannot move.
struct Ways {
    corner: Vec2,
    /// How many places there are in each direction.
    count: usize,
    /// By layers, then rows.
    far: Vec<f64>,
}

impl Ways {
    const STEP: f64 = 125_000.0;
    /// How far around the middle of both pads.
    const AROUND: f64 = 4_000_000.0;

    fn from(pin: &Pin, middle: Vec2, task: &Task, world: &World<'_>, net: u32) -> Ways {
        let count = (2.0 * Ways::AROUND / Ways::STEP) as usize + 1;
        // One of the places is the middle of the pad.
        let first = |pad: f64, middle: f64| pad - ((pad - middle + Ways::AROUND) / Ways::STEP).round() * Ways::STEP;
        let corner = Vec2::new(first(pin.center.x, middle.x), first(pin.center.y, middle.y));
        let (sheet, own) = (count * count, &task.nets[net as usize]);
        let class = &task.classes[own.class];
        let every = (1u32 << task.layers.len()) - 1;
        let mut out = Ways { corner, count, far: vec![f64::INFINITY; sheet * task.layers.len()] };
        let place = |i: usize| corner + Vec2::new((i % count) as f64, (i / count) as f64).scaled(Ways::STEP);
        // Whether there is room for a track and for a via, once it is known.
        let mut room: Vec<Option<bool>> = vec![None; out.far.len()];
        let mut room_for_via: Vec<Option<bool>> = vec![None; sheet];
        let mut heap = BinaryHeap::new();
        if let Some(start) = out.index(pin.center) {
            for layer in (0..task.layers.len()).filter(|&l| pin.layers() >> l & 1 == 1) {
                out.far[layer * sheet + start] = 0.0;
                heap.push((Reverse(0), layer * sheet + start));
            }
        }
        while let Some((Reverse(cost), i)) = heap.pop() {
            let (layer, at) = (i / sheet, i % sheet);
            if cost as f64 > out.far[i] + 1.0 {
                continue;
            }
            let mut go = |to: usize, cost: f64, out: &mut Ways| {
                if cost + 1.0 < out.far[to] {
                    out.far[to] = cost;
                    heap.push((Reverse(cost as u64), to));
                }
            };
            if own.barred >> layer & 1 == 0 {
                for (dx, dy) in STEPS {
                    let (x, y) = ((at % count) as i32 + dx, (at / count) as i32 + dy);
                    if x < 0 || y < 0 || x as usize >= count || y as usize >= count {
                        continue;
                    }
                    let there = y as usize * count + x as usize;
                    let to = layer * sheet + there;
                    let half = class.thinnest[layer] / 2.0;
                    let is_free = || world.fits(&Piece { net, layers: 1 << layer, a: place(there), b: place(there), half, drill: 0.0 });
                    if *room[to].get_or_insert_with(is_free) {
                        go(to, cost as f64 + Ways::STEP * f64::hypot(dx as f64, dy as f64), &mut out);
                    }
                }
            }
            let via = Piece { net, layers: every, a: place(at), b: place(at), half: class.via.width / 2.0, drill: class.via.drill };
            if !own.no_vias && *room_for_via[at].get_or_insert_with(|| world.fits(&via)) {
                (0..task.layers.len()).filter(|&l| l != layer).for_each(|l| go(l * sheet + at, cost as f64 + task.via_price * 1e6, &mut out));
            }
        }
        out
    }

    fn index(&self, p: Vec2) -> Option<usize> {
        let [x, y] = [p.x - self.corner.x, p.y - self.corner.y].map(|v| (v / Ways::STEP).round());
        let is_inside = |v: f64| v >= 0.0 && v < self.count as f64;
        (is_inside(x) && is_inside(y)).then_some(y as usize * self.count + x as usize)
    }

    fn to(&self, layer: usize, p: Vec2) -> f64 {
        self.index(p).map_or(f64::INFINITY, |i| self.far[layer * self.count * self.count + i])
    }

    /// Some of the places, spread evenly.
    fn places(&self) -> impl Iterator<Item = Vec2> {
        const EVERY: usize = 2;
        let at = |i: usize| (i * EVERY) as f64 * Ways::STEP;
        let count = self.count.div_ceil(EVERY);
        (0..count * count).map(move |i| (self.corner + Vec2::new(at(i % count), at(i / count))).round().vec())
    }
}

/// Looks for gates of two pads on one layer.
struct GateLook<'a> {
    task: &'a Task,
    world: &'a World<'a>,
    pair: &'a Pair,
    net: u32,
    pins: [&'a Pin; 2],
    layer: usize,
}

impl GateLook<'_> {
    const STEP: f64 = 50_000.0;
    /// How far from the edges of the pads a gate may be.
    const FAR: f64 = 4_000_000.0;

    fn farthest(&self) -> f64 {
        let size = |p: &Pin| p.copper.iter().map(|c| c.1.bounds.size()).map(|s| s.0.max(s.1) as f64 / 2.0).fold(0.0, f64::max);
        GateLook::FAR + size(self.pins[0]).max(size(self.pins[1]))
    }

    /// Both lines leave to the same side of the pads and come together there.
    fn beside(&self, way: Vec2) -> Option<Gate> {
        let [p, n] = self.pins;
        let apart = p.center - n.center;
        let long = apart.length();
        let middle = (p.center + n.center).scaled(0.5);
        let pitch = self.pair.pitch(self.layer);
        let across = apart.scaled(pitch / 2.0 / long);
        let slant = (long / 2.0 - pitch / 2.0).abs();
        let end = STRAIGHT * pitch;
        let first = slant + end;
        (0..((self.farthest() - first) / GateLook::STEP).max(0.0) as usize).find_map(|i| {
            let far = first + i as f64 * GateLook::STEP;
            let at = middle + way.scaled(far);
            self.gate(at, way, across, || [(p, 1.0), (n, -1.0)].map(|(pin, side)| {
                vec![pin.center, pin.center + way.scaled(far - slant - end), at + across.scaled(side) - way.scaled(end)]
            }))
        })
    }

    /// One pad is behind the other one, and its line goes past that on a side.
    fn behind(&self, way: Vec2, side: Vec2) -> Option<Gate> {
        /// How far it may have to go aside, and in which steps. Between pads there is often hardly room.
        const ASIDE: f64 = 2_500_000.0;
        const FINE: f64 = 10_000.0;
        let [p, n] = self.pins;
        let is_first = (p.center - n.center).dot(way) > 0.0;
        let (front, back) = if is_first { (p, n) } else { (n, p) };
        let long = (front.center - back.center).length();
        let pitch = self.pair.pitch(self.layer);
        let end = STRAIGHT * pitch;
        let net = self.pair.nets[is_first as usize];
        let past = front.on(self.layer)?.bounds.size();
        let past = (past.0.max(past.1) / 2) as f64;
        let fits = |o: f64, half: f64| {
            let from = back.center + way.scaled(o) + side.scaled(o);
            let to = front.center + way.scaled(past) + side.scaled(o);
            (to - from).dot(way) > 0.0 && [(from, to), (back.center, from)].into_iter().all(|(a, b)| {
                self.world.fits(&Piece { net, layers: 1 << self.layer, a, b, half, drill: 0.0 })
            })
        };
        let offs = || (0..((ASIDE - pitch) / FINE) as usize).map(|i| pitch + i as f64 * FINE);
        let off = self.halves().into_iter().find_map(|half| offs().find(|&o| fits(o, half)))?;
        let across = side.scaled(if is_first { -pitch / 2.0 } else { pitch / 2.0 });
        let slant = off - pitch;
        let first = (slant + end).max(end + past);
        (0..((self.farthest() - first) / GateLook::STEP).max(0.0) as usize).find_map(|i| {
            let far = first + i as f64 * GateLook::STEP;
            let at = front.center + way.scaled(far) + side.scaled(off - pitch / 2.0);
            self.gate(at, way, across, || {
                let of_front = vec![front.center, front.center + way.scaled(far - slant - end), front.center + way.scaled(far - end) + side.scaled(slant)];
                let of_back = vec![back.center, back.center + (way + side).scaled(off), back.center + way.scaled(long + far - end) + side.scaled(off)];
                if is_first { [of_front, of_back] } else { [of_back, of_front] }
            })
        })
    }

    /// The first place in a direction that both lines reach from their pads with one or two bends.
    fn bent(&self, way: Vec2) -> Option<Gate> {
        let [p, n] = self.pins;
        let middle = (p.center + n.center).scaled(0.5);
        let across = self.across(middle + way, way);
        let end = way.scaled(STRAIGHT * self.pair.pitch(self.layer));
        (0..(self.farthest() / GateLook::STEP) as usize).map(|i| (middle + way.scaled(i as f64 * GateLook::STEP)).round().vec()).find_map(|at| {
            if !self.has_room(at, way, across) {
                return None;
            }
            let ways = [(0, 1.0), (1, -1.0)].map(|(k, side): (usize, f64)| {
                let (from, to) = (self.pins[k].center, at + across.scaled(side) - end);
                let mut ways: Vec<Vec<Vec2>> = crate::tidy::elbows(from, to).into_iter().map(|e| vec![from, e, to]).collect();
                ways.retain(|w| (w[2] - w[1]).dot(way) > -1.0);
                ways
            });
            let both = ways[0].iter().flat_map(|a| ways[1].iter().map(move |b| [a.clone(), b.clone()]));
            both.filter_map(|fans| self.gate(at, way, across, || fans.clone())).min_by(|a, b| a.cost().total_cmp(&b.cost()))
        })
    }

    /// The best places for both lines to come together that head into a direction, by how far it is there
    /// from the pads for each of them.
    fn open(&self, way: Vec2, ways: &[Ways; 2]) -> Vec<Gate> {
        const MOST: usize = 2;
        /// How far they have to be apart.
        const APART: f64 = 1_000_000.0;
        let end = way.scaled(STRAIGHT * self.pair.pitch(self.layer));
        let half = self.pair.width[self.layer] / 2.0;
        let mut all: Vec<(f64, Vec2, Vec2)> = ways[0].places().filter_map(|at| {
            let across = self.across(at, way);
            let long = [(0, 1.0), (1, -1.0)].map(|(k, side): (usize, f64)| ways[k].to(self.layer, at + across.scaled(side) - end));
            let cost = OPEN + long[0] + long[1] + (long[0] - long[1]).abs();
            cost.is_finite().then_some((cost, at, across))
        }).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<Gate> = Vec::new();
        for (rest, at, across) in all {
            if out.iter().all(|g| (g.at - at).length() >= APART) && self.has_room(at, way, across) {
                let fans = [1.0, -1.0].map(|side| vec![(at + across.scaled(side) - end).round().vec()]);
                out.push(Gate { layer: self.layer, at, way, across, outside: fans.clone(), fans, half, both: self.pair.pitch(self.layer) / 2.0 + half, pads: self.pins.map(|p| p.center), rest });
                if out.len() == MOST {
                    break;
                }
            }
        }
        out
    }

    /// Towards the positive line, so that the lines do not cross on their ways to a place.
    fn across(&self, at: Vec2, way: Vec2) -> Vec2 {
        let [p, n] = self.pins.map(|p| p.center);
        let left = Vec2::new(-way.y, way.x).scaled(self.pair.pitch(self.layer) / 2.0);
        // How far the positive one is on the left, seen from there.
        let is_left = (p - at).cross(n - at) < 0.0;
        let is_ahead = ((p + n).scaled(0.5) - at).dot(way) > 0.0;
        if (p - n).dot(left).abs() > 0.01 * (p - n).length() * left.length() {
            left.scaled((p - n).dot(left).signum())
        } else {
            left.scaled(if is_left != is_ahead { 1.0 } else { -1.0 })
        }
    }

    /// The widths that lines may have at the pads, halved, the best first.
    fn halves(&self) -> Vec<f64> {
        let width = self.pair.width[self.layer];
        let thinnest = self.task.classes[self.task.nets[self.pair.nets[0] as usize].class].thinnest[self.layer];
        let mut out = vec![width / 2.0, width.min(self.pins[0].width).min(self.pins[1].width).max(thinnest) / 2.0, thinnest / 2.0];
        out.dedup();
        out
    }

    /// Whether both lines fit side by side at a place and a bit before it.
    fn has_room(&self, at: Vec2, way: Vec2, across: Vec2) -> bool {
        let (layer, pair, world) = (self.layer, self.pair, self.world);
        let half = self.task.nets[self.net as usize].width[layer] / 2.0;
        self.task.area.contains(at)
            && world.fits(&Piece { net: self.net, layers: 1 << layer, a: at, b: at + way.scaled(GateLook::STEP), half, drill: 0.0 })
            && [1.0, -1.0].iter().zip(pair.nets).all(|(&side, net)| {
                let to = at + across.scaled(side);
                let from = to - way.scaled(STRAIGHT * pair.pitch(layer));
                world.fits(&Piece { net, layers: 1 << layer, a: from, b: to, half: pair.width[layer] / 2.0, drill: 0.0 })
            })
    }

    /// A gate at a place, if there is room for it.
    fn gate(&self, at: Vec2, way: Vec2, across: Vec2, fans: impl Fn() -> [Vec<Vec2>; 2]) -> Option<Gate> {
        let (layer, pair, world) = (self.layer, self.pair, self.world);
        let (layers, pitch) = (1 << layer, pair.pitch(layer));
        if !self.has_room(at, way, across) {
            return None;
        }
        let fans = fans().map(|f| f.iter().map(|p| p.round().vec()).collect::<Vec<_>>());
        let apart = {
            let both = fans[0].windows(2).flat_map(|a| fans[1].windows(2).map(move |b| (a, b)));
            both.map(|(a, b)| side_to_side(a[0], a[1], b[0], b[1])).fold(f64::INFINITY, f64::min)
        };
        let fits = |half: f64| {
            (0..2).all(|k| fans[k].windows(2).filter(|w| w[0] != w[1]).all(|w| {
                world.fits(&Piece { net: pair.nets[k], layers, a: w[0], b: w[1], half, drill: 0.0 })
            }))
        };
        let half = self.halves().into_iter().find(|&h| apart - 2.0 * h >= pair.clearance[layer] - 1.0 && fits(h))?;
        let fans = fans.map(crate::route::straightened);
        let outside = [0, 1].map(|k| {
            let pad = self.pins[k].on(layer);
            far_part(&fans[k], |q| pad.is_none_or(|s| s.distance(q, 1.0) > 0.0))
        });
        Some(Gate { layer, at, way, across, fans, outside, half, both: (pitch + pair.width[layer]) / 2.0, pads: self.pins.map(|p| p.center), rest: 0.0 })
    }
}

/// A path from where it is far enough from something.
fn far_part(path: &[Vec2], is_far: impl Fn(Vec2) -> bool) -> Vec<Vec2> {
    const STEP: f64 = 10_000.0;
    for (i, w) in path.windows(2).enumerate() {
        let count = ((w[1] - w[0]).length() / STEP).ceil().max(1.0) as usize;
        for k in 0..count {
            let at = w[0] + (w[1] - w[0]).scaled(k as f64 / count as f64);
            if is_far(at) {
                let mut out = vec![at];
                out.extend_from_slice(&path[i + 1..]);
                return out;
            }
        }
    }
    path[path.len() - 1..].to_vec()
}

/// How far apart the middles of the two vias of a pair are.
pub fn via_pitch(via: ViaSize, gap: f64, hole_gap: f64, pitch: f64) -> f64 {
    (via.width + gap).max(via.drill + hole_gap).max(pitch)
}

fn gate_pin(net: u32, s: &Station) -> Pin {
    /// Of the dots that stand for gates.
    const DOT: f64 = 1_000.0;
    let mut layers: Vec<usize> = s.gates.iter().map(|g| g.layer).collect();
    layers.dedup();
    let copper = layers.iter().map(|&l| {
        let own = s.gates.iter().filter(|g| g.layer == l);
        let parts: Vec<Part> = own.map(|g| Part::Bar { a: g.at, b: g.at, radius: DOT }).collect();
        let boxes: Vec<Rect> = s.gates.iter().filter(|g| g.layer == l).map(|g| Rect::of([g.at.round()]).grown(DOT as Nm)).collect();
        let bounds = boxes.iter().copied().fold(Rect::EMPTY, Rect::union);
        (1 << l, Arc::new(Solid { parts, boxes, bounds }))
    });
    Pin {
        net, node: None, copper: copper.collect(), center: s.middle, width: 2.0 * DOT, is_pad: false, takes_vias: false, keeps_solder: false, is_contact: false, is_below_chip: false, ways_down: 1, middle: None,
        // No pad has these numbers.
        group: u32::MAX - s.pins[0], joints: Vec::new(), gates: s.gates.clone(),
    }
}
