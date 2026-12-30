//! Areas as rows of small squares, to see quickly where something fits.

use ecad_geom::{Nm, Pt, Rect};
use ecad_poly::{PolySet, Ring};

/// How large a square is.
pub(crate) const CELL: Nm = 250_000;
/// With this much around both, two things that share no square do not touch either.
pub(crate) const GROWTH: Nm = 180_000;

/// Squares that are covered, counted from a corner of their own.
#[derive(Clone, Debug, Default)]
pub(crate) struct Bits {
    pub x: i32,
    pub y: i32,
    pub width: usize,
    pub height: usize,
    /// Words in a row, with one of room so that a row can be read shifted.
    words: usize,
    rows: Vec<u64>,
}

fn square(v: Nm) -> i32 {
    v.div_euclid(CELL)
}

impl Bits {
    pub fn new(bounds: Rect) -> Bits {
        if bounds.is_empty() {
            return Bits::default();
        }
        let (x, y) = (square(bounds.min.x), square(bounds.min.y));
        let (width, height) = ((square(bounds.max.x) - x + 1) as usize, (square(bounds.max.y) - y + 1) as usize);
        let words = width.div_ceil(64) + 1;
        Bits { x, y, width, height, words, rows: vec![0; words * height] }
    }

    fn fill(&mut self, row: usize, from: i64, to: i64) {
        let (from, to) = (from.max(0), to.min(self.width as i64));
        if from >= to {
            return;
        }
        let (from, to) = (from as usize, to as usize);
        let row = &mut self.rows[row * self.words..(row + 1) * self.words];
        for (w, word) in row.iter_mut().enumerate().take(to.div_ceil(64)).skip(from / 64) {
            let low = from.saturating_sub(w * 64);
            let high = (to - w * 64).min(64);
            let ones = if high == 64 { u64::MAX } else { (1 << high) - 1 };
            *word |= ones & (u64::MAX << low);
        }
    }

    /// Covers the squares whose middle lies in an area.
    pub fn add(&mut self, area: &PolySet) {
        for p in &area.polygons {
            self.add_rings(&p.rings().collect::<Vec<_>>());
        }
    }

    pub fn add_rings(&mut self, rings: &[&Ring]) {
        let bounds = Rect::of(rings.iter().flat_map(|r| r.iter().copied()));
        if bounds.is_empty() {
            return;
        }
        let half = i64::from(CELL / 2);
        let first = (square(bounds.min.y) - self.y).max(0);
        let last = (square(bounds.max.y) - self.y).min(self.height as i32 - 1);
        let mut at: Vec<f64> = Vec::new();
        for row in first..=last {
            let y = (i64::from(self.y + row) * i64::from(CELL) + half) as f64;
            at.clear();
            for ring in rings {
                let mut a = ring[ring.len() - 1];
                for &b in ring.iter() {
                    let (ay, by) = (f64::from(a.y), f64::from(b.y));
                    if (ay <= y) != (by <= y) {
                        at.push(f64::from(a.x) + (y - ay) / (by - ay) * f64::from(b.x - a.x));
                    }
                    a = b;
                }
            }
            at.sort_unstable_by(f64::total_cmp);
            // The first square whose middle is not left of this.
            let left = i64::from(self.x);
            let start = |x: f64| ((x - half as f64) / f64::from(CELL)).ceil() as i64 - left;
            for pair in at.chunks_exact(2) {
                self.fill(row as usize, start(pair[0]), start(pair[1]));
            }
        }
    }

    #[cfg(test)]
    pub fn count(&self) -> u32 {
        self.rows.iter().map(|w| w.count_ones()).sum()
    }

    /// What was covered is free now, and the other way round.
    pub fn invert(&mut self) {
        let own = std::mem::take(&mut self.rows);
        self.rows = vec![0; own.len()];
        for row in 0..self.height {
            self.fill(row, 0, self.width as i64);
            for w in 0..self.words {
                self.rows[row * self.words + w] &= !own[row * self.words + w];
            }
        }
    }

    /// For each word of `with`, moved by so many squares, what this has there.
    fn overlap(&self, with: &Bits, dx: i32, dy: i32, mut f: impl FnMut(u64) -> bool) {
        let from = i64::from(with.x) + i64::from(dx) - i64::from(self.x);
        for row in 0..with.height {
            let own = i64::from(with.y) + i64::from(dy) + row as i64 - i64::from(self.y);
            if own < 0 || own >= self.height as i64 {
                continue;
            }
            let own = &self.rows[own as usize * self.words..][..self.words];
            for (w, &word) in with.rows[row * with.words..][..with.words].iter().enumerate().filter(|(_, w)| **w != 0) {
                let bit = from + w as i64 * 64;
                let (at, shift) = (bit.div_euclid(64), bit.rem_euclid(64) as u32);
                let get = |i: i64| usize::try_from(i).ok().and_then(|i| own.get(i)).copied().unwrap_or(0);
                let here = if shift == 0 { get(at) } else { get(at) >> shift | get(at + 1) << (64 - shift) };
                if here & word != 0 && !f(here & word) {
                    return;
                }
            }
        }
    }

    /// Whether the two share a square once `with` is moved.
    pub fn meets(&self, with: &Bits, dx: i32, dy: i32) -> bool {
        let mut is_hit = false;
        self.overlap(with, dx, dy, |_| {
            is_hit = true;
            false
        });
        is_hit
    }

    pub fn shared(&self, with: &Bits, dx: i32, dy: i32) -> u32 {
        let mut sum = 0;
        self.overlap(with, dx, dy, |w| {
            sum += w.count_ones();
            true
        });
        sum
    }

    /// Covers what the other one covers, once that is moved.
    pub fn join(&mut self, with: &Bits, dx: i32, dy: i32) {
        for row in 0..with.height {
            let own = i64::from(with.y) + i64::from(dy) + row as i64 - i64::from(self.y);
            if own < 0 || own >= self.height as i64 {
                continue;
            }
            let from = i64::from(with.x) + i64::from(dx) - i64::from(self.x);
            for w in 0..with.words {
                let mut word = with.rows[row * with.words + w];
                while word != 0 {
                    let low = word.trailing_zeros();
                    let ones = (word >> low).trailing_ones();
                    let start = from + (w * 64) as i64 + i64::from(low);
                    self.fill(own as usize, start, start + i64::from(ones));
                    word = if low + ones >= 64 { 0 } else { word >> (low + ones) << (low + ones) };
                }
            }
        }
    }
}

/// The number of squares in a way along one direction, if it is a whole number of them.
pub(crate) fn squares(by: Pt) -> (i32, i32) {
    (by.x.div_euclid(CELL), by.y.div_euclid(CELL))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_geom::pt;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> PolySet {
        let c = CELL;
        vec![pt(x * c, y * c), pt((x + w) * c, y * c), pt((x + w) * c, (y + h) * c), pt(x * c, (y + h) * c)].into()
    }

    #[test]
    fn covers_and_shifts() {
        let mut floor = Bits::new(Rect { min: pt(-10 * CELL, -10 * CELL), max: pt(300 * CELL, 200 * CELL) });
        floor.add(&rect(100, 50, 30, 20));
        assert_eq!(floor.count(), 600);
        let mut one = Bits::new(Rect { min: pt(-3 * CELL, -2 * CELL), max: pt(80 * CELL, 5 * CELL) });
        one.add(&rect(-3, -2, 70, 4));
        assert_eq!(one.count(), 280);
        assert!(!floor.meets(&one, 100 - 67, 60), "ends just before it");
        assert!(floor.meets(&one, 100 - 66, 60));
        assert_eq!(floor.shared(&one, 100 - 62, 60), 5 * 4);
        assert_eq!(floor.shared(&one, 80, 49), 30 * 1 + 0);
        floor.join(&one, 200, 100);
        assert_eq!(floor.count(), 880);
        floor.invert();
        assert_eq!(floor.count(), 311 * 211 - 880);
    }

    #[test]
    fn holes_stay_free() {
        let mut area = rect(0, 0, 40, 40);
        area.polygons[0].holes.push(rect(10, 10, 5, 5).polygons[0].outline.clone());
        let mut bits = Bits::new(area.bounds());
        bits.add(&area);
        assert_eq!(bits.count(), 1600 - 25);
    }
}
