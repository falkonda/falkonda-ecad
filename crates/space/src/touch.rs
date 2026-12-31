//! What is where something else is already. The bodies themselves are compared, not the boxes around them.

use crate::vector::{NOWHERE, Room, V, both, cross, depth, dot, moved, shared, sub, with};
use crate::{Folded, How, Part, Place, Shelf, Space};
use ecad_board::Board;
use ecad_flex::Home;
use ecad_geom::Pt;

/// Less than this is no matter, in millimetres: parts are never that exact.
pub const LITTLE: f32 = 0.15;

type Triangle = [V; 3];

/// A part, or a board without its parts.
#[derive(Clone)]
pub struct Thing<'a> {
    own: Own<'a>,
    pub place: Place,
    /// Around it.
    pub room: Room,
}

#[derive(Clone)]
enum Own<'a> {
    Board(&'a Space),
    Part { parts: &'a [Part], footprint: usize, shelf: &'a Shelf },
}

/// The bodies of a footprint: each with where it stands, and its box if there is no more to know.
fn bodies<'a>(parts: &'a [Part], footprint: usize) -> impl Iterator<Item = &'a Part> {
    parts.iter().filter(move |p| p.footprint as usize == footprint)
}

impl<'a> Thing<'a> {
    pub fn board(space: &'a Space, place: Place) -> Thing<'a> {
        let ([a, b], half) = (space.body.bounds, space.body.thickness / 2.0);
        Thing { own: Own::Board(space), place, room: moved(&place, [[a[0], a[1], -half], [b[0], b[1], half]]) }
    }

    /// `None` for what is no body. `parts` are put where `place` says.
    pub fn part(parts: &'a [Part], footprint: usize, shelf: &'a Shelf, place: Place) -> Option<Thing<'a>> {
        let own = Own::Part { parts, footprint, shelf };
        let room = bodies(parts, footprint).fold(NOWHERE, |room, p| {
            let bounds = p.source.as_ref().and_then(|s| shelf.get(s)).flatten().and_then(|s| s.bounds());
            both(room, match bounds {
                Some(b) => moved(&place.after(&p.place), b),
                None => moved(&place.after(&p.room.place), [p.room.min, p.room.max]),
            })
        });
        (room[0][0] <= room[1][0]).then_some(Thing { own, place, room })
    }

    fn is_board(&self) -> bool {
        matches!(self.own, Own::Board(_))
    }

    /// The same thing as it is seen from another place.
    fn seen(&self, from: &Place) -> Option<Thing<'a>> {
        let place = from.after(&self.place);
        match self.own {
            Own::Board(space) => Some(Thing::board(space, place)),
            Own::Part { parts, footprint, shelf } => Thing::part(parts, footprint, shelf, place),
        }
    }

    /// Its triangles that reach into a room.
    fn within(&self, room: Room) -> Vec<(Room, Triangle)> {
        let mut out = Vec::new();
        let mut take = |t: Triangle| {
            let around = t.iter().fold(NOWHERE, |r, p| with(r, *p));
            if depth(around, room) >= 0.0 {
                out.push((around, t));
            }
        };
        let (parts, footprint, shelf) = match self.own {
            Own::Board(space) => {
                let (body, half) = (&space.body, space.body.thickness / 2.0);
                for z in [half, -half] {
                    for t in &body.face.triangles {
                        take(t.map(|i| self.place.point([body.face.points[i as usize][0], body.face.points[i as usize][1], z])));
                    }
                }
                for t in &body.walls.triangles {
                    take(t.map(|i| self.place.point(body.walls.points[i as usize])));
                }
                return out;
            }
            Own::Part { parts, footprint, shelf } => (parts, footprint, shelf),
        };
        for p in bodies(parts, footprint) {
            let place = self.place.after(&p.place);
            if let Some(solid) = p.source.as_ref().and_then(|s| shelf.get(s)).flatten() {
                for piece in &solid.pieces {
                    for t in &piece.triangles {
                        take(t.map(|i| place.point(piece.points[i as usize])));
                    }
                }
                continue;
            }
            // Only a box is known of it.
            let place = self.place.after(&p.room.place);
            let corner = |i: usize| place.point(std::array::from_fn(|k| if i >> k & 1 == 0 { p.room.min[k] } else { p.room.max[k] }));
            for [a, b, c, d] in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
                take([a, b, c].map(corner));
                take([a, c, d].map(corner));
            }
        }
        out
    }

    /// Whether a point is in a hole of the board, where nothing is in the way.
    fn is_hole(&self, p: V) -> bool {
        let Own::Board(space) = self.own else { return false };
        let Some(back) = self.place.back() else { return false };
        let [x, y, _] = back.point(p);
        space.body.holes.iter().any(|h| {
            let (dx, dy) = (x - h.middle[0], y - h.middle[1]);
            let arm = (f32::hypot(h.along[0], h.along[1]) - h.radius).max(0.0);
            let long = f32::hypot(h.along[0], h.along[1]).max(1e-6);
            let along = (dx * h.along[0] + dy * h.along[1]) / long;
            let near = along.clamp(-arm, arm);
            let (nx, ny) = (h.along[0] / long * near, h.along[1] / long * near);
            f32::hypot(dx - nx, dy - ny) <= h.radius + 0.05
        })
    }
}

/// A point that an edge of one triangle and the other triangle share.
fn meets(a: &Triangle, b: &Triangle) -> Option<V> {
    let through = |edges: &Triangle, face: &Triangle| {
        let (u, v) = (sub(face[1], face[0]), sub(face[2], face[0]));
        let n = cross(u, v);
        (0..3).find_map(|i| {
            let (p, q) = (edges[i], edges[(i + 1) % 3]);
            let (from, to) = (dot(n, sub(p, face[0])), dot(n, sub(q, face[0])));
            if from * to >= 0.0 {
                return None;
            }
            let k = from / (from - to);
            let at: V = std::array::from_fn(|c| p[c] + k * (q[c] - p[c]));
            let w = sub(at, face[0]);
            let (uu, uv, vv, wu, wv) = (dot(u, u), dot(u, v), dot(v, v), dot(w, u), dot(w, v));
            let size = uv * uv - uu * vv;
            let (s, t) = ((uv * wv - vv * wu) / size, (uv * wu - uu * wv) / size);
            (s >= 0.0 && t >= 0.0 && s + t <= 1.0).then_some(at)
        })
    };
    through(a, b).or_else(|| through(b, a))
}

/// How deep two things are in each other, or `None` if they are not.
pub fn clash(a: &Thing, b: &Thing) -> Option<f32> {
    let room = shared(a.room, b.room);
    if depth(a.room, b.room) < LITTLE {
        return None;
    }
    let (mut first, mut second) = (a.within(room), b.within(room));
    // One of them a little smaller, so that what only touches doesn't count.
    let small = |thing: &Thing, all: &mut Vec<(Room, Triangle)>| {
        let [min, max] = thing.room;
        for (around, t) in all.iter_mut() {
            for p in t.iter_mut() {
                for k in 0..3 {
                    let (middle, half) = ((min[k] + max[k]) / 2.0, (max[k] - min[k]) / 2.0);
                    p[k] = middle + (p[k] - middle) * ((half - LITTLE) / half.max(1e-6)).max(0.0);
                }
            }
            *around = t.iter().fold(NOWHERE, |r, p| with(r, *p));
        }
    };
    if a.is_board() { small(b, &mut second) } else { small(a, &mut first) }
    first.sort_by(|x, y| x.0[0][0].total_cmp(&y.0[0][0]));
    second.sort_by(|x, y| x.0[0][0].total_cmp(&y.0[0][0]));
    let widest = first.iter().map(|f| f.0[1][0] - f.0[0][0]).fold(0.0, f32::max);
    let mut start = 0;
    for (r, t) in &second {
        while first.get(start).is_some_and(|f| f.0[0][0] + widest < r[0][0]) {
            start += 1;
        }
        for (other, f) in first[start..].iter().take_while(|f| f.0[0][0] <= r[1][0]) {
            if depth(*other, *r) >= 0.0
                && let Some(at) = meets(f, t)
                && !a.is_hole(at)
                && !b.is_hole(at)
            {
                return Some(depth(a.room, b.room));
            }
        }
    }
    None
}

/// Something of a board that is folded.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Which {
    /// One of [`Board::footprints`].
    Part(usize),
    /// One of [`ecad_flex::Flex::stiffeners`].
    Stiffener(usize),
    /// One of [`ecad_flex::Flex::bends`], where the film is round.
    Bend(usize),
    /// One of [`ecad_flex::Fold::pieces`].
    Board(usize),
}

/// Two things that are in the same place once the board is folded.
#[derive(Clone, PartialEq, Debug)]
pub struct Touch {
    pub what: [Which; 2],
    /// In millimetres, along the shortest way out.
    pub deep: f32,
    /// How far the board is folded when they are, from 0 to 1.
    pub far: f64,
    /// Those of [`ecad_flex::Flex::bends`] that are between them.
    pub bends: Vec<usize>,
    /// Nothing says how tall one of the parts is.
    pub is_guess: bool,
    /// Where the first of them is on the flat board.
    pub at: Pt,
}

impl Touch {
    pub fn title(&self, board: &Board, folded: &Folded) -> String {
        let name = |w: Which| match w {
            Which::Part(i) => board.footprints[i].reference().to_owned(),
            Which::Stiffener(i) => folded.flex.stiffeners[i].name(),
            Which::Bend(i) => folded.flex.bends[i].name(),
            Which::Board(_) => "the board".to_owned(),
        };
        let [a, b] = self.what.map(name);
        let when = if self.far < 1.0 { format!("on the way, {:.0} % folded", self.far * 100.0) } else { "when folded".to_owned() };
        match self.what {
            [Which::Board(_), Which::Board(_)] => format!("The board is in its own way {when}, {:.1} mm deep", self.deep),
            _ => format!("{a} and {b} are in the same place {when}, {:.1} mm deep", self.deep),
        }
    }

    pub fn help(&self, folded: &Folded) -> String {
        let bends: Vec<String> = self.bends.iter().map(|&b| folded.flex.bends[b].name()).collect();
        let wider = match &bends[..] {
            [] => String::new(),
            [one] => format!(", or give {one} a larger radius"),
            more => format!(", or give one of {} a larger radius", more.join(", ")),
        };
        let first = match self.what[0] {
            Which::Part(_) => "Move the part, or take a lower one",
            _ => "Change the shape of the board",
        };
        let guess = if self.is_guess { ". Its height is an estimate: the field Height on the part makes it sure" } else { "" };
        format!("{first}{wider}{guess}")
    }
}

/// The strips on the way from one of [`Folded::plates`] or parts to another, as the bends that they belong to.
fn between(folded: &Folded, a: Home, b: Home) -> Vec<usize> {
    let mut out: Vec<usize> = folded.fold.between(a, b).into_iter().map(|s| folded.fold.strips[s].bend).collect();
    out.sort();
    out.dedup();
    out
}

/// What is in the way when a board is folded. `parts` are those of the flat board. Bends that move while they are
/// used are looked at on their way, too.
pub fn touching(board: &Board, flat: &[Part], shelf: &Shelf, folded: &Folded) -> Vec<Touch> {
    let mut out: Vec<Touch> = Vec::new();
    let moves = folded.flex.bends.iter().any(|b| b.way.moves);
    for far in [1.0, 0.75, 0.5, 0.25] {
        if far < 1.0 && !moves {
            break;
        }
        let how = |b: usize| if folded.flex.bends[b].way.moves { far } else { 1.0 };
        for t in at_once(board, flat, shelf, folded, &how, far) {
            if !out.iter().any(|o| o.what == t.what) {
                out.push(t);
            }
        }
    }
    out.sort_by(|a, b| b.deep.total_cmp(&a.deep));
    out
}

fn at_once(board: &Board, flat: &[Part], shelf: &Shelf, folded: &Folded, how: How, far: f64) -> Vec<Touch> {
    let seats = folded.seats(how);
    let mut all: Vec<(Which, Home, Thing)> = Vec::new();
    let mut last = None;
    for p in flat.iter().filter(|p| !p.is_left_out) {
        let f = p.footprint as usize;
        if last.replace(f) == Some(f) {
            continue;
        }
        // One that sits on a bend is a mistake of its own.
        if let (Some(home @ Home::Piece(_)), place) = seats(f)
            && let Some(thing) = Thing::part(flat, f, shelf, place)
        {
            all.push((Which::Part(f), home, thing));
        }
    }
    let stands = folded.stand(how);
    for (p, stand) in folded.plates.iter().zip(&stands) {
        let which = match (p.stiffener, p.home()) {
            (Some(i), _) => Which::Stiffener(i),
            (None, Home::Piece(i)) => Which::Board(i),
            (None, Home::Strip(i, _)) => Which::Bend(folded.fold.strips[i].bend),
        };
        all.push((which, p.home(), Thing::board(&p.space, stand.place)));
    }
    // What hangs together by itself.
    let is_one = |a: &(Which, Home, Thing), b: &(Which, Home, Thing)| match (a.1, b.1) {
        (Home::Piece(x), Home::Piece(y)) => x == y,
        (Home::Strip(x, _), Home::Strip(y, _)) => x == y,
        (Home::Strip(s, _), Home::Piece(p)) | (Home::Piece(p), Home::Strip(s, _)) => {
            // A part may well reach over the bend beside it and get in its way.
            !matches!((a.0, b.0), (Which::Part(_), _) | (_, Which::Part(_))) && folded.fold.strips[s].sides.iter().any(|side| side.contains(&p))
        }
    };
    let mut out: Vec<Touch> = Vec::new();
    for (i, a) in all.iter().enumerate() {
        for b in &all[i + 1..] {
            if depth(a.2.room, b.2.room) < 0.0 || is_one(a, b) {
                continue;
            }
            // As seen from the second one, whose box is then as small as it is itself.
            let Some(back) = b.2.place.back() else { continue };
            let (Some(x), Some(y)) = (a.2.seen(&back), b.2.seen(&back)) else { continue };
            let Some(deep) = clash(&x, &y) else { continue };
            let mut what = [a.0, b.0];
            what.sort();
            if let Some(known) = out.iter_mut().find(|t| t.what == what) {
                known.deep = known.deep.max(deep);
                continue;
            }
            let guess = |w: Which| match w {
                Which::Part(f) => bodies(flat, f).any(|p| p.is_guess || p.source.is_none()),
                _ => false,
            };
            let at = match what[0] {
                Which::Part(f) => board.footprints[f].transform.translate,
                Which::Stiffener(n) => middle(&folded.flex.stiffeners[n].area),
                Which::Bend(n) => middle(&ecad_poly::PolySet::from(folded.flex.bends[n].line.to_vec())),
                Which::Board(n) => middle(&folded.fold.pieces[n].area),
            };
            out.push(Touch { what, deep, far, bends: between(folded, a.1, b.1), is_guess: guess(a.0) || guess(b.0), at });
        }
    }
    out
}

fn middle(area: &ecad_poly::PolySet) -> Pt {
    let r = ecad_geom::Rect::of(area.rings().flatten().copied());
    (r.min.vec() + r.max.vec()).scaled(0.5).round()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Finder;
    use ecad_flex::Way;
    use ecad_geom::pt;

    /// 60 × 10 mm of film with a part of this height 10 mm to each side of a bend in the middle.
    fn touches(high: &str, angle: f64, moves: bool) -> (Board, Vec<Touch>, Vec<String>) {
        let part = |name: &str, x: i32| {
            format!(
                "(footprint \"a:b\" (layer \"F.Cu\") (at {x} 5) (property \"Reference\" \"{name}\" (at 0 0) (layer \"F.Fab\")) \
                 (property \"Height\" \"{high}\" (at 0 0) (layer \"F.Fab\")) \
                 (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.1) (type solid)) (layer \"F.Fab\")) \
                 (pad \"1\" smd rect (at -1.5 0) (size 1 1) (layers \"F.Cu\")) (pad \"2\" smd rect (at 1.5 0) (size 1 1) (layers \"F.Cu\")))"
            )
        };
        let text = format!(
            "(kicad_pcb (version 20241229) (general (thickness 0.2)) (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) \
             (25 \"Edge.Cuts\" user)) (setup (stackup (layer \"F.Cu\" (type \"copper\") (thickness 0.018)) (layer \"dielectric 1\" \
             (type \"core\") (thickness 0.164) (material \"Polyimide\")) (layer \"B.Cu\" (type \"copper\") (thickness 0.018)))) \
             (net 0 \"\") {} {} \
             (gr_rect (start 0 0) (end 60 10) (stroke (width 0.1) (type solid)) (fill no) (layer \"Edge.Cuts\")))",
            part("U1", 20),
            part("U2", 40)
        );
        let mut board = Board::parse(text).unwrap();
        let line = [pt(30_000_000, 0), pt(30_000_000, 10_000_000)];
        let plan = ecad_flex::add_bend(&board, line, Way { angle, radius: Some(2_000_000), moves }).unwrap();
        board.edit(plan.label, |e| plan.apply(e)).unwrap();
        let space = Space::new(&board, &mut Finder::default());
        let folded = Folded::new(&board, &space).unwrap();
        let mut shelf = Shelf::new(None, ecad_compute::Compute::new(Default::default()), || {});
        shelf.fetch(&board, &space);
        shelf.finish();
        let all = touching(&board, &space.parts, &shelf, &folded);
        let says = all.iter().map(|t| t.title(&board, &folded)).collect();
        (board, all, says)
    }

    #[test]
    fn parts_that_face_each_other_need_room() {
        // The bend leaves 4 mm between the two halves.
        let (board, all, says) = touches("3 mm", 180.0, false);
        assert_eq!(all.len(), 1, "{says:?}");
        assert_eq!((all[0].what, all[0].bends.clone(), all[0].is_guess), ([Which::Part(0), Which::Part(1)], vec![0], false));
        assert!((all[0].deep - 2.0).abs() < 0.1, "{}", all[0].deep);
        assert_eq!(all[0].at, board.footprints[0].transform.translate);
        assert!(says[0].starts_with("U1 and U2 are in the same place when folded, "), "{says:?}");
        assert_eq!(touches("1.8 mm", 180.0, false).2, [""; 0]);
        // Away from each other, or not as far.
        assert_eq!(touches("3 mm", -180.0, false).2, [""; 0]);
        assert_eq!(touches("3 mm", 90.0, false).2, [""; 0]);
        // One that is higher than the room reaches the other half, too.
        let (_, all, says) = touches("5 mm", 180.0, false);
        assert_eq!(all.len(), 3, "{says:?}");
        assert!(says.iter().any(|s| s.starts_with("U1 and the board are")), "{says:?}");
    }

    #[test]
    fn what_moves_is_looked_at_on_its_way() {
        // Folded by 90° they are apart, and by 45° as well.
        assert_eq!(touches("3 mm", 90.0, true).2, [""; 0]);
        let (_, all, _) = touches("3 mm", 180.0, true);
        assert_eq!((all.len(), all[0].far), (1, 1.0));
    }
}
