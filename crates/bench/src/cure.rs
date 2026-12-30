//! Which capacitors a supply lacks, so that every chip on it gets what it wants.
//!
//! Tries a larger value in place of each capacitor that matters, and one more beside each chip, takes
//! what helps most for what it costs, and goes on from there. One more link between a place and ground
//! changes all impedances by a formula (Sherman and Morrison), so a try costs next to nothing.

use crate::amps;
use crate::capacitor::Sold;
use crate::web::{Link, Web, turning};
use ecad_board::NetId;
use ecad_sim::Complex;
use rayon::prelude::*;

/// More changes than this are no repair but another design.
const MOST: usize = 10;
/// What a new part costs beside another value for one that is there anyway.
const NEW: f64 = 2.5;
/// A change has to take away this part of what is too much.
const WORTH: f64 = 0.03;
/// Chips should be a little better than they have to be.
const SPARE: f64 = 0.95;
/// Without some capacitors, chips still have to be this much better than they have to be.
const SURE: f64 = 0.5;

/// From this part of the limit on, no frequency is left out.
const NEAR: f64 = 0.8;

/// Something to do about a supply that isn't quiet enough.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Change {
    /// Another value for a capacitor, in farads.
    Value { part: u32, farads: f64 },
    /// More capacitors right beside the supply pins of a chip.
    Beside { part: u32, net: NetId, count: u32, farads: f64, size: &'static str },
}

impl Change {
    /// What to do, as an order. `name` gives the name of a part.
    pub fn says(&self, name: &dyn Fn(u32) -> String) -> String {
        let value = |farads: f64| amps(farads * 1.000001).replace('A', "F");
        match *self {
            Change::Value { part, farads } => format!("make {} {}", name(part), value(farads)),
            Change::Beside { part, count, farads, size, .. } => {
                let times = if count > 1 { format!("{count} × ") } else { String::new() };
                format!("put {times}{} ({size}) right beside {}", value(farads), name(part))
            }
        }
    }

    /// The value to write in place of the one that is there, of which a voltage and such stays.
    pub fn value(&self, now: &str) -> String {
        let (Change::Value { farads, .. } | Change::Beside { farads, .. }) = *self;
        let now = now.trim();
        let end = now.find([' ', '/', ',', ';', '_', '-']).unwrap_or(now.len());
        let (first, rest) = now.split_at(end);
        let is_value = first.starts_with(|c: char| c.is_ascii_digit() || c == '.');
        let (first, rest) = if is_value { (first, rest) } else { ("", "") };
        // A unit of its own, as in "100 nF", goes with the number.
        let bare = first.ends_with(|c: char| c.is_ascii_digit());
        let unit = rest.trim_start().split([' ', '/', ',', ';', '_', '-']).next().unwrap_or("");
        let is_unit = |u: &str| matches!(u.trim_end_matches(['F', 'f']), "p" | "n" | "u" | "µ" | "μ" | "m");
        let rest = if bare && is_unit(unit) { &rest[rest.find(unit).unwrap_or(0) + unit.len()..] } else { rest };
        let mut new = amps(farads * 1.000001).replace('A', "F").replace('µ', "u").replace(' ', "");
        if !first.is_empty() && !first.ends_with(['F', 'f']) && !bare {
            new.pop();
        }
        new + rest
    }

    pub fn part(&self) -> u32 {
        match *self {
            Change::Value { part, .. } | Change::Beside { part, .. } => part,
        }
    }
}

/// How many times too high still is good enough: nobody can calculate or measure it more exactly.
pub(crate) const CLOSE: f64 = 1.05;

/// What would make a supply good enough.
#[derive(Clone, PartialEq, Debug)]
pub struct Cure {
    pub changes: Vec<Change>,
    /// The highest impedance of any chip compared with what it wants, before and after. Up to 1 is
    /// good enough.
    pub before: f64,
    pub after: f64,
}

impl Cure {
    /// Whether all is well after it, as far as anybody can know.
    pub fn is_enough(&self) -> bool {
        self.after <= CLOSE
    }
}

/// A chip that wants no more than some impedance.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wants {
    pub place: usize,
    pub part: u32,
    pub net: NetId,
    pub ohms: f64,
    /// The first frequency that counts, as a place in the grid.
    pub first: usize,
}

/// One thing that can be done.
#[derive(Clone, Debug)]
pub(crate) struct Try {
    pub place: usize,
    /// What is there now, which goes away.
    pub old: Option<Link>,
    pub new: Link,
    pub does: Change,
}

impl Try {
    pub fn value(place: usize, part: u32, old: Link, sold: &Sold, volts: f64) -> Option<Try> {
        let Link::Series { ohms, henries, farads } = old else { return None };
        let left = sold.farads * sold.make.left(volts);
        // As it is only a rough guess what a capacitor really has, small steps don't count.
        if left < 1.5 * farads {
            return None;
        }
        let new = Link::Series { ohms: sold.make.ohms(sold.farads).min(ohms), henries, farads: left };
        Some(Try { place, old: Some(old), new, does: Change::Value { part, farads: sold.farads } })
    }

    pub fn beside(chip: &Wants, sold: &Sold, henries: f64, volts: f64) -> Try {
        let farads = sold.farads * sold.make.left(volts);
        let new = Link::Series { ohms: sold.make.ohms(sold.farads), henries, farads };
        let (part, net) = (chip.part, chip.net);
        let does = Change::Beside { part, net, count: 1, farads: sold.farads, size: sold.size };
        Try { place: chip.place, old: None, new, does }
    }

    /// How much more flows to ground.
    fn more(&self, s: Complex) -> Complex {
        self.new.gives(s) - self.old.map_or(Complex::default(), |l| l.gives(s))
    }
}

/// All impedances between some places at one frequency.
struct At {
    s: Complex,
    index: usize,
    /// One row for each place.
    ohms: Vec<Complex>,
}

impl At {
    fn factor(&self, size: usize, place: usize, more: Complex) -> Complex {
        more / (Complex::from(1.0) + more * self.ohms[place * size + place])
    }

    fn apply(&mut self, size: usize, place: usize, more: Complex) {
        let factor = self.factor(size, place, more);
        let row: Vec<Complex> = self.ohms[place * size..][..size].to_vec();
        for i in 0..size {
            let part = factor * row[i];
            for (own, other) in self.ohms[i * size..][..size].iter_mut().zip(&row) {
                *own -= part * *other;
            }
        }
    }
}

/// How much too high an impedance is.
fn too_much(ohms: f64, wanted: f64) -> f64 {
    (ohms / (SPARE * wanted)).max(1.0).ln()
}

/// The highest impedance of any chip compared with what it wants.
pub(crate) fn worst(web: &Web, hertz: &[f64], chips: &[Wants]) -> f64 {
    let places: Vec<usize> = chips.iter().map(|c| c.place).collect();
    let of = |(i, &f): (usize, &f64)| {
        let ohms = web.solve(f, true, &places, &places);
        let own = chips.iter().enumerate().filter(|(_, c)| i >= c.first);
        own.map(|(k, c)| ohms[k][k].magnitude() / c.ohms).fold(0.0, f64::max)
    };
    hertz.par_iter().enumerate().map(of).reduce(|| 0.0, f64::max)
}

/// Looks for the least that has to be done. None if all is well or nothing helps.
pub(crate) fn cure(web: &Web, hertz: &[f64], chips: &[Wants], tries: &[Try]) -> Option<Cure> {
    let before = worst(web, hertz, chips);
    if before <= CLOSE || tries.is_empty() {
        return None;
    }
    let mut places: Vec<usize> = chips.iter().map(|c| c.place).collect();
    places.extend(tries.iter().map(|t| t.place));
    places.sort_unstable();
    places.dedup();
    let size = places.len();
    let own = |place: usize| places.binary_search(&place).unwrap_or(0);
    // Where it is near the limit every frequency counts, elsewhere some of them.
    let high = |index: usize| {
        let of = |c: &Wants| {
            let ohms = web.solve(hertz[index], true, &[c.place], &[c.place])[0][0].magnitude();
            index >= c.first && ohms > NEAR * c.ohms
        };
        index.is_multiple_of(3) || chips.iter().any(of)
    };
    let mut all: Vec<At> = (0..hertz.len())
        .into_par_iter()
        .filter(|&index| high(index))
        .map(|index| {
            let ohms = web.solve(hertz[index], true, &places, &places).concat();
            At { s: turning(hertz[index], true), index, ohms }
        })
        .collect();
    // What is still too much, after a try or as it is.
    let left = |all: &[At], one: Option<&Try>| -> f64 {
        let of = |at: &At| -> f64 {
            let change = one.map(|t| {
                let place = own(t.place);
                (place, at.factor(size, place, t.more(at.s)))
            });
            let chips = chips.iter().filter(|c| at.index >= c.first);
            chips
                .map(|c| {
                    let i = own(c.place);
                    let mut ohms = at.ohms[i * size + i];
                    if let Some((place, factor)) = change {
                        let way = at.ohms[i * size + place];
                        ohms -= factor * way * way;
                    }
                    too_much(ohms.magnitude(), c.ohms)
                })
                .sum()
        };
        all.iter().map(of).sum()
    };
    let mut tries = tries.to_vec();
    let mut done: Vec<Try> = Vec::new();
    let mut now = left(&all, None);
    while now > 0.0 && done.len() < MOST {
        let gains = tries.par_iter().enumerate().map(|(i, t)| {
            let cost = if t.old.is_some() { 1.0 } else { NEW };
            let gain = now - left(&all, Some(t));
            (i, gain, gain / cost)
        });
        let best = gains.max_by(|a, b| a.2.total_cmp(&b.2).then(b.0.cmp(&a.0)));
        let Some((i, gain, _)) = best.filter(|b| b.1 > WORTH * now) else {
            break;
        };
        let one = tries[i].clone();
        for at in &mut all {
            at.apply(size, own(one.place), one.more(at.s));
        }
        now -= gain;
        if let Change::Value { part, .. } = one.does {
            // From here on it has the new value.
            tries.retain_mut(|t| match t.does {
                Change::Value { part: other, .. } if other == part => {
                    t.old = Some(one.new);
                    capacity(t.new) > 1.5 * capacity(one.new)
                }
                _ => true,
            });
            done.retain(|d| !matches!(d.does, Change::Value { part: other, .. } if other == part));
        }
        done.push(one);
    }
    // The first ones may not be needed any more. Where all of them together aren't enough, those that
    // bring next to nothing go too.
    let fits = |done: &[Try]| worst(&with(web, done), hertz, chips);
    let mut after = fits(&done);
    let loses = if after > CLOSE { WORTH * before } else { 0.0 };
    let mut i = 0;
    while done.len() > 1 && i < done.len() {
        let mut fewer = done.clone();
        fewer.remove(i);
        let own = fits(&fewer);
        if own <= (after + loses).max(CLOSE) {
            (done, after) = (fewer, own);
        } else {
            i += 1;
        }
    }
    let mut changes: Vec<Change> = Vec::new();
    for t in &done {
        let same = changes.iter_mut().find_map(|c| match (c, t.does) {
            (
                Change::Beside { part, net, count, farads, size },
                Change::Beside { part: p, net: n, farads: f, size: s, .. },
            ) if (*part, *net, *farads, *size) == (p, n, f, s) => Some(count),
            _ => None,
        });
        match same {
            Some(count) => *count += 1,
            None => changes.push(t.does),
        }
    }
    // What hardly changes anything isn't worth a word.
    (!changes.is_empty() && (after <= CLOSE || after < 0.9 * before)).then_some(Cure { changes, before, after })
}

fn capacity(link: Link) -> f64 {
    match link {
        Link::Series { farads, .. } => farads,
        _ => 0.0,
    }
}

/// The supply with some changes made.
fn with(web: &Web, done: &[Try]) -> Web {
    let mut web = web.clone();
    for t in done {
        if let Change::Value { .. } = t.does {
            web.change(&|links| {
                let own = links.iter_mut().find(|l| l.0 == t.place && l.1.is_none());
                own.into_iter().for_each(|own| own.2 = t.new);
            });
            continue;
        }
        web.change(&|links| links.push((t.place, None, t.new)));
    }
    web
}

/// Capacitors that could be left out with all chips still getting what they want, the least needed
/// first. `own` are those that may go, with their places. The current of chips is only a guess, so
/// all has to stay well for twice as much.
pub(crate) fn spare(web: &Web, hertz: &[f64], chips: &[Wants], own: &[(u32, usize)]) -> Vec<u32> {
    let mut web = web.clone();
    let mut left = own.to_vec();
    let mut out = Vec::new();
    let without = |web: &Web, place: usize| {
        let mut web = web.clone();
        web.change(&|links| links.retain(|l| l.0 != place || l.1.is_some()));
        web
    };
    while !left.is_empty() {
        let each = left.iter().map(|&(_, place)| worst(&without(&web, place), hertz, chips));
        let best = each.enumerate().min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, _)) = best.filter(|b| b.1 <= SURE) else { break };
        let (part, place) = left.remove(i);
        web = without(&web, place);
        out.push(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capacitor::sold;

    fn grid() -> Vec<f64> {
        (0..=83).map(|i| 1e4 * 10f64.powf(f64::from(i) / 24.0)).collect()
    }

    /// A chip behind a slow regulator with one small capacitor.
    fn starved() -> (Web, Wants) {
        let mut web = Web::default();
        let place = web.place(0, NetId(1));
        web.links = vec![
            (place, None, Link::Series { ohms: 0.01, henries: 1e-6, farads: 0.0 }),
            (place, None, Link::Series { ohms: 0.02, henries: 1e-9, farads: 1e-7 }),
        ];
        (web, Wants { place, part: 0, net: NetId(1), ohms: 1.0, first: 0 })
    }

    #[test]
    fn finds_what_is_missing() {
        let (web, chip) = starved();
        let hertz = grid();
        let tries: Vec<Try> =
            sold("0603", 3.3).iter().map(|s| Try::beside(&chip, s, 1.2e-9, 3.3)).collect();
        let cure = cure(&web, &hertz, &[chip], &tries).unwrap();
        assert!(cure.before > 2.0 && cure.after <= 1.0, "{cure:?}");
        let count: u32 = cure
            .changes
            .iter()
            .map(|c| match c {
                Change::Beside { count, .. } => *count,
                Change::Value { .. } => 0,
            })
            .sum();
        // 1 uH that rings five times as high as one step makes it needs 25 uF for one ohm.
        assert!((3..=6).contains(&count), "{cure:?}");
    }

    #[test]
    fn values_keep_what_else_they_say() {
        let change = Change::Value { part: 0, farads: 2.2e-7 };
        let all = [
            ("100nF", "220nF"),
            ("100n", "220n"),
            ("0.1uF/16V", "220nF/16V"),
            ("100 nF 16V X7R", "220nF 16V X7R"),
            ("C", "220nF"),
            ("", "220nF"),
        ];
        for (now, new) in all {
            assert_eq!(change.value(now), new, "{now}");
        }
    }

    /// One of three equal capacitors can go, but not all.
    #[test]
    fn finds_what_nobody_misses() {
        let (mut web, chip) = starved();
        web.links.pop();
        let own: Vec<(u32, usize)> = (1..=4).map(|p| (p, web.place(p, NetId(1)))).collect();
        for &(_, place) in &own {
            let link = |ohms, henries, farads| Link::Series { ohms, henries, farads };
            web.links.push((place, None, link(0.005, 1e-9, 1.2e-5)));
            web.links.push((place, Some(chip.place), link(0.001, 1e-10, 0.0)));
        }
        let gone = spare(&web, &grid(), &[Wants { ohms: 2.2, ..chip }], &own);
        assert!(!gone.is_empty() && gone.len() < 4, "{gone:?}");
    }
}
