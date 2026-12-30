//! Rows of vias: along a line, on both sides of tracks, inside the edge of the board, or all over an area.
//! They keep radio waves in, join the ground areas of all layers and lead heat away.

use crate::changes::Added;
use crate::item::{Item, Kinds, Net};
use crate::places::Place;
use crate::router::Router;
use crate::world::{ROOT, Search};
use crate::changes::{Changes, Copper};
use ecad_board::{Layer, NetId, Track, Via};
use ecad_geom::{Nm, Pt, Rect, pt};
use ecad_poly::{Corners, Fit, PolySet, Segment, arc_points, circle, edges, oval};
use ecad_rules::{Item as Thing, Kind};
use ecad_shape::closed::board_outline;

const ERROR: Nm = 5_000;

/// Where they go.
#[derive(Clone, PartialEq, Debug)]
pub enum Along {
    /// Through these points, with one at both ends.
    Line(Vec<Pt>),
    /// On both sides of all of these tracks and vias together, such as those of a pair.
    Tracks(Vec<Place>),
    /// Inside of the board's edge, and around its cut-outs.
    Edge,
    /// All over an area with these corners.
    Area(Vec<Pt>),
}

/// What is asked for. What is left out is as the rules of the board say.
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub along: Along,
    pub net: NetId,
    /// From the middle of one to the middle of the next, at most.
    pub apart: Option<Nm>,
    /// From the copper of the tracks, or from the board's edge, to the copper of the vias.
    pub gap: Option<Nm>,
    /// Diameter and hole.
    pub size: Option<(Nm, Nm)>,
}

/// The vias, and what one has to know about them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Rowed {
    pub changes: Changes,
    pub apart: Nm,
    /// Diameter and hole.
    pub size: (Nm, Nm),
    /// Places where a via of the net was already.
    pub known: usize,
    /// Places without room.
    pub blocked: Vec<Pt>,
    /// New ones that join less than two layers, as the net has no areas there.
    pub idle: usize,
}

impl Rowed {
    pub fn vias(&self) -> impl Iterator<Item = &Via> + '_ {
        self.changes.added.iter().filter_map(|a| match &a.copper {
            Copper::Via(v) => Some(&**v),
            Copper::Track(_) => None,
        })
    }

    /// Up to which frequency they are a wall, in gigahertz: a twentieth of the wavelength in the board apart.
    pub fn good_to(&self) -> f64 {
        good_to(self.apart)
    }

    /// In one sentence.
    pub fn says(&self) -> String {
        let new = self.changes.added.len();
        let vias = |n: usize| if n == 1 { "1 via".to_owned() } else { format!("{n} vias") };
        let mut out = match (new, self.known) {
            (0, 0) => "There is no room for a via".to_owned(),
            (0, _) => "All of them are there already".to_owned(),
            _ => format!("{}, {:.2} mm apart", vias(new), f64::from(self.apart) / 1e6),
        };
        if new > 0 && !self.blocked.is_empty() {
            out += &format!(", no room for {}", self.blocked.len());
        }
        if self.idle > 0 {
            let which = if self.idle == new { "They join".to_owned() } else { format!("{} of them join", self.idle) };
            out += &format!(". {which} nothing yet: the net needs copper areas on two layers there");
        }
        out
    }
}

/// How far waves go in a nanosecond in usual boards, in millimetres.
const SPEED: f64 = 144.0;

/// Up to which frequency vias this far apart are a wall, in gigahertz.
pub fn good_to(apart: Nm) -> f64 {
    SPEED / 20.0 / (f64::from(apart.max(1)) / 1e6)
}

/// How far apart they may be for that.
pub fn apart_for(gigahertz: f64) -> Nm {
    (SPEED / 20.0 / gigahertz.max(1e-3) * 1e6).min(1e8) as Nm
}

/// A line that is walked, and whether its end is its start.
struct Walk {
    points: Vec<Pt>,
    is_closed: bool,
}

impl Walk {
    fn sides(&self) -> Vec<Segment> {
        let count = self.points.len() - usize::from(!self.is_closed && !self.points.is_empty());
        edges(&self.points).take(count).filter(|s| s.a != s.b).collect()
    }
}

/// Where one is after some way.
fn at(sides: &[Segment], way: f64) -> Pt {
    let mut left = way.max(0.0);
    for s in sides {
        let long = (s.b - s.a).vec().length();
        if left <= long {
            let t = left / long;
            let on = |a: Nm, b: Nm| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as Nm;
            return pt(on(s.a.x, s.b.x), on(s.a.y, s.b.y));
        }
        left -= long;
    }
    sides.last().map_or(Pt::default(), |s| s.b)
}

fn distance(a: Pt, b: Pt) -> f64 {
    (a - b).vec().length()
}

impl Router<'_> {
    /// Finds places for a row of vias. Where one has no room, it moves along the row a bit.
    pub fn row(&self, row: &Row) -> Rowed {
        let board = self.checker.board;
        let net = Net::new(row.net.0);
        let sizes = self.sizes_for(Pt::default(), None, net, 0);
        let (diameter, drill) = row.size.unwrap_or((sizes.via_diameter, sizes.via_drill));
        let apart = row.apart.unwrap_or((4 * diameter).clamp(1_000_000, 3_000_000)).max(diameter + drill / 2);
        let mut out = Rowed { apart, size: (diameter, drill), ..Rowed::default() };
        let outline = board_outline(board, ERROR).area;

        let via = |at: Pt| {
            Item::via(at, sizes.via_layers, diameter, drill, net, sizes.via_kind)
        };
        let any = Search { limit: Some(1), ..Search::any(Kinds::ANY) };
        let nothing = |_: &crate::item::Thing, _: &crate::item::Thing| Some(0);
        // Holes in pads draw their solder away.
        let pads = Search {
            other_nets_only: false,
            override_exempt: true,
            clearance: Some(&nothing),
            ..Search { limit: Some(1), ..Search::any(Kinds::SOLID) }
        };
        let has_room = |p: Pt| {
            let via = via(p);
            (outline.is_empty() || outline.contains(p))
                && self.world.hits(ROOT, &(&via).into(), &any).is_empty()
                && self.world.hits(ROOT, &(&via).into(), &pads).is_empty()
        };
        let own: Vec<Pt> = {
            let holes = board.footprints.iter().flat_map(|f| &f.pads).filter(|p| p.net == row.net && p.drill.is_some());
            let vias = board.vias.iter().filter(|v| v.net == row.net).map(|v| v.position);
            vias.chain(holes.map(|p| p.position)).collect()
        };
        let mut new: Vec<Pt> = Vec::new();
        let step = f64::from(apart);
        // The places for one via, the best first.
        let mut place = |spots: &[Pt], out: &mut Rowed| {
            let Some(&first) = spots.first() else { return };
            if own.iter().any(|p| distance(*p, first) < 0.5 * step) {
                out.known += 1;
                return;
            }
            let is_apart = |p: &Pt| new.iter().all(|n| distance(*n, *p) >= (0.6 * step).max(f64::from(diameter)));
            if !is_apart(&first) {
                // The row comes by here twice.
                return;
            }
            match spots.iter().find(|p| is_apart(p) && has_room(**p)) {
                Some(p) => new.push(*p),
                None => out.blocked.push(first),
            }
        };

        let gap = |least: Nm| row.gap.unwrap_or(least);
        let walks: Vec<Walk> = match &row.along {
            Along::Line(points) => vec![Walk { points: points.clone(), is_closed: false }],
            Along::Edge => {
                let mut area = outline.clone();
                let setup = &self.checker.rules.settings.setup;
                let inset = gap(setup.edge_clearance.max(300_000)) + diameter / 2 + ERROR;
                area.inflate(-inset, Corners::RoundAll, ERROR);
                area.rings().map(|r| Walk { points: r.clone(), is_closed: true }).collect()
            }
            Along::Tracks(places) => self.beside(places, row, &via(Pt::default()), diameter),
            Along::Area(corners) => {
                let area = PolySet::from(corners.clone());
                let bounds = Rect::of(corners.iter().copied());
                let (w, h) = bounds.size();
                let count = |long: i64| ((long - i64::from(diameter)).max(0) / i64::from(apart)) as Nm;
                let (nx, ny) = (count(i64::from(w)), count(i64::from(h)));
                let rest = |long: i64, n: Nm| ((long - i64::from(n) * i64::from(apart)) / 2) as Nm;
                let from = bounds.min + pt(rest(w, nx), rest(h, ny));
                for (x, y) in (0..=ny).flat_map(|y| (0..=nx).map(move |x| (x, y))) {
                    let p = from + pt(x * apart, y * apart);
                    let is_in = |p: &Pt| {
                        area.contains(*p)
                            && area.rings().flat_map(|r| edges(r)).all(|s| s.distance_to(*p) >= diameter / 2)
                    };
                    let q = apart / 4;
                    let near = [pt(0, 0), pt(q, 0), pt(-q, 0), pt(0, q), pt(0, -q), pt(q, q), pt(-q, -q), pt(q, -q), pt(-q, q)];
                    if is_in(&p) {
                        let spots: Vec<Pt> = near.iter().map(|d| p + *d).filter(is_in).collect();
                        place(&spots, &mut out);
                    }
                }
                Vec::new()
            }
        };
        let free_ends = match &row.along {
            Along::Tracks(places) => self.free_ends(places),
            _ => Vec::new(),
        };
        for walk in walks {
            let sides = walk.sides();
            let long: f64 = sides.iter().map(|s| (s.b - s.a).vec().length()).sum();
            let count = (long / step - 1e-6).ceil().max(1.0);
            let each = long / count;
            for i in 0..count as usize + usize::from(!walk.is_closed) {
                let way = i as f64 * each;
                let spots = [0.0, 0.125, -0.125, 0.25, -0.25, 0.375, -0.375].map(|t| {
                    let way = way + t * each;
                    at(&sides, if walk.is_closed { way.rem_euclid(long) } else { way.min(long) })
                });
                // Around the end of a track is what it leads to, which needs no wall.
                let is_behind = |p: Pt| free_ends.iter().any(|(end, back)| {
                    let (to, back) = ((p - *end).vec(), (*back - *end).vec());
                    distance(p, *end) < 2.0 * step && to.dot(back) < 0.0
                });
                if !is_behind(spots[0]) {
                    place(&spots, &mut out);
                }
            }
        }

        out.idle = new.iter().filter(|p| self.layers_of(row.net, **p) < 2).count();
        out.changes.added = new
            .iter()
            .filter_map(|p| self.copper(&via(*p), false))
            .map(|copper| Added { copper, like: None, is_part: false, is_filled: false })
            .collect();
        out
    }

    /// On how many layers a net has an area at some place.
    fn layers_of(&self, net: NetId, p: Pt) -> usize {
        let zones = self.checker.board.zones.iter().filter(|z| z.net == net && z.keepout.is_none());
        let here = zones.filter(|z| {
            let rings = z.outline.iter().map(|r| r.flat(f64::from(ERROR)));
            rings.filter(|r| ecad_poly::ring_contains(r, p)).count() % 2 == 1
        });
        let mut layers: Vec<Layer> = here.flat_map(|z| z.layers.iter()).filter(|l| l.is_copper()).collect();
        layers.sort_by_key(|l| l.index());
        layers.dedup();
        layers.len()
    }

    /// The lines around tracks where vias go.
    fn beside(&self, places: &[Place], row: &Row, via: &Item, diameter: Nm) -> Vec<Walk> {
        let Some(Copper::Via(new)) = self.copper(via, false) else { return Vec::new() };
        let (mut all, mut least) = (PolySet::new(), 0);
        let board = self.checker.board;
        for place in places {
            let (thing, layer, wide) = match *place {
                Place::Track(i) => {
                    let t = &board.tracks[i as usize];
                    for s in sides_of(t) {
                        all.append(oval(s.a, s.b, t.width, ERROR, Fit::Outside));
                    }
                    (Thing::Track(t), t.layer, t.width)
                }
                Place::Via(i) => {
                    let v = &board.vias[i as usize];
                    all.push(circle(v.position, v.size_on(v.top) / 2, ERROR, Fit::Outside));
                    (Thing::Via(v), v.top, 0)
                }
                _ => continue,
            };
            let ruled = self.checker.eval(Kind::Clearance, thing, Some(Thing::Via(&new)), Some(layer));
            // Closer than a track is wide they would change its impedance.
            least = least.max(ruled.map_or(0, |l| l.min())).max(wide);
        }
        let gap = row.gap.unwrap_or(least.max(self.checker.rules.settings.setup.clearance));
        all.simplify();
        all.inflate(gap + diameter / 2 + 2 * ERROR, Corners::RoundAll, ERROR);
        all.rings().map(|r| Walk { points: r.clone(), is_closed: true }).collect()
    }

    /// Where tracks end without another one or a via there, each with a point that it comes from.
    fn free_ends(&self, places: &[Place]) -> Vec<(Pt, Pt)> {
        let board = self.checker.board;
        let tracks = || places.iter().filter_map(|p| if let Place::Track(i) = p { Some(&board.tracks[*i as usize]) } else { None });
        let vias = || places.iter().filter_map(|p| if let Place::Via(i) = p { Some(board.vias[*i as usize].position) } else { None });
        let ends: Vec<(Pt, Pt)> = tracks()
            .flat_map(|t| {
                let mid = t.mid.unwrap_or(t.end);
                [(t.start, mid), (t.end, t.mid.unwrap_or(t.start))]
            })
            .collect();
        let is_free = |e: &&(Pt, Pt)| ends.iter().filter(|o| o.0 == e.0).count() == 1 && !vias().any(|v| v == e.0);
        ends.iter().filter(is_free).copied().collect()
    }
}

fn sides_of(t: &Track) -> Vec<Segment> {
    let points = match t.arc() {
        Some(arc) => arc_points(&arc, t.width, ERROR),
        None => vec![t.start, t.end],
    };
    points.windows(2).map(|w| Segment { a: w[0], b: w[1] }).collect()
}
