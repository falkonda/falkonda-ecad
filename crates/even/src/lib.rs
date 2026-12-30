//! Lines things up and spreads them evenly. What comes out never lies on top of each other, if it did not before.

mod board;

pub use board::{Done, Move, bumps, move_all, place_of};

use ecad_geom::{Nm, Pt, Rect, pt};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Left,
    /// One below the other, with their middles on an upright line.
    Middle,
    Right,
    Top,
    /// Beside each other, with their middles on a level line.
    Centre,
    Bottom,
    /// The same gap between each and the next, from left to right.
    Across,
    /// The same from top to bottom.
    Down,
}

impl Way {
    pub const ALL: [Way; 8] =
        [Way::Left, Way::Middle, Way::Right, Way::Top, Way::Centre, Way::Bottom, Way::Across, Way::Down];

    /// The word for it in a command.
    pub fn word(self) -> &'static str {
        match self {
            Way::Left => "left",
            Way::Middle => "column",
            Way::Right => "right",
            Way::Top => "top",
            Way::Centre => "row",
            Way::Bottom => "bottom",
            Way::Across => "across",
            Way::Down => "down",
        }
    }

    pub fn parse(word: &str) -> Option<Way> {
        Way::ALL.into_iter().find(|w| w.word() == word)
    }

    pub fn is_spread(self) -> bool {
        matches!(self, Way::Across | Way::Down)
    }

    /// How many things it takes to do something.
    pub fn least(self) -> usize {
        if self.is_spread() { 3 } else { 2 }
    }

    /// Whether things move to the left and right.
    fn is_sideways(self) -> bool {
        matches!(self, Way::Left | Way::Middle | Way::Right | Way::Across)
    }
}

/// Something that has a place.
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    /// What the eye lines up: pads and body.
    pub face: Rect,
    /// What nothing else may lie in.
    pub room: Rect,
    /// On the front and on the back. Things on different sides are never in each other's way.
    pub sides: [bool; 2],
    /// Stays where it is, and the others go by it.
    pub is_fixed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    TooFew,
    /// Things that stay leave no room for the others.
    NoRoom,
    AllFixed,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Refusal::TooFew => "there are too few things",
            Refusal::NoRoom => "locked parts leave no room for the others",
            Refusal::AllFixed => "all of them are locked",
        })
    }
}

impl std::error::Error for Refusal {}

/// Less than this is no difference.
const SAME: i64 = 1_000;
/// On a board, places are rounded to this.
pub const FINE: Nm = 1_000;

/// The two ends of a box along a direction.
fn span(r: &Rect, sideways: bool) -> (i64, i64) {
    let (a, b) = if sideways { (r.min.x, r.max.x) } else { (r.min.y, r.max.y) };
    (i64::from(a), i64::from(b))
}

/// In which order they go, so that each place is free when its thing comes.
pub fn order(things: &[Thing], by: &[Pt]) -> Vec<usize> {
    let mut left: Vec<usize> = (0..things.len()).filter(|&i| by[i] != pt(0, 0)).collect();
    let mut out = Vec::new();
    while !left.is_empty() {
        let is_free = |i: usize| {
            let room = Rect { min: things[i].room.min + by[i], max: things[i].room.max + by[i] };
            let there = Thing { room, ..things[i] };
            left.iter().all(|&j| j == i || !lies_on(&there, &things[j]))
        };
        let next = left.iter().position(|&i| is_free(i)).unwrap_or(0);
        out.push(left.remove(next));
    }
    out
}

/// Whether one takes room of the other.
pub(crate) fn lies_on(a: &Thing, b: &Thing) -> bool {
    let deep = |sideways: bool| {
        let (a, b) = (span(&a.room, sideways), span(&b.room, sideways));
        a.1.min(b.1) - a.0.max(b.0) > 10 * SAME
    };
    share(a, b) && deep(true) && deep(false)
}

fn share(a: &Thing, b: &Thing) -> bool {
    (0..2).any(|s| a.sides[s] && b.sides[s])
}

/// How far each thing has to go. Places it leads to are `grid` apart from where things are now.
pub fn offsets(things: &[Thing], way: Way, grid: Nm) -> Result<Vec<Pt>, Refusal> {
    if things.len() < way.least() {
        return Err(Refusal::TooFew);
    }
    if things.iter().all(|t| t.is_fixed) {
        return Err(Refusal::AllFixed);
    }
    let sideways = way.is_sideways();
    let grid = i64::from(grid.max(1));
    let snap = |v: i64| (v as f64 / grid as f64).round() as i64 * grid;
    let mut along = vec![0i64; things.len()];
    let mut other = vec![0i64; things.len()];
    if way.is_spread() {
        along = spread(things, sideways)?;
    } else {
        let mark = |t: &Thing| {
            let (a, b) = span(&t.face, sideways);
            match way {
                Way::Left | Way::Top => a,
                Way::Right | Way::Bottom => b,
                _ => (a + b) / 2,
            }
        };
        let line = line(things, way, mark);
        for (by, t) in along.iter_mut().zip(things) {
            *by = line - mark(t);
        }
        other = apart(things, &along, sideways)?;
    }
    let out = things.iter().zip(along.into_iter().zip(other)).map(|(t, (a, o))| {
        let (a, o) = if t.is_fixed { (0, 0) } else { (snap(a) as Nm, snap(o) as Nm) };
        if sideways { pt(a, o) } else { pt(o, a) }
    });
    Ok(out.collect())
}

/// Where the line is that all go to.
fn line(things: &[Thing], way: Way, mark: impl Fn(&Thing) -> i64) -> i64 {
    let has_fixed = things.iter().any(|t| t.is_fixed);
    let marks: Vec<i64> = things.iter().filter(|t| t.is_fixed || !has_fixed).map(mark).collect();
    let (low, high) = marks.iter().fold((i64::MAX, i64::MIN), |(a, b), &m| (a.min(m), b.max(m)));
    match way {
        Way::Left | Way::Top => low,
        Way::Right | Way::Bottom => high,
        _ => {
            // Where most are already. If that is nowhere, the middle.
            let count = |m: i64| marks.iter().filter(|&&n| (n - m).abs() <= SAME).count();
            let middle = marks.iter().sum::<i64>() / marks.len() as i64;
            let best = marks.iter().copied().max_by_key(|&m| (count(m), -(m - middle).abs()));
            best.filter(|&m| count(m) > 1).unwrap_or(middle)
        }
    }
}

/// How far things go the other way, so that those on one line do not lie on top of each other.
fn apart(things: &[Thing], along: &[i64], sideways: bool) -> Result<Vec<i64>, Refusal> {
    let mut order: Vec<usize> = (0..things.len()).collect();
    let middle = |i: usize| {
        let (a, b) = span(&things[i].face, !sideways);
        let (c, d) = span(&things[i].face, sideways);
        (a + b, c + d)
    };
    order.sort_by_key(|&i| middle(i));
    let meets = |i: usize, j: usize, by: &[i64]| {
        let at = |i: usize, sideways: bool, by: i64| {
            let (a, b) = span(&things[i].room, sideways);
            (a + by, b + by)
        };
        let over = |a: (i64, i64), b: (i64, i64)| a.1.min(b.1) - a.0.max(b.0);
        let now = over(at(i, sideways, along[i]), at(j, sideways, along[j])) > SAME
            && over(at(i, !sideways, by[i]), at(j, !sideways, by[j])) > SAME;
        let before = over(at(i, sideways, 0), at(j, sideways, 0)) > SAME
            && over(at(i, !sideways, 0), at(j, !sideways, 0)) > SAME;
        now && !before && share(&things[i], &things[j])
    };
    let mut by = vec![0i64; things.len()];
    let has_fixed = things.iter().any(|t| t.is_fixed);
    // Each goes on behind those before it.
    for k in 1..order.len() {
        let i = order[k];
        for _ in 0..k {
            let Some(&j) = order[..k].iter().find(|&&j| meets(i, j, &by)) else { break };
            let after = span(&things[j].room, !sideways).1 + by[j];
            by[i] = after - span(&things[i].room, !sideways).0;
        }
    }
    if has_fixed {
        let is_pushed = (0..things.len()).any(|i| things[i].is_fixed && by[i] != 0);
        return if is_pushed { Err(Refusal::NoRoom) } else { Ok(by) };
    }
    // The whole stays around where it was.
    if by.iter().any(|b| *b != 0) {
        let whole = |by: &[i64]| {
            let ends = (0..things.len()).map(|i| {
                let (a, b) = span(&things[i].room, !sideways);
                (a + by[i], b + by[i])
            });
            let (a, b) = ends.fold((i64::MAX, i64::MIN), |(a, b), (c, d)| (a.min(c), b.max(d)));
            (a + b) / 2
        };
        let back = whole(&vec![0; things.len()]) - whole(&by);
        by.iter_mut().for_each(|b| *b += back);
    }
    Ok(by)
}

/// The same gap between each and the next. The first and the last stay, if there is room between them.
fn spread(things: &[Thing], sideways: bool) -> Result<Vec<i64>, Refusal> {
    let mut order: Vec<usize> = (0..things.len()).collect();
    let face = |i: usize| span(&things[i].face, sideways);
    let room = |i: usize| span(&things[i].room, sideways);
    order.sort_by_key(|&i| (face(i).0 + face(i).1, i));
    let (first, last) = (0, order.len() - 1);
    let stops: Vec<usize> =
        (0..order.len()).filter(|&k| k == first || k == last || things[order[k]].is_fixed).collect();
    // The least gap between the faces of two neighbours. None if they pass each other.
    let least = |a: usize, b: usize| {
        let (c, d) = (span(&things[a].room, !sideways), span(&things[b].room, !sideways));
        let in_way = c.1.min(d.1) - c.0.max(d.0) > SAME && share(&things[a], &things[b]);
        in_way.then(|| (room(a).1 - face(a).1) + (face(b).0 - room(b).0))
    };
    let mut by = vec![0i64; things.len()];
    for ends in stops.windows(2) {
        let these = &order[ends[0]..=ends[1]];
        if these.len() < 3 {
            continue;
        }
        let (a, b) = (these[0], these[these.len() - 1]);
        let between: i64 = these[1..these.len() - 1].iter().map(|&i| face(i).1 - face(i).0).sum();
        let gap = (face(b).0 - face(a).1 - between) as f64 / (these.len() - 1) as f64;
        let least = these.windows(2).filter_map(|w| least(w[0], w[1])).max();
        if gap >= least.unwrap_or(0) as f64 {
            let mut at = face(a).1 as f64;
            for &i in &these[1..these.len() - 1] {
                by[i] = (at + gap).round() as i64 - face(i).0;
                at += gap + (face(i).1 - face(i).0) as f64;
            }
        } else if least.is_none() {
            // They are not in one row, so only their middles count.
            let middle = |i: usize| (face(i).0 + face(i).1) as f64 / 2.0;
            let step = (middle(b) - middle(a)) / (these.len() - 1) as f64;
            for (k, &i) in these.iter().enumerate() {
                by[i] = (middle(a) + step * k as f64 - middle(i)).round() as i64;
            }
        } else if things.iter().any(|t| t.is_fixed) {
            return Err(Refusal::NoRoom);
        } else {
            // Side by side, around where they were.
            let gap = least.unwrap_or(0);
            let widths: i64 = these.iter().map(|&i| face(i).1 - face(i).0).sum();
            let whole = widths + gap * (these.len() - 1) as i64;
            let mut at = (face(a).0 + face(b).1 - whole) / 2;
            for &i in these {
                by[i] = at - face(i).0;
                at += face(i).1 - face(i).0 + gap;
            }
        }
    }
    Ok(by)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MM: Nm = 1_000_000;

    /// Middle, width and height in millimetres, with a little room around it.
    fn thing(x: i32, y: i32, w: i32, h: i32) -> Thing {
        let face = Rect { min: pt(x * MM - w * MM / 2, y * MM - h * MM / 2), max: pt(x * MM + w * MM / 2, y * MM + h * MM / 2) };
        Thing { face, room: face.grown(MM / 4), sides: [true, false], is_fixed: false }
    }

    fn moved(things: &[Thing], way: Way) -> Vec<Rect> {
        let by = offsets(things, way, 1).unwrap();
        let go = |r: Rect, by: Pt| Rect { min: r.min + by, max: r.max + by };
        things.iter().zip(by).map(|(t, by)| go(t.face, by)).collect()
    }

    #[test]
    fn edges_come_to_one_line() {
        let all = [thing(0, 0, 2, 2), thing(5, 10, 4, 2), thing(9, 20, 2, 2)];
        assert!(moved(&all, Way::Left).iter().all(|r| r.min.x == -MM));
        assert!(moved(&all, Way::Right).iter().all(|r| r.max.x == 10 * MM));
        let middles: Vec<_> = moved(&all, Way::Middle).iter().map(|r| r.min.x + r.max.x).collect();
        assert!(middles.iter().all(|m| *m == middles[0]));
        assert!(moved(&all, Way::Left).iter().zip(&all).all(|(r, t)| r.min.y == t.face.min.y));
    }

    #[test]
    fn the_middle_is_where_most_are_already() {
        let all = [thing(3, 0, 2, 2), thing(3, 10, 2, 2), thing(9, 20, 2, 2)];
        assert!(moved(&all, Way::Middle).iter().all(|r| r.min.x == 2 * MM));
    }

    #[test]
    fn what_stays_gives_the_line() {
        let mut all = [thing(0, 0, 2, 2), thing(5, 10, 2, 2)];
        all[1].is_fixed = true;
        assert!(moved(&all, Way::Left).iter().all(|r| r.min.x == 4 * MM));
        all[0].is_fixed = true;
        assert_eq!(offsets(&all, Way::Left, 1), Err(Refusal::AllFixed));
    }

    #[test]
    fn a_row_becomes_a_column_and_not_a_pile() {
        let all = [thing(0, 0, 2, 2), thing(5, 0, 2, 2), thing(10, 0, 2, 2)];
        let new = moved(&all, Way::Left);
        assert!(new.iter().all(|r| r.min.x == -MM));
        assert_eq!(new.iter().map(|r| r.min.y).collect::<Vec<_>>(), [-7 * MM / 2, -MM, 3 * MM / 2]);
        // On the other side there is room.
        let mut both = [all[0], all[1]];
        both[1].sides = [false, true];
        assert!(moved(&both, Way::Left).iter().all(|r| r.min.y == -MM));
    }

    #[test]
    fn gaps_are_the_same_and_the_ends_stay() {
        let all = [thing(0, 0, 2, 2), thing(20, 1, 2, 2), thing(5, 0, 6, 2)];
        let new = moved(&all, Way::Across);
        assert_eq!((new[0], new[1]), (all[0].face, all[1].face));
        assert_eq!(new[2].min.x - new[0].max.x, new[1].min.x - new[2].max.x);
    }

    #[test]
    fn without_room_they_go_side_by_side() {
        let all = [thing(0, 0, 4, 2), thing(1, 0, 4, 2), thing(2, 0, 4, 2)];
        let new = moved(&all, Way::Across);
        let gaps: Vec<_> = new.windows(2).map(|w| w[1].min.x - w[0].max.x).collect();
        assert_eq!(gaps, [MM / 2, MM / 2]);
        assert_eq!(new[1], all[1].face);
        let mut fixed = all;
        fixed[0].is_fixed = true;
        assert_eq!(offsets(&fixed, Way::Across, 1), Err(Refusal::NoRoom));
        // Below each other they need none.
        let all = [thing(0, 0, 4, 2), thing(1, 5, 4, 2), thing(4, 10, 4, 2)];
        assert_eq!(moved(&all, Way::Across)[1].min.x, 0);
    }

    #[test]
    fn each_goes_when_its_place_is_free() {
        let all = [thing(0, 0, 2, 2), thing(3, 0, 2, 2), thing(6, 0, 2, 2)];
        assert_eq!(order(&all, &[pt(3 * MM, 0), pt(3 * MM, 0), pt(3 * MM, 0)]), [2, 1, 0]);
        assert_eq!(order(&all, &[pt(3 * MM, 0), pt(0, 9 * MM), pt(0, 0)]), [1, 0]);
    }

    #[test]
    fn a_grid_is_kept() {
        let all = [thing(0, 0, 2, 2), thing(4, 9, 2, 2), thing(9, 20, 2, 2)];
        let by = offsets(&all, Way::Across, 1_270_000).unwrap();
        assert!(by.iter().all(|b| b.x % 1_270_000 == 0));
    }
}
