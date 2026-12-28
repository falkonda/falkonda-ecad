//! The sheets of Texas Instruments. Each package has a page `PACKAGE OUTLINE` with a code such as
//! `RGT0016C` and the sizes at arrows, always written in the same way: the upper limit above the
//! lower one, `16X` for how many times it is there, brackets for what is only told. The next page,
//! `EXAMPLE BOARD LAYOUT`, shows the pads true to scale, which is a check that shares nothing with
//! the numbers. The table of order numbers names the letters of the code, `VQFN (RGT) | 16`.

use crate::copper;
use crate::ends::Order;
use crate::outline::{self, Outline, family};
use crate::page::{Page, Word};
use ecad_package::{Form, Size};
use kurbo::{Point, Rect};
use std::collections::BTreeMap;

/// The letters, the pins and the version in `RGT0016C`.
pub(crate) fn code(word: &str) -> Option<(&str, u32)> {
    let at = word.find(|c: char| c.is_ascii_digit())?;
    let (letters, rest) = word.split_at(at);
    let is_code = (1..=3).contains(&letters.len())
        && letters.bytes().all(|b| b.is_ascii_uppercase())
        && rest.len() == 5
        && rest.ends_with(|c: char| c.is_ascii_uppercase());
    let pins = rest.get(..4)?.parse().ok()?;
    is_code.then_some((letters, pins))
}

fn title<'a>(page: &'a Page, text: &str) -> Option<&'a Word> {
    let lines = outline::lines(page);
    lines.iter().take(12).find(|l| l.0 < 120.0 && l.1.contains(text))?;
    let is_code = |w: &&Word| w.turns == 0 && w.base < 140.0 && code(&w.text).is_some();
    page.words.iter().find(is_code)
}

pub fn is_mine(pages: &[Page]) -> bool {
    pages.iter().flat_map(|p| &p.words).any(|w| w.text == "www.ti.com")
}

pub fn is_outline(page: &Page) -> bool {
    title(page, "PACKAGE OUTLINE").is_some()
}

/// A number at an arrow.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Label {
    size: Size,
    has_limits: bool,
    /// `1.68±0.07`
    has_tolerance: bool,
    times: Option<u32>,
    /// In brackets.
    is_told: bool,
    is_square: bool,
    is_max: bool,
    /// The place of the leads is held to it: a frame `0.1 C A B` below, which only the width has.
    has_frame: bool,
    at: Point,
}

impl Label {
    fn at(at: Point) -> Label {
        Label {
            size: Size::exact(0.0),
            has_limits: true,
            has_tolerance: false,
            times: None,
            is_told: false,
            is_square: false,
            is_max: false,
            has_frame: false,
            at,
        }
    }
}

/// What one word says: `0.30`, `(0.45)`, `[5.80-6.19]`, `.228-.244`.
fn value(word: &str) -> Option<(f64, f64, bool)> {
    let is_told = word.starts_with('(');
    let t = word.trim_matches(['(', ')', '[', ']']);
    let is_number = |t: &str| {
        !t.is_empty()
            && t.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            && t.bytes().any(|b| b.is_ascii_digit())
    };
    let (a, b) = t.split_once('-').unwrap_or((t, t));
    if !is_number(a) || !is_number(b) {
        return None;
    }
    let (a, b) = (a.parse().ok()?, b.parse().ok()?);
    Some((a, b, is_told))
}

fn labels(page: &Page) -> Vec<Label> {
    // Some are in inches, with the millimetres in square brackets below.
    let is_inch = outline::lines(page).iter().any(|l| l.1.contains("inches [millimeters]"));
    let last = page.words.iter().filter(|w| w.text.starts_with("NOTES")).map(|w| w.base);
    let last = last.fold(page.size.1, f64::min);
    let words: Vec<&Word> = page
        .words
        .iter()
        .filter(|w| w.turns == 0 && (95.0..last).contains(&w.base) && w.size > 4.0)
        .collect();
    let level = |a: &Word, b: &Word| (a.base - b.base).abs() < 0.15 * a.size;
    let after = |w: &Word, room: f64| {
        let near = words.iter().filter(|o| {
            level(w, o) && o.from > w.to - 1.0 && o.from - w.to < room * w.size
        });
        near.min_by(|a, b| a.from.total_cmp(&b.from)).copied()
    };
    let has_point = |w: &Word| w.text.contains('.');
    // The square before `1.68` is a line of its own.
    let has_square = |w: &Word| {
        page.shapes.iter().any(|s| {
            let side = 0.55 * w.size..0.95 * w.size;
            side.contains(&s.width())
                && (s.width() - s.height()).abs() < 0.1
                && s.y1 > w.base - 2.0
                && s.y0 < w.base
                && (0.0..0.8 * w.size).contains(&(w.from - s.x1))
        })
    };
    let has_frame = |w: &Word| {
        words.iter().any(|a| {
            let down = (a.base - w.base) / w.size;
            let is_there = (1.2..3.6).contains(&down) && (0.0..12.0).contains(&((a.from - w.from) / w.size));
            // `C A B` in this order.
            let more = |t: &str, far: f64| {
                words.iter().any(|o| o.text == t && level(a, o) && (0.0..far * w.size).contains(&(o.from - a.from)))
            };
            a.text == "C" && is_there && more("A", 2.0) && more("B", 4.0)
        })
    };
    let mut used: Vec<&Word> = Vec::new();
    let mut out: Vec<Label> = Vec::new();
    for w in &words {
        if used.iter().any(|u| std::ptr::eq(*u, *w)) {
            continue;
        }
        if let Some((a, t)) = w.text.split_once('±') {
            if let (Some((a, b, _)), Some((t, ..))) = (value(a), value(t))
                && a == b
            {
                let size = Size::within(a, t);
                let at = w.middle();
                let is_square = has_square(w);
                out.push(Label { size, has_tolerance: true, is_square, ..Label::at(at) });
            }
            continue;
        }
        let Some((a, b, is_told)) = value(&w.text) else { continue };
        if is_inch && !w.text.starts_with(['[', '(']) || is_inch && is_told {
            continue;
        }
        // `45°` and `C 0.1` of a frame are none.
        let mut size = if a < b { Size::between(a, b) } else { Size::exact(a) };
        let mut has_limits = a < b;
        let mut has_tolerance = false;
        let below = words.iter().find(|o| {
            let down = (o.base - w.base) / w.size;
            (o.from - w.from).abs() < 1.5 && (0.9..1.25).contains(&down)
        });
        let mut middle = w.middle();
        if let Some(o) = below
            && let Some((low, same, false)) = value(&o.text)
            && !is_told
            && !has_limits
            && low == same
            && low < a
            && has_point(w)
            && has_point(o)
            && (o.size - w.size).abs() < 0.1
            // The frames of tolerances have letters behind.
            && after(w, 3.4).is_none_or(|n| !["A", "B", "C"].contains(&n.text.as_str()))
        {
            size = Size::between(low, a);
            has_limits = true;
            used.push(o);
            middle = middle.midpoint(o.middle());
        }
        let next = after(w, 1.2);
        if let Some(n) = next
            && let Some((t, u, false)) = value(n.text.trim_start_matches('±'))
            && !has_limits
            && t == u
            && t > 0.0
            && t < 0.15 * a
        {
            size = Size::within(a, t);
            has_limits = true;
            has_tolerance = true;
            used.push(n);
        }
        let last = next.map_or("", |n| n.text.as_str());
        let times = words.iter().find_map(|o| {
            let n = o.text.strip_suffix('X')?.parse().ok()?;
            let down = (middle.y - o.middle().y).abs();
            // In inches it stands beside the upper line.
            let room = if is_inch { 1.4 } else { 0.7 };
            let is_near = o.to < middle.x && w.from - o.to < 0.9 * w.size && o.to < w.from + 3.0;
            (is_near && down < room * w.size).then_some(n)
        });
        let is_square = has_square(w);
        out.push(Label {
            size,
            has_limits,
            has_tolerance,
            times,
            is_told,
            is_square,
            is_max: last == "MAX",
            has_frame: has_frame(w),
            at: middle,
        });
    }
    out
}

type Sizes = BTreeMap<&'static str, Vec<Size>>;

fn is_near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.021
}

/// The pitch, which is there a second time as the length of a row.
fn pitch(all: &[Label], places: &[u32]) -> Option<f64> {
    let plain = || all.iter().filter(|l| !l.has_limits && !l.is_told && !l.is_max);
    let is_pitch = |p: f64| [0.35, 0.4, 0.5, 0.635, 0.65, 0.8, 0.95, 1.27, 2.54].contains(&p);
    let has_row = |p: f64| {
        places.iter().any(|n| {
            let row = p * f64::from(n.saturating_sub(1));
            *n > 2 && plain().any(|l| is_near(l.size.nominal, row))
        })
    };
    let mut found: Vec<f64> = plain()
        .map(|l| l.size.nominal)
        .filter(|p| is_pitch(*p) && (has_row(*p) || places.iter().all(|n| *n < 3)))
        .collect();
    found.sort_by(f64::total_cmp);
    found.dedup();
    match found[..] {
        [one] => Some(one),
        _ => None,
    }
}

fn no_lead(all: &[Label], pins: u32, four: bool, seat: f64) -> Option<(Sizes, Vec<String>)> {
    let mut doubts = Vec::new();
    let limits = |l: &&Label| l.has_limits;
    let mut top: Vec<&Label> =
        all.iter().filter(limits).filter(|l| l.size.nominal > 0.75 && l.at.y < seat).collect();
    top.sort_by(|a, b| a.at.y.total_cmp(&b.at.y));
    // The one above the body, and that at its right.
    let [across, down, ..] = top[..] else { return None };
    if across.at.x > down.at.x {
        return None;
    }
    let low: Vec<&Label> = all.iter().filter(|l| l.at.y > seat).collect();
    let own: Vec<Label> = low.iter().map(|l| **l).collect();
    let sides = {
        let more = |p: f64| ((down.size.nominal - across.size.nominal) / p).round() as i64;
        let find = |p: f64| {
            let left = (i64::from(pins) / 2 + more(p)) / 2;
            vec![left.max(0) as u32, (i64::from(pins) / 2 - left).max(0) as u32]
        };
        if four { [0.35, 0.4, 0.5, 0.65, 0.8].map(find).concat() } else { vec![pins / 2] }
    };
    let p = pitch(&own, &sides)?;
    let each: Vec<&&Label> = low
        .iter()
        .filter(|l| l.has_limits && !l.has_tolerance && l.times.is_some_and(|t| t + 1 >= pins))
        .collect();
    let width = each
        .iter()
        .filter(|l| (0.25 * p..0.72 * p).contains(&l.size.nominal))
        .min_by_key(|l| (!l.has_frame, (l.size.nominal * 1e4) as u32))?;
    let mut lengths: Vec<&&&Label> = each.iter().filter(|l| l.at != width.at).collect();
    lengths.dedup_by(|a, b| a.size == b.size);
    let [length] = lengths[..] else { return None };
    let pad: Vec<&&Label> = low
        .iter()
        .filter(|l| l.has_limits && l.times.is_none() && l.size.nominal > 0.6)
        .filter(|l| l.has_tolerance || l.size.nominal > 1.6 * length.size.nominal)
        .collect();
    let middle = across.at.x;
    let pad = match pad[..] {
        [] => None,
        [one] if one.is_square => Some([one.size, one.size]),
        [a, b] => {
            // The one that goes across stands above or below the view.
            let off = |l: &Label| (l.at.x - middle).abs();
            let (a, b) = if off(a) < off(b) { (a, b) } else { (b, a) };
            Some([a.size, b.size])
        }
        _ => {
            doubts.push("the size of the metal area below was not found".to_owned());
            None
        }
    };
    let row = p * f64::from(pins / if four { 4 } else { 2 } - 1) + width.size.nominal;
    if !four && row > down.size.max {
        doubts.push(format!("{} pins don't fit along {}", pins / 2, down.size.nominal));
    }
    if let Some([a, b]) = pad {
        let room = |body: &Label| body.size.nominal - 2.0 * length.size.nominal;
        if a.nominal + 0.15 > room(across) || b.nominal + 0.15 > room(down) && four {
            doubts.push("the metal area touches the contacts".to_owned());
        }
        if b.nominal > down.size.nominal {
            doubts.push("the metal area is larger than the body".to_owned());
        }
    }
    let mut out = Sizes::new();
    out.insert("body", vec![across.size, down.size]);
    out.insert("pitch", vec![Size::exact(p)]);
    out.insert("width", vec![width.size]);
    out.insert("lead", vec![length.size]);
    pad.map(|p| out.insert("pad", p.to_vec()));
    Some((out, doubts))
}

fn two_sides(all: &[Label], pins: u32, is_flat: bool) -> Option<(Sizes, Vec<String>)> {
    let mut doubts = Vec::new();
    let large: Vec<&Label> = all
        .iter()
        .filter(|l| l.has_limits && !l.has_tolerance && l.size.nominal > 1.0 && l.times.is_none())
        .collect();
    // From tip to tip and across the body, one above the other.
    let mut pair: Option<(&Label, &Label)> = None;
    for a in &large {
        for b in large.iter().filter(|b| b.size.nominal > a.size.nominal + 0.2) {
            let off = (a.at.x - b.at.x).abs();
            if off < 20.0 && pair.is_none_or(|p| (p.0.at.x - p.1.at.x).abs() > off) {
                pair = Some((a, b));
            }
        }
    }
    let (body, span) = pair?;
    let mut along = large.iter().filter(|l| l.at != body.at && l.at != span.at);
    let places = if pins == 5 || pins == 3 { 3 } else { pins.div_ceil(2) };
    let p = pitch(all, &[places])?;
    let row = p * f64::from(places - 1);
    let length = along.find(|l| l.size.max > row && l.size.nominal < row + 2.6 * p)?;
    let limited = || {
        let is_used = |l: &Label| [body.at, span.at, length.at].contains(&l.at);
        all.iter().filter(move |l| l.has_limits && !is_used(l))
    };
    let width = limited()
        .filter(|l| l.times == Some(pins) && (0.2 * p..0.72 * p).contains(&l.size.nominal))
        .max_by_key(|l| (l.has_frame, l.at.y as u32))?;
    let rest = || limited().filter(|l| l.at != width.at);
    let room = 0.5 * (span.size.max - body.size.min);
    let lead = if is_flat {
        // The view from below has the whole contact, that from above what stands out.
        rest().filter(|l| l.times == Some(pins)).max_by(|a, b| a.at.y.total_cmp(&b.at.y))
    } else {
        rest()
            .filter(|l| l.times.is_none() && (0.25..0.95).contains(&l.size.nominal))
            .filter(|l| l.size.nominal < room)
            .max_by(|a, b| a.size.nominal.total_cmp(&b.size.nominal))
    }?;
    let gap = rest().find(|l| l.times.is_none() && l.size.max <= 0.31 && l.size.min <= 0.11);
    let thick = rest().find(|l| {
        l.at != lead.at && gap.is_none_or(|g| g.at != l.at) && (0.09..0.26).contains(&l.size.nominal)
    });
    let mut out = Sizes::new();
    out.insert("body", vec![body.size, length.size]);
    out.insert("span", vec![span.size]);
    out.insert("pitch", vec![Size::exact(p)]);
    out.insert("width", vec![width.size]);
    out.insert("lead", vec![lead.size]);
    if is_flat {
        out.insert("flat", vec![Size::exact(1.0)]);
    } else {
        thick.map(|t| out.insert("thick", vec![t.size]));
        gap.map(|g| out.insert("gap", vec![g.size]));
    }
    if pins == 3 {
        doubts.push("which lead is where was not checked".to_owned());
    }
    Some((out, doubts))
}

/// The pads above `LAND PATTERN EXAMPLE`: rounded corners leave four lines that do not touch.
pub fn pads(page: &Page) -> Vec<Rect> {
    let lines = outline::lines(page);
    let end = lines.iter().find(|l| l.1.contains("LAND PATTERN EXAMPLE")).map_or(0.0, |l| l.0);
    let inside = |y: f64| (100.0..end).contains(&y);
    let same = |a: f64, b: f64| (a - b).abs() < 0.4;
    let mut out: Vec<Rect> = Vec::new();
    for a in page.across.iter().filter(|a| inside(a.at)) {
        for b in page.across.iter().filter(|b| inside(b.at) && b.at > a.at + 2.0) {
            if !same(a.from, b.from) || !same(a.to, b.to) {
                continue;
            }
            let side = |x: f64, out: f64| {
                page.down.iter().find_map(|d| {
                    let round = (d.at - x) * out;
                    let is_side = (-0.4..8.0).contains(&round)
                        && (d.from - a.at - round).abs() < 0.8
                        && (b.at - d.to - round).abs() < 0.8;
                    is_side.then_some(d.at)
                })
            };
            if let (Some(x0), Some(x1)) = (side(a.from, -1.0), side(a.to, 1.0)) {
                let r = Rect::new(x0, a.at, x1, b.at);
                if !out.iter().any(|o| o.center().distance(r.center()) < 1.0) {
                    out.push(r);
                }
            }
        }
    }
    out
}

/// The package on this page, compared with the pads on the next one.
pub fn read(pages: &[Page], at: usize) -> Option<Outline> {
    let page = &pages[at];
    let own = &title(page, "PACKAGE OUTLINE")?.text;
    let (letters, pins) = code(own)?;
    let lines = outline::lines(page);
    // `VQFN - 1 mm max height`
    let head = lines.iter().find(|l| l.0 < 120.0 && l.1.contains("max height"))?;
    let name = head.1.split(" - ").next()?;
    let name = name.strip_prefix(own.as_str()).unwrap_or(name).trim();
    let small = match letters {
        "DCK" => Some(("SC-70", Form::TwoSides)),
        "DBV" | "DDC" | "DBZ" | "DCN" | "DDF" => Some(("SOT-23", Form::TwoSides)),
        "DRL" => Some(("SOT-563", Form::TwoSides)),
        _ => None,
    };
    let (family, form) = small.or_else(|| family(name))?;
    let tall = head.1.split(" - ").nth(1)?.split(' ').next()?.parse::<f64>().ok()?;
    let seat = page.words.iter().filter(|w| w.text == "SEATING").map(|w| w.base);
    let seat = seat.fold(f64::MAX, f64::min);
    let all = labels(page);
    let form = match form {
        // The letters of the family do not tell how many sides have contacts.
        Form::NoLeadFour if pins < 8 => Form::NoLeadTwo,
        f => f,
    };
    let (mut sizes, mut doubts) = match form {
        Form::NoLeadTwo => no_lead(&all, pins, false, seat)?,
        Form::NoLeadFour => no_lead(&all, pins, true, seat)?,
        Form::TwoSides => two_sides(&all, pins, outline::is_flat(family))?,
        _ => return None,
    };
    sizes.insert("height", vec![Size::exact(tall)]);
    let has_metal = lines.iter().any(|l| l.1.contains("THERMAL PAD") || l.1 == "PAD");
    if has_metal && !sizes.contains_key("pad") {
        doubts.push("the size of the metal area below was not found".to_owned());
    }
    let mut out = Outline {
        family: family.to_owned(),
        title: format!("{own} {}", head.1),
        code: format!("{letters}{pins}"),
        pins,
        form,
        letters: BTreeMap::new(),
        sizes,
        doubts,
        page: at + 1,
    };
    let land = pages[at + 1..].iter().take(3).find(|p| {
        title(p, "EXAMPLE BOARD LAYOUT").is_some_and(|w| w.text == *own)
    });
    let seen = land.map(pads).filter(|p| !p.is_empty());
    match seen.and_then(|p| copper::differs_from(&out, p)) {
        Some(None) => {}
        Some(Some(why)) => out.doubts.push(format!("the pads of the maker differ: {why}")),
        None => out.doubts.push("the pads of the maker were not found to compare".to_owned()),
    }
    Some(out)
}

/// The letters of packages that stand above or below a drawing of pins: `DYN and DGS Packages`,
/// `RGT0016B Package`, `D, DDF, DGK, P, PS, PW, and JG Package`.
pub fn letters_in(title: &str) -> Vec<String> {
    let words: Vec<&str> =
        title.split(|c: char| c.is_whitespace() || ",()".contains(c)).filter(|w| !w.is_empty()).collect();
    let mut out = Vec::new();
    for (i, _) in words.iter().enumerate().filter(|(_, w)| w.to_lowercase().starts_with("package")) {
        for w in words[..i].iter().rev() {
            let letters = code(w).map_or(*w, |c| c.0);
            let is_code = (1..=3).contains(&letters.len())
                && letters.bytes().all(|b| b.is_ascii_uppercase())
                && !["TOP", "LD", "SO", "QFN", "DFN", "SON", "SOP", "DIP", "TM"].contains(&letters);
            if is_code {
                out.push(letters.to_owned());
            } else if !["and", "or"].contains(w) {
                break;
            }
        }
    }
    out
}

/// The letters of a code that [`read`] gives: `RGT` of `RGT16`.
pub fn letters_of(code: &str) -> &str {
    code.trim_end_matches(|c: char| c.is_ascii_digit())
}

/// The order numbers and their packages: `BQ24075RGTR … VQFN (RGT) | 16`, in older sheets
/// `LM358DR ACTIVE SOIC D 8`.
pub fn orders(pages: &[Page]) -> Vec<Order> {
    if !is_mine(pages) {
        return Vec::new();
    }
    let mut out: Vec<Order> = Vec::new();
    for page in pages {
        let lines = outline::lines(page);
        let has = |t: &str| lines.iter().take(40).any(|l| l.1.contains(t));
        if !has("PACKAGING INFORMATION") && !has("Orderable") && !has("TAPE AND REEL") {
            continue;
        }
        for first in page.words.iter().filter(|w| w.turns == 0 && w.text.len() > 4) {
            let is_order = first.text.starts_with(|c: char| c.is_ascii_uppercase())
                && first.text.contains(|c: char| c.is_ascii_digit());
            if !is_order {
                continue;
            }
            let is_beside = |w: &&Word| {
                w.turns == 0 && (w.base - first.base).abs() < 0.4 * first.size && w.from > first.to
            };
            let mut row: Vec<&Word> = page.words.iter().filter(is_beside).collect();
            row.sort_by(|a, b| a.from.total_cmp(&b.from));
            let bare = |w: &Word| w.text.trim_matches(['(', ')', '|']).to_owned();
            let row: Vec<String> = row.iter().map(|w| bare(w)).filter(|t| !t.is_empty()).collect();
            // The package, its letters and the pins stand side by side.
            let found = row.windows(2).find_map(|w| {
                let is_code = (1..=3).contains(&w[0].len())
                    && w[0].bytes().all(|b| b.is_ascii_uppercase())
                    && first.text.contains(w[0].as_str());
                Some((w[0].as_str(), w[1].parse::<u32>().ok().filter(|_| is_code)?))
            });
            let Some((letters, pins)) = found else { continue };
            let Some(product) = product_of(&first.text, letters) else { continue };
            if out.iter().any(|o| o.order == first.text) {
                continue;
            }
            let is_gone = row.iter().any(|w| ["Obsolete", "OBSOLETE", "NRND"].contains(&&w[..]));
            out.push(Order {
                order: first.text.clone(),
                product: product.to_owned(),
                code: Some(format!("{letters}{pins}")),
                variant: None,
                is_sold: !is_gone,
            });
        }
    }
    out
}

/// `BQ24075` of `BQ24075RGTRG4.A`: what stands before the letters of the package.
fn product_of<'a>(order: &'a str, letters: &str) -> Option<&'a str> {
    let is_end = |mut rest: &str| {
        rest = rest.split(['.', '/', '-']).next().unwrap_or_default();
        rest = rest.strip_suffix("G4").or(rest.strip_suffix("E4")).unwrap_or(rest);
        ["", "R", "T", "X", "M", "RL", "TR"].contains(&rest)
            || rest.len() == 2 && rest.starts_with(['R', 'T'])
    };
    let at = order.rmatch_indices(letters).find(|(i, _)| {
        *i > 3 && is_end(&order[i + letters.len()..])
    })?;
    Some(&order[..at.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_order_numbers() {
        assert_eq!(code("RGT0016C"), Some(("RGT", 16)));
        assert_eq!(code("D0008A"), Some(("D", 8)));
        assert_eq!(code("TPS54331"), None);
        assert_eq!(product_of("BQ24075RGTRG4.A", "RGT"), Some("BQ24075"));
        assert_eq!(product_of("LM358DR", "D"), Some("LM358"));
        assert_eq!(product_of("INA219AIDCNR", "DCN"), Some("INA219AI"));
        assert_eq!(product_of("TPS54331DDAR", "DDA"), Some("TPS54331"));
        assert_eq!(product_of("SN65HVD230DG4", "D"), Some("SN65HVD230"));
    }

    #[test]
    fn letters_of_packages() {
        assert_eq!(letters_in("Figure 4-2. DYN and DGS Packages, 10-Pin (Top View)"), ["DGS", "DYN"]);
        assert_eq!(letters_in("BQ24072, BQ24073 RGT0016B Package 16 Pins"), ["RGT"]);
        assert_eq!(letters_in("8-Pin SOIC D Package (Top View)"), ["D"]);
        assert!(letters_in("8 LD SOIC PACKAGE").is_empty());
    }

    #[test]
    fn numbers_at_arrows() {
        assert_eq!(value("(0.45)"), Some((0.45, 0.45, true)));
        assert_eq!(value("[5.80-6.19]"), Some((5.8, 6.19, false)));
        assert_eq!(value("16X"), None);
        assert_eq!(value("SYMM"), None);
    }
}
