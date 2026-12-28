//! A third look at a footprint. Below the drawings of a package, SG Micro draws the copper that it
//! recommends for it, true to scale. The numbers there are few, but the lines tell where each pad
//! is, and they share nothing with the table of sizes. So a package whose contacts are not all
//! alike, or that has two metal areas, can't pass for a plain one.

use crate::outline::Outline;
use crate::page::Page;
use ecad_package::{Density, Form};
use kurbo::{Point, Rect};

/// How exactly corners meet, in points.
const NEAR: f64 = 0.35;

/// The pads in the drawing above `RECOMMENDED LAND PATTERN`, in points.
pub fn drawn(page: &Page) -> Option<Vec<Rect>> {
    let level = |w: &&crate::page::Word| w.turns == 0;
    let land = page.words.iter().filter(level).find(|w| w.text == "LAND")?;
    let line = page.words.iter().filter(level).filter(|w| (w.base - land.base).abs() < 1.0);
    let (from, to) = line
        .filter(|w| (w.from - land.from).abs() < 110.0)
        .fold((land.from, land.to), |a, w| (a.0.min(w.from), a.1.max(w.to)));
    let middle = 0.5 * (from + to);
    let is_near = |x: f64| (x - middle).abs() < 125.0;
    // It begins below the view from below, or below the heading.
    let above = page.words.iter().filter(level).filter(|w| {
        let is_title = w.text == "DIMENSIONS" || w.text == "VIEW" && is_near(w.middle().x);
        is_title && w.base < land.base - 40.0
    });
    let top = above.map(|w| w.base).fold(0.0, f64::max);
    let inside = |y: f64| (top..land.base).contains(&y);
    let same = |a: f64, b: f64| (a - b).abs() < NEAR;
    let mut whole: Vec<Rect> = Vec::new();
    let mut open: Vec<Rect> = Vec::new();
    for a in page.across.iter().filter(|a| inside(a.at) && is_near(0.5 * (a.from + a.to))) {
        let below = page.across.iter().filter(|b| {
            b.at > a.at + 2.0 && inside(b.at) && same(a.from, b.from) && same(a.to, b.to)
        });
        for b in below {
            let r = Rect::new(a.from, a.at, a.to, b.at);
            let beside = |x: f64| page.down.iter().filter(move |d| same(d.at, x));
            let is_side = |x: f64| beside(x).any(|d| same(d.from, a.at) && same(d.to, b.at));
            if is_side(a.from) && is_side(a.to) {
                whole.push(r);
                break;
            }
            // The metal in the middle can have arms, so that a side is there only in part.
            let part = |x: f64| {
                let own = beside(x).filter(|d| d.from > a.at - NEAR && d.to < b.at + NEAR);
                own.map(|d| d.to - d.from).sum::<f64>() / (b.at - a.at)
            };
            if part(a.from).min(part(a.to)) > 0.35 {
                open.push(r);
            }
        }
    }
    // One that touches others is only the room between two of them, or an arm of the metal.
    let mut out = whole;
    open.sort_by(|a, b| b.area().total_cmp(&a.area()));
    for r in open {
        let grown = r.inflate(0.6, 0.6);
        if out.iter().all(|o| grown.intersect(*o).area() <= 0.0) {
            out.push(r);
        }
    }
    // A number in a box is no pad, and neither is the frame of a tolerance.
    let has_text = |r: &Rect| {
        page.words.iter().any(|w| {
            let a = w.area();
            let is_number = w.text.contains(|c: char| c.is_ascii_digit());
            r.contains(a.center())
                && (is_number && a.width() > 0.5 * r.width()
                    || matches!(w.text.as_str(), "C" | "aaa" | "bbb" | "ccc" | "ddd" | "eee"))
        })
    };
    out.retain(|r| !has_text(r));
    (!out.is_empty()).then_some(out)
}

/// Compares the drawing with the footprint made from the sizes. `None` if there is no drawing to
/// compare with, `Some(None)` if they are alike, or else what differs.
pub fn differs(o: &Outline, page: &Page) -> Option<Option<String>> {
    differs_from(o, drawn(page)?)
}

/// The same with pads that were found in another way.
pub fn differs_from(o: &Outline, mut drawn: Vec<Rect>) -> Option<Option<String>> {
    let is_turned = o.sizes.contains_key("turned");
    if !matches!(o.form, Form::TwoSides | Form::FourSides | Form::NoLeadTwo | Form::NoLeadFour)
        || is_turned
    {
        return None;
    }
    let answers: Vec<(&str, String)> =
        o.form.fields().iter().map(|f| (f.key, o.answer(f.key))).collect();
    let get = |k: &str| answers.iter().find(|a| a.0 == k).map_or("", |a| a.1.as_str());
    let made = o.form.footprint(&o.family, Density::default(), get).ok()?;
    let ours: Vec<Rect> = made
        .pads
        .iter()
        .map(|(_, a)| Rect::from_center_size(Point::new(a.at.0, a.at.1), a.size))
        .collect();
    let hull = |all: &[Rect]| all.iter().copied().reduce(|a, b| a.union(b)).unwrap_or(Rect::ZERO);
    let largest = |all: &[Rect]| {
        all.iter().copied().max_by(|a, b| a.area().total_cmp(&b.area())).unwrap_or(Rect::ZERO)
    };
    let is_metal = |o: &Outline| o.sizes.contains_key("pad");
    // Another view of the part can stand above it, and small ones of a single contact beside it.
    // Those lie apart. One more pad between the others is a real one.
    if drawn.len() > ours.len() {
        let heart = largest(&drawn).center();
        if is_metal(o) {
            drawn.sort_by(|a, b| a.center().distance(heart).total_cmp(&b.center().distance(heart)));
        } else {
            drawn.sort_by(|a, b| b.center().y.total_cmp(&a.center().y));
        }
        let rest = drawn.split_off(ours.len());
        let around = hull(&drawn).inflate(4.0, 4.0);
        if rest.iter().any(|r| r.intersect(around).area() > 0.0) {
            return Some(Some(format!("{} pads are drawn", drawn.len() + rest.len())));
        }
    }
    let is_whole = drawn.len() == ours.len();
    if !is_whole && (!is_metal(o) || drawn.len() * 5 < ours.len() * 3) {
        return Some(Some(format!("only {} pads are drawn", drawn.len())));
    }
    // The nearest two pads are one step apart.
    let step = |all: &[Rect]| {
        let mut least = f64::MAX;
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                least = least.min(a.center().distance(b.center()));
            }
        }
        least
    };
    let scale = step(&ours) / step(&drawn);

    // Where lines run into each other, not every pad is found. The metal is in the middle then.
    let (from, own) = if is_whole {
        (hull(&drawn).center(), hull(&ours).center())
    } else {
        (largest(&drawn).center(), largest(&ours).center())
    };
    // It can lie on its side there. How far each pad there is from the nearest of ours: along a
    // pad makers differ by some tenths of a millimetre, across it they don't.
    let near = 0.3f64.min(0.4 * step(&ours));
    let along = if matches!(o.form, Form::TwoSides | Form::FourSides) { 0.7 } else { 0.45 };
    let far = |turns: u8| {
        let place = |r: &Rect| {
            let d = (r.center() - from) * scale;
            let d = [(d.x, d.y), (d.y, -d.x), (-d.x, -d.y), (-d.y, d.x)][turns as usize];
            own + kurbo::Vec2::new(d.0, d.1)
        };
        let there: Vec<Point> = drawn.iter().map(place).collect();
        let nearest = |p: &Point| {
            let own = ours
                .iter()
                .min_by(|a, b| p.distance(a.center()).total_cmp(&p.distance(b.center())));
            let own = own.copied().unwrap_or(Rect::ZERO);
            (*p - own.center(), own)
        };
        let all: Vec<_> = there.iter().map(nearest).collect();
        // One pad at another place moves the middle of all, so what most have in common goes away.
        let usual = |of: fn(kurbo::Vec2) -> f64| {
            let mut v: Vec<f64> = all.iter().map(|a| of(a.0)).collect();
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        let usual = kurbo::Vec2::new(usual(|d| d.x), usual(|d| d.y));
        let far = all.iter().map(|(d, own)| {
            let d = *d - usual;
            let (x, y) = if own.width() > own.height() { (along, near) } else { (near, along) };
            ((d.x / x).hypot(d.y / y), d.hypot())
        });
        far.fold((0.0, 0.0), |a, b| if b.0 > a.0 { b } else { a })
    };
    let least = (0..4).map(far).fold((f64::MAX, 0.0), |a, b| if b.0 < a.0 { b } else { a });
    let is_far = least.0 > 1.0;
    Some(is_far.then(|| format!("a pad is {:.2} mm away from where it is drawn", least.1)))
}
