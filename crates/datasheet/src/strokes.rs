//! Words that a drawing writes with lines instead of letters, as drawing programs do.
//!
//! Lines that touch become one shape. Shapes beside each other become a row, and the row that all
//! its shapes fit best tells how high its letters are. What no letter fits stays in the word as an
//! unknown sign, so that a number is never read with a digit missing.

use crate::page::{Page, Stroke, Word};
use kurbo::{Point, Rect};
use std::collections::HashMap;
use std::sync::OnceLock;

/// How high a capital letter is in the table of letters.
const HIGH: f64 = 21.0;
/// The space between two points that are compared, as a part of the height of a capital letter.
const STEP: f64 = 0.05;
/// A letter that is further off than this is none.
const OFF: f64 = 0.115;
/// A sign that no letter fits.
const UNKNOWN: char = '\u{fffd}';

struct Letter {
    sign: char,
    points: Vec<Point>,
    room: Rect,
}

/// Points all along lines, no further apart than `step`.
fn along<'a>(lines: impl Iterator<Item = &'a [Point]>, step: f64) -> Vec<Point> {
    let mut out = Vec::new();
    for line in lines {
        out.extend(line.first());
        for pair in line.windows(2) {
            let count = ((pair[1] - pair[0]).hypot() / step).ceil().max(1.0);
            out.extend((1..=count as usize).map(|i| pair[0].lerp(pair[1], i as f64 / count)));
        }
    }
    out
}

fn room(points: &[Point]) -> Rect {
    let first = points.first().copied().unwrap_or_default();
    points.iter().fold(Rect::from_points(first, first), |r, p| r.union_pt(*p))
}

/// All letters, one capital letter high, down like a page and with the line they stand on at 0.
fn letters() -> &'static [Letter] {
    static ALL: OnceLock<Vec<Letter>> = OnceLock::new();
    let read = |line: &str| {
        let (sign, lines) = line.split_once(' ')?;
        let point = |p: &str| {
            let (x, y) = p.split_once(',')?;
            Some(Point::new(x.parse::<f64>().ok()? / HIGH, -y.parse::<f64>().ok()? / HIGH))
        };
        let lines: Option<Vec<Vec<Point>>> =
            lines.split('/').map(|l| l.split(' ').map(point).collect()).collect();
        let points = along(lines?.iter().map(Vec::as_slice), STEP);
        Some(Letter { sign: sign.chars().next()?, room: room(&points), points })
    };
    ALL.get_or_init(|| {
        include_str!("strokes.txt").lines().skip(1).filter_map(read).collect()
    })
}

/// Lines that touch.
#[derive(Clone, Debug)]
struct Shape {
    lines: Vec<Vec<Point>>,
    room: Rect,
}

/// The page seen after so many quarter turns, as [`Word`] has it.
fn turned(p: Point, turns: u8) -> Point {
    match turns {
        0 => p,
        1 => Point::new(-p.y, p.x),
        2 => Point::new(-p.x, -p.y),
        _ => Point::new(p.y, -p.x),
    }
}

fn is_near(p: Point, a: Point, b: Point, far: f64) -> bool {
    let (along, to) = (b - a, p - a);
    let long = along.hypot2();
    let t = if long > 0.0 { (to.dot(along) / long).clamp(0.0, 1.0) } else { 0.0 };
    (to - along * t).hypot2() < far * far
}

/// Whether a line ends on the other one, or crosses it.
fn touch(a: &[Point], b: &[Point]) -> bool {
    const FAR: f64 = 0.12;
    let ends = |a: &[Point], b: &[Point]| {
        a.iter().any(|p| b.windows(2).any(|w| is_near(*p, w[0], w[1], FAR)))
    };
    let side = |a: Point, b: Point, p: Point| (b - a).cross(p - a);
    let cross = |v: &[Point], w: &[Point]| {
        side(v[0], v[1], w[0]) * side(v[0], v[1], w[1]) < 0.0
            && side(w[0], w[1], v[0]) * side(w[0], w[1], v[1]) < 0.0
    };
    ends(a, b) || ends(b, a) || a.windows(2).any(|v| b.windows(2).any(|w| cross(v, w)))
}

/// All shapes that can be letters.
fn shapes(strokes: &[Stroke]) -> Vec<Shape> {
    const CELL: f64 = 6.0;
    let lines: Vec<(&[Point], Rect)> = strokes
        .iter()
        .filter(|s| !s.is_filled)
        .map(|s| (s.points.as_slice(), room(&s.points)))
        .collect();
    let mut first: Vec<usize> = (0..lines.len()).collect();
    fn root(first: &mut [usize], mut i: usize) -> usize {
        while first[i] != i {
            first[i] = first[first[i]];
            i = first[i];
        }
        i
    }
    let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, (line, area)) in lines.iter().enumerate() {
        let area = area.inflate(0.12, 0.12);
        let cell = |v: f64| (v / CELL).floor() as i32;
        for x in cell(area.x0)..=cell(area.x1) {
            for y in cell(area.y0)..=cell(area.y1) {
                let there = cells.entry((x, y)).or_default();
                for &o in there.iter() {
                    let (a, b) = (root(&mut first, i), root(&mut first, o));
                    if a != b && area.overlaps(lines[o].1.inflate(0.12, 0.12)) && touch(line, lines[o].0) {
                        first[a] = b;
                    }
                }
                there.push(i);
            }
        }
    }
    let mut all: HashMap<usize, Shape> = HashMap::new();
    for (i, (line, area)) in lines.iter().enumerate() {
        let shape = all
            .entry(root(&mut first, i))
            .or_insert_with(|| Shape { lines: Vec::new(), room: *area });
        shape.lines.push(line.to_vec());
        shape.room = shape.room.union(*area);
    }
    let mut out: Vec<Shape> = all.into_values().collect();
    out.retain(|s| s.room.width().max(s.room.height()) < 24.0);
    out.sort_by(|a, b| a.room.x0.total_cmp(&b.room.x0).then(a.room.y0.total_cmp(&b.room.y0)));
    out
}

/// How far two shapes are apart, both ways.
fn apart(a: &[Point], b: &[Point], limit: f64) -> f64 {
    let one = |a: &[Point], b: &[Point]| {
        let (mut sum, mut most) = (0.0, 0.0f64);
        for p in a {
            let near = b.iter().map(|q| (*p - *q).hypot2()).fold(f64::MAX, f64::min).sqrt();
            sum += near;
            most = most.max(near);
            if sum > 2.0 * limit * a.len() as f64 {
                return f64::MAX;
            }
        }
        sum / a.len() as f64 + 0.25 * most
    };
    one(a, b).max(one(b, a))
}

/// The letter that fits best, and how far it is off. `points` are one capital letter high.
fn best(points: &[Point]) -> (char, f64) {
    let area = room(points);
    let mut out = (UNKNOWN, OFF);
    for l in letters() {
        let off = (l.room.y0 - area.y0).abs().max((l.room.y1 - area.y1).abs());
        if off > 0.16 {
            continue;
        }
        let (wide, own) = (area.width(), l.room.width());
        // Fonts are not all as wide.
        let (scale, strain) = if own > 0.25 && wide > 0.15 {
            (own / wide, (own / wide).ln().abs())
        } else {
            (1.0, 3.0 * (own - wide).abs())
        };
        if strain > 0.55 {
            continue;
        }
        let (from, to) = (area.center().x, l.room.center().x);
        let moved: Vec<Point> =
            points.iter().map(|p| Point::new((p.x - from) * scale + to, p.y)).collect();
        let off = apart(&moved, &l.points, out.1) + 0.05 * strain;
        if off < out.1 {
            out = (l.sign, off);
        }
    }
    out
}

/// Shapes that stand over each other are one sign: `i`, `=`, `±`.
fn signs(row: &[&Shape]) -> Vec<(Rect, Vec<Vec<Point>>)> {
    let mut out: Vec<(Rect, Vec<Vec<Point>>)> = Vec::new();
    for s in row {
        if let Some((area, lines)) = out.last_mut() {
            let common = area.x1.min(s.room.x1) - area.x0.max(s.room.x0);
            let small = area.width().min(s.room.width());
            if common > 0.6 * small - 0.02 * area.height().max(s.room.height()) {
                *area = area.union(s.room);
                lines.extend(s.lines.iter().cloned());
                continue;
            }
        }
        out.push((s.room, s.lines.clone()));
    }
    out
}

/// What a row says when its capital letters are so high and stand there.
fn say(row: &[(Rect, Vec<Vec<Point>>)], size: f64, base: f64) -> (Vec<(char, f64)>, f64) {
    let mut sum = 0.0;
    let all: Vec<(char, f64)> = row
        .iter()
        .map(|(_, lines)| {
            let mut points = along(lines.iter().map(Vec::as_slice), STEP * size);
            points.iter_mut().for_each(|p| *p = Point::new(p.x / size, (p.y - base) / size));
            let found = best(&points);
            sum += if found.0 == UNKNOWN { 2.0 * OFF } else { found.1 };
            found
        })
        .collect();
    let count = all.len() as f64;
    (all, sum / count)
}

/// Rows of shapes beside each other.
fn rows(shapes: &[Shape]) -> Vec<Vec<&Shape>> {
    let mut is_taken = vec![false; shapes.len()];
    let mut order: Vec<usize> = (0..shapes.len()).collect();
    // High ones first: they tell the size.
    order.sort_by(|a, b| shapes[*b].room.height().total_cmp(&shapes[*a].room.height()).then(a.cmp(b)));
    let mut out = Vec::new();
    for start in order {
        let high = shapes[start].room.height();
        if is_taken[start] || !(1.5..16.0).contains(&high) || shapes[start].room.width() > 1.6 * high {
            continue;
        }
        is_taken[start] = true;
        let mut all = vec![start];
        let mut area = shapes[start].room;
        let (top, low) = (area.y0 - 0.3 * high, area.y1 + 0.35 * high);
        let mut find = |area: Rect, is_right: bool| {
            let near = |i: &usize| {
                let r = shapes[*i].room;
                let gap = if is_right { r.x0 - area.x1 } else { area.x0 - r.x1 };
                !is_taken[*i]
                    && r.y0 > top
                    && r.y1 < low
                    && r.width() < 1.6 * high
                    && (-0.6 * high..0.65 * high).contains(&gap)
            };
            let from = shapes.partition_point(|s| s.room.x0 < area.x0 - 3.0 * high);
            let last = shapes.partition_point(|s| s.room.x0 < area.x1 + 0.7 * high);
            let found = (from..last).filter(near).min_by(|a, b| {
                let far = |i: usize| (shapes[i].room.center().x - area.center().x).abs();
                far(*a).total_cmp(&far(*b))
            });
            found.inspect(|i| is_taken[*i] = true)
        };
        for is_right in [true, false] {
            while let Some(next) = find(area, is_right) {
                area = area.union(shapes[next].room);
                all.push(next);
            }
        }
        all.sort_unstable();
        out.push(all.into_iter().map(|i| &shapes[i]).collect());
    }
    out
}

/// All words that are drawn with lines.
pub fn words(page: &Page) -> Vec<Word> {
    let mut out: Vec<(Word, f64)> = Vec::new();
    for turns in [0, 1, 3] {
        let strokes: Vec<Stroke> = page
            .strokes
            .iter()
            .filter(|s| !s.is_filled)
            .map(|s| Stroke {
                points: s.points.iter().map(|p| turned(*p, turns)).collect(),
                is_filled: false,
            })
            .collect();
        for row in rows(&shapes(&strokes)) {
            let row = signs(&row);
            let area = row.iter().map(|s| s.0).reduce(|a, b| a.union(b)).unwrap_or_default();
            let high = area.height();
            let mut found: Option<(Vec<(char, f64)>, f64, f64, f64)> = None;
            // The highest and the lowest sign can be capital letters, small ones, or go below the line.
            for (over, under) in [(1.0, 0.0), (14.0 / HIGH, 0.0), (1.0, 7.0 / HIGH), (14.0 / HIGH, 7.0 / HIGH), (1.0, 4.0 / HIGH), (18.0 / 21.0, 0.0)] {
                let size = high / (over + under);
                let base = area.y1 - under * size;
                let (signs, off) = say(&row, size, base);
                // Most rows have capital letters or digits.
                let off = off + if over == 1.0 && under == 0.0 { 0.0 } else { 0.01 };
                if found.as_ref().is_none_or(|f| off < f.1) {
                    found = Some((signs, off, size, base));
                }
            }
            let Some((signs, off, size, base)) = found else { continue };
            let known = signs.iter().filter(|s| s.0 != UNKNOWN).count();
            if known * 2 <= signs.len() {
                continue;
            }
            // A wide space, and a digit whose point was not found, end a word.
            let mut at = 0;
            while at < row.len() {
                let mut end = at + 1;
                while end < row.len() && row[end].0.x0 - row[end - 1].0.x1 < 0.6 * size {
                    end += 1;
                }
                let text: String = signs[at..end].iter().map(|s| s.0).collect();
                // Lone lines belong to the drawing.
                if text.chars().all(|c| "I/l-|".contains(c)) {
                    at = end;
                    continue;
                }
                let word = Word {
                    text: in_context(&text),
                    from: row[at].0.x0,
                    to: row[end - 1].0.x1,
                    base,
                    size: size / 0.72,
                    turns,
                    has_bar: false,
                };
                out.push((word, off + 0.06 / signs.len() as f64 + if turns == 0 { 0.0 } else { 0.01 }));
                at = end;
            }
        }
    }
    // The same lines, read the other way round.
    let rooms: Vec<(Rect, f64)> = out.iter().map(|(w, off)| (w.area(), *off)).collect();
    let is_best = |i: usize| {
        rooms.iter().enumerate().all(|(j, (r, off))| {
            let same = rooms[i].0.intersect(*r);
            let is_same = same.width() > 0.0
                && same.height() > 0.0
                && same.area() > 0.3 * rooms[i].0.area().min(r.area());
            !is_same || out[j].0.turns == out[i].0.turns || *off > rooms[i].1
        })
    };
    let keep: Vec<bool> = (0..out.len()).map(is_best).collect();
    let mut keep = keep.into_iter();
    out.retain(|_| keep.next().unwrap_or_default());
    out.into_iter().map(|w| w.0).collect()
}

/// Letters that look alike, by what stands beside them.
fn in_context(text: &str) -> String {
    let is_digit = |c: char| c.is_ascii_digit();
    // `0` alone, or with another digit.
    let digits = text.chars().filter(|c| is_digit(*c) && *c != '0').count();
    let is_number = text.chars().all(|c| is_digit(c) || "Oo.,±+-".contains(c));
    if is_number && (digits > 0 || text.contains(['.', ','])) {
        return text.replace(['O', 'o'], "0");
    }
    let is_small = text.chars().any(|c| c.is_lowercase() && !"xolz".contains(c));
    let all: Vec<char> = text.chars().collect();
    let one = |(i, c): (usize, &char)| match c {
        'I' if is_small && i > 0 => 'l',
        '0' if digits == 0 && all.iter().filter(|c| c.is_alphabetic()).count() > 1 => 'O',
        c => *c,
    };
    all.iter().enumerate().map(one).collect()
}

/// Whether these are the words of a drawing with sizes, and not lines that look like letters.
pub(crate) fn is_text(words: &[Word]) -> bool {
    const USUAL: [&str; 20] = [
        "MIN", "MAX", "NOM", "MIN.", "MAX.", "NOM.", "DIM", "VIEW", "TOP", "SIDE", "BOTTOM", "END",
        "NOTES", "NOTES:", "MILLIMETERS", "DIMENSIONS", "SEATING", "PLANE", "PITCH", "REF",
    ];
    let mut found: Vec<&str> = USUAL
        .into_iter()
        .filter(|u| words.iter().any(|w| w.text.eq_ignore_ascii_case(u)))
        .collect();
    found.dedup_by(|a, b| a.trim_end_matches(['.', ':']) == b.trim_end_matches(['.', ':']));
    found.len() > 1
}
