//! Patches: flat pieces of copper about half a wave long, over ground. They are found by their shape and by
//! what feeds them, as nothing about their nets tells what they are.

use crate::band::Band;
use crate::find::{Antenna, Feed, NEAR, Ways, is_alone};
use crate::model::mm;
use ecad_advice::Advisor;
use ecad_board::{Board, Geometry, Layer, NetId};
use ecad_geom::{MM, Pt, Rect};
use ecad_intent::Bus;
use ecad_poly::{Fit, PolySet};
use ecad_roles::{Kind, NetKind};
use ecad_rules::Item;
use ecad_shape::item::Outlines;
use std::collections::HashSet;

/// Copper of an antenna over ground, by layer from the front.
#[derive(Clone, Debug, Default)]
pub(crate) struct Patches {
    pub copper: Vec<(usize, PolySet)>,
    /// The boxes around the patches alone.
    pub boxes: Vec<Rect>,
    /// The plane under them.
    pub plane: usize,
    /// Copper with these nets is part of it, too.
    pub nets: Vec<NetId>,
}

const ERROR: i32 = 10_000;
/// Smaller ones are for more than 24 GHz, or no antenna, in millimetres.
const LEAST: f64 = 2.5;

/// Whether a piece of copper could be a patch: about as wide as long, and without much missing.
fn is_patch(shape: &PolySet) -> bool {
    let r = shape.bounds();
    let (w, h) = (mm(r.max.x - r.min.x), mm(r.max.y - r.min.y));
    let full = shape.area() / f64::from(MM).powi(2) / (w * h).max(1e-9);
    w.min(h) >= LEAST && w.max(h) <= 3.0 * w.min(h) && full > 0.7
}

/// The pin of a plug for one line, as a coaxial one is: all others are its screen, joined to an area of copper.
fn pin_of(advisor: &Advisor, board: &Board, part: usize) -> Option<usize> {
    let pads = &board.footprints[part].pads;
    if advisor.roles.parts[part].kind != Kind::Connector || pads.len() < 3 {
        return None;
    }
    (0..pads.len()).find(|&k| {
        let mut screen = pads.iter().enumerate().filter(|p| p.0 != k).map(|p| p.1.net);
        let one = screen.next().unwrap_or(NetId::NONE);
        one != NetId::NONE && one != pads[k].net && screen.all(|n| n == one) && board.zones.iter().any(|z| z.net == one)
    })
}

/// The ground on each layer, drawn once.
struct Planes<'a> {
    advisor: &'a Advisor,
    outlines: Outlines<'a>,
    layers: Vec<Layer>,
    known: Vec<Option<PolySet>>,
}

impl Planes<'_> {
    fn on(&mut self, layer: usize) -> &PolySet {
        let (outlines, advisor, name) = (&self.outlines, self.advisor, self.layers[layer]);
        self.known[layer].get_or_insert_with(|| {
            let mut all = PolySet::new();
            for i in outlines.on(name) {
                if let Item::Zone(_, z) = i
                    && advisor.roles.kind(z.net) == NetKind::Ground
                {
                    all.append(outlines.polygons(i, name, 0, Fit::Inside));
                }
            }
            all.simplify();
            all
        })
    }

    /// The nearest layer behind or before `layer` with ground under nearly all of `shape`.
    fn under(&mut self, layer: usize, shape: &PolySet) -> Option<usize> {
        let count = self.layers.len();
        let mut order: Vec<usize> = (0..count).filter(|&l| l != layer).collect();
        order.sort_by_key(|&l| l.abs_diff(layer));
        let whole = shape.area();
        order.into_iter().find(|&l| {
            let mut both = shape.clone();
            both.intersect(self.on(l));
            both.area() > 0.95 * whole
        })
    }
}

/// Copper that touches lines without saying so.
struct Drawn {
    layer: usize,
    net: NetId,
    /// Its net joins no pads, or it has none.
    is_loose: bool,
    is_track: bool,
    shape: PolySet,
}

/// All antennas made of patches. Nets in `seen` are something else already.
pub(crate) fn patches(advisor: &Advisor, board: &Board, seen: &HashSet<NetId>) -> Vec<Antenna> {
    let layers = advisor.layers();
    if layers.len() < 2 {
        return Vec::new();
    }
    let known = vec![None; layers.len()];
    let pins: Vec<Option<usize>> = (0..board.footprints.len()).map(|i| pin_of(advisor, board, i)).collect();
    let mut planes = Planes { advisor, outlines: Outlines::without_rules(board, ERROR), layers: layers.to_vec(), known };
    // Drawn copper has no net in most files, but touches something that has.
    // So do tracks of nets without any pad, as other programs leave them when a line is drawn over a patch.
    let padded: HashSet<NetId> = board.footprints.iter().flat_map(|f| &f.pads).map(|p| p.net).collect();
    let mut drawn: Vec<Drawn> = Vec::new();
    for l in [0, layers.len() - 1] {
        for i in planes.outlines.on(layers[l]) {
            let (net, is_track) = match i {
                Item::Shape(_, s) if !matches!(s.geometry, Geometry::Line(..)) => (s.net, false),
                Item::Track(t) if !padded.contains(&t.net) => (t.net, true),
                _ => continue,
            };
            let is_loose = net == NetId::NONE || !padded.contains(&net);
            drawn.push(Drawn { layer: l, net, is_loose, is_track, shape: planes.outlines.polygons(i, layers[l], 0, Fit::Inside) });
        }
    }
    let is_held = |n: NetId| matches!(advisor.roles.kind(n), NetKind::Ground | NetKind::Supply);
    let mut out = Vec::new();
    for (i, f) in board.footprints.iter().enumerate() {
        for (k, pad) in f.pads.iter().enumerate() {
            let net = pad.net;
            let is_plug = pins[i] == Some(k);
            let is_radio = || advisor.intent.net(net).bus == Bus::Radio || is_alone(board, net);
            // Pins that the schematic leaves open have no net, but can still touch copper that was drawn.
            if seen.contains(&net) || is_held(net) || !is_plug && (net == NetId::NONE || !is_radio()) {
                continue;
            }
            let has_one = |a: &Antenna| net != NetId::NONE && a.holds(net);
            if out.iter().any(has_one) {
                continue;
            }
            out.extend(one(advisor, board, &mut planes, &drawn, [i, k]));
        }
    }
    out
}

fn one(
    advisor: &Advisor,
    board: &Board,
    planes: &mut Planes,
    drawn: &[Drawn],
    [part, pad]: [usize; 2],
) -> Option<Antenna> {
    let start = &board.footprints[part].pads[pad];
    let net = start.net;
    let is_own = |n: NetId| n != NetId::NONE && n == net;
    let layers = planes.layers.clone();
    let mut copper: Vec<(usize, PolySet)> = Vec::new();
    let mut boxes = Vec::new();
    let mut plane = None;
    let mut nets: Vec<NetId> = Some(net).filter(|&n| n != NetId::NONE).into_iter().collect();
    for l in [0, layers.len() - 1] {
        let mut own = PolySet::new();
        let mut pieces: Vec<PolySet> = Vec::new();
        for i in planes.outlines.on(layers[l]) {
            let shape = || planes.outlines.polygons(i, layers[l], 0, Fit::Inside);
            match i {
                Item::Track(t) if is_own(t.net) => own.append(shape()),
                Item::Zone(_, z) if is_own(z.net) => pieces.push(shape()),
                // The pads of other parts, such as the plug, are not the antenna.
                Item::Pad(f, p) if is_own(p.net) && f.pads.len() == 1 => pieces.push(shape()),
                Item::Pad(_, p) if is_own(p.net) || std::ptr::eq(p, start) => own.append(shape()),
                _ => {}
            }
        }
        // What touches it, and what touches that.
        let mut open: Vec<&Drawn> = drawn.iter().filter(|d| d.layer == l && (d.is_loose || d.net == net)).collect();
        own.simplify();
        pieces.iter().for_each(|p| own.append(p.clone()));
        loop {
            let before = open.len();
            open.retain(|&d| {
                let is_near = d.shape.bounds().touches(&own.bounds());
                let touches = is_near && {
                    let mut both = own.clone();
                    both.intersect(&d.shape);
                    both.area() > 0.0
                };
                if touches {
                    own.append(d.shape.clone());
                    if d.is_track {
                        nets.push(d.net);
                    } else {
                        pieces.push(d.shape.clone());
                    }
                }
                !touches
            });
            if open.len() == before {
                break;
            }
        }
        for p in pieces.iter().filter(|p| is_patch(p)) {
            if let Some(under) = planes.under(l, p) {
                plane = Some(under);
                boxes.push(p.bounds());
            }
        }
        if !pieces.is_empty() {
            let mut all = PolySet::new();
            pieces.into_iter().for_each(|p| all.append(p));
            all.simplify();
            copper.push((l, all));
        }
    }
    let plane = plane?;
    let &net = nets.first()?;
    nets.sort_unstable_by_key(|n| n.0);
    nets.dedup();
    let wiring = advisor.wiring(board, &nets);
    let is_here = |p: &ecad_roles::PadRef| p.part as usize == part && p.pad as usize == pad;
    let ways = Ways::new(&wiring);
    // The only pad of its net is no joint of it.
    let at = board.footprints[part].pads[pad].position;
    let joint = wiring.joints.iter().find(|j| is_here(&j.pad)).map(|j| j.spot).filter(|&s| !ways.from(s).is_empty());
    let far = |i: &usize| wiring.spots[*i].at.distance(at);
    let near = || {
        let with_track = (0..wiring.spots.len()).filter(|&i| !ways.from(i).is_empty());
        with_track.min_by(|a, b| far(a).total_cmp(&far(b))).filter(|n| far(n) < NEAR)
    };
    let spot = joint.or_else(near)?;
    let &(stretch, _) = ways.from(spot).iter().max_by(|a, b| {
        wiring.stretches[a.0].length.total_cmp(&wiring.stretches[b.0].length)
    })?;
    let s = &wiring.stretches[stretch];
    let points = if s.ends[0][0] == spot { s.points[0] } else { [s.points[0][1], s.points[0][0]] };
    let [here, there] = points.map(|p: Pt| [f64::from(p.x), f64::from(p.y)]);
    let whole = (here[0] - there[0]).hypot(here[1] - there[1]).max(1.0);
    let feed = Feed {
        at: points[0],
        layer: wiring.spots[spot].layer,
        along: [0, 1].map(|d| (here[d] - there[d]) / whole),
        width: mm(s.sizes[0]),
        place: s.place,
        before: 0.0,
        spot,
    };
    let own = (0..wiring.stretches.len()).collect();
    let band = Band::of(&[&board.nets[net.0 as usize]]);
    let patches = Some(Patches { copper, boxes, plane, nets });
    let plug = Some(part as u32);
    Some(Antenna { net, part: None, plug, feed, own, wiring, band, patches })
}

impl Antenna {
    /// Whether copper with this net is part of it.
    pub(crate) fn holds(&self, net: NetId) -> bool {
        self.net == net || self.patches.as_ref().is_some_and(|p| p.nets.contains(&net))
    }

    /// How many patches it has. Other antennas have none.
    pub fn patches(&self) -> usize {
        self.patches.as_ref().map_or(0, |p| p.boxes.len())
    }

    /// The insulation between the patches and their ground: how thick, its permittivity, and its loss.
    pub fn over(&self, advisor: &Advisor) -> Option<(f64, f64, f64)> {
        let patches = self.patches.as_ref()?;
        let at = middle(patches.boxes.first()?);
        let layer = patches.copper.iter().find(|c| c.1.bounds().contains(at)).map_or(0, |c| c.0);
        let (from, to) = (layer.min(patches.plane), layer.max(patches.plane));
        let sheets = advisor.lines.stack.between[from..to].iter().flat_map(|b| &b.sheets);
        // As capacitors one after the other.
        let [thick, series, losses] = sheets.fold([0.0; 3], |[t, s, l], x| {
            let one = x.height / x.permittivity;
            [t + x.height, s + one, l + one * x.loss]
        });
        Some((thick, thick / series, losses / series))
    }

    /// About where the patches ring, in hertz, if the insulation under them is as in the stack of the board:
    /// the longer or the shorter side is half a wave, whichever way the line goes in.
    pub fn guess(&self, advisor: &Advisor) -> Option<f64> {
        let patches = self.patches.as_ref()?;
        let r = patches.boxes.first()?;
        let along = usize::from(self.feed.along[1].abs() > self.feed.along[0].abs());
        let sides = [mm(r.max.x - r.min.x), mm(r.max.y - r.min.y)];
        let (long, wide) = (sides[along], sides[1 - along]);
        let (thick, e, _) = self.over(advisor)?;
        // After Hammerstad.
        let slow = (e + 1.0) / 2.0 + (e - 1.0) / 2.0 / (1.0 + 12.0 * thick / wide).sqrt();
        let more = 0.412 * thick * (slow + 0.3) * (wide / thick + 0.264) / ((slow - 0.258) * (wide / thick + 0.8));
        Some(2.997_924_58e11 / (2.0 * (long + 2.0 * more) * slow.sqrt()))
    }
}

fn middle(r: &Rect) -> Pt {
    Pt { x: r.min.x + (r.max.x - r.min.x) / 2, y: r.min.y + (r.max.y - r.min.y) / 2 }
}
