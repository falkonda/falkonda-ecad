//! The drawing for the board house.

use crate::facts::{self, About, mm, of};
use crate::sheet::{Area, GAP, HAIR, LETTER, P2, PAPERS, Scale, Sheet, THICK, THIN, room};
use crate::table::{Notes, Table};
use ecad_board::{Board, Geometry, Layer, PadKind};
use ecad_geom::{Pt, Rect, Vec2};
use ecad_scene::{Canvas, Stand};

/// The narrowest column for the notes.
const COLUMN: f64 = 100.0;
/// Round the board, for its sizes.
const AROUND: f64 = 16.0;
/// More holes than this without copper, and only the first are in the table.
const MOST: usize = 30;

/// The line along a drawing.
pub fn lines(g: &Geometry) -> Vec<Pt> {
    let (mut points, is_closed) = ecad_scene::path(g);
    if is_closed {
        points.extend(points.first().copied());
    }
    points
}

/// The lines on `Edge.Cuts`, also those inside of footprints.
pub fn edge(board: &Board) -> Vec<Vec<Pt>> {
    let shapes = board.shapes.iter().chain(board.footprints.iter().flat_map(|f| &f.shapes));
    shapes.filter(|s| s.layers.contains(Layer::EDGE)).map(|s| lines(&s.geometry)).collect()
}

/// From the board to the paper.
#[derive(Clone, Copy)]
pub struct View {
    pub scale: f64,
    /// Middle of the board, in nanometres.
    pub from: Vec2,
    /// Where that lies on the paper.
    pub to: P2,
    /// Seen from the back.
    pub is_back: bool,
}

impl View {
    pub fn new(bounds: Rect, scale: Scale, to: P2, is_back: bool) -> View {
        let from = (bounds.min.vec() + bounds.max.vec()).scaled(0.5);
        View { scale: scale.factor(), from, to, is_back }
    }

    pub fn at(&self, p: Vec2) -> P2 {
        let d = (p - self.from).scaled(self.scale / 1e6);
        [self.to[0] + if self.is_back { -d.x } else { d.x }, self.to[1] + d.y]
    }

    pub fn all(&self, points: &[Pt]) -> Vec<P2> {
        points.iter().map(|p| self.at(p.vec())).collect()
    }
}

/// Where the board lies in the file. A box around everything if it has no edge yet.
pub fn bounds(board: &Board, edge: &[Vec<Pt>]) -> Rect {
    let all = Rect::of(edge.iter().flatten().copied());
    if !all.is_empty() {
        return all;
    }
    let pads = board.footprints.iter().flat_map(|f| &f.pads).map(|p| p.position);
    let ends = board.tracks.iter().flat_map(|t| [t.start, t.end]);
    let all = Rect::of(pads.chain(ends).chain(board.vias.iter().map(|v| v.position)));
    if all.is_empty() { Rect::of([Pt { x: 0, y: 0 }, Pt { x: 10_000_000, y: 10_000_000 }]) } else { all }
}

pub fn size(r: Rect) -> P2 {
    let (w, h) = r.size();
    [w as f64 / 1e6, h as f64 / 1e6]
}

/// Holes for screws and pins, with their names on the drawing, from the lower left corner.
struct Screw {
    name: String,
    at: Pt,
    diameter: i32,
}

fn screws(board: &Board) -> Vec<Screw> {
    let mut out = Vec::new();
    for f in &board.footprints {
        let is_mount = f.lib_id.contains("MountingHole");
        for p in &f.pads {
            let Some(d) = p.drill.filter(|d| !d.slot) else { continue };
            if p.kind == PadKind::Mechanical || (is_mount && d.size.x >= 1_500_000) {
                out.push(Screw { name: String::new(), at: p.position, diameter: d.size.x });
            }
        }
    }
    out.sort_by_key(|s| (std::cmp::Reverse(s.diameter), s.at.y, s.at.x));
    out.dedup_by_key(|s| (s.at, s.diameter));
    // A letter for each size, and a number.
    let (mut letter, mut number, mut last) = (0u8, 0, None);
    for s in &mut out {
        if last.is_some_and(|d| d != s.diameter) {
            letter = (letter + 1).min(25);
            number = 0;
        }
        (last, number) = (Some(s.diameter), number + 1);
        s.name = format!("{}{number}", char::from(b'A' + letter));
    }
    out
}

pub fn draw(board: &Board, about: &About, count: usize) -> Sheet {
    let edge = edge(board);
    let bounds = bounds(board, &edge);
    let real = size(bounds);
    let (layers, is_chosen) = facts::layers(board);
    let screws = screws(board);
    let mut tables = vec![layers];
    tables.extend(facts::holes(board));
    if !screws.is_empty() {
        let row = |s: &Screw| {
            let (x, y) = (of(s.at.x) - of(bounds.min.x), of(bounds.max.y) - of(s.at.y));
            vec![s.name.clone(), mm(x), mm(y), mm(of(s.diameter))]
        };
        let more = screws.len().saturating_sub(MOST);
        let title = "Mounting holes and pins, from the lower left corner".to_owned();
        let title = if more > 0 { format!("{title}; {more} more are not listed") } else { title };
        let rows = screws.iter().take(MOST).map(row).collect();
        tables.push(Table { title, head: vec!["Name", "X", "Y", "Diameter"], rows });
    }
    let notes = Notes(facts::notes(board, (!edge.is_empty()).then_some(real), is_chosen));
    let (mut s, v) = laid("Board, seen from the front", about, bounds, &tables, &notes, [1, count]);
    for line in &edge {
        s.canvas.line(&v.all(line), THICK);
    }
    holes(&mut s, board, &v);
    for hole in &screws {
        let at = v.at(hole.at.vec());
        let r = of(hole.diameter) * v.scale / 2.0;
        s.canvas.text(&hole.name, [at[0] + r + 1.2, at[1] - r - 0.6], Stand::left(LETTER));
    }
    if !edge.is_empty() {
        sizes(&mut s, &v, bounds);
    }
    s
}

/// How large the board is, and where its lower left corner is.
pub fn sizes(s: &mut Sheet, v: &View, bounds: Rect) {
    let real = size(bounds);
    let (a, b) = (v.at(bounds.min.vec()), v.at(bounds.max.vec()));
    s.measure([a[0], b[1]], b, AROUND * 0.6, &mm(real[0]));
    s.measure(a, [a[0], b[1]], AROUND * 0.6, &mm(real[1]));
    s.canvas.circle([a[0], b[1]], 1.2, THIN);
    s.canvas.text("0", [a[0] - 3.4, b[1] + 3.2], Stand::left(LETTER));
}

/// A sheet with its tables and notes on the right and room for the board on the left.
pub fn laid(title: &str, about: &About, bounds: Rect, tables: &[Table], notes: &Notes, number: [usize; 2]) -> (Sheet, View) {
    let real = size(bounds);
    // The smallest paper on which the board is not smaller than in life, and all else has room.
    let width = tables.iter().map(|t| t.size()[0]).fold(COLUMN, f64::max);
    let fit = |paper: P2, columns: usize| {
        let mut left = room(paper);
        // The first is the one on the right.
        let mut strips: Vec<Area> = (0..columns).map(|_| left.cut_right(width)).collect();
        strips.reverse();
        let [w, h] = left.size();
        let places = places(tables, notes, &strips, width)?;
        (w > 60.0 && h > 40.0).then_some((left, places))
    };
    let view = |left: Area| [left.size()[0] - 2.0 * AROUND, left.size()[1] - 2.0 * AROUND];
    let all = || PAPERS.iter().flat_map(|p| [1, 2, 3].map(|n| (*p, n)));
    // A small board is easier to read when it is drawn larger, but that is no reason for a huge sheet.
    let on = |large: f64, papers: usize| {
        all().filter(|(p, _)| PAPERS[..papers].contains(p)).find_map(|(p, n)| {
            let (left, places) = fit(p.1, n)?;
            let scale = Scale::fitting(real, view(left), 5.0);
            let is_large = scale.factor() >= 5.0 || real[0].max(real[1]) * scale.factor() >= large;
            (scale.factor() >= 1.0 && is_large).then_some((p, left, places, scale))
        })
    };
    let good = on(110.0, 3).or_else(|| on(0.0, PAPERS.len()));
    let (paper, left, places, scale) = good
        .or_else(|| {
            // It is larger than any paper.
            let (left, places) = [3, 2, 1].iter().rev().find_map(|n| fit(PAPERS[4].1, *n))?;
            Some((PAPERS[4], left, places, Scale::fitting(real, view(left), 5.0)))
        })
        .unwrap_or_else(|| {
            let left = room(PAPERS[4].1);
            (PAPERS[4], left, Vec::new(), Scale::fitting(real, view(left), 5.0))
        });

    let mut s = Sheet::new(paper, title, about, scale, number);
    let middle = left.middle();
    let v = View::new(bounds, scale, [middle[0] + AROUND / 4.0, middle[1] - AROUND / 4.0], false);
    for (i, at) in places.iter().enumerate() {
        match tables.get(i) {
            Some(t) => t.draw(&mut s, *at),
            None => notes.draw(&mut s, *at, width),
        }
    }
    (s, v)
}

/// Upper left corners of the tables and then of the notes, from the top of each strip.
fn places(tables: &[Table], notes: &Notes, strips: &[Area], width: f64) -> Option<Vec<P2>> {
    let mut out = Vec::new();
    let mut strips = strips.iter();
    let mut now = *strips.next()?;
    let heights = tables.iter().map(|t| t.size()[1]).chain([notes.height(width)]);
    for height in heights {
        while now.size()[1] < height {
            now = *strips.next()?;
        }
        out.push(now.min);
        now.min[1] += height + GAP / 2.0;
    }
    Some(out)
}

/// Every hole in its size, with a cross on those from two millimetres on.
fn holes(s: &mut Sheet, board: &Board, v: &View) {
    for run in ecad_fab::drill_runs(board) {
        for tool in &run.tools {
            let r = of(tool.diameter) * v.scale / 2.0;
            for (a, b) in &tool.holes {
                let (p, q) = (v.at(a.vec()), v.at(b.vec()));
                if a == b {
                    s.canvas.circle(p, r, if r < 0.6 { HAIR } else { THIN });
                } else {
                    slot(&mut s.canvas, p, q, r);
                }
                if tool.diameter >= 2_000_000 {
                    let m = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
                    let l = r + 1.5;
                    s.canvas.line(&[[m[0] - l, m[1]], [m[0] + l, m[1]]], HAIR);
                    s.canvas.line(&[[m[0], m[1] - l], [m[0], m[1] + l]], HAIR);
                }
            }
        }
    }
}

fn slot(c: &mut Canvas, a: P2, b: P2, r: f64) {
    let start = (b[1] - a[1]).atan2(b[0] - a[0]) + std::f64::consts::FRAC_PI_2;
    let half = |m: P2, from: f64| {
        (0..=12).map(move |i| {
            let (sin, cos) = (from + std::f64::consts::PI * f64::from(i) / 12.0).sin_cos();
            [m[0] + r * cos, m[1] + r * sin]
        })
    };
    let ring: Vec<P2> = half(a, start).chain(half(b, start + std::f64::consts::PI)).collect();
    c.ring(&ring, THIN);
}
