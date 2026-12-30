//! How a board looks when it is folded.
//!
//! The board without its bends falls into pieces, which stay flat. One of them is held still, and each bend
//! moves what is behind it. The middle of the flexible sheet keeps its length, so a bend is as long as it is drawn.

use crate::flex::{ERROR, Flex, NOTHING, cut, less, size, strip};
use crate::motion::Motion;
use ecad_geom::{Nm, Pt};
use ecad_poly::{Corners, PolySet};
use std::collections::VecDeque;

/// Two ways to the same piece may differ by this much, in millimetres.
const LOOSE: f64 = 0.1;

/// A piece that stays flat.
#[derive(Clone, Debug)]
pub struct Piece {
    pub area: PolySet,
    /// Some of it is rigid.
    pub is_rigid: bool,
}

/// What of a bend is on the board. A bend that goes over two arms of a board has two of them.
#[derive(Clone, Debug)]
pub struct Strip {
    /// Which of [`Flex::bends`].
    pub bend: usize,
    pub area: PolySet,
    /// The pieces along its two long sides.
    pub sides: [Vec<usize>; 2],
    /// The piece that it hangs on, and on which side of it that is. `None` if nothing holds it.
    pub from: Option<(usize, usize)>,
    /// How much of the board it takes, in millimetres.
    pub length: f64,
    /// In radians when it is folded, above zero towards the front.
    pub angle: f64,
    /// The height of the sheet that keeps its length.
    pub middle: f64,
    /// A point in the middle between both sides, and the way from the first side to the second, of length 1.
    center: [f64; 2],
    way: [f64; 2],
}

/// Why a board can't be folded as it says.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Stuck {
    /// The same piece is on both sides of this bend.
    NotAcross(usize),
    /// Two ways around a hole in the board lead to different places. The last bend on one of them.
    Ring(usize),
}

#[derive(Clone, Debug, Default)]
pub struct Fold {
    /// The point of the board that lies at zero.
    pub origin: Pt,
    pub pieces: Vec<Piece>,
    pub strips: Vec<Strip>,
    /// The piece that does not move.
    pub held: usize,
    /// Each other piece with the strip that leads to it, and whether it is behind that strip or beside the piece
    /// that the strip hangs on. What a piece hangs on comes before it.
    order: Vec<(usize, usize, bool)>,
    pub(crate) stuck: Vec<Stuck>,
}

/// What something on the board goes along with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Home {
    /// One of [`Fold::pieces`].
    Piece(usize),
    /// One of [`Fold::strips`], so many millimetres from the side where it begins.
    Strip(usize, f64),
}

fn flat(p: Pt, origin: Pt) -> [f64; 2] {
    let far = p.vec() - origin.vec();
    [far.x * 1e-6, -far.y * 1e-6]
}

impl Strip {
    /// The middle of the side where it begins, and the way from there.
    pub fn begin(&self) -> ([f64; 2], [f64; 2]) {
        let is_turned = self.from.is_some_and(|f| f.1 == 1);
        let way = if is_turned { self.way.map(|v| -v) } else { self.way };
        (std::array::from_fn(|i| self.center[i] - way[i] * self.length / 2.0), way)
    }

    /// How far a point is from the side where the strip begins, in millimetres in the plane of the board.
    pub fn along(&self, p: [f64; 2]) -> f64 {
        let (start, way) = self.begin();
        (p[0] - start[0]) * way[0] + (p[1] - start[1]) * way[1]
    }

    /// What of it lies between two distances from the side where it begins, in millimetres, as it lies in the file.
    pub fn band(&self, origin: Pt, from: f64, to: f64) -> PolySet {
        let (start, way) = self.begin();
        let aside = [-way[1], way[0]];
        let far = self.area.rings().flatten().map(|p| {
            let p = flat(*p, origin);
            ((p[0] - start[0]) * aside[0] + (p[1] - start[1]) * aside[1]).abs()
        });
        let far = far.fold(0.0, f64::max) + 1.0;
        let corner = |(along, off): (f64, f64)| {
            let at = |i: usize| start[i] + way[i] * along + aside[i] * off;
            Pt { x: origin.x + ecad_geom::round(at(0) * 1e6), y: origin.y - ecad_geom::round(at(1) * 1e6) }
        };
        let ring: Vec<Pt> = [(from, -far), (from, far), (to, far), (to, -far)].map(corner).to_vec();
        cut(&self.area, &PolySet::from(ring))
    }

    /// From where to where it goes along its bend, in millimetres to the left of the way across, if it is a plain
    /// strip that is as wide everywhere. Corners may be off by `near`.
    pub fn span(&self, origin: Pt, near: f64) -> Option<[f64; 2]> {
        let (start, way) = self.begin();
        let mut rings = self.area.rings();
        let (ring, None) = (rings.next()?, rings.next()) else { return None };
        let points: Vec<[f64; 2]> = ring
            .iter()
            .map(|p| {
                let p = flat(*p, origin);
                let far = [p[0] - start[0], p[1] - start[1]];
                [far[0] * way[0] + far[1] * way[1], far[1] * way[0] - far[0] * way[1]]
            })
            .collect();
        let side = |of: fn(f64, f64) -> f64, first: f64| points.iter().map(|p| p[1]).fold(first, of);
        let (low, high) = (side(f64::min, f64::INFINITY), side(f64::max, f64::NEG_INFINITY));
        let is_at = |a: f64, b: f64| (a - b).abs() <= near;
        // Every corner lies on the edge of the strip, and none is missing.
        let on_edge = |p: &[f64; 2]| is_at(p[1], low) || is_at(p[1], high) || is_at(p[0], 0.0) || is_at(p[0], self.length);
        let has = |x: f64, y: f64| points.iter().any(|p| is_at(p[0], x) && is_at(p[1], y));
        let is_whole = [0.0, self.length].iter().all(|x| has(*x, low) && has(*x, high));
        let full = (high - low) * self.length;
        let is_full = (self.area.area().abs() * 1e-12 - full).abs() <= near * (high - low + self.length) * 2.0;
        (points.iter().all(on_edge) && is_whole && is_full).then_some([low, high])
    }

    /// Where what lies so far from its beginning ends up, seen from the piece that it hangs on. `how` is 0 for flat
    /// and 1 for folded.
    pub fn curl(&self, how: f64, along: f64) -> Motion {
        let (start, way) = self.begin();
        let turn = self.angle * how * along / self.length.max(1e-9);
        // The parts of a circle, which also hold when the bend is flat.
        let (ahead, up) = if turn.abs() < 1e-6 {
            (along, along * turn / 2.0)
        } else {
            (along * turn.sin() / turn, along * (1.0 - turn.cos()) / turn)
        };
        let at = |far: f64, high: f64| [start[0] + way[0] * far, start[1] + way[1] * far, self.middle + high];
        Motion::tilt(way, turn, at(along, 0.0), at(ahead, up))
    }
}

impl Fold {
    /// `origin` is the point of the board that is to lie at zero.
    pub fn new(flex: &Flex, origin: Pt) -> Fold {
        let mut bent = PolySet::new();
        flex.bends.iter().for_each(|b| bent.push(b.strip()));
        bent.simplify();
        let rigid = flex.rigid();
        let piece = |p| {
            let area = PolySet::from(p);
            let is_rigid = size(&cut(&area, &rigid)) > NOTHING;
            Piece { area, is_rigid }
        };
        let mut pieces: Vec<Piece> = less(&flex.board, &bent).polygons.into_iter().map(piece).collect();
        pieces.retain(|p| size(&p.area) > NOTHING);
        let strips = strips(flex, &pieces, origin);
        let mut out = Fold { origin, pieces, strips, ..Fold::default() };
        let best = |a: &usize, b: &usize| {
            let (a, b) = (&out.pieces[*a], &out.pieces[*b]);
            a.is_rigid.cmp(&b.is_rigid).then(size(&a.area).total_cmp(&size(&b.area)))
        };
        let held = (0..out.pieces.len()).max_by(best).unwrap_or(0);
        out.hold(held);
        out
    }

    /// Lets another piece be the one that does not move.
    pub fn hold(&mut self, piece: usize) {
        self.held = piece;
        self.order.clear();
        self.stuck.clear();
        self.strips.iter_mut().for_each(|s| s.from = None);
        let mut is_known = vec![false; self.pieces.len()];
        if piece >= is_known.len() {
            return;
        }
        is_known[piece] = true;
        let mut next = VecDeque::from([piece]);
        while let Some(p) = next.pop_front() {
            for (i, s) in self.strips.iter_mut().enumerate().filter(|(_, s)| s.from.is_none()) {
                let Some(side) = (0..2).find(|side| s.sides[*side].contains(&p)) else { continue };
                s.from = Some((p, side));
                if s.sides[1 - side].contains(&p) {
                    self.stuck.push(Stuck::NotAcross(s.bend));
                    continue;
                }
                for (&to, is_behind) in s.sides[side].iter().map(|p| (p, false)).chain(s.sides[1 - side].iter().map(|p| (p, true))) {
                    if !std::mem::replace(&mut is_known[to], true) {
                        self.order.push((to, i, is_behind));
                        next.push_back(to);
                    }
                }
            }
        }
        self.find_rings();
    }

    /// Where there are two ways to a piece, both have to lead to the same place.
    fn find_rings(&mut self) {
        let folded = self.stand(&|_| 1.0);
        let is_near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < LOOSE);
        for s in &self.strips {
            let Some((from, side)) = s.from else { continue };
            let ends = [folded[from], folded[from].after(&s.curl(1.0, s.length))];
            let points = s.area.rings().flatten().map(|p| {
                let [x, y] = self.at(*p);
                [x, y, s.middle]
            });
            let points: Vec<[f64; 3]> = points.collect();
            let fits = |to: usize, end: &Motion| points.iter().all(|&p| is_near(end.point(p), folded[to].point(p)));
            let is_across = !s.sides[1 - side].contains(&from);
            if is_across && [side, 1 - side].iter().zip(&ends).any(|(&i, end)| s.sides[i].iter().any(|&p| !fits(p, end))) {
                self.stuck.push(Stuck::Ring(s.bend));
            }
        }
    }

    /// A point of the board in the plane of the picture, in millimetres.
    pub fn at(&self, p: Pt) -> [f64; 2] {
        flat(p, self.origin)
    }

    /// Where each piece ends up. `how` tells of each of [`Flex::bends`] how far it is folded, from 0 to 1.
    pub fn stand(&self, how: &dyn Fn(usize) -> f64) -> Vec<Motion> {
        let mut out = vec![Motion::NONE; self.pieces.len()];
        for &(piece, strip, is_behind) in &self.order {
            let s = &self.strips[strip];
            let Some((from, _)) = s.from else { continue };
            out[piece] = if is_behind { out[from].after(&s.curl(how(s.bend), s.length)) } else { out[from] };
        }
        out
    }

    /// The strips on the way from one thing to another. When both move, only these change how they stand to each other.
    pub fn between(&self, a: Home, b: Home) -> Vec<usize> {
        let up = |home: Home| {
            let (mut out, mut at) = match home {
                Home::Strip(i, _) => (vec![i], self.strips[i].from.map(|f| f.0)),
                Home::Piece(i) => (Vec::new(), Some(i)),
            };
            while let Some(&(_, strip, is_behind)) = at.and_then(|p| self.order.iter().find(|o| o.0 == p)) {
                if is_behind {
                    out.push(strip);
                }
                at = self.strips[strip].from.map(|f| f.0);
            }
            out
        };
        let (a, b) = (up(a), up(b));
        let only = |of: &[usize], other: &[usize]| of.iter().copied().filter(|s| !other.contains(s)).collect::<Vec<_>>();
        [only(&a, &b), only(&b, &a)].concat()
    }

    /// What goes along with something that sits on the board at a point. `None` if there is no board.
    pub fn home(&self, p: Pt) -> Option<Home> {
        if let Some(i) = self.pieces.iter().position(|q| q.area.contains(p)) {
            return Some(Home::Piece(i));
        }
        if let Some((i, s)) = self.strips.iter().enumerate().find(|(_, s)| s.area.contains(p)) {
            return Some(Home::Strip(i, s.along(self.at(p)).clamp(0.0, s.length)));
        }
        // Beside the board, such as a plug that reaches over the edge: it belongs to what is nearest.
        let far = |a: &PolySet| a.distance_sq(&ecad_poly::Segment { a: p, b: p });
        (0..self.pieces.len()).min_by_key(|&i| far(&self.pieces[i].area)).map(Home::Piece)
    }

    /// Where that ends up, given where the pieces are.
    pub fn motion(&self, pieces: &[Motion], how: &dyn Fn(usize) -> f64, home: Home) -> Motion {
        match home {
            Home::Piece(i) => pieces.get(i).copied().unwrap_or(Motion::NONE),
            Home::Strip(i, along) => {
                let s = &self.strips[i];
                let base = s.from.map_or(Motion::NONE, |f| pieces[f.0]);
                base.after(&s.curl(how(s.bend), along))
            }
        }
    }

    /// Both in one.
    pub fn motion_at(&self, pieces: &[Motion], how: &dyn Fn(usize) -> f64, p: Pt) -> Motion {
        self.home(p).map_or(Motion::NONE, |h| self.motion(pieces, how, h))
    }
}

/// Finds what of each bend is on the board, and the pieces on both of its sides.
fn strips(flex: &Flex, pieces: &[Piece], origin: Pt) -> Vec<Strip> {
    /// So far beyond a side its pieces are looked for.
    const THIN: Nm = 20_000;
    let mut out = Vec::new();
    for (bend, b) in flex.bends.iter().enumerate() {
        let across = b.ways()[1];
        let half = f64::from(b.width) / 2.0;
        let layup = b.area.and_then(|a| flex.areas[a].layup.as_ref());
        let center = (b.line[0].vec() + b.line[1].vec()).scaled(0.5) - origin.vec();
        for p in cut(&PolySet::from(b.strip()), &flex.board).polygons {
            let area = PolySet::from(p);
            if size(&area) < NOTHING {
                continue;
            }
            // Only what lies beside this part of the bend, if the board has gaps.
            let mut near = area.clone();
            near.inflate(2 * THIN, Corners::AllowAcute, ERROR);
            let beside = |side: f64| {
                let by = across.scaled(side * (half + f64::from(THIN) / 2.0));
                let thin = PolySet::from(strip(b.line.map(|p| (p.vec() + by).round()), THIN));
                let thin = cut(&thin, &near);
                (0..pieces.len()).filter(|&i| size(&cut(&pieces[i].area, &thin)) > NOTHING / 10.0).collect()
            };
            out.push(Strip {
                bend,
                sides: [beside(-1.0), beside(1.0)],
                area,
                from: None,
                length: 2.0 * half * 1e-6,
                angle: b.way.angle.to_radians(),
                middle: layup.map_or(0.0, |l| l.middle()),
                center: [center.x * 1e-6, -center.y * 1e-6],
                way: [across.x, -across.y],
            });
        }
    }
    out
}
