//! What there is to route, taken from the board itself: pins, obstacles, and the sizes and
//! clearances that the design rules ask for.

use crate::areas::{Area, MOST_AREAS, Tiles, lonely_place};
use crate::cuts::{self, Around, Cuts};
use crate::exits::Exit;
use crate::pairs::{self, Gate, Pair};
use crate::quiet::Quiet;
use crate::solid::{Outline, Part, Solid};
use crate::wishes::Plan;
use ecad_board::{Board, Islands, Layer, LayerSet, NetId, Footprint, Pad, PadCopper, PadKind, PadShape, Track, Unconnected, Via, ViaKind, Zone};
use ecad_connect::Contacts;
use ecad_geom::{Angle, Nm, Pt, Rect, Vec2};
use ecad_intent::{Feed, Intent};
use ecad_poly::{Fit, PolySet};
use ecad_roles::{NetKind, Roles};
use ecad_rules::{Checker, Disallow, Item, Kind, Limit, Looks, Rules, Severity, Size, ZoneConnection};
use ecad_shape::item::{Outlines, hole, pad_center};
use ecad_shape::surface::{Surface, filled};
use ecad_shape::{Shape, closed};
use ecad_sexpr::NodeId;
use ecad_signal::Stack;
use ecad_signal::current::Bar;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// KiCad lets things be this much closer than the rules say, so rounding does not matter.
pub const SLACK: f64 = 300.0;
/// The least distance, for boards whose rules ask for none. Touching is not allowed there either.
pub(crate) const LEAST_GAP: f64 = 1_000.0;
/// No track is made thinner than this, even if the board's rules know no limit, unless its class asks for it.
const THINNEST: Nm = 100_000;
/// How much worse a thin track is that has no current to carry.
const NARROW: f32 = 1.5;
/// The same for supplies with little current, where a wide one is only better. Not worth vias or long ways.
pub const NOT_NICE: f32 = 1.2;

/// So much further tracks go for one via less, in millimetres. The first is for all boards, the others
/// for those where something stays open.
pub const VIA_PRICES: [f64; 6] = [3.0, 2.0, 4.0, 1.5, 2.5, 1.0];

/// Nets for which the rules say the same.
#[derive(Clone, PartialEq, Debug)]
pub struct Class {
    pub name: String,
    /// The usual width of tracks on each layer.
    pub width: Vec<f64>,
    /// The least width that the rules allow there.
    pub thinnest: Vec<f64>,
    /// The largest width that they allow.
    pub widest: Vec<f64>,
    pub via: ViaSize,
    /// For places without room for the usual one.
    pub small_via: Option<ViaSize>,
    /// The areas of the rules that it has to stay in, if it is not allowed all over: often only under a
    /// chip with fine pads.
    pub small_in: Vec<bool>,
    /// The sizes of [`Task::shorts`] for it. They fit everywhere, so in all areas of the rules, too.
    pub shorts: Vec<ViaSize>,
    /// For each area of the rules, the layers where it must have no tracks, and whether no vias.
    pub kept_out: Vec<(u32, bool)>,
    /// The layers where its tracks must stay in those areas, and whether its vias must.
    pub kept_in: (u32, bool),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ViaSize {
    pub width: f64,
    pub drill: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Net {
    pub class: usize,
    /// The width of its tracks on each layer, where there is room.
    pub width: Vec<f64>,
    /// The width near pins that are too close to others for the full width.
    pub neck: Vec<f64>,
    /// How much worse a track is that is thinner than wanted.
    pub narrow: f32,
    pub pins: Vec<u32>,
    /// Its pins in the order in which one line has to pass them, if it must not branch.
    pub chain: Vec<u32>,
    /// The planes that carry this net.
    pub planes: Vec<u32>,
    /// Of supplies and grounds.
    pub power: Option<Power>,
    /// The other net of its pair, and how close their tracks may come.
    pub partner: Option<Partner>,
    /// The number of the pair, for a net that stands for both of its lines.
    pub of_pair: Option<usize>,
    /// The net of the board that it is only a part of, see [`Task::take_apart`].
    pub part_of: Option<u32>,
    /// Layers that it must not use.
    pub barred: u32,
    /// Whether its tracks must stay on their layer.
    pub no_vias: bool,
    /// How much worse each layer is for it than for others. Empty if it is the same.
    pub dear: Vec<f32>,
    /// The layers where a fast signal would have no plane beside it, though it has on others.
    pub alone: u32,
    /// Whether it starts below a chip with so many balls that each should have a via of its own.
    pub goes_down: crate::balls::Down,
    /// The width that a person wants or had, on all layers.
    pub wished: Option<Wide>,
    pub is_ground: bool,
    /// How long its edges take in picoseconds, if they are so fast that its current needs a way back
    /// right next to it.
    pub edge: Option<f64>,
}

/// A width of tracks that a person wants.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wide {
    /// They asked for it.
    Asked(f64),
    /// The tracks had it before.
    Before(f64),
}

impl Net {
    /// The largest neck on some layers.
    pub fn neck_on(&self, layers: u32) -> f64 {
        self.neck.iter().enumerate().filter(|(l, _)| layers >> l & 1 == 1).map(|n| *n.1).fold(0.0, f64::max)
    }
}

/// What is known about the current in a net.
#[derive(Clone, Debug, Default)]
pub struct Power {
    /// The most that it may carry.
    pub amps: Option<f64>,
    /// The pins where it comes from.
    pub feeds: Vec<u32>,
    /// Other pins whose current is known, those of one part together.
    pub known: Vec<(Vec<u32>, f64)>,
    /// The pins that take little of it, such as those of capacitors.
    pub idle: Vec<u32>,
}

/// Something to connect: a pad, or copper that is already there.
#[derive(Clone, Debug)]
pub struct Pin {
    pub net: u32,
    /// Of a pad.
    pub node: Option<NodeId>,
    /// Its shapes, each with the routing layers where it has this shape.
    pub copper: Vec<(u32, Arc<Solid>)>,
    pub center: Vec2,
    /// The width of its narrowest part.
    pub width: f64,
    pub is_pad: bool,
    /// Whether vias may stand in it although it is small, with the whole hole inside.
    pub takes_vias: bool,
    /// Whether it only holds a part that has no heat to lead away, or is the contact of a plug. However large it
    /// is, an open hole in it would only draw the solder off, or wear the plug out.
    pub keeps_solder: bool,
    /// Whether it slides into a socket, so that not even a filled hole may be in it.
    pub is_contact: bool,
    /// It carries heat away below a chip, and has more solder than it needs.
    pub is_below_chip: bool,
    /// How many vias it should have to the areas of its net on other layers, if there are some.
    pub ways_down: usize,
    /// Where tracks end best.
    pub middle: Option<Middle>,
    /// Pins of the same group are connected already.
    pub group: u32,
    /// How planes join it. Where nothing is said, copper that touches is connected.
    pub joints: Vec<Joint>,
    /// The places where a pair of lines can start, for the pins of such pairs.
    pub gates: Vec<Gate>,
}

/// The part of a pad that is far enough from its edges: a line in long ones, a dot in small round or
/// square ones, and a box in large ones.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Middle {
    pub center: Vec2,
    pub half: Vec2,
    pub turn: Angle,
}

impl Pin {
    /// Whether it leads the heat of its part away: a large pad on one side.
    pub fn is_hot(&self) -> bool {
        const LARGE: f64 = 1_500_000.0;
        /// No chip is so large. It is the ground of a frame, a cell or an antenna.
        const HUGE: f64 = 15_000_000.0;
        self.is_pad && (LARGE..HUGE).contains(&self.width) && !self.keeps_solder && self.middle.is_some() && self.copper.first().is_some_and(|c| c.0.count_ones() == 1)
    }

    /// How much is missing until a via of the same net may be at a place: small pads would lose their
    /// solder to one next to them, or to an open hole. `short` are the layers of one that does not go through
    /// the board. Its hole is closed with copper, so it may stand in a pad.
    pub fn misses(&self, at: Vec2, via: ViaSize, short: Option<u32>) -> f64 {
        let half = via.width / 2.0;
        if !self.is_pad || !self.needs_solder(via) {
            return f64::NEG_INFINITY;
        }
        let missing = |solid: &Solid| {
            let off = half - solid.distance(at, half);
            if (self.takes_vias || short.is_some() && !self.is_contact) && off >= half { via.drill / 2.0 - solid.depth(at) } else { off }
        };
        self.copper.iter().filter(|c| short.is_none_or(|s| s & c.0 != 0)).map(|c| missing(&c.1)).fold(f64::NEG_INFINITY, f64::max)
    }

    /// Whether an open hole in it would do harm.
    fn needs_solder(&self, via: ViaSize) -> bool {
        self.keeps_solder || self.width < if self.is_below_chip { SMALL_HOT_PAD } else { SMALL_PAD } * via.width
    }

    /// Whether a via there stands in this pad, so that its hole has to be filled.
    pub fn has_inside(&self, at: Vec2, via: ViaSize) -> bool {
        self.takes_vias && self.needs_solder(via) && self.copper.iter().any(|c| c.1.distance(at, 1.0) == 0.0)
    }
}

/// Tracks need not go further into large pads.
const DEEP: f64 = 750_000.0;

/// Pads that are narrower than this many vias are small.
const SMALL_PAD: f64 = 2.5;
/// The same for those that carry heat away. There is no other way out of them, as pins are all around.
const SMALL_HOT_PAD: f64 = 1.5;

impl Middle {
    fn line(a: Vec2, b: Vec2) -> Middle {
        let d = b - a;
        Middle { center: (a + b).scaled(0.5), half: Vec2::new(d.length() / 2.0, 0.0), turn: Angle(-d.y.atan2(d.x).to_degrees()) }
    }

    /// The width and height of the pad around it, if it is a large one.
    pub fn size(&self) -> (f64, f64) {
        (2.0 * (self.half.x + DEEP), 2.0 * (self.half.y + DEEP))
    }

    /// The closest point in it.
    pub fn closest(&self, p: Vec2) -> Vec2 {
        let own = (p - self.center).rotated(Angle(-self.turn.0));
        let own = Vec2::new(own.x.clamp(-self.half.x, self.half.x), own.y.clamp(-self.half.y, self.half.y));
        self.center + own.rotated(self.turn)
    }
}

/// How a plane joins a pad on a layer.
#[derive(Clone, Debug)]
pub struct Joint {
    pub plane: u32,
    pub layer: usize,
    /// The distance between them, with nothing or only spokes across it.
    pub gap: f64,
    /// Lines from the middle of the pad to where the plane has to be for a spoke.
    pub spokes: Vec<(Vec2, Vec2)>,
    pub width: f64,
    /// How many spokes the rules ask for.
    pub wanted: usize,
}

impl Pin {
    pub fn layers(&self) -> u32 {
        self.copper.iter().fold(0, |l, c| l | c.0)
    }

    pub fn on(&self, layer: usize) -> Option<&Solid> {
        self.copper.iter().find(|c| c.0 >> layer & 1 == 1).map(|c| &*c.1)
    }
}

/// The widest that supplies are planned.
const MOST_WIDTH: f64 = 3e6;
/// The same if a person asks for it. Zones are the better way for more.
pub(crate) const MOST_WISHED: f64 = 5e6;

/// How far the copper of tracks and vias of a class has to stay away.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gap {
    pub track: f64,
    /// Of vias from tracks and other copper.
    pub via: f64,
    /// Of vias from each other.
    pub vias: f64,
    /// Through the air, where a slot makes the way along the surface long enough. Infinite if no
    /// slot helps, since nothing asks for more along the surface.
    pub air: f64,
}

impl Gap {
    /// For what is not in the way of a class at all.
    const NONE: Gap = Gap { track: -1e9, via: -1e9, vias: -1e9, air: f64::INFINITY };

    fn of(track: f64, via: f64) -> Gap {
        Gap { track, via, vias: via, air: f64::INFINITY }
    }

    pub(crate) fn at_least(self, o: Gap) -> Gap {
        // What has no slot to go around needs all of its distance.
        let air = |g: Gap| if g.air < f64::INFINITY { g.air } else { g.track.max(g.via) };
        let has_air = self.air < f64::INFINITY || o.air < f64::INFINITY;
        Gap { track: self.track.max(o.track), via: self.via.max(o.via), vias: self.vias.max(o.vias), air: if has_air { air(self).max(air(o)) } else { f64::INFINITY } }
    }
}

/// The other net of a pair, and how far tracks have to stay away from its tracks and pads.
#[derive(Clone, PartialEq, Debug)]
pub struct Partner {
    pub net: u32,
    /// By layers.
    pub tracks: Arc<[f64]>,
    pub pad: f64,
    /// See [`Pair::wide_in`].
    pub wide_in: u64,
    pub wide: f64,
}

/// Something that does not move and is in the way of other nets.
#[derive(Clone, Debug)]
pub struct Thing {
    pub solid: Arc<Solid>,
    pub layers: u32,
    /// 0 when it is in the way of all nets.
    pub net: u32,
    /// Where in [`Task::gaps`] to find how far each class stays away.
    pub gaps: u32,
    pub stops_tracks: bool,
    pub stops_vias: bool,
    /// Copper, which holes have to stay away from as well.
    pub is_copper: bool,
    /// An area without tracks or vias, or copper on another layer. Planes have areas of their own that they stay out of.
    pub is_area: bool,
    /// The slots near it, if some class may use them.
    pub around: Option<Arc<Around>>,
    /// It is only in the way of tracks whose half width is more than this.
    pub spares: f64,
    /// It is only in the way of the small vias of a class, which are allowed in some areas only.
    pub only_small: bool,
}

impl Thing {
    pub fn stops(&self, half: f64) -> bool {
        self.stops_tracks && (self.spares == 0.0 || half > self.spares)
    }

    pub fn stops_via(&self, class: &Class, width: f64) -> bool {
        self.stops_vias && (!self.only_small || class.small_via.is_some_and(|v| width < v.width + 1.0))
    }

    /// Whether a line that is `far` away is so near only because a slot is between them. It has to be
    /// `need` away along the surface and `air` straight.
    pub fn is_behind_slot(&self, a: Vec2, b: Vec2, far: f64, need: f64, air: f64) -> bool {
        far >= air - SLACK && self.around.as_ref().is_some_and(|r| !r.cuts.is_near(a, b, &self.solid, &r.corners, need))
    }
}

/// A hole that is already there. Others need some distance whatever net they are on.
#[derive(Clone, Copy, Debug)]
pub struct Hole {
    pub a: Vec2,
    pub b: Vec2,
    pub radius: f64,
    pub gap: f64,
}

/// An area that is filled with the copper of a net.
#[derive(Clone, Debug)]
pub struct Plane {
    /// Its place in the board's list of zones.
    pub zone: usize,
    pub net: u32,
    pub layers: u32,
    pub outline: Outline,
    pub bounds: Rect,
    pub clearance: f64,
    pub min_width: f64,
    pub priority: u32,
    /// Pieces without pins stay if they are larger than this, in square nanometres.
    pub keeps: Option<f64>,
}

/// A via that does not go through the whole board: a laser hole between two layers, or one drilled before the
/// board was pressed together.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Short {
    /// A bit for each layer that it joins.
    pub layers: u32,
    /// The least that it may have. Rules may ask for more, see [`Class::shorts`].
    pub size: ViaSize,
    pub kind: ViaKind,
}

impl Short {
    /// Whether it is two laser holes on top of each other, the upper one filled. In the search they are one via: next to each
    /// other they would need twice the room, which is not there between the balls of fine chips.
    pub fn is_stack(&self) -> bool {
        self.kind == ViaKind::Micro && self.layers.count_ones() > 2
    }

    /// The first and the last layer of each hole.
    pub fn holes(&self) -> Vec<(usize, usize)> {
        let (first, last) = (self.layers.trailing_zeros() as usize, 31 - self.layers.leading_zeros() as usize);
        if self.is_stack() { (first..last).map(|l| (l, l + 1)).collect() } else { vec![(first, last)] }
    }
}

#[derive(Clone)]
pub struct Task {
    pub layers: Vec<Layer>,
    /// The thickness of their copper, in millimetres.
    pub thickness: Vec<f64>,
    /// Layers that are meant for planes only.
    pub plane_layers: u32,
    /// How much worse a step on each of them is.
    pub prices: Vec<f32>,
    pub classes: Vec<Class>,
    /// By the numbers of two classes, the most that holds on any layer.
    pub between: Vec<Vec<Gap>>,
    /// The same for some layers each, if rules ask for less on some than on others. Each layer is in one of them then.
    pub by_layers: Vec<(u32, Vec<Vec<Gap>>)>,
    /// Where they have to keep other distances than that, the smallest areas first.
    pub areas: Vec<Area>,
    /// All that rules for distances may name, with their layers.
    pub named: Vec<(u32, Arc<Solid>)>,
    /// Between the edges of two drilled holes.
    pub hole_gap: f64,
    /// Between a hole and the copper of other nets.
    pub hole_to_copper: f64,
    /// The numbers are those of the board.
    pub nets: Vec<Net>,
    pub pins: Vec<Pin>,
    pub things: Vec<Thing>,
    /// The ways out of pads that are very close to each other.
    pub exits: Vec<Exit>,
    /// Where vias inside the board will go down from pads of fine chips. They stop nothing, but the points of the grid are placed so
    /// that tracks get between them.
    pub ahead: Vec<Thing>,
    /// What is only there while ways are searched: the first bit of these.
    pub kept: Vec<Thing>,
    pub holes: Vec<Hole>,
    pub gaps: Vec<Vec<Gap>>,
    pub planes: Vec<Plane>,
    /// Areas without planes, and their layers.
    pub no_planes: Vec<(u32, Solid)>,
    pub area: Outline,
    pub bounds: Rect,
    pub pairs: Vec<Pair>,
    /// One of [`VIA_PRICES`].
    pub via_price: f64,
    /// What a person wants.
    pub plan: Arc<Plan>,
    /// The slots, if rules ask for more along the surface than straight.
    pub cuts: Option<Arc<Cuts>>,
    /// Places that others stay out of if they can.
    pub quiet: Vec<Quiet>,
    /// Vias that need not go through the whole board, if any may be used.
    pub shorts: Vec<Short>,
}

/// Puts layers together on which the same holds.
fn same_layers<T: PartialEq>(all: impl Iterator<Item = (usize, T)>) -> Vec<(u32, T)> {
    let mut out: Vec<(u32, T)> = Vec::new();
    for (layer, what) in all {
        match out.iter_mut().find(|o| o.1 == what) {
            Some(known) => known.0 |= 1 << layer,
            None => out.push((1 << layer, what)),
        }
    }
    out
}

/// The larger one of each two gaps.
fn most(a: &[Vec<Gap>], b: &[Vec<Gap>]) -> Vec<Vec<Gap>> {
    a.iter().zip(b).map(|(a, b)| a.iter().zip(b).map(|(a, b)| a.at_least(*b)).collect()).collect()
}

struct Reader<'a> {
    board: &'a Board,
    checker: Checker<'a>,
    outlines: &'a Outlines<'a>,
    layers: Vec<Layer>,
    /// A net of each class that stands for all of them.
    samples: Vec<NetId>,
    classes: Vec<Class>,
    /// What rules see in the nets of each class, and the nets that they name together with them.
    looks: Vec<(u32, Vec<NetId>)>,
    gaps: Vec<Vec<Gap>>,
    /// Areas that rules may name, and a point in each.
    areas: Vec<(&'a Zone, Pt)>,
    /// If rules ask for a distance along it.
    surface: Option<Surface>,
    /// The vias that do not go through the board, with the least size that each needs anywhere.
    shorts: Vec<Short>,
    /// Areas that rules for distances may name.
    spaces: Vec<Space>,
    /// The other line of each pair, also of those that KiCad does not take for pairs, such as `CLK_P` and `CLK_M`.
    mates: HashMap<NetId, NetId>,
}

/// An area in which tracks may have to keep other distances than elsewhere.
struct Space {
    layers: u32,
    solid: Arc<Solid>,
    /// A point of it that is in as few others as possible.
    at: Pt,
    /// A bit for each of the others that this point is in.
    within: u64,
}

/// All areas with a name, the smallest first. Those on the same layers with the same name and the same others around them are one.
fn spaces(board: &Board, rules: &Rules, outlines: &Outlines<'_>, layers: &[Layer]) -> Vec<Space> {
    if !rules.has_custom(Kind::Clearance) {
        return Vec::new();
    }
    let of_parts = board.footprints.iter().flat_map(|f| f.zones.iter().map(move |z| (Some(f), z)));
    let zones = board.zones.iter().map(|z| (None, z)).chain(of_parts).filter(|(_, z)| z.keepout.is_some() && !z.name.is_empty());
    let on = |z: &Zone| layers.iter().enumerate().fold(0, |m, (i, l)| m | (z.layers.contains(*l) as u32) << i);
    let size = |s: &Solid| s.bounds.size().0 as f64 * s.bounds.size().1 as f64;
    let mut all: Vec<(&Zone, u32, Solid)> = zones.map(|(f, z)| (z, on(z), Solid::of(&outlines.shape(Item::Zone(f, z), Layer::F_CU)))).collect();
    all.retain(|a| a.1 != 0 && !a.2.is_empty());
    all.sort_by(|a, b| size(&a.2).total_cmp(&size(&b.2)));
    let solids: Vec<&Solid> = all.iter().map(|a| &a.2).collect();
    // By its name and layers, and the names of those around it.
    type Key<'a> = (&'a str, u32, BTreeSet<(&'a str, u32)>);
    let mut kinds: Vec<(Key<'_>, Pt, Vec<Part>)> = Vec::new();
    for (i, (z, layers, solid)) in all.iter().enumerate() {
        let Some((at, inside)) = solid.parts.iter().find_map(|p| if let Part::Filled(o) = p { lonely_place(o, &solids) } else { None }) else { continue };
        let around = inside.into_iter().filter(|&j| j != i).map(|j| (all[j].0.name.as_str(), all[j].1)).filter(|k| *k != (z.name.as_str(), *layers)).collect();
        let key = (z.name.as_str(), *layers, around);
        match kinds.iter_mut().find(|k| k.0 == key) {
            Some(known) => known.2.extend(solid.parts.iter().cloned()),
            None => kinds.push((key, at, solid.parts.clone())),
        }
    }
    // Those inside of others come first.
    kinds.sort_by_key(|k| std::cmp::Reverse(k.0.2.len()));
    kinds.truncate(MOST_AREAS);
    let names: Vec<(&str, u32)> = kinds.iter().map(|k| (k.0.0, k.0.1)).collect();
    let within = |k: &Key<'_>| names.iter().enumerate().filter(|n| k.2.contains(n.1)).fold(0, |m, (i, _)| m | 1 << i);
    let spaces = kinds.iter().map(|(key, at, parts)| Space { layers: key.1, solid: Arc::new(Solid::new(parts.clone())), at: *at, within: within(key) });
    spaces.collect()
}

/// The areas with a name, if rules forbid anything.
fn ruled_areas<'a>(board: &'a Board, rules: &Rules, outlines: &Outlines<'_>) -> Vec<(&'a Zone, Pt)> {
    let zones = board.zones.iter().filter(|z| z.keepout.is_some() && !z.name.is_empty() && [Kind::Disallow, Kind::ViaDiameter, Kind::HoleSize].iter().any(|&k| rules.has_custom(k)));
    let inside = |z: &'a Zone| {
        let solid = Solid::of(&outlines.shape(Item::Zone(None, z), Layer::F_CU));
        let at = solid.parts.iter().find_map(|p| if let Part::Filled(o) = p { o.any_inside() } else { None })?;
        Some((z, at))
    };
    zones.filter_map(inside).collect()
}

fn planned_track(board: &Board, at: Pt, width: Nm, layer: Layer, net: NetId) -> Track {
    let node = board.doc.root();
    Track { node, start: at, end: at, mid: None, width, layer, net, locked: false, mask_opening: false, mask_margin: None }
}

pub(crate) fn planned_via(board: &Board, at: Pt, size: ViaSize, net: NetId) -> Via {
    let mut via = Via::new(board.doc.root());
    via.set_size(size.width as Nm);
    (via.position, via.drill, via.net) = (at, size.drill as Nm, net);
    via
}

fn wanted(limit: Option<Limit<'_>>, or: Nm) -> Nm {
    let Some(range) = limit.map(|l| l.range) else { return or };
    let value = range.opt.unwrap_or(or).max(range.min.unwrap_or(0));
    range.max.map_or(value, |m| value.min(m))
}

impl<'a> Reader<'a> {
    fn mate(&self, net: NetId) -> Option<NetId> {
        self.checker.rules.coupled_net(net).or_else(|| self.mates.get(&net).copied())
    }

    fn min(&self, kind: Kind, a: Item<'_>, b: Option<Item<'_>>, layer: Option<Layer>) -> f64 {
        Reader::min_by(&self.checker, kind, a, b, layer)
    }

    fn min_by(checker: &Checker<'_>, kind: Kind, a: Item<'_>, b: Option<Item<'_>>, layer: Option<Layer>) -> f64 {
        let least = |kind| {
            let least = checker.eval(kind, a, b, layer).map_or(0, |l| l.min()) as f64;
            // KiCad lets nothing be closer along the surface, not even by what is lost to rounding.
            if kind == Kind::Creepage && least > 0.0 { least + SLACK } else { least }
        };
        // Along the surface it is never shorter than straight, whatever slots there are.
        let alike: &[Kind] = match kind {
            Kind::Clearance => &[Kind::Creepage, Kind::PhysicalClearance],
            Kind::HoleClearance => &[Kind::PhysicalHoleClearance],
            _ => &[],
        };
        alike.iter().filter(|k| checker.rules.has_custom(**k)).map(|&k| least(k)).fold(least(kind), f64::max)
    }

    fn gap(&self, kind: Kind, track: &Track, via: &Via, to: Option<Item<'_>>, layer: Layer) -> Gap {
        self.gap_by([&self.checker; 2], kind, track, via, to, layer)
    }

    /// The same with one that knows where the track is, and one for the via.
    fn gap_by(&self, [of_track, of_via]: [&Checker<'_>; 2], kind: Kind, track: &Track, via: &Via, to: Option<Item<'_>>, layer: Layer) -> Gap {
        let min = |checker, i: Item<'_>| Reader::min_by(checker, kind, i, to, Some(layer)).max(LEAST_GAP);
        let mut gap = Gap::of(min(of_track, Item::Track(track)), min(of_via, Item::Via(via)));
        if kind == Kind::Clearance && self.surface.is_some() {
            let least = |checker: &Checker<'_>, i, kind| checker.eval(kind, i, to, Some(layer)).map_or(0, |l| l.min()) as f64;
            let straight = |checker: &Checker<'_>, i| least(checker, i, kind).max(if checker.rules.has_custom(Kind::PhysicalClearance) { least(checker, i, Kind::PhysicalClearance) } else { 0.0 });
            let air = straight(of_track, Item::Track(track)).max(straight(of_via, Item::Via(via))).max(LEAST_GAP);
            if air < gap.track.min(gap.via) {
                gap.air = air;
            }
        }
        gap
    }

    /// The slots in the board, if some gap is less wide through the air.
    fn cuts(&mut self, between: &[Vec<Gap>], widest: f64) -> Option<Arc<Cuts>> {
        let surface = self.surface.take()?;
        let with_air = self.gaps.iter().chain(between).flatten().filter(|g| g.air < f64::INFINITY);
        let farthest = with_air.map(|g| g.track.max(g.via)).fold(0.0, f64::max);
        let half = self.classes.iter().flat_map(|c| c.width.iter().copied().chain([c.via.width])).fold(MOST_WIDTH.max(widest), f64::max) / 2.0;
        Cuts::new(surface, if farthest > 0.0 { farthest + half + 2_000_000.0 } else { 0.0 }).map(Arc::new)
    }

    /// Lets tracks get as thin as rules say in so many words, but no thinner than what is usual for some net: who writes `min 0.05mm`
    /// for one with tracks of 0.08 mm and has others of 0.05 mm has a factory that makes them.
    fn thin_as_asked(&mut self) {
        let finest = self.classes.iter().flat_map(|c| &c.width).copied().fold(f64::INFINITY, f64::min);
        for i in 0..self.classes.len() {
            for (l, &layer) in self.layers.iter().enumerate() {
                let class = &self.classes[i];
                let track = planned_track(self.board, Pt::default(), class.width[l] as Nm, layer, self.samples[i]);
                let limit = self.checker.eval(Kind::TrackWidth, Item::Track(&track), None, Some(layer));
                let asked = limit.filter(|l| l.min_rule.is_some() && !l.is_implicit).and_then(|l| l.range.min).filter(|&m| m > 0);
                if let Some(asked) = asked {
                    self.classes[i].thinnest[l] = class.thinnest[l].min((asked as f64).max(finest));
                }
            }
        }
    }

    fn class_of(&self, net: NetId) -> Class {
        let class = self.checker.rules.net_class(net);
        let size = |s: Size, or: Nm| class.get(s).unwrap_or(or);
        let board = self.board;
        let is_ruled = self.checker.rules.has_custom(Kind::TrackWidth);
        let (mut width, mut thinnest, mut widest) = (Vec::new(), Vec::new(), Vec::new());
        let own = size(Size::TrackWidth, 200_000);
        let tracks: Vec<Track> = self.layers.iter().map(|&layer| planned_track(board, Pt::default(), own, layer, net)).collect();
        let limits: Vec<Option<Limit>> = tracks.iter().map(|t| self.checker.eval(Kind::TrackWidth, Item::Track(t), None, Some(t.layer))).collect();
        // Who wants thin tracks somewhere has a factory that makes them.
        let in_areas = self.areas.iter().filter(|_| is_ruled).filter_map(|a| {
            let track = planned_track(board, a.1, own, self.layers[0], net);
            self.checker.eval(Kind::TrackWidth, Item::Track(&track), None, Some(track.layer)).and_then(|l| l.range.opt)
        });
        let wishes = limits.iter().flatten().filter_map(|l| l.range.opt).filter(|_| is_ruled).chain(in_areas);
        let floor = wishes.fold(THINNEST.min(own), Nm::min);
        for limit in limits {
            let least = limit.as_ref().map_or(0, Limit::min).max(floor);
            let most = limit.as_ref().and_then(|l| l.range.max).unwrap_or(Nm::MAX);
            // Nets of pairs have another width, which is not that of the class.
            let usual = if is_ruled { wanted(limit, own) } else { own.min(most) }.max(least);
            width.push(usual as f64);
            thinnest.push(least as f64);
            widest.push(most.max(usual) as f64);
        }
        let wish = ViaSize {
            width: size(Size::ViaDiameter, 600_000) as f64,
            drill: size(Size::ViaDrill, 300_000) as f64,
        };
        let via = planned_via(board, Pt::default(), wish, net);
        let of = |kind, or: f64| wanted(self.checker.eval(kind, Item::Via(&via), None, None), or as Nm) as f64;
        let ring = self.min(Kind::AnnularWidth, Item::Via(&via), None, None);
        let drill = of(Kind::HoleSize, wish.drill);
        let via = ViaSize { width: of(Kind::ViaDiameter, wish.width).max(drill + 2.0 * ring), drill };
        let (small_via, small_in) = self.small_via_somewhere(net, via);
        let kept_out: Vec<(u32, bool)> = self.areas.iter().map(|a| self.barred_at(net, a.1)).collect();
        // Forbidden in general, but not in some area.
        let outside = if kept_out.is_empty() { (0, false) } else { self.barred(net) };
        let kept_in = (outside.0 & kept_out.iter().fold(0, |m, k| m | !k.0), outside.1 && kept_out.iter().any(|k| !k.1));
        let shorts = self.shorts.iter().map(|s| self.short_via(net, s)).collect();
        Class { name: class.name.clone(), width, thinnest, widest, via, small_via, small_in, shorts, kept_out, kept_in }
    }

    /// How large a via that does not go through the board has to be for a net, wherever it is. Rules for vias are often meant for those
    /// through the board, but they hold for all unless they say something else.
    fn short_via(&self, net: NetId, short: &Short) -> ViaSize {
        /// What KiCad gives to all classes, so nobody's choice.
        const OF_ALL: (Nm, Nm) = (300_000, 100_000);
        let class = self.checker.rules.net_class(net);
        // Whoever chose a size for laser vias knows a factory for it.
        let own = class.get(Size::MicroviaDiameter).zip(class.get(Size::MicroviaDrill)).filter(|&own| short.kind == ViaKind::Micro && own != OF_ALL && own.0 > own.1);
        let size = own.map_or(short.size, |(width, drill)| {
            let wider = (short.size.drill - drill as f64).max(0.0);
            ViaSize { width: width as f64 + wider, drill: drill as f64 + wider }
        });
        let places = self.areas.iter().map(|a| a.1).chain([Pt::default()]);
        places.fold(size, |size, at| {
            let mut via = planned_via(self.board, at, size, net);
            let end = |l: u32| self.layers[l as usize];
            (via.kind, via.top, via.bottom) = (short.kind, end(short.layers.trailing_zeros()), end(31 - short.layers.leading_zeros()));
            let least = |kind| self.min(kind, Item::Via(&via), None, None);
            let drill = size.drill.max(least(Kind::HoleSize));
            // The copper around the hole stays as wide.
            let width = (size.width - size.drill).max(2.0 * least(Kind::AnnularWidth)) + drill;
            ViaSize { width: width.max(least(Kind::ViaDiameter)), drill }
        })
    }

    /// A smaller via that the rules allow, and the areas that it has to stay in, if that is so.
    fn small_via_somewhere(&self, net: NetId, usual: ViaSize) -> (Option<ViaSize>, Vec<bool>) {
        let general = self.small_via(net, usual, Pt::default());
        let least = general.map_or(usual.width, |v| v.width);
        let of_areas: Vec<Option<ViaSize>> = self.areas.iter().map(|a| self.small_via(net, usual, a.1)).collect();
        let Some(best) = of_areas.iter().flatten().copied().filter(|v| v.width < least).min_by(|a, b| a.width.total_cmp(&b.width)) else { return (general, Vec::new()) };
        (Some(best), of_areas.iter().map(|v| *v == Some(best)).collect())
    }

    /// A clearly smaller via that the rules allow at a place: one of the board's own list, or else the smallest
    /// that costs nothing extra to make.
    fn small_via(&self, net: NetId, usual: ViaSize, at: Pt) -> Option<ViaSize> {
        const CLEARLY: f64 = 0.9;
        const LEAST: ViaSize = ViaSize { width: 400_000.0, drill: 200_000.0 };
        let is_allowed = |size: ViaSize| {
            let via = planned_via(self.board, at, size, net);
            let least = |kind| self.min(kind, Item::Via(&via), None, None);
            size.width >= least(Kind::ViaDiameter) && size.drill >= least(Kind::HoleSize) && size.width - size.drill >= 2.0 * least(Kind::AnnularWidth)
        };
        let is_smaller = |s: &ViaSize| s.width <= CLEARLY * usual.width && s.drill <= usual.drill;
        let own = self.checker.rules.settings.via_sizes.iter().map(|&(width, drill)| ViaSize { width: width as f64, drill: drill as f64 });
        let own = own.filter(|s| is_smaller(s) && is_allowed(*s)).max_by(|a, b| a.width.total_cmp(&b.width).then(b.drill.total_cmp(&a.drill)));
        own.or_else(|| {
            let via = planned_via(self.board, at, LEAST, net);
            let least = |kind| self.min(kind, Item::Via(&via), None, None);
            let drill = least(Kind::HoleSize).max(LEAST.drill);
            let width = least(Kind::ViaDiameter).max(LEAST.width).max(drill + 2.0 * least(Kind::AnnularWidth));
            Some(ViaSize { width, drill }).filter(|s| is_smaller(s) && is_allowed(*s))
        })
    }

    fn planned(&self, class: usize, at: Pt, layer: Layer) -> (Track, Via) {
        self.planned_for(self.samples[class], class, at, layer)
    }

    fn planned_for(&self, net: NetId, class: usize, at: Pt, layer: Layer) -> (Track, Via) {
        let c = &self.classes[class];
        let width = self.layers.iter().position(|&l| l == layer).map_or(0.0, |l| c.width[l]);
        (planned_track(self.board, at, width as Nm, layer, net), planned_via(self.board, at, c.via, net))
    }

    /// How far copper has to stay away from the holes of all vias at least, on the layer where rules want most.
    fn hole_to_copper(&self) -> f64 {
        let of = |class: usize| self.layers.iter().map(|&layer| {
            let (track, via) = self.planned(class, Pt::default(), layer);
            self.min(Kind::HoleClearance, Item::Via(&via), Some(Item::Track(&track)), Some(layer))
        }).fold(0.0, f64::max);
        (0..self.classes.len()).map(of).min_by(f64::total_cmp).unwrap_or(0.0)
    }

    /// The layers where a net must not have tracks, and whether it must not have vias.
    fn barred(&self, net: NetId) -> (u32, bool) {
        // Rules for single places are not for the whole layer.
        self.barred_at(net, Pt { x: -1_000_000_000, y: -1_000_000_000 })
    }

    fn barred_at(&self, net: NetId, at: Pt) -> (u32, bool) {
        let is_barred = |item: Item<'_>| {
            let limit = self.checker.eval(Kind::Disallow, item, None, None);
            limit.is_some_and(|l| l.disallow != Disallow::NONE && l.severity() != Severity::Ignore)
        };
        let on = |&(_, &layer): &(usize, &Layer)| is_barred(Item::Track(&planned_track(self.board, at, 200_000, layer, net)));
        let layers = self.layers.iter().enumerate().filter(on).fold(0, |m, (l, _)| m | 1 << l);
        let size = ViaSize { width: 600_000.0, drill: 300_000.0 };
        (layers, is_barred(Item::Via(&planned_via(self.board, at, size, net))))
    }

    /// Those that know what rules for distances say about one place and another one: for a track there, a via, and two vias.
    fn at_places(&self, [at, away]: [Pt; 2], layer: Layer) -> [Checker<'a>; 3] {
        let ((track, via), (other, other_via)) = (self.planned(0, at, layer), self.planned(0, away, layer));
        let checker = |a, b| self.checker.at_place(&[Kind::Clearance, Kind::Creepage, Kind::PhysicalClearance], a, Some(b), layer);
        [checker(Item::Track(&track), Item::Track(&other)), checker(Item::Via(&via), Item::Track(&other)), checker(Item::Via(&via), Item::Via(&other_via))]
    }

    /// How far the classes stay away from each other on some layers, with tracks of the first one at one place and those of the
    /// other one at another.
    fn between(&self, nets: &[Net], layer: usize, [at, away]: [Pt; 2]) -> Vec<Vec<Gap>> {
        let count = self.classes.len();
        if count == 0 {
            return Vec::new();
        }
        // The two lines of a pair may be closer to each other than to others, so they do not stand for their classes together.
        let is_mate = |n: NetId, o: NetId| self.mate(n) == Some(o);
        let others = |class: usize, but: NetId| (0..nets.len()).filter(move |&n| n as u32 != but.0).filter(|&n| !nets[n].pins.is_empty() && nets[n].class == class).map(|n| NetId(n as u32)).next();
        let layer = self.layers[layer];
        let [of_track, of_via, of_vias] = &self.at_places([at, away], layer);
        let gap = |a: usize, b: usize| {
            let (mut one, mut two) = (self.samples[a], self.samples[b]);
            if is_mate(one, two) {
                match (others(b, two), others(a, one)) {
                    (Some(net), _) => two = net,
                    (None, Some(net)) => one = net,
                    _ => {}
                }
            }
            let ((track, via), (other, other_via)) = (self.planned_for(one, a, at, layer), self.planned_for(two, b, away, layer));
            let to_track = self.gap_by([of_track, of_via], Kind::Clearance, &track, &via, Some(Item::Track(&other)), layer);
            let vias = Reader::min_by(of_vias, Kind::Clearance, Item::Via(&via), Some(Item::Via(&other_via)), Some(layer)).max(LEAST_GAP);
            Gap { vias, ..to_track }
        };
        (0..count).map(|a| (0..count).map(|b| gap(a, b)).collect()).collect()
    }

    /// The areas in which other gaps hold than elsewhere, each for layers on which the same holds.
    fn ruled_spaces(&mut self, nets: &[Net], by_layers: &[(u32, Vec<Vec<Gap>>)]) -> Vec<Area> {
        let of = |s: &Space| {
            let on = (0..self.layers.len()).filter(|l| s.layers >> l & 1 == 1);
            same_layers(on.map(|l| (l, [self.between(nets, l, [s.at; 2]), self.between(nets, l, [s.at, Pt::default()])])))
        };
        let mut all: Vec<Vec<(u32, [Vec<Vec<Gap>>; 2])>> = self.spaces.iter().map(of).collect();
        // Mostly their rules are about something else, or say what holds anyway.
        let is_usual = |layers: u32, gaps: &[Vec<Gap>]| by_layers.iter().filter(|b| b.0 & layers != 0).all(|b| b.1 == gaps);
        if all.iter().flatten().all(|(layers, [both, one])| is_usual(*layers, both) && is_usual(*layers, one)) {
            return Vec::new();
        }
        if all.iter().map(Vec::len).sum::<usize>() > MOST_AREAS {
            all.iter_mut().for_each(|a| *a = Vec::from_iter(std::mem::take(a).into_iter().reduce(|x, y| (x.0 | y.0, [0, 1].map(|i| most(&x.1[i], &y.1[i]))))));
        }
        let firsts: Vec<usize> = all.iter().scan(0, |n, a| Some(std::mem::replace(n, *n + a.len()))).collect();
        let bits = |i: usize| (0..all[i].len()).fold(0u64, |m, k| m | 1 << (firsts[i] + k));
        let within: Vec<u64> = self.spaces.iter().map(|s| (0..all.len()).filter(|j| s.within >> j & 1 == 1).fold(0, |m, j| m | bits(j))).collect();
        let spaces: Vec<Space> = self.spaces.iter().zip(&all).zip(within).flat_map(|((s, all), within)| all.iter().map(move |a| Space { layers: a.0, solid: s.solid.clone(), at: s.at, within })).collect();
        self.spaces = spaces;
        self.spaces.iter().zip(all.into_iter().flatten()).map(|(s, (layers, [both, one]))| Area { layers, solid: s.solid.clone(), both, one, within: s.within, tiles: Arc::new(Tiles::new(&s.solid)) }).collect()
    }

    /// How far each class stays away from an item.
    fn gaps_to(&mut self, kind: Kind, item: Option<Item<'_>>, at: Pt, layer: Layer) -> u32 {
        let gap = |class: usize| {
            // The two lines of a pair may be closer to each other than to others, so one of them does
            // not stand for its class next to the other one.
            let sample = self.samples[class];
            let net = item.and_then(|i| i.net()).filter(|&n| self.mate(n) == Some(sample)).unwrap_or(sample);
            let (track, via) = self.planned_for(net, class, at, layer);
            self.gap(kind, &track, &via, item, layer)
        };
        let gaps: Vec<Gap> = (0..self.classes.len()).map(gap).collect();
        self.known_gaps(gaps)
    }

    /// The same if the other line of its pair has to stay further away from a track than others do. All of its class do so then.
    fn with_mate(&mut self, gaps: u32, item: Item<'_>, at: Pt, layer: Layer, nets: &[Net]) -> u32 {
        let Item::Track(t) = item else { return gaps };
        let mate = self.mate(t.net).and_then(|m| Some((m, nets.get(m.0 as usize)?.class)));
        let Some((mate, class)) = mate.filter(|m| m.1 < self.classes.len()) else { return gaps };
        let (track, via) = self.planned_for(mate, class, at, layer);
        let own = self.gap(Kind::Clearance, &track, &via, Some(item), layer);
        let mut all = self.gaps[gaps as usize].clone();
        let more = all[class].at_least(own);
        if more == all[class] {
            return gaps;
        }
        all[class] = more;
        self.known_gaps(all)
    }

    /// The same if it is just outside of areas with rules of their own, which tracks in there have to keep from it, too.
    fn beside_areas(&mut self, gaps: u32, kind: Kind, item: Item<'_>, solid: &Solid, l: usize) -> u32 {
        /// No rule asks for more, as far as this matters.
        const FAR: f64 = 1_000_000.0;
        let (Rect { min, max }, mut all) = (solid.bounds, gaps);
        let (x, y) = ([min.x as f64, (min.x + max.x) as f64 / 2.0, max.x as f64], [min.y as f64, (min.y + max.y) as f64 / 2.0, max.y as f64]);
        for i in 0..self.spaces.len() {
            let s = &self.spaces[i];
            if s.layers >> l & 1 == 0 || !s.solid.bounds.grown(FAR as Nm).touches(&solid.bounds) {
                continue;
            }
            let far = x.iter().flat_map(|&x| y.map(|y| Vec2::new(x, y))).map(|p| s.solid.distance(p, FAR)).fold(FAR, f64::min);
            if far <= 0.0 || far >= FAR {
                continue;
            }
            let there = self.gaps_to(kind, Some(item), s.at, self.layers[l]);
            let (old, new) = (&self.gaps[all as usize], &self.gaps[there as usize]);
            let more: Vec<Gap> = old.iter().zip(new).map(|(o, n)| if n.track.max(n.via) > far { o.at_least(*n) } else { *o }).collect();
            if more != *old {
                all = self.known_gaps(more);
            }
        }
        all
    }

    fn known_gaps(&mut self, gaps: Vec<Gap>) -> u32 {
        let known = self.gaps.iter().position(|g| *g == gaps);
        known.unwrap_or_else(|| {
            self.gaps.push(gaps);
            self.gaps.len() - 1
        }) as u32
    }

    /// The shapes of an item, layers with the same shape together.
    fn copper(&self, item: Item<'_>) -> Vec<(u32, Arc<Solid>)> {
        self.shapes(item, |layer| Some(self.outlines.shape(item, layer)))
    }

    /// What a pad or via will have on layers where it only has a hole as long as no track arrives there.
    fn copper_to_come(&self, item: Item<'_>) -> Vec<(u32, Arc<Solid>)> {
        let is_left_out = match item {
            Item::Pad(_, p) => p.kind == PadKind::ThroughHole && matches!(p.unconnected, Unconnected::Remove | Unconnected::KeepEnds),
            Item::Via(v) => matches!(v.unconnected, Unconnected::Remove | Unconnected::KeepEnds),
            _ => false,
        };
        let is_bare = |layer| is_left_out && !self.outlines.has_copper(item, layer);
        self.shapes(item, |layer| is_bare(layer).then(|| self.outlines.shape_with(item, layer, true)))
    }

    fn shapes(&self, item: Item<'_>, shape_on: impl Fn(Layer) -> Option<Shape>) -> Vec<(u32, Arc<Solid>)> {
        let on = item.layers(self.board);
        let mut out: Vec<(u32, Shape)> = Vec::new();
        for (i, &layer) in self.layers.iter().enumerate().filter(|(_, l)| on.contains(**l)) {
            let Some(shape) = shape_on(layer) else { continue };
            match out.iter_mut().find(|s| s.1 == shape) {
                Some(known) => known.0 |= 1 << i,
                None => out.push((1 << i, shape)),
            }
        }
        let solids = out.into_iter().map(|(l, s)| (l, Arc::new(Solid::of(&s))));
        solids.filter(|s| !s.1.is_empty()).collect()
    }

    /// How planes join a pad. As with KiCad, spokes go from the middle of the pad to just outside of
    /// the gap around it.
    fn joints(&self, f: &'a Footprint, p: &'a Pad, zones: &[&'a Zone]) -> Vec<Joint> {
        let mut out = Vec::new();
        for (plane, z) in zones.iter().enumerate().filter(|(_, z)| z.net == p.net) {
            for (l, &layer) in self.layers.iter().enumerate() {
                if !z.layers.contains(layer) || !p.layers.contains(layer) {
                    continue;
                }
                let (pad, zone) = (Item::Pad(f, p), Item::Zone(None, z));
                let min = |kind| self.checker.eval(kind, pad, Some(zone), Some(layer));
                match self.checker.zone_connection(f, p, zone, layer).zone_connection {
                    Some(ZoneConnection::Solid) => {}
                    Some(ZoneConnection::None) => {
                        let gap = min(Kind::Clearance).map_or(0, |l| l.min()).max(z.clearance) as f64;
                        out.push(Joint { plane: plane as u32, layer: l, gap, spokes: Vec::new(), width: 0.0, wanted: 0 });
                    }
                    _ => {
                        let gap = min(Kind::ThermalGap).map_or(0, |l| l.min()) as f64;
                        let copper = p.stack.on(layer);
                        let width = wanted(min(Kind::ThermalSpokeWidth), 0).min(copper.size.x).min(copper.size.y);
                        let mut spokes = Vec::new();
                        if width >= z.min_thickness {
                            let mut center = pad_center(p, copper).vec();
                            let is_round = matches!(copper.shape, PadShape::Circle | PadShape::Custom { round_anchor: true, .. });
                            let own = self.board.doc.find(p.node, "thermal_bridge_angle");
                            let own = own.and_then(|n| self.board.doc.arg(n, 0)).and_then(|a| self.board.doc.text(a).parse().ok());
                            let angle: f64 = own.unwrap_or(if is_round { 45.0 } else { 90.0 });
                            let more = gap + z.min_thickness as f64 / 2.0;
                            let mut half = Vec2::new(copper.size.x as f64 / 2.0 + more, copper.size.y as f64 / 2.0 + more);
                            let mut turned = p.angle;
                            if matches!(copper.shape, PadShape::Custom { .. }) {
                                let b = self.outlines.shape(pad, layer).bounds();
                                center = (b.min.vec() + b.max.vec()).scaled(0.5);
                                half = (b.max.vec() - b.min.vec()).scaled(0.5) + Vec2::new(more, more);
                                turned = Angle(0.0);
                            }
                            for quarter in 0..4 {
                                let turn = Angle(angle + 90.0 * quarter as f64);
                                let way = Vec2::new(1.0, 0.0).rotated(turn);
                                // As far as the box around the pad, but round pads count as if not turned.
                                let long = if matches!(copper.shape, PadShape::Circle) { half.x } else { (half.x / way.x.abs()).min(half.y / way.y.abs()) };
                                spokes.push((center, center + way.scaled(long).rotated(turned)));
                            }
                        }
                        let wanted = min(Kind::MinResolvedSpokes).map_or(0, |l| l.min()).max(0) as usize;
                        out.push(Joint { plane: plane as u32, layer: l, gap, spokes, width: width as f64, wanted });
                    }
                }
            }
        }
        out
    }

    fn mask(&self, layers: LayerSet) -> u32 {
        self.layers.iter().enumerate().fold(0, |m, (i, l)| m | (layers.contains(*l) as u32) << i)
    }
}

fn pad_middle(p: &Pad, copper: &PadCopper) -> Middle {
    let half = Vec2::new(copper.size.x as f64 / 2.0, copper.size.y as f64 / 2.0);
    let deep = half.x.min(half.y).min(DEEP);
    Middle { center: pad_center(p, copper).vec(), half: Vec2::new(half.x - deep, half.y - deep), turn: p.angle }
}

/// The width of the narrowest part of a pad.
fn pad_width(p: &ecad_board::Pad, layer: Layer) -> f64 {
    let size = p.stack.on(layer).size;
    size.x.min(size.y) as f64
}

impl Task {
    /// All that a board and its rules ask for.
    pub fn new(board: &Board, rules: &Rules, places: &ecad_shape::Places<'_>) -> Task {
        Task::planned(board, rules, places, Arc::default())
    }

    /// Keeps the tracks of a class out of some areas.
    pub(crate) fn keep_out(&mut self, class: usize, areas: u64) {
        let gaps: Vec<Gap> = (0..self.classes.len()).map(|c| if c == class { Gap::of(LEAST_GAP, LEAST_GAP) } else { Gap::NONE }).collect();
        self.gaps.push(gaps);
        let gaps = self.gaps.len() as u32 - 1;
        for a in self.areas.iter().enumerate().filter(|a| areas >> a.0 & 1 == 1).map(|a| a.1) {
            self.things.push(Thing { solid: a.solid.clone(), layers: a.layers, net: 0, gaps, stops_tracks: true, stops_vias: false, is_copper: false, is_area: true, around: None, spares: 0.0, only_small: false });
        }
    }

    /// All that a board and its rules ask for, and what a person wants.
    pub fn planned(board: &Board, rules: &Rules, places: &ecad_shape::Places<'_>, plan: Arc<Plan>) -> Task {
        let mut layers: Vec<Layer> = board.layers.iter().map(|l| l.layer).filter(|l| l.is_copper()).collect();
        layers.sort_by_key(|l| l.copper_depth());
        let outlines = Outlines::new(board, rules);
        let checker = rules.on(board, places);
        let spaces = spaces(board, rules, &outlines, &layers);
        let roles = Roles::of(board);
        let intent = Intent::of(board, &roles, rules);
        let mates = intent.pairs().filter(|&p| !pairs::is_of_crystal(&intent, p)).flat_map(|(p, n)| [(p, n), (n, p)]).collect();
        let mut r = Reader { board, checker, outlines: &outlines, layers, samples: Vec::new(), classes: Vec::new(), looks: Vec::new(), gaps: Vec::new(), areas: ruled_areas(board, rules, &outlines), surface: surface(board, rules), shorts: plan.shorts.kinds.clone(), spaces, mates };
        let every = (1u32 << r.layers.len()) - 1;

        let mut nets = vec![Net::default(); board.nets.len().max(1)];
        let contacts = Contacts::new(&outlines);
        let mut groups = ecad_connect::Groups::new(contacts.items.len());
        for (i, links) in contacts.links.iter().enumerate() {
            links.iter().filter(|&&j| contacts.items[j as usize].net == contacts.items[i].net).for_each(|&j| groups.join(i, j as usize));
        }
        let zones: Vec<&Zone> = plane_zones(board).map(|z| z.1).collect();
        let mut pins = Vec::new();
        let mut by_name: HashMap<(String, Option<u32>, Looks), usize> = HashMap::new();
        let mut by_looks = Vec::new();
        // What the classes of nets and the gaps between them depend on.
        const KINDS: [Kind; 10] = [
            Kind::TrackWidth, Kind::ViaDiameter, Kind::HoleSize, Kind::AnnularWidth, Kind::Clearance, Kind::Creepage,
            Kind::PhysicalClearance, Kind::HoleClearance, Kind::PhysicalHoleClearance, Kind::Disallow,
        ];
        let custom = !r.areas.is_empty() || KINDS[..9].iter().any(|&k| rules.has_custom(k));
        for (i, c) in contacts.items.iter().enumerate().filter(|(_, c)| c.net != NetId::NONE) {
            let net = c.net.0 as usize;
            if nets[net].pins.is_empty() {
                let name = rules.net_class(c.net).name.clone();
                // Custom rules can tell nets of a class apart, and some even each from all others.
                let track = planned_track(board, Pt::default(), 200_000, r.layers[0], c.net);
                let via = planned_via(board, Pt::default(), ViaSize { width: 600_000.0, drill: 300_000.0 }, c.net);
                let looks = if custom { r.checker.looks(&KINDS, &[Item::Track(&track), Item::Via(&via)], None) } else { Some(Looks::default()) };
                let own = looks.is_none().then_some(net as u32);
                nets[net].class = *by_name.entry((name, own, looks.unwrap_or_default())).or_insert_with_key(|(name, own, looks)| {
                    let class = r.class_of(c.net);
                    // Those that are the same to all nets that no rule names together with one of them.
                    let general: Vec<(u32, [bool; 2])> = looks.meets.iter().filter(|m| m.1 == NetId::NONE).map(|m| (m.0, m.2)).collect();
                    let key = (name.clone(), *own, looks.atoms.clone(), general, class.clone());
                    let look = by_looks.iter().position(|k| *k == key).unwrap_or_else(|| {
                        by_looks.push(key);
                        by_looks.len() - 1
                    });
                    r.looks.push((look as u32, looks.meets.iter().map(|m| m.1).filter(|&n| n != NetId::NONE).collect()));
                    r.classes.push(class);
                    r.samples.push(c.net);
                    r.classes.len() - 1
                });
            }
            let copper = r.copper(c.item);
            if copper.is_empty() {
                continue;
            }
            let (center, width, is_pad) = match c.item {
                Item::Pad(_, p) => {
                    let first = r.layers[copper[0].0.trailing_zeros() as usize];
                    (pad_center(p, p.stack.on(first)).vec(), pad_width(p, first), true)
                }
                Item::Track(t) => (t.start.vec(), t.width as f64, false),
                Item::Via(v) => (v.position.vec(), v.size_on(v.top) as f64, false),
                _ => {
                    let b = copper[0].1.bounds;
                    ((b.min.vec() + b.max.vec()).scaled(0.5), 0.0, false)
                }
            };
            nets[net].pins.push(pins.len() as u32);
            let joints = match c.item {
                Item::Pad(f, p) => r.joints(f, p, &zones),
                _ => Vec::new(),
            };
            let middle = match c.item {
                Item::Pad(_, p) => Some(pad_middle(p, p.stack.on(r.layers[copper[0].0.trailing_zeros() as usize]))),
                Item::Track(t) if t.mid.is_none() => Some(Middle::line(t.start.vec(), t.end.vec())),
                Item::Via(v) => Some(Middle::line(v.position.vec(), v.position.vec())),
                _ => None,
            };
            let node = if let Item::Pad(_, p) = c.item { Some(p.node) } else { None };
            let takes_vias = plan.vias_in_pads && matches!(c.item, Item::Pad(_, p) if p.kind == PadKind::Smd && p.drill.is_none());
            pins.push(Pin { net: c.net.0, node, copper, center, width, is_pad, takes_vias, keeps_solder: false, is_contact: false, is_below_chip: false, ways_down: 1, middle, group: groups.of(i) as u32, joints, gates: Vec::new() });
        }
        if rules.has_custom(Kind::TrackWidth) {
            r.thin_as_asked();
        }
        merge_classes(&mut r, &mut nets);
        if rules.has_custom(Kind::Disallow) {
            for (i, net) in nets.iter_mut().enumerate().filter(|(_, n)| !n.pins.is_empty()) {
                let (layers, no_vias) = r.barred(NetId(i as u32));
                let (inside, vias_inside) = r.classes[net.class].kept_in;
                (net.barred, net.no_vias) = (layers & !inside, no_vias && !vias_inside);
            }
        }

        let mut by_layers = same_layers((0..r.layers.len()).map(|l| (l, r.between(&nets, l, [Pt::default(); 2]))));
        let named = r.spaces.iter().map(|s| (s.layers, s.solid.clone())).collect();
        let areas = r.ruled_spaces(&nets, &by_layers);
        let between = by_layers.iter().skip(1).fold(by_layers[0].1.clone(), |all, b| most(&all, &b.1));
        if by_layers.len() == 1 {
            by_layers.clear();
        }

        let (mut things, holes) = obstacles(&mut r, every, &nets, plan.through());
        let cuts = r.cuts(&between, plan.widest());
        if let Some(cuts) = &cuts {
            let has_air = |t: &Thing| r.gaps[t.gaps as usize].iter().any(|g| g.air < f64::INFINITY);
            let around = |t: &mut Thing| t.around = Some(Arc::new(Around { corners: cuts.around(&t.solid), cuts: cuts.clone() }));
            things.par_iter_mut().filter(|t| has_air(t)).for_each(around);
        }
        let planes = planes(&r, &mut nets);
        let bare = Item::all(board).filter_map(|item| match item {
            Item::Zone(_, z) if z.keepout.is_some_and(|k| k.copper) => {
                Some((r.mask(z.layers), Solid::of(&outlines.shape(item, r.layers[0]))))
            }
            _ => None,
        });
        let no_planes = bare.collect();
        let edge = closed::board_area(board, 5_000);
        let area = if edge.is_good && !edge.area.is_empty() {
            edge.area
        } else {
            let all = pins.iter().flat_map(|p| &p.copper).map(|c| c.1.bounds).fold(Rect::EMPTY, Rect::union);
            let bounds = all.grown(3_000_000);
            PolySet::from(vec![
                bounds.min,
                Pt { x: bounds.max.x, y: bounds.min.y },
                bounds.max,
                Pt { x: bounds.min.x, y: bounds.max.y },
            ])
        };
        let area = plan.area_in(area);
        let bounds = area.bounds();
        let plane_layers = board.layers.iter().filter(|l| l.kind == "power").map(|l| l.layer).collect();
        let stack = Stack::of(board);
        let mut task = Task {
            thickness: r.layers.iter().map(|&l| stack.thickness(l)).collect(),
            plane_layers: r.mask(plane_layers),
            prices: Vec::new(),
            via_price: plan.via_price.unwrap_or(VIA_PRICES[0]),
            hole_gap: (rules.settings.setup.hole_to_hole as f64).max(LEAST_GAP),
            hole_to_copper: r.hole_to_copper().max(rules.settings.setup.hole_clearance as f64).max(LEAST_GAP),
            layers: r.layers,
            classes: r.classes,
            between,
            by_layers,
            areas,
            named,
            nets,
            pins,
            things,
            exits: Vec::new(),
            ahead: Vec::new(),
            kept: Vec::new(),
            holes,
            gaps: r.gaps,
            planes,
            no_planes,
            area: Outline::new(&area),
            bounds,
            pairs: Vec::new(),
            shorts: plan.shorts.kinds.clone(),
            plan,
            cuts,
            quiet: Vec::new(),
        };
        let with_planes = task.planes.iter().fold(task.plane_layers, |l, p| l | p.layers);
        task.pairs = pairs::find(board, &intent, &r.checker, &task.layers, stack, with_planes);
        for p in &mut task.pairs {
            let gap = p.gap.iter().chain(&p.clearance).copied().fold(0.0, f64::max);
            let [a, b] = p.nets.map(NetId);
            for (i, s) in r.spaces.iter().enumerate().filter(|_| !task.areas.is_empty()) {
                for l in (0..task.layers.len()).filter(|l| s.layers >> l & 1 == 1) {
                    let track = |net| planned_track(board, s.at, p.width[l] as Nm, task.layers[l], net);
                    let least = r.checker.eval(Kind::Clearance, Item::Track(&track(a)), Some(Item::Track(&track(b))), Some(task.layers[l])).map_or(0, |l| l.min());
                    if least as f64 > gap + SLACK {
                        (p.wide_in, p.wide) = (p.wide_in | 1 << i, p.wide.max(least as f64));
                    }
                }
            }
        }
        for p in &task.pairs {
            for (a, b) in [(0, 1), (1, 0)] {
                task.nets[p.nets[a] as usize].partner = Some(Partner { net: p.nets[b], tracks: p.clearance.as_slice().into(), pad: p.pad_clearance, wide_in: p.wide_in, wide: p.wide });
            }
        }
        task.prices = crate::layers::prices(&task, &roles);
        let plan = task.plan.clone();
        plan.apply(&mut task);
        task.find_necks();
        task.find_cold_pads(board, &roles);
        task.find_ways_down(board, &roles);
        task.find_power(board, &roles, &intent);
        let alone = crate::layers::alone(&task, &roles);
        task.nets.iter_mut().filter(|n| n.edge.is_some()).for_each(|n| n.alone = alone);
        crate::balls::mark(board, &mut task);
        task.find_chains(board, &intent);
        task.quiet = Quiet::find(board, &task, &roles, &intent);
        task.find_widths();
        task.find_exits(board);
        task
    }

    /// Finds the pads that only hold a part, or touch a plug or socket. Those that lead its heat away are the pad under a chip and the tab
    /// of a transistor or diode, which is much larger than the other pads.
    fn find_cold_pads(&mut self, board: &Board, roles: &Roles) {
        use ecad_roles::Kind::*;
        const MUCH: f64 = 2.0;
        const HOT: f64 = 4.0;
        let area = |p: &Pad| p.stack.on(Layer::F_CU).size.x as f64 * p.stack.on(Layer::F_CU).size.y as f64;
        let (mut cold, mut hot, mut contacts) = (HashSet::new(), HashSet::new(), HashSet::new());
        for (part, footprint) in roles.parts.iter().zip(&board.footprints) {
            // Nothing is soldered to these.
            if matches!(part.kind, TestPoint | MountingHole | Shield | Fiducial | Graphic | NetTie) {
                continue;
            }
            // Contacts at the edge of a board slide into a socket and have to stay smooth, whatever they are part of.
            contacts.extend(footprint.pads.iter().filter(|p| p.kind == PadKind::Connector).map(|p| p.node));
            // Where the solder mask is closed, nothing can be soldered, such as on touch keys.
            let is_open = |p: &Pad| [Layer::F_MASK, Layer::B_MASK].iter().any(|&l| p.layers.contains(l));
            let pads: Vec<&Pad> = footprint.pads.iter().filter(|p| p.kind == PadKind::Smd && is_open(p)).collect();
            let mut areas: Vec<f64> = pads.iter().map(|p| area(p)).collect();
            areas.sort_by(f64::total_cmp);
            let usual = areas.get(areas.len() / 2).copied().unwrap_or(0.0);
            let gets_hot = part.kind.is_chip() || matches!(part.kind, Transistor | Led);
            let is_tab = |p: &Pad| pads.len() > 2 && area(p) > MUCH * usual;
            cold.extend(pads.iter().filter(|p| !gets_hot && !is_tab(p)).map(|p| p.node));
            hot.extend(pads.iter().filter(|p| part.kind.is_chip() && area(p) > HOT * usual).map(|p| p.node));
        }
        for pin in &mut self.pins {
            pin.is_contact = pin.node.is_some_and(|n| contacts.contains(&n));
            pin.keeps_solder = pin.is_contact || pin.node.is_some_and(|n| cold.contains(&n));
            pin.is_below_chip = pin.node.is_some_and(|n| hot.contains(&n));
        }
    }

    /// Finds the pads that one via is not enough for: a surge goes to ground within nanoseconds, and the
    /// current of a switching regulator jumps between its ground and those of its capacitors.
    fn find_ways_down(&mut self, board: &Board, roles: &Roles) {
        use ecad_roles::{BondKind::*, Kind};
        const SURGE: usize = 3;
        const SWITCHED: usize = 2;
        let node = |r: &ecad_roles::PadRef| board.footprints[r.part as usize].pads[r.pad as usize].node;
        let mut wanted: HashMap<NodeId, usize> = HashMap::new();
        for part in roles.parts.iter().filter(|p| p.kind == Kind::Protection) {
            wanted.extend(part.pads.iter().map(|p| (p.node, SURGE)));
        }
        let is_regulator = |b: &&ecad_roles::Bond| roles.parts[b.to.part as usize].kind == Kind::Regulator;
        let switching: HashSet<u32> = roles.bonds.iter().filter(|b| b.kind == Switching).map(|b| b.to.part).collect();
        for b in roles.bonds.iter().filter(is_regulator).filter(|b| switching.contains(&b.to.part) && matches!(b.kind, HotLoop | Bulk | Decoupling)) {
            wanted.extend(b.back.iter().flat_map(|(x, y)| [(node(x), SWITCHED), (node(y), SWITCHED)]));
        }
        // Where the current of the output jumps from the ground of the chip to that of the capacitors there.
        let is_ground = |r: &ecad_roles::PadRef| roles.kind(board.footprints[r.part as usize].pads[r.pad as usize].net) == NetKind::Ground;
        for b in roles.bonds.iter().filter(is_regulator).filter(|b| switching.contains(&b.to.part) && b.kind == HotLoop && is_ground(&b.from) && is_ground(&b.to)) {
            wanted.extend([(node(&b.from), SWITCHED), (node(&b.to), SWITCHED)]);
        }
        for pin in &mut self.pins {
            pin.ways_down = pin.node.and_then(|n| wanted.get(&n).copied()).unwrap_or(1);
        }
    }

    /// Finds out what supplies and grounds carry.
    fn find_power(&mut self, board: &Board, roles: &Roles, intent: &Intent) {
        let known = self.pins.iter().enumerate().filter_map(|(i, p)| Some((p.node?, i as u32)));
        let known: HashMap<NodeId, u32> = known.collect();
        use ecad_roles::Kind::*;
        let is_idle = |k| matches!(k, Capacitor | Resistor | Protection | Led | TestPoint | MountingHole);
        let idle = roles.parts.iter().zip(&board.footprints).filter(|p| is_idle(p.0.kind));
        let idle: HashSet<NodeId> = idle.flat_map(|p| p.1.pads.iter().map(|d| d.node)).collect();
        let node = |r: &ecad_roles::PadRef| board.footprints[r.part as usize].pads[r.pad as usize].node;
        for (net, it) in self.nets.iter_mut().zip(&intent.nets) {
            (net.is_ground, net.edge) = (it.kind == NetKind::Ground, it.bus.is_fast().then(|| it.bus.needs().edge));
            if it.amps.is_none() && !matches!(it.kind, NetKind::Supply | NetKind::Ground) {
                continue;
            }
            let amps = it.amps.as_ref().map(|a| a.amps);
            let pins = |f: &Feed| f.pads.iter().filter_map(|r| known.get(&node(r)).copied()).collect::<Vec<u32>>();
            let most = it.feeds.iter().max_by(|a, b| a.amps.total_cmp(&b.amps));
            let feeds = most.map_or(Vec::new(), pins);
            let others = it.feeds.iter().filter(|f| most.is_some_and(|m| !std::ptr::eq(*f, m)));
            let known = others.map(|f| (pins(f), f.amps)).filter(|k| !k.0.is_empty()).collect();
            let is_idle = |p: &&u32| self.pins[**p as usize].node.is_some_and(|n| idle.contains(&n));
            let idle = net.pins.iter().filter(is_idle).copied().collect();
            net.power = Some(Power { amps, feeds, known, idle });
        }
    }

    /// Plans supplies that carry much wider than the rest.
    fn find_widths(&mut self) {
        const WIDTHS: [f64; 11] = [0.3e6, 0.4e6, 0.5e6, 0.6e6, 0.8e6, 1.0e6, 1.2e6, 1.5e6, 2e6, 2.5e6, MOST_WIDTH];
        /// At most so many times the usual width.
        const MOST: f64 = 15.0;
        /// How much worse a thin track is for them.
        const TOO_THIN: f32 = 3.0;
        // Each width needs more memory and time, which large boards do not have.
        const LARGE: f64 = 30e6;
        let (step, size) = (self.grid_step(), self.bounds.size());
        let points = size.0 as f64 * size.1 as f64 * self.layers.len() as f64 / (step * step);
        for n in 0..self.nets.len() {
            let Some(class) = self.classes.get(self.nets[n].class) else { continue };
            let net = &self.nets[n];
            let amps = net.power.as_ref().and_then(|p| p.amps).unwrap_or(0.0);
            let widest = |l: usize| class.widest[l].min(MOST_WISHED);
            // One with a plane only needs short tracks to it.
            let aim = |l: usize| if self.plan.is_tight || net.is_ground || !net.planes.is_empty() { 0.0 } else { self.supply_width(net, l) };
            let width = |l: usize| {
                let usual = class.width[l];
                let before = match net.wished {
                    Some(Wide::Asked(w)) => return w.max(class.thinnest[l]).min(widest(l)),
                    Some(Wide::Before(w)) => w,
                    None => 0.0,
                };
                let needed = self.width_for(amps, 0).min(MOST * usual).min(MOST_WIDTH).max(before).max(aim(l)).min(widest(l));
                WIDTHS.into_iter().rfind(|w| *w <= needed).filter(|w| *w > 1.3 * usual && points < LARGE).unwrap_or(usual)
            };
            let is_needed = self.width_for(amps, 0) > 1.3 * class.width[0] || net.wished.is_some();
            let width: Vec<f64> = (0..self.layers.len()).map(width).collect();
            let is_own = width != class.width;
            let net = &mut self.nets[n];
            net.neck.iter_mut().zip(&width).for_each(|(neck, w)| *neck = neck.min(*w));
            net.width = width;
            net.narrow = if !is_own { NARROW } else if is_needed { TOO_THIN } else { NOT_NICE };
        }
    }

    /// Leaves wide supplies for later, when all others have found their way.
    pub fn make_tight(&mut self) {
        Arc::make_mut(&mut self.plan).is_tight = true;
        self.find_widths();
    }

    /// How wide the tracks of a supply are at least where there is room: twice what is usual on the board, or what
    /// their class says. None of that for other nets, and for the supply pin of a chip behind a resistor.
    pub fn supply_width(&self, net: &Net, layer: usize) -> f64 {
        const USUAL: f64 = 2.0;
        /// In amperes.
        const LITTLE: f64 = 0.05;
        if net.power.as_ref().is_none_or(|p| p.amps.is_some_and(|a| a < LITTLE)) {
            return 0.0;
        }
        let own = self.classes[net.class].width[layer];
        let usual = self.classes.iter().find(|c| c.name == "Default").map_or(own, |c| c.width[layer]);
        own.max(USUAL * usual.min(own))
    }

    /// The width that keeps a track on a layer cool, for some amperes.
    pub fn width_for(&self, amps: f64, layer: usize) -> f64 {
        /// How much warmer than the board it may get, in degrees.
        const WARMING: f64 = 10.0;
        let is_inner = !matches!(self.layers[layer], Layer::F_CU | Layer::B_CU);
        Bar { width: 1.0, thickness: self.thickness[layer], is_inner }.width_for(amps, WARMING) * 1e6
    }

    /// The distance between the points of a grid that suits the board: tracks side by side should be
    /// a whole number of steps apart.
    pub fn grid_step(&self) -> f64 {
        const USUAL: f64 = 100_000.0;
        let mut pins = vec![0; self.classes.len()];
        self.nets.iter().filter(|n| n.pins.len() > 1).for_each(|n| pins[n.class] += n.pins.len());
        let Some(most) = (0..pins.len()).max_by_key(|&c| pins[c]) else { return USUAL };
        let pitch: Vec<f64> = self.classes[most].width.iter().enumerate().map(|(l, w)| w + self.usual_gap(most, most, 1 << l).track).collect();
        // Where their width is another one on some layers, the step that wastes least on all of them.
        let waste = |step: f64| pitch.iter().map(|p| (p / step - 1e-6).ceil() * step / p).sum::<f64>();
        let steps = pitch.iter().map(|p| p / (p / USUAL).ceil().max(3.0));
        let step = steps.min_by(|&a, &b| waste(a).total_cmp(&waste(b))).unwrap_or(USUAL);
        // Large boards would need too much memory.
        const MOST_POINTS: f64 = 60e6;
        let size = self.bounds.size();
        let least = (size.0 as f64 * size.1 as f64 * self.layers.len() as f64 / MOST_POINTS).sqrt();
        step.clamp(50_000.0, USUAL).max(least)
    }

    /// How far two classes have to stay away from each other on some layers, outside of areas with gaps of their own.
    #[inline]
    pub fn usual_gap(&self, a: usize, b: usize, layers: u32) -> Gap {
        let on = self.by_layers.iter().filter(|g| g.0 & layers != 0);
        on.map(|g| g.1[a][b]).reduce(Gap::at_least).unwrap_or(self.between[a][b])
    }

    /// Whether several routers at once would take too much memory.
    pub fn is_huge(&self) -> bool {
        const MOST_POINTS: f64 = 25e6;
        let (size, step) = (self.bounds.size(), self.grid_step());
        size.0 as f64 * size.1 as f64 * self.layers.len() as f64 / step / step > MOST_POINTS
    }

    /// Whether two classes have to stay away from the same things.
    pub fn is_alike(&self, a: usize, b: usize) -> bool {
        self.between[a] == self.between[b] && self.by_layers.iter().all(|g| g.1[a] == g.1[b]) && self.areas.iter().all(|z| z.both[a] == z.both[b] && z.one[a] == z.one[b]) && self.classes[a].kept_out == self.classes[b].kept_out && self.classes[a].kept_in == self.classes[b].kept_in && self.classes[a].small_in == self.classes[b].small_in
    }

    /// Whether tracks of two classes have to keep the same distances to all others and to all that does not move.
    pub fn has_same_gaps(&self, a: usize, b: usize) -> bool {
        let are_same = |rows: &[Vec<Gap>]| rows[a] == rows[b] && rows.iter().all(|row| row[a] == row[b]);
        are_same(&self.between) && self.by_layers.iter().all(|g| are_same(&g.1)) && self.gaps.iter().all(|row| row[a] == row[b]) && self.areas.iter().all(|z| are_same(&z.both) && are_same(&z.one))
    }

    /// The widest gap that a net has to keep to any other.
    pub fn widest_gap(&self, net: u32) -> f64 {
        let class = self.nets[net as usize].class;
        let others = self.nets.iter().filter(|n| !n.pins.is_empty()).map(|n| self.between[class][n.class].track);
        others.fold(0.0, f64::max)
    }

    /// The same task with only small gaps, to see what the wide ones are in the way of.
    pub fn without_wide_gaps(&self) -> Task {
        const SMALL: f64 = 100_000.0;
        let through = self.plan.through();
        let mut out = self.clone();
        for g in out.between.iter_mut().chain(out.by_layers.iter_mut().flat_map(|g| &mut g.1)).chain(&mut out.gaps).chain(out.areas.iter_mut().flat_map(|a| a.both.iter_mut().chain(&mut a.one))).flatten() {
            let small = |gap: f64| if gap >= through { SMALL } else { gap };
            *g = Gap { vias: small(g.vias), ..Gap::of(small(g.track), small(g.via)) };
        }
        out
    }

    /// Whether a pin lies in an area that lets no track out of it on any of its layers, and no via, such as one that keeps the
    /// surroundings of an antenna free and forgets its own pad.
    pub fn is_shut_off(&self, pin: &Pin) -> bool {
        let class = self.nets[pin.net as usize].class;
        let is_around = |t: &&Thing| t.net == 0 && t.is_area && t.stops_tracks && t.stops_vias && !t.only_small && t.solid.distance(pin.center, 1.0) <= 0.0;
        let shut = self.things.iter().filter(is_around).filter(|t| self.gap(t, class).track >= 0.0).fold(0, |m, t| m | t.layers);
        pin.layers() & !shut == 0
    }

    pub fn has_rules_for_areas(&self, net: u32) -> bool {
        let class = &self.classes[self.nets[net as usize].class];
        class.kept_in != (0, false) || class.kept_out.iter().any(|k| *k != (0, false))
    }

    /// The same task without the rules that hold in areas only.
    pub fn without_rules_for_areas(&self) -> Task {
        let mut out = self.clone();
        // Nothing else that has no net is only in the way of some classes.
        out.things.retain(|t| t.only_small || t.net != 0 || !self.gaps[t.gaps as usize].contains(&Gap::NONE));
        out
    }

    /// Whether tracks of two classes are in each other's way on whatever layers they are.
    pub fn is_apart(&self, a: usize, b: usize) -> bool {
        self.between[a][b].track >= self.plan.through()
    }

    pub fn gap(&self, thing: &Thing, class: usize) -> Gap {
        self.gaps[thing.gaps as usize][class]
    }

    /// How far the middle of a via has to stay away from something.
    pub fn via_reach(&self, thing: &Thing, class: usize, size: ViaSize) -> f64 {
        let ring = size.width / 2.0 + self.gap(thing, class).via;
        if thing.is_copper { ring.max(size.drill / 2.0 + self.hole_to_copper) } else { ring }
    }

    /// The same where a slot is between them.
    pub fn via_air(&self, thing: &Thing, class: usize, size: ViaSize) -> f64 {
        let ring = size.width / 2.0 + self.gap(thing, class).air;
        if thing.is_copper { ring.max(size.drill / 2.0 + self.hole_to_copper) } else { ring }
    }

    /// A bit for each layer that a kind of via joins: 0 is the usual one, 1 the small one, then those of `shorts`.
    pub fn layers_of(&self, kind: u8) -> u32 {
        (kind as usize).checked_sub(2).map_or((1 << self.layers.len()) - 1, |k| self.shorts[k].layers)
    }

    /// A bit for each kind of via that is two laser holes on top of each other.
    pub fn stacks(&self) -> u32 {
        self.shorts.iter().enumerate().filter(|s| s.1.is_stack()).fold(0, |m, (k, _)| m | 1 << (k + 2))
    }

    /// How large a kind of via of a class is.
    pub fn size_of(&self, class: &Class, kind: u8) -> ViaSize {
        match kind {
            0 => class.via,
            1 => class.small_via.unwrap_or(class.via),
            k => class.shorts[k as usize - 2],
        }
    }

    pub fn class(&self, net: usize) -> &Class {
        &self.classes[self.nets[net].class]
    }

    /// Finds how thin tracks have to be to leave the pins of each net.
    fn find_necks(&mut self) {
        let boxes: Vec<Rect> = self.things.iter().map(|t| t.solid.bounds).collect();
        let tree = ecad_shape::Tree::new(&boxes);
        for n in 0..self.nets.len() {
            let net = &self.nets[n];
            // Without pins it has none.
            let Some(class) = self.classes.get(net.class) else { continue };
            let widest = class.width.iter().copied().fold(0.0, f64::max);
            let mut neck = widest;
            for pin in net.pins.iter().map(|&p| &self.pins[p as usize]).filter(|p| p.is_pad) {
                let reach = widest / 2.0 + 1_000_000.0;
                let layers = pin.layers();
                let least = |l: &usize| layers >> l & 1 == 1;
                let thinnest = (0..self.layers.len()).filter(least).map(|l| class.thinnest[l]).fold(0.0, f64::max);
                let mut room = f64::INFINITY;
                tree.visit(&Rect::of([pin.center.round()]).grown(reach as Nm), |i| {
                    let t = &self.things[i];
                    if t.stops(widest / 2.0) && t.net != n as u32 && t.layers & layers != 0 {
                        let (gap, far) = (self.gap(t, net.class), t.solid.distance(pin.center, reach));
                        let need = gap.track + widest / 2.0;
                        if far >= need || !t.is_behind_slot(pin.center, pin.center, far, need, gap.air + widest / 2.0) {
                            room = room.min(far - gap.track);
                        }
                    }
                    true
                });
                // Not so wide that only the very middle of the pin is good enough.
                const EASE: f64 = 30_000.0;
                room = (room - EASE).max(room.min(thinnest / 2.0));
                // Tracks from thin pads are not wider than the pad.
                neck = neck.min(2.0 * room).min(pin.width.max(thinnest));
            }
            // Few different widths, so that few maps are needed.
            const STEP: f64 = 25_000.0;
            let on = |(&width, &thinnest): (&f64, &f64)| {
                let neck = if neck < width { (neck / STEP).floor() * STEP } else { neck };
                neck.max(thinnest).min(width)
            };
            self.nets[n].neck = class.width.iter().zip(&class.thinnest).map(on).collect();
        }
    }
}

/// The board's surface, if rules ask for a distance along it.
fn surface(board: &Board, rules: &Rules) -> Option<Surface> {
    /// Dirt closes slots that are less wide than this in usual surroundings (IEC 60664-1, 6.8).
    const NARROWEST: Nm = 1_000_000;
    let set = rules.settings.setup.groove_width;
    let of = || Surface::new(board, cuts::CURVES, if set > 0 { set } else { NARROWEST });
    rules.has_custom(Kind::Creepage).then(of).filter(|s| !s.corners.is_empty())
}

fn is_clearance_ruled(r: &Reader<'_>) -> bool {
    [Kind::Clearance, Kind::Creepage, Kind::PhysicalClearance].iter().any(|&k| r.checker.rules.has_custom(k))
}

/// Joins classes that only differ in their names. Where rules name the two lines of each pair, each net has a class of its own, but
/// how close a line may be to the other one of its pair is kept with the pair (see [`Partner`]), and here it makes no difference.
fn merge_classes(r: &mut Reader<'_>, nets: &mut [Net]) {
    let count = r.classes.len();
    let mates: Vec<Option<NetId>> = r.samples.iter().map(|&n| r.mate(n)).collect();
    let are_mates = |a: usize, b: usize| mates[a] == Some(r.samples[b]);
    let layers = &r.layers[..if is_clearance_ruled(r) { r.layers.len() } else { 1 }];
    // Everywhere, and in each area.
    let usual = layers.iter().map(|&l| (l, [Pt::default(); 2]));
    let inside = r.spaces.iter().flat_map(|s| r.layers.iter().enumerate().filter(|(l, _)| s.layers >> l & 1 == 1).map(|(_, &l)| (l, s.at)));
    let places: Vec<(Layer, [Pt; 2])> = usual.chain(inside.flat_map(|(l, at)| [(l, [at; 2]), (l, [at, Pt::default()])])).collect();
    let checkers: Vec<[Checker<'_>; 3]> = if count > 0 { places.iter().map(|&(layer, at)| r.at_places(at, layer)).collect() } else { Vec::new() };
    let between = |a: usize, b: usize| -> Vec<Gap> {
        let to = |(&(layer, [at, away]), [of_track, of_via, _]): (&(Layer, [Pt; 2]), &[Checker<'_>; 3])| {
            let ((track, via), (other, _)) = (r.planned(a, at, layer), r.planned(b, away, layer));
            r.gap_by([of_track, of_via], Kind::Clearance, &track, &via, Some(Item::Track(&other)), layer)
        };
        places.iter().zip(&checkers).map(to).collect()
    };
    let of_net: HashMap<NetId, usize> = r.samples.iter().enumerate().map(|(i, &n)| (n, i)).collect();
    // Mostly rules name some nets together with a few others each, and all others are alike to them.
    let special: Vec<BTreeSet<usize>> = r.looks.iter().map(|(_, named)| named.iter().filter_map(|n| of_net.get(n).copied()).collect()).collect();
    let mut of_look: Vec<Vec<usize>> = vec![Vec::new(); r.looks.iter().map(|l| l.0 as usize + 1).max().unwrap_or(0)];
    r.looks.iter().enumerate().for_each(|(i, l)| of_look[l.0 as usize].push(i));
    let is_plain = |a: usize, b: usize| !special[a].contains(&b) && !special[b].contains(&a) && !are_mates(a, b);
    // Nothing if rules name them all together.
    let usually = |s: usize, t: usize| -> Option<Vec<Gap>> {
        let mut pairs = of_look[s].iter().flat_map(|&a| of_look[t].iter().map(move |&b| (a, b)));
        pairs.find(|&(a, b)| is_plain(a, b)).map(|(a, b)| between(a, b))
    };
    let rows: Vec<Vec<Option<Vec<Gap>>>> = (0..of_look.len()).map(|s| (0..of_look.len()).map(|t| usually(s, t)).collect()).collect();
    let named: Vec<BTreeMap<usize, Vec<Gap>>> = (0..count).map(|a| (0..count).filter(|&b| !is_plain(a, b)).map(|b| (b, between(a, b))).collect()).collect();
    let mut kept: Vec<usize> = Vec::new();
    let mut new = vec![0; count];
    for i in 0..count {
        let c = &r.classes[i];
        let same = kept.iter().position(|&k| {
            let o = &r.classes[k];
            let [own, other] = [i, k].map(|n| &rows[r.looks[n].0 as usize]);
            let gaps = |a: usize, b: usize| named[a].get(&b).or(rows[r.looks[a].0 as usize][r.looks[b].0 as usize].as_ref());
            let are_alike = own.iter().zip(other).all(|(a, b)| a.is_none() || b.is_none() || a == b);
            let is_same = |&b: &usize| are_mates(k, b) || are_mates(i, b) || gaps(i, b) == gaps(k, b);
            Class { name: String::new(), ..c.clone() } == Class { name: String::new(), ..o.clone() } && are_alike && named[i].keys().chain(named[k].keys()).all(is_same)
        });
        new[i] = same.unwrap_or_else(|| {
            kept.push(i);
            kept.len() - 1
        });
    }
    r.classes = kept.iter().map(|&k| r.classes[k].clone()).collect();
    r.samples = kept.iter().map(|&k| r.samples[k]).collect();
    nets.iter_mut().filter(|n| !n.pins.is_empty()).for_each(|n| n.class = new[n.class]);
}

fn obstacles(r: &mut Reader<'_>, every: u32, nets: &[Net], through: f64) -> (Vec<Thing>, Vec<Hole>) {
    let mut things = Vec::new();
    let mut holes = Vec::new();
    let front = r.layers[0];
    let board = r.board;
    let by_layer = is_clearance_ruled(r);
    for item in Item::all(board) {
        let node = item.node();
        if let Item::Zone(_, z) = item {
            if let Some(k) = z.keepout.filter(|k| k.tracks || k.vias) {
                let solid = Arc::new(Solid::of(&r.outlines.shape(item, front)));
                let gaps = r.known_gaps(vec![Gap::of(LEAST_GAP, LEAST_GAP); r.classes.len()]);
                let layers = r.mask(z.layers);
                things.push(Thing { solid, layers, net: 0, gaps, stops_tracks: k.tracks, stops_vias: k.vias, is_copper: false, is_area: true, around: None, spares: 0.0, only_small: false });
            }
            continue;
        }
        if matches!(item, Item::Footprint(_)) || node.is_none() {
            continue;
        }
        let net = item.net().map_or(0, |n| n.0);
        let is_bare = matches!(item, Item::Pad(_, p) if p.kind == PadKind::Mechanical);
        for (layers, solid) in r.copper(item) {
            let at = solid.bounds.min + Pt { x: solid.bounds.size().0 as Nm / 2, y: solid.bounds.size().1 as Nm / 2 };
            let kind = if is_bare { Kind::HoleClearance } else { Kind::Clearance };
            let net = if is_bare { 0 } else { net };
            // Only custom rules tell layers apart.
            let on = (0..r.layers.len()).filter(|l| layers >> l & 1 == 1).take(if by_layer { 32 } else { 1 });
            let mut by_gaps: Vec<(u32, u32)> = Vec::new();
            for l in on {
                let gaps = r.gaps_to(kind, Some(item), at, r.layers[l]);
                let gaps = r.with_mate(gaps, item, at, r.layers[l], nets);
                let gaps = r.beside_areas(gaps, kind, item, &solid, l);
                match by_gaps.iter_mut().find(|g| g.0 == gaps) {
                    Some(known) => known.1 |= 1 << l,
                    None => by_gaps.push((gaps, if by_layer { 1 << l } else { layers })),
                }
            }
            for &(gaps, layers) in &by_gaps {
                if let Some(parts) = tie_parts(r, item, layers, gaps, nets) {
                    let parts_of: Vec<u32> = parts.iter().map(|p| p.0).filter(|n| *n != 0).collect();
                    things.extend(parts.into_iter().map(|(net, solid)| {
                        let solid = Arc::new(solid);
                        Thing { solid, layers, net, gaps, stops_tracks: true, stops_vias: true, is_copper: true, is_area: false, around: None, spares: 0.0, only_small: false }
                    }));
                    // Usual tracks have to get to the pads that it lies on, wide ones do not.
                    let nets = nets.iter().enumerate().filter(|(n, _)| parts_of.contains(&(*n as u32)));
                    let spares = nets.map(|(_, n)| r.classes[n.class].width[layers.trailing_zeros() as usize] / 2.0).fold(0.0, f64::max);
                    things.push(Thing { solid: solid.clone(), layers, net: 0, gaps, stops_tracks: true, stops_vias: false, is_copper: true, is_area: false, around: None, spares, only_small: false });
                    // Holes have to stay away from it whatever net they are on.
                    let gaps = r.known_gaps(vec![Gap::of(LEAST_GAP, LEAST_GAP); r.classes.len()]);
                    things.push(Thing { solid: solid.clone(), layers, net: 0, gaps, stops_tracks: false, stops_vias: true, is_copper: true, is_area: false, around: None, spares: 0.0, only_small: false });
                    continue;
                }
                things.push(Thing { solid: solid.clone(), layers, net, gaps, stops_tracks: true, stops_vias: true, is_copper: !is_bare, is_area: false, around: None, spares: 0.0, only_small: false });
            }
            // Wide gaps hold on the other layers, too.
            for &(gaps, _) in by_gaps.iter().filter(|_| net != 0) {
                let wide = r.gaps[gaps as usize].iter().map(|g| if g.track >= through { *g } else { Gap::NONE }).collect::<Vec<_>>();
                if wide.iter().any(|g| *g != Gap::NONE) && layers != every {
                    let gaps = r.known_gaps(wide);
                    things.push(Thing { solid: solid.clone(), layers: every & !layers, net, gaps, stops_tracks: true, stops_vias: false, is_copper: false, is_area: true, around: None, spares: 0.0, only_small: false });
                }
            }
        }
        // A pad that has no copper on a layer gets it back once a track arrives there. Planes may stay close.
        if net != 0 && nets[net as usize].pins.len() > 1 {
            for (layers, solid) in r.copper_to_come(item) {
                let gaps = r.gaps_to(Kind::Clearance, Some(item), solid.bounds.min + Pt { x: solid.bounds.size().0 as Nm / 2, y: solid.bounds.size().1 as Nm / 2 }, r.layers[layers.trailing_zeros() as usize]);
                things.push(Thing { solid, layers, net, gaps, stops_tracks: true, stops_vias: true, is_copper: false, is_area: true, around: None, spares: 0.0, only_small: false });
            }
        }
        if let Some((line, width)) = hole(item) {
            let (a, b, radius) = (line.a.vec(), line.b.vec(), width as f64 / 2.0);
            let solid = Arc::new(Solid::new(vec![Part::Bar { a, b, radius }]));
            let net = if is_bare { 0 } else { net };
            // Some rules want more room on the layers inside, for example.
            let is_ruled = [Kind::HoleClearance, Kind::PhysicalHoleClearance].iter().any(|&k| r.checker.rules.has_custom(k));
            let mut by_gaps: BTreeMap<u32, u32> = BTreeMap::new();
            for l in 0..if is_ruled { r.layers.len() } else { 1 } {
                *by_gaps.entry(r.gaps_to(Kind::HoleClearance, Some(item), line.a, r.layers[l])).or_default() |= if is_ruled { 1 << l } else { every };
            }
            things.extend(by_gaps.into_iter().map(|(gaps, layers)| Thing { solid: solid.clone(), layers, net, gaps, stops_tracks: true, stops_vias: true, is_copper: false, is_area: false, around: None, spares: 0.0, only_small: false }));
            let gap = r.min(Kind::HoleToHole, item, Some(item), None);
            holes.push(Hole { a, b, radius, gap: gap.max(r.checker.rules.settings.setup.hole_to_hole as f64).max(LEAST_GAP) });
        }
        let on_edge = matches!(item, Item::Shape(_, s) if s.layers.contains(Layer::EDGE));
        if let (true, Item::Shape(_, s)) = (on_edge, item) {
            let line = ecad_board::Shape { width: 0, fill: ecad_board::Fill::None, ..s.clone() };
            let f = item.footprint();
            let solid = Arc::new(Solid::of(&r.outlines.shape(Item::Shape(f, &line), Layer::EDGE)));
            if solid.is_empty() {
                continue;
            }
            let gaps = r.gaps_to(Kind::EdgeClearance, Some(item), solid.bounds.min, front);
            // In old boards the width of the edge's line is the distance.
            let least = if r.checker.rules.settings.setup.edge_clearance < 0 { s.width as f64 / 2.0 } else { 0.0 };
            let gaps = r.gaps[gaps as usize].iter().map(|g| Gap::of(g.track.max(least), g.via.max(least)));
            let gaps = r.known_gaps(gaps.collect());
            things.push(Thing { solid, layers: every, net: 0, gaps, stops_tracks: true, stops_vias: true, is_copper: false, is_area: false, around: None, spares: 0.0, only_small: false });
        }
    }
    ruled_out(r, every, &mut things);
    things.extend(mask_openings(r));
    (things.into_iter().flat_map(split).collect(), holes)
}

/// Where rules for areas forbid tracks or vias of a class.
fn ruled_out(r: &mut Reader<'_>, every: u32, things: &mut Vec<Thing>) {
    let front = r.layers[0];
    let areas: Vec<PolySet> = r.areas.iter().map(|a| filled(&r.outlines.shape(Item::Zone(None, a.0), front))).collect();
    let (count, classes) = (r.layers.len(), r.classes.clone());
    // The layers, or all of them for vias.
    for layer in (0..count).map(Some).chain([None]) {
        let is_in = |of: (u32, bool)| layer.map_or(of.1, |l| of.0 >> l & 1 == 1);
        let mut add = |set: &PolySet, gaps: Vec<Gap>| {
            let solid = Arc::new(Solid::new(vec![Part::Filled(Outline::new(set))]));
            let (layers, gaps) = (layer.map_or(every, |l| 1 << l), r.known_gaps(gaps));
            things.push(Thing { solid, layers, net: 0, gaps, stops_tracks: layer.is_some(), stops_vias: layer.is_none(), is_copper: false, is_area: true, around: None, spares: 0.0, only_small: false });
        };
        let of = |is_barred: &dyn Fn(&Class) -> bool| -> Option<Vec<Gap>> {
            let gap = |c: &Class| if is_barred(c) { Gap::of(LEAST_GAP, LEAST_GAP) } else { Gap::NONE };
            let gaps: Vec<Gap> = classes.iter().map(gap).collect();
            gaps.iter().any(|g| *g != Gap::NONE).then_some(gaps)
        };
        for (i, set) in areas.iter().enumerate() {
            if let Some(gaps) = of(&|c| is_in(c.kept_out[i])) {
                add(set, gaps);
            }
        }
        // All around the areas that a class has to stay in. Most often that is the same for many.
        let home = |c: &Class| -> Vec<bool> { if is_in(c.kept_in) { c.kept_out.iter().map(|&k| !is_in(k)).collect() } else { Vec::new() } };
        let homes: BTreeSet<Vec<bool>> = classes.iter().map(home).filter(|h| !h.is_empty()).collect();
        for inside in homes {
            let rest = outside_of(&areas, &inside);
            if let Some(gaps) = of(&|c| home(c) == inside) {
                add(&rest, gaps);
            }
        }
    }
    // The same for vias that are smaller there than elsewhere.
    let homes: Vec<&Class> = classes.iter().filter(|c| !c.small_in.is_empty()).collect();
    for (k, c) in homes.iter().enumerate() {
        let key = |c: &Class| (c.small_in.clone(), c.small_via);
        if homes[..k].iter().any(|o| key(o) == key(c)) {
            continue;
        }
        let solid = Arc::new(Solid::new(vec![Part::Filled(Outline::new(&outside_of(&areas, &c.small_in)))]));
        let gaps = classes.iter().map(|o| if key(o) == key(c) { Gap::of(LEAST_GAP, LEAST_GAP) } else { Gap::NONE }).collect();
        let gaps = r.known_gaps(gaps);
        things.push(Thing { solid, layers: every, net: 0, gaps, stops_tracks: false, stops_vias: true, is_copper: false, is_area: true, around: None, spares: 0.0, only_small: true });
    }
}

/// Everything but some of the areas.
fn outside_of(areas: &[PolySet], inside: &[bool]) -> PolySet {
    const FAR: Nm = 1_000_000_000;
    let corners = [(-FAR, -FAR), (FAR, -FAR), (FAR, FAR), (-FAR, FAR)].map(|(x, y)| Pt { x, y });
    let mut rest = PolySet::from(corners.to_vec());
    inside.iter().zip(areas).filter(|h| *h.0).for_each(|h| rest.subtract(h.1));
    rest
}

/// Openings of the solder mask that reach further than the usual distance: solder there would join
/// the copper of other nets with what the opening is for.
fn mask_openings(r: &mut Reader<'_>) -> Vec<Thing> {
    let (board, outlines) = (r.board, r.outlines);
    let setup = &r.checker.rules.settings.setup;
    let room = (setup.mask_to_copper as f64).max(LEAST_GAP);
    let gaps = r.known_gaps(vec![Gap::of(room, room); r.classes.len()]);
    let mut out = Vec::new();
    for (mask, copper) in [(Layer::F_MASK, Layer::F_CU), (Layer::B_MASK, Layer::B_CU)] {
        let Some(layer) = r.layers.iter().position(|&l| l == copper) else { continue };
        for item in Item::all(board) {
            let is_open = match item {
                Item::Pad(_, p) => p.kind != PadKind::Mechanical && p.layers.contains(mask),
                Item::Shape(_, s) => s.layers.contains(mask),
                _ => false,
            };
            if !is_open {
                continue;
            }
            let growth = outlines.mask_growth(item, mask);
            let own = item.net().filter(|n| *n != NetId::NONE && outlines.has_copper(item, copper));
            if own.is_some() {
                let gaps = r.gaps_to(Kind::Clearance, Some(item), Pt::default(), copper);
                if r.gaps[gaps as usize].iter().all(|g| g.track >= growth as f64 + room) {
                    continue;
                }
            }
            let area = outlines.polygons(item, mask, growth, Fit::Outside);
            if area.is_empty() {
                continue;
            }
            // Without copper of its own it is for the pads in it.
            let of_part = |f: &&Footprint| own.is_none() && item.footprint().is_none_or(|g| g.node == f.node);
            let pads = board.footprints.iter().filter(of_part).flat_map(|f| f.pads.iter().map(move |p| Item::Pad(f, p)));
            let bounds = area.bounds();
            let inside = pads.filter(|p| outlines.has_copper(*p, copper)).filter(|p| {
                let shape = outlines.shape(*p, copper);
                shape.bounds().touches(&bounds) && {
                    let mut both = outlines.polygons(*p, copper, 0, Fit::Outside);
                    both.intersect(&area);
                    !both.is_empty()
                }
            });
            let mut nets: Vec<NetId> = own.into_iter().chain(inside.filter_map(|p| p.net())).collect();
            nets.sort_unstable();
            nets.dedup();
            // One around several pads, as at the fingers of a card, joins them anyway.
            if nets.len() > 1 {
                continue;
            }
            let solid = Arc::new(Solid::new(vec![Part::Filled(Outline::new(&area))]));
            let net = nets.first().map_or(0, |n| n.0);
            out.push(Thing { solid, layers: 1 << layer, net, gaps, stops_tracks: true, stops_vias: true, is_copper: false, is_area: true, around: None, spares: 0.0, only_small: false });
        }
    }
    out
}

/// The copper between the pads of a net tie, and other copper of a part that has no net but lies on
/// its pads, like that of antennas. What is near a pad is in the way of all nets but the pad's, so
/// that its tracks can get to it. KiCad still reports them if the part is not marked as a net tie,
/// as it does with the pad itself, but without them the part would do nothing.
fn tie_parts(r: &Reader<'_>, item: Item<'_>, layers: u32, gaps: u32, nets: &[Net]) -> Option<Vec<(u32, Solid)>> {
    let Item::Shape(Some(f), _) = item else { return None };
    if item.net().is_some_and(|n| n != NetId::NONE) {
        return None;
    }
    let ties = r.checker.rules.net_ties(f);
    let layer = r.layers[layers.trailing_zeros() as usize];
    let copper = r.outlines.polygons(item, layer, 0, Fit::Outside);
    let is_on = |p: &Pad| {
        let mut both = r.outlines.polygons(Item::Pad(f, p), layer, 0, Fit::Outside);
        both.intersect(&copper);
        !both.is_empty()
    };
    let is_tied = |p: &Pad| if ties.is_empty() { p.net != NetId::NONE && is_on(p) } else { ties.iter().any(|t| t.contains(&p.number)) };
    let pads = f.pads.iter().filter(|p| p.layers.contains(layer) && is_tied(p));
    let near = pads.map(|p| {
        let class = nets[p.net.0 as usize].class;
        let reach = r.gaps[gaps as usize][class].track + r.classes.get(class).map_or(0.0, |c| c.width[layers.trailing_zeros() as usize]) / 2.0;
        (p.net.0, r.outlines.polygons(Item::Pad(f, p), layer, reach as Nm + 1_000, Fit::Outside))
    });
    let near: Vec<(u32, PolySet)> = near.collect();
    if near.is_empty() && ties.is_empty() {
        return None;
    }
    let mut rest = copper.clone();
    let mut out = Vec::new();
    for (i, (net, area)) in near.iter().enumerate() {
        rest.subtract(area);
        let mut own = copper.clone();
        own.intersect(area);
        near.iter().enumerate().filter(|(j, o)| *j != i && o.0 != *net).for_each(|(_, o)| own.subtract(&o.1));
        out.push((*net, own));
    }
    out.push((0, rest));
    let solid = |set: &PolySet| Solid::new(vec![Part::Filled(Outline::new(set))]);
    Some(out.iter().filter(|o| !o.1.is_empty()).map(|(net, set)| (*net, solid(set))).collect())
}

/// Long arcs and texts have many parts, and are found faster one by one.
fn split(thing: Thing) -> Vec<Thing> {
    const TOGETHER: usize = 3;
    if thing.solid.parts.len() <= TOGETHER {
        return vec![thing];
    }
    let part = |parts: &[Part]| Thing { solid: Arc::new(Solid::new(parts.to_vec())), ..thing.clone() };
    thing.solid.parts.chunks(TOGETHER).map(part).collect()
}

fn plane_zones(board: &Board) -> impl Iterator<Item = (usize, &Zone)> {
    let is_plane = |z: &Zone| z.keepout.is_none() && z.teardrop.is_none() && z.net != NetId::NONE;
    let has_ring = |z: &Zone| z.outline.first().is_some_and(|c| ecad_shape::item::ring_of(c).len() > 2);
    let on_copper = |z: &Zone| board.layers.iter().any(|l| l.layer.is_copper() && z.layers.contains(l.layer));
    board.zones.iter().enumerate().filter(move |(_, z)| is_plane(z) && has_ring(z) && on_copper(z))
}

fn planes(r: &Reader<'_>, nets: &mut [Net]) -> Vec<Plane> {
    let mut planes = Vec::new();
    for (zone, z) in plane_zones(r.board) {
        let layers = r.mask(z.layers);
        let mut set = PolySet::new();
        // The first ring is the outline and the others are holes in it.
        let mut rings = z.outline.iter().map(ecad_shape::item::ring_of);
        let Some(first) = rings.next() else { continue };
        set.polygons.push(ecad_poly::Polygon { outline: first, holes: rings.collect() });
        if let Some(net) = nets.get_mut(z.net.0 as usize) {
            net.planes.push(planes.len() as u32);
        }
        planes.push(Plane {
            zone,
            net: z.net.0,
            layers,
            bounds: set.bounds(),
            outline: Outline::new(&set),
            clearance: z.clearance as f64,
            min_width: z.min_thickness as f64,
            priority: z.priority,
            keeps: match z.islands {
                Islands::Remove => None,
                Islands::Keep => Some(0.0),
                Islands::RemoveBelow(area) => Some(area),
            },
        });
    }
    planes
}
