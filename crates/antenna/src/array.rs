//! Equal antennas side by side, that send in one direction together: how strong and how clean their beam is
//! when it is steered to the side.
//!
//! One antenna in the middle is followed through space, with its neighbours beside it, each ending in 50 ohms.
//! That gives what it sends with them around, and what it puts into them. As all of them are alike, the
//! rest is a sum: each sends the same, from its own place and with its own phase.

use crate::find::Antenna;
use crate::model::{Model, Options, Seen, mm};
use ecad_advice::Advisor;
use ecad_board::Board;
use ecad_fields::Run;
use ecad_sim::Complex;
use std::f64::consts::TAU;

const LIGHT: f64 = 2.997_924_58e11;
/// Fewer than this make no beam worth steering.
const FEWEST: usize = 4;
/// So many neighbours on each side count, in a row and in a grid. Those further away change little.
const BESIDE: [f64; 2] = [2.2, 1.2];

/// Antennas that are alike.
#[derive(Clone, Debug)]
pub struct Array {
    /// By their number in the list that they were looked for in.
    pub members: Vec<usize>,
    /// Where each is fed, in millimetres.
    pub places: Vec<[f64; 2]>,
    /// The one in the middle, by its place in `members`.
    pub middle: usize,
    /// The ways that the beam can be steered: along the board, as steps from one to the next.
    pub ways: Vec<[f64; 2]>,
}

/// An array whose middle antenna was calculated.
pub struct Beams {
    /// By way.
    cuts: Vec<Cut>,
    pub seen: Seen,
    array: Array,
    /// The neighbours in [`Seen::others`], by their place in `members`.
    near: Vec<usize>,
    hertz: f64,
    /// What was left out or is only about right.
    pub remarks: Vec<String>,
}

/// A beam into one direction.
#[derive(Clone, Debug)]
pub struct Beam {
    /// Where it was told to go, from straight up, in degrees.
    pub wanted: f64,
    /// Where it is the strongest.
    pub at: f64,
    /// Against a source that sends the same everywhere, with all that is lost and that comes back.
    pub gain: f64,
    /// Between the two sides where half of the power is left, in degrees.
    pub width: f64,
    /// The strongest other direction: how much of the beam it has, and where it is.
    pub side: Option<(f64, f64)>,
    /// What comes back out of the middle antenna while all of them send, as a part of the wave.
    pub back: f64,
    /// The phase from each antenna to the next one, in degrees.
    pub phase: f64,
    /// The gain by angle.
    pub cut: Vec<(f64, f64)>,
}

fn is_same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.02 * a.abs().max(b.abs())
}

/// Which of some antennas are alike and stand in equal steps.
pub fn arrays(all: &[&Antenna]) -> Vec<Array> {
    let size = |a: &Antenna| {
        let copper = a.patches.iter().flat_map(|p| &p.copper);
        copper.map(|(_, c)| c.area()).sum::<f64>()
    };
    let is_alike = |a: &Antenna, b: &Antenna| {
        a.patches() > 0
            && a.patches() == b.patches()
            && is_same(size(a), size(b))
            && a.feed.layer == b.feed.layer
            && a.feed.along[0] * b.feed.along[0] + a.feed.along[1] * b.feed.along[1] > 0.99
    };
    let mut left: Vec<usize> = (0..all.len()).collect();
    let mut out = Vec::new();
    while let Some(&first) = left.first() {
        let (members, rest): (Vec<usize>, Vec<usize>) = left.iter().partition(|&&i| i == first || is_alike(all[first], all[i]));
        left = rest;
        if members.len() < FEWEST {
            continue;
        }
        let places: Vec<[f64; 2]> = members.iter().map(|&i| all[i].place()).collect();
        let count = places.len() as f64;
        let center = [0, 1].map(|d| places.iter().map(|p| p[d]).sum::<f64>() / count);
        let far = |p: &[f64; 2]| (p[0] - center[0]).hypot(p[1] - center[1]);
        let middle = (0..places.len()).min_by(|&a, &b| far(&places[a]).total_cmp(&far(&places[b]))).unwrap_or(0);
        // The steps to the nearest one, and to the nearest one that is not on the same line.
        let from = places[middle];
        let mut steps: Vec<[f64; 2]> = places.iter().map(|p| [p[0] - from[0], p[1] - from[1]]).collect();
        steps.retain(|s| s[0].hypot(s[1]) > 0.1);
        steps.sort_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])));
        let mut ways: Vec<[f64; 2]> = Vec::new();
        for s in steps {
            let is_new = |w: &[f64; 2]| {
                (w[0] * s[1] - w[1] * s[0]).abs() > 0.3 * w[0].hypot(w[1]) * s[0].hypot(s[1])
            };
            if ways.len() < 2 && ways.iter().all(is_new) {
                // To the right or down, so that a positive angle always means the same.
                let turn = if s[0] + 0.01 * s[1] < 0.0 { -1.0 } else { 1.0 };
                ways.push(s.map(|v| v * turn));
            }
        }
        out.push(Array { members, places, middle, ways });
    }
    out
}

impl Antenna {
    /// The middle of its patches, in millimetres.
    fn place(&self) -> [f64; 2] {
        let boxes = self.patches.iter().flat_map(|p| &p.boxes);
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for b in boxes {
            for (d, (from, to)) in [(b.min.x, b.max.x), (b.min.y, b.max.y)].into_iter().enumerate() {
                low[d] = low[d].min(mm(from));
                high[d] = high[d].max(mm(to));
            }
        }
        [0, 1].map(|d| (low[d] + high[d]) / 2.0)
    }
}

impl Array {
    /// How far each antenna is from the next one along one of the ways, in millimetres.
    pub fn step(&self, way: usize) -> f64 {
        self.ways[way][0].hypot(self.ways[way][1])
    }

    /// How far the beam can be steered before a second one like it shows up at the other side, in degrees.
    /// `None` if it never does.
    pub fn limit(&self, way: usize, hertz: f64) -> Option<f64> {
        let sine = LIGHT / hertz / self.step(way) - 1.0;
        (sine < 1.0).then(|| sine.max(0.0).asin().to_degrees())
    }

    /// Follows the antenna in the middle. `all` is the list that the array was found in.
    pub fn solve(
        &self,
        advisor: &Advisor,
        board: &Board,
        all: &[&Antenna],
        options: Options,
        hertz: f64,
        goes_on: &mut dyn FnMut(f64) -> bool,
    ) -> Result<Beams, String> {
        let here = self.places[self.middle];
        let is_near = |&i: &usize| {
            let s = [self.places[i][0] - here[0], self.places[i][1] - here[1]];
            let steps = self.ways.iter().enumerate().map(|(w, way)| (s[0] * way[0] + s[1] * way[1]).abs() / self.step(w).powi(2));
            i != self.middle && steps.fold(0.0, f64::max) < BESIDE[usize::from(self.ways.len() > 1)]
        };
        let near: Vec<usize> = (0..self.members.len()).filter(is_near).collect();
        let mut used = vec![all[self.members[self.middle]]];
        used.extend(near.iter().map(|&i| all[self.members[i]]));
        let model = Model::among(advisor, board, &used, Options { listen: vec![hertz], ..options })?;
        let run = model.run(goes_on);
        let seen = model.seen(&run);
        let height = model.flat.copper.iter().map(|c| c.height).fold(0.0, f64::max);
        let strongest = seen.far.first().map(|f| f.towards);
        let cut = |w: &[f64; 2]| Cut::of(&run, *w, strongest, [here[0], here[1], height]);
        let cuts = self.ways.iter().map(cut).collect();
        Ok(Beams { cuts, seen, array: self.clone(), near, hertz, remarks: model.remarks })
    }
}

/// What the middle antenna sends across the board along one of the ways, with its neighbours around it.
struct Cut {
    angles: Vec<f64>,
    ways: Vec<[f64; 3]>,
    one: Vec<[Complex; 2]>,
}

impl Cut {
    /// Along a line through the strongest place of a single antenna, which can be tilted across the way.
    fn of(run: &Run, way: [f64; 2], strongest: Option<[f64; 2]>, middle: [f64; 3]) -> Cut {
        let long = way[0].hypot(way[1]);
        let unit = way.map(|v| v / long);
        let tilt = strongest.map_or(0.0, |at| {
            let [down, around] = at.map(f64::to_radians);
            down.sin() * (around.cos() * -unit[1] + around.sin() * unit[0])
        });
        let most = (1.0 - tilt * tilt).max(0.0).sqrt();
        let angles = (-360..=360).map(|i| f64::from(i) / 4.0).filter(|a: &f64| a.to_radians().sin().abs() < most);
        let angles: Vec<f64> = angles.collect();
        let towards = |a: &f64| {
            let s = a.to_radians().sin();
            let flat = [0, 1].map(|d| s * unit[d] + tilt * [-unit[1], unit[0]][d]);
            [flat[0], flat[1], (1.0 - flat[0].powi(2) - flat[1].powi(2)).max(0.0).sqrt()]
        };
        let ways: Vec<[f64; 3]> = angles.iter().map(towards).collect();
        let one = run.waves(0, &ways, middle);
        Cut { angles, ways, one }
    }
}

impl Beams {
    pub fn array(&self) -> &Array {
        &self.array
    }

    /// What the middle antenna puts into the strongest of its neighbours, as a part of the wave.
    pub fn coupling(&self) -> f64 {
        let at = self.nearest();
        self.seen.others.iter().map(|o| o[at].magnitude()).fold(0.0, f64::max)
    }

    fn nearest(&self) -> usize {
        let far = |i: &usize| (self.seen.hertz[*i] - self.hertz).abs();
        (0..self.seen.hertz.len()).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
    }

    /// Steers all antennas together by some degrees along one of the ways. All send equally strong.
    pub fn steer(&self, way: usize, degrees: f64) -> Beam {
        let long = self.array.step(way);
        let unit = self.array.ways[way].map(|v| v / long);
        let wave = TAU * self.hertz / LIGHT;
        let to = degrees.to_radians().sin();
        let here = self.array.places[self.array.middle];
        let from_here = |i: usize| [0, 1].map(|d| self.array.places[i][d] - here[d]);
        let along = |s: [f64; 2]| s[0] * unit[0] + s[1] * unit[1];
        let phase = |i: usize| -wave * to * along(from_here(i));
        let Cut { angles, ways, one } = &self.cuts[way];
        let count = self.array.places.len();
        let cut: Vec<(f64, f64)> = angles.iter().zip(ways).zip(one).map(|((&a, w), e)| {
            let sum = (0..count).fold(Complex::from(0.0), |sum, i| {
                let s = from_here(i);
                sum + turn(phase(i) + wave * (w[0] * s[0] + w[1] * s[1]))
            });
            let strength = e[0].magnitude().powi(2) + e[1].magnitude().powi(2);
            (a, strength * sum.magnitude().powi(2) / count as f64)
        }).collect();
        let at = self.nearest();
        let back = self.near.iter().zip(&self.seen.others).fold(self.seen.back[at], |sum, (&i, o)| sum + o[at] * turn(phase(i)));
        let mut beam = read(degrees, cut);
        beam.back = back.magnitude();
        beam.phase = (-wave * to * long).to_degrees();
        beam
    }
}

fn turn(angle: f64) -> Complex {
    Complex::new(angle.cos(), angle.sin())
}

/// Finds the beam in what is sent by angle.
fn read(wanted: f64, cut: Vec<(f64, f64)>) -> Beam {
    let near = |a: f64| (a - wanted).abs() < 20.0;
    let best = (0..cut.len()).filter(|&i| near(cut[i].0)).max_by(|&a, &b| cut[a].1.total_cmp(&cut[b].1)).unwrap_or(0);
    let (at, gain) = cut[best];
    let edge = |go: &mut dyn Iterator<Item = usize>| {
        let mut last = best;
        for i in go {
            if cut[i].1 < gain / 2.0 {
                let part = (cut[last].1 - gain / 2.0) / (cut[last].1 - cut[i].1);
                return cut[last].0 + part * (cut[i].0 - cut[last].0);
            }
            last = i;
        }
        cut[last].0
    };
    let width = edge(&mut (best..cut.len())) - edge(&mut (0..=best).rev());
    // Down to where it gets stronger again, on both sides.
    let up = (best..cut.len() - 1).find(|&i| cut[i + 1].1 > cut[i].1).unwrap_or(cut.len());
    let down = (1..=best).rev().find(|&i| cut[i - 1].1 > cut[i].1).unwrap_or(0);
    let others = cut[..down].iter().chain(cut.get(up..).unwrap_or(&[]));
    let side = others.max_by(|a, b| a.1.total_cmp(&b.1)).map(|&(a, g)| (g / gain, a));
    Beam { wanted, at, gain, width, side, back: 0.0, phase: 0.0, cut }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// Sixteen equal sources half a wave apart: 6.3 degrees wide, the first side lobe 13.1 dB down.
    #[test]
    fn a_beam_is_read_as_the_book_says() {
        let of = |a: f64| {
            let sum = (0..16).fold(Complex::from(0.0), |s, i| s + turn(PI * f64::from(i) * a.to_radians().sin()));
            (a, sum.magnitude().powi(2) / 16.0)
        };
        let beam = read(0.0, (-360..=360).map(|i| of(f64::from(i) / 4.0)).collect());
        assert!(beam.at.abs() < 0.01 && (beam.gain - 16.0).abs() < 1e-6 && (beam.width - 6.35).abs() < 0.1, "{beam:?}");
        let (side, at) = beam.side.unwrap();
        assert!((10.0 * side.log10() + 13.15).abs() < 0.15 && (at.abs() - 10.3).abs() < 0.5, "{side} {at}");
    }
}
