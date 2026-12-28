//! Reads the sizes of packages out of drawings that have them at their arrows. What each number
//! means follows from the view it is in, from how many times it is there (`10X 0.25`), and from
//! what fits together at all.

use crate::page::{Page, Word};
use crate::pinout::phrases;
use ecad_package::{Form, Size};
use kurbo::Point;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum View {
    Top,
    Bottom,
    Side,
    Detail,
    /// The pads that the maker recommends.
    Land,
}

/// A number at an arrow.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Label {
    size: Size,
    /// `10X` before it.
    times: Option<u32>,
    /// It has limits of its own.
    has_limits: bool,
    is_max: bool,
    /// `REF` or in brackets.
    is_only_told: bool,
    is_square: bool,
    /// Whether an inch size follows in brackets.
    has_inch: bool,
    at: Point,
    from: f64,
    height: f64,
    view: Option<View>,
}

/// The number at the start of a text, and what follows.
fn start(text: &str) -> Option<(f64, &str)> {
    let text = text.trim_start();
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    Some((text[..end].trim_end_matches('.').parse().ok()?, &text[end..]))
}

fn parse(w: &Word) -> Option<Label> {
    // `(.118 ±.004)` is the line above once more in inches.
    if w.text.starts_with("(.") {
        return None;
    }
    let mut text = w.text.trim().replace(',', ".");
    // Some drawings have a space at the point: `0 .80`, `10X 0 . 30`.
    for (from, to) in [(" .", "."), (". ", "."), ("+/-", "±"), ("\u{2212}", "-"), ("\u{2013}", "-")]
    {
        text = text.replace(from, to);
    }
    let whole = text.to_uppercase();
    // Notes and names of drawings have numbers too.
    let mut words = whole.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty());
    let known = ["X", "MAX", "MIN", "BSC", "REF", "TYP", "NOM", "SQ", "EXP", "DAP", "MM", "BASIC"];
    if !words.all(|w| known.contains(&w)) {
        return None;
    }
    let is_only_told = whole.contains("REF") || whole.starts_with('(');
    let inner = text.trim_start_matches(['(', '□', ' ']).trim_end_matches(')');
    let upper = inner.to_uppercase();
    let mut rest = inner;
    let mut times = None;
    if let Some(at) = upper.find('X')
        && at < 5
        && let Ok(n) = upper[..at].trim().parse::<u32>()
    {
        times = Some(n);
        rest = inner[at + 1..].trim_start_matches([' ', '(']);
    }
    let rest = rest.trim_start_matches(|c: char| c.is_alphabetic() || " .□".contains(c));
    let (value, rest) = start(rest)?;
    let has_point = inner.split('.').skip(1).any(|t| t.starts_with(|c: char| c.is_ascii_digit()));
    if !has_point || !(0.0..60.0).contains(&value) {
        return None;
    }
    let after = rest.trim_start();
    let mut size = Size::exact(value);
    let mut has_limits = false;
    let mut has_inch = false;
    if let Some(t) = after.strip_prefix('±') {
        size = Size::within(value, start(t)?.0);
        has_limits = true;
    } else if let Some(t) = after.strip_prefix('+') {
        let (more, t) = start(t)?;
        let less = t.trim_start_matches([' ', '/', '-']);
        size = Size::new(value - start(less).map_or(more, |l| l.0), value, value + more);
        has_limits = true;
    } else if let Some(t) = after.strip_prefix('-') {
        let (other, _) = start(t)?;
        if other > value {
            size = Size::between(value, other);
            has_limits = true;
        }
    } else if let Some(t) = after.strip_prefix('(').filter(|t| start(t).is_some()) {
        let inch = start(t)?.0;
        if (inch * 25.4 - value).abs() > 0.03 + 0.02 * value {
            return None;
        }
        has_inch = true;
    } else if after.contains('°') {
        return None;
    }
    if !size.is_real() || size.max <= 0.0 {
        return None;
    }
    Some(Label {
        size,
        times,
        has_limits,
        is_max: upper.contains("MAX"),
        is_only_told,
        is_square: upper.contains("SQ") || w.text.contains('□'),
        has_inch,
        at: w.middle(),
        from: w.from,
        height: w.size,
        view: None,
    })
}

/// The captions of the views: they stand below them.
fn captions(phrases: &[Word]) -> Vec<(Point, View)> {
    let all = phrases.iter().filter_map(|p| {
        let t = p.text.to_uppercase();
        let is_land =
            ["LAND PATTERN", "FOOTPRINT", "SOLDER PAD"].iter().any(|w| t.contains(w));
        let view = if is_land {
            View::Land
        } else if t.contains("BOTTOM VIEW") {
            View::Bottom
        } else if t.contains("TOP VIEW") {
            View::Top
        } else if t.contains("SIDE VIEW") || t.contains("END VIEW") || t.contains("FRONT VIEW") {
            View::Side
        } else if t.starts_with("DETAIL") {
            View::Detail
        } else {
            return None;
        };
        (p.turns == 0).then(|| (p.middle(), view))
    });
    all.collect()
}

fn labels(page: &Page) -> Vec<Label> {
    let phrases = phrases(page, &[]);
    let captions = captions(&phrases);
    let mut all: Vec<Label> = phrases.iter().filter_map(parse).collect();
    // The upper limit stands over the lower one.
    all.sort_by(|a, b| a.at.y.total_cmp(&b.at.y));
    let mut out: Vec<Label> = Vec::new();
    for l in all {
        let over = out.iter_mut().rev().find(|o| {
            (o.from - l.from).abs() < 0.8 * l.height
                && (0.8..1.75).contains(&((l.at.y - o.at.y) / l.height))
                && !o.has_limits
                && !l.has_limits
                && (o.has_inch && l.has_inch && o.size.nominal > l.size.nominal
                    || l.is_max && o.size.nominal < l.size.nominal)
        });
        if let Some(o) = over {
            let (a, b) = (o.size.nominal.min(l.size.nominal), o.size.nominal.max(l.size.nominal));
            o.size = Size::between(a, b);
            o.has_limits = true;
            o.is_max = false;
        } else {
            out.push(l);
        }
    }
    for l in &mut out {
        let below = captions.iter().filter(|(c, _)| c.y > l.at.y - 4.0);
        let near = below.min_by(|a, b| {
            let far = |c: &Point| (c.y - l.at.y) + 1.6 * (c.x - l.at.x).abs();
            far(&a.0).total_cmp(&far(&b.0))
        });
        l.view = near.map(|n| n.1);
    }
    out
}

/// `3.20`, `3.00` and `2.80` on top of each other are the limits of one size, as are `0.40` and
/// `0.25`.
fn stacked(page: &Page) -> Page {
    let mut all: Vec<Word> = phrases(page, &[]);
    let plain = |w: &Word| {
        let text = w.text.split(" (").next()?;
        let is_number = text.contains('.') && text.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        text.parse::<f64>().ok().filter(|_| is_number && w.turns == 0)
    };
    all.sort_by(|a, b| a.base.total_cmp(&b.base));
    let mut out: Vec<Word> = Vec::new();
    let mut used = vec![false; all.len()];
    for i in 0..all.len() {
        if used[i] {
            continue;
        }
        let mut stack = vec![i];
        while let Some(value) = plain(&all[stack[stack.len() - 1]]) {
            let last = &all[stack[stack.len() - 1]];
            let next = (i + 1..all.len()).find(|&j| {
                let w = &all[j];
                !used[j]
                    && (w.middle().x - last.middle().x).abs() < 0.8 * w.size
                    && (0.9..1.6).contains(&((w.base - last.base) / w.size))
                    && plain(w).is_some_and(|v| v < value && v > 0.0)
            });
            match next.filter(|_| stack.len() < 3) {
                Some(j) => stack.push(j),
                None => break,
            }
        }
        let mut word = all[i].clone();
        if stack.len() > 1 {
            let values: Vec<f64> = stack.iter().filter_map(|&j| plain(&all[j])).collect();
            let (max, min) = (values[0], values[values.len() - 1]);
            let middle = if values.len() == 3 { values[1] } else { (min + max) / 2.0 };
            let (more, less) = (max - middle, middle - min);
            word.text = format!("{middle:.4} +{more:.4}/-{less:.4}");
            stack.iter().for_each(|&j| used[j] = true);
        }
        out.push(word);
    }
    Page { words: out, ..page.clone() }
}

/// The same as [`read`] where the limits stand on top of each other.
pub fn read_stacked(
    page: &Page,
    family: &str,
    form: Form,
    pins: u32,
) -> Option<(Sizes, Vec<String>)> {
    read(&stacked(page), family, form, pins)
}

/// The numbers of a page of Linear Technology: the maker's pads are drawn above the words
/// `RECOMMENDED SOLDER PAD`, and nothing else is, up to so many points to the side.
fn beside_land(page: &Page, reach: f64) -> Vec<Label> {
    let mut all = labels(page);
    let captions = captions(&phrases(page, &[]));
    let Some((at, _)) = captions.iter().find(|c| c.1 == View::Land) else { return all };
    for l in &mut all {
        let is_land = l.at.y < at.y && (l.at.x - at.x).abs() < reach;
        if is_land {
            l.view = Some(View::Land);
        } else if matches!(l.view, Some(View::Land)) {
            l.view = Some(View::Detail);
        }
    }
    all
}

/// The same as [`read`] for a part with leads on such a page.
pub fn read_beside_land(page: &Page, family: &str, pins: u32) -> Option<(Sizes, Vec<String>)> {
    two_sides(&beside_land(page, 118.0), family, pins)
}

/// The sizes that the drawing of the part and that of the pads both have.
fn in_both(all: &[Label]) -> Vec<&Label> {
    let is_land = |l: &&Label| l.view == Some(View::Land);
    let land: Vec<&Label> = all.iter().filter(is_land).collect();
    let mut out: Vec<&Label> = Vec::new();
    for l in all.iter().filter(|l| !is_land(l) && !l.is_only_told) {
        let is_new = !out.iter().any(|o| crate::linear::is_twice(o.size, l.size));
        if is_new && land.iter().any(|o| crate::linear::is_twice(o.size, l.size)) {
            out.push(l);
        }
    }
    out
}

/// The metal area below, across and along, where only one way fits: it has to stay clear of the
/// leads, and is shorter than the body.
pub fn metal(page: &Page, wide: f64, long: f64, row: f64) -> Option<[Size; 2]> {
    let all = beside_land(page, 118.0);
    let mut found: Vec<Size> = in_both(&all).iter().map(|l| l.size).collect();
    found.retain(|s| s.nominal > 0.9 && s.nominal < wide.max(long) - 0.05);
    found.retain(|s| (s.nominal - row).abs() > 0.02);
    let [a, b] = found[..] else { return None };
    let fits = |x: Size, y: Size| x.nominal < wide - 0.05 && y.nominal < long - 0.05;
    // Both ways fit into a square body: across it is drawn at the side.
    if fits(a, b) && fits(b, a) {
        let place = |s: Size| all.iter().find(|l| l.size == s && l.view != Some(View::Land));
        let (pa, pb) = (place(a)?, place(b)?);
        // Pins are above and below here, so what stands at the side goes across the rows.
        return Some(if pa.at.y > pb.at.y { [a, b] } else { [b, a] });
    }
    if fits(a, b) { Some([a, b]) } else { fits(b, a).then_some([b, a]) }
}

/// The sizes of a part without leads, where the title has the body and the maker's pads are drawn
/// as well: the metal area, the pitch and the width are in both drawings.
pub fn no_lead_by_land(
    page: &Page,
    pins: u32,
    four: bool,
    body: [f64; 2],
) -> Option<(Sizes, Vec<String>)> {
    let all = beside_land(page, 400.0);
    let mut doubts = Vec::new();
    let own: Vec<&Label> = all.iter().filter(|l| l.view != Some(View::Land)).collect();
    let both = in_both(&all);
    let pitch = both.iter().find(|l| {
        !l.has_limits && PITCHES.iter().any(|p| (l.size.nominal - p).abs() < 0.001)
    })?;
    let p = pitch.size.nominal;
    let width = both.iter().find(|l| {
        l.has_limits && l.at != pitch.at && (0.25 * p..0.72 * p).contains(&l.size.nominal)
    })?;
    let mut lengths: Vec<&&Label> = own
        .iter()
        .filter(|l| l.has_limits && l.at != width.at && !both.iter().any(|b| b.at == l.at))
        .filter(|l| (0.2..0.7).contains(&l.size.nominal) && l.size.min > 0.1)
        .collect();
    lengths.dedup_by(|a, b| a.size == b.size);
    let [length] = lengths[..] else { return None };
    let is_body = |v: f64| own.iter().any(|l| l.has_limits && is_near(l.size.nominal, v));
    if !body.iter().all(|b| is_body(*b)) {
        doubts.push("the body in the title is not in the drawing".to_owned());
    }
    let of = |v: f64| own.iter().find(|l| l.has_limits && is_near(l.size.nominal, v));
    let size = |v: f64| of(v).map_or(Size::exact(v), |l| l.size);
    let mut pad: Vec<Size> = both.iter().map(|l| l.size).collect();
    pad.retain(|s| s.nominal > 0.7 && !body.iter().any(|b| is_near(s.nominal, *b)));
    if pad.len() == 1 {
        pad.push(pad[0]);
    }
    let [a, b] = pad[..] else { return None };
    // Across the first row and along it.
    let room = |body: f64| body - 2.0 * length.size.nominal - 0.15;
    let mut good: Vec<([f64; 2], [Size; 2])> = Vec::new();
    for body in [body, [body[1], body[0]]] {
        for m in [[a, b], [b, a]] {
            // How many contacts a side can have at most.
            let places = |side: f64| ((side - 0.3) / p).floor() as u32;
            let (along, across) = (places(body[1]), places(body[0]));
            let is_row = if four {
                body[1] >= body[0] && 2 * (along + across) >= pins
            } else {
                f64::from(pins / 2 - 1) * p + width.size.nominal <= body[1]
            };
            let clear = m[0].nominal < room(body[0])
                && m[1].nominal < if four { room(body[1]) } else { body[1] };
            if is_row && clear && !good.contains(&(body, m)) {
                good.push((body, m));
            }
        }
    }
    if good.len() > 1 {
        doubts.push("the sizes fit in more ways than one".to_owned());
    }
    let (body, pad) = *good.first()?;
    let mut out = Sizes::new();
    out.insert("body", body.map(size).to_vec());
    out.insert("pad", pad.to_vec());
    out.insert("pitch", vec![Size::exact(p)]);
    out.insert("width", vec![width.size]);
    out.insert("lead", vec![length.size]);
    let tall = own.iter().filter(|l| {
        l.has_limits
            && (length.size.nominal + 0.1..1.1).contains(&l.size.nominal)
            && !pad.contains(&l.size)
    });
    let tall = tall.max_by(|a, b| a.size.nominal.total_cmp(&b.size.nominal))?;
    out.insert("height", vec![tall.size]);
    Some((out, doubts))
}

/// Usual distances of pins.
const PITCHES: [f64; 12] = [0.35, 0.4, 0.5, 0.55, 0.635, 0.64, 0.65, 0.8, 0.95, 1.0, 1.27, 2.54];

fn is_near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.021
}

type Sizes = BTreeMap<&'static str, Vec<Size>>;

/// The sizes of a part without leads.
fn no_lead(all: &[Label], pins: u32, four: bool) -> Option<(Sizes, Vec<String>)> {
    let mut doubts = Vec::new();
    let of = |view: View| all.iter().filter(move |l| l.view == Some(view));
    let in_row = if four { pins / 4 } else { pins / 2 };
    let steps = f64::from(in_row.max(2) - 1);
    let mut body: Vec<&Label> =
        of(View::Top).filter(|l| l.size.nominal >= 0.8 && !l.is_only_told).collect();
    body.dedup_by(|a, b| a.at == b.at);
    let sides = match body[..] {
        [one] => [one.size, one.size],
        [one, two] => [one.size, two.size],
        _ => return None,
    };
    let bottom: Vec<&Label> = of(View::Bottom).collect();
    // The whole row is often given too.
    let has_row = |p: f64| bottom.iter().any(|l| is_near(l.size.nominal, steps * p) && in_row > 2);
    let pitch = bottom
        .iter()
        .filter(|l| PITCHES.iter().any(|p| (l.size.nominal - p).abs() < 0.001))
        .max_by_key(|l| {
            let counted = l.times.is_some_and(|t| t < pins && t > 2);
            let in_land = of(View::Land).any(|o| is_near(o.size.nominal, l.size.nominal));
            (has_row(l.size.nominal), counted, in_land, !l.has_limits)
        })?;
    let p = pitch.size.nominal;
    if !has_row(p) {
        doubts.push("the pitch was found only once".to_owned());
    }
    let is_free = |l: &&&Label| {
        l.at != pitch.at && !(in_row > 2 && is_near(l.size.nominal, steps * p) && !l.has_limits)
    };
    let small: Vec<&&Label> =
        bottom.iter().filter(is_free).filter(|l| (0.12..1.3).contains(&l.size.nominal)).collect();
    // Those that are there once for each pin.
    let mut each: Vec<&&Label> =
        small.iter().filter(|l| l.times.is_some_and(|t| t == pins)).copied().collect();
    if each.len() < 2 {
        each = small.iter().filter(|l| l.times.is_none_or(|t| t >= pins - 1)).copied().collect();
    }
    if each.len() < 2 {
        // Contacts at the corners can have another length: `24X 0.40` and `8X 0.36`.
        let most = |l: &&&&Label| l.times.is_none_or(|t| 5 * t >= 3 * pins);
        each = small.iter().filter(most).copied().collect();
    }
    each.sort_by(|a, b| a.size.nominal.total_cmp(&b.size.nominal));
    each.dedup_by(|a, b| a.size == b.size);
    let width = each.iter().find(|l| (0.25 * p..0.72 * p).contains(&l.size.nominal))?;
    let length = each.iter().find(|l| l.at != width.at && l.size.nominal > 0.15)?;
    if each.len() > 2 {
        doubts.push("more numbers than contacts have sizes".to_owned());
    }
    // The metal area is what is left.
    let most = sides[0].max.max(sides[1].max);
    let mut pad: Vec<&&Label> = bottom
        .iter()
        .filter(is_free)
        .filter(|l| {
            l.size.nominal > 0.5
                && l.size.nominal < most
                && l.times.is_none_or(|t| t == 1)
                && !l.is_only_told
                && !each.iter().any(|e| e.at == l.at)
        })
        .collect();
    pad.dedup_by(|a, b| a.at == b.at);
    let pad = match pad[..] {
        [one] => Some([one.size, one.size]),
        [one, two] => Some([one.size, two.size]),
        [] => None,
        _ => return None,
    };
    let row = steps * p + width.size.nominal;
    let mut good: Vec<([Size; 2], Option<[Size; 2]>)> = Vec::new();
    for b in [sides, [sides[1], sides[0]]] {
        for m in [pad, pad.map(|m| [m[1], m[0]])] {
            let room = b[0].nominal - 2.0 * length.size.nominal;
            let fits = b[1].max >= row
                && (!four || b[0].max >= row)
                && m.is_none_or(|m| {
                    m[0].nominal + 0.15 < room
                        && m[1].nominal + if four { 0.15 + 2.0 * length.size.nominal } else { 0.0 }
                            < b[1].nominal
                });
            if fits && !good.contains(&(b, m)) {
                good.push((b, m));
            }
        }
    }
    if good.len() > 1 {
        doubts.push("the sizes fit in more ways than one".to_owned());
    }
    let (body, pad) = *good.first()?;
    let mut out = Sizes::new();
    out.insert("body", body.to_vec());
    match pad {
        Some(m) => drop(out.insert("pad", m.to_vec())),
        None => doubts.push("no size of a metal area below".to_owned()),
    }
    out.insert("pitch", vec![Size::exact(p)]);
    out.insert("width", vec![width.size]);
    out.insert("lead", vec![length.size]);
    out.insert("height", vec![height(all, 0.3..1.3)?]);
    // The pads of the maker have the same metal area and pitch.
    // What stands beside them can look as if it were in the view above.
    let other = |l: &&Label| !matches!(l.view, None | Some(View::Top | View::Bottom));
    let land: Vec<f64> = if of(View::Land).next().is_some() {
        all.iter().filter(other).map(|l| l.size.nominal).collect()
    } else {
        Vec::new()
    };
    if !land.is_empty() {
        let is_there = |v: f64| land.iter().any(|l| (l - v).abs() < 0.06);
        if !is_there(p) || pad.is_some_and(|m| !m.iter().all(|m| is_there(m.nominal))) {
            doubts.push("the pads that the maker shows have other sizes".to_owned());
        }
    }
    Some((out, doubts))
}

/// The height is the largest number at the side that can be one.
fn height(all: &[Label], range: std::ops::Range<f64>) -> Option<Size> {
    let side = all.iter().filter(|l| {
        !matches!(l.view, Some(View::Top | View::Bottom | View::Land))
            && range.contains(&l.size.nominal)
    });
    let sure = side.clone().filter(|l| l.is_max || l.has_limits);
    let best = sure.max_by(|a, b| a.size.max.total_cmp(&b.size.max));
    best.or_else(|| side.max_by(|a, b| a.size.max.total_cmp(&b.size.max))).map(|l| l.size)
}

/// Well known packages: family, body and tips of leads across, usual pitches, height.
struct Usual {
    families: &'static [&'static str],
    body: f64,
    span: f64,
    pitches: &'static [f64],
    height: std::ops::Range<f64>,
}

const USUAL: [Usual; 10] = [
    Usual {
        families: &["SOIC", "SOP", "HSOP"],
        body: 3.9,
        span: 6.0,
        pitches: &[1.27],
        height: 1.2..1.85,
    },
    Usual {
        families: &["SOIC", "SOP", "HSOP"],
        body: 7.5,
        span: 10.3,
        pitches: &[1.27],
        height: 2.0..2.8,
    },
    Usual { families: &["SOIC", "SOP"], body: 5.3, span: 7.8, pitches: &[1.27], height: 1.5..2.3 },
    Usual {
        families: &["TSSOP", "HTSSOP"],
        body: 4.4,
        span: 6.4,
        pitches: &[0.65, 0.5, 0.4],
        height: 0.9..1.25,
    },
    Usual {
        families: &["TSSOP", "HTSSOP"],
        body: 6.1,
        span: 8.1,
        pitches: &[0.5, 0.65, 0.4],
        height: 0.9..1.25,
    },
    Usual {
        families: &["MSOP", "VSSOP", "HVSSOP"],
        body: 3.0,
        span: 4.9,
        pitches: &[0.65, 0.5],
        height: 0.8..1.25,
    },
    Usual {
        families: &["QSOP", "SSOP"],
        body: 3.9,
        span: 6.0,
        pitches: &[0.635, 0.64],
        height: 1.2..1.85,
    },
    Usual { families: &["SSOP"], body: 5.3, span: 7.8, pitches: &[0.65], height: 1.5..2.1 },
    Usual {
        families: &["SOT-23", "SOT23"],
        body: 1.6,
        span: 2.8,
        pitches: &[0.95, 0.65],
        height: 0.8..1.5,
    },
    Usual {
        families: &["SC-70", "SC70"],
        body: 1.25,
        span: 2.1,
        pitches: &[0.65],
        height: 0.7..1.2,
    },
];

/// The sizes of a part with leads at two sides. These drawings tell less by their views, so only
/// what is near a well known package is read.
fn two_sides(all: &[Label], family: &str, pins: u32) -> Option<(Sizes, Vec<String>)> {
    let mut doubts = Vec::new();
    let own: Vec<&Label> =
        all.iter().filter(|l| l.view != Some(View::Land) && !l.is_only_told).collect();
    let near = |v: f64, off: f64| {
        let all = own.iter().filter(|l| (l.size.nominal - v).abs() <= off);
        all.min_by(|a, b| {
            let far =
                |l: &Label| (l.size.nominal - v).abs() + if l.has_limits { 0.0 } else { 0.01 };
            far(a).total_cmp(&far(b))
        })
    };
    let usual = USUAL.iter().filter(|u| u.families.contains(&family));
    let (u, body, span, pitch) = usual
        .filter_map(|u| {
            let (body, span) = (near(u.body, 0.15)?, near(u.span, 0.25)?);
            let pitch = u.pitches.iter().find_map(|p| near(*p, 0.006))?;
            Some((u, body, span, pitch))
        })
        .next()?;
    let p = pitch.size.nominal;
    let places = if pins <= 6 && u.body < 2.0 { 3 } else { pins.div_ceil(2) };
    let row = f64::from(places - 1) * p;
    let is_used = |l: &Label| [body.at, span.at, pitch.at].contains(&l.at);
    let mut along: Vec<&&Label> = own
        .iter()
        .filter(|l| !is_used(l) && l.size.max > row + 0.2 && l.size.nominal < row + 2.2 * p + 0.3)
        .collect();
    if along.is_empty() && (body.size.nominal - row).abs() < 2.2 * p {
        // MSOP: as long as it is wide, and given once.
        along.push(own.iter().find(|l| l.at == body.at)?);
        if family != "MSOP" {
            doubts.push("the length was not found, only the width".to_owned());
        }
    }
    along.sort_by_key(|l| !l.has_limits);
    let length = along.first()?;
    if along.iter().filter(|l| l.has_limits == length.has_limits).count() > 1 {
        doubts.push("more than one number can be the length".to_owned());
    }
    let limited: Vec<&&Label> =
        own.iter().filter(|l| l.has_limits && !is_used(l) && l.at != length.at).collect();
    let widths: Vec<_> = limited
        .iter()
        .filter(|l| {
            (0.28 * p..0.66 * p).contains(&l.size.nominal)
                && l.size.nominal > 0.15
                && l.size.nominal < 0.6
        })
        .collect();
    let width = widths.iter().max_by(|a, b| a.size.nominal.total_cmp(&b.size.nominal))?;
    let leads = limited.iter().filter(|l| {
        l.at != width.at
            && (0.35..0.95).contains(&l.size.nominal)
            && l.size.nominal * 2.0 < span.size.max - body.size.min + 0.3
    });
    let tall = height(all, u.height.clone())?;
    // A thin body is about as thick as a lead is long, and has limits too.
    let leads = leads.filter(|l| !(0.15..0.4).contains(&(tall.max - l.size.nominal)));
    let lead = leads.max_by(|a, b| a.size.nominal.total_cmp(&b.size.nominal))?;
    let thick = limited
        .iter()
        .find(|l| l.at != width.at && (0.1..0.26).contains(&l.size.nominal) && l.size.min >= 0.075);
    let gap = limited
        .iter()
        .find(|l| l.size.max <= 0.31 && l.size.min <= 0.11 && thick.is_none_or(|t| t.at != l.at));
    let mut out = Sizes::new();
    out.insert("body", vec![body.size, length.size]);
    out.insert("span", vec![span.size]);
    out.insert("pitch", vec![Size::exact(p)]);
    out.insert("width", vec![width.size]);
    out.insert("lead", vec![lead.size]);
    out.insert("height", vec![tall]);
    let bottom = own.iter().filter(|l| {
        matches!(l.view, Some(View::Bottom | View::Side))
            && l.size.nominal > 1.0
            && !l.is_max
            && l.size != tall
            && !is_used(l)
            && l.at != length.at
    });
    let metal: Vec<_> = bottom.filter(|l| l.size.nominal < length.size.nominal).collect();
    match metal[..] {
        [a, b] if a.size.nominal.min(b.size.nominal) < body.size.nominal => {
            let (a, b) = if a.size.nominal <= b.size.nominal { (a, b) } else { (b, a) };
            out.insert("pad", vec![a.size, b.size]);
        }
        [] if !family.starts_with('H') => {}
        // So small ones have none.
        _ if u.body < 2.0 => {}
        _ => doubts.push("the size of the metal area below was not found".to_owned()),
    }
    thick.map(|t| out.insert("thick", vec![t.size]));
    gap.map(|g| out.insert("gap", vec![g.size]));
    Some((out, doubts))
}

/// The sizes at the arrows of a page, and what does not fit.
pub fn read(page: &Page, family: &str, form: Form, pins: u32) -> Option<(Sizes, Vec<String>)> {
    let all = labels(page);
    match form {
        Form::NoLeadTwo => no_lead(&all, pins, false),
        Form::NoLeadFour => no_lead(&all, pins, true),
        Form::TwoSides => two_sides(&all, family, pins),
        _ => None,
    }
}

/// For looking at what was read.
pub fn show(page: &Page) -> Vec<String> {
    let write = |l: &Label| {
        format!(
            "{:.0},{:.0} {:.3}..{:.3}..{:.3} x{:?} {:?}{}{}",
            l.at.x,
            l.at.y,
            l.size.min,
            l.size.nominal,
            l.size.max,
            l.times,
            l.view,
            if l.is_max { " max" } else { "" },
            if l.is_only_told { " told" } else { "" },
        )
    };
    labels(page).iter().map(write).collect()
}
