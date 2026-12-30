//! A board that bends, as it stands when it is folded.
//!
//! It becomes many flat plates: each piece between the bends, with its rigid and its flexible parts apart, slats
//! that make up the curve of each bend, and the stiffeners. Every plate knows what it goes along with, so to fold
//! the board a little further only their places have to be worked out again.

use crate::body::{Drill, Outline};
use crate::{Body, Look, Part, Place, Space, Stack};
use ecad_board::{Board, Layer};
use ecad_flex::{Area, Flex, Fold, Home, Material, Motion, Stiffener};
use ecad_geom::{Nm, Pt};
use ecad_poly::PolySet;

/// A slat of a bend turns by about this much, in degrees. The light on it is the one of a round bend.
const TURN: f64 = 10.0;
/// Pieces smaller than this, in square millimetres, come from rounding.
const NOTHING: f64 = 1e-3;

/// How far one of [`Flex::bends`] is folded, from 0 to 1.
pub type How<'a> = &'a dyn Fn(usize) -> f64;

/// A flat part of a folded board, in the coordinates of the flat board.
#[derive(Clone, Debug)]
pub struct Plate {
    /// Without parts.
    pub space: Space,
    /// Which of [`Flex::stiffeners`] it is. `None` for the board itself.
    pub stiffener: Option<usize>,
    pub is_rigid: bool,
    home: Home,
    /// Its middle above the middle of the rigid board.
    lift: f64,
}

/// Where a plate is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Stand {
    pub place: Place,
    /// By how many radians the surface at x and y is turned against the plate: `curve[0] * x + curve[1] * y + curve[2]`,
    /// up along the first two. It is what makes a slat look round.
    pub curve: [f32; 3],
}

impl Plate {
    pub fn home(&self) -> Home {
        self.home
    }

    /// Which of [`Fold::strips`] it is a slat of.
    pub fn strip(&self) -> Option<usize> {
        if let Home::Strip(i, _) = self.home { Some(i) } else { None }
    }
}

#[derive(Clone, Debug)]
pub struct Folded {
    pub flex: Flex,
    pub fold: Fold,
    pub plates: Vec<Plate>,
    /// For each footprint what it goes along with, and how much nearer its face of the board is to the rigid one's.
    homes: Vec<(Option<Home>, f64)>,
}

fn place(m: &Motion) -> Place {
    Place { axes: m.axes.map(|a| a.map(|v| v as f32)), origin: m.shift.map(|v| v as f32) }
}

fn cut(a: &PolySet, b: &PolySet) -> PolySet {
    let mut out = a.clone();
    out.intersect(b);
    out
}

fn is_something(a: &PolySet) -> bool {
    a.area().abs() * 1e-12 > NOTHING
}

fn mm(v: Nm) -> f64 {
    f64::from(v) * 1e-6
}

/// Makes the plates of one board.
struct Maker<'a> {
    board: &'a Board,
    space: &'a Space,
    flex: &'a Flex,
    rigid: PolySet,
    out: Vec<Plate>,
}

impl Maker<'_> {
    fn add(&mut self, area: PolySet, stack: Stack, look: Look, layers: [[Option<Layer>; 4]; 2], home: Home, lift: f64, stiffener: Option<usize>) {
        if !is_something(&area) {
            return;
        }
        let drill = if stiffener.is_some() { Drill::Clear } else { Drill::Inside };
        let outline = Outline::part(area, self.space.body.has_outline, drill);
        let origin = self.space.origin;
        let body = Body::new(self.board, &outline, origin, &stack);
        let space = Space { origin, stack, body, look, layers, is_plate: true, parts: Vec::new(), missing: Vec::new() };
        self.out.push(Plate { space, stiffener, is_rigid: false, home, lift });
    }

    /// A part of a flexible area. Where no layer goes on, or nobody knows how thick it is, it looks like the board.
    fn soft(&mut self, area: PolySet, of: Option<&Area>, home: Home) {
        let known = of.and_then(|a| Some((a, a.layup.as_ref()?, *a.kept.first()?, *a.kept.last()?)));
        let Some((_, layup, front, back)) = known else {
            let (stack, look, layers) = (self.space.stack.clone(), self.space.look, self.space.layers);
            return self.add(area, stack, look, layers, home, 0.0, None);
        };
        let is_outer = [front == Layer::F_CU, back == Layer::B_CU];
        let usual = self.space.layers;
        let layers = [(0, front), (1, back)].map(|(side, l)| if is_outer[side] { usual[side] } else { [Some(l), None, None, None] });
        // On a rigid board with flexible areas the mask ends, and film covers what goes on.
        let covered = [0, 1].map(|side| !(is_outer[side] && self.flex.is_whole));
        let look = self.space.look.film(covered);
        self.add(area, Stack::plain(mm(layup.thickness) as f32), look, layers, home, layup.middle(), None);
    }

    fn stiffener(&mut self, number: usize, s: &Stiffener, area: PolySet, of: &Area, home: Home) {
        let half = f64::from(self.space.stack.thickness) / 2.0;
        let (top, bottom) = of.layup.as_ref().map_or((half, -half), |l| (l.top, l.bottom));
        let own = mm(s.thickness) / 2.0;
        let lift = if s.side == Layer::B_CU { bottom - own } else { top + own };
        let stack = Stack::plain(2.0 * own as f32);
        self.add(area, stack, Look::plain(color(s.material)), [[None; 4]; 2], home, lift, Some(number));
    }
}

/// What a stiffener looks like.
fn color(m: Material) -> [u8; 3] {
    match m {
        Material::Fr4 => [148, 152, 96],
        Material::Polyimide => [158, 92, 20],
        Material::Steel => [150, 153, 158],
        Material::Aluminium => [205, 207, 210],
    }
}

impl Folded {
    /// `None` if nothing on the board bends.
    pub fn new(board: &Board, space: &Space) -> Option<Folded> {
        let flex = Flex::of(board);
        if flex.is_none() {
            return None;
        }
        let fold = Fold::new(&flex, space.origin);
        let mut m = Maker { board, space, rigid: flex.rigid(), flex: &flex, out: Vec::new() };
        for (i, p) in fold.pieces.iter().enumerate() {
            let home = Home::Piece(i);
            let (rigid, before) = (cut(&p.area, &m.rigid), m.out.len());
            m.add(rigid, space.stack.clone(), space.look, space.layers, home, 0.0, None);
            m.out.iter_mut().skip(before).for_each(|p| p.is_rigid = true);
            for a in &flex.areas {
                m.soft(cut(&p.area, &a.area), Some(a), home);
            }
        }
        for (i, s) in fold.strips.iter().enumerate() {
            let of = flex.bends[s.bend].area.map(|a| &flex.areas[a]);
            let slats = (s.angle.to_degrees().abs() / TURN).ceil().max(2.0);
            let long = s.length / slats;
            // On the outside of the bend the slats have to reach a little further, or there were gaps between them.
            let half = of.and_then(|a| a.layup.as_ref()).map_or(0.0, |l| mm(l.thickness) / 2.0);
            let more = half * (s.angle.abs() / slats / 2.0).tan();
            for k in 0..slats as usize {
                let from = k as f64 * long;
                let area = s.band(space.origin, from - more, from + long + more);
                m.soft(area, of, Home::Strip(i, from + long / 2.0));
            }
        }
        // One that goes over a bend is a mistake, and what is on the bend is left out.
        for (n, s) in flex.stiffeners.iter().enumerate() {
            for (i, p) in fold.pieces.iter().enumerate() {
                for a in &flex.areas {
                    m.stiffener(n, s, cut(&p.area, &cut(&s.area, &a.area)), a, Home::Piece(i));
                }
            }
        }
        let plates = m.out;
        let half = f64::from(space.stack.thickness) / 2.0;
        let homes = board.footprints.iter().map(|f| {
            let at = f.transform.translate;
            let layup = flex.areas.iter().find(|a| a.area.contains(at)).and_then(|a| a.layup.as_ref());
            let lift = match layup {
                Some(l) if f.side == Layer::B_CU => l.bottom + half,
                Some(l) => l.top - half,
                None => 0.0,
            };
            (fold.home(at), lift)
        });
        let homes = homes.collect();
        Some(Folded { homes, flex, fold, plates })
    }

    /// Lets the piece at a point of the board be the one that stays where it is. Tells whether that changes anything.
    pub fn hold(&mut self, at: Pt) -> bool {
        let piece = match self.fold.home(at) {
            Some(Home::Piece(i)) => i,
            Some(Home::Strip(i, _)) => match self.fold.strips[i].from {
                Some((piece, _)) => piece,
                None => return false,
            },
            None => return false,
        };
        if piece == self.fold.held {
            return false;
        }
        // A bend may begin at its other side now.
        let center = |f: &Fold, h: Home| match h {
            Home::Strip(i, along) => Some((i, along, f.strips[i].from.map(|f| f.1))),
            Home::Piece(_) => None,
        };
        let before: Vec<_> = self.plates.iter().map(|p| center(&self.fold, p.home)).collect();
        let parts: Vec<_> = self.homes.iter().map(|h| center(&self.fold, h.0?)).collect();
        self.fold.hold(piece);
        let fold = &self.fold;
        let turned = |home: &mut Home, was: Option<(usize, f64, Option<usize>)>| {
            if let Some((i, along, side)) = was {
                let s = &fold.strips[i];
                let is_same = s.from.map(|f| f.1) == side || (side.is_none() && s.from.is_some_and(|f| f.1 == 0));
                *home = Home::Strip(i, if is_same { along } else { s.length - along });
            }
        };
        self.plates.iter_mut().zip(before).for_each(|(p, was)| turned(&mut p.home, was));
        for (h, was) in self.homes.iter_mut().zip(parts) {
            if let Some(home) = &mut h.0 {
                turned(home, was);
            }
        }
        true
    }

    /// How the board around a point is turned and shifted.
    pub fn place_at(&self, at: Pt, how: How) -> Place {
        place(&self.fold.motion_at(&self.fold.stand(how), how, at))
    }

    /// One of [`Fold::strips`] as a single plate and not as slats, for a board that lies flat. Mostly it is one.
    pub fn unbent(&self, board: &Board, space: &Space, strip: usize) -> Vec<Plate> {
        let s = &self.fold.strips[strip];
        let of = self.flex.bends[s.bend].area.map(|a| &self.flex.areas[a]);
        let mut m = Maker { board, space, rigid: PolySet::new(), flex: &self.flex, out: Vec::new() };
        m.soft(s.area.clone(), of, Home::Strip(strip, s.length / 2.0));
        m.out
    }

    /// Where each plate is.
    pub fn stand(&self, how: How) -> Vec<Stand> {
        self.stand_of(&self.plates, how)
    }

    pub fn stand_of(&self, plates: &[Plate], how: How) -> Vec<Stand> {
        let pieces = self.fold.stand(how);
        let one = |p: &Plate| {
            let up = Motion { shift: [0.0, 0.0, p.lift], ..Motion::NONE };
            let place = place(&self.fold.motion(&pieces, how, p.home).after(&up));
            let curve = match p.home {
                Home::Piece(_) => [0.0; 3],
                Home::Strip(i, along) => {
                    let s = &self.fold.strips[i];
                    let turn = s.angle * how(s.bend) / s.length.max(1e-9);
                    let zero = s.along([0.0; 2]);
                    let way = [s.along([1.0, 0.0]) - zero, s.along([0.0, 1.0]) - zero];
                    [way[0] * turn, way[1] * turn, (zero - along) * turn].map(|v| v as f32)
                }
            };
            Stand { place, curve }
        };
        plates.iter().map(one).collect()
    }

    /// For each footprint what it goes along with, and from where it is on the flat board to where it is now.
    pub fn seats<'a>(&'a self, how: How<'a>) -> impl Fn(usize) -> (Option<Home>, Place) + 'a {
        let pieces = self.fold.stand(how);
        move |footprint| {
            let (home, lift) = self.homes.get(footprint).copied().unwrap_or_default();
            let up = Motion { shift: [0.0, 0.0, lift], ..Motion::NONE };
            (home, place(&home.map_or(Motion::NONE, |h| self.fold.motion(&pieces, how, h)).after(&up)))
        }
    }

    /// The parts of the flat board where they are now.
    pub fn parts(&self, flat: &[Part], how: How) -> Vec<Part> {
        let seats = self.seats(how);
        let one = |p: &Part| {
            let moved = seats(p.footprint as usize).1;
            let mut p = p.clone();
            p.place = moved.after(&p.place);
            p.room.place = moved.after(&p.room.place);
            p
        };
        flat.iter().map(one).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Finder;

    /// 60 × 10 mm of film with a bend of 90° in the middle, a part on each side and a stiffener under the right one.
    fn folded() -> (Space, Folded) {
        let text = "(kicad_pcb (version 20241229) (general (thickness 0.2)) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) \
            (1 \"F.Mask\" user) (3 \"B.Mask\" user) (25 \"Edge.Cuts\" user)) (setup (stackup (layer \"F.Cu\" (type \"copper\") \
            (thickness 0.018)) (layer \"dielectric 1\" (type \"core\") (thickness 0.164) (material \"Polyimide\")) (layer \"B.Cu\" \
            (type \"copper\") (thickness 0.018)))) (net 0 \"\") (net 1 \"A\") \
            (footprint \"a:b\" (layer \"F.Cu\") (at 10 5) (fp_rect (start -1 -1) (end 1 1) (stroke (width 0.1) (type solid)) (layer \"F.Fab\")) \
            (model \"no.step\")) \
            (footprint \"a:b\" (layer \"F.Cu\") (at 50 5) (fp_rect (start -1 -1) (end 1 1) (stroke (width 0.1) (type solid)) (layer \"F.Fab\")) \
            (model \"no.step\")) (via (at 50 2) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1)) \
            (gr_rect (start 0 0) (end 60 10) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\")))";
        let mut board = Board::parse(text.to_owned()).unwrap();
        let line = [ecad_geom::pt(30_000_000, 0), ecad_geom::pt(30_000_000, 10_000_000)];
        let way = ecad_flex::Way { angle: 90.0, radius: Some(2_000_000), moves: false };
        let plan = ecad_flex::add_bend(&board, line, way).unwrap();
        board.edit(plan.label, |e| plan.apply(e)).unwrap();
        let space = Space::new(&board, &mut Finder::default());
        let folded = Folded::new(&board, &space).unwrap();
        (space, folded)
    }

    #[test]
    fn stands_up() {
        let (space, folded) = folded();
        // Two pieces and nine slats of 10°.
        assert_eq!(folded.plates.len(), 11);
        let flat = folded.stand(&|_| 0.0);
        assert!(flat.iter().all(|s| s.place == Place::default() && s.curve == [0.0; 3]), "{flat:?}");
        let up = folded.stand(&|_| 1.0);
        let moved = folded.parts(&space.parts, &|_| 1.0);
        assert_eq!(moved.len(), 2);
        // The piece on one side stays. The part on the other stands upright, as far away as the bend takes.
        let still = moved.iter().zip(&space.parts).filter(|(a, b)| a.room.place == b.room.place).count();
        assert_eq!(still, 1);
        let other = moved.iter().zip(&space.parts).find(|(a, b)| a.room.place != b.room.place).unwrap().0;
        let axis = other.room.place.axes[2];
        assert!(axis[2].abs() < 1e-5 && (axis[0].abs() - 1.0).abs() < 1e-5, "{axis:?}");
        // The film on both sides is a part of the thickness.
        let round = 2.0 + (0.2 + 2.0 * 0.0275) / 2.0;
        let width = round * std::f32::consts::FRAC_PI_2;
        let high = 20.0 - width / 2.0 + round;
        assert!((other.room.place.origin[2] - high).abs() < 2e-3, "{} {high}", other.room.place.origin[2]);
        // Neighbours meet: the end of one slat is where the next begins, up to what each of them is flat.
        let slats: Vec<_> = folded.plates.iter().zip(&up).filter(|(_, s)| s.curve != [0.0; 3]).collect();
        assert_eq!(slats.len(), 9);
        for s in &slats {
            let [a, b] = s.0.space.body.bounds;
            let turn = |x: f32| s.1.curve[0] * x + s.1.curve[2];
            // The first and the last one don't reach further on one side.
            assert!((turn(a[0]) + turn(b[0])).abs() < 0.01, "it is turned as much on both sides");
            assert!((turn(b[0]).abs() - 5f32.to_radians()).abs() < 0.01);
        }
        // Holes are in the plate that they are drilled into.
        assert_eq!(folded.plates.iter().map(|p| p.space.body.holes.len()).sum::<usize>(), 1);
    }

    #[test]
    fn holds_the_other_end() {
        let (space, mut folded) = folded();
        let before = folded.parts(&space.parts, &|_| 1.0);
        let held = before.iter().zip(&space.parts).position(|(a, b)| a.room.place == b.room.place).unwrap();
        let other = space.parts[1 - held].footprint;
        let at = [ecad_geom::pt(10_000_000, 5_000_000), ecad_geom::pt(50_000_000, 5_000_000)][other as usize];
        assert!(folded.hold(at) && !folded.hold(at));
        let after = folded.parts(&space.parts, &|_| 1.0);
        assert_eq!(after[1 - held].room.place, space.parts[1 - held].room.place);
        // How the two stand to each other is the same.
        let between = |p: &[Part]| p[0].room.place.back().unwrap().after(&p[1].room.place);
        let (a, b) = (between(&before), between(&after));
        assert!((0..3).all(|i| (a.origin[i] - b.origin[i]).abs() < 1e-3), "{a:?} {b:?}");
        // And the slats are still between them.
        for (p, s) in folded.plates.iter().zip(folded.stand(&|_| 1.0)).filter(|(_, s)| s.curve != [0.0; 3]) {
            let [a, b] = p.space.body.bounds;
            let turn = |x: f32| s.curve[0] * x + s.curve[2];
            assert!((turn(a[0]) + turn(b[0])).abs() < 0.01);
        }
    }
}
