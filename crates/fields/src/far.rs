//! What goes out into the air, told by the fields on a box around everything.
//!
//! Fields far away follow from those on any closed box: what goes along its faces works like currents there
//! (Huygens, Love). Those are summed up while the wave passes, for a few frequencies.

use crate::grid::Axis;
use crate::slab::{SOFT, Slab};
use ecad_sim::Complex;
use rayon::prelude::*;
use std::f64::consts::{PI, TAU};

const LIGHT: f64 = 2.997_924_58e8;
/// Of the air, in ohms.
const AIR: f64 = 376.730_3;

/// One number of the grid on the box.
#[derive(Clone, Copy)]
struct Patch {
    /// Of the voltages or the currents of a slab: its direction, plus three for currents, and its number.
    field: usize,
    at: usize,
    /// The current it stands for: along which direction, and how much of it.
    along: usize,
    much: f64,
    /// The place in the grid, twice as fine as its lines.
    place: [u32; 3],
}

/// Listens on a box while a signal passes.
pub(crate) struct Around {
    pub hertz: Vec<f64>,
    /// By slab.
    patches: Vec<Vec<Patch>>,
    /// For each patch what it had of each frequency.
    sums: Vec<Vec<Complex>>,
    /// How many steps there are between two looks.
    every: usize,
}

/// What goes out at one frequency, as parts of the power that the feed offers.
#[derive(Clone, Debug)]
pub struct Far {
    pub hertz: f64,
    /// All of it.
    pub out: f64,
    /// Into the strongest direction, against a source that sends the same everywhere.
    pub gain: f64,
    /// Where that is: down from straight up, and around from the x axis, in degrees.
    pub towards: [f64; 2],
}

fn cis(angle: f64) -> Complex {
    Complex::new(angle.cos(), angle.sin())
}

impl Around {
    pub fn new(axes: &[Axis; 3], slabs: &[Slab], hertz: &[f64], every: usize) -> Around {
        let size = [0, 1, 2].map(|d| axes[d].len());
        let steps = [0, 1, 2].map(|d| axes[d].steps());
        let spans = [0, 1, 2].map(|d| axes[d].spans());
        let from = SOFT + 2;
        let to = size.map(|n| n - 1 - SOFT - 2);
        let flat = size[0] * size[1];
        let mut patches: Vec<Vec<Patch>> = vec![Vec::new(); slabs.len()];
        let mut add = |field: usize, place: [usize; 3], along: usize, much: f64, twice: [usize; 3]| {
            let slab = slabs.partition_point(|s| s.to <= place[2]);
            let at = (place[2] - slabs[slab].from) * flat + place[1] * size[0] + place[0];
            patches[slab].push(Patch { field, at, along, much, place: twice.map(|v| v as u32) });
        };
        // The part of a line's span that is inside of the box.
        let inner = |d: usize, i: usize| {
            let (down, up) = (if i > from { steps[d][i - 1] } else { 0.0 }, if i < to[d] { steps[d][i] } else { 0.0 });
            0.5 * (down + up)
        };
        for a in 0..3 {
            let (b, c) = ((a + 1) % 3, (a + 2) % 3);
            for (plane, side) in [(from, -1.0), (to[a], 1.0)] {
                let (down, up) = (steps[a][plane - 1], steps[a][plane]);
                let place = |i: usize, j: usize, k: usize| {
                    let mut p = [0; 3];
                    (p[a], p[b], p[c]) = (i, j, k);
                    p
                };
                for j in from..=to[b] {
                    for k in from..=to[c] {
                        let here = place(plane, j, k);
                        let on_b = here.map(|v| 2 * v);
                        let half = |d: usize| {
                            let mut p = on_b;
                            p[d] += 1;
                            p
                        };
                        if j < to[b] {
                            add(b, here, c, -side * inner(c, k), half(b));
                            let much = -side * inner(c, k) / spans[c][k] * steps[b][j];
                            add(3 + c, place(plane - 1, j, k), 3 + b, much * up / (down + up), half(b));
                            add(3 + c, here, 3 + b, much * down / (down + up), half(b));
                        }
                        if k < to[c] {
                            add(c, here, b, side * inner(b, j), half(c));
                            let much = side * inner(b, j) / spans[b][j] * steps[c][k];
                            add(3 + b, place(plane - 1, j, k), 3 + c, much * up / (down + up), half(c));
                            add(3 + b, here, 3 + c, much * down / (down + up), half(c));
                        }
                    }
                }
            }
        }
        let sums = patches.iter().map(|p| vec![Complex::from(0.0); p.len() * hertz.len()]).collect();
        Around { hertz: hertz.to_vec(), patches, sums, every }
    }

    /// Looks at the fields after so many steps, if it is time to.
    pub fn look(&mut self, slabs: &[Slab], done: usize, step: f64) {
        if !done.is_multiple_of(self.every) {
            return;
        }
        // The signal of the feed counts from the middle of its first step.
        let turn = |f: f64, late: f64| cis(-TAU * (f * step * (done as f64 - 1.0 + late)).fract());
        let many = self.every as f64;
        let turns: Vec<[Complex; 2]> =
            self.hertz.iter().map(|&f| [0.5, 1.0].map(|l| turn(f, l) * Complex::from(many))).collect();
        let all = self.patches.par_iter().zip(&mut self.sums).zip(slabs);
        all.for_each(|((patches, sums), slab)| {
            for (p, sums) in patches.iter().zip(sums.chunks_exact_mut(turns.len().max(1))) {
                let (value, kind) = if p.field < 3 { (slab.volts[p.field][p.at], 0) } else { (slab.amps[p.field - 3][p.at], 1) };
                for (s, t) in sums.iter_mut().zip(&turns) {
                    *s += t[kind] * Complex::from(f64::from(value));
                }
            }
        });
    }

    /// How far from the middle there may be anything, in waves times a whole turn. That is how fine a pattern
    /// can get.
    fn reach(&self, axes: &[Axis; 3], hertz: f64) -> f64 {
        let half = |d: usize| {
            let x = &axes[d].0;
            (x[x.len() - 1 - SOFT] - x[SOFT]) / 2.0 * 1e-3
        };
        TAU * hertz / LIGHT * (half(0).powi(2) + half(1).powi(2) + half(2).powi(2)).sqrt()
    }

    /// The waves far away in some directions, for the frequency with this number: along "down" from straight
    /// up, and across it. Squared, each is a part of the power that the feed offers, times how much stronger
    /// it is than one that is the same everywhere. Their phases count from `middle`, in millimetres.
    pub fn waves(&self, axes: &[Axis; 3], n: usize, offered: Complex, ohms: f64, ways: &[[f64; 3]], middle: [f64; 3]) -> Vec<[Complex; 2]> {
        let wave = TAU * self.hertz[n] / LIGHT;
        let places = [0, 1, 2].map(|d| {
            let x = &axes[d].0;
            let at = |i: usize| ((x[i / 2] + x[(i.div_ceil(2)).min(x.len() - 1)]) / 2.0 - middle[d]) * 1e-3;
            (0..2 * x.len()).map(at).collect::<Vec<f64>>()
        });
        // The strength over 4 pi of what is offered, with the phase of the signal at the feed.
        let scale = Complex::from(wave * (ohms / (PI * AIR)).sqrt()) / offered;
        let one = |&way: &[f64; 3]| {
            let phase = [0, 1, 2].map(|d| places[d].iter().map(|x| cis(wave * way[d] * x)).collect::<Vec<_>>());
            // Magnetic currents first, then electric ones.
            let mut sum = [Complex::from(0.0); 6];
            for (patches, sums) in self.patches.iter().zip(&self.sums) {
                for (p, s) in patches.iter().zip(sums.chunks_exact(self.hertz.len())) {
                    let [x, y, z] = p.place.map(|v| v as usize);
                    sum[p.along] += phase[0][x] * phase[1][y] * phase[2][z] * s[n] * Complex::from(p.much);
                }
            }
            let [down, aside] = sides(way);
            let dot = |v: &[Complex], e: [f64; 3]| (0..3).fold(Complex::from(0.0), |a, d| a + v[d] * Complex::from(e[d]));
            let (m, j) = sum.split_at(3);
            let first = dot(m, aside) + dot(j, down) * Complex::from(AIR);
            let second = dot(m, down) - dot(j, aside) * Complex::from(AIR);
            [first * scale, second * scale]
        };
        ways.par_iter().map(one).collect()
    }

    /// `sent` is what the source had of each frequency, behind `ohms`.
    pub fn far(&self, axes: &[Axis; 3], sent: &[Complex], ohms: f64) -> Vec<Far> {
        let middle = [0, 1, 2].map(|d| axes[d].0[axes[d].len() / 2]);
        let one = |(n, &f): (usize, &f64)| {
            // A pattern cannot have more lobes than this, so all of its power is found.
            let rings = self.reach(axes, f).ceil() as usize + 10;
            let turns = 2 * rings;
            let (ups, weights) = gauss(rings);
            let way = |up: f64, around: f64| {
                let flat = (1.0 - up * up).max(0.0).sqrt();
                [flat * around.cos(), flat * around.sin(), up]
            };
            let all: Vec<[f64; 2]> =
                ups.iter().flat_map(|&u| (0..turns).map(move |t| [u, t as f64 / turns as f64 * TAU])).collect();
            let strengths = |ways: &[[f64; 3]]| -> Vec<f64> {
                self.waves(axes, n, sent[n], ohms, ways, middle).iter().map(|w| w[0].magnitude().powi(2) + w[1].magnitude().powi(2)).collect()
            };
            let ways: Vec<[f64; 3]> = all.iter().map(|&[u, a]| way(u, a)).collect();
            let found = strengths(&ways);
            let out = found.iter().enumerate().map(|(i, s)| s * weights[i / turns]).sum::<f64>() / (2.0 * turns as f64);
            let (best, mut most) = found.iter().enumerate().fold((0, 0.0), |b, (i, &v)| if v > b.1 { (i, v) } else { b });
            // The strongest direction lies between those.
            let mut here = ways[best];
            let mut by = 2.0 / rings as f64;
            while by > 0.002 {
                let [down, aside] = sides(here);
                let turn = |k: usize| {
                    let a = TAU * k as f64 / 8.0;
                    let p = [0, 1, 2].map(|d| here[d] + by * (a.cos() * down[d] + a.sin() * aside[d]));
                    let long = p.iter().map(|v| v * v).sum::<f64>().sqrt();
                    p.map(|v| v / long)
                };
                let near: Vec<[f64; 3]> = (0..8).map(turn).collect();
                let of = strengths(&near);
                match (0..8).filter(|&k| of[k] > most).max_by(|&a, &b| of[a].total_cmp(&of[b])) {
                    Some(k) => (here, most) = (near[k], of[k]),
                    None => by /= 2.0,
                }
            }
            let around = here[1].atan2(here[0]).to_degrees().rem_euclid(360.0);
            Far { hertz: f, out, gain: most, towards: [here[2].clamp(-1.0, 1.0).acos().to_degrees(), around] }
        };
        self.hertz.iter().enumerate().map(one).collect()
    }
}

/// Across a direction: down from straight up, and around.
fn sides(way: [f64; 3]) -> [[f64; 3]; 2] {
    let flat = way[0].hypot(way[1]);
    let (c, s) = if flat > 1e-9 { (way[0] / flat, way[1] / flat) } else { (1.0, 0.0) };
    [[way[2] * c, way[2] * s, -flat], [-s, c, 0.0]]
}

/// Places from -1 to 1 and their weights, with which sums of so many places are right for all curves up to
/// twice that degree (Gauss and Legendre).
fn gauss(count: usize) -> (Vec<f64>, Vec<f64>) {
    let one = |i: usize| {
        let mut x = (PI * (i as f64 + 0.75) / (count as f64 + 0.5)).cos();
        let mut slope = 1.0;
        for _ in 0..50 {
            let (mut before, mut here) = (1.0, x);
            for k in 2..=count {
                let k = k as f64;
                (before, here) = (here, ((2.0 * k - 1.0) * x * here - (k - 1.0) * before) / k);
            }
            slope = count as f64 * (x * here - before) / (x * x - 1.0);
            let by = here / slope;
            x -= by;
            if by.abs() < 1e-14 {
                break;
            }
        }
        (x, 2.0 / ((1.0 - x * x) * slope * slope))
    };
    (0..count).map(one).unzip()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_right() {
        for count in [2, 9, 40] {
            let (at, weights) = gauss(count);
            let sum = |f: &dyn Fn(f64) -> f64| at.iter().zip(&weights).map(|(x, w)| w * f(*x)).sum::<f64>();
            assert!((sum(&|_| 1.0) - 2.0).abs() < 1e-12);
            assert!((sum(&|x| x * x) - 2.0 / 3.0).abs() < 1e-12);
        }
    }
}
