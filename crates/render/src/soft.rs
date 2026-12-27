//! Draws the same picture without a graphics card, on all cores. Computers that only run commands often have no card.
//!
//! The picture is made in bands. Each piece knows its bands from its height, so that a band only looks at its own.

use crate::picture::Level;
use crate::{Only, Paint, View};
use ecad_scene::{Bar, Scene, Sheet, Source, Tile};
use rayon::prelude::*;
use std::ops::Range;

/// Rows of a band.
const BAND: usize = 32;
/// Where a pixel is looked at, as graphics cards do it.
const SAMPLES: [[f64; 2]; 4] = [[0.375, 0.125], [0.875, 0.375], [0.125, 0.625], [0.625, 0.875]];

/// How much of each of its samples a layer covers.
type Cover = [u8; 4];

/// Draws a picture and gives its pixels, row by row, red green blue alpha.
pub fn image(scene: &Scene, view: &View, background: [f32; 4], layers: &[Paint]) -> Vec<u8> {
    let to = Place::new(view);
    let bands = to.height.div_ceil(BAND);
    let layers: Vec<Drawn> = layers.iter().filter_map(|p| Drawn::new(scene, p, &to, bands)).collect();
    let mut out = vec![0u8; to.width * to.height * 4];
    out.par_chunks_mut(to.width * 4 * BAND).enumerate().for_each(|(band, out)| {
        let mut colors = vec![background; out.len() / 4];
        let mut cover = vec![[0u8; 4]; out.len() / 4];
        let mut area = Area { width: to.width, top: band * BAND, cover: &mut cover };
        for layer in &layers {
            for tile in &layer.tiles {
                tile.draw(&to, area.top, layer.color[3], &mut colors);
            }
            let (bars, triangles) = (&layer.bars[band], &layer.triangles[band]);
            if bars.is_empty() && triangles.is_empty() {
                continue;
            }
            area.cover.fill([0; 4]);
            triangles.iter().for_each(|t| area.triangle(corners(layer.sheet, t, &to)));
            bars.iter().for_each(|&b| area.bar(&layer.boxes[b as usize]));
            for (under, cover) in colors.iter_mut().zip(area.cover.iter()) {
                let sum: u32 = cover.iter().map(|&c| u32::from(c)).sum();
                if sum > 0 {
                    let a = sum as f32 / 1020.0 * layer.color[3];
                    let [r, g, b, _] = layer.color;
                    lay_over(under, [r * a, g * a, b * a, a]);
                }
            }
        }
        for (out, color) in out.chunks_exact_mut(4).zip(&colors) {
            out.copy_from_slice(&color.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    });
    out
}

/// `top` is multiplied with its opacity already.
fn lay_over(under: &mut [f32; 4], top: [f32; 4]) {
    for (u, t) in under.iter_mut().zip(top) {
        *u = t + *u * (1.0 - top[3]);
    }
}

/// From the design to pixels.
#[derive(Clone)]
struct Place {
    width: usize,
    height: usize,
    center: [i32; 2],
    scale: [f64; 2],
    thinnest: f64,
}

impl Place {
    fn new(view: &View) -> Place {
        Place {
            width: view.width.max(1) as usize,
            height: view.height.max(1) as usize,
            center: [view.center.x, view.center.y],
            scale: [if view.flipped { -view.scale } else { view.scale }, view.scale],
            thinnest: f64::from(view.thinnest),
        }
    }

    fn point(&self, at: [i32; 2]) -> [f64; 2] {
        let middle = [self.width as f64 / 2.0, self.height as f64 / 2.0];
        [0, 1].map(|i| (f64::from(at[i]) - f64::from(self.center[i])) * self.scale[i] + middle[i])
    }

    fn way(&self, by: [f32; 2]) -> [f64; 2] {
        [0, 1].map(|i| f64::from(by[i]) * self.scale[i])
    }
}

/// A layer, with what of it lies in each band.
struct Drawn<'a> {
    color: [f32; 4],
    tiles: Vec<Shown>,
    boxes: Vec<Rod>,
    bars: Vec<Vec<u32>>,
    triangles: Vec<Vec<&'a [u32; 3]>>,
    sheet: &'a Sheet,
}

impl<'a> Drawn<'a> {
    /// `None` if nothing of it is seen.
    fn new(scene: &'a Scene, paint: &Paint, to: &Place, bands: usize) -> Option<Drawn<'a>> {
        let sheet = scene.sheet(paint.surface).filter(|_| paint.color[3] > 0.0)?;
        let is_shown = |item: u32| {
            let source = || scene.items.get(item as usize).map(|i| i.source);
            // Pads are only told from the rest where one looks at them.
            paint.only == Only::All || crate::is_outer(paint.surface) && matches!(source(), Some(Source::Pad { .. }))
        };
        let tiles = scene.tiles.iter().filter(|t| t.surface == paint.surface);
        let tiles = tiles.filter_map(|t| Shown::new(t, to)).collect();
        let fades = crate::is_words(paint.surface) && to.thinnest > 0.0;
        let boxes: Vec<Rod> =
            sheet.bars.iter().filter(|b| is_shown(b.item)).map(|b| Rod::new(b, to, fades)).collect();
        let mut bars = vec![Vec::new(); bands];
        for (n, b) in (0..).zip(&boxes) {
            let half = b.x[1].abs() * b.half[0] + b.x[0].abs() * b.half[1] + 2.0;
            of_bands(b.center[1] - half, b.center[1] + half, bands).for_each(|i| bars[i].push(n));
        }
        let mut triangles = vec![Vec::new(); bands];
        let (all, _) = sheet.indices.as_chunks::<3>();
        for t in all.iter().filter(|t| is_shown(sheet.vertices[t[0] as usize].item)) {
            let y = corners(sheet, t, to).map(|p| p[1]);
            let (low, high) = (y[0].min(y[1]).min(y[2]), y[0].max(y[1]).max(y[2]));
            of_bands(low, high, bands).for_each(|i| triangles[i].push(t));
        }
        Some(Drawn { color: paint.color, tiles, boxes, bars, triangles, sheet })
    }
}

fn corners(sheet: &Sheet, t: &[u32; 3], to: &Place) -> [[f64; 2]; 3] {
    t.map(|i| to.point(sheet.vertices[i as usize].at))
}

/// The bands that rows from `low` to `high` lie in.
fn of_bands(low: f64, high: f64, bands: usize) -> Range<usize> {
    let band = |y: f64| (y / BAND as f64).floor().clamp(-1.0, bands as f64) as i64;
    let (first, last) = (band(low).max(0), band(high).min(bands as i64 - 1));
    first as usize..(last + 1).max(first) as usize
}

/// The numbers `n` from 0 to below `count` for which `n + shift` lies from `low` to `high`.
fn between(low: f64, high: f64, shift: f64, count: usize) -> Range<usize> {
    let first = (low - shift).ceil().clamp(0.0, count as f64) as usize;
    let end = ((high - shift).floor() + 1.0).clamp(0.0, count as f64) as usize;
    first..end.max(first)
}

/// A bar in pixels.
struct Rod {
    center: [f64; 2],
    /// Along it, of length 1.
    x: [f64; 2],
    half: [f64; 2],
    radius: f64,
    /// Bars thinner than a pixel get fainter instead of wider.
    full: f64,
}

impl Rod {
    fn new(b: &Bar, to: &Place, fades: bool) -> Rod {
        let scale = to.scale[1];
        let axis = to.way(b.along);
        let length = axis[0].hypot(axis[1]);
        let x = if length > 0.0 { axis.map(|v| v / length) } else { [1.0, 0.0] };
        let more = (to.thinnest * 0.5 - f64::from(b.across) * scale).max(0.0);
        let half = [length + more, f64::from(b.across) * scale + more];
        let thin = half[0].min(half[1]);
        let full = (2.0 * thin).min(1.0) / (thin + 0.5).min(1.0);
        let seen = (f64::from(b.across) * scale / to.thinnest * 8.0 - 1.0).clamp(0.0, 1.0);
        let full = if fades { full * seen } else { full };
        Rod { center: to.point(b.center), x, half, radius: f64::from(b.radius) * scale + more, full }
    }

    /// How much of the pixel around a point it covers, 0 to 1.
    fn covers(&self, at: [f64; 2]) -> f64 {
        let q = [0, 1].map(|i| at[i].abs() - (self.half[i] - self.radius));
        let outside = if q[0] > 0.0 && q[1] > 0.0 { q[0].hypot(q[1]) } else { q[0].max(q[1]).max(0.0) };
        let distance = outside + q[0].max(q[1]).min(0.0) - self.radius;
        (0.5 - distance).clamp(0.0, 1.0) * self.full
    }
}

/// A band of a layer.
struct Area<'a> {
    width: usize,
    top: usize,
    cover: &'a mut [Cover],
}

impl Area<'_> {
    fn bar(&mut self, b: &Rod) {
        let [ax, ay] = b.x;
        for (row, line) in self.cover.chunks_exact_mut(self.width).enumerate() {
            let y = (self.top + row) as f64 + 0.5 - b.center[1];
            // Where this row crosses the box, with a pixel of room for the soft edge.
            let (mut low, mut high) = (f64::MIN, f64::MAX);
            for (step, start, half) in [(ax, y * ay, b.half[0] + 1.0), (-ay, y * ax, b.half[1] + 1.0)] {
                if step.abs() > 1e-12 {
                    let ends = [(-half - start) / step, (half - start) / step];
                    (low, high) = (low.max(ends[0].min(ends[1])), high.min(ends[0].max(ends[1])));
                } else if start.abs() > half {
                    high = f64::MIN;
                }
            }
            for column in between(low + b.center[0], high + b.center[0], 0.5, self.width) {
                let x = column as f64 + 0.5 - b.center[0];
                let new = (b.covers([x * ax + y * ay, y * ax - x * ay]) * 255.0).round() as u8;
                line[column].iter_mut().for_each(|c| *c = new.max(*c));
            }
        }
    }

    fn triangle(&mut self, p: [[f64; 2]; 3]) {
        // The lower end first, so that triangles that share an edge find the same points on it.
        let edges = [[p[0], p[1]], [p[1], p[2]], [p[2], p[0]]]
            .map(|[a, b]| if (a[1], a[0]) <= (b[1], b[0]) { [a, b] } else { [b, a] });
        let low = p[0][1].min(p[1][1]).min(p[2][1]) - self.top as f64;
        let high = p[0][1].max(p[1][1]).max(p[2][1]) - self.top as f64;
        let rows = self.cover.len() / self.width;
        for (n, [sx, sy]) in SAMPLES.into_iter().enumerate() {
            for row in between(low, high, sy, rows) {
                let y = (self.top + row) as f64 + sy;
                let (mut left, mut right) = (f64::MAX, f64::MIN);
                for [a, b] in edges.iter().filter(|[a, b]| a[1] <= y && y <= b[1] && a[1] < b[1]) {
                    let x = a[0] + (b[0] - a[0]) * ((y - a[1]) / (b[1] - a[1]));
                    (left, right) = (left.min(x), right.max(x));
                }
                let columns = between(left, right, sx, self.width);
                let line = &mut self.cover[row * self.width..][..self.width];
                line[columns].iter_mut().for_each(|c| c[n] = 255);
            }
        }
    }
}

/// A picture that is part of the design.
struct Shown {
    center: [f64; 2],
    /// From a way in pixels to one in the picture, whose size is 1.
    across: [f64; 2],
    down: [f64; 2],
    /// Half of its size on screen.
    half: [f64; 2],
    opacity: f32,
    /// The two sizes of it closest to the one on screen, and how far it is to the second.
    levels: [Level; 2],
    far: f32,
}

impl Shown {
    fn new(t: &Tile, to: &Place) -> Option<Shown> {
        let (a, d) = (to.way(t.across), to.way(t.down));
        let det = a[0] * d[1] - a[1] * d[0];
        if det.abs() < 1e-9 {
            return None;
        }
        let across = [d[1] / det / 2.0, -d[0] / det / 2.0];
        let down = [-a[1] / det / 2.0, a[0] / det / 2.0];
        let mut level = Level::new(&t.picture)?;
        // How many of its pixels one step on screen passes.
        let step = |i: usize| (across[i] * f64::from(level.width)).hypot(down[i] * f64::from(level.height));
        let last = f64::from(level.width.max(level.height).ilog2());
        let wanted = step(0).max(step(1)).max(1e-9).log2().clamp(0.0, last);
        for _ in 0..wanted as u32 {
            level = level.half();
        }
        Some(Shown {
            center: to.point(t.center),
            across,
            down,
            half: [a[0].abs() + d[0].abs(), a[1].abs() + d[1].abs()],
            opacity: t.opacity,
            far: wanted.fract() as f32,
            levels: [level.half(), level],
        })
    }

    fn draw(&self, to: &Place, top: usize, opacity: f32, colors: &mut [[f32; 4]]) {
        let part = |i: usize, from: usize, count: usize| {
            let middle = self.center[i] - from as f64;
            between(middle - self.half[i], middle + self.half[i], 0.5, count)
        };
        let columns = part(0, 0, to.width);
        for row in part(1, top, colors.len() / to.width) {
            let y = (top + row) as f64 + 0.5 - self.center[1];
            for column in columns.clone() {
                let x = column as f64 + 0.5 - self.center[0];
                let at = [self.across, self.down].map(|w| x * w[0] + y * w[1] + 0.5);
                if at.iter().any(|v| !(0.0..1.0).contains(v)) {
                    continue;
                }
                let [small, large] = [0, 1].map(|i| self.levels[i].at(at));
                let mix = |i: usize| (large[i] + (small[i] - large[i]) * self.far) * self.opacity * opacity;
                lay_over(&mut colors[row * to.width + column], [0, 1, 2, 3].map(mix));
            }
        }
    }
}
