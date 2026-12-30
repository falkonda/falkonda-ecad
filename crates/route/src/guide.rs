//! A rough way that a person has drawn. Searches keep near it, as going elsewhere costs more the
//! further it is away. It says where the tracks go, not how: corners, distances and what is in the
//! way are the search's own business.

use crate::seg::{Line as _, distance, seg};
use ecad_geom::{Nm, Pt, pt};
use std::collections::HashSet;

/// Going far away from the line costs so many times as much as going along it, at most.
const MOST: u32 = 10;
/// From one leg of the line to another one it is only allowed to jump where that saves less than
/// so many times the distance to both. So the way around a chip is not cut short through it.
const JUMP: i64 = 7;
/// So many times that distance, a way may be off the line at first.
const FARTHEST: Nm = 6;
/// Squares of the grid with so many steps are looked up at once.
const TILE: i32 = 8;

#[derive(Clone, PartialEq, Debug)]
pub struct Guide {
    points: Vec<Pt>,
    /// Up to this distance it does not matter where a track is.
    near: Nm,
    /// Up to this distance from its ends it does not matter either. That is where the pads are.
    ends: Nm,
}

/// A grid as the searches have it: where it starts, its step, and how many of them there are across
/// and down.
#[derive(Clone, Copy)]
pub(crate) struct Squares {
    pub origin: Pt,
    pub step: Nm,
    pub across: i32,
    pub down: i32,
}

impl Guide {
    /// None if there is no line, only a dot.
    pub fn new(points: &[Pt], near: Nm) -> Option<Guide> {
        let near = near.max(1000);
        let points = without_loops(&simplified(points, near / 3));
        (points.len() > 1).then_some(Guide { points, near, ends: 0 })
    }

    /// For things to connect that are up to this far from its ends.
    pub fn with_ends(self, ends: Nm) -> Guide {
        Guide { ends, ..self }
    }

    pub fn points(&self) -> &[Pt] {
        &self.points
    }

    pub fn length(&self) -> i64 {
        self.points.windows(2).map(|w| i64::from(distance(w[0], w[1]))).sum()
    }

    /// The same for something wider.
    pub fn for_width(&self, width: Nm) -> Guide {
        Guide { near: self.near.max(width / 2), ..self.clone() }
    }

    /// How much more each place of a grid costs for each step. The largest number closes it. In the
    /// first ones the places are closed where the way would jump from one leg to another, and those
    /// far away.
    pub(crate) fn extra(&self, grid: Squares) -> [Vec<u32>; 2] {
        let mut before = Vec::with_capacity(self.points.len());
        let mut long = 0i64;
        for w in self.points.windows(2) {
            before.push(long);
            long += i64::from(distance(w[0], w[1]));
        }
        let size = (grid.across * grid.down) as usize;
        let (mut far, mut along) = (vec![0i64; size], vec![0i64; size]);
        let place = |x: i32, y: i32| grid.origin + pt(x * grid.step, y * grid.step);
        for top in (0..grid.down).step_by(TILE as usize) {
            for left in (0..grid.across).step_by(TILE as usize) {
                let middle = place(left + TILE / 2, top + TILE / 2);
                // Only these sides can be the nearest one for a place in here.
                let sides = self.points.windows(2).map(|w| seg(w[0], w[1]));
                let sides: Vec<(i64, usize)> =
                    sides.enumerate().map(|(i, s)| (s.distance_to(middle).into(), i)).collect();
                let least = sides.iter().map(|s| s.0).min().unwrap_or(0);
                let reach = least + i64::from(grid.step) * i64::from(TILE) * 3 / 2;
                for y in top..(top + TILE).min(grid.down) {
                    for x in left..(left + TILE).min(grid.across) {
                        let p = place(x, y);
                        let near = sides.iter().filter(|s| s.0 <= reach).map(|&(_, i)| {
                            let side = seg(self.points[i], self.points[i + 1]);
                            let on = side.nearest(p);
                            (i64::from(distance(on, p)), before[i] + i64::from(distance(side.a, on)))
                        });
                        let cell = (y * grid.across + x) as usize;
                        (far[cell], along[cell]) = near.min().unwrap_or_default();
                    }
                }
            }
        }
        let near = i64::from(self.near);
        let price = |far: i64| {
            let off = (far - near).max(0);
            (off * i64::from(grid.step) / near).min(i64::from(grid.step) * i64::from(MOST)) as u32
        };
        let all: Vec<u32> = far.iter().map(|&f| price(f)).collect();
        let mut strict = all.clone();
        let tips = [self.points[0], self.points[self.points.len() - 1]];
        for (cell, cost) in strict.iter_mut().enumerate().filter(|(c, _)| far[*c] > near * i64::from(FARTHEST)) {
            let p = place(cell as i32 % grid.across, cell as i32 / grid.across);
            if tips.iter().all(|&t| distance(t, p) > self.ends) {
                *cost = u32::MAX;
            }
        }
        let least = 4 * i64::from(grid.step);
        for y in 0..grid.down {
            for x in 0..grid.across {
                let cell = (y * grid.across + x) as usize;
                let sides = [(1, 0), (0, 1), (1, 1), (-1, 1)];
                let next = sides.into_iter().map(|(dx, dy)| (x + dx, y + dy));
                let next = next.filter(|&(x, y)| (0..grid.across).contains(&x) && y < grid.down);
                for next in next.map(|(x, y)| (y * grid.across + x) as usize) {
                    if (along[cell] - along[next]).abs() > JUMP * far[cell].max(least) {
                        (strict[cell], strict[next]) = (u32::MAX, u32::MAX);
                    }
                }
            }
        }
        [strict, all]
    }

    /// The part of it up to a length, and the rest.
    pub fn cut(&self, at: i64) -> [Option<Guide>; 2] {
        let (mut first, mut rest) = (vec![self.points[0]], Vec::new());
        let mut left = at;
        for w in self.points.windows(2) {
            let long = i64::from(distance(w[0], w[1]));
            if !rest.is_empty() {
                rest.push(w[1]);
            } else if long < left {
                left -= long;
                first.push(w[1]);
            } else {
                let part = (w[1] - w[0]).vec().scaled(left as f64 / (long as f64).max(1.0));
                let p = w[0] + part.round();
                first.push(p);
                rest.extend([p, w[1]]);
            }
        }
        [first, rest].map(|mut points| {
            points.dedup();
            (points.len() > 1).then_some(Guide { points, ..self.clone() })
        })
    }
}

/// Leaves out points that are no further than this from a straight line between others.
fn simplified(points: &[Pt], off: Nm) -> Vec<Pt> {
    let [first, .., last] = points else { return points.to_vec() };
    let mut keeps = HashSet::from([0, points.len() - 1]);
    let mut open = vec![(0, points.len() - 1)];
    // A line that ends where it starts has no direction, but this still finds its furthest point.
    debug_assert!(points.first() == Some(first) && points.last() == Some(last));
    while let Some((a, b)) = open.pop() {
        let side = seg(points[a], points[b]);
        let far = (a + 1..b).map(|i| (side.distance_to(points[i]), i)).max();
        if let Some((_, i)) = far.filter(|f| f.0 > off) {
            keeps.insert(i);
            open.extend([(a, i), (i, b)]);
        }
    }
    let kept = points.iter().enumerate().filter(|(i, _)| keeps.contains(i));
    let mut out: Vec<Pt> = kept.map(|(_, &p)| p).collect();
    out.dedup();
    out
}

/// A track can't cross itself, so what lies between two passes of the same place is left out.
fn without_loops(points: &[Pt]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::new();
    for &p in points {
        let Some(&last) = out.last() else {
            out.push(p);
            continue;
        };
        let own = seg(last, p);
        let crossing = (0..out.len().saturating_sub(2)).find_map(|i| {
            let p = seg(out[i], out[i + 1]).meet(&own)?;
            Some((i, p))
        });
        if let Some((i, at)) = crossing {
            out.truncate(i + 1);
            out.push(at);
        }
        out.push(p);
    }
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const MM: Nm = 1_000_000;

    fn line(points: &[(Nm, Nm)]) -> Vec<Pt> {
        points.iter().map(|&(x, y)| pt(x * MM, y * MM)).collect()
    }

    #[test]
    fn a_shaky_line_gets_few_corners() {
        let shaky = |x: Nm| pt(x * MM / 10, if x % 2 == 0 { 0 } else { MM / 20 });
        let mut points: Vec<Pt> = (0..100).map(shaky).collect();
        points.extend((0..100).map(|y| pt(10 * MM, y * MM / 10)));
        let guide = Guide::new(&points, MM / 2).unwrap();
        assert!(guide.points().len() <= 4, "{:?}", guide.points());
    }

    #[test]
    fn a_loop_is_left_out() {
        let guide = Guide::new(&line(&[(0, 0), (10, 0), (10, 5), (5, 5), (5, -5)]), MM / 2).unwrap();
        assert_eq!(guide.points(), line(&[(0, 0), (5, 0), (5, -5)]));
    }

    #[test]
    fn far_away_is_dear_and_between_two_legs_is_closed() {
        let guide = Guide::new(&line(&[(0, 0), (20, 0), (20, 4), (0, 4)]), MM / 2).unwrap();
        let grid = Squares { origin: pt(0, -10 * MM), step: MM / 10, across: 300, down: 300 };
        let at = |all: &[u32], x: Nm, y: Nm| all[((y + 100) * 300 + x) as usize];
        let [all, loose] = guide.extra(grid);
        assert_eq!(at(&all, 50, 3), 0);
        assert!(at(&all, 50, -20) > at(&all, 50, -10));
        // Halfway between the legs, 15 mm before the turn.
        assert!((18..=22).any(|y| at(&all, 50, y) == u32::MAX));
        assert!((18..=22).all(|y| at(&all, 195, y) != u32::MAX));
        assert!((18..=22).all(|y| at(&loose, 50, y) != u32::MAX));
    }

    #[test]
    fn it_is_cut_at_a_length() {
        let guide = Guide::new(&line(&[(0, 0), (10, 0), (10, 10)]), MM / 2).unwrap();
        let [first, rest] = guide.cut(12 * i64::from(MM));
        assert_eq!(first.unwrap().points(), line(&[(0, 0), (10, 0), (10, 2)]));
        assert_eq!(rest.unwrap().points(), line(&[(10, 2), (10, 10)]));
    }
}
