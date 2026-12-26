//! One signal into one feed, and what comes back from it and out of the others.

use crate::area::{inside, is_within};
use crate::far::{Around, Far};
use crate::grid::Axis;
use crate::scene::{Feed, Scene};
use crate::slab::{Common, SOFT, Slab, Soft, Three};
use ecad_sim::Complex;
use rayon::prelude::*;
use std::f64::consts::{PI, TAU};

const EPSILON_0: f64 = 8.854_187_8e-12;
const MU_0: f64 = 1.256_637_06e-6;
const LIGHT: f64 = 2.997_924_58e8;
/// How near a step in time comes to the longest one that does not run away.
const NEARLY: f64 = 0.98;

/// The edges of one feed.
struct Source {
    direction: usize,
    /// By their number in the whole grid.
    edges: Vec<usize>,
    /// How many rows of them are side by side.
    across: usize,
    /// How many edges are one after the other.
    along: usize,
    ohms: f64,
    /// The voltage of the feed at each step.
    volts: Vec<f64>,
}

/// Fields on their way.
pub struct Run {
    axes: [Axis; 3],
    common: Common,
    slabs: Vec<Slab>,
    sources: Vec<Source>,
    /// Seconds for each step.
    pub step: f64,
    steps: usize,
    pulse: Pulse,
    fed: usize,
    sent: Vec<f64>,
    around: Option<Around>,
}

/// A wave that comes and goes, with all frequencies from one to another.
#[derive(Clone, Copy, Debug)]
struct Pulse {
    middle: f64,
    wide: f64,
    highest: f64,
    at: f64,
}

impl Pulse {
    /// Both ends of the range get a tenth of what the middle gets.
    fn new(from: f64, to: f64) -> Pulse {
        let wide = 10f64.ln().sqrt() / (PI * (to - from) / 2.0);
        Pulse { middle: (from + to) / 2.0, wide, highest: to, at: 3.2 * wide }
    }

    fn volts(&self, time: f64) -> f64 {
        let t = time - self.at;
        (-(t / self.wide).powi(2)).exp() * (TAU * self.middle * t).cos()
    }
}

/// What came of it, at each frequency.
#[derive(Clone, Debug)]
pub struct Answer {
    pub hertz: Vec<f64>,
    /// For each feed: how much of the wave that went in comes out of it. For the fed one, what comes back.
    pub out: Vec<Vec<Complex>>,
    pub steps: usize,
    /// How much of the largest voltage at the feeds is not known, in decibels.
    pub left: f64,
}

impl Run {
    /// Gets ready to send a wave with the frequencies `from` to `to` into the feed `fed`.
    pub fn new(scene: &Scene, fed: usize, from: f64, to: f64) -> Run {
        let size = [0, 1, 2].map(|d| scene.axes[d].len());
        let steps = [0, 1, 2].map(|d| scene.axes[d].steps());
        let spans = [0, 1, 2].map(|d| scene.axes[d].spans());
        let smallest = |s: &Vec<f64>| s.iter().copied().fold(f64::INFINITY, f64::min);
        let step = NEARLY / (LIGHT * steps.iter().map(|s| smallest(s).powi(-2)).sum::<f64>().sqrt());
        let share = (step / MU_0).sqrt();
        let soft = [0, 1, 2].map(|d| if scene.is_open { soft(&scene.axes[d], step, from) } else { Soft::default() });
        let common = Common {
            size,
            soft,
            spans: [0, 1, 2].map(|d| spans[d].iter().map(|&v| v as f32).collect()),
            inverse_steps: [0, 1, 2].map(|d| steps[d].iter().map(|&v| (share / v) as f32).collect()),
        };
        let (mut stays, mut gains) = coefficients(scene, &steps, &spans, step);
        let mut sources: Vec<Source> = Vec::new();
        for f in &scene.feeds {
            sources.push(source(scene, f, step, &mut stays, &mut gains));
        }
        // Each edge of the source has its part of the voltage, behind its part of the resistance.
        let own = &sources[fed];
        let part = own.along as f64 / (own.ohms * own.across as f64) / own.along as f64;
        let push = |&e: &usize| (e, f64::from(gains[own.direction][e]) * part);
        let pushes: Vec<(usize, f64)> = own.edges.iter().map(push).collect();
        let flat = size[0] * size[1];
        let count = rayon::current_num_threads().clamp(1, size[2] / 4);
        let slabs = (0..count).map(|n| {
            let (from, to) = (size[2] * n / count, size[2] * (n + 1) / count);
            let mut slab = Slab::new(&common, from, to);
            for d in 0..3 {
                slab.stays[d].copy_from_slice(&stays[d][from * flat..to * flat]);
                slab.gains[d].copy_from_slice(&gains[d][from * flat..to * flat]);
            }
            let own = pushes.iter().filter(|p| (from * flat..to * flat).contains(&p.0));
            slab.pushes = own.map(|&(e, v)| (sources[fed].direction, e - from * flat, v as f32)).collect();
            slab
        });
        let slabs = slabs.collect();
        let pulse = Pulse::new(from, to);
        Run { axes: scene.axes.clone(), common, slabs, sources, step, steps: 0, pulse, fed, sent: Vec::new(), around: None }
    }

    pub fn cells(&self) -> usize {
        self.common.size.iter().product()
    }

    /// How much time has passed in the fields, in seconds.
    pub fn time(&self) -> f64 {
        self.steps as f64 * self.step
    }

    /// One edge of the grid: which slab has it, and where.
    fn place(&self, edge: usize) -> (usize, usize) {
        let flat = self.common.size[0] * self.common.size[1];
        let layer = edge / flat;
        let slab = self.slabs.partition_point(|s| s.to <= layer);
        (slab, edge - self.slabs[slab].from * flat)
    }

    /// The voltage at each feed now.
    fn at_feed(&self, s: &Source) -> f64 {
        let one = |&e: &usize| {
            let (slab, at) = self.place(e);
            f64::from(self.slabs[slab].volts[s.direction][at])
        };
        s.edges.iter().map(one).sum::<f64>() / s.across as f64
    }

    /// Moves everything on by some steps.
    pub fn go(&mut self, steps: usize) {
        for _ in 0..steps {
            let flat = self.common.size[0] * self.common.size[1];
            // What the neighbours need of each other.
            for n in 1..self.slabs.len() {
                let (before, after) = self.slabs.split_at_mut(n);
                let (under, slab) = (&before[n - 1], &mut after[0]);
                let last = under.amps[0].len() - flat;
                slab.under[0].copy_from_slice(&under.amps[0][last..]);
                slab.under[1].copy_from_slice(&under.amps[1][last..]);
            }
            let before: Vec<f64> = self.sources.iter().map(|s| self.at_feed(s)).collect();
            let volts = self.pulse.volts((self.steps as f64 + 0.5) * self.step);
            self.sent.push(volts);
            let common = &self.common;
            self.slabs.par_iter_mut().for_each(|s| s.sweep(common, volts as f32));
            for n in 1..self.slabs.len() {
                let (before, after) = self.slabs.split_at_mut(n);
                let (slab, over) = (&mut before[n - 1], &after[0]);
                slab.over[0].copy_from_slice(&over.volts[0][..flat]);
                slab.over[1].copy_from_slice(&over.volts[1][..flat]);
            }
            let common = &self.common;
            self.slabs.par_iter_mut().for_each(|s| s.finish(common));
            let after: Vec<f64> = self.sources.iter().map(|s| self.at_feed(s)).collect();
            for (s, (a, b)) in self.sources.iter_mut().zip(before.into_iter().zip(after)) {
                s.volts.push((a + b) / 2.0);
            }
            self.steps += 1;
            if let Some(a) = &mut self.around {
                a.look(&self.slabs, self.steps, self.step);
            }
        }
    }

    /// Also takes down what goes out into the air at these frequencies, for [`Run::far`]. Has to be asked for
    /// before the first step, and needs a scene that is open.
    pub fn listen(&mut self, hertz: &[f64]) {
        assert!(self.steps == 0, "the wave is already on its way");
        self.around = Some(Around::new(&self.axes, &self.slabs, hertz, self.every()));
    }

    /// What went out into the air, for the frequencies that were listened to.
    pub fn far(&self) -> Vec<Far> {
        let Some(a) = &self.around else { return Vec::new() };
        a.far(&self.axes, &spectrum(&self.sent, self.step, &a.hertz), self.sources[self.fed].ohms)
    }

    /// The waves that went out into some directions, for the frequency of [`Run::listen`] with this number: along
    /// "down" from straight up, and across it. The square of both together is the gain there. Their phases
    /// count from `middle`, in millimetres.
    pub fn waves(&self, n: usize, ways: &[[f64; 3]], middle: [f64; 3]) -> Vec<[Complex; 2]> {
        let Some(a) = &self.around else { return Vec::new() };
        let sent = spectrum(&self.sent, self.step, &a.hertz);
        a.waves(&self.axes, n, sent[n], self.sources[self.fed].ohms, ways, middle)
    }

    /// Goes on until the rest is known: either there is hardly anything left, `down` decibels under the
    /// most there was, or it rings on in a way that can be told from what was seen. `goes_on` is asked now
    /// and then, with the seconds of time that have passed in the fields.
    ///
    /// What goes out into the air is not followed any further, so with [`Run::listen`] all of it is waited for.
    pub fn settle(&mut self, down: f64, goes_on: &mut dyn FnMut(f64) -> bool) {
        let look = (2.0 / self.pulse.middle / self.step).ceil() as usize;
        // On a long antenna a wave is away from the feed for a while before it comes back.
        let away = look.max((self.there_and_back() / self.step).ceil() as usize);
        let first = (2.0 * self.pulse.at / self.step) as usize + away;
        while self.steps < first {
            self.go(look.min(first - self.steps));
            if !goes_on(self.time()) {
                return;
            }
        }
        loop {
            self.go(look);
            let far = 10f64.powf(-down / 20.0);
            let loudest = self.sources.iter().map(|s| largest(&s.volts)).fold(1e-30, f64::max);
            let is_known = |s: &Source| {
                // What hardly gets anything does not have to be known better than the rest.
                let most = largest(&s.volts).max(0.3 * loudest);
                let left = largest(&s.volts[s.volts.len() - away..]);
                left < far * most || self.around.is_none() && self.rest(s).is_some_and(|(_, wrong)| wrong < 0.5 * far * most)
            };
            if self.sources.iter().all(is_known) || !goes_on(self.time()) {
                return;
            }
        }
    }

    /// How long a wave takes at most from one end of all there is to the other and back, in seconds.
    fn there_and_back(&self) -> f64 {
        // In insulation it is about half as fast as in air.
        const SLOWER: f64 = 2.0;
        let long = |d: usize| {
            let x = &self.axes[d].0;
            x[x.len() - 1 - SOFT] - x[SOFT]
        };
        2.0 * SLOWER * long(0).max(long(1)) * 1e-3 / LIGHT
    }

    /// Only each so many of the voltages is needed for the frequencies that were sent.
    fn every(&self) -> usize {
        (1.0 / (OFTEN * self.pulse.highest * self.step)).floor().max(1.0) as usize
    }

    /// How a feed rings on after the last step, told by the way it rang since the pulse was over, for each
    /// so many steps. And by how much the same would have been wrong for the last quarter of the time.
    fn rest(&self, s: &Source) -> Option<(Vec<f64>, f64)> {
        let every = self.every();
        let seen: Vec<f64> = s.volts.iter().step_by(every).copied().collect();
        let from = ((2.0 * self.pulse.at / self.step) as usize).div_ceil(every);
        let ringing = &seen[from.min(seen.len())..];
        if ringing.len() < 3 * ORDER {
            return None;
        }
        let known = ringing.len() * 3 / 4;
        let said = go_on(&ringing[..known], ringing.len() - known)?;
        let wrong = said.iter().zip(&ringing[known..]).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        let rest = go_on(ringing, 40 * ringing.len())?;
        // What grows is no ringing.
        (largest(&rest) <= 1.5 * largest(ringing)).then_some((rest, wrong))
    }

    /// What comes out, with what would still have come.
    pub fn answer(&self, hertz: &[f64]) -> Answer {
        let own = &self.sources[self.fed];
        let sent = spectrum(&self.sent, self.step, hertz);
        let every = self.every();
        let mut left: f64 = 0.0;
        let out = self.sources.iter().enumerate().map(|(i, s)| {
            // Half the voltage of the source gets to a load that fits.
            let scale = 2.0 * (own.ohms / s.ohms).sqrt();
            let most = largest(&s.volts).max(1e-30);
            let volts = match self.rest(s).filter(|r| r.1 < 0.1 * most) {
                Some((rest, wrong)) => {
                    left = left.max(wrong / most);
                    let mut all: Vec<f64> = s.volts.iter().step_by(every).copied().collect();
                    all.extend(rest);
                    let all = spectrum(&all, self.step * every as f64, hertz);
                    all.into_iter().map(|v| v * Complex::from(every as f64)).collect()
                }
                None => {
                    left = left.max(largest(&s.volts[s.volts.len().saturating_sub(4 * every)..]) / most);
                    spectrum(&s.volts, self.step, hertz)
                }
            };
            let one = |(v, s): (&Complex, &Complex)| {
                let all = *v / *s * Complex::from(scale);
                if i == self.fed { all - Complex::from(1.0) } else { all }
            };
            volts.iter().zip(&sent).map(one).collect()
        });
        let out = out.collect();
        Answer { hertz: hertz.to_vec(), out, steps: self.steps, left: 20.0 * left.max(1e-12).log10() }
    }

    pub fn axes(&self) -> &[Axis; 3] {
        &self.axes
    }
}

/// How often in the shortest wave a voltage is looked at to tell how it goes on.
const OFTEN: f64 = 4.0;
/// From how many looks back the next one follows: two for each way that something rings.
const ORDER: usize = 20;

fn largest(values: &[f64]) -> f64 {
    values.iter().fold(0.0, |most: f64, v| most.max(v.abs()))
}

/// What rings follows from its own past, by the same rule at each time. The rule is found by least squares.
fn go_on(values: &[f64], count: usize) -> Option<Vec<f64>> {
    let rows: Vec<&[f64]> = values.windows(ORDER + 1).collect();
    let mut a = [[0.0; ORDER]; ORDER];
    let mut b = [0.0; ORDER];
    for row in &rows {
        for i in 0..ORDER {
            b[i] += row[i] * row[ORDER];
            for j in 0..=i {
                a[i][j] += row[i] * row[j];
            }
        }
    }
    // What is smaller than the noise of the numbers must not count.
    let noise = 1e-9 * (0..ORDER).map(|i| a[i][i]).fold(0.0, f64::max);
    for i in 0..ORDER {
        a[i][i] += noise.max(1e-300);
        for j in 0..=i {
            let known: f64 = (0..j).map(|k| a[i][k] * a[j][k]).sum();
            a[i][j] -= known;
            if i == j {
                a[i][i] = Some(a[i][i]).filter(|v| *v > 0.0)?.sqrt();
            } else {
                a[i][j] /= a[j][j];
            }
        }
    }
    for i in 0..ORDER {
        let known: f64 = (0..i).map(|k| a[i][k] * b[k]).sum();
        b[i] = (b[i] - known) / a[i][i];
    }
    for i in (0..ORDER).rev() {
        let known: f64 = (i + 1..ORDER).map(|k| a[k][i] * b[k]).sum();
        b[i] = (b[i] - known) / a[i][i];
    }
    let mut last: Vec<f64> = values[values.len() - ORDER..].to_vec();
    for i in 0..count {
        let next = last[i..].iter().zip(&b).map(|(v, b)| v * b).sum();
        last.push(next);
    }
    Some(last.split_off(ORDER))
}

/// How much of each frequency is in something that was looked at in equal steps.
fn spectrum(values: &[f64], step: f64, hertz: &[f64]) -> Vec<Complex> {
    let one = |&f: &f64| {
        let turn = Complex::new(0.0, -TAU * f * step);
        let turn = Complex::new(turn.im.cos(), turn.im.sin());
        let (mut sum, mut at) = (Complex::from(0.0), Complex::from(1.0));
        for (i, &v) in values.iter().enumerate() {
            // Small mistakes of each turn would add up.
            if i % 4096 == 0 {
                let angle = -TAU * (f * step * i as f64).fract();
                at = Complex::new(angle.cos(), angle.sin());
            }
            sum += at * Complex::from(v);
            at = at * turn;
        }
        sum
    };
    hertz.par_iter().map(one).collect()
}

/// Faces that let everything out, after Roden and Gedney (CPML).
fn soft(axis: &Axis, step: f64, slowest: f64) -> Soft {
    let x = &axis.0;
    let last = x.len() - 1;
    let ends = [(x[SOFT], x[0], x[1] - x[0]), (x[last - SOFT], x[last], x[last] - x[last - 1])];
    let at = |place: f64| {
        let (mut fade, mut new) = (1.0, 0.0);
        for (inner, outer, cell) in ends {
            let depth = (place - inner) / (outer - inner);
            if depth <= 0.0 {
                continue;
            }
            let conducts = 0.8 * 4.0 / (377.0 * cell * 1e-3) * depth.powi(3);
            // This lets fields go that hardly change, which would come back otherwise.
            let slow = TAU * slowest * EPSILON_0 * 0.3 * (1.0 - depth).max(0.0);
            fade = (-(conducts + slow) * step / EPSILON_0).exp();
            new = conducts / (conducts + slow).max(1e-30) * (fade - 1.0);
        }
        [fade as f32, new as f32]
    };
    let volts = x.iter().map(|&p| at(p)).collect();
    let amps = (0..=last).map(|i| at((x[i] + x[(i + 1).min(last)]) / 2.0)).collect();
    Soft { volts, amps }
}

/// What a cell is made of, for a field along the board and for one that goes through it: permittivity, and
/// conductance in siemens per metre.
type Cell = [[f32; 2]; 2];

/// A film can be far thinner than a cell. Along the board its layers are like capacitors side by side, and
/// through it like some in a row.
fn cells(scene: &Scene) -> Vec<Cell> {
    let [nx, ny, nz] = [0, 1, 2].map(|d| scene.axes[d].len());
    let flat = nx * ny;
    let middle = |d: usize, i: usize| (scene.axes[d].0[i] + scene.axes[d].0[i + 1]) / 2.0;
    let masks: Vec<Vec<bool>> = scene.solids.iter().map(|s| {
        let row = |j: usize| {
            let parts = if j + 1 < ny { inside(&s.shape, 0, middle(1, j)) } else { Vec::new() };
            (0..nx).map(|i| i + 1 < nx && is_within(&parts, middle(0, i), middle(0, i))).collect::<Vec<_>>()
        };
        (0..ny).into_par_iter().flat_map_iter(row).collect()
    }).collect();
    let mut out: Vec<Cell> = vec![[[1.0, 0.0]; 2]; flat * nz];
    out.par_chunks_mut(flat).enumerate().take(nz - 1).for_each(|(k, layer)| {
        let (low, high) = (scene.axes[2].0[k], scene.axes[2].0[k + 1]);
        // Where something starts or ends within the cell.
        let ends = scene.solids.iter().flat_map(|s| [s.from, s.to]).filter(|z| (low..high).contains(z));
        let mut cuts: Vec<f64> = ends.chain([low, high]).collect();
        cuts.sort_by(f64::total_cmp);
        let slices: Vec<(f64, Vec<usize>)> = cuts.windows(2).filter(|w| w[1] > w[0]).map(|w| {
            let at = (w[0] + w[1]) / 2.0;
            // Later ones take the place of earlier ones.
            let here = (0..scene.solids.len()).rev().filter(|&i| (scene.solids[i].from..scene.solids[i].to).contains(&at));
            ((w[1] - w[0]) / (high - low), here.collect())
        }).collect();
        if slices.iter().all(|s| s.1.is_empty()) {
            return;
        }
        for (n, cell) in layer.iter_mut().enumerate() {
            let (mut along, mut lost, mut through, mut lost_through) = (0.0, 0.0, 0.0, 0.0);
            for (part, solids) in &slices {
                let solid = solids.iter().find(|&&i| masks[i][n]).map(|&i| &scene.solids[i]);
                let (holds, loss) = solid.map_or((1.0, 0.0), |s| (s.permittivity, s.loss));
                along += part * holds;
                lost += part * holds * loss;
                through += part / holds;
                lost_through += part / holds * loss;
            }
            // The loss tangent stands for a conductance at the frequency of the sheets.
            let conducts = EPSILON_0 * TAU * scene.hertz;
            let through = [1.0 / through, lost_through / (through * through)];
            *cell = [[along as f32, (lost * conducts) as f32], [through[0] as f32, (through[1] * conducts) as f32]];
        }
    });
    out
}

/// By direction, for the whole grid: what stays of each voltage in a step, and what currents add to it.
fn coefficients(scene: &Scene, steps: &[Vec<f64>; 3], spans: &[Vec<f64>; 3], step: f64) -> (Three, Three) {
    let [nx, ny, nz] = [0, 1, 2].map(|d| scene.axes[d].len());
    let flat = nx * ny;
    let cells = cells(scene);
    let mut stays: Three = [0, 1, 2].map(|_| vec![0.0; flat * nz]);
    let mut gains: Three = [0, 1, 2].map(|_| vec![0.0; flat * nz]);
    let strides = [1, nx, flat];
    for d in 0..3 {
        let (a, b) = ((d + 1) % 3, (d + 2) % 3);
        // Copper in the grid, by the layer it lies in: conductance of a square, endless without loss.
        let mut sheets: Vec<Vec<f64>> = vec![Vec::new(); nz];
        if d < 2 {
            for s in &scene.sheets {
                let layer = &mut sheets[scene.axes[2].nearest(s.height)];
                layer.resize(flat, 0.0);
                let conducts = if s.square > 0.0 { 1.0 / s.square } else { f64::INFINITY };
                let along = &scene.axes[d].0;
                let parts: Vec<_> = scene.axes[1 - d].0.par_iter().map(|&at| inside(&s.shape, d, at)).collect();
                layer.par_iter_mut().enumerate().for_each(|(n, v)| {
                    let at = [n % nx, n / nx];
                    // All the way, or a line in a gap would join both sides of it.
                    let to = along[(at[d] + 1).min(along.len() - 1)];
                    if is_within(&parts[at[1 - d]], along[at[d]], to) {
                        *v = v.max(conducts);
                    }
                });
            }
        }
        let all = stays[d].par_chunks_mut(flat).zip(gains[d].par_chunks_mut(flat)).enumerate();
        all.for_each(|(k, (stays, gains))| {
            for (n, (stays, gains)) in stays.iter_mut().zip(gains).enumerate() {
                let at = [n % nx, n / nx, k];
                let size = [nx, ny, nz];
                // On the faces of the grid, and beyond their last lines, there is nothing to move.
                let is_face = |e: usize| at[e] == 0 || at[e] + 1 >= size[e];
                if at[d] + 1 >= size[d] || is_face(a) || is_face(b) {
                    continue;
                }
                let here = k * flat + n;
                let (mut holds, mut conducts) = (0.0, 0.0);
                for (da, db) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let cell = &cells[here - da * strides[a] - db * strides[b]][if d == 2 { 1 } else { 0 }];
                    let area = steps[a][at[a] - da] * steps[b][at[b] - db] / 4.0;
                    holds += f64::from(cell[0]) * EPSILON_0 * area / steps[d][at[d]];
                    conducts += f64::from(cell[1]) * area / steps[d][at[d]];
                }
                if let Some(&sheet) = sheets[k].get(n).filter(|v| **v > 0.0) {
                    let across = spans[1 - d][at[1 - d]];
                    conducts += sheet * across / steps[d][at[d]];
                }
                if conducts.is_infinite() {
                    continue;
                }
                let gone = step * conducts / holds;
                *stays = (-gone).exp() as f32;
                *gains = if gone > 1e-9 { -(-gone).exp_m1() / conducts } else { step / holds } as f32;
            }
        });
    }
    for p in &scene.posts {
        let (i, j) = (scene.axes[0].nearest(p.at[0]), scene.axes[1].nearest(p.at[1]));
        let (from, to) = (scene.axes[2].nearest(p.from.min(p.to)), scene.axes[2].nearest(p.from.max(p.to)));
        for k in from..to {
            (stays[2][k * flat + j * nx + i], gains[2][k * flat + j * nx + i]) = (0.0, 0.0);
        }
    }
    (stays, gains)
}

/// Puts the resistance of a feed into its edges.
fn source(scene: &Scene, feed: &Feed, step: f64, stays: &mut Three, gains: &mut Three) -> Source {
    let [nx, ny, _] = [0, 1, 2].map(|d| scene.axes[d].len());
    let strides = [1, nx, nx * ny];
    let long = |d: usize| (feed.to[d] - feed.from[d]).abs();
    let direction = (0..3).max_by(|&a, &b| long(a).total_cmp(&long(b))).expect("three directions");
    let line = |d: usize, at: f64| scene.axes[d].nearest(at);
    let ends = [line(direction, feed.from[direction]), line(direction, feed.to[direction])];
    let (from, to) = (ends[0].min(ends[1]), ends[0].max(ends[1]).max(ends[0].min(ends[1]) + 1));
    let sides = [(direction + 1) % 3, (direction + 2) % 3];
    let across = [0, 1].map(|n| {
        let d = sides[n];
        let middle = (feed.from[d] + feed.to[d]) / 2.0;
        let half = feed.half[n] + 1e-6;
        let inside = |&i: &usize| (scene.axes[d].0[i] - middle).abs() <= half;
        let all: Vec<usize> = (0..scene.axes[d].len()).filter(inside).collect();
        if all.is_empty() { vec![line(d, middle)] } else { all }
    });
    let mut edges = Vec::new();
    for &a in &across[0] {
        for &b in &across[1] {
            edges.extend((from..to).map(|i| i * strides[direction] + a * strides[sides[0]] + b * strides[sides[1]]));
        }
    }
    let rows = across[0].len() * across[1].len();
    let ohms = feed.ohms * rows as f64 / (to - from) as f64;
    for &e in &edges {
        // The gain of an edge without any resistance is the step over what it holds.
        let holds = step / f64::from(gains[direction][e]).max(1e-30);
        let half = step / (2.0 * holds * ohms);
        stays[direction][e] = ((1.0 - half) / (1.0 + half)) as f32;
        gains[direction][e] = (step / holds / (1.0 + half)) as f32;
    }
    Source { direction, edges, across: rows, along: to - from, ohms: feed.ohms, volts: Vec::new() }
}
